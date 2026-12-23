//! The authoritative game server (§7). The same code runs as the dedicated
//! server and, in-process, behind singleplayer.
//!
//! For each client it streams the columns around the client's position,
//! nearest first: `Pristine` for sections exactly as generated (it never
//! generates terrain just to stream it), `Full` for modified ones. It
//! applies edits to its own copy of the world, tells every client that
//! has the section, and saves modified sections to region files.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, I64Vec3};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};
use superbrick_common::layer::Slab;
use superbrick_common::protocol::{self, Kept, PlayerId};
use superbrick_common::quick::{Map, Set};
use superbrick_common::rules::Rules;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::weather::Forced;
use superbrick_common::world::Brick;
use superbrick_common::world::World;
use superbrick_worldgen::WorldGen;

pub mod access;
mod admin;
mod ahead;
mod apart;
mod beds;
#[cfg(not(target_arch = "wasm32"))]
pub mod behind;
mod berths;
#[cfg(not(target_arch = "wasm32"))]
pub mod config;
pub mod fauna;
mod grid;
mod ground;
#[cfg(not(target_arch = "wasm32"))]
pub mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod lan;
#[cfg(not(target_arch = "wasm32"))]
pub mod listing;
#[cfg(not(target_arch = "wasm32"))]
pub mod net;
mod physics;
mod tearing;

use access::Access;
pub use admin::Lookup;
use physics::Physics;

mod clock;
mod commands;
mod constructs;
mod crew;
mod driving;
mod edits;
mod flow;
mod gusts;
mod landing;
mod players;
mod power;
mod rotor;
mod rules;
mod saving;
mod sections;
mod streaming;
mod sun;
mod survival;
mod wildlife;

use constructs::Construct;
use players::Client;
pub use saving::Saves;
use saving::{
    CLOCK_FILE, CLOCK_MAGIC, CONSTRUCTS_FILE, CONSTRUCTS_MAGIC, PLAYERS_FILE, PLAYERS_MAGIC,
    SIGNALS_FILE, SIGNALS_MAGIC, SavedClock, SavedConstructs, SavedPlayer, SavedSignals, Seen,
    migrate, read_saved,
};

/// How high above the ground players spawn, in lattice units (5 bricks).
pub const SPAWN_HEIGHT: i64 = 60;

/// Server tick rate.
pub const TICK_HZ: u32 = 30;
/// How long `/weather` forces the weather, in seconds.
const FORCED_SECS: u64 = 300;

/// A player may chat at most once in this many ticks.
const CHAT_TICKS: u64 = 10;

/// Player positions go out at most this often, in ticks (10 Hz).
const PLAYERS_INTERVAL: u64 = 3;
/// Columns are streamed within this radius (sections, horizontal). Clients
/// mesh one less, since a section needs all its neighbours.
pub const STREAM_RADIUS: i32 = 7;
/// How far (units) up or down from a layer (`superbrick_common::layer::Layer`) a player is
/// sent it.
pub const STREAM_HEIGHT: f64 = 4.0 * SECTION_SIZE as f64;
/// The least a client can ask for instead (`ClientMsg::Reach`).
pub const LEAST_RADIUS: i32 = 4;
/// Columns are forgotten beyond this radius, or as far past a client's own.
pub const FORGET_RADIUS: i32 = STREAM_RADIUS + 1;
/// Columns whose heights are found ahead of streaming them, per client.
const SURVEYED_AHEAD: usize = 48;
/// Sections sent per client per tick.
const SECTIONS_PER_TICK: usize = 1024;
/// Modified sections are saved at least this often, in ticks.
const SAVE_INTERVAL: u64 = 5 * TICK_HZ as u64;

