//! Worlds of ours: their server on a thread of its own, and opening them to
//! the local network. (In the browser it's a worker, `web/server.rs`.)

use std::sync::mpsc;
use std::time::Duration;

use brickstead_common::protocol::{ClientMsg, ServerMsg};
use brickstead_common::rules::Rules;
use brickstead_server::Server;
use brickstead_worldgen::GEN_VERSION;
use web_time::Instant;

use super::Session;
use super::router::Router;
use super::who::player_id;
use crate::ui::menu::open::Open;

/// What a local server lets others in by: who's at the door, the door
/// itself, who may come in, and what the host's called.
pub(super) struct Guests {
    requests: mpsc::Receiver<brickstead_server::net::ConnectRequest>,
    door: std::sync::Arc<brickstead_server::net::Door>,
    access: brickstead_server::access::Access,
    host: String,
}

/// A world of ours opened to the local network.
pub(super) struct Lan {
    port: u16,
    key: brickstead_common::auth::Key,
    door: std::sync::Arc<brickstead_server::net::Door>,
    password: String,
    /// From the internet too.
    router: Option<Router>,
    runtime: Option<tokio::runtime::Runtime>,
    announced: Option<brickstead_server::lan::Announced>,
}

impl Drop for Lan {
    fn drop(&mut self) {
        self.announced = None;
        self.router = None;
        // A moment for guests to hear that it's over: the world's stopped
        // before this.
        if let Some(rt) = self.runtime.take() {
            rt.block_on(async { tokio::time::sleep(Duration::from_millis(300)).await });
            rt.shutdown_background();
        }
    }
}

/// Most in a world opened to the local network, the host included.
const LAN_PLAYERS: u16 = 16;

/// Tick `server` on a thread of its own until its host hangs up; others get
/// in once it's sent `Guests`.
fn run(mut server: Server) -> (std::thread::JoinHandle<()>, mpsc::Sender<Guests>) {
    let (open, opened) = mpsc::channel::<Guests>();
    let thread = std::thread::Builder::new()
        .name("server".into())
        .spawn(move || {
            let period = Duration::from_secs(1) / brickstead_server::TICK_HZ;
            let mut door = None;
            while server.has_host() {
                let start = Instant::now();
                if let Ok(g) = opened.try_recv() {
                    server.access = g.access;
                    server.max_players = LAN_PLAYERS.into();
                    server.name_host(&g.host);
                    door = Some((g.requests, g.door));
                }
                if let Some((requests, door)) = &door {
                    while let Ok(r) = requests.try_recv() {
                        server.admit(r);
                    }
                    let mut status = door.status.write().expect("not poisoned");
                    status.players = server.players() as u16;
                    status.rules = server.rules().told();
                }
                server.tick();
                std::thread::sleep(period.saturating_sub(start.elapsed()));
            }
            server.close("the host has left");
        })
        .expect("failed to spawn server thread");
    (thread, open)
}

/// Where singleplayer world `world` is saved: in its folder in `saves` in the
/// working directory, or in `$BRICKSTEAD_SAVES`. (In the browser see `web/save.rs`.)
fn saves(world: &crate::worlds::WorldInfo) -> std::io::Result<Box<dyn brickstead_server::Saves>> {
    let dir = crate::worlds::root().join(&world.id);
    crate::worlds::keep_meta(world)?;
    let saves = brickstead_server::behind::Behind::open(&dir)?;
    log::info!("saving to {}", dir.display());
    Ok(Box::new(saves))
}

