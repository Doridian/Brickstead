//! The authoritative game server (§7). The same code runs as the dedicated
//! server and, in-process, behind singleplayer.
//!
//! For each client it streams the columns around the client's position,
//! nearest first: `Pristine` for sections exactly as generated (it never
//! generates terrain just to stream it), `Full` for modified ones. It
//! applies edits to its own copy of the world, tells every client that
//! has the section, and saves modified sections to region files.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use glam::{DVec3, I64Vec3, IVec2, IVec3};
use superbrick_common::auth::Player;
use superbrick_common::cable::{self, Cable, Mooring};
use superbrick_common::encode::{self, SectionMeta};
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox, split};
use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use superbrick_common::orientation::{Dir, Orientation};
use superbrick_common::protocol::{
    self, ClientEnd, ClientMsg, EditOp, Holding, Kept, PlayerId, PlayerState, Posture, SectionData,
    ServerEnd, ServerMsg, WireBrick,
};
use superbrick_common::region::{Backend, RegionError, RegionStore};
use superbrick_common::section::BrickFlags;
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::weather::{self, Weather};
use superbrick_common::world::Brick;
use superbrick_common::world::World;
use superbrick_common::worldgen::realms::{self, Layer, Slab, slab};
use superbrick_common::worldgen::{BOATS_SINCE, GEN_VERSION, SEA_LEVEL, WorldGen};
use superbrick_common::{compress, connect, kinetic};

pub mod access;
mod admin;
mod ahead;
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

use access::Access;
use admin::By;
pub use admin::Lookup;
use ahead::{Done, Job};
use physics::Physics;

mod flow;
mod rotor;
mod sun;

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
/// How far (units) up or down from a layer (`realms::Layer`) a player is
/// sent it.
pub const STREAM_HEIGHT: f64 = 4.0 * SECTION_SIZE as f64;
/// Columns are forgotten beyond this radius.
pub const FORGET_RADIUS: i32 = STREAM_RADIUS + 1;
/// Columns whose heights are found ahead of streaming them, per client.
const SURVEYED_AHEAD: usize = 48;
/// Sections sent per client per tick.
const SECTIONS_PER_TICK: usize = 1024;
/// Modified sections are saved at least this often, in ticks.
const SAVE_INTERVAL: u64 = 5 * TICK_HZ as u64;

/// Where saved sections live.
pub trait Saves: Send {
    fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError>;
    /// Save (position, compressed blob, section version) atomically per
    /// region.
    fn save(&mut self, sections: &[(SectionPos, Vec<u8>, u64)]) -> Result<(), RegionError>;
    /// The lowest and highest saved sections of column (x, z) from `from`
    /// to `to`.
    fn saved_range(
        &mut self,
        x: i32,
        z: i32,
        from: i32,
        to: i32,
    ) -> Result<Option<(i32, i32)>, RegionError>;
    /// Put `data` that can't be read aside under `name`, unless something
    /// is there already.
    fn set_aside(&mut self, name: &str, data: &[u8]) -> std::io::Result<()>;
    /// The saved players (as [`Server::save`] wrote them), if any.
    fn load_players(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_players(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved constructs (as [`Server::save`] wrote them), if any.
    fn load_constructs(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_constructs(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved logic signals (as [`Server::save`] wrote them), if any.
    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved world clock (as [`Server::save`] wrote it), if any.
    fn load_clock(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_clock(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// Players' animals (as [`Server::save`] wrote them), if any.
    fn load_pets(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_pets(&mut self, data: &[u8]) -> std::io::Result<()>;
}

/// File players' animals are saved in, in a world's folder.
const PETS_FILE: &str = "pets.bin";

/// File the lit light pipes are saved in, in a world's folder.
const SIGNALS_FILE: &str = "signals.bin";

/// File the world's clock is saved in, in a world's folder.
const CLOCK_FILE: &str = "clock.bin";

/// File the players are saved in, in a world's folder.
const PLAYERS_FILE: &str = "players.bin";
/// File the constructs are saved in, in a world's folder.
const CONSTRUCTS_FILE: &str = "constructs.bin";

impl<B: Backend + Send> Saves for RegionStore<B>
where
    B::Storage: Send,
{
    fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError> {
        RegionStore::load(self, pos)
    }

    fn save(&mut self, sections: &[(SectionPos, Vec<u8>, u64)]) -> Result<(), RegionError> {
        RegionStore::save(self, sections.iter().map(|(p, b, v)| (*p, &b[..], *v)))
    }

    fn saved_range(
        &mut self,
        x: i32,
        z: i32,
        from: i32,
        to: i32,
    ) -> Result<Option<(i32, i32)>, RegionError> {
        RegionStore::saved_range(self, x, z, from, to)
    }

    fn set_aside(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
        if self.backend_mut().read_file(name)?.is_none() {
            self.backend_mut().write_file(name, data)?;
        }
        Ok(())
    }

    fn load_players(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(PLAYERS_FILE)
    }

    fn save_players(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(PLAYERS_FILE, data)
    }

    fn load_constructs(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(CONSTRUCTS_FILE)
    }

    fn save_constructs(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(CONSTRUCTS_FILE, data)
    }

    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(SIGNALS_FILE)
    }

    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(SIGNALS_FILE, data)
    }

    fn load_clock(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(CLOCK_FILE)
    }

    fn save_clock(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(CLOCK_FILE, data)
    }

    fn load_pets(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(PETS_FILE)
    }

    fn save_pets(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(PETS_FILE, data)
    }
}

/// Where a player was and which way they faced, kept across visits.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
struct Seen {
    pos: [f64; 3],
    yaw: f32,
}

/// A player as saved: where they were, and what else they keep
/// (`Kept`: pitch, walking, fly speed, hotbar), once their client has
/// said.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
struct SavedPlayer {
    id: PlayerId,
    seen: Seen,
    kept: Option<Kept>,
}

/// `players.bin` starts with this; before, it was a bare list of
/// (id, `Seen`).
const PLAYERS_MAGIC: &[u8] = b"SBP2";

fn read_players(data: &[u8]) -> Result<Vec<SavedPlayer>, bitcode::Error> {
    match data.strip_prefix(PLAYERS_MAGIC) {
        Some(rest) => bitcode::decode(rest),
        None => Ok(bitcode::decode::<Vec<(PlayerId, Seen)>>(data)?
            .into_iter()
            .map(|(id, seen)| SavedPlayer {
                id,
                seen,
                kept: None,
            })
            .collect()),
    }
}

/// The world's clock as saved: how long it has run (ticks, which the
/// weather follows), `/time`'s shift of the day, and weather forced by
/// `/weather`, with ticks left of it.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
struct SavedClock {
    ticks: u64,
    day_shift: f64,
    forced: Option<(Weather, u64)>,
}

const CLOCK_MAGIC: &[u8] = b"SBT1";

/// A construct as saved: its bricks where they came loose (each's shape
/// an index into the file's [`SavedConstructs::shapes`]), the point its
/// pose turns around, its pose, and the cables strung between its
/// bricks.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstruct {
    id: u32,
    bricks: Vec<WireBrick>,
    centre: [i64; 3],
    at: [f64; 3],
    rot: [f64; 4],
    /// Its turntable, if it's turning on one.
    rotor: Option<SavedRotor>,
    cables: Vec<Cable>,
    /// How full its batteries are, 0 to 1, by brick position.
    fills: Vec<([i64; 3], f32)>,
    /// The ropes tying it to the world.
    ropes: Vec<Mooring>,
}

/// How constructs were saved before ropes tied them to the world: read
/// still.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructV5 {
    id: u32,
    bricks: Vec<WireBrick>,
    centre: [i64; 3],
    at: [f64; 3],
    rot: [f64; 4],
    rotor: Option<SavedRotor>,
    cables: Vec<Cable>,
    fills: Vec<([i64; 3], f32)>,
}

#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructsV5 {
    shapes: Vec<String>,
    list: Vec<SavedConstructV5>,
}

/// How constructs were saved before batteries stored energy: read still.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructV4 {
    id: u32,
    bricks: Vec<WireBrick>,
    centre: [i64; 3],
    at: [f64; 3],
    rot: [f64; 4],
    rotor: Option<SavedRotor>,
    cables: Vec<Cable>,
}

#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructsV4 {
    shapes: Vec<String>,
    list: Vec<SavedConstructV4>,
}

/// `constructs.bin` after its header: shapes by name, so it survives
/// shapes added to the registry.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructs {
    shapes: Vec<String>,
    list: Vec<SavedConstruct>,
    /// Which boats at jetties players have taken (`berths.rs`).
    taken: Vec<(i64, i64)>,
}

/// A turning structure's turntable as saved: where it is, its axis's
/// middle point and direction, how far it has turned and how fast last.
type SavedRotor = ([i64; 3], [i64; 3], u8, f64, f32);

/// `signals.bin`: the light pipes lit, and how full each battery is (0
/// to 1), after [`SIGNALS_MAGIC`]; before batteries stored energy, a bare
/// list of the pipes.
#[derive(Default, bitcode::Encode, bitcode::Decode)]
struct SavedSignals {
    /// Pipes carrying a signal, at what level (percent).
    pipes: Vec<([i64; 3], i8)>,
    batteries: Vec<([i64; 3], f32)>,
}

const SIGNALS_MAGIC: &[u8] = b"SBS3";

/// Saved signals; from before signals had levels, none.
fn read_signals(data: &[u8]) -> Result<SavedSignals, bitcode::Error> {
    match data.strip_prefix(SIGNALS_MAGIC) {
        Some(rest) => bitcode::decode(rest),
        None => Ok(SavedSignals::default()),
    }
}

/// A brick as saved before bricks had settings.
#[derive(Clone, Copy, bitcode::Encode, bitcode::Decode)]
struct OldBrick {
    shape: u16,
    colour: u16,
    pos: [i64; 3],
    orient: u8,
}

impl OldBrick {
    fn now(self) -> WireBrick {
        WireBrick {
            shape: self.shape,
            colour: self.colour,
            pos: self.pos,
            orient: self.orient,
            state: 0,
        }
    }
}

/// How constructs were saved before bricks had settings (shapes by
/// name): read still.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructV3 {
    id: u32,
    bricks: Vec<OldBrick>,
    centre: [i64; 3],
    at: [f64; 3],
    rot: [f64; 4],
    rotor: Option<SavedRotor>,
    cables: Vec<Cable>,
}

#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructsV3 {
    shapes: Vec<String>,
    list: Vec<SavedConstructV3>,
}

/// How constructs were saved with turning structures, before cables and
/// shape names (shapes by id): read still.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructV2 {
    id: u32,
    bricks: Vec<OldBrick>,
    centre: [i64; 3],
    at: [f64; 3],
    rot: [f64; 4],
    rotor: Option<SavedRotor>,
}

/// How constructs were saved before turning structures: read still.
#[derive(bitcode::Encode, bitcode::Decode)]
struct SavedConstructV1 {
    id: u32,
    bricks: Vec<OldBrick>,
    centre: [i64; 3],
    at: [f64; 3],
    rot: [f64; 4],
}

/// The start of `constructs.bin`: since ropes tied them to the world, and
/// before (with stored energy, with brick settings, with shape names, with
/// turning structures); before that, it was a bare list of
/// [`SavedConstructV1`].
const CONSTRUCTS_MAGIC: &[u8] = b"SBC6";
const CONSTRUCTS_MAGIC_V5: &[u8] = b"SBC5";
const CONSTRUCTS_MAGIC_V4: &[u8] = b"SBC4";
const CONSTRUCTS_MAGIC_V3: &[u8] = b"SBC3";
const CONSTRUCTS_MAGIC_V2: &[u8] = b"SBC2";

/// Constructs saved, and the berths whose boats were taken.
type Constructs = (Vec<SavedConstruct>, Vec<(i64, i64)>);