pub struct Server {
    seed: u64,
    rules: Rules,
    /// Whether the world's own, not those of one without any.
    has_rules: bool,
    /// What players carry, and how they are.
    lives: survival::Lives,
    /// Added to the time of day by `/time`.
    day_shift: f64,
    /// The weather forced by `/weather`, until a tick.
    forced: Option<(Forced, u64)>,
    reg: ShapeRegistry,
    wg: Arc<WorldGen>,
    saves: Option<Box<dyn Saves>>,
    clients: Vec<Client>,
    /// Column bounds cache, (lo, hi) in sections.
    columns: Map<Slab, (i32, i32)>,
    /// The lowest and highest sections changed in each slab, cached.
    built: Map<Slab, Option<(i32, i32)>>,
    /// The server's copy of the sections edits have needed so far.
    world: World,
    /// Sections in `world` (it only stores non-empty ones).
    loaded: Set<SectionPos>,
    /// Sections that differ from what the generator makes.
    modified: Set<SectionPos>,
    /// Modified sections not saved since their last change.
    unsaved: Set<SectionPos>,
    ticks: u64,
    times: superbrick_common::times::Steps,
    next_id: u32,
    /// Falling bodies of bricks, until they land.
    constructs: Vec<Construct>,
    next_construct: u32,
    /// Whether the constructs changed since they were last saved.
    constructs_unsaved: bool,
    /// Power and logic: which lamps and light pipes are lit.
    grid: grid::Grid,
    /// Signals changed since they were last saved.
    signals_unsaved: bool,
    /// Gaps water may flow into.
    flow: flow::Flow,
    physics: Physics,
    /// Where every player that has visited was last.
    seen: HashMap<PlayerId, Seen>,
    /// What else players keep (`Kept`), as their clients last said.
    kept: HashMap<PlayerId, Kept>,
    /// `seen` or `kept` changed since it was last saved.
    seen_unsaved: bool,
    /// Turntables that couldn't turn what's on them, and when to look
    /// again (a tick).
    stuck: Map<I64Vec3, u64>,
    /// Who may join, and who's an op.
    pub access: Access,
    pub max_players: usize,
    /// Finds accounts by name, on a server that takes them.
    pub lookup: Option<Lookup>,
    lookups: Vec<admin::Pending>,
    /// Makes terrain before it's needed, if it may.
    ahead: Option<ahead::Ahead>,
    /// The animals about.
    pub fauna: fauna::Fauna,
    /// How often each slab has changed, for the animals' map of it.
    changes: Map<Slab, u32>,
    /// The boats at jetties.
    berths: berths::Berths,
}

impl Server {
    pub fn new(seed: u64, mut saves: Option<Box<dyn Saves>>) -> Self {
        let reg = ShapeRegistry::builtin();
        let players: Vec<SavedPlayer> = read_saved(&mut saves, PLAYERS_FILE, PLAYERS_MAGIC, |s| {
            s.load_players()
        })
        .unwrap_or_default();
        let seen = players.iter().map(|p| (p.id, p.seen)).collect();
        let kept = players
            .into_iter()
            .filter_map(|p| Some((p.id, p.kept?)))
            .collect();
        let clock: Option<SavedClock> =
            read_saved(&mut saves, CLOCK_FILE, CLOCK_MAGIC, |s| s.load_clock());
        let pets = match saves.as_mut().map(|s| s.load_pets()) {
            Some(Err(err)) => {
                log::error!("reading pets: {err}");
                None
            }
            Some(Ok(pets)) => pets,
            None => None,
        };
        let rules = rules::load(saves.as_mut());
        let lives = survival::Lives::load(&mut saves);
        let mut constructs: SavedConstructs =
            read_saved(&mut saves, CONSTRUCTS_FILE, CONSTRUCTS_MAGIC, |s| {
                s.load_constructs()
            })
            .unwrap_or_default();
        migrate(&mut constructs.list, &constructs.shapes, &reg);
        let (saved, taken) = (constructs.list, constructs.taken);
        let signals: SavedSignals = read_saved(&mut saves, SIGNALS_FILE, SIGNALS_MAGIC, |s| {
            s.load_signals()
        })
        .unwrap_or_default();
        let lit_pipes: Map<I64Vec3, i8> = signals
            .pipes
            .into_iter()
            .map(|(p, l)| (I64Vec3::from_array(p), l))
            .collect();
        let fills: Map<I64Vec3, f32> = signals
            .batteries
            .into_iter()
            .map(|(p, f)| (I64Vec3::from_array(p), f))
            .collect();
        let mut physics = Physics::new(TICK_HZ);
        let constructs: Vec<Construct> = saved
            .into_iter()
            .filter_map(|s| {
                let bricks: Vec<Brick> = s.bricks.iter().filter_map(|w| w.brick(&reg)).collect();
                if bricks.is_empty() {
                    return None;
                }
                let centre = I64Vec3::from_array(s.centre);
                let body = physics.add_body(&reg, &bricks, centre, DVec3::ZERO, DVec3::ZERO);
                let rot = glam::DQuat::from_array(s.rot).normalize();
                physics.place_asleep(body, DVec3::from_array(s.at), rot);
                let rotor = s.rotor.map(|(hub, pivot, axis, angle, last)| rotor::Rotor {
                    hub: I64Vec3::from_array(hub),
                    pivot: I64Vec3::from_array(pivot),
                    axis,
                    angle,
                    last,
                });
                if rotor.is_some() {
                    physics.set_kinematic(body);
                } else {
                    // (It may have been held on its way down, or afloat.)
                    physics.hold_saved(body);
                }
                if !s.ropes.is_empty() {
                    physics.tie(body, berths::ties(&s.ropes, centre));
                }
                Some(Construct {
                    id: s.id,
                    bricks,
                    centre,
                    body,
                    asleep: true,
                    ride: None,
                    rotor,
                    cables: s.cables,
                    ropes: s.ropes,
                    berth: None,
                    crumb: None,
                    machine: None,
                    input: Default::default(),
                    lit: Vec::new(),
                    fills: s
                        .fills
                        .into_iter()
                        .map(|(p, f)| (I64Vec3::from_array(p), f))
                        .collect(),
                    levels: Vec::new(),
                    looks: Vec::new(),
                })
            })
            .collect();
        let mut constructs = constructs;
        for c in &mut constructs {
            c.levels = c.levels_now();
        }
        let next_construct = constructs.iter().map(|c| c.id).max().unwrap_or(0);
        Self {
            grid: grid::Grid::new(&reg, lit_pipes, fills),
            signals_unsaved: false,
            seen,
            kept,
            seen_unsaved: false,
            stuck: Map::default(),
            seed,
            has_rules: rules.is_some(),
            rules: rules.unwrap_or_default(),
            lives,
            wg: Arc::new(WorldGen::new(seed, &reg)),
            reg,
            saves,
            clients: Vec::new(),
            columns: Map::default(),
            built: Map::default(),
            world: World::new(),
            loaded: Set::default(),
            modified: Set::default(),
            unsaved: Set::default(),
            ticks: clock.map_or(0, |c| c.ticks),
            times: superbrick_common::times::Steps::new(
                "SUPERBRICK_TICK_TIMES",
                std::time::Duration::from_secs(10),
            ),
            day_shift: clock.map_or(0.0, |c| c.day_shift),
            forced: clock
                .and_then(|c| c.forced)
                .map(|(w, left)| (w.into(), clock.map_or(0, |c| c.ticks) + left)),
            next_id: 0,
            constructs,
            constructs_unsaved: false,
            flow: Default::default(),
            next_construct,
            physics,
            access: Access::default(),
            max_players: usize::MAX,
            lookup: None,
            lookups: Vec::new(),
            ahead: None,
            fauna: fauna::Fauna::new(seed, pets),
            changes: Map::default(),
            berths: berths::Berths::new(taken),
        }
    }

