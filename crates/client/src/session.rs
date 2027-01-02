//! The client's connection to a game: what the server's said, and what's
//! said to it. Singleplayer runs the server alongside (§7.1): natively on a
//! thread of its own (`hosting.rs`), in the browser in a worker
//! (`web/server.rs`). Others are joined over WebTransport (§7.2).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use brickstead_common::auth::{CertHash, Key};
use brickstead_common::fauna::Line;
use brickstead_common::fauna::band::BandNews;
use brickstead_common::goals::{GOALS, Progress};
use brickstead_common::lattice::SectionPos;
use brickstead_common::pack::{self, Held};
use brickstead_common::protocol::{
    ClientEnd, ClientMsg, Crash, Disconnected, EditOp, HandLight, Holding, Kept, PlayerState,
    Posture, Ride, ServerMsg, Sighting, Weigh, sighted_every,
};
use brickstead_common::rules::Rules;
use brickstead_common::shape::{BrickKind, ShapeRegistry};
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::health::{self, Harm};
use brickstead_common::weather::Forced;
use brickstead_worldgen::GEN_VERSION;
use glam::DVec3;
use web_time::Instant;

use crate::avatar::Stance;
use crate::packs::Piece;
use crate::terrain::{Terrain, TerrainEvent};

#[cfg(not(target_arch = "wasm32"))]
mod hosting;
#[cfg(not(target_arch = "wasm32"))]
mod natpmp;
mod places;
mod room;
#[cfg(not(target_arch = "wasm32"))]
mod router;
mod running;
mod says;
mod who;
mod works;

#[cfg(not(target_arch = "wasm32"))]
use hosting::{Guests, Lan};
#[cfg(target_arch = "wasm32")]
use who::player_id;

/// How long terrain must stay idle before it counts as loaded (the server
/// streams over several ticks, so a single idle frame proves little).
const SETTLE: Duration = Duration::from_millis(500);

/// Movement within a section is reported at most this often.
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

/// How quickly drawn players catch up with reported positions, per second:
/// those who are near, told of every tenth of one. (Others as much slower as
/// they're told of less often.)
const PLAYER_EASE: f64 = 12.0;

/// How high a seated driver's eye is above the seat.
pub const SEATED_EYE: f64 = 30.0;
/// How far (units) from where they're said to be the seat of someone who
/// drives is looked for: what they drive may be a good way on already.
const SEAT_NEAR: f64 = 500.0;
/// As near as this it's theirs: there's no room for another so near.
const SEAT_THERE: f64 = 15.0;

/// Of the animals, from the server, and where those that moved are now.
pub type AnimalNews = (
    brickstead_common::fauna::News,
    Vec<(u16, brickstead_common::fauna::Place)>,
);