/// Read the constructs saved in `data`, in any form, with their bricks'
/// shapes as `reg` numbers them (bricks of shapes it hasn't are dropped).
fn read_constructs(data: &[u8], reg: &ShapeRegistry) -> Result<Constructs, bitcode::Error> {
    let renumber = |list: &mut Vec<SavedConstruct>, id: &dyn Fn(u16) -> Option<u16>| {
        for c in list {
            for b in &mut c.bricks {
                b.shape = id(b.shape).unwrap_or(u16::MAX);
            }
        }
    };
    // Bricks saved with their shapes' names: what's since been retired
    // comes back as what took its place (a fluid has none on a construct).
    let migrate = |list: &mut Vec<SavedConstruct>, shapes: &[String]| {
        use superbrick_common::migrate::{Became, brick};
        for b in list.iter_mut().flat_map(|c| &mut c.bricks) {
            let name = shapes.get(b.shape as usize).map_or("", |s| s.as_str());
            match brick(reg, name, superbrick_common::shape::Colour(b.colour)) {
                Some(Became::Brick {
                    shape,
                    colour,
                    state,
                }) => {
                    b.shape = shape.0;
                    b.colour = colour.0;
                    if b.state == 0 {
                        b.state = state;
                    }
                }
                _ => b.shape = u16::MAX,
            }
        }
    };
    if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC) {
        let saved: SavedConstructs = bitcode::decode(rest)?;
        let mut list = saved.list;
        migrate(&mut list, &saved.shapes);
        return Ok((list, saved.taken));
    }
    if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC_V5) {
        let saved: SavedConstructsV5 = bitcode::decode(rest)?;
        let mut list: Vec<SavedConstruct> = saved
            .list
            .into_iter()
            .map(|c| SavedConstruct {
                id: c.id,
                bricks: c.bricks,
                centre: c.centre,
                at: c.at,
                rot: c.rot,
                rotor: c.rotor,
                cables: c.cables,
                fills: c.fills,
                ropes: Vec::new(),
            })
            .collect();
        migrate(&mut list, &saved.shapes);
        return Ok((list, Vec::new()));
    }
    if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC_V4) {
        let saved: SavedConstructsV4 = bitcode::decode(rest)?;
        let mut list: Vec<SavedConstruct> = saved
            .list
            .into_iter()
            .map(|c| SavedConstruct {
                id: c.id,
                bricks: c.bricks,
                centre: c.centre,
                at: c.at,
                rot: c.rot,
                rotor: c.rotor,
                cables: c.cables,
                fills: Vec::new(),
                ropes: Vec::new(),
            })
            .collect();
        migrate(&mut list, &saved.shapes);
        return Ok((list, Vec::new()));
    }
    if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC_V3) {
        let saved: SavedConstructsV3 = bitcode::decode(rest)?;
        let mut list: Vec<SavedConstruct> = saved
            .list
            .into_iter()
            .map(|c| SavedConstruct {
                id: c.id,
                bricks: c.bricks.into_iter().map(|b| b.now()).collect(),
                centre: c.centre,
                at: c.at,
                rot: c.rot,
                rotor: c.rotor,
                cables: c.cables,
                fills: Vec::new(),
                ropes: Vec::new(),
            })
            .collect();
        migrate(&mut list, &saved.shapes);
        return Ok((list, Vec::new()));
    }
    let old = |id, bricks: Vec<OldBrick>, centre, at, rot, rotor| SavedConstruct {
        id,
        bricks: bricks.into_iter().map(OldBrick::now).collect(),
        centre,
        at,
        rot,
        rotor,
        cables: Vec::new(),
        fills: Vec::new(),
        ropes: Vec::new(),
    };
    if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC_V2) {
        let list = bitcode::decode::<Vec<SavedConstructV2>>(rest)?
            .into_iter()
            .map(|s| old(s.id, s.bricks, s.centre, s.at, s.rot, s.rotor))
            .collect();
        return Ok((list, Vec::new()));
    }
    let mut list: Vec<SavedConstruct> = bitcode::decode::<Vec<SavedConstructV1>>(data)?
        .into_iter()
        .map(|s| old(s.id, s.bricks, s.centre, s.at, s.rot, None))
        .collect();
    // Propellers, the rotor and the turntable came in among the shapes
    // with turning structures, before the wire connector.
    let added = reg.by_name("propeller").map_or(u16::MAX, |s| s.0);
    renumber(&mut list, &|i| Some(if i >= added { i + 3 } else { i }));
    Ok((list, Vec::new()))
}

/// How a vehicle's `machine` drives its wheels and propellers now, from
/// its `centre`, facing `forward` (both in its own frame). A propeller
/// turning the way its motors run forwards pushes up, if it stands up, or
/// the way its seat faces, if it lies along that; backwards, the other
/// way; and stopped, it holds still along its axis.
fn drives(
    machine: &superbrick_common::machine::Machine,
    centre: DVec3,
    forward: DVec3,
) -> (Vec<physics::WheelDrive>, Vec<physics::PropDrive>) {
    let turning = machine.turning();
    let wheels = kinetic::wheels_of(&turning)
        .into_iter()
        .map(|w| physics::WheelDrive {
            at: w.centre - centre,
            axis: w.axis,
            radius: w.radius,
            width: w.width,
            speed: w.driven.then_some(w.speed),
            torque: w.torque,
        })
        .collect();
    let propellers = kinetic::propellers_of(&turning)
        .into_iter()
        .map(|p| {
            // Its blades are pitched to push up (standing up) or forwards
            // (lying along the seat's facing) as it turns with its motors
            // running forwards; the other way, the other way.
            let axis = if p.axis.y.abs() > 0.7 {
                DVec3::Y
            } else if p.axis.dot(forward).abs() > 0.7 {
                forward
            } else {
                p.axis
            };
            let dir = if p.full == 0.0 || p.speed == 0.0 {
                0.0
            } else {
                (p.speed * p.full).signum()
            };
            physics::PropDrive {
                at: p.centre - centre,
                axis,
                push: physics::THRUST * p.full.abs() * (p.radius as f32 / 30.0).powi(2),
                dir,
            }
        })
        .collect();
    (wheels, propellers)
}

/// Time of day when a server starts.
const START_OF_DAY: f64 = 0.35;

/// Bricks out of the world, moving as one rigid body: they fell, or are a
/// vehicle. They stay a body (asleep once at rest, and saved as one) until
/// a player sets them back into the world (`ClientMsg::Settle`).
struct Construct {
    id: u32,
    /// Where the bricks were when they came loose.
    bricks: Vec<Brick>,
    /// The point its pose turns around, in units.
    centre: I64Vec3,
    body: rapier3d::prelude::RigidBodyHandle,
    /// Whether clients were last told where it is as it fell asleep.
    asleep: bool,
    /// Who's driving it, if it's a vehicle being driven.
    ride: Option<Driving>,
    /// The turntable it turns on, if it's a turning structure (§5.5).
    rotor: Option<rotor::Rotor>,
    /// The cables strung between its bricks, where they were when it came
    /// loose.
    cables: Vec<Cable>,
    /// The ropes tying it to the world.
    ropes: Vec<Mooring>,
    /// The berth it lies at, if it's a boat nobody has taken
    /// (`berths.rs`): put away when nobody's near, and not saved.
    berth: Option<(i64, i64)>,
    /// Its machinery, run while it's driven, and what its pilot holds.
    machine: Option<superbrick_common::machine::Machine>,
    input: superbrick_common::power::Input,
    /// Its pipes and fibres lit, as players were last told.
    lit: Vec<([i64; 3], i8)>,
    /// How full its batteries are, 0 to 1, by brick position (as in
    /// `bricks`), when its machine last stopped; and their gauges as
    /// players were last told.
    fills: HashMap<I64Vec3, f32>,
    levels: Vec<([i64; 3], u8)>,
    /// How its logic parts look, as players were last told.
    looks: Vec<([i64; 3], u32)>,
}

impl Construct {
    /// How full its batteries are now, by brick position.
    fn fills_now(&self) -> HashMap<I64Vec3, f32> {
        match &self.machine {
            Some(m) => m.fills().into_iter().collect(),
            None => self.fills.clone(),
        }
    }

    /// Its batteries' gauges now, by brick position, sorted.
    fn levels_now(&self) -> Vec<([i64; 3], u8)> {
        let mut out: Vec<([i64; 3], u8)> = match &self.machine {
            Some(m) => m
                .levels()
                .into_iter()
                .map(|(p, l)| (p.to_array(), l))
                .collect(),
            None => self
                .fills
                .iter()
                .map(|(p, &f)| {
                    let g = superbrick_common::power::GAUGE as f32;
                    (p.to_array(), (f * g).round().clamp(0.0, g) as u8)
                })
                .collect(),
        };
        out.sort_unstable();
        out
    }

    /// What to tell players of the ropes tying it to the world.
    fn moored_msg(&self) -> ServerMsg {
        ServerMsg::Moored {
            id: self.id,
            ropes: self.ropes.clone(),
        }
    }

    /// What to tell players of what's lit on it and its batteries.
    fn lit_msg(&self) -> ServerMsg {
        ServerMsg::ConstructLit {
            id: self.id,
            pipes: self.lit.clone(),
            batteries: self.levels.clone(),
            looks: self.looks.clone(),
        }
    }
}

struct Driving {
    /// The driving client's id.
    client: u32,
}

/// How far from a seat a player may board it (units), and the most bricks
/// a vehicle may have.
const BOARD_REACH: f64 = 800.0;
const MAX_VEHICLE_BRICKS: usize = 2048;

/// How far from a construct a player may set it back into the world
/// (units, from its bounds).
const SETTLE_REACH: f64 = 800.0;
/// Constructs further than this from every player (units, horizontally)
/// are held still: as far as anyone's sent the world.
const WATCHED: f64 = (FORGET_RADIUS * SECTION_SIZE) as f64;
/// How fast a cut construct starts tipping over, away from whoever cut
/// it, in rad/s. It pivots about its base.
const TOPPLE_SPIN: f64 = 4.0;
/// How far above its snapped place a landing construct may be lifted to
/// clear what it would overlap, in plates.
const LIFT_PLATES: i64 = 12;

struct Client {
    end: ServerEnd,
    id: u32,
    /// Who they've proved to be, over the network. None is the player
    /// whose own computer this is, who needn't.
    proven: Option<Player>,
    ip: Option<IpAddr>,
    /// What to call them.
    name: String,
    /// Lasting identity, once the client has said hello.
    player: Option<PlayerId>,
    /// Eye position, once the client has said.
    pos: Option<DVec3>,
    yaw: f32,
    pitch: f32,
    /// The tool in their hand.
    holding: Holding,
    /// Standing, crouched or lying down.
    posture: Posture,
    /// The players list last sent.
    players: Vec<PlayerState>,
    /// Column the client is in, once it has said where it is.
    centre: Option<IVec2>,
    /// The section it's in.
    at: Option<IVec3>,
    /// The layers it's near enough, up and down, to be sent.
    near: [bool; Layer::ALL.len()],
    /// Columns sent (completely or in part), with the lowest section sent.
    sent: HashMap<Slab, i32>,
    /// Columns still to send, nearest first.
    pending: Vec<Slab>,
    /// Set when sending failed: the client is gone.
    gone: bool,
    /// We hung up on them: nothing they still say counts.
    kicked: bool,
    /// The tick of the client's last chat line, against flooding.
    chatted: Option<u64>,
}

impl Client {
    fn send(&mut self, msg: ServerMsg) {
        if self.end.send(msg).is_err() {
            self.gone = true;
        }
    }

    /// Hang up on them, saying why.
    fn kick(&mut self, why: &str) {
        self.send(ServerMsg::Kicked(why.into()));
        self.gone = true;
        self.kicked = true;
    }

    /// How far down slab `col` is needed for the client to have what's
    /// round it, however deep it is: the section under the one it's in, and
    /// one more to mesh that with. `i32::MAX` away from it.
    fn down_to(&self, col: Slab) -> i32 {
        match self.at {
            Some(at)
                if Layer::of(at.y) == col.0
                    && (at.x - col.1.x).abs() <= 2
                    && (at.z - col.1.y).abs() <= 2 =>
            {
                at.y - 2
            }
            _ => i32::MAX,
        }
    }
}

pub struct Server {
    seed: u64,
    /// Added to the time of day by `/time`.
    day_shift: f64,
    /// The weather forced everywhere by `/weather`, until a tick.
    forced: Option<(Weather, u64)>,
    reg: ShapeRegistry,
    wg: WorldGen,
    saves: Option<Box<dyn Saves>>,
    clients: Vec<Client>,
    /// Column bounds cache, (lo, hi) in sections.
    columns: HashMap<Slab, (i32, i32)>,
    /// The lowest and highest sections changed in each slab, cached.
    built: HashMap<Slab, Option<(i32, i32)>>,
    /// The server's copy of the sections edits have needed so far.
    world: World,
    /// Sections in `world` (it only stores non-empty ones).
    loaded: HashSet<SectionPos>,
    /// Sections that differ from what the generator makes.
    modified: HashSet<SectionPos>,
    /// Modified sections not saved since their last change.
    unsaved: HashSet<SectionPos>,
    ticks: u64,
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
    stuck: HashMap<I64Vec3, u64>,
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
    changes: HashMap<Slab, u32>,
    /// The boats at jetties.
    berths: berths::Berths,
    /// What of the world the physics has.
    mirrored: Mirrored,
    /// Sections saved by generators from before those were constructs.
    before_boats: HashSet<SectionPos>,
}

