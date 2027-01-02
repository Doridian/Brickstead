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

use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::{Mask, Slab};
use brickstead_common::protocol::{Kept, PlayerId};
use brickstead_common::quick::{Many, Map, Set};
use brickstead_common::rules::Rules;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::weather::Forced;
use brickstead_common::world::World;
use brickstead_worldgen::WorldGen;
use glam::I64Vec3;

pub mod access;
mod admin;
mod ahead;
mod angling;
mod apart;
mod away;
mod beams;
mod beds;
#[cfg(not(target_arch = "wasm32"))]
pub mod behind;
mod berths;
mod breakers;
#[cfg(not(target_arch = "wasm32"))]
pub mod config;
mod far;
pub mod fauna;
mod grid;
mod ground;
#[cfg(not(target_arch = "wasm32"))]
pub mod http;
#[cfg(not(target_arch = "wasm32"))]
pub mod lan;
#[cfg(not(target_arch = "wasm32"))]
pub mod listing;
mod lit;
#[cfg(not(target_arch = "wasm32"))]
pub mod metrics;
pub mod mods;
#[cfg(not(target_arch = "wasm32"))]
pub mod net;
mod old_void;
pub mod pace;
mod parked;
mod physics;
#[cfg(not(target_arch = "wasm32"))]
pub mod revoked;
mod tearing;

use access::Access;
pub use admin::Lookup;
use physics::Physics;

mod clock;
mod commands;
mod constructs;
mod crafts;
mod crew;
mod driving;
mod edits;
mod erupting;
mod falling;
mod flow;
mod foes;
mod gamemode;
mod giving;
mod goals;
mod gusts;
mod help;
mod landing;
mod lifted;
pub mod packs;
mod players;
mod plumbing;
mod post;
mod power;
mod quench;
mod rain;
pub mod road;
mod roster;
mod rotor;
mod rules;
mod running;
mod saving;
mod sections;
#[cfg(not(target_arch = "wasm32"))]
pub mod seed;
mod shots;
mod sluice;
mod staged;
mod strain;
mod streaming;
mod sun;
mod survival;
mod upkeep;
mod upright;
mod waiting;
mod wildlife;
mod wilds;
mod wings;
mod works;

use constructs::Construct;
use players::Client;
pub use saving::Saves;
use saving::{
    CLOCK_FILE, CLOCK_MAGIC, PLAYERS_FILE, PLAYERS_MAGIC, SavedClock, SavedPlayer, Seen,
    read_constructs, read_saved, read_signals,
};
pub use upkeep::Upkeep;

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
/// How far (units) up or down from a layer (`brickstead_common::layer::Layer`) a player is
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
/// Changed sections encoded, or read, to stream to clients per tick, for all
/// of them: that takes a third of a millisecond or so each.
const ENCODED_PER_TICK: usize = 24;
/// Modified sections are saved at least this often, in ticks.
const SAVE_INTERVAL: u64 = 5 * TICK_HZ as u64;
/// But up to so many later, till nothing's about to fall.
const FALLING: u64 = 60;