pub struct Session {
    /// `None` only while dropping.
    end: Option<ClientEnd>,
    /// Singleplayer: nobody else is in it.
    is_own: bool,
    /// How the ticks of a server of ours go.
    pace: brickstead_server::pace::Shown,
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
    held: Option<(Holding, HandLight, Instant)>,
    /// How we said we hold ourselves.
    posed: Posture,
    /// Other players: where the server says they are, and where they are
    /// drawn, easing towards that.
    players: HashMap<u32, (PlayerState, (DVec3, f32, f32))>,
    /// Which constructs those who drive sit in, and where in them, as
    /// they were built.
    seats: HashMap<u32, (u32, DVec3)>,
    /// What players are called.
    names: HashMap<u32, String>,
    /// Why the server hung up on us, if it said.
    ended: Option<String>,
    last_update: Option<Instant>,
    /// Number of the last edit sent.
    next_seq: u32,
    /// Edits the server hasn't said it's settled up for, and those it's
    /// refused, till they're taken.
    asked: Vec<Asked>,
    refused: Vec<EditOp>,
    idle_since: Option<Instant>,
    /// The round of meshing since which all that changed must have been shown
    /// for that (`Terrain::is_shown`).
    shown_from: u32,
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
    weather: Option<(f64, Option<brickstead_common::weather::Forced>, Instant)>,
    /// Chat lines from the server, until the app takes them.
    chat: room::Pile<String>,
    /// How many bytes it's said since all that's kept was counted.
    uncounted: usize,
    counted: Option<Instant>,
    /// Disturbances of the water from the server, until the app takes
    /// them (`waves.rs`).
    waves: room::Pile<Vec<brickstead_common::protocol::Push>>,
    /// What the server's said of the animals, till it's taken.
    animals: room::Pile<AnimalNews>,
    /// What it's said of shoals.
    bands: room::Pile<BandNews>,
    /// The line they've cast.
    line: Option<Line>,
    /// Where it said they were (what it says next goes by that).
    animals_known: brickstead_common::fauna::Known,
    /// How an animal's just shoved us, till it's taken.
    shove: Option<DVec3>,
    /// The world's rules, and in survival what we carry, how many half
    /// hearts we have, and what's hurt us, till it's taken.
    rules: Rules,
    bag: Bag,
    /// The same as the server last said, if it has.
    bag_told: Option<Bag>,
    halves: u8,
    /// How far we've got with goals, and those reached, till they're taken.
    goals: Progress,
    reached: Vec<usize>,
    harms: Vec<Harm>,
    crashes: Vec<Crash>,
    bolts: Vec<brickstead_common::fauna::Bolt>,
    blows: room::Pile<brickstead_common::fauna::Blows>,
    pub empty_rifles: [bool; 2],
    pub shots: Vec<Shot>,
    /// What others have fired of the packs' things.
    pub fired: Vec<Fired>,
    /// Those of ours the server says are too hot.
    pub spent: Vec<u8>,
    /// The packs' things, and whether they're new.
    things: Vec<Held>,
    /// Sounds their mods may make, and those that are to be heard.
    sounds: Vec<pack::Sounds>,
    pub made: Vec<(u8, DVec3)>,
    things_new: bool,
    pieces: Vec<Piece>,
    /// Where the server's put us, till it's taken.
    put: Option<DVec3>,
    /// Bags lying about where somebody died.
    dropped: Vec<DVec3>,
    /// The vehicle we're driving, if any.
    riding: Option<Ride>,
    /// What the menus for running a game go by.
    pub desk: running::Desk,
    /// What we're building much at once.
    pub works: works::Works,
    /// The world's seed, once joined.
    seed: Option<u64>,
    /// Which world this is, for `/report`: its name, or the server joined.
    place: String,
    /// The key of the server joined, which it has proved to have. None yet, or
    /// it's no other's.
    pub server: Arc<OnceLock<Key>>,
}

/// Where a shot went, and what it hit. (Of nobody else, it's the player's.)
pub struct Shot {
    pub who: Option<u32>,
    pub from: DVec3,
    pub to: DVec3,
    pub hit: brickstead_common::protocol::Impact,
    /// What of the packs' things fired it, or else it was a rifle.
    pub of: Option<u8>,
}

/// A bolt's on its way, of somebody else's.
pub struct Fired {
    pub who: u32,
    pub thing: u8,
    pub from: DVec3,
    pub dir: DVec3,
}

/// An edit of ours, on its way.
struct Asked {
    seq: u32,
    op: EditOp,
    answered: bool,
}

impl Asked {
    /// The piece it builds, if that's what it does.
    fn builds(&self, reg: &ShapeRegistry) -> Option<BrickKind> {
        match self.op {
            EditOp::Place(w) => Some(w.brick(reg)?.kind),
            _ => None,
        }
    }
}

/// Said on joining a server that nothing vouches for. From then on it's known.
#[cfg(not(target_arch = "wasm32"))]
const STRANGER: &str = "This is your first time on this server, and the public list doesn't say \
     whose it is, so the game can't tell if it's the right one. To be sure, ask whoever runs it \
     for the address with its key.";