impl Session {
    /// A world to look at behind the menus, kept nowhere.
    pub fn backdrop(seed: u64) -> Self {
        let mut server = Server::new(seed, None);
        server.work_ahead();
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })
        .expect("server just started");
        let mut s = Self::blank(Some(end));
        s.server_thread = Some(run(server).0);
        s.is_backdrop = true;
        s
    }

    /// How far this world is open to others; none if it can't be.
    pub fn lan(&self) -> Option<Open> {
        self.guests.as_ref()?;
        Some(self.lan.as_ref().map_or_else(Open::default, |l| Open {
            port: Some(l.port),
            password: l.password.clone(),
            outside: l.router.as_ref().map(Router::said),
        }))
    }

    /// Open this world to others, who need `password` if it isn't empty: on the
    /// local network, and with `internet` from there too, which takes one.
    /// Returns the port it's at.
    pub fn open(&mut self, password: &str, internet: bool) -> anyhow::Result<u16> {
        use brickstead_common::auth::{self, PASSWORD_MIN};
        let password = auth::password(password);
        let long = password.as_ref().map_or(0, |p| p.chars().count());
        anyhow::ensure!(
            !internet || long >= PASSWORD_MIN,
            "open to the internet it needs a password of at least {PASSWORD_MIN} characters"
        );
        let port = self.open_to_lan(password.clone())?;
        if let Some(lan) = &mut self.lan {
            lan.door.set_password(password.clone());
            lan.password = password.unwrap_or_default();
            if internet {
                // (The one before goes first, or it'd shut the port again.)
                lan.router = None;
                let hub = crate::net::profile::with(|p| p.hub().map(str::to_string));
                let (key, cert) = (lan.key, lan.door.cert());
                let link = move |at: std::net::SocketAddr| {
                    crate::net::servers::link(hub.as_deref(), &at.to_string(), &key, &cert)
                };
                lan.router = Some(Router::open(port, link)?);
            }
        }
        Ok(port)
    }

    /// Open this world to the local network: others there find it in their
    /// list of servers. Returns the port it's at.
    fn open_to_lan(&mut self, password: Option<String>) -> anyhow::Result<u16> {
        use std::net::{Ipv6Addr, SocketAddr};
        use std::sync::Arc;

        use anyhow::Context;
        use brickstead_common::auth::{Accept, Identity, ServerStatus};
        use brickstead_server::{access::Access, lan, net};

        let (Some(guests), Some(world)) = (&self.guests, &self.world) else {
            anyhow::bail!("this isn't a world of yours");
        };
        if let Some(lan) = &self.lan {
            return Ok(lan.port);
        }
        // Its own key, so it's known again next time, and who's banned.
        let dir = crate::worlds::root().join(&world.id);
        let identity = Identity::load_or_create(&dir.join("server-key"))?;
        let access = Access::load(&dir)?;
        let host = crate::net::profile::with(|p| p.name().to_string());
        let status = ServerStatus {
            name: format!("{} ({host})", world.name),
            players: 1,
            max_players: LAN_PLAYERS,
            ..Default::default()
        };
        let (key, name) = (identity.public(), status.name.clone());
        let door = Arc::new(net::Door::new(identity, Some(Accept::Keys), status));
        // (Before anybody can knock.)
        door.set_password(password);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("lan")
            .enable_all()
            .build()?;
        // The usual port, or if that's taken any.
        let listener = runtime.block_on(async {
            [crate::worlds::DEFAULT_PORT, 0]
                .into_iter()
                .map(|port| {
                    let addr = SocketAddr::from((Ipv6Addr::UNSPECIFIED, port));
                    net::Listener::bind(addr, net::self_signed()?, door.clone())
                })
                .find_map(Result::ok)
                .context("no port to listen on")
        })?;
        let port = listener.local_addr().port();
        let (connect, requests) = mpsc::channel();
        runtime.spawn(Arc::new(listener).run(connect));
        let sent = guests.send(Guests {
            requests,
            door: door.clone(),
            access,
            host,
        });
        sent.ok().context("the world has stopped")?;
        // (Not announced, it can still be joined by its address.)
        let announced = lan::announce(&key, &name, port)
            .inspect_err(|err| log::warn!("not announced on the local network: {err:#}"))
            .ok();
        self.lan = Some(Lan {
            port,
            key,
            door,
            password: String::new(),
            router: None,
            runtime: Some(runtime),
            announced,
        });
        self.is_own = false;
        Ok(port)
    }

    /// `world` can't be read or saved: over before it begins, saying so. (Not
    /// begun all the same, as it would look like all they built is gone.)
    fn unopened(world: &crate::worlds::WorldInfo, err: &std::io::Error) -> Self {
        log::error!("can't open world {:?}: {err}", world.id);
        let (client, server) = brickstead_common::protocol::in_process();
        let why = format!("\"{}\" can't be opened: {err}", world.name);
        let _ = server.send(ServerMsg::Kicked(why));
        let mut s = Self::blank(Some(client));
        s.is_own = true;
        s
    }

    /// Play `world`, its server on a thread here.
    pub(super) fn hosting(world: &crate::worlds::WorldInfo) -> Self {
        let seed = world.seed;
        let saves = match saves(world) {
            Ok(saves) => saves,
            Err(err) => return Self::unopened(world, &err),
        };
        let packs = crate::worlds::root().join(&world.id).join("packs");
        let read = brickstead_server::packs::Packs::read(&packs);
        let mut server = Server::with_packs(seed, Some(saves), read);
        server.watch_packs(packs, true);
        if let Some(mode) = world.mode {
            server.made_with(Rules::new(mode));
        }
        server.work_ahead();
        // Dev aid: BRICKSTEAD_DAY sets the time the world runs at too, for
        // solar power and daylight sensors (the app holds the sky there).
        if let Some(day) = std::env::var("BRICKSTEAD_DAY")
            .ok()
            .and_then(|d| d.parse().ok())
        {
            server.set_day(day);
        }
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: player_id(),
        })
        .expect("server just started");

        let mut s = Self::blank(Some(end));
        s.is_own = true;
        server.show_pace(s.pace.clone());
        let (thread, guests) = run(server);
        s.server_thread = Some(thread);
        s.guests = Some(guests);
        s.world = Some(world.clone());
        s.place = format!("\"{}\"", world.name);
        s
    }
}