pub struct Server {
    seed: u64,
    rules: Rules,
    /// What it clears away of itself.
    upkeep: upkeep::Upkeep,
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
    shots: shots::Shots,
    packs: packs::Desk,
    mods: mods::Mods,
    /// Lights that changed far from somebody.
    untold: lit::Untold,
    /// Column bounds cache, (lo, hi) in sections.
    columns: Many<Slab, (i32, i32)>,
    /// Which sections of the deep have something to show, cached.
    shown: Many<Slab, Mask>,
    /// The lowest and highest sections changed in each slab, cached.
    built: Many<Slab, Option<(i32, i32)>>,
    /// The server's copy of the sections edits have needed so far.
    world: World,
    /// Sections in `world` (it only stores non-empty ones).
    loaded: Set<SectionPos>,
    /// Sections that differ from what the generator makes.
    modified: Set<SectionPos>,
    /// Modified sections not saved since their last change.
    unsaved: Set<SectionPos>,
    /// Changed sections as clients were sent them of late, and what each was
    /// (whether loaded, and its version); and how many were encoded this tick.
    blobs: Map<SectionPos, (streaming::Which, Vec<u8>)>,
    encoded: usize,
    ticks: u64,
    times: brickstead_common::times::Steps,
    /// Tells the game it runs in how ticks go.
    watch: Option<pace::Watch>,
    next_id: u32,
    /// Falling bodies of bricks, until they land.
    constructs: Vec<Construct>,
    /// Those nobody's near.
    away: away::Away,
    /// What's come loose and is yet to fall.
    falls: falling::Falls,
    /// Building much at once.
    works: works::Shared,
    /// Whether it's time to save.
    saving: bool,
    next_construct: u32,
    /// Whether the constructs changed since they were last saved.
    constructs_unsaved: bool,
    /// Power and logic: which lamps and light pipes are lit.
    grid: grid::Grid,
    /// The beams that lamps throw.
    beams: beams::Beams,
    /// The backrooms' circuits.
    breakers: breakers::Breakers,
    /// Lava out of volcanoes that isn't cold yet.
    hot: erupting::Hot,
    /// Signals changed since they were last saved.
    signals_unsaved: bool,
    /// Gaps water may flow into.
    flow: flow::Flow,
    rain: rain::Rain,
    plumber: plumbing::Plumber,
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
    /// A dedicated server's: the rules its settings set at each start.
    held: Option<Vec<String>>,
    /// Goes up when who's here, or by what rules, changes.
    comings: u64,
    /// The list of players, as last told.
    roster: roster::Roster,
    /// Makes terrain before it's needed, if it may.
    ahead: Option<ahead::Ahead>,
    /// The animals about.
    pub fauna: fauna::Fauna,
    /// How often each slab has changed, for the animals' map of it.
    changes: Map<Slab, u32>,
    /// What a dev run is to be shown.
    staged: Option<staged::Staged>,
    /// How what's changed looks from afar.
    far: far::Far,
    strains: strain::Strains,
    /// The boats at jetties.
    berths: berths::Berths,
    /// The thread that sends to players elsewhere, once there are any.
    post: Option<post::Post>,
}

impl Server {
    pub fn new(seed: u64, saves: Option<Box<dyn Saves>>) -> Self {
        Self::with_packs(seed, saves, packs::Packs::default())
    }

    /// The same with what `packs` add.
    pub fn with_packs(seed: u64, mut saves: Option<Box<dyn Saves>>, packs: packs::Packs) -> Self {
        let reg = ShapeRegistry::with(&packs.things);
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
        let ticks = clock.map_or(0, |c| c.ticks);
        let constructs = read_constructs(&mut saves, &reg, ticks);
        let away = saving::read_away(&mut saves, &constructs);
        let ids = constructs.list.iter().chain(away.all()).map(|c| c.id);
        let ids = ids.chain(constructs.left.iter().map(|l| l.0));
        let next_construct = ids.max().unwrap_or(0);
        let signals = read_signals(&mut saves);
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
        let mut grid = grid::Grid::new(&reg, lit_pipes, fills);
        grid.put_tanks((signals.tanks.into_iter()).map(|(p, a)| (I64Vec3::from_array(p), a)));
        let beams = beams::Beams::load(&mut saves);
        let breakers = breakers::Breakers::load(&mut saves, &reg);
        let hot = erupting::Hot::load(&mut saves);
        let mods = mods::Mods::load(&mut saves);
        let physics = Physics::new(TICK_HZ);
        let mut server = Self {
            grid,
            plumber: plumbing::Plumber::new(signals.mouths),
            signals_unsaved: false,
            beams,
            breakers,
            hot,
            seen,
            kept,
            seen_unsaved: false,
            stuck: Map::default(),
            seed,
            has_rules: rules.is_some(),
            rules: rules.unwrap_or_default().0,
            upkeep: rules.unwrap_or_default().1,
            lives,
            wg: Arc::new(WorldGen::new(seed, &reg)),
            reg,
            saves,
            clients: Vec::new(),
            shots: Default::default(),
            packs: packs::Desk::new(packs),
            mods,
            columns: Many::default(),
            shown: Many::default(),
            built: Many::default(),
            world: World::new(),
            loaded: Set::default(),
            modified: Set::default(),
            unsaved: Set::default(),
            blobs: Map::default(),
            untold: Default::default(),
            encoded: 0,
            ticks,
            times: brickstead_common::times::Steps::new(
                std::env::var_os("BRICKSTEAD_TICK_TIMES").is_some(),
                std::time::Duration::from_secs(pace::told_every()),
            ),
            watch: None,
            day_shift: clock.map_or(0.0, |c| c.day_shift),
            forced: clock
                .and_then(|c| c.forced)
                .map(|(w, left)| (w.into(), ticks + left)),
            next_id: 0,
            constructs: Vec::new(),
            falls: Default::default(),
            works: Default::default(),
            saving: false,
            // (From here on they're with those away.)
            constructs_unsaved: !constructs.list.is_empty() || away.untold(),
            away,
            flow: Default::default(),
            rain: rain::Rain::new(seed),
            next_construct,
            physics,
            access: Access::default(),
            max_players: usize::MAX,
            lookup: None,
            lookups: Vec::new(),
            held: None,
            comings: 0,
            roster: Default::default(),
            ahead: None,
            fauna: fauna::Fauna::new(seed, pets),
            changes: Map::default(),
            staged: staged::asked(),
            far: Default::default(),
            strains: Default::default(),
            berths: berths::Berths::new(constructs.taken),
            post: None,
        };
        for it in constructs.list {
            // (Those that turn do with nobody there. What's in the deep may
            // have been left there before it was rock.)
            if it.turns || old_void::reaches_in(&it) {
                server.fetch(it);
            } else {
                server.away.put(it);
            }
        }
        server.dig_out_constructs();
        server.dig_out_bags();
        server.renew_mods();
        server
    }

