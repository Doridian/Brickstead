//! Worlds of ours: their server on a thread of its own, and opening them to
//! the local network. (In the browser it's a worker, `web/server.rs`.)

use std::sync::mpsc;
use std::time::Duration;

use superbrick_common::protocol::{ClientMsg, ServerMsg};
use superbrick_common::rules::Rules;
use superbrick_server::Server;
use superbrick_worldgen::GEN_VERSION;
use web_time::Instant;

use super::Session;
use super::who::player_id;

/// What a local server lets others in by: who's at the door, the door
/// itself, who may come in, and what the host's called.
pub(super) struct Guests {
    requests: mpsc::Receiver<superbrick_server::net::ConnectRequest>,
    door: std::sync::Arc<superbrick_server::net::Door>,
    access: superbrick_server::access::Access,
    host: String,
}

/// A world of ours opened to the local network.
pub(super) struct Lan {
    port: u16,
    runtime: Option<tokio::runtime::Runtime>,
    announced: Option<superbrick_server::lan::Announced>,
}

impl Drop for Lan {
    fn drop(&mut self) {
        self.announced = None;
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
            let period = Duration::from_secs(1) / superbrick_server::TICK_HZ;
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
                        let _ = r.reply.send(server.join(r.player, r.ip));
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

/// Where singleplayer world `id` is saved: `saves/<id>` in the working
/// directory, or `$SUPERBRICK_SAVES/<id>`. (In the browser see `web/save.rs`.)
fn saves(id: &str) -> std::io::Result<Box<dyn superbrick_server::Saves>> {
    let dir = crate::worlds::root().join(id);
    let saves = superbrick_server::behind::Behind::open(&dir)?;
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

    /// Whether this world could be opened to the local network, and the port
    /// if it is.
    pub fn lan(&self) -> Option<Option<u16>> {
        self.guests.as_ref()?;
        Some(self.lan.as_ref().map(|l| l.port))
    }

    /// Open this world to the local network: others there find it in their
    /// list of servers. Returns the port it's at.
    pub fn open_to_lan(&mut self) -> anyhow::Result<u16> {
        use std::net::{Ipv6Addr, SocketAddr};
        use std::sync::Arc;

        use anyhow::Context;
        use superbrick_common::auth::{Accept, Identity, ServerStatus};
        use superbrick_server::{access::Access, lan, net};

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
            door,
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
        let (client, server) = superbrick_common::protocol::in_process();
        let why = format!("\"{}\" can't be opened: {err}", world.name);
        let _ = server.send(ServerMsg::Kicked(why));
        let mut s = Self::blank(Some(client));
        s.is_own = true;
        s
    }

    /// Play `world`, its server on a thread here.
    pub(super) fn hosting(world: &crate::worlds::WorldInfo) -> Self {
        let seed = world.seed;
        let saves = match saves(&world.id) {
            Ok(saves) => saves,
            Err(err) => return Self::unopened(world, &err),
        };
        let mut server = Server::new(seed, Some(saves));
        if let Some(mode) = world.mode {
            server.made_with(Rules::new(mode));
        }
        server.work_ahead();
        // Dev aid: SUPERBRICK_DAY sets the time the world runs at too, for
        // solar power and daylight sensors (the app holds the sky there).
        if let Some(day) = std::env::var("SUPERBRICK_DAY")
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
        let (thread, guests) = run(server);
        s.server_thread = Some(thread);
        s.guests = Some(guests);
        s.world = Some(world.clone());
        s.place = format!("\"{}\"", world.name);
        s.folder = Some(crate::worlds::root().join(&world.id));
        s
    }
}