    /// Have threads make terrain before it's needed, so that ticks don't
    /// wait for it. (Not of itself: when exactly it's there then varies.)
    pub fn work_ahead(&mut self) {
        self.ahead = Some(ahead::Ahead::new(self.seed));
        self.fauna.on = true;
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.is_empty()
    }

    pub fn tick(&mut self) {
        self.ticks += 1;
        self.times.start();
        self.take_ahead();
        self.times.done("terrain");
        self.power();
        self.times.done("power");
        if self.forced.is_some_and(|(_, until)| self.ticks >= until) {
            self.forced = None;
            self.send_weather();
        }
        // Messages first, so streaming below already sees this tick's edits
        // and no client gets both new data and the edit that made it.
        for i in 0..self.clients.len() {
            while !self.clients[i].kicked {
                match self.clients[i].end.try_recv() {
                    Ok(Some(msg)) => self.handle(i, msg),
                    Ok(None) => break,
                    Err(protocol::Disconnected) => {
                        self.clients[i].gone = true;
                        let name = self.clients[i].name.clone();
                        log::info!("{name} left");
                        if self.clients[i].player.is_some() {
                            self.chat(format!("{name} left"));
                        }
                        break;
                    }
                }
            }
        }
        self.times.done("messages");
        for i in 0..self.clients.len() {
            self.stream(i);
        }
        self.times.done("streaming");
        let gone: Vec<u32> = self
            .clients
            .iter()
            .filter(|c| c.gone)
            .map(|c| c.id)
            .collect();
        for id in gone {
            self.release(id);
        }
        self.clients.retain(|c| !c.gone);
        self.live();
        self.finish_lookups();
        if self.ticks.is_multiple_of(berths::INTERVAL) {
            self.tend_berths();
        }
        self.times.done("players");
        self.turn_rotors();
        if self.ticks.is_multiple_of(grid::GATE_TICKS) {
            self.run_machines();
        }
        self.times.done("machines");
        self.step_constructs();
        self.clear_crumbs();
        self.times.done("constructs");
        self.taps();
        self.flow();
        self.times.done("water");
        if self.ticks.is_multiple_of(PLAYERS_INTERVAL) {
            self.send_players();
        }
        self.times.done("telling where");
        self.animals();
        self.times.done("animals");
        if self.ticks.is_multiple_of(SAVE_INTERVAL) {
            self.save();
            self.times.done("saving");
            self.unload_far();
            self.times.done("unloading");
        }
        if let Some(said) = self.times.end() {
            log::info!("ticks: {said}");
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Constructs are saved where they are; vehicles stop.
        let drivers: Vec<u32> = self
            .constructs
            .iter()
            .filter_map(|c| Some(c.ride.as_ref()?.client))
            .collect();
        for id in drivers {
            self.release(id);
        }
        self.constructs_unsaved = true;
        self.save();
    }
}

#[cfg(test)]
mod tests;