    /// Have threads make terrain before it's needed, so that ticks don't
    /// wait for it. (Not of itself: when exactly it's there then varies.)
    pub fn work_ahead(&mut self) {
        self.ahead = Some(ahead::Ahead::new(self.seed));
        self.fauna.on = true;
        self.far.on = true;
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.is_empty()
    }

    /// Send everyone what the tick has for them.
    fn send_all(&mut self) {
        let letters: Vec<_> = (self.clients.iter_mut())
            .filter_map(|c| c.letter())
            .collect();
        if let Some(post) = self.post.as_ref().filter(|_| !letters.is_empty()) {
            post.send(letters);
        }
        for c in &mut self.clients {
            c.flush();
        }
    }

    pub fn tick(&mut self) {
        self.ticks += 1;
        self.tick_begins();
        self.take_ahead();
        self.times.done("terrain");
        self.power();
        self.tend_breakers();
        self.times.done("power");
        if self.forced.is_some_and(|(_, until)| self.ticks >= until) {
            self.forced = None;
            self.send_weather();
        }
        // Messages first, so streaming below already sees this tick's edits
        // and no client gets both new data and the edit that made it.
        for i in 0..self.clients.len() {
            self.hear(i);
        }
        self.make_waiting();
        self.resolve_shots();
        self.send_packs();
        self.times.done("messages");
        self.run_mods();
        self.times.done("mods");
        self.work();
        self.times.done("works");
        self.encoded = 0;
        for i in 0..self.clients.len() {
            self.stream(i);
        }
        self.times.done("streaming");
        self.see_off();
        self.live();
        self.finish_lookups();
        // (First: a boat's only put out where nothing lies.)
        self.tend_away();
        self.tend_parked();
        if self.ticks.is_multiple_of(berths::INTERVAL) {
            self.tend_berths();
        }
        self.times.done("players");
        self.turn_rotors();
        if self.ticks.is_multiple_of(grid::GATE_TICKS) {
            self.run_machines();
            self.feel_the_road();
            self.blink();
        }
        self.times.done("machines");
        self.step_constructs();
        self.clear_crumbs();
        self.clear_debris();
        self.times.done("constructs");
        // (What's just come loose starts to move in the next tick: it takes
        // as long to find the ground for it as it did to take it out.)
        self.bear();
        self.let_fall();
        self.times.done("falls");
        self.plumb();
        self.taps();
        self.erupt();
        self.rain();
        self.flow();
        self.times.done("water");
        if self.ticks.is_multiple_of(PLAYERS_INTERVAL) {
            self.send_players();
            self.tell_standings();
        }
        self.tell_people();
        self.see_out();
        self.tell_roster();
        self.times.done("telling where");
        self.animals();
        self.times.done("animals");
        self.show_far();
        self.times.done("far");
        let late = self.ticks % SAVE_INTERVAL;
        self.saving |= late == 0;
        let falling = !self.falls.is_empty() || !self.works.is_idle();
        if self.saving && (!falling || late > FALLING) {
            self.saving = false;
            self.save();
            self.times.done("saving");
            self.unload_far();
            self.forget_far((self.ticks / SAVE_INTERVAL) as usize);
            self.times.done("unloading");
        }
        self.send_all();
        self.times.done("sending");
        self.tick_ends();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.finish_mods();
        // Constructs are saved where they are; vehicles stop.
        let drivers: Vec<u32> = self
            .constructs
            .iter()
            .filter_map(|c| Some(c.ride.as_ref()?.client))
            .collect();
        for id in drivers {
            self.release(id);
        }
        for i in 0..self.clients.len() {
            self.stop_works(i);
        }
        self.constructs_unsaved = true;
        self.save();
    }
}

#[cfg(test)]
mod tests;
