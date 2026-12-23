//! The client's connection to a game. Singleplayer runs the server
//! in-process (§7.1): natively on its own thread, in the browser ticked
//! from the frame loop until it moves to a Web Worker. Natively a session
//! can also join a server over WebTransport (§7.2).

use std::collections::HashMap;
use std::time::Duration;

use glam::DVec3;
use superbrick_common::auth::{CertHash, Key};
use superbrick_common::lattice::SectionPos;
use superbrick_common::protocol::{
    ClientEnd, ClientMsg, Crash, Disconnected, EditOp, Holding, Kept, PlayerState, Posture, Ride,
    ServerMsg, WireBrick,
};
use superbrick_common::rules::Rules;
use superbrick_common::shape::{BrickKind, ShapeId};
use superbrick_common::survival::bag::Bag;
use superbrick_common::survival::health::{self, Harm};
#[cfg(not(target_arch = "wasm32"))]
use superbrick_server::Server;
use superbrick_worldgen::GEN_VERSION;
use web_time::Instant;

use crate::avatar::Stance;
use crate::terrain::{Terrain, TerrainEvent};

/// How long terrain must stay idle before it counts as loaded (the server
/// streams over several ticks, so a single idle frame proves little).
const SETTLE: Duration = Duration::from_millis(500);

/// Movement within a section is reported at most this often.
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

/// How quickly drawn players catch up with reported positions, per second.
const PLAYER_EASE: f64 = 12.0;

/// Of the animals, from the server, and where those that moved are now.
pub type AnimalNews = (
    superbrick_common::fauna::News,
    Vec<(u16, superbrick_common::fauna::Place)>,
);

pub struct Session {
    /// `None` only while dropping.
    end: Option<ClientEnd>,
    /// Singleplayer: nobody else is in it.
    is_own: bool,
    /// Only there to be looked at.
    is_backdrop: bool,
    /// The local server's thread, joined on drop so it can save.
    #[cfg(not(target_arch = "wasm32"))]
    server_thread: Option<std::thread::JoinHandle<()>>,
    /// Has it let in others, and what does once it's asked to.
    #[cfg(not(target_arch = "wasm32"))]
    guests: Option<std::sync::mpsc::Sender<Guests>>,
    #[cfg(not(target_arch = "wasm32"))]
    lan: Option<Lan>,
    /// The world's folder and name, if it's one of ours.
    #[cfg(not(target_arch = "wasm32"))]
    world: Option<crate::worlds::WorldInfo>,
    /// Drives a remote connection.
    #[cfg(not(target_arch = "wasm32"))]
    runtime: Option<(tokio::runtime::Runtime, tokio::task::JoinHandle<()>)>,
    terrain: Option<Terrain>,
    /// Where the server was last told the camera is, and when.
    reported: Option<(DVec3, Instant)>,
    /// The facing last reported, and when.
    looked: Option<(f32, f32, Instant)>,
    /// The tool last said to be in hand, and when.
    held: Option<(Holding, Instant)>,
    /// How we said we hold ourselves.
    posed: Posture,
    /// Other players: where the server says they are, and where they are
    /// drawn, easing towards that.
    players: HashMap<u32, (PlayerState, (DVec3, f32, f32))>,
    /// What players are called.
    names: HashMap<u32, String>,
    /// Why the server hung up on us, if it said.
    ended: Option<String>,
    last_update: Option<Instant>,
    /// Number of the last edit sent.
    next_seq: u32,
    idle_since: Option<Instant>,
    /// When the session started, until the terrain first finishes loading.
    started: Option<Instant>,
    /// Spawn point (and facing, for a returning player) from the server,
    /// until the app takes it.
    spawn: Option<(DVec3, Option<f32>)>,
    /// What a returning player keeps besides (`Kept`), from `Welcome`,
    /// until taken.
    kept: Option<Kept>,
    /// Time of day from the server, and when it said so.
    day: Option<(f64, Instant)>,
    /// The weather clock and forced weather from the server, and when it
    /// said so.
    weather: Option<(f64, Option<superbrick_common::weather::Forced>, Instant)>,
    /// Chat lines from the server, until the app takes them.
    chat: Vec<String>,
    /// Disturbances of the water from the server, until the app takes
    /// them (`waves.rs`).
    waves: Vec<superbrick_common::protocol::Push>,
    /// What the server's said of the animals, till it's taken.
    animals: Vec<AnimalNews>,
    /// Where it said they were (what it says next goes by that).
    animals_known: superbrick_common::fauna::Known,
    /// How an animal's just shoved us, till it's taken.
    shove: Option<DVec3>,
    /// The world's rules, and in survival what we carry, how many half
    /// hearts we have, and what's hurt us, till it's taken.
    rules: Rules,
    bag: Bag,
    halves: u8,
    harms: Vec<Harm>,
    crashes: Vec<Crash>,
    /// Where the server's put us, till it's taken.
    put: Option<DVec3>,
    /// Bags lying about where somebody died.
    dropped: Vec<DVec3>,
    /// The vehicle we're driving, if any.
    riding: Option<Ride>,
    /// The world's seed, once joined.
    seed: Option<u64>,
    /// Which world this is, for `/report`: its name, or the server joined;
    /// and the folder it's saved in, if it's here.
    place: String,
    #[cfg(not(target_arch = "wasm32"))]
    folder: Option<std::path::PathBuf>,
}