impl Server {
    pub fn new(seed: u64, mut saves: Option<Box<dyn Saves>>) -> Self {
        let reg = ShapeRegistry::builtin();
        let players: HashMap<PlayerId, (Seen, Option<Kept>)> =
            match saves.as_mut().map(|s| s.load_players()) {
                Some(Ok(Some(data))) => read_players(&data)
                    .map(|v| v.into_iter().map(|p| (p.id, (p.seen, p.kept))).collect())
                    .unwrap_or_else(|err| {
                        log::error!("reading players: {err}");
                        HashMap::new()
                    }),
                Some(Err(err)) => {
                    log::error!("reading players: {err}");
                    HashMap::new()
                }
                _ => HashMap::new(),
            };
        let seen = players.iter().map(|(&id, &(s, _))| (id, s)).collect();
        let kept = players
            .into_iter()
            .filter_map(|(id, (_, k))| Some((id, k?)))
            .collect();
        let clock = match saves.as_mut().map(|s| s.load_clock()) {
            Some(Ok(Some(data))) => data
                .strip_prefix(CLOCK_MAGIC)
                .and_then(|rest| bitcode::decode::<SavedClock>(rest).ok())
                .or_else(|| {
                    log::error!("reading the clock: not one");
                    None
                }),
            Some(Err(err)) => {
                log::error!("reading the clock: {err}");
                None
            }
            _ => None,
        };
        let pets = match saves.as_mut().map(|s| s.load_pets()) {
            Some(Err(err)) => {
                log::error!("reading pets: {err}");
                None
            }
            Some(Ok(pets)) => pets,
            None => None,
        };
        let (saved, taken) = match saves.as_mut().map(|s| s.load_constructs()) {
            Some(Ok(Some(data))) => read_constructs(&data, &reg).unwrap_or_else(|err| {
                log::error!("reading constructs: {err}");
                Constructs::default()
            }),
            Some(Err(err)) => {
                log::error!("reading constructs: {err}");
                Constructs::default()
            }
            _ => Constructs::default(),
        };
        let signals = match saves.as_mut().map(|s| s.load_signals()) {
            Some(Ok(Some(data))) => read_signals(&data).unwrap_or_else(|err| {
                log::error!("reading signals: {err}");
                SavedSignals::default()
            }),
            Some(Err(err)) => {
                log::error!("reading signals: {err}");
                SavedSignals::default()
            }
            _ => SavedSignals::default(),
        };
        let lit_pipes: HashMap<I64Vec3, i8> = signals
            .pipes
            .into_iter()
            .map(|(p, l)| (I64Vec3::from_array(p), l))
            .collect();
        let fills: HashMap<I64Vec3, f32> = signals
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
                    let b = physics.bounds(body);
                    if b.min.y < SEA_LEVEL && b.max.y > SEA_LEVEL {
                        physics.hold_saved(body);
                    }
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
            stuck: HashMap::new(),
            seed,
            wg: WorldGen::new(seed, &reg),
            reg,
            saves,
            clients: Vec::new(),
            columns: HashMap::new(),
            built: HashMap::new(),
            world: World::new(),
            loaded: HashSet::new(),
            modified: HashSet::new(),
            unsaved: HashSet::new(),
            ticks: clock.map_or(0, |c| c.ticks),
            day_shift: clock.map_or(0.0, |c| c.day_shift),
            forced: clock
                .and_then(|c| c.forced)
                .map(|(w, left)| (w, clock.map_or(0, |c| c.ticks) + left)),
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
            changes: HashMap::new(),
            berths: berths::Berths::new(taken),
            before_boats: HashSet::new(),
            mirrored: Mirrored::default(),
        }
    }

    /// Have threads make terrain before it's needed, so that ticks don't
    /// wait for it. (Not of itself: when exactly it's there then varies.)
    pub fn work_ahead(&mut self) {
        self.ahead = Some(ahead::Ahead::new(self.seed));
        self.fauna.on = true;
    }

    /// Take in the terrain made since the last tick.
    fn take_ahead(&mut self) {
        while let Some(done) = self.ahead.as_mut().and_then(|a| a.next()) {
            // Changed meanwhile, a section's no longer as generated.
            let fresh = |s: &Self, p| !s.loaded.contains(p) && !s.modified.contains(p);
            match done {
                Done::Bounds(col, bounds) => {
                    self.columns.insert(col, bounds);
                }
                Done::Built(pos, section) => {
                    if fresh(self, &pos) && !self.grid.has(pos) {
                        self.grid.set(&self.reg, pos, Some(&section));
                    }
                }
                Done::Whole(pos, section) => {
                    if fresh(self, &pos) {
                        self.loaded.insert(pos);
                        self.take_in(pos, section);
                    }
                }
                Done::Berths(col, list) => self.berths.learn(col, list),
                Done::Ground(col, tile) => self.fauna.learn(col, tile),
                Done::Sun(of, points) => self.seen(of, &points),
            }
        }
    }

    /// Whether how high and deep column `col` and those round it reach is
    /// known, so that it can be streamed; if not they're being worked out.
    fn is_surveyed(&mut self, col: Slab) -> bool {
        let Some(ahead) = &mut self.ahead else {
            return true; // As it goes.
        };
        let (layer, at) = col;
        let mut known = true;
        for z in -1..=1 {
            for x in -1..=1 {
                let near = (layer, at + IVec2::new(x, z));
                if !self.columns.contains_key(&near) {
                    ahead.ask(Job::Bounds(near));
                    known = false;
                }
            }
        }
        known
    }

    /// Have the terrain round section `at` made, for whoever's there to
    /// build on.
    fn make_round(&mut self, at: IVec3) {
        if self.ahead.is_none() {
            return;
        }
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    // (Loaded now if it's saved: made anew it would lack
                    // what players have built there.)
                    self.is_ready(SectionPos(at + IVec3::new(x, y, z)));
                }
            }
        }
    }

    /// Connect an in-process client: trusted to say who it is, and an op.
    /// Those from elsewhere [`join`](Self::join).
    pub fn connect(&mut self) -> ClientEnd {
        let (client, server) = protocol::in_process();
        self.join_here(server);
        client
    }

    /// Let in the game at the other end of `end`, in the same process.
    pub fn join_here(&mut self, end: ServerEnd) {
        self.add_client(end, None);
    }

    fn add_client(&mut self, end: ServerEnd, who: Option<(Player, IpAddr)>) {
        self.next_id += 1;
        let (proven, ip) = who.unzip();
        self.clients.push(Client {
            end,
            id: self.next_id,
            name: proven
                .as_ref()
                .map_or_else(|| format!("player {}", self.next_id), |p| p.name.clone()),
            proven,
            ip,
            player: None,
            pos: None,
            yaw: 0.0,
            pitch: 0.0,
            holding: Holding::Nothing,
            posture: Posture::default(),
            players: Vec::new(),
            centre: None,
            at: None,
            near: [false; Layer::ALL.len()],
            sent: HashMap::new(),
            pending: Vec::new(),
            gone: false,
            kicked: false,
            chatted: None,
        });
    }

    /// Where players start: above the ground at the origin.
    pub fn spawn(&self) -> DVec3 {
        let ground = self.wg.surface_height(0, 0);
        DVec3::new(0.0, (ground + SPAWN_HEIGHT) as f64, 0.0)
    }

    /// The same for client `i`, a step or more from anyone who's still
    /// there.
    fn free_spawn(&self, i: usize) -> DVec3 {
        let at = |x: i64, z: i64| {
            let y = self.wg.surface_height(x, z) + SPAWN_HEIGHT;
            DVec3::new(x as f64, y as f64, z as f64)
        };
        let taken = |p: DVec3| {
            let others = self
                .clients
                .iter()
                .enumerate()
                .filter(|(k, c)| *k != i && !c.gone);
            let mut eyes = others.filter_map(|(_, c)| c.pos);
            eyes.any(|q| (q - p).with_y(0.0).length() < 60.0)
        };
        // Round the usual place, further and further out.
        const ROUND: [(i64, i64); 8] = [
            (1, 0),
            (0, 1),
            (-1, 0),
            (0, -1),
            (1, 1),
            (-1, 1),
            (-1, -1),
            (1, -1),
        ];
        let around = (1..=4).flat_map(|r| ROUND.map(|(x, z)| at(80 * r * x, 80 * r * z)));
        std::iter::once(self.spawn())
            .chain(around)
            .find(|&p| !taken(p))
            .unwrap_or_else(|| self.spawn())
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.is_empty()
    }

    pub fn tick(&mut self) {
        self.ticks += 1;
        self.power();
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
        for i in 0..self.clients.len() {
            self.stream(i);
        }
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
        self.finish_lookups();
        if self.ticks.is_multiple_of(berths::INTERVAL) {
            self.tend_berths();
        }
        self.turn_rotors();
        if self.ticks.is_multiple_of(grid::GATE_TICKS) {
            self.run_machines();
        }
        self.step_constructs();
        self.taps();
        self.flow();
        if self.ticks.is_multiple_of(PLAYERS_INTERVAL) {
            self.send_players();
        }
        self.animals();
        if self.ticks.is_multiple_of(SAVE_INTERVAL) {
            self.save();
            self.unload_far();
        }
    }

    fn handle(&mut self, i: usize, msg: ClientMsg) {
        let c = &self.clients[i];
        match &msg {
            // Over the network, once: it's answered with all there is.
            ClientMsg::Hello { .. } if c.proven.is_some() && c.player.is_some() => return,
            ClientMsg::Hello { .. } => {}
            // Nothing before hello from strangers.
            _ if c.proven.is_some() && c.player.is_none() => return,
            _ => {}
        }
        match msg {
            ClientMsg::Hello {
                gen_version,
                player,
            } => {
                if gen_version != GEN_VERSION {
                    // Pristine sections can't be regenerated by this
                    // client; sending full sections instead comes later.
                    log::warn!("client has generator v{gen_version}, server v{GEN_VERSION}");
                }
                let player = match &self.clients[i].proven {
                    Some(p) => p.id,
                    None => player,
                };
                let seen = self.seen.get(&player).copied();
                log::info!(
                    "{} joined{}",
                    self.clients[i].name,
                    if seen.is_some() { " again" } else { "" }
                );
                let again = self.clients[i].player.replace(player).is_some();
                let (seed, day) = (self.seed, self.days());
                let spawn = seen.map_or_else(|| self.free_spawn(i), |s| DVec3::from_array(s.pos));
                self.clients[i].send(ServerMsg::Welcome {
                    seed,
                    gen_version: GEN_VERSION,
                    spawn,
                    yaw: seen.map(|s| s.yaw),
                    kept: self.kept.get(&player).cloned(),
                    day,
                });
                let weather = self.weather();
                self.clients[i].send(weather);
                let all = |set: &HashSet<I64Vec3>| set.iter().map(|p| p.to_array()).collect();
                let lit = ServerMsg::Lit {
                    reset: true,
                    lamps_on: all(self.grid.lit_lamps()),
                    lamps_off: Vec::new(),
                    pipes: self
                        .grid
                        .lit_pipes()
                        .iter()
                        .map(|(p, &l)| (p.to_array(), l))
                        .collect(),
                    spins: self
                        .grid
                        .spinning()
                        .iter()
                        .map(|(p, &w)| (p.to_array(), w))
                        .collect(),
                    batteries: self
                        .grid
                        .levels()
                        .iter()
                        .map(|(p, &l)| (p.to_array(), l))
                        .collect(),
                    looks: self
                        .grid
                        .looks()
                        .iter()
                        .map(|(p, l)| (p.to_array(), l.0))
                        .collect(),
                };
                self.clients[i].send(lit);
                for c in &self.constructs {
                    let bricks = c.bricks.iter().map(WireBrick::new).collect();
                    self.clients[i].send(ServerMsg::ConstructSpawn {
                        id: c.id,
                        bricks,
                        centre: c.centre.to_array(),
                        cables: c.cables.clone(),
                    });
                    if !c.ropes.is_empty() {
                        self.clients[i].send(c.moored_msg());
                    }
                    if !c.lit.is_empty() || !c.levels.is_empty() || !c.looks.is_empty() {
                        self.clients[i].send(c.lit_msg());
                    }
                    self.clients[i].send(self.physics.motion(c.id, c.body, c.centre));
                }
                let names = self
                    .clients
                    .iter()
                    .filter(|c| c.player.is_some() && !c.gone)
                    .map(|c| (c.id, c.name.clone()))
                    .collect();
                self.clients[i].send(ServerMsg::Names(names));
                if !again {
                    let (id, name) = (self.clients[i].id, self.clients[i].name.clone());
                    for c in &mut self.clients {
                        if c.player.is_some() && !c.gone && c.id != id {
                            c.send(ServerMsg::Names(vec![(id, name.clone())]));
                        }
                    }
                    self.chat(format!("{name} joined"));
                }
            }
            ClientMsg::Greet { animal } => {
                let now = self.fauna_now();
                if let Some(said) = self.fauna.greet(self.clients[i].id, animal, now) {
                    self.clients[i].send(ServerMsg::Chat(said));
                }
            }
            ClientMsg::Chat(text) => {
                let c = &mut self.clients[i];
                // Only from players who've said hello, at most a few a second.
                if c.player.is_none() || c.chatted.is_some_and(|t| self.ticks < t + CHAT_TICKS) {
                    return;
                }
                c.chatted = Some(self.ticks);
                let text: String = text
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(protocol::CHAT_MAX)
                    .collect();
                let text = text.trim();
                if let Some(command) = text.strip_prefix('/') {
                    self.command(i, command);
                } else if !text.is_empty() {
                    let line = format!("{}: {text}", c.name);
                    log::info!("{line}");
                    self.chat(line);
                }
            }
            ClientMsg::Position(p) => {
                let s = SectionPos::containing(p.floor().as_i64vec3()).0;
                let centre = IVec2::new(s.x, s.z);
                let c = &mut self.clients[i];
                c.pos = Some(p);
                if let Some(player) = c.player {
                    let yaw = c.yaw;
                    // (Where their eye is standing there, as they'll do
                    // when they come back.)
                    let up = Posture::Standing.eye() - c.posture.eye();
                    let p = p + DVec3::Y * up;
                    self.seen.insert(
                        player,
                        Seen {
                            pos: p.to_array(),
                            yaw,
                        },
                    );
                    self.seen_unsaved = true;
                }
                let c = &mut self.clients[i];
                // Kept a little further off than they're sent from, so
                // hovering at the edge doesn't send them over and over.
                let near = std::array::from_fn(|k| {
                    let slack = if c.near[k] { SECTION_SIZE as f64 } else { 0.0 };
                    Layer::ALL[k].distance(p.y) < STREAM_HEIGHT + slack
                });
                if c.centre != Some(centre) || c.near != near {
                    c.centre = Some(centre);
                    c.near = near;
                    retarget(c, centre, p.y);
                }
                if c.at != Some(s) {
                    c.at = Some(s);
                    self.follow_down(i);
                    self.make_round(s);
                }
            }
            ClientMsg::Keep(kept) => {
                if let Some(player) = self.clients[i].player
                    && kept.sane()
                    && self.kept.get(&player) != Some(&kept)
                {
                    self.kept.insert(player, kept);
                    self.seen_unsaved = true;
                }
            }
            ClientMsg::Look { yaw, pitch } => {
                if yaw.is_finite() && pitch.is_finite() {
                    let c = &mut self.clients[i];
                    (c.yaw, c.pitch) = (yaw, pitch);
                    if let Some(seen) = c.player.and_then(|p| self.seen.get_mut(&p)) {
                        seen.yaw = yaw;
                        self.seen_unsaved = true;
                    }
                }
            }
            ClientMsg::Hold(holding) => {
                let c = &mut self.clients[i];
                if c.pos.is_some_and(|eye| holding.sane(eye)) {
                    c.holding = holding;
                }
            }
            ClientMsg::Pose(posture) => self.clients[i].posture = posture,
            ClientMsg::Board(seat) => self.board(i, seat),
            ClientMsg::BoardConstruct { id, seat } => self.board_construct(i, id, seat),
            ClientMsg::Settle { id } => self.settle(i, id),
            ClientMsg::Untie { id, rope } => self.untie(i, id, rope),
            ClientMsg::Drive(input) => {
                let id = self.clients[i].id;
                let driven = self
                    .constructs
                    .iter_mut()
                    .find(|c| c.ride.as_ref().is_some_and(|r| r.client == id));
                if let Some(c) = driven {
                    c.input = input;
                }
            }
            ClientMsg::Leave => {
                let id = self.clients[i].id;
                self.release(id);
            }
            ClientMsg::Toggle(w) => self.toggle(w),
            ClientMsg::Push { id, at, dir, speed } => {
                let at = DVec3::from_array(at);
                let dir = glam::Vec3::from_array(dir).as_dvec3();
                self.push(i, id, at, dir, speed);
            }

            ClientMsg::Resend { x, z, layer } => {
                let c = &mut self.clients[i];
                let col = (layer, IVec2::new(x, z));
                if c.sent.remove(&col).is_some() {
                    // Next in line.
                    c.pending.push(col);
                }
            }
            ClientMsg::Edit(seq, op) => {
                let mut freed = Vec::new();
                let applied = self.apply(op, &mut freed);
                log::debug!(
                    "edit {op:?}: {}",
                    if applied.is_some() {
                        "applied"
                    } else {
                        "refused"
                    }
                );
                let Some((section, from_version)) = applied else {
                    self.clients[i].send(ServerMsg::Rejected { seq });
                    return;
                };
                self.broadcast_edit(section, from_version, op, Some((i, seq)));
                let cutter = self.clients[i].pos;
                self.detach_unsupported(&freed, cutter);
            }
        }
    }

    /// Send an applied edit to every client that has its column, and to
    /// `asker` (client index and edit number) in any case.
    /// Carry out a chat command from client `i`.
    fn command(&mut self, i: usize, command: &str) {
        let name = self.clients[i].name.clone();
        let op = self.may_run(i);
        let mut words = command.split_whitespace();
        let reply = match (words.next(), words.next()) {
            (Some("help"), _) => {
                self.clients[i].send(ServerMsg::Chat(
                    "commands: /time [noon|midnight|dawn|dusk|0-1], /weather [clear|cloudy|rain|storm|snowstorm|sandstorm|firestorm], /find [desert|ocean|...], /pet [name|come|stay|free], /animal [duck|...], /who, /tp x y z (metres)".into()
                ));
                // (Nobody to run on one's own computer.)
                if !op || self.clients[i].proven.is_none() {
                    return;
                }
                self.admin_help().into()
            }
            (Some("who"), _) => self.who(),
            (Some("pet" | "pets"), first) => {
                let args: Vec<&str> = first.into_iter().chain(words).collect();
                self.fauna.pet_command(self.clients[i].id, &args)
            }
            (Some("animal"), _) if !op => "only ops can call up animals".into(),
            (Some("animal"), what) => {
                let what: Vec<&str> = what.into_iter().chain(words).collect();
                let now = self.fauna_now();
                self.fauna.summon(self.clients[i].id, &what.join(" "), now)
            }
            (Some("find"), what) => self.find(i, what),
            (Some("time" | "weather"), Some(_)) if !op => {
                "only ops can change that: ask one, or whoever runs the server".into()
            }
            (Some("time"), None) => {
                let minutes = (self.day() * 24.0 * 60.0) as u32;
                format!("it is {:02}:{:02}", minutes / 60, minutes % 60)
            }
            (Some("time"), Some(when)) => {
                let to = match when {
                    "midnight" => Some(0.0),
                    "dawn" => Some(0.25),
                    "noon" => Some(0.5),
                    "dusk" => Some(0.75),
                    n => n.parse::<f64>().ok().filter(|d| (0.0..=1.0).contains(d)),
                };
                match to {
                    Some(to) => {
                        self.day_shift += to - self.day();
                        let day = self.days();
                        for c in &mut self.clients {
                            if c.player.is_some() && !c.gone {
                                c.send(ServerMsg::Day(day));
                            }
                        }
                        self.chat(format!("{name} set the time to {when}"));
                        return;
                    }
                    None => "usage: /time [noon|midnight|dawn|dusk|0-1]".into(),
                }
            }
            (Some("weather"), None) => {
                let at = self.clients[i].pos.unwrap_or_default();
                if realms::weather(at.y) < 0.5 {
                    let forced = self.forced.map(|f| f.0);
                    let secs = self.weather_secs();
                    match weather::depths(self.seed, at.x, at.z, secs, forced) {
                        _ if realms::depth(at.y).1 < 0.5 => "there's no weather here".into(),
                        (fire, _) if fire > 0.4 => "the weather here is firestorm".into(),
                        (_, ash) if ash > 0.4 => "ash is falling here".into(),
                        _ => "it's quiet here, for down here".into(),
                    }
                } else {
                    let look = weather::at(
                        self.seed,
                        at.x,
                        at.z,
                        self.weather_secs(),
                        self.forced.map(|f| f.0),
                    );
                    let snow = weather::snow(self.seed, at, self.forced.map(|f| f.0));
                    let sand = weather::sand(
                        self.seed,
                        at.x,
                        at.z,
                        self.weather_secs(),
                        self.forced.map(|f| f.0),
                    );
                    format!(
                        "the weather here is {}",
                        Weather::of(look, snow, sand).name()
                    )
                }
            }
            (Some("weather"), Some(kind)) => match Weather::by_name(kind) {
                Some(w) => {
                    // Everywhere, for a while; then as it comes again.
                    self.forced = Some((w, self.ticks + FORCED_SECS * TICK_HZ as u64));
                    self.send_weather();
                    self.chat(format!("{name} made the weather {kind} for a while"));
                    return;
                }
                None => {
                    "usage: /weather [clear|cloudy|rain|storm|snowstorm|sandstorm|firestorm]".into()
                }
            },
            (Some(other), first) => {
                let args: Vec<&str> = first.into_iter().chain(words).collect();
                let by = By::Client(self.clients[i].id, name);
                let unknown = format!("unknown command /{other}; try /help");
                // Those not ops needn't know which there are.
                if op {
                    self.admin(&by, other, &args).unwrap_or(unknown)
                } else {
                    unknown
                }
            }
            (None, _) => "try /help".into(),
        };
        self.clients[i].send(ServerMsg::Chat(reply));
    }

    /// Where the nearest land of the kind called `what` is from client
    /// `i`; or what there is to ask for.
    fn find(&self, i: usize, what: Option<&str>) -> String {
        use superbrick_common::worldgen::{Biome, biome};
        let at = self.clients[i].pos.unwrap_or_default();
        use biome::Ocean;
        let sea = Ocean::ALL.into_iter().find(|o| Some(o.name()) == what);
        let (name, found) = if let Some(o) = sea {
            (o.name(), o.nearest(self.seed, at.x, at.z))
        } else if let Some(want) = what.and_then(Biome::by_name) {
            (want.name(), biome::nearest(self.seed, at.x, at.z, want))
        } else {
            let names: Vec<_> = (Biome::ALL.iter().map(|b| b.name()))
                .chain(Ocean::ALL.iter().map(|o| o.name()))
                .collect();
            let here = Ocean::at(self.seed, at.x, at.z)
                .map_or_else(|| biome::biome(self.seed, at.x, at.z).name(), |o| o.name());
            return format!("this is {here}; /find [{}]", names.join("|"));
        };
        let Some((x, z)) = found else {
            return format!("no {name} anywhere near");
        };
        let (dx, dz) = (x - at.x, z - at.z);
        let far = (dx * dx + dz * dz).sqrt() / 100.0;
        if far < 1.0 {
            return format!("this is {name}");
        }
        // North is along -z.
        let turn = dx.atan2(-dz) / std::f64::consts::FRAC_PI_4;
        const WAYS: [&str; 8] = [
            "north",
            "north-east",
            "east",
            "south-east",
            "south",
            "south-west",
            "west",
            "north-west",
        ];
        let way = WAYS[(turn.round() as i64).rem_euclid(8) as usize];
        format!(
            "{name}: {far:.0} m {way}, at x {:.0}, z {:.0}",
            x / 100.0,
            z / 100.0
        )
    }

    /// Look at a few more sections for their electrical parts, and tell
    /// everyone what went on or off.
    fn power(&mut self) {
        self.take_ahead();
        let most = (self.ahead.as_ref()).map_or(usize::MAX, |a| {
            a.room().saturating_sub(ahead::KEPT_FOR_WHOLE)
        });
        for pos in self.grid.next_wanted(grid::INDEX_PER_TICK.min(most)) {
            if self.loaded.contains(&pos) {
                self.grid.set(&self.reg, pos, self.world.section(pos));
            } else if let Some(s) = self.load_saved(pos) {
                self.grid.set(&self.reg, pos, Some(&s));
            } else {
                if let Some(ahead) = &mut self.ahead {
                    ahead.ask(Job::Built(pos));
                    continue;
                }
                let built = self.wg.built(&self.reg, pos);
                self.grid.set(&self.reg, pos, Some(&built));
            }
        }
        self.sunshine();
        let changes = self
            .grid
            .update(self.day(), self.ticks.is_multiple_of(grid::GATE_TICKS));
        if changes.is_empty() {
            return;
        }
        self.signals_unsaved |= !changes.pipes.is_empty() || !changes.batteries.is_empty();
        let arr = |v: &[I64Vec3]| v.iter().map(|p| p.to_array()).collect::<Vec<_>>();
        let msg = ServerMsg::Lit {
            reset: false,
            lamps_on: arr(&changes.lamps.0),
            lamps_off: arr(&changes.lamps.1),
            pipes: changes
                .pipes
                .iter()
                .map(|&(p, l)| (p.to_array(), l))
                .collect(),
            spins: changes
                .spins
                .iter()
                .map(|&(p, w)| (p.to_array(), w))
                .collect(),
            batteries: changes
                .batteries
                .iter()
                .map(|&(p, l)| (p.to_array(), l))
                .collect(),
            looks: changes
                .looks
                .iter()
                .map(|&(p, l)| (p.to_array(), l.0))
                .collect(),
        };
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
    }

    /// The weather clock, in seconds: it starts somewhere of the seed's
    /// choosing and runs with the ticks.
    fn weather_secs(&self) -> f64 {
        (superbrick_common::worldgen::noise::mix(self.seed) % 100_000) as f64
            + self.ticks as f64 / TICK_HZ as f64
    }

    fn weather(&self) -> ServerMsg {
        ServerMsg::Weather {
            secs: self.weather_secs(),
            forced: self.forced.map(|f| f.0),
        }
    }

    /// Tell everyone the weather.
    fn send_weather(&mut self) {
        let msg = self.weather();
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
    }

    /// Send a chat line to every player.
    fn chat(&mut self, line: String) {
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(ServerMsg::Chat(line.clone()));
            }
        }
    }

    pub(crate) fn broadcast_edit(
        &mut self,
        section: SectionPos,
        from_version: u64,
        op: EditOp,
        asker: Option<(usize, u32)>,
    ) {
        let col = slab(section);
        for (j, c) in self.clients.iter_mut().enumerate() {
            let seq = asker.and_then(|(i, seq)| (i == j).then_some(seq));
            if seq.is_some() || c.sent.contains_key(&col) {
                c.send(ServerMsg::Edit {
                    section,
                    from_version,
                    op,
                    seq,
                });
            }
        }

        self.deepen(section);
    }

    /// Apply an edit if it is valid: a placed brick must fit and connect to
    /// something. Returns the section it changed and that section's version
    /// before the change. A removed brick's neighbours go to `freed`, to
    /// check whether they're still held.
    fn apply(&mut self, op: EditOp, freed: &mut Vec<Brick>) -> Option<(SectionPos, u64)> {
        let r = match op {
            EditOp::Place(w) => {
                let brick = w.brick(&self.reg)?;
                self.load_around(self.reach(&brick));
                if !connect::placeable(&self.reg, &self.world, &brick) {
                    return None;
                }
                // Grass in the way goes, each tuft its own edit before the
                // brick's.
                self.flatten(&brick);
                let r = self.world.place(&self.reg, brick).ok()?;
                // Building in water takes out the water in the way.
                self.dry(&brick);
                r
            }
            EditOp::Remove(w) => {
                let key = w.key(&self.reg)?;
                let (owner, _) = split(key.pos);
                self.load(owner);
                let r = self.world.find(&self.reg, key)?;
                let brick = self.world.get(r)?;
                self.load_around(self.reach(&brick));
                // Cables plugged into it come down first, each its own
                // edit before the brick's.
                self.unplug(&brick);
                *freed = connect::connected(&self.reg, &self.world, &brick);
                self.world.remove(&self.reg, r)?;
                self.flow_into(&brick);
                self.unrest_above(&brick, freed);
                r
            }
            EditOp::Cable(c) => {
                if !self.can_string(&c) {
                    return None;
                }
                let section = self.world.add_cable(&c)?;
                return Some(self.touched(section));
            }
            EditOp::Uncable(c) => {
                self.load(c.section());
                let section = self.world.remove_cable(&c)?;
                return Some(self.touched(section));
            }
            EditOp::Configure { brick: w, from } => {
                let brick = w.brick(&self.reg)?;
                if brick.state != w.state
                    || !superbrick_common::power::configurable(&self.reg, brick.kind.shape)
                {
                    return None;
                }
                self.load(split(brick.pos).0);
                // Not if someone changed it first.
                let r = self.world.find(&self.reg, brick.key())?;
                if self.world.get(r)?.state != from {
                    return None;
                }
                self.world.set_state(&self.reg, &brick, brick.state)?;
                return Some(self.touched(r.section));
            }
        };
        let region = op
            .wire()
            .and_then(|w| w.brick(&self.reg))
            .map(|b| self.reach(&b));
        if let Some(region) = region {
            self.wake_near(region);
        }
        // A battery built starts empty; one broken takes its charge with it.
        if let EditOp::Place(w) = op
            && let Some(b) = w.brick(&self.reg)
        {
            self.grid.built(&b);
        }
        let out = self.touched(r.section);
        if let EditOp::Remove(w) = op {
            self.grid.take_fill(w.position());
        }
        Some(out)
    }

    /// Whether cable `c` may be strung: each end where a connector of its
    /// kind lets a cable out, and it isn't strung already.
    fn can_string(&mut self, c: &Cable) -> bool {
        if !c.valid() {
            return false;
        }
        // All it could run through, and the connectors at its ends.
        let reach = MAX_BRICK_EXTENT as i64 + cable::MAX_LEN / 4;
        self.load_around(WorldBox {
            min: c.a().min(c.b()) - reach,
            max: c.a().max(c.b()) + reach,
        });
        let kind = c.kind();
        let plugged = |p: I64Vec3, d: Dir| {
            let inside = p - d.vec().as_i64vec3();
            let mut found = false;
            self.world.query(
                &self.reg,
                WorldBox {
                    min: inside,
                    max: inside + 1,
                },
                |_, b| {
                    found |=
                        cable::exits_of(&self.reg, &b, kind).is_some_and(|e| e.contains(&(p, d)))
                },
            );
            found
        };
        // It mustn't have to go through anything to get there.
        let (_, clear) = c.path(c.a(), |x, z, lo, hi| {
            cable::column_top(&self.reg, &self.world, x, z, lo, hi)
        });
        clear
            && plugged(c.a(), c.dir_a())
            && plugged(c.b(), c.dir_b())
            && !self
                .world
                .cables_near(c.section(), 1)
                .iter()
                .any(|o| o.same(c))
    }

    /// Take down the cables plugged into `brick`, gone.
    fn unplug(&mut self, brick: &Brick) {
        let exits = cable::all_exits(&self.reg, brick);
        if exits.is_empty() {
            return;
        }
        self.untie_from(|p| exits.iter().any(|e| e.0 == p));
        let near = self
            .world
            .cables_near(SectionPos::containing(exits[0].0), 1);
        for c in near
            .into_iter()
            .filter(|c| exits.iter().any(|&(at, _)| c.ends_at(at)))
        {
            if let Some(section) = self.world.remove_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Uncable(c), None);
            }
        }
    }

    /// Swap the switch `w` for its other state, in place: same bounds and
    /// studs, so nothing around it is freed or blocked.
    /// Client `i`, walking into construct `id`, pushes it (if it's near
    /// enough to and isn't driving it), for the next tick.
    fn push(&mut self, i: usize, id: u32, at: DVec3, dir: DVec3, speed: f32) {
        const NEAR: f64 = 150.0;
        let client = &self.clients[i];
        let Some(eye) = client.pos else {
            return;
        };
        let Some(c) = self.constructs.iter_mut().find(|c| c.id == id) else {
            return;
        };
        let bounds = self.physics.bounds(c.body);
        let near = |p: DVec3| {
            p.cmpge(bounds.min.as_dvec3() - NEAR).all()
                && p.cmple(bounds.max.as_dvec3() + NEAR).all()
        };
        if c.ride.as_ref().is_some_and(|r| r.client == client.id)
            || c.rotor.is_some()
            || !dir.is_finite()
            || !speed.is_finite()
            || eye.distance(at) > NEAR
            || !near(at)
        {
            return;
        }
        c.asleep = false;
        self.physics.shove_body(c.body, at, dir, speed);
    }

    fn toggle(&mut self, w: WireBrick) {
        let Some(key) = w.key(&self.reg) else {
            return;
        };
        let (owner, _) = split(key.pos);
        self.load(owner);
        let Some(r) = self.world.find(&self.reg, key) else {
            return;
        };
        let Some(old) = self.world.get(r) else {
            return;
        };
        let Some(shape) = superbrick_common::power::toggled(&self.reg, old.kind.shape) else {
            return;
        };
        let mut new = old;
        new.kind.shape = shape;
        self.world.remove(&self.reg, r);
        let (section, from_version) = self.touched(r.section);
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Remove(WireBrick::new(&old)),
            None,
        );
        let Ok(r) = self.world.place(&self.reg, new) else {
            log::warn!("a switch at {} couldn't go back", old.pos);
            return;
        };
        let (section, from_version) = self.touched(r.section);
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Place(WireBrick::new(&new)),
            None,
        );
    }

    /// Bookkeeping for a change to `section`; returns it with its version
    /// before the change.
    pub(crate) fn touched(&mut self, section: SectionPos) -> (SectionPos, u64) {
        self.grid
            .set(&self.reg, section, self.world.section(section));
        let version = self.world.section(section).map_or(0, |s| s.version());
        self.modified.insert(section);
        self.unsaved.insert(section);
        self.note_built(section);
        self.grid.changed_over(section);
        (section, version - 1)
    }

    /// Set the time of day, from which it goes on (no one is told: for
    /// before anyone joins).
    pub fn set_day(&mut self, to: f64) {
        self.day_shift += to - self.day();
    }

    /// Time of day, as a fraction: a server starts in the morning.
    pub fn day(&self) -> f64 {
        self.days().rem_euclid(1.0)
    }

    /// The same with the days gone by (the moon goes by them).
    pub fn days(&self) -> f64 {
        let elapsed = self.ticks as f64 / TICK_HZ as f64;
        START_OF_DAY + self.day_shift + elapsed / protocol::DAY_SECONDS
    }

    /// A brick's bounds grown by a unit, which covers its connectors.
    fn reach(&self, brick: &Brick) -> WorldBox {
        let size = self
            .reg
            .get(brick.kind.shape)
            .map_or(IVec3::ZERO, |s| s.placed_bounds(brick.orient).max);
        WorldBox {
            min: brick.pos - I64Vec3::ONE,
            max: brick.pos + size.as_i64vec3() + I64Vec3::ONE,
        }
    }

    /// Turn every component that can no longer reach an anchor from
    /// `freed` into a falling construct, pushed over away from `cutter`.
    fn detach_unsupported(&mut self, freed: &[Brick], cutter: Option<DVec3>) {
        if freed.is_empty() {
            return;
        }
        let falling = connect::unsupported_with(
            |b| {
                let reach = self.reach(b);
                self.load_around(reach);
                connect::connected(&self.reg, &self.world, b)
            },
            freed,
        );
        for bricks in falling {
            // Grass whose ground is gone is gone with it, rather than lying
            // about as a hundred loose tufts.
            if bricks.iter().all(|b| self.is_soft(b)) {
                for b in &bricks {
                    self.take_out(b);
                }
            } else {
                self.lift_out(bricks, cutter);
            }
        }
    }

    /// Whether `b` is a plant that gives way.
    pub(crate) fn is_soft(&self, b: &Brick) -> bool {
        self.reg.get(b.kind.shape).is_some_and(|s| s.is_soft())
    }

    /// Whether anything that doesn't give way is where `b` would go.
    pub(crate) fn in_the_way(&self, b: &Brick) -> bool {
        let way = self.world.overlapping(&self.reg, b);
        way.iter().any(|o| !self.is_soft(o))
    }

    /// Take out the grass where `b` goes (unless it's a plant itself).
    pub(crate) fn flatten(&mut self, b: &Brick) {
        if self.is_soft(b) {
            return;
        }
        for o in self.world.overlapping(&self.reg, b) {
            if self.is_soft(&o) {
                self.take_out(&o);
            }
        }
    }

    /// Take `b` out of the world, telling clients.
    fn take_out(&mut self, b: &Brick) {
        let Some(r) = self.world.find(&self.reg, b.key()) else {
            return;
        };
        self.world.remove(&self.reg, r);
        self.flow_into(b);
        let (section, from_version) = self.touched(r.section);
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Remove(WireBrick::new(b)),
            None,
        );
    }

    /// Take `bricks` out of the world and make them a construct, pushed
    /// over away from `cutter` if given. Returns its index.
    fn lift_out(&mut self, bricks: Vec<Brick>, cutter: Option<DVec3>) -> usize {
        // Cables strung between its bricks go with it; those to anything
        // else come down. Each its own edit, before the bricks'.
        let exits: HashSet<I64Vec3> = bricks
            .iter()
            .flat_map(|b| cable::all_exits(&self.reg, b))
            .map(|(p, _)| p)
            .collect();
        let near: HashSet<Cable> = exits
            .iter()
            .map(|&p| SectionPos::containing(p))
            .collect::<HashSet<_>>()
            .into_iter()
            .flat_map(|s| self.world.cables_near(s, 1))
            .collect();
        self.untie_from(|p| exits.contains(&p));
        let mut cables = Vec::new();
        for c in near {
            let (a, b) = (exits.contains(&c.a()), exits.contains(&c.b()));
            if !(a || b) {
                continue;
            }
            if let Some(section) = self.world.remove_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Uncable(c), None);
                if a && b {
                    cables.push(c);
                }
            }
        }
        for b in &bricks {
            self.take_out(b);
        }
        // Its batteries take their charge with them.
        let fills: HashMap<I64Vec3, f32> = bricks
            .iter()
            .filter_map(|b| Some((b.pos, self.grid.take_fill(b.pos)?)))
            .collect();
        log::debug!("{} bricks fall", bricks.len());
        self.add_construct(bricks, cables, fills, cutter)
    }

    /// Make a construct of `bricks`, with the `cables` between them and
    /// their batteries as full as `fills` says, pushed over away from
    /// `cutter` if given. Returns its index.
    fn add_construct(
        &mut self,
        bricks: Vec<Brick>,
        cables: Vec<Cable>,
        fills: HashMap<I64Vec3, f32>,
        cutter: Option<DVec3>,
    ) -> usize {
        self.next_construct += 1;
        let id = self.next_construct;
        let wire: Vec<WireBrick> = bricks.iter().map(WireBrick::new).collect();
        let bounds = bricks
            .iter()
            .map(|b| self.reach(b))
            .reduce(|a, b| WorldBox {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            })
            .expect("components are not empty");
        let centre = (bounds.min + bounds.max) / 2;
        // Topple away from whoever cut it.
        let away = cutter
            .map(|p| centre.as_dvec3() - p)
            .map(|d| DVec3::new(d.x, 0.0, d.z).normalize_or_zero())
            .unwrap_or_default();
        let spin = DVec3::Y.cross(away) * TOPPLE_SPIN;
        // Turning about the base, not the centre: the centre moves.
        let push = away * TOPPLE_SPIN * (centre.y - bounds.min.y) as f64;
        let body = self
            .physics
            .add_body(&self.reg, &bricks, centre, spin, push);
        for c in &mut self.clients {
            c.send(ServerMsg::ConstructSpawn {
                id,
                bricks: wire.clone(),
                centre: centre.to_array(),
                cables: cables.clone(),
            });
        }
        self.constructs_unsaved = true;
        self.constructs.push(Construct {
            id,
            bricks,
            centre,
            body,
            asleep: false,
            ride: None,
            rotor: None,
            cables,
            ropes: Vec::new(),
            berth: None,
            machine: None,
            input: Default::default(),
            lit: Vec::new(),
            fills,
            levels: Vec::new(),
            looks: Vec::new(),
        });
        let k = self.constructs.len() - 1;
        self.light_up(k);
        k
    }

    /// Whether client `i` already drives something, or can't drive (not
    /// said hello or where they are). Returns their eye otherwise.
    fn may_drive(&self, i: usize) -> Option<DVec3> {
        let c = &self.clients[i];
        let (Some(_), Some(eye)) = (c.player, c.pos) else {
            return None;
        };
        let id = c.id;
        let driving = self
            .constructs
            .iter()
            .any(|k| k.ride.as_ref().is_some_and(|r| r.client == id));
        (!driving).then_some(eye)
    }

    /// Client `i` wants to drive from `seat`: lift the seat and every
    /// brick joined to it (short of anchors) out of the world as a
    /// construct they drive.
    fn board(&mut self, i: usize, seat: WireBrick) {
        let Some(eye) = self.may_drive(i) else {
            return;
        };
        let Some(seat) = seat
            .brick(&self.reg)
            .filter(|s| self.reg.get(s.kind.shape).is_some_and(|s| s.is_seat()))
        else {
            return;
        };
        let reach = self.reach(&seat);
        self.load_around(reach);
        let mid = (reach.min + reach.max).as_dvec3() / 2.0;
        if self.world.find(&self.reg, seat.key()).is_none() || mid.distance(eye) > BOARD_REACH {
            return;
        }

        // Everything joined to the seat short of the world's own bricks:
        // what rests on the ground (as a vehicle set down with G does)
        // comes too.
        let mut bricks = vec![seat];
        let mut seen = HashSet::from([seat.key()]);
        let mut k = 0;
        while k < bricks.len() {
            let b = bricks[k];
            k += 1;
            let reach = self.reach(&b);
            self.load_around(reach);
            for n in connect::connected(&self.reg, &self.world, &b) {
                if n.flags.contains(BrickFlags::NATURAL) || !seen.insert(n.key()) {
                    continue;
                }
                bricks.push(n);
                if bricks.len() > MAX_VEHICLE_BRICKS {
                    self.clients[i].send(ServerMsg::Chat(format!(
                        "too big to drive: more than {MAX_VEHICLE_BRICKS} bricks"
                    )));
                    return;
                }
            }
        }
        let k = self.lift_out(bricks, None);
        self.drive(i, k, seat);
    }

    /// Client `i` wants to drive construct `id` from its brick `seat` (as
    /// the construct was spawned).
    fn board_construct(&mut self, i: usize, id: u32, seat: WireBrick) {
        let Some(eye) = self.may_drive(i) else {
            return;
        };
        let Some(k) = self.constructs.iter().position(|c| c.id == id) else {
            return;
        };
        let c = &self.constructs[k];
        let Some(seat) = seat.brick(&self.reg) else {
            return;
        };
        let is_seat = self.reg.get(seat.kind.shape).is_some_and(|s| s.is_seat());
        if c.ride.is_some()
            || c.rotor.is_some()
            || !is_seat
            || !c.bricks.iter().any(|b| b.key() == seat.key())
            || self.distance_to(c.body, eye) > BOARD_REACH
            || c.bricks.len() > MAX_VEHICLE_BRICKS
        {
            return;
        }
        self.take_berth(k);
        self.drive(i, k, seat);
    }

    /// How far `eye` is from a body's bounds, in units.
    fn distance_to(&self, body: rapier3d::prelude::RigidBodyHandle, eye: DVec3) -> f64 {
        let b = self.physics.bounds(body);
        eye.clamp(b.min.as_dvec3(), b.max.as_dvec3()).distance(eye)
    }

    /// Client `i` drives construct `k` from its `seat`.
    fn drive(&mut self, i: usize, k: usize, seat: Brick) {
        let id = self.clients[i].id;
        let Some(shape) = self.reg.get(seat.kind.shape) else {
            return;
        };
        // Where the driver sits: the middle of the seat's front half.
        let base = shape
            .placed_boxes(seat.orient)
            .next()
            .expect("a seat has boxes")
            .to_world(seat.pos);
        let sit = DVec3::new(
            (base.min.x + base.max.x) as f64 / 2.0,
            base.max.y as f64,
            (base.min.z + base.max.z) as f64 / 2.0,
        );
        let forward = seat.orient.apply(IVec3::NEG_Z).as_dvec3();
        let c = &mut self.constructs[k];
        let (lo, hi) = c
            .bricks
            .iter()
            .filter_map(|b| {
                Some(
                    self.reg
                        .get(b.kind.shape)?
                        .placed_bounds(b.orient)
                        .to_world(b.pos),
                )
            })
            .fold((I64Vec3::MAX, I64Vec3::MIN), |(lo, hi), w| {
                (lo.min(w.min), hi.max(w.max))
            });
        let centre = c.centre.as_dvec3();
        let inset = UNITS_PER_STUD as f64 / 2.0;
        let (lo, hi) = (lo.as_dvec3() + inset, hi.as_dvec3() - inset);
        let corners = [(lo.x, lo.z), (hi.x, lo.z), (lo.x, hi.z), (hi.x, hi.z)]
            .map(|(x, z)| DVec3::new(x, lo.y, z) - centre)
            .to_vec();
        // Its own machinery runs while it's driven: key sensors read the
        // pilot's keys, motors run as they're wired, and its wheels and
        // propellers drive it (§5.5).
        let machine =
            superbrick_common::machine::Machine::new(&self.reg, &c.bricks, &c.cables, &c.fills);
        let (wheels, propellers) = drives(&machine, centre, forward);
        let lift: f32 = propellers
            .iter()
            .filter(|p| p.axis.y.abs() > 0.7)
            .map(|p| p.push)
            .sum();
        // On wheels, each wheel holds it up where it is; without, springs
        // at its bottom corners.
        let mut drive = if wheels.is_empty() {
            physics::Drive::hover(corners)
        } else {
            physics::Drive::default()
        };
        let any_driven =
            wheels.iter().any(|w| w.speed.is_some()) || propellers.iter().any(|p| p.push > 0.0);
        let has_keys = machine.has_keys();
        drive.wheels = wheels;
        drive.propellers = propellers;
        c.ride = Some(Driving { client: id });
        c.machine = Some(machine);
        c.input = Default::default();
        c.asleep = false;
        self.physics.wake(c.body);
        self.physics.drive(c.body, drive, forward);
        let weight = self.physics.weight(c.body);
        let say = if lift > 0.0 && lift < weight {
            Some(format!(
                "its propellers lift only {:.0}% of its weight: more, bigger or faster ones",
                100.0 * lift / weight
            ))
        } else if !any_driven {
            Some(
                "nothing aboard drives it: a powered motor has to turn its wheels or propellers"
                    .into(),
            )
        } else if !has_keys {
            Some("no key sensors aboard: its motors run on their own; wire key sensors to them to steer".into())
        } else {
            None
        };
        if let Some(text) = say {
            self.clients[i].send(ServerMsg::Chat(text));
        }
        let ride = protocol::Ride {
            id: c.id,
            seat: (sit - centre).to_array(),
            forward: forward.to_array(),
        };
        log::info!(
            "player {id} drives construct {} ({} bricks)",
            c.id,
            c.bricks.len()
        );
        self.clients[i].send(ServerMsg::Riding(Some(ride)));
        self.light_up(k);
    }

    /// One gate delay on for the machinery of every driven construct, with
    /// its pilot's keys: what it drives changes as its motors do.
    fn run_machines(&mut self) {
        let day = self.day();
        for k in 0..self.constructs.len() {
            let c = &mut self.constructs[k];
            let Some(m) = c.machine.as_mut() else {
                continue;
            };
            if m.step(&c.input, day) {
                let forward = self.physics.forward(c.body).unwrap_or(DVec3::NEG_Z);
                let (wheels, propellers) = drives(m, c.centre.as_dvec3(), forward);
                self.physics.redrive(c.body, wheels, propellers);
                self.light_up(k);
            }
        }
    }

    /// Tell players which of construct `k`'s pipes and fibres are lit
    /// (those its machine lights, or none if it has none) and how full its
    /// batteries look, if that changed.
    fn light_up(&mut self, k: usize) {
        let c = &mut self.constructs[k];
        let mut lit: Vec<([i64; 3], i8)> = c
            .machine
            .as_ref()
            .map(|m| {
                m.lit()
                    .into_iter()
                    .map(|(p, l)| (p.to_array(), l))
                    .collect()
            })
            .unwrap_or_default();
        lit.sort_unstable();
        let levels = c.levels_now();
        let mut looks: Vec<([i64; 3], u32)> = c
            .machine
            .as_ref()
            .map(|m| {
                m.looks()
                    .into_iter()
                    .filter(|(_, l)| l.0 != 0)
                    .map(|(p, l)| (p.to_array(), l.0))
                    .collect()
            })
            .unwrap_or_default();
        looks.sort_unstable();
        if lit == c.lit && levels == c.levels && looks == c.looks {
            return;
        }
        c.lit = lit;
        c.levels = levels;
        c.looks = looks;
        let msg = c.lit_msg();
        for client in &mut self.clients {
            if client.player.is_some() && !client.gone {
                client.send(msg.clone());
            }
        }
    }

    /// Client `i` asks to set construct `id` back into the world, where it
    /// is: it then connects and holds like anything built.
    fn settle(&mut self, i: usize, id: u32) {
        let Some(eye) = self.clients[i].pos else {
            return;
        };
        let Some(k) = self.constructs.iter().position(|c| c.id == id) else {
            return;
        };
        let c = &self.constructs[k];
        if c.ride.is_some() || c.rotor.is_some() || self.distance_to(c.body, eye) > SETTLE_REACH {
            return;
        }
        self.land(k);
    }

    /// Client `id` stops driving, if they were: their vehicle coasts and
    /// lands like anything else.
    fn release(&mut self, id: u32) {
        for k in 0..self.constructs.len() {
            let c = &mut self.constructs[k];
            if c.ride.as_ref().is_some_and(|r| r.client == id) {
                c.ride = None;
                c.fills = c.fills_now();
                c.machine = None;
                c.input = Default::default();
                self.physics.release(c.body);
                self.light_up(k);
            }
        }
        if let Some(client) = self.clients.iter_mut().find(|c| c.id == id && !c.gone) {
            client.send(ServerMsg::Riding(None));
        }
    }

    /// Simulate the constructs for a tick. Those at rest sleep, and are
    /// left out until something wakes them.
    fn step_constructs(&mut self) {
        // Nobody near to see it, a construct waits: one afloat would never
        // rest otherwise.
        for c in &self.constructs {
            let (at, _) = self.physics.pose(c.body);
            let near = |p: DVec3| (p - at).with_y(0.0).length() < WATCHED;
            // (Someone who hasn't said where they are may be.)
            let watched = (self.clients.iter()).any(|c| c.pos.is_none_or(near));
            if watched || c.ride.is_some() || c.rotor.is_some() {
                self.physics.let_go(c.body);
            } else {
                self.physics.hold(c.body);
            }
        }
        // What they could hit this tick: the world around each. Sleeping
        // ones too, while anything moves: taking the ground from under a
        // sleeping body wakes it, so it would never rest.
        if self.constructs.iter().all(|c| self.physics.asleep(c.body)) {
            self.physics.sync_statics(&self.reg, &self.world, &[]);
            self.mirrored = Mirrored::default();
            return;
        }
        self.physics
            .set_sea(self.seed, self.weather_secs(), self.forced.map(|f| f.0));
        if !self.is_mirrored() {
            self.mirror();
        }
        let players: Vec<(u32, DVec3)> = self
            .clients
            .iter()
            .filter_map(|c| c.pos.map(|p| (c.id, p)))
            .collect();
        self.physics.follow(&self.world, &players);
        self.physics.step();
        if !self.physics.pushes.is_empty() {
            // To each client whose own patch they could be in.
            let reach =
                (superbrick_common::waves::SIDE as i64 * superbrick_common::waves::CELL) as f64;
            let cell = superbrick_common::waves::CELL as f64;
            for client in &mut self.clients {
                let Some(at) = client.pos else {
                    continue;
                };
                let near: Vec<_> = self
                    .physics
                    .pushes
                    .iter()
                    .filter(|p| {
                        (p.x as f64 * cell - at.x).abs() < reach
                            && (p.z as f64 * cell - at.z).abs() < reach
                    })
                    .copied()
                    .collect();
                if !near.is_empty() {
                    client.send(ServerMsg::Waves(near));
                }
            }
        }

        for c in &mut self.constructs {
            let asleep = self.physics.asleep(c.body);
            if asleep && c.asleep {
                continue;
            }
            // Once more as it falls asleep, so clients see where it rests.
            c.asleep = asleep;
            self.constructs_unsaved |= c.berth.is_none();
            let msg = self.physics.motion(c.id, c.body, c.centre);
            for client in &mut self.clients {
                client.send(msg.clone());
            }
        }
    }

    /// Whether the physics still has all of the world that constructs could
    /// meet this tick, as it is now.
    fn is_mirrored(&self) -> bool {
        let same =
            |(p, v): &(SectionPos, Option<u64>)| self.world.section(*p).map(|s| s.version()) == *v;
        let held = |c: &&Construct| self.physics.is_held(c.body);
        self.mirrored.sections.iter().all(same)
            && self.constructs.iter().filter(|c| !held(c)).all(|c| {
                let b = self.physics.bounds(c.body);
                // As far as it gets, and the water round it that says how
                // high the waves are there.
                let far = self.physics.speed(c.body) * 2.0 / TICK_HZ as f64;
                let reach = I64Vec3::splat(2 * superbrick_common::swell::CELL + 10 + far as i64);
                (self.mirrored.round.get(&c.body)).is_some_and(|r| {
                    r.min.cmple(b.min - reach).all() && r.max.cmpge(b.max + reach).all()
                })
            })
    }

    /// Show the physics the world round each construct: enough of it that
    /// this needn't be done every tick.
    fn mirror(&mut self) {
        self.mirrored.round = (self.constructs.iter())
            .filter(|c| !self.physics.is_held(c.body))
            .map(|c| (c.body, round_about(self.physics.bounds(c.body))))
            .collect();
        let regions = merged(self.mirrored.round.values().copied().collect());
        let mut sections = HashSet::new();
        for &r in &regions {
            let r = self.felt_round(r);
            self.load_around(r);
            sections.extend(sections_round(r));
        }
        self.mirrored.sections = (sections.into_iter())
            .map(|p| (p, self.world.section(p).map(|s| s.version())))
            .collect();
        self.physics.sync_statics(&self.reg, &self.world, &regions);
    }

    /// Wake every construct near `region`: the world it rests on changed.
    pub(crate) fn wake_near(&mut self, region: WorldBox) {
        let margin = I64Vec3::splat(UNITS_PER_STUD as i64);
        for c in &mut self.constructs {
            let b = self.physics.bounds(c.body);
            let near =
                b.min.cmple(region.max + margin).all() && b.max.cmpge(region.min - margin).all();
            if near && self.physics.asleep(c.body) {
                self.physics.wake(c.body);
            }
        }
    }

    /// The occupancy boxes of `b`, in world units.
    pub(crate) fn boxes_of(&self, b: &Brick) -> Vec<WorldBox> {
        self.reg
            .get(b.kind.shape)
            .map(|s| {
                s.placed_boxes(b.orient)
                    .map(|x| x.to_world(b.pos))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether some solid brick (not water) touches `b` from below.
    fn rests_on_something(&self, b: &Brick) -> bool {
        let mut rests = false;
        for under in self.boxes_of(b) {
            let slab = WorldBox {
                min: I64Vec3::new(under.min.x, under.min.y - 1, under.min.z),
                max: I64Vec3::new(under.max.x, under.min.y, under.max.z),
            };
            self.world.query(&self.reg, slab, |_, o| {
                if o.key() == b.key() || self.is_soft(&o) {
                    return;
                }
                let hit = self
                    .boxes_of(&o)
                    .iter()
                    .any(|x| x.min.cmplt(slab.max).all() && x.max.cmpgt(slab.min).all());
                rests |= hit;
            });
        }
        rests
    }

    /// `removed` was taken out: bricks that rested on it (debris lying
    /// there, anchored by resting) and now rest on nothing stop anchoring,
    /// and go to `freed` to be checked like its other neighbours.
    fn unrest_above(&mut self, removed: &Brick, freed: &mut Vec<Brick>) {
        let mut above = Vec::new();
        for top in self.boxes_of(removed) {
            let slab = WorldBox {
                min: I64Vec3::new(top.min.x, top.max.y, top.min.z),
                max: I64Vec3::new(top.max.x, top.max.y + 1, top.max.z),
            };
            self.world.query(&self.reg, slab, |_, o| {
                if o.flags.contains(BrickFlags::RESTING) && !above.contains(&o) {
                    above.push(o);
                }
            });
        }
        for b in above {
            if !self.rests_on_something(&b) {
                let flags = BrickFlags(b.flags.0 & !BrickFlags::RESTING.0);
                freed.extend(self.reflag(b, flags));
            }
        }
    }

    /// Change a brick's flags in place. Clients don't see flags, so this
    /// isn't an edit for them: the section keeps its version (or their
    /// next edit wouldn't follow on), but is saved.
    fn reflag(&mut self, b: Brick, flags: BrickFlags) -> Option<Brick> {
        let r = self.world.find(&self.reg, b.key())?;
        let version = self.world.section(r.section)?.version();
        self.world.remove(&self.reg, r);
        let b = Brick { flags, ..b };
        self.world.place(&self.reg, b).expect("same place");
        self.world.set_version(r.section, version);
        self.modified.insert(r.section);
        self.unsaved.insert(r.section);
        Some(b)
    }

    /// Put construct `i`'s bricks back into the world where its body is,
    /// turned to the nearest lattice orientation and moved onto the stud
    /// grid. Bricks that end up resting on something without connecting
    /// to it become anchors.
    fn land(&mut self, i: usize) {
        // (Held fast there, it needs none of the ropes it was tied up with.)
        self.take_berth(i);
        let c = self.constructs.remove(i);
        let (moved, rot) = self.physics.pose(c.body);
        self.physics.remove_body(c.body);
        let turn = Orientation::nearest(rot);
        let reg = &self.reg;
        let offset = |b: &Brick| {
            reg.get(b.kind.shape)
                .map_or(IVec3::ZERO, |s| s.placement_offset(b.orient))
                .as_i64vec3()
        };
        // Where the first brick's shape origin goes; the rest keep their
        // places relative to it, turned exactly.
        let first = c.bricks[0];
        let anchor0 = first.pos + offset(&first);
        let to0 = moved + turn.quat() * (anchor0 - c.centre).as_dvec3();
        let orient0 = first.orient.then(turn);
        let pos0 = to0
            - offset(&Brick {
                orient: orient0,
                ..first
            })
            .as_dvec3();
        let grid = DVec3::new(
            UNITS_PER_STUD as f64,
            UNITS_PER_PLATE as f64,
            UNITS_PER_STUD as f64,
        );
        let pos0 = ((pos0 / grid).round() * grid).as_i64vec3();
        let base = pos0
            + offset(&Brick {
                orient: orient0,
                ..first
            });
        let landed: Vec<Brick> = c
            .bricks
            .iter()
            .map(|b| {
                let orient = b.orient.then(turn);
                let rel = turn.apply((b.pos + offset(b) - anchor0).as_ivec3());
                let moved = Brick {
                    orient,
                    flags: Default::default(),
                    ..*b
                };
                Brick {
                    pos: base + rel.as_i64vec3() - offset(&moved),
                    ..moved
                }
            })
            .collect();

        // Lift it clear of anything it would overlap, if a little will do.
        let lift = (0..=LIFT_PLATES)
            .map(|k| I64Vec3::new(0, k * UNITS_PER_PLATE as i64, 0))
            .find(|&up| {
                landed.iter().all(|b| {
                    let b = Brick {
                        pos: b.pos + up,
                        ..*b
                    };
                    let reach = self.reach(&b);
                    self.load_around(reach);
                    !self.in_the_way(&b)
                })
            })
            .unwrap_or(I64Vec3::ZERO);
        // Its cables, moved as its bricks are.
        let to = |p: I64Vec3| base + turn.apply((p - anchor0).as_ivec3()).as_i64vec3() + lift;
        let cables: Vec<Cable> = c
            .cables
            .iter()
            .map(|k| k.moved(to, |d| turn.apply_dir(d)))
            .collect();
        // Its batteries keep their charge where they land.
        let fills = c.fills_now();
        for (old, new) in c.bricks.iter().zip(&landed) {
            if let Some(&f) = fills.get(&old.pos) {
                self.grid.put_fill(new.pos + lift, f);
            }
        }
        // Each edit sent as it's made, so each follows on from the last.
        let mut placed = Vec::new();
        for b in &landed {
            let b = Brick {
                pos: b.pos + lift,
                ..*b
            };
            let reach = self.reach(&b);
            self.load_around(reach);
            self.flatten(&b);
            match self.world.place(&self.reg, b) {
                Ok(r) => {
                    placed.push(b);
                    let (section, from_version) = self.touched(r.section);
                    self.broadcast_edit(
                        section,
                        from_version,
                        EditOp::Place(WireBrick::new(&b)),
                        None,
                    );
                }
                Err(err) => log::warn!("construct {} brick lost on landing: {err:?}", c.id),
            }
        }
        self.put_cables(&cables);
        // Whatever doesn't connect to an anchor lies where it fell: the
        // bricks it rests on the ground with anchor it.
        for group in connect::unsupported(&self.reg, &self.world, &placed) {
            for b in group {
                if self.rests_on_something(&b) {
                    self.reflag(b, b.flags | BrickFlags::RESTING);
                }
            }
        }
        log::debug!(
            "construct {} landed: {} of {} bricks, turned {turn:?}",
            c.id,
            placed.len(),
            c.bricks.len()
        );
        // Drawn as centre + offset + rot (p - centre), a point p of it as
        // built lands at base + lift + turn (p - anchor0).
        let rot = turn.quat();
        let landed = (base + lift - c.centre).as_dvec3() + rot * (c.centre - anchor0).as_dvec3();
        let landed = Some((landed, rot.as_quat().to_array()));
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone { id: c.id, landed });
        }
        self.constructs_unsaved = true;
        // Anything still held by nothing (set down in mid-air) falls again.
        let placed: Vec<Brick> = placed
            .iter()
            .filter_map(|b| self.world.get(self.world.find(&self.reg, b.key())?))
            .collect();
        for group in connect::unsupported(&self.reg, &self.world, &placed) {
            self.lift_out(group, None);
        }
    }

    /// String `cables` back into the world (set down with their bricks),
    /// those whose connectors are both there.
    pub(crate) fn put_cables(&mut self, cables: &[Cable]) {
        for &c in cables {
            if !self.can_string(&c) {
                continue;
            }
            if let Some(section) = self.world.add_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Cable(c), None);
            }
        }
    }

    /// Load every section whose bricks could overlap `b`.
    pub(crate) fn load_around(&mut self, b: WorldBox) {
        for pos in sections_round(b) {
            self.load(pos);
        }
    }

    /// `region` round a construct, and on a great ocean all the water under
    /// it its waves reach.
    fn felt_round(&self, mut region: WorldBox) -> WorldBox {
        if self.physics.rough_at(region) {
            let deep = superbrick_common::swell::FULL_DEPTH as i64;
            region.min.y = region.min.y.min(SEA_LEVEL - deep);
            region.max.y = region.max.y.max(SEA_LEVEL + 1);
        }
        region
    }

    /// Bring a section into `world`: from the saves, else the generator.
    fn load(&mut self, pos: SectionPos) {
        if !self.loaded.insert(pos) {
            return;
        }
        let section = match self.load_saved(pos) {
            Some(s) => {
                self.modified.insert(pos);
                s
            }
            None => self.wg.generate(&self.reg, pos),
        };
        self.take_in(pos, section);
    }

    /// Put a section just loaded into `world`.
    fn take_in(&mut self, pos: SectionPos, section: Section) {
        if !self.grid.has(pos) {
            self.grid.set(&self.reg, pos, Some(&section));
        }
        let saved = self.modified.contains(&pos);
        if !section.is_empty() {
            self.world.insert_section(pos, section);
            if saved {
                self.wake_loose(pos);
            }
        }
    }

    fn load_saved(&mut self, pos: SectionPos) -> Option<Section> {
        let blob = match self.saves.as_mut()?.load(pos) {
            Ok(blob) => blob?,
            Err(err) => {
                log::error!("loading section {:?}: {err}", pos.0);
                return None;
            }
        };
        let decoded = compress::decompress(&blob)
            .map_err(|e| e.to_string())
            .and_then(|raw| encode::decode(&raw, &self.reg).map_err(|e| e.to_string()));
        match decoded {
            Ok((section, meta)) => {
                if meta.gen_version < BOATS_SINCE {
                    self.before_boats.insert(pos);
                }
                Some(section)
            }
            Err(err) => {
                log::error!("decoding saved section {:?}: {err}", pos.0);
                // The generator's takes its place, and may be saved over
                // it: keep what was there.
                let name = format!("unreadable.{}.{}.{}.bin", pos.0.x, pos.0.y, pos.0.z);
                let saves = self.saves.as_mut().expect("loaded from");
                if let Err(err) = saves.set_aside(&name, &blob) {
                    log::error!("keeping {name}: {err}");
                }
                None
            }
        }
    }

    /// The compressed blob of a loaded section.
    fn blob(&self, pos: SectionPos) -> Vec<u8> {
        let empty = Section::new();
        let section = self.world.section(pos).unwrap_or(&empty);
        let meta = SectionMeta {
            gen_version: GEN_VERSION,
            pristine: !self.modified.contains(&pos),
        };
        compress::compress(&encode::encode(section, &self.reg, meta))
    }

    /// Write modified sections, and where players are, to the saves.
    pub fn save(&mut self) {
        if let Some(saves) = self.saves.as_mut() {
            let clock = SavedClock {
                ticks: self.ticks,
                day_shift: self.day_shift,
                forced: self
                    .forced
                    .map(|(w, until)| (w, until.saturating_sub(self.ticks))),
            };
            let mut data = CLOCK_MAGIC.to_vec();
            data.extend(bitcode::encode(&clock));
            if let Err(err) = saves.save_clock(&data) {
                log::error!("saving the clock: {err}");
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && let Some(data) = self.fauna.to_save()
        {
            match saves.save_pets(&data) {
                Ok(()) => self.fauna.has_saved(data),
                Err(err) => log::error!("saving pets: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.seen_unsaved
        {
            let list: Vec<SavedPlayer> = self
                .seen
                .iter()
                .map(|(&id, &seen)| SavedPlayer {
                    id,
                    seen,
                    kept: self.kept.get(&id).cloned(),
                })
                .collect();
            let mut data = PLAYERS_MAGIC.to_vec();
            data.extend(bitcode::encode(&list));
            match saves.save_players(&data) {
                Ok(()) => self.seen_unsaved = false,
                Err(err) => log::error!("saving players: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.constructs_unsaved
        {
            let list: Vec<SavedConstruct> = self
                .constructs
                .iter()
                .filter(|c| c.berth.is_none())
                .map(|c| {
                    let (at, rot) = self.physics.pose(c.body);
                    SavedConstruct {
                        id: c.id,
                        bricks: c.bricks.iter().map(WireBrick::new).collect(),
                        centre: c.centre.to_array(),
                        at: at.to_array(),
                        rot: rot.to_array(),
                        rotor: c.rotor.map(|r| {
                            (
                                r.hub.to_array(),
                                r.pivot.to_array(),
                                r.axis,
                                r.angle,
                                r.last,
                            )
                        }),
                        cables: c.cables.clone(),
                        fills: c
                            .fills_now()
                            .into_iter()
                            .map(|(p, f)| (p.to_array(), f))
                            .collect(),
                        ropes: c.ropes.clone(),
                    }
                })
                .collect();
            let shapes = (0..self.reg.len())
                .map(|i| {
                    self.reg
                        .get(superbrick_common::shape::ShapeId(i as u16))
                        .map_or_else(String::new, |s| s.name.clone())
                })
                .collect();
            let mut data = CONSTRUCTS_MAGIC.to_vec();
            data.extend(bitcode::encode(&SavedConstructs {
                shapes,
                list,
                taken: self.berths.taken(),
            }));
            match saves.save_constructs(&data) {
                Ok(()) => self.constructs_unsaved = false,
                Err(err) => log::error!("saving constructs: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.signals_unsaved
        {
            let saved = SavedSignals {
                pipes: self
                    .grid
                    .saved_pipes()
                    .iter()
                    .map(|&(p, l)| (p.to_array(), l))
                    .collect(),
                batteries: self
                    .grid
                    .saved_fills()
                    .into_iter()
                    .map(|(p, f)| (p.to_array(), f))
                    .collect(),
            };
            let mut data = SIGNALS_MAGIC.to_vec();
            data.extend(bitcode::encode(&saved));
            match saves.save_signals(&data) {
                Ok(()) => self.signals_unsaved = false,
                Err(err) => log::error!("saving signals: {err}"),
            }
        }
        if self.unsaved.is_empty() || self.saves.is_none() {
            return;
        }
        let batch: Vec<_> = self
            .unsaved
            .iter()
            .map(|&p| {
                let version = self.world.section(p).map_or(0, |s| s.version());
                (p, self.blob(p), version)
            })
            .collect();
        let saves = self.saves.as_mut().expect("checked above");
        match saves.save(&batch) {
            Ok(()) => {
                log::info!("saved {} sections", batch.len());
                self.unsaved.clear();
            }
            Err(err) => log::error!("saving: {err}"),
        }
    }

    fn stream(&mut self, i: usize) {
        let mut budget = SECTIONS_PER_TICK;
        // The nearest ones' heights are found first, many at once.
        let next: Vec<Slab> = (self.clients[i].pending.iter().rev())
            .take(SURVEYED_AHEAD)
            .copied()
            .collect();
        for col in next {
            self.is_surveyed(col);
        }
        while budget > 0 && !self.clients[i].gone {
            if let Some(&col) = self.clients[i].pending.last()
                && !self.is_surveyed(col)
            {
                break;
            }
            let Some(col) = self.clients[i].pending.pop() else {
                break;
            };
            let (layer, at) = col;
            let first = layer.span().0;
            // Down to one below the lowest surface section of this column
            // and its neighbours, so every surface section a client meshes
            // has all its neighbours, also where the ground steps down.
            // As far down as players have dug, too, and as this one is.
            let lo = (-1..=1)
                .flat_map(|z| (-1..=1).map(move |x| IVec2::new(x, z)))
                .map(|d| {
                    let col = (layer, at + d);
                    let built = self.built(col).map_or(i32::MAX, |b| b.0);
                    self.bounds(col).0.min(built)
                })
                .min()
                .expect("nine columns")
                .saturating_sub(1)
                .min(self.clients[i].down_to(col))
                .max(first);
            let built = self.built(col).map_or(i32::MIN, |b| b.1);
            let top = self.bounds(col).1.max(built);
            self.clients[i].send(ServerMsg::Column {
                x: at.x,
                z: at.y,
                top,
                layer,
            });
            // (None of an empty one.)
            for y in lo.min(top.max(first))..=top {
                let pos = protocol::section_in(at.x, y, at.y);
                let data = self.section_data(pos);
                self.clients[i].send(ServerMsg::Section { pos, data });
                self.grid.want(pos);
            }
            budget = budget.saturating_sub((top - lo + 1).max(1) as usize);
            self.clients[i].sent.insert(col, lo.min(top.max(first)));
        }
    }

    fn fauna_now(&self) -> fauna::Now {
        fauna::Now {
            tick: self.ticks,
            seed: self.seed,
            day: self.day(),
        }
    }

    /// The animals' tick: look after their map, let them do what they do,
    /// and tell players about it.
    fn animals(&mut self) {
        if !self.fauna.on {
            return;
        }
        let tell = self.ticks.is_multiple_of(PLAYERS_INTERVAL);
        if tell {
            let clients = &self.clients;
            (self.fauna).keep_clients(|id| clients.iter().any(|c| c.id == id && c.pos.is_some()));
            let dt = PLAYERS_INTERVAL as f64 / TICK_HZ as f64;
            for c in &self.clients {
                if let (Some(pos), Some(player)) = (c.pos, c.player) {
                    let feet = pos - DVec3::Y * c.posture.eye();
                    let mut w = fauna::Fauna::watcher(c.id, player, feet, c.yaw as f64);
                    let rides = |k: &Construct| k.ride.as_ref().is_some_and(|r| r.client == c.id);
                    w.afoot = self.kept.get(&player).is_none_or(|k| k.walking)
                        && !self.constructs.iter().any(rides);
                    w.posture = c.posture;
                    self.fauna.see(w, dt, self.ticks);
                }
            }
            for slab in self.fauna.wants(self.ticks) {
                self.look_over(slab);
            }
        }
        // Whether it's raining on them, now and then.
        if self.ticks.is_multiple_of(60) {
            let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
            for c in &self.clients {
                if let Some(p) = c.pos {
                    let look = weather::at(self.seed, p.x, p.z, secs, forced);
                    let wet = look.rain > 0.3 && realms::weather(p.y) > 0.5;
                    self.fauna.set_rain(c.id, wet);
                }
            }
        }
        let now = self.fauna_now();
        self.fauna.tick(now);
        for (client, push) in self.fauna.take_shoves() {
            if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                c.send(ServerMsg::Shove(push.as_vec3().to_array()));
            }
        }
        if tell {
            for c in &mut self.clients {
                if let (Some(pos), Some(player)) = (c.pos, c.player)
                    && let Some(msg) = self.fauna.tell(c.id, player, pos, self.ticks)
                {
                    c.send(msg);
                }
            }
        }
    }

    /// Have the animals' map of `slab` made (again), with what's changed
    /// there since it was generated.
    fn look_over(&mut self, slab: Slab) {
        if !(self.ahead.as_ref()).is_some_and(|a| a.has_room_for_ground()) {
            return;
        }
        let parts = ground::FROM.map(|d| {
            let of = (slab.0, slab.1 + d);
            let mut given = Vec::new();
            if let Some((lo, hi)) = self.built(of) {
                for y in lo..=hi {
                    let pos = protocol::section_in(of.1.x, y, of.1.y);
                    if self.modified.contains(&pos)
                        && let Some(s) = self.world.section_arc(pos)
                    {
                        given.push((y, ground::Given::Whole(s.clone())));
                    } else if let Some(Ok(Some(blob))) = self.saves.as_mut().map(|s| s.load(pos)) {
                        given.push((y, ground::Given::Saved(blob)));
                    }
                }
            }
            (self.changes.get(&of).copied().unwrap_or(0), given)
        });
        let ahead = self.ahead.as_mut().expect("just looked");
        if ahead.ask_ground(slab, || ground::Changed(parts)) {
            self.fauna.asked(slab);
        }
    }

    /// Tell each client where everyone else is, if that changed.
    fn send_players(&mut self) {
        let all: Vec<PlayerState> = self
            .clients
            .iter()
            .filter_map(|c| {
                Some(PlayerState {
                    id: c.id,
                    pos: c.pos?,
                    yaw: c.yaw,
                    pitch: c.pitch,
                    holding: c.holding,
                    posture: c.posture,
                    seated: self
                        .constructs
                        .iter()
                        .any(|k| k.ride.as_ref().is_some_and(|r| r.client == c.id)),
                })
            })
            .collect();
        for c in &mut self.clients {
            let others: Vec<_> = all.iter().filter(|p| p.id != c.id).copied().collect();
            if others != c.players {
                c.players = others.clone();
                c.send(ServerMsg::Players(others));
            }
        }
    }

    /// After an edit in `section`, make sure clients have everything below
    /// it that can now show: digging down exposes the section underneath,
    /// which needs its own lower neighbours to be meshed.
    fn deepen(&mut self, section: SectionPos) {
        let layer = Layer::of(section.0.y);
        let floor = (section.0.y - 2).max(layer.span().0);
        for i in 0..self.clients.len() {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let at = IVec2::new(section.0.x + dx, section.0.z + dz);
                    self.send_down(i, (layer, at), floor);
                }
            }
        }
    }

    /// Send client `i` the rest of a slab it has part of, down to `floor`.
    fn send_down(&mut self, i: usize, col: Slab, floor: i32) {
        let Some(&lo) = self.clients[i].sent.get(&col) else {
            return;
        };
        for y in (floor..lo).rev() {
            let pos = protocol::section_in(col.1.x, y, col.1.y);
            let data = self.section_data(pos);
            self.clients[i].send(ServerMsg::Section { pos, data });
            self.grid.want(pos);
        }
        if floor < lo {
            self.clients[i].sent.insert(col, floor);
        }
    }

    /// Client `i` has moved to another section: send what of the slabs it
    /// has it now needs, further down.
    fn follow_down(&mut self, i: usize) {
        let c = &self.clients[i];
        let more: Vec<(Slab, i32)> = (c.sent.iter())
            .map(|(&col, &lo)| (col, lo, c.down_to(col).max(col.0.span().0)))
            .filter(|&(_, lo, to)| to < lo)
            .map(|(col, _, to)| (col, to))
            .collect();
        for (col, to) in more {
            self.send_down(i, col, to);
        }
    }

    /// The lowest and highest sections of a slab that players have changed,
    /// in this run or one before (found in the saves' region headers), if
    /// any.
    fn built(&mut self, col: Slab) -> Option<(i32, i32)> {
        if let Some(&range) = self.built.get(&col) {
            return range;
        }
        let (layer, at) = col;
        let mut range = None;
        for p in self.modified.iter().filter(|&&p| slab(p) == col) {
            range = wider(range, p.0.y);
        }
        if let Some(saves) = self.saves.as_mut() {
            let (from, to) = layer.span();
            match saves.saved_range(at.x, at.y, from, to) {
                Ok(saved) => {
                    for y in saved.into_iter().flat_map(|(lo, hi)| [lo, hi]) {
                        range = wider(range, y);
                    }
                }
                Err(err) => log::error!("finding column ({}, {}) in saves: {err}", at.x, at.y),
            }
        }
        self.built.insert(col, range);
        range
    }

    /// `section` has been changed: its slab reaches at least there.
    fn note_built(&mut self, section: SectionPos) {
        if let Some(range) = self.built.get_mut(&slab(section)) {
            *range = wider(*range, section.0.y);
        }
        *self.changes.entry(slab(section)).or_default() += 1;
        self.fauna.changed(slab(section), self.ticks);
    }

    /// Drop loaded sections no client is near, once they're safe to lose:
    /// unmodified (the generator makes them again) or saved.
    fn unload_far(&mut self) {
        let can_save = self.saves.is_some();
        let near: HashSet<Slab> = self
            .clients
            .iter()
            .flat_map(|c| c.sent.keys().copied())
            .collect();
        // (Nor what's round constructs, or it would be made again at once.)
        let round: HashSet<SectionPos> = self.mirrored.sections.iter().map(|s| s.0).collect();
        let far: Vec<SectionPos> = self
            .loaded
            .iter()
            .copied()
            .filter(|p| !near.contains(&slab(*p)) && !round.contains(p))
            .filter(|p| !self.modified.contains(p) || (can_save && !self.unsaved.contains(p)))
            .collect();
        for pos in &far {
            self.loaded.remove(pos);
            self.world.remove_section(*pos);
        }
        if !far.is_empty() {
            log::debug!("unloaded {} sections", far.len());
        }
    }

    /// Surface section range of a column, cached.
    fn bounds(&mut self, col: Slab) -> (i32, i32) {
        let wg = &self.wg;
        *self
            .columns
            .entry(col)
            .or_insert_with(|| wg.layer_bounds(col.0, col.1.x, col.1.y))
    }

    fn section_data(&mut self, pos: SectionPos) -> SectionData {
        // Modified sections not loaded have been saved; read them below.
        if self.modified.contains(&pos) && self.loaded.contains(&pos) {
            return SectionData::Full(self.blob(pos));
        }
        let saved = self.saves.as_mut().map(|s| s.load(pos)).transpose();
        match saved {
            Ok(Some(Some(blob))) => SectionData::Full(blob),
            Ok(_) => SectionData::Pristine {
                gen_version: GEN_VERSION,
            },
            Err(err) => {
                log::error!("loading section {:?}: {err}", pos.0);
                SectionData::Pristine {
                    gen_version: GEN_VERSION,
                }
            }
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

/// The part of the world the physics has a copy of: round each construct
/// that isn't held, and the versions its sections were then.
#[derive(Default)]
struct Mirrored {
    round: HashMap<rapier3d::prelude::RigidBodyHandle, WorldBox>,
    sections: Vec<(SectionPos, Option<u64>)>,
}

/// `boxes`, with those that mostly overlap made one.
fn merged(boxes: Vec<WorldBox>) -> Vec<WorldBox> {
    let volume = |b: &WorldBox| (b.max - b.min).as_dvec3().element_product();
    let mut out: Vec<WorldBox> = Vec::new();
    for mut b in boxes {
        while let Some((k, both)) = out.iter().enumerate().find_map(|(k, o)| {
            let both = WorldBox {
                min: b.min.min(o.min),
                max: b.max.max(o.max),
            };
            (volume(&both) <= volume(&b) + volume(o)).then_some((k, both))
        }) {
            out.swap_remove(k);
            b = both;
        }
        out.push(b);
    }
    out
}

/// What's round a construct with bounds `b` that it could meet for a while.
fn round_about(b: WorldBox) -> WorldBox {
    let margin = I64Vec3::new(200, MAX_BRICK_EXTENT as i64, 200);
    WorldBox {
        min: b.min - margin,
        max: b.max + margin,
    }
}

/// Every section whose bricks could overlap `b`.
fn sections_round(b: WorldBox) -> impl Iterator<Item = SectionPos> {
    let s = SECTION_SIZE as i64;
    let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
    let lo = ((b.min - reach).div_euclid(I64Vec3::splat(s)) + 1).as_ivec3();
    let hi = (b.max - 1).div_euclid(I64Vec3::splat(s)).as_ivec3();
    (lo.z..=hi.z).flat_map(move |z| {
        (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| SectionPos(IVec3::new(x, y, z))))
    })
}

/// `range` (lowest and highest), widened to take in `y`.
fn wider(range: Option<(i32, i32)>, y: i32) -> Option<(i32, i32)> {
    Some(range.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))))
}

/// Client `c` is now at height `y` in column `centre`: have it forget
/// what's too far off, and line up what it's come near.
fn retarget(c: &mut Client, centre: IVec2, y: f64) {
    let within = |p: IVec2, r: i32| (p - centre).length_squared() <= r * r;
    let near = c.near;
    let forget: Vec<_> = c
        .sent
        .keys()
        .copied()
        .filter(|&(layer, col)| !near[layer as usize] || !within(col, FORGET_RADIUS))
        .collect();
    for col in forget {
        c.sent.remove(&col);
        c.send(ServerMsg::ForgetColumn {
            x: col.1.x,
            z: col.1.y,
            layer: col.0,
        });
    }
    let r = STREAM_RADIUS;
    c.pending = Layer::ALL
        .into_iter()
        .filter(|&l| near[l as usize])
        .flat_map(|l| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (l, IVec2::new(x, z)))))
        .map(|(l, d)| (l, centre + d))
        .filter(|col| within(col.1, r) && !c.sent.contains_key(col))
        .collect();
    // Farthest first, so the nearest pops off the end.
    c.pending.sort_by_key(|&(layer, col)| {
        let up = (layer.distance(y) / SECTION_SIZE as f64) as i32;
        std::cmp::Reverse((col - centre).length_squared() + up * up)
    });
}

#[cfg(test)]
mod tests;