impl Session {
    /// No game: the menus show over an empty sky.
    pub fn idle() -> Self {
        Self::blank(None)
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
    pub(crate) fn blank(end: Option<ClientEnd>) -> Self {
        Self {
            end,
            is_own: false,
            pace: Default::default(),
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
            seats: HashMap::new(),
            names: HashMap::new(),
            ended: None,
            last_update: None,
            next_seq: 0,
            asked: Vec::new(),
            refused: Vec::new(),
            idle_since: None,
            shown_from: 0,
            started: Some(Instant::now()),
            spawn: None,
            kept: None,
            day: None,
            weather: None,
            chat: Default::default(),
            uncounted: 0,
            counted: None,
            waves: Default::default(),
            animals: Default::default(),
            bands: Default::default(),
            line: None,
            animals_known: Default::default(),
            shove: None,
            rules: Rules::default(),
            bag: Bag::default(),
            bag_told: None,
            halves: health::MOST,
            goals: Progress::default(),
            reached: Vec::new(),
            harms: Vec::new(),
            crashes: Vec::new(),
            bolts: Vec::new(),
            blows: Default::default(),
            empty_rifles: [false; 2],
            shots: Vec::new(),
            fired: Vec::new(),
            spent: Vec::new(),
            things: Vec::new(),
            sounds: Vec::new(),
            made: Vec::new(),
            things_new: false,
            pieces: Vec::new(),
            put: None,
            dropped: Vec::new(),
            riding: None,
            desk: Default::default(),
            works: Default::default(),
            seed: None,
            place: String::new(),
            server: Default::default(),
        }
    }

    /// How the server's ticks are going, if it's ours.
    pub fn pace(&self) -> Option<brickstead_server::pace::Pace> {
        self.pace.lock().expect("lock poisoned").clone()
    }

    /// Play `world` here, its server running alongside.
    pub fn singleplayer(world: &crate::worlds::WorldInfo) -> Self {
        // In the browser the server has a worker of its own.
        #[cfg(target_arch = "wasm32")]
        {
            let pace = brickstead_server::pace::Shown::default();
            let mut s = Self::over(crate::web::server::start(world, pace.clone()));
            s.pace = pace;
            s.place = format!("\"{}\"", world.name);
            s.is_own = true;
            s
        }
        #[cfg(not(target_arch = "wasm32"))]
        Self::hosting(world)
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
    pub fn connect(
        url: &str,
        key: Option<Key>,
        cert: Option<CertHash>,
        password: Option<String>,
    ) -> Self {
        let known = crate::net::servers::known(url);
        let (key, cert) = (key.or(known.0), cert.or(known.1));
        let server = Arc::new(OnceLock::new());
        let proved = server.clone();
        let end = crate::web::net::connect(url.to_owned(), key, cert, password, proved);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })
        .expect("the pump holds the other end");
        let mut s = Self::blank(Some(end));
        s.server = server;
        s.place = format!("the server at {url}");
        s
    }