impl Session {
    /// No game: the menus show over an empty sky.
    pub fn idle() -> Self {
        Self::blank(None)
    }

    /// A world to look at behind the menus, kept nowhere.
    #[cfg(not(target_arch = "wasm32"))]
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
    #[cfg(not(target_arch = "wasm32"))]
    pub fn lan(&self) -> Option<Option<u16>> {
        self.guests.as_ref()?;
        Some(self.lan.as_ref().map(|l| l.port))
    }

    /// Open this world to the local network: others there find it in their
    /// list of servers. Returns the port it's at.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_to_lan(&mut self) -> anyhow::Result<u16> {
        use std::net::{Ipv6Addr, SocketAddr};
        use std::sync::{Arc, mpsc};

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

    /// Whether there's a game (as opposed to [`idle`](Self::idle), or only
    /// a backdrop).
    pub fn is_playing(&self) -> bool {
        self.end.is_some() && !self.is_backdrop
    }

    pub fn is_backdrop(&self) -> bool {
        self.is_backdrop
    }

    /// A session over `end`, nothing known yet.
    fn blank(end: Option<ClientEnd>) -> Self {
        Self {
            end,
            is_own: false,
            is_backdrop: false,
            #[cfg(not(target_arch = "wasm32"))]
            server_thread: None,
            #[cfg(not(target_arch = "wasm32"))]
            guests: None,
            #[cfg(not(target_arch = "wasm32"))]
            lan: None,
            #[cfg(not(target_arch = "wasm32"))]
            world: None,
            #[cfg(not(target_arch = "wasm32"))]
            runtime: None,
            terrain: None,
            reported: None,
            looked: None,
            held: None,
            posed: Posture::Standing,
            players: HashMap::new(),
            names: HashMap::new(),
            ended: None,
            last_update: None,
            next_seq: 0,
            idle_since: None,
            started: Some(Instant::now()),
            spawn: None,
            kept: None,
            day: None,
            weather: None,
            chat: Vec::new(),
            waves: Vec::new(),
            animals: Vec::new(),
            animals_known: Default::default(),
            shove: None,
            rules: Rules::default(),
            bag: Bag::default(),
            halves: health::MOST,
            harms: Vec::new(),
            crashes: Vec::new(),
            put: None,
            dropped: Vec::new(),
            riding: None,
            seed: None,
            place: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            folder: None,
        }
    }

    /// Play `world` here, its server running alongside.
    pub fn singleplayer(world: &crate::worlds::WorldInfo) -> Self {
        // In the browser the server has a worker of its own.
        #[cfg(target_arch = "wasm32")]
        {
            let mut s = Self::over(crate::web::server::start(world));
            s.place = format!("\"{}\"", world.name);
            s.is_own = true;
            s
        }
        #[cfg(not(target_arch = "wasm32"))]
        Self::hosting(world)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn hosting(world: &crate::worlds::WorldInfo) -> Self {
        let seed = world.seed;
        let mut server = Server::new(seed, saves(&world.id));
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
        {
            let (thread, guests) = run(server);
            s.server_thread = Some(thread);
            s.guests = Some(guests);
            s.world = Some(world.clone());
            s.place = format!("\"{}\"", world.name);
            s.folder = Some(crate::worlds::root().join(&world.id));
        }
        s
    }

    /// A session over `end`, with the player's hello sent.
    #[cfg(target_arch = "wasm32")]
    fn over(end: ClientEnd) -> Self {
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: player_id(),
        })
        .expect("the pump holds the other end");
        Self::blank(Some(end))
    }

    /// Join the server at `url` (`https://host:port`) over WebTransport:
    /// the one with the key `key`, or else whichever we met there before,
    /// if any. `cert` is its TLS certificate's SHA-256, if known. Returns at
    /// once; the session ends, saying why, if the connection fails.
    #[cfg(target_arch = "wasm32")]
    pub fn connect(url: &str, key: Option<Key>, cert: Option<CertHash>) -> Self {
        let known = crate::net::servers::known(url);
        let end = crate::web::net::connect(url.to_owned(), key.or(known.0), cert.or(known.1));
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })
        .expect("the pump holds the other end");
        let mut s = Self::blank(Some(end));
        s.place = format!("the server at {url}");
        s
    }

    /// Join the server at `url` (`https://host:port`): the one with the key
    /// `key`, or else whichever we met there before, if any. With `cert`,
    /// its TLS certificate must have that SHA-256. Blocks until joined.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn connect(url: &str, key: Option<Key>, cert: Option<CertHash>) -> anyhow::Result<Self> {
        use superbrick_server::net;
        let target = net::Target {
            url: url.to_owned(),
            key: key.or(crate::net::servers::known(url).0),
            cert,
        };
        if crate::net::profile::with(|p| p.is_stale())
            && let Err(err) = crate::net::online::fetch_account_now()
        {
            log::warn!("couldn't refresh the account: {err}");
        }
        let login = crate::net::profile::with(|p| net::Login {
            identity: p.identity.clone(),
            name: p.name().into(),
            master: p.master().map(Into::into),
            account: p.certificate(),
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("net")
            .enable_all()
            .build()?;
        // Not forever: the menu waits on it.
        let joined = runtime
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(10), net::connect(&target, &login)).await
            })
            .map_err(|_| anyhow::anyhow!("no answer from {url}"))??;
        crate::net::servers::remember(crate::net::servers::Saved::new(
            &superbrick_common::master::one_line(&joined.status.name, 48),
            url.trim_start_matches("https://"),
            Some(joined.server),
            None,
        ));
        joined.end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })?;
        log::info!("joined {url}");
        let mut s = Self::blank(Some(joined.end));
        s.runtime = Some((runtime, joined.task));
        s.place = format!("the server at {url}");
        Ok(s)
    }

    pub fn update(
        &mut self,
        cam: DVec3,
        facing: (f32, f32),
        (holding, posture): (Holding, Posture),
        emit: impl FnMut(TerrainEvent),
    ) -> Result<(), Disconnected> {
        let result = self.go_on(cam, facing, (holding, posture), emit);
        if result.is_err() {
            // It may have said why just before.
            while let Ok(Some(msg)) = self.end().try_recv() {
                if let ServerMsg::Kicked(why) = msg {
                    self.ended = Some(why);
                }
            }
        }
        result
    }

    /// Why the server hung up, if it said.
    pub fn take_ended(&mut self) -> Option<String> {
        self.ended.take()
    }

    fn go_on(
        &mut self,
        cam: DVec3,
        (yaw, pitch): (f32, f32),
        (holding, posture): (Holding, Posture),
        mut emit: impl FnMut(TerrainEvent),
    ) -> Result<(), Disconnected> {
        if self.end.is_none() {
            return Ok(());
        }
        let now = Instant::now();
        let dt = self
            .last_update
            .map_or(0.0, |t| (now - t).as_secs_f64().min(0.25));
        self.last_update = Some(now);

        // Report a new section at once (it decides what's streamed), other
        // movement at most every REPORT_INTERVAL.
        let section = |p: DVec3| SectionPos::containing(p.floor().as_i64vec3());
        let posed = self.posed != posture;
        if posed {
            // (Before where the eye is, which goes with it.)
            self.end().send(ClientMsg::Pose(posture))?;
            self.posed = posture;
        }
        let report = match self.reported {
            _ if posed => true,
            None => true,
            Some((p, t)) => {
                section(p) != section(cam)
                    || (p.distance_squared(cam) > 1.0 && now - t >= REPORT_INTERVAL)
            }
        };
        if report {
            self.end().send(ClientMsg::Position(cam))?;
            self.reported = Some((cam, now));
        }
        let turned = match self.looked {
            None => true,
            Some((y, p, t)) => {
                angle_between(y, yaw).abs().max((p - pitch).abs()) > 0.05
                    && now - t >= REPORT_INTERVAL
            }
        };
        if turned {
            self.end().send(ClientMsg::Look { yaw, pitch })?;
            self.looked = Some((yaw, pitch, now));
        }

        let held = match self.held {
            None => holding != Holding::Nothing,
            Some((h, t)) => {
                h != holding
                    && (std::mem::discriminant(&h) != std::mem::discriminant(&holding)
                        || now - t >= REPORT_INTERVAL)
            }
        };
        if held {
            self.end().send(ClientMsg::Hold(holding))?;
            self.held = Some((holding, now));
        }

        let ease = 1.0 - (-dt * PLAYER_EASE).exp();
        for (target, shown) in self.players.values_mut() {
            shown.0 += (target.pos - shown.0) * ease;
            shown.1 += angle_between(shown.1, target.yaw) * ease as f32;
            shown.2 += (target.pitch - shown.2) * ease as f32;
        }

        while let Some(msg) = self.end().try_recv()? {
            match msg {
                ServerMsg::Welcome {
                    seed,
                    gen_version,
                    spawn,
                    yaw,
                    kept,
                    day,
                } => {
                    log::info!("joined: seed {seed}, generator v{gen_version}");
                    self.seed = Some(seed);
                    self.terrain = Some(Terrain::new(seed));
                    self.spawn = Some((spawn, yaw));
                    self.kept = kept;
                    self.day = Some((day, Instant::now()));
                }
                // (In one's own world there's nobody to tell.)
                ServerMsg::Chat(line) if self.is_own && line.ends_with(" joined") => {}
                ServerMsg::Chat(line) => self.chat.push(line),
                ServerMsg::Names(names) => self.names.extend(names),
                ServerMsg::Kicked(why) => {
                    self.ended = Some(why);
                    return Err(Disconnected);
                }
                ServerMsg::Waves(pushes) => {
                    // Untaken for long (nobody's drawing): old news.
                    if self.waves.len() > 1 << 14 {
                        self.waves.clear();
                    }
                    self.waves.extend(pushes);
                }
                ServerMsg::Day(day) => self.day = Some((day, Instant::now())),
                ServerMsg::Rules(rules) => self.rules = rules,
                ServerMsg::Bag(bag) => self.bag = bag,
                ServerMsg::Health(halves, harm) => {
                    self.halves = halves;
                    self.harms.extend(harm);
                }
                ServerMsg::Place(at) => self.put = Some(at),
                ServerMsg::Dropped(all) => self.dropped = all,
                ServerMsg::Weather { secs, forced } => {
                    self.weather = Some((secs, forced, Instant::now()));
                }
                ServerMsg::Riding(ride) => self.riding = ride,
                ServerMsg::Crash(c) => self.crashes.push(c),
                ServerMsg::Shove(v) => self.shove = Some(glam::Vec3::from_array(v).as_dvec3()),
                ServerMsg::Animals(news) => {
                    let (moves, sense) = self.animals_known.read(&news);
                    if !sense {
                        log::error!("animals' moves that make no sense");
                    }
                    // (Nobody's drawing: as with waves. What's missed then
                    // is moves of animals not known, which is no harm.)
                    if self.animals.len() > 1 << 12 {
                        self.animals.clear();
                    }
                    self.animals.push((news, moves));
                }
                ServerMsg::Players(list) => {
                    let old = std::mem::take(&mut self.players);
                    self.players = list
                        .into_iter()
                        .map(|p| {
                            let shown = old.get(&p.id).map_or((p.pos, p.yaw, p.pitch), |&(_, s)| s);
                            (p.id, (p, shown))
                        })
                        .collect();
                }
                msg => match &mut self.terrain {
                    Some(t) => t.handle(msg, &mut emit),
                    None => log::warn!("message before welcome: {msg:?}"),
                },
            }
        }

        if let Some(t) = &mut self.terrain {
            t.update(cam, &mut emit);
            for msg in t.take_outbox() {
                self.end
                    .as_ref()
                    .expect("connected until dropped")
                    .send(msg)?;
            }
            if t.is_idle() {
                if self.idle_since.is_none()
                    && let Some(started) = self.started.take()
                {
                    log::info!("terrain loaded in {:.1} s", started.elapsed().as_secs_f64());
                }
                self.idle_since.get_or_insert_with(Instant::now);
            } else {
                self.idle_since = None;
            }
        }
        Ok(())
    }

    /// Only while playing: `update` checks first.
    fn end(&self) -> &ClientEnd {
        self.end.as_ref().expect("connected until dropped")
    }

    /// Send `msg`, if there's a game. A lost connection shows up in the
    /// next update.
    fn send(&self, msg: ClientMsg) {
        if let Some(end) = &self.end {
            let _ = end.send(msg);
        }
    }

    pub fn terrain(&self) -> Option<&Terrain> {
        self.terrain.as_ref()
    }

    /// How an animal's shoved us since last asked, if one has.
    pub fn take_shove(&mut self) -> Option<DVec3> {
        self.shove.take()
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Whether it's survival we're playing.
    pub fn survival(&self) -> bool {
        self.is_playing() && self.terrain.is_some() && self.rules.survival()
    }

    /// What we carry.
    pub fn bag(&self) -> &Bag {
        &self.bag
    }

    /// Take out what a piece takes, before the server says so.
    pub fn spend(&mut self, kind: BrickKind) {
        if let Some(t) = &self.terrain {
            self.bag.spend(t.registry(), kind);
        }
    }

    /// How many half hearts we have left.
    pub fn halves(&self) -> u8 {
        self.halves
    }

    pub fn take_crashes(&mut self) -> Vec<Crash> {
        std::mem::take(&mut self.crashes)
    }

    pub fn take_harms(&mut self) -> Vec<Harm> {
        std::mem::take(&mut self.harms)
    }

    /// Where the server's put us, if it has since last asked.
    pub fn take_put(&mut self) -> Option<DVec3> {
        self.put.take()
    }

    pub fn dropped(&self) -> &[DVec3] {
        &self.dropped
    }

    /// We start on a brick, or stop.
    pub fn mine(&self, brick: Option<WireBrick>) {
        self.send(ClientMsg::Mine(brick));
    }

    /// We've come to harm, by half hearts.
    pub fn hurt(&self, harm: Harm, halves: u8) {
        self.send(ClientMsg::Hurt(harm, halves));
    }

    /// Get up, having died.
    pub fn rise(&self) {
        self.send(ClientMsg::Rise);
    }

    /// Make a part to hold.
    pub fn make(&self, shape: ShapeId) {
        self.send(ClientMsg::Make(shape.0));
    }

    pub fn hit(&self, player: u32) {
        self.send(ClientMsg::Hit(player));
    }

    /// What the server's said of the animals since last asked.
    pub fn take_animals(&mut self) -> Vec<AnimalNews> {
        std::mem::take(&mut self.animals)
    }

    /// Hold out food to an animal, or have a word with it if it's ours.
    pub fn greet(&self, animal: u16) {
        self.send(ClientMsg::Greet { animal });
    }

    /// How the sea's surface moves now, for who's in it.
    pub fn set_surface(&mut self, surface: crate::physics::Surface) {
        if let Some(t) = &mut self.terrain {
            t.surface = Some(surface);
        }
    }

    /// Where constructs are drawn now, for walking on them.
    pub fn constructs_drawn(&mut self, all: impl Iterator<Item = (u32, DVec3, glam::DQuat)>) {
        if let Some(t) = &mut self.terrain {
            for (id, offset, rot) in all {
                t.drawn_at(id, offset, rot);
            }
        }
    }

    /// Change the world: shown at once, then confirmed or undone by the
    /// server. Edits that can't apply to what we have aren't sent.
    pub fn edit(&mut self, op: EditOp) -> bool {
        self.next_seq = self.next_seq.wrapping_add(1);
        let seq = self.next_seq;
        let Some(t) = self.terrain.as_mut() else {
            return false;
        };
        // Placing into water isn't predicted (the server takes the water
        // out first); anything else that can't apply would be refused.
        let into_water = match op {
            EditOp::Place(w) => w.brick(t.registry()).is_some_and(|b| t.can_place(&b)),
            _ => false,
        };
        if !t.predict(seq, op) && !into_water {
            return false;
        }
        self.send(ClientMsg::Edit(seq, op));
        true
    }

    /// Say `line` in the chat.
    pub fn chat(&mut self, line: String) {
        self.send(ClientMsg::Chat(line));
    }

    /// Ask to drive from the seat `seat`.
    pub fn board(&mut self, seat: WireBrick) {
        self.send(ClientMsg::Board(seat));
    }

    /// Get up by `bed` after dying.
    pub fn rest(&mut self, bed: WireBrick) {
        self.send(ClientMsg::Rest(bed));
    }

    /// Flip the switch `brick`.
    pub fn toggle(&mut self, brick: WireBrick) {
        self.send(ClientMsg::Toggle(brick));
    }

    pub fn board_construct(&mut self, id: u32, seat: WireBrick) {
        self.send(ClientMsg::BoardConstruct { id, seat });
    }

    pub fn settle(&mut self, id: u32) {
        self.send(ClientMsg::Settle { id });
    }

    /// Let go of a rope construct `id`'s tied up with.
    pub fn untie(&mut self, id: u32, rope: superbrick_common::cable::Cable) {
        self.send(ClientMsg::Untie { id, rope });
    }

    pub fn leave(&mut self) {
        self.send(ClientMsg::Leave);
    }

    pub fn drive(&mut self, input: superbrick_common::power::Input) {
        self.send(ClientMsg::Drive(input));
    }

    /// Push construct `id` (we're walking into it).
    pub fn push(&mut self, p: crate::camera::Push) {
        self.send(ClientMsg::Push {
            id: p.id,
            at: p.at.to_array(),
            dir: p.dir.as_vec3().to_array(),
            speed: p.speed as f32,
        });
    }

    /// The vehicle we're driving, if any.
    pub fn riding(&self) -> Option<Ride> {
        self.riding
    }

    /// Which world this is: its name, or the server joined.
    pub fn place(&self) -> &str {
        &self.place
    }

    /// The folder the world's saved in, if it's here.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn folder(&self) -> Option<&std::path::Path> {
        self.folder.as_deref()
    }

    /// The world's seed, once joined.
    pub fn seed(&self) -> Option<u64> {
        self.seed
    }

    /// Chat lines that arrived since the last call.
    pub fn take_chat(&mut self) -> Vec<String> {
        std::mem::take(&mut self.chat)
    }

    /// Disturbances of the water that arrived since the last call.
    pub fn take_waves(&mut self) -> Vec<superbrick_common::protocol::Push> {
        std::mem::take(&mut self.waves)
    }

    /// Wait for terrain to settle again before `is_loaded` (after an edit).
    pub fn settle_again(&mut self) {
        self.idle_since = None;
    }

    /// Other players' ids, and where they're drawn.
    pub fn players(&self) -> impl Iterator<Item = (u32, Stance)> + '_ {
        self.players.iter().map(|(&id, &(p, (eye, yaw, pitch)))| {
            let at = Stance {
                eye,
                yaw: yaw as f64,
                pitch: pitch as f64,
                seated: p.seated,
                holding: p.holding,
                posture: p.posture,
            };
            (id, at)
        })
    }

    /// What player `id` is called.
    pub fn name(&self, id: u32) -> String {
        let name = self.names.get(&id).cloned();
        name.unwrap_or_else(|| format!("player {id}"))
    }

    /// Time of day as a fraction (0 midnight, 0.5 noon), once joined.
    pub fn day(&self) -> Option<f64> {
        self.day.map(|(day, at)| {
            day + at.elapsed().as_secs_f64() / superbrick_common::protocol::DAY_SECONDS
        })
    }

    /// The weather clock now and the weather forced everywhere, once
    /// joined.
    pub fn weather(&self) -> Option<crate::weather::Clock> {
        self.weather
            .map(|(secs, forced, at)| (secs + at.elapsed().as_secs_f64(), forced))
    }

    /// The spawn point, once, when the server has sent it.
    /// What the player kept from their last visit, once (with the spawn).
    pub fn take_kept(&mut self) -> Option<Kept> {
        self.kept.take()
    }

    /// Tell the server what the player keeps, to save with them.
    /// Have the server send columns up to `columns` off.
    pub fn reach(&self, columns: i32) {
        self.send(ClientMsg::Reach(columns as u8));
    }

    pub fn keep(&self, kept: Kept) {
        self.send(ClientMsg::Keep(kept));
    }

    pub fn take_spawn(&mut self) -> Option<(DVec3, Option<f32>)> {
        self.spawn.take()
    }

    /// Terrain around the camera has finished loading.
    pub fn is_loaded(&self) -> bool {
        self.idle_since.is_some_and(|t| t.elapsed() >= SETTLE)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Hanging up stops the server, which saves on its way out.
        self.end = None;
        // Let a remote connection say goodbye (it gives up after 500 ms).
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((rt, task)) = self.runtime.take() {
            let _ = rt.block_on(task);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(t) = self.server_thread.take()
            && t.join().is_err()
        {
            log::error!("server thread panicked");
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(mut lan) = self.lan.take() {
            lan.announced = None;
            // A moment for guests to hear that it's over.
            if let Some(rt) = lan.runtime.take() {
                rt.block_on(async { tokio::time::sleep(Duration::from_millis(300)).await });
                rt.shutdown_background();
            }
        }
    }
}

/// What a local server lets others in by: who's at the door, the door
/// itself, who may come in, and what the host's called.
#[cfg(not(target_arch = "wasm32"))]
struct Guests {
    requests: std::sync::mpsc::Receiver<superbrick_server::net::ConnectRequest>,
    door: std::sync::Arc<superbrick_server::net::Door>,
    access: superbrick_server::access::Access,
    host: String,
}

/// A world of ours opened to the local network.
#[cfg(not(target_arch = "wasm32"))]
struct Lan {
    port: u16,
    runtime: Option<tokio::runtime::Runtime>,
    announced: Option<superbrick_server::lan::Announced>,
}

/// Most in a world opened to the local network, the host included.
#[cfg(not(target_arch = "wasm32"))]
const LAN_PLAYERS: u16 = 16;

/// Tick `server` on a thread of its own until its host hangs up; others get
/// in once it's sent `Guests`.
#[cfg(not(target_arch = "wasm32"))]
fn run(mut server: Server) -> (std::thread::JoinHandle<()>, std::sync::mpsc::Sender<Guests>) {
    let (open, opened) = std::sync::mpsc::channel::<Guests>();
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
#[cfg(not(target_arch = "wasm32"))]
fn saves(id: &str) -> Option<Box<dyn superbrick_server::Saves>> {
    let dir = crate::worlds::root().join(id);
    match superbrick_server::behind::Behind::open(&dir) {
        Ok(saves) => {
            log::info!("saving to {}", dir.display());
            Some(Box::new(saves))
        }
        Err(err) => {
            log::error!("can't save to {}: {err}", dir.display());
            None
        }
    }
}

/// This player's lasting id in their own worlds, made up the first time and
/// kept (servers know players by their keys, `net/profile.rs`): natively
/// in `player-id` in the saves folder, in the browser in local storage.
fn player_id() -> superbrick_common::protocol::PlayerId {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let root = crate::worlds::root();
        let path = root.join("player-id");
        if cfg!(test) {
            return random_id(); // Tests leave the saves alone.
        }
        if let Some(id) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| parse_id(&s))
        {
            return id;
        }
        let id = random_id();
        let saved = std::fs::create_dir_all(&root).and_then(|()| std::fs::write(&path, hex(&id)));
        if let Err(err) = saved {
            log::error!("can't save {}: {err}", path.display());
        }
        id
    }
    #[cfg(target_arch = "wasm32")]
    {
        let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
        let key = "superbrick-player-id";
        if let Some(id) = storage
            .as_ref()
            .and_then(|s| s.get_item(key).ok().flatten())
            .and_then(|s| parse_id(&s))
        {
            return id;
        }
        let id = random_id();
        if let Some(s) = storage {
            let _ = s.set_item(key, &hex(&id));
        }
        id
    }
}