    /// Join the server at `url` (`https://host:port`): the one with the key
    /// `key`, or else whichever we met there before, or else the one the public
    /// list has there. If that's nobody, whoever is there is taken for it, but
    /// said to be a stranger. Its TLS certificate must have the SHA-256 `cert`,
    /// if given. `password` is what was typed in for it, or else it's what let
    /// us in before.
    /// Blocks until joined.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn connect(
        url: &str,
        key: Option<Key>,
        cert: Option<CertHash>,
        password: Option<String>,
    ) -> anyhow::Result<Self> {
        use crate::net::online;
        use brickstead_server::net;
        // (There's nobody in between on this computer.)
        let here = ["localhost", "127.0.0.1", "[::1]"]
            .iter()
            .any(|h| url.starts_with(&format!("https://{h}:")));
        let known = key.or(crate::net::servers::known(url).0);
        let target = net::Target {
            url: url.to_owned(),
            key: known.or_else(|| (!here).then(|| online::public_key_at(url)).flatten()),
            cert,
        };
        let stranger = target.key.is_none() && cert.is_none() && !here;
        // Only waited for if there's no joining without: the hub
        // may be slow, or away.
        let mut renewing = None;
        if crate::net::profile::with(|p| p.has_run_out()) {
            renewing = online::fetch_account_now().err();
        } else if crate::net::profile::with(|p| p.is_stale()) {
            online::fetch_account(|_| {});
        }
        if let Some(err) = &renewing {
            log::warn!("couldn't refresh the account: {err}");
        }
        let kept = || crate::net::servers::password_of(&target.key?);
        let password = password.or_else(kept);
        let login = crate::net::profile::with(|p| net::Login {
            identity: p.identity.clone(),
            name: p.name().into(),
            hub: p.hub().map(Into::into),
            account: p.certificate(),
            password: password.clone(),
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
            .map_err(|_| anyhow::anyhow!("no answer from {url}"))?
            .map_err(|err| match err.downcast_ref() {
                Some(e) => anyhow::anyhow!(online::why_not(e, renewing.as_deref())),
                None => err,
            })?;
        let met = crate::net::servers::Saved::new(
            &brickstead_common::hub::one_line(&joined.status.name, 48),
            url.trim_start_matches("https://"),
            Some(joined.server),
            None,
        );
        crate::net::servers::remember(met.with_password(password));
        joined.end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })?;
        log::info!("joined {url}");
        let mut s = Self::blank(Some(joined.end));
        s.server = Arc::new(joined.server.into());
        s.runtime = Some((runtime, joined.task));
        if stranger {
            s.chat.add(STRANGER.into(), STRANGER.len(), room::LINES);
        }
        s.place = format!("the server at {url}");
        Ok(s)
    }

    pub fn update(
        &mut self,
        cam: DVec3,
        facing: (f32, f32),
        (holding, light, posture): (Holding, HandLight, Posture),
        emit: impl FnMut(TerrainEvent),
    ) -> Result<(), Disconnected> {
        let result = self.go_on(cam, facing, (holding, light, posture), emit);
        if result.is_err() && self.ended.is_none() {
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
        (holding, light, posture): (Holding, HandLight, Posture),
        mut emit: impl FnMut(TerrainEvent),
    ) -> Result<(), Disconnected> {
        if self.end.is_none() {
            return Ok(());
        }
        let now = Instant::now();
        let since = self.last_update.map_or(Duration::ZERO, |t| now - t);
        let dt = since.as_secs_f64().min(0.25);
        self.last_update = Some(now);

        self.tell(cam, (yaw, pitch), (holding, light, posture), now)?;
        for (id, (target, shown)) in &mut self.players {
            let pace = PLAYER_EASE / sighted_every(target.pos.distance(cam), holding) as f64;
            let ease = 1.0 - (-dt * pace).exp();
            if !self.seats.contains_key(id) {
                shown.0 += (target.pos - shown.0) * ease;
            }
            shown.1 += angle_between(shown.1, target.yaw) * ease as f32;
            shown.2 += (target.pitch - shown.2) * ease as f32;
        }

        let hears = room::hears(since, self.started.is_none());
        let start = Instant::now();
        while let Some(msg) = self.end().try_recv()? {
            if let Some(what) = self.too_much(&msg) {
                return Err(self.leave_for(what));
            }
            self.hear(msg, &mut emit)?;
            if start.elapsed() > hears {
                break;
            }
        }

        if let Some(what) = self.grown_too_much() {
            return Err(self.leave_for(what));
        }

        if let Some(t) = &mut self.terrain {
            t.update(cam, &mut emit);
            for msg in t.take_outbox() {
                self.end
                    .as_ref()
                    .expect("connected until dropped")
                    .send(msg)?;
            }
            if t.is_shown(self.shown_from) {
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

    #[cfg(test)]
    pub fn skip_loading(&mut self) {
        self.started = None;
    }

    /// Tell the server where we are, which way we look and what's in hand,
    /// if that's changed and it's time.
    fn tell(
        &mut self,
        cam: DVec3,
        (yaw, pitch): (f32, f32),
        (holding, light, posture): (Holding, HandLight, Posture),
        now: Instant,
    ) -> Result<(), Disconnected> {
        // Report a new section at once (it decides what's streamed), other
        // movement at most every REPORT_INTERVAL.
        let section = |p: DVec3| SectionPos::containing(p.floor().as_i64vec3());
        let posed = self.posed != posture;
        if posed {
            // (Before where the eye is, which goes with it.)
            self.end().send(ClientMsg::Pose(posture))?;
            self.posed = posture;
        }
        // (Not before we've been put where we are: the server would have us
        // here instead.)
        let placed = self.terrain.is_some() && self.spawn.is_none();
        let report = match self.reported {
            _ if !placed => false,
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
            None => (holding, light) != Default::default(),
            Some((_, l, _)) if l != light => true,
            Some((h, _, t)) => {
                h != holding
                    && (matches!(holding, Holding::Rifle { .. } | Holding::Given { .. })
                        || std::mem::discriminant(&h) != std::mem::discriminant(&holding)
                        || now - t >= REPORT_INTERVAL)
            }
        };
        if held {
            self.end().send(ClientMsg::Hold(holding, light))?;
            self.held = Some((holding, light, now));
        }
        Ok(())
    }

    /// Take in what the server says.
    fn hear(
        &mut self,
        msg: ServerMsg,
        emit: &mut impl FnMut(TerrainEvent),
    ) -> Result<(), Disconnected> {
        let Some(msg) = places::within(msg).and_then(|msg| self.desk.hear(msg)) else {
            return Ok(());
        };
        let said = msg.room();
        match msg {
            // (Said once, to the hello. Each world has threads of its own.)
            ServerMsg::Welcome { .. } if self.terrain.is_some() => {
                log::error!("the server welcomed us again");
            }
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
                self.terrain = Some(Terrain::with(seed, &self.things));
                self.spawn = Some((spawn, yaw));
                self.kept = kept;
                self.day = Some((sane(day), Instant::now()));
            }
            // (In one's own world there's nobody to tell.)
            ServerMsg::Chat(line) if self.is_own && line.ends_with(" joined") => {}
            ServerMsg::Chat(mut line) => {
                line.truncate(line.floor_char_boundary(room::LINE));
                let room = line.len() + size_of::<String>();
                self.chat.add(line, room, room::LINES);
            }
            ServerMsg::Names(names) => {
                // (Those who left long ago.)
                if self.names.len() + names.len() > room::NAMES {
                    let players = &self.players;
                    self.names.retain(|id, _| players.contains_key(id));
                }
                for (id, mut name) in names.into_iter().take(room::NAMES) {
                    name.truncate(name.floor_char_boundary(room::NAME));
                    self.names.insert(id, name);
                }
            }
            ServerMsg::Kicked(why) => {
                self.ended = Some(why);
                return Err(Disconnected);
            }
            ServerMsg::Waves(pushes) => {
                self.waves.add(pushes, said, 1 << 10);
            }
            ServerMsg::Day(day) => self.day = Some((sane(day), Instant::now())),
            ServerMsg::Rules(rules) => self.rules = rules,
            ServerMsg::Bag(bag) => {
                self.bag_told = Some(bag);
                // (It's said after all the answers it goes by.)
                self.asked.retain(|a| !a.answered);
                self.count_bag();
            }
            ServerMsg::Health(halves, harm) => {
                self.halves = halves;
                if self.harms.len() < 1 << 6 {
                    self.harms.extend(harm);
                }
            }
            ServerMsg::Goals(all) => {
                self.goals = Progress::default();
                all.into_iter().for_each(|(k, n)| self.goals.hear(k, n));
            }
            ServerMsg::Goal(k, kept, done) => {
                self.goals.hear(k, kept);
                if done && (k as usize) < GOALS.len() && self.reached.len() < GOALS.len() {
                    self.reached.push(k as usize);
                }
            }
            ServerMsg::Place(at) => self.put = Some(at),
            ServerMsg::Dropped(all) => self.dropped = all,
            ServerMsg::Weather { secs, forced } => {
                let forced = forced.map(|f| Forced {
                    x: sane(f.x),
                    z: sane(f.z),
                    since: sane(f.since),
                    ..f
                });
                self.weather = Some((sane(secs), forced, Instant::now()));
            }
            ServerMsg::Riding(ride) => self.riding = ride,
            ServerMsg::Crash(c) => {
                if self.crashes.len() > 1 << 8 {
                    self.crashes.clear();
                }
                self.crashes.push(c);
            }
            // (Nobody's drawing: those are long gone.)
            ServerMsg::Bolt(b) => {
                if self.bolts.len() > 1 << 8 {
                    self.bolts.clear();
                }
                self.bolts.push(b);
            }
            ServerMsg::EmptyRifle(skin) => self.empty_rifles[skin as usize] = true,
            ServerMsg::Packs(things) => return self.take_packs(things),
            ServerMsg::PackSounds(sounds) => match pack::checked_sounds(&sounds) {
                Ok(()) => (self.sounds, self.things_new) = (sounds, true),
                Err(why) => log::error!("the packs' sounds can't be taken: {why}"),
            },
            msg @ (ServerMsg::Shot { .. }
            | ServerMsg::Fired { .. }
            | ServerMsg::Spent(_)
            | ServerMsg::Sound { .. }
            | ServerMsg::Piece { .. }) => self.hear_fired(msg),
            ServerMsg::Blows(b) => {
                self.blows.add(b, said, 1 << 6);
            }
            ServerMsg::Shove(v) => self.shove = Some(glam::Vec3::from_array(v).as_dvec3()),
            ServerMsg::Animals(news) => {
                let (mut moves, sense) = self.animals_known.read(&news);
                moves.retain(|(_, p)| places::there(p.at()));
                if !sense {
                    log::error!("animals' moves that make no sense");
                }
                // (What's missed if nobody takes them is moves of animals not
                // known, which is no harm.)
                let room = said + size_of_val(&moves[..]);
                self.animals.add((news, moves), room, 1 << 12);
            }
            ServerMsg::Bands(news) => {
                // (What's new of those not known is let be, and they come
                // again when somebody's gone and back.)
                self.bands.add(news, said, 1 << 12);
            }
            ServerMsg::Line(line) => self.line = line,
            ServerMsg::Players(news) => {
                for id in news.gone {
                    self.players.remove(&id);
                }
                for p in news.here.iter().map(Sighting::state) {
                    let new = (p, (p.pos, p.yaw, p.pitch));
                    self.players.entry(p.id).or_insert(new).0 = p;
                }
            }
            ServerMsg::Progress(p) => self.works.hear(p),
            ServerMsg::Edits {
                section,
                from_version,
                ops,
            } => {
                for (from_version, op) in (from_version..).zip(ops) {
                    let edit = ServerMsg::Edit {
                        section,
                        from_version,
                        op,
                        seq: None,
                    };
                    self.hear(edit, emit)?;
                }
            }
            msg => match &mut self.terrain {
                Some(t) => {
                    let (seq, refused) = match msg {
                        ServerMsg::Edit { seq, .. } => (seq, false),
                        ServerMsg::Rejected { seq } => (Some(seq), true),
                        _ => (None, false),
                    };
                    t.handle(msg, emit);
                    if let Some(seq) = seq {
                        self.answered(seq, refused);
                    }
                }
                None => log::warn!("message before welcome: {msg:?}"),
            },
        }
        Ok(())
    }

    /// What's fired, and the files of what packs have to fire.
    fn hear_fired(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Shot {
                who,
                from,
                to,
                hit,
                of,
            } => {
                if self.shots.len() < 128
                    && from.distance(to) <= brickstead_common::protocol::SHOT_RANGE + 1.0
                {
                    self.shots.push(Shot {
                        who,
                        from,
                        to,
                        hit,
                        of,
                    });
                }
            }
            ServerMsg::Piece { of, at, all, bytes } => {
                // (They come one at a time, as they're asked for.)
                if self.pieces.len() < 128 {
                    self.pieces.push(Piece { of, at, all, bytes });
                }
            }
            ServerMsg::Fired {
                who,
                thing,
                from,
                dir,
            } => {
                if let Some(dir) = dir.try_normalize().filter(|_| self.fired.len() < 128) {
                    self.fired.push(Fired {
                        who,
                        thing,
                        from,
                        dir,
                    });
                }
            }
            ServerMsg::Spent(thing) if self.spent.len() < 8 => self.spent.push(thing),
            ServerMsg::Sound { which, at } if self.made.len() < 64 => self.made.push((which, at)),
            _ => {}
        }
    }

    /// The server's packs have these things.
    fn take_packs(&mut self, things: Vec<Held>) -> Result<(), Disconnected> {
        let same = |a: &Held, b: &Held| a.name == b.name && a.recipe == b.recipe;
        let wrong = match pack::checked(&things) {
            Err(why) => Some(format!("this server has packs the game can't take: {why}")),
            // (The world's made with them by then.)
            Ok(())
                if self.terrain.is_some()
                    && (things.len() != self.things.len()
                        || !things.iter().zip(&self.things).all(|(a, b)| same(a, b))) =>
            {
                Some("this server has other packs now: join again".into())
            }
            Ok(()) => None,
        };
        if wrong.is_some() {
            self.ended = wrong;
            return Err(Disconnected);
        }
        (self.things, self.things_new) = (things, true);
        Ok(())
    }

    /// The packs' things, if they've changed since last asked.
    pub fn take_things(&mut self) -> Option<(Vec<Held>, Vec<pack::Sounds>)> {
        let new = std::mem::take(&mut self.things_new);
        new.then(|| (self.things.clone(), self.sounds.clone()))
    }

    pub fn take_pieces(&mut self) -> Vec<Piece> {
        std::mem::take(&mut self.pieces)
    }

    /// Ask for a file of the packs'.
    pub fn want(&self, of: pack::Hash) {
        self.send(ClientMsg::Want(of));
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

    pub fn terrain_mut(&mut self) -> Option<&mut Terrain> {
        self.terrain.as_mut()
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

    /// Whether we only look on, and can't touch anything.
    pub fn looks_on(&self) -> bool {
        self.is_playing() && self.terrain.is_some() && self.rules.spectator()
    }

    /// What we carry.
    pub fn bag(&self) -> &Bag {
        &self.bag
    }

    /// The same, once the server's said.
    pub fn bag_told(&self) -> Option<&Bag> {
        self.bag_told.as_ref().map(|_| &self.bag)
    }

    /// The bag as the server last said, less what's gone into what it hadn't
    /// heard of by then: or with the network slow there'd seem to be more
    /// than there is, and what's built of it be refused.
    fn count_bag(&mut self) {
        let (Some(told), Some(t)) = (&self.bag_told, &self.terrain) else {
            return;
        };
        self.bag = told.clone();
        for b in self.asked.iter().filter_map(|a| a.builds(t.registry())) {
            self.bag.spend(t.registry(), b);
        }
    }

    /// The server's answered edit `seq`.
    fn answered(&mut self, seq: u32, refused: bool) {
        let Some(k) = self.asked.iter().position(|a| a.seq == seq) else {
            return;
        };
        self.asked[k].answered = true;
        if refused {
            self.refused.push(self.asked[k].op);
        }
        // (There's no bag said in a creative world.)
        if !self.rules.survival() {
            self.asked.remove(k);
        }
    }

    /// Edits of ours that were refused since last asked.
    pub fn take_refused(&mut self) -> Vec<EditOp> {
        std::mem::take(&mut self.refused)
    }

    /// How many half hearts we have left.
    pub fn halves(&self) -> u8 {
        self.halves
    }

    /// What foes have thrown since last asked.
    pub fn take_bolts(&mut self) -> Vec<brickstead_common::fauna::Bolt> {
        std::mem::take(&mut self.bolts)
    }

    /// Foes' blows since last asked.
    pub fn take_blows(&mut self) -> brickstead_common::fauna::Blows {
        let mut all = brickstead_common::fauna::Blows::default();
        for b in self.blows.take() {
            all.fell.extend(b.fell);
            all.gave.extend(b.gave);
        }
        all
    }

    pub fn take_crashes(&mut self) -> Vec<Crash> {
        std::mem::take(&mut self.crashes)
    }

    pub fn goals(&self) -> &Progress {
        &self.goals
    }

    /// The goals reached since that was last asked.
    pub fn take_reached(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.reached)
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

    /// What the server's said of the animals since last asked.
    pub fn take_animals(&mut self) -> Vec<AnimalNews> {
        self.animals.take()
    }

    pub fn take_bands(&mut self) -> Vec<BandNews> {
        self.bands.take()
    }

    /// The line they've cast, if it's out.
    pub fn line(&self) -> Option<Line> {
        self.line
    }

    /// How the sea's surface moves now, for who's in it.
    pub fn set_surface(&mut self, surface: crate::physics::Surface) {
        if let Some(t) = &mut self.terrain {
            t.surface = Some(surface);
        }
    }

    /// Where constructs are drawn now, for walking on them; and who drives
    /// one is drawn in its seat.
    pub fn constructs_drawn(&mut self, all: impl Iterator<Item = (u32, DVec3, glam::DQuat)>) {
        if let Some(t) = &mut self.terrain {
            for (id, offset, rot) in all {
                t.drawn_at(id, offset, rot);
            }
        }
        self.seat_players();
    }

    /// Put those who drive in the seats of what they drive. (Where they say
    /// they are comes late and now and then: they'd trail behind it. The
    /// server doesn't say what they drive, but it's the seat nearest them
    /// when they got in; or another's, if that's where they say they sit.)
    fn seat_players(&mut self) {
        let Some(t) = &self.terrain else {
            return;
        };
        let players = &self.players;
        self.seats.retain(|id, seat| {
            players.get(id).is_some_and(|p| p.0.seated) && t.on_construct(seat.0, seat.1).is_some()
        });
        for (&id, (said, shown)) in &mut self.players {
            if !said.seated {
                continue;
            }
            let free = |k: u32| {
                self.riding.is_none_or(|r| r.id != k) && self.seats.values().all(|s| s.0 != k)
            };
            let sits = said.pos - DVec3::Y * SEATED_EYE;
            let known = self.seats.get(&id).copied();
            let there = |s: &(u32, DVec3)| {
                (t.on_construct(s.0, s.1)).is_some_and(|(at, _)| at.distance(sits) < SEAT_THERE)
            };
            let seat = match known {
                Some(seat) if there(&seat) => known,
                Some(_) => t.seat_by(sits, SEAT_THERE, free).or(known),
                None => t.seat_by(sits, SEAT_NEAR, free),
            };
            if let Some(seat) = seat
                && let Some((at, _)) = t.on_construct(seat.0, seat.1)
            {
                self.seats.insert(id, seat);
                shown.0 = at + DVec3::Y * SEATED_EYE;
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
        let asked = Asked {
            seq,
            op,
            answered: false,
        };
        // Taken out of the bag before the server says so.
        if self.rules.survival()
            && let Some(kind) = asked.builds(t.registry())
        {
            self.bag.spend(t.registry(), kind);
        }
        self.asked.push(asked);
        self.send(ClientMsg::Edit(seq, op));
        true
    }

    /// The vehicle we're driving, if any.
    pub fn riding(&self) -> Option<Ride> {
        self.riding
    }

    /// Which world this is: its name, or the server joined.
    pub fn place(&self) -> &str {
        &self.place
    }

    /// The world's seed, once joined.
    pub fn seed(&self) -> Option<u64> {
        self.seed
    }

    /// Chat lines that arrived since the last call.
    pub fn take_chat(&mut self) -> Vec<String> {
        self.chat.take()
    }

    /// Disturbances of the water that arrived since the last call.
    pub fn take_waves(&mut self) -> Vec<brickstead_common::protocol::Push> {
        self.waves.take().concat()
    }

    /// Wait for terrain to settle again before `is_loaded` (after an edit).
    pub fn settle_again(&mut self) {
        self.idle_since = None;
        self.shown_from = self.terrain.as_ref().map_or(0, |t| t.round());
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
                light: p.light,
                posture: p.posture,
                kit: p.kit,
                grips: self.grips(p.holding),
            };
            (id, at)
        })
    }

    /// How what's held so is held, if it's of a pack.
    pub fn grips(&self, holding: Holding) -> Option<pack::Grips> {
        let Holding::Given { thing, .. } = holding else {
            return None;
        };
        self.things.get(thing as usize).map(|t| t.grips)
    }

    /// What player `id` is called.
    pub fn name(&self, id: u32) -> String {
        let name = self.names.get(&id).cloned();
        name.unwrap_or_else(|| format!("player {id}"))
    }

    /// Time of day as a fraction (0 midnight, 0.5 noon), once joined.
    pub fn day(&self) -> Option<f64> {
        self.day.map(|(day, at)| {
            day + at.elapsed().as_secs_f64() / brickstead_common::protocol::DAY_SECONDS
        })
    }

    /// The weather clock now and the weather forced everywhere, once
    /// joined.
    pub fn weather(&self) -> Option<crate::weather::Clock> {
        self.weather
            .map(|(secs, forced, at)| (secs + at.elapsed().as_secs_f64(), forced))
    }

    /// What the player kept from their last visit, once (with the spawn).
    pub fn take_kept(&mut self) -> Option<Kept> {
        self.kept.take()
    }

    /// The spawn point (and facing, for a returning player), once, when the
    /// server has sent it.
    pub fn take_spawn(&mut self) -> Option<(DVec3, Option<f32>)> {
        self.spawn.take()
    }

    /// All the land there's to see has come once.
    pub fn has_loaded(&self) -> bool {
        self.terrain.is_some() && self.started.is_none()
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
    }
}

/// A time or a place for the weather, as a server says it: some centuries or
/// light seconds off at most, which reckoning with it can take.
pub(crate) fn sane(x: f64) -> f64 {
    const MOST: f64 = 1e10;
    if x.is_finite() {
        x.clamp(-MOST, MOST)
    } else {
        0.0
    }
}

/// The signed turn from angle `a` to angle `b`, the short way round.
fn angle_between(a: f32, b: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (b - a + tau / 2.0).rem_euclid(tau) - tau / 2.0
}

#[cfg(test)]
mod joining;
#[cfg(test)]
mod tests;