fn random_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    for chunk in id.chunks_mut(8) {
        #[cfg(not(target_arch = "wasm32"))]
        let r = {
            use std::hash::{BuildHasher, Hasher};
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos()),
            );
            h.finish()
        };
        #[cfg(target_arch = "wasm32")]
        let r = (js_sys::Math::random() * 2f64.powi(32)) as u64
            | ((js_sys::Math::random() * 2f64.powi(32)) as u64) << 32;
        chunk.copy_from_slice(&r.to_le_bytes());
    }
    id
}

fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_id(s: &str) -> Option<[u8; 16]> {
    let s = s.trim();
    if s.len() != 32 {
        return None;
    }
    let mut id = [0u8; 16];
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(id)
}

/// The signed turn from angle `a` to angle `b`, the short way round.
fn angle_between(a: f32, b: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (b - a + tau / 2.0).rem_euclid(tau) - tau / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world opened to the network lets others in, who hear when it
    /// closes.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn worlds_open_to_the_local_network() {
        use superbrick_common::auth::Identity;
        use superbrick_server::net;

        let id = format!("test-lan-{}", std::process::id());
        let world = crate::worlds::WorldInfo {
            id: id.clone(),
            name: "Ours".into(),
            seed: 3,
            played: None,
            mode: None,
        };
        let mut host = Session::singleplayer(&world);
        assert_eq!(host.lan(), Some(None));
        let port = host.open_to_lan().unwrap();
        assert_eq!(host.lan(), Some(Some(port)));
        let name = crate::net::profile::with(|p| p.name().to_string());

        let rt = tokio::runtime::Runtime::new().unwrap();
        let target = net::Target {
            url: format!("https://127.0.0.1:{port}"),
            key: None,
            cert: None,
        };
        let join = |name: &str| {
            let login = net::Login {
                identity: Identity::generate(),
                name: name.into(),
                master: None,
                account: None,
            };
            rt.block_on(net::connect(&target, &login))
        };
        let refused = join(&name).err().expect("that's the host's name");
        assert!(refused.to_string().contains("another name"), "{refused}");
        let guest = join("Guest").unwrap();
        assert_eq!(guest.status.name, format!("Ours ({name})"));
        guest
            .end
            .send(ClientMsg::Hello {
                gen_version: GEN_VERSION,
                player: Default::default(),
            })
            .unwrap();
        let mut names = Vec::new();
        while names.len() < 2 {
            if let ServerMsg::Names(n) = guest.end.recv().unwrap() {
                names.extend(n.into_iter().map(|n| n.1));
            }
        }
        names.sort();
        let mut both = [name, "Guest".to_string()];
        both.sort();
        assert_eq!(names, both);
        drop(host);
        let told = std::iter::from_fn(|| guest.end.recv().ok())
            .any(|m| matches!(m, ServerMsg::Kicked(why) if why.contains("host")));
        assert!(told);
        let _ = std::fs::remove_dir_all(crate::worlds::root().join(id));
        // (Only if there's nothing else in it.)
        let _ = std::fs::remove_dir(crate::worlds::root());
    }

    #[test]
    fn angles_turn_the_short_way() {
        let pi = std::f32::consts::PI;
        assert!((angle_between(0.1, -0.1) + 0.2).abs() < 1e-6);
        assert!((angle_between(pi - 0.1, -pi + 0.1) - 0.2).abs() < 1e-6);
        assert!((angle_between(-pi + 0.1, pi - 0.1) + 0.2).abs() < 1e-6);
    }
}
