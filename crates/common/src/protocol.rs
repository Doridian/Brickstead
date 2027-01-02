//! What client and server say to each other (§7). In the same process
//! messages travel as they are ([`pipe`]), over the network as bytes
//! ([`frames`]).

use glam::{DVec3, IVec3};

use crate::cable::Cable;
use crate::circuit::Circuit;
use crate::lattice::SectionPos;
use crate::layer::{Layer, Mask};
use crate::survival::bag::Bag;
use crate::survival::gear::Kit;
use crate::survival::health::Harm;

pub mod bounds;
mod edits;
mod frames;
mod moving;
mod pipe;
mod player;
pub mod running;
mod weigh;
pub mod works;

pub use bounds::Bounded;
pub use edits::*;
pub use frames::*;
pub use moving::*;
pub use pipe::*;
pub use player::*;
pub use weigh::*;

/// A player's lasting identity (unlike the per-connection ids in
/// [`PlayerState`]): over the network, a UUID, an account's or following
/// from the player's key (`auth.rs`).
pub type PlayerId = [u8; 16];

/// What stopped a shot. Strength is in seconds of mining.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Impact {
    Air,
    Brick { colour: u16, strength: f32 },
    Construct(u16),
    Player,
    Foe,
}

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum ClientMsg {
    Hello {
        gen_version: u16,
        /// Who's playing, in singleplayer: a random id the client keeps, so
        /// the server can put a returning player back where they left.
        /// Over the network it's ignored: there players prove who they are
        /// before this (`auth.rs`).
        player: PlayerId,
    },
    /// Where the player's view is, in world units. Drives streaming.
    Position(DVec3),
    /// How many columns off to send, for a device that can't take as many
    /// as there'd be. The server has a limit to it either way.
    Reach(u8),
    /// Which way the player faces: radians about +Y, 0 along -Z.
    Look {
        yaw: f32,
        /// Up from level (radians).
        pitch: f32,
    },
    /// Ask to change the world. The client numbers its edits; the server
    /// answers each with an `Edit` carrying that number, or `Rejected`.
    Edit(u32, EditOp),
    /// The client lost track of a column (e.g. an edit didn't fit its
    /// copy): send it again from scratch.
    Resend { x: i32, z: i32, layer: Layer },
    /// A line of chat for everyone.
    Chat(String),
    /// Get into this seat and drive what's built around it.
    Board(WireBrick),
    /// What the driver holds, for the vehicle's key sensors (§5.3): keys
    /// and gamepad buttons, and how far its sticks and triggers are
    /// pushed.
    Drive(crate::power::Input),
    /// Get out of the vehicle.
    Leave,
    /// Get into this seat of construct `id` (as the construct was
    /// spawned) and drive it.
    BoardConstruct { id: u32, seat: WireBrick },
    /// Set construct `id` back into the world where it lies.
    Settle { id: u32 },
    /// Do away with construct `id` (creative only: the client keeps a copy).
    Cut { id: u32 },
    /// Untie one of the ropes that tie construct `id` to the world
    /// (`ServerMsg::Moored`).
    Untie { id: u32, rope: Cable },

    /// Flip the switch that is this brick (`power::toggled`): it's
    /// swapped for its other state where it is.
    Toggle(WireBrick),
    /// What the player keeps between visits besides where they are and
    /// which way they face (`Kept`), sent when it changes.
    Keep(Kept),
    /// Walking into construct `id`, which stops us: push it, at `at`
    /// (units), along `dir` (horizontal, unit length), wanting to go
    /// `speed` (units a second). Sent each frame while it lasts.
    Push {
        id: u32,
        at: [f64; 3],
        dir: [f32; 3],
        speed: f32,
    },
    /// Hold out food to an animal, or, if it's the player's, tell it to
    /// stay or come along.
    Greet { animal: u16 },
    /// The tool the player has in hand now, and their light, for others to
    /// see: sent when either changes. (Moving with it is the client's own affair, like
    /// walking.)
    Hold(Holding, HandLight),
    /// The player crouches, lies down or stands up again: sent before the
    /// `Position` that goes with it, as their eye's at another height.
    Pose(Posture),
    /// The player starts to mine this brick, or stops (survival). Once
    /// it's through they ask for the edit.
    Mine(Option<WireBrick>),
    /// Something that only the player's own game sees has hurt them: how
    /// many half hearts. (A fall, the water, the heat: what a player's
    /// moves come to is worked out there.)
    Hurt(Harm, u8),
    /// Get up again after dying.
    Rise,
    /// Make one of this part, a tool to have in hand.
    Make(u16),
    /// Hit player `id`, where that's allowed.
    Hit(u32),
    /// Get up by this bed from now on, after dying.
    Rest(WireBrick),
    /// Hit this one of the foes among the animals (`Species::hostile`).
    HitFoe(u16),
    /// Direction from the eye the server knows.
    Shoot(DVec3),
    /// Something of running the server, from the menus.
    Admin(running::Admin),
    /// Building much at once.
    Work(works::Work),
    /// Feed, catch, hit or hold on to an animal, fish, or let one go.
    Touch(crate::fauna::Touch),
    /// Send the file with this in it: a model or a sound of a pack's. One at a
    /// time.
    Want(crate::pack::Hash),
}

/// How far a player's hands reach from their eye, in units.
pub const REACH: f64 = 400.0;

/// Longest chat line the server passes on, in characters.
pub const CHAT_MAX: usize = 8192;

/// A player as others see them. (Over the network it's a `Sighting`.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerState {
    /// Stable for as long as the player stays connected.
    pub id: u32,
    /// Eye position, in lattice units.
    pub pos: DVec3,
    /// Facing, as in `ClientMsg::Look`.
    pub yaw: f32,
    pub pitch: f32,
    /// Driving from a seat.
    pub seated: bool,
    pub holding: Holding,
    pub light: HandLight,
    pub posture: Posture,
    /// How good what they mine, hit and are clad with is.
    pub kit: Kit,
}

/// A disturbance: the surface of cell (x, z) raised by `dh` units (in
/// 64ths), as the server sends it.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Push {
    pub x: i32,
    pub z: i32,
    pub dh: i16,
}

/// `msgs` with edits that follow on from one another as one message each (a
/// big building is twenty thousand of them), and those with very much to say
/// as several.
pub fn condensed(msgs: Vec<ServerMsg>) -> Vec<ServerMsg> {
    let mut out: Vec<ServerMsg> = Vec::with_capacity(msgs.len().min(1024));
    for msg in msgs {
        let ServerMsg::Edit {
            section,
            from_version,
            op,
            seq: None,
        } = msg
        else {
            bounds::parted(msg, &mut out);
            continue;
        };
        match out.last_mut() {
            Some(ServerMsg::Edits {
                section: at,
                from_version: first,
                ops,
            }) if *at == section
                && *first + ops.len() as u64 == from_version
                && ops.len() < bounds::PART =>
            {
                ops.push(op)
            }
            _ => out.push(ServerMsg::Edits {
                section,
                from_version,
                ops: vec![op],
            }),
        }
    }
    for msg in &mut out {
        if let ServerMsg::Edits {
            section,
            from_version,
            ops,
        } = msg
            && let [op] = ops[..]
        {
            *msg = ServerMsg::Edit {
                section: *section,
                from_version: *from_version,
                op,
                seq: None,
            };
        }
    }
    out
}

impl Push {
    pub fn new(x: i64, z: i64, dh: f64) -> Self {
        Self {
            x: x as i32,
            z: z as i32,
            dh: (dh * 64.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16,
        }
    }

    pub fn height(&self) -> f64 {
        self.dh as f64 / 64.0
    }
}

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum ServerMsg {
    Welcome {
        seed: u64,
        gen_version: u16,
        /// Where a player starts, in lattice units: where they left, for
        /// a returning player.
        spawn: DVec3,
        /// Which way a returning player was facing.
        yaw: Option<f32>,
        /// What a returning player keeps besides (`Kept`).
        kept: Option<Kept>,
        /// The time in days (whole ones are midnights, 0.5 past noon); it
        /// advances one per `DAY_SECONDS`.
        day: f64,
    },
    /// What's new of the other players the client can see: up to ten times a
    /// second, of those far off less often (`sighted_every`).
    Players(PlayerNews),
    /// Sections of column (x, z) above `top` are empty and won't be sent.
    /// Sent before any section of the column. This goes for the part of
    /// the column in `layer`: each layer comes (and is forgotten) by
    /// itself, as the client gets near it.
    /// `buried`: in the deep, the sections of it that are solid rock with
    /// nothing to show, which aren't sent unless that changes, or the
    /// player comes near.
    Column {
        x: i32,
        z: i32,
        top: i32,
        layer: Layer,
        buried: Mask,
    },
    Section {
        pos: SectionPos,
        data: SectionData,
    },
    /// An applied edit to a section the client has. `from_version` is the
    /// section's version before it; afterwards it is one higher. `seq` is
    /// set only for the client that asked for it, which always gets it.
    Edit {
        section: SectionPos,
        from_version: u64,
        op: EditOp,
        seq: Option<u32>,
    },
    /// Several of these to one section, one after the other, that aren't
    /// answers to anybody: as they're put together to go over the network,
    /// where much is built at once (`condensed`).
    Edits {
        section: SectionPos,
        from_version: u64,
        ops: Vec<EditOp>,
    },
    /// Water that moved in a section the client has: each column's spans,
    /// replacing what it had (`WaterColumn`). Like an edit, it takes the
    /// section from `from_version` to one higher.
    Water {
        section: SectionPos,
        from_version: u64,
        columns: Vec<WaterColumn>,
    },
    /// The client's edit `seq` was refused; it should undo its prediction.
    Rejected {
        seq: u32,
    },
    /// Bricks that lost their support (or a vehicle) and now move as one
    /// body, until a player settles them. They have
    /// already been removed from the world by `Edit`s; this is for drawing
    /// them where they were.
    ConstructSpawn {
        id: u32,
        bricks: Vec<WireBrick>,
        /// The point the construct turns around, in units.
        centre: [i64; 3],
        /// The cables strung between its bricks (§5.4).
        cables: Vec<crate::cable::Cable>,
    },
    /// The ropes tying construct `id` to the world now, all of them: a boat
    /// at its jetty. Sent after it's spawned, if there are any, and when
    /// they change.
    Moored {
        id: u32,
        ropes: Vec<crate::cable::Mooring>,
    },
    /// These constructs have moved. (All of a tick's in one: a town has a
    /// hundred windmills turning, and tells each player of them every tick.)
    ConstructsMove(Vec<Moved>),
    /// The construct was set back into the world: its bricks are placed
    /// by `Edit`s sent just before. `landed`: the pose (offset and
    /// rotation, as `Moved`'s) it would be drawn at to sit where
    /// they went, for clients to glide it there.
    ConstructGone {
        id: u32,
        landed: Option<(DVec3, [f32; 4])>,
    },
    /// The client should drop this column's sections in `layer`; the server will
    /// send them again if they come back into range.
    ForgetColumn {
        x: i32,
        z: i32,
        layer: Layer,
    },
    /// A line for the chat: something a player said, or who joined or
    /// left.
    Chat(String),
    /// What players are called, by their ids in `Players`: everyone's on
    /// joining, then newcomers'.
    Names(Vec<(u32, String)>),
    /// The server is hanging up, and why.
    Kicked(String),
    /// The time of day was changed: it is now this (as in `Welcome`).
    Day(f64),
    /// The world's rules: sent on joining and when they change.
    Rules(crate::rules::Rules),
    /// The weather clock (seconds, see `weather::at`) and the weather
    /// forced everywhere, if any: sent on joining and when it's forced.
    Weather {
        secs: f64,
        forced: Option<crate::weather::Forced>,
    },
    /// You're now driving construct `id` (or nothing).
    Riding(Option<Ride>),
    /// What's on aboard construct `id` now, all of it (as in its
    /// `ConstructSpawn`: bricks by position, fibres by their first end),
    /// and how many gauge segments its batteries show (those not said:
    /// none).
    ConstructLit {
        id: u32,
        /// Its lamps that are lit.
        lamps: Vec<[i64; 3]>,
        /// Whether somebody drives it, so that its motors and jets run.
        crewed: bool,
        /// Its pipes carrying a signal, and at what level (percent, -100
        /// to 100, never 0).
        pipes: Vec<([i64; 3], i8)>,
        batteries: Vec<([i64; 3], u8)>,
        /// How its logic parts look ([`crate::shape::PartLook`]), by
        /// brick position (those not said: at rest).
        looks: Vec<([i64; 3], u32)>,
    },
    /// Lamps (by brick position) that went on and off (§5.2), and light
    /// pipes whose signal level changed (§5.3; percent, -100 to 100, 0
    /// for none); with `reset`, the lit ones are all of them. Lamps and
    /// pipes not lit are drawn dark.
    Lit {
        reset: bool,
        lamps_on: Vec<[i64; 3]>,
        lamps_off: Vec<[i64; 3]>,
        pipes: Vec<([i64; 3], i8)>,
        /// Turning parts (§5.5) whose speed changed, in radians per
        /// second about their world axis; 0 for stopped. With `reset`,
        /// all that turn.
        spins: Vec<([i64; 3], f32)>,
        /// Batteries whose gauges changed, and how many segments each
        /// shows (0 to `power::GAUGE`); with `reset`, all of them.
        batteries: Vec<([i64; 3], u8)>,
        /// Logic parts whose look ([`crate::shape::PartLook`]) changed;
        /// with `reset`, all of them (those not said: at rest).
        looks: Vec<([i64; 3], u32)>,
    },
    /// This tick's disturbances of the water near the client (boats
    /// moving through it, things falling in), for its own wave patch
    /// (`waves.rs`).
    Waves(Vec<Push>),
    /// What's new of the animals (§15) near the client.
    Animals(crate::fauna::News),
    /// What's new of the shoals and such near the client (`fauna/band/`).
    Bands(crate::fauna::band::BandNews),
    /// How the client's fishing line does; none: it's in.
    Line(Option<crate::fauna::Line>),
    /// An animal has given the player a shove: how fast that sends them off
    /// (units per second). Where they are is their client's business, so
    /// it's for that to have them go no further than bricks let them, and
    /// not at all if they're flying or riding.
    Shove([f32; 3]),
    /// Something hit something hard near by.
    Crash(Crash),
    /// What the player carries (survival): sent on joining and when it
    /// changes.
    Bag(Bag),
    /// How many half hearts they have left, and what took the last, if
    /// that's why it's said. None left: they're dead till they `Rise`.
    Health(u8, Option<Harm>),
    /// How far they've got with their goals: those by number (`goals.rs`),
    /// and how each is kept.
    Goals(Vec<(u16, u32)>),
    /// This one got on just now, to that, and whether it's done by it.
    Goal(u16, u32, bool),
    /// Be here (their eye): they got up again, or were where nobody could
    /// have got to.
    Place(DVec3),
    /// The bags lying about where somebody died, all of them.
    Dropped(Vec<DVec3>),
    /// A foe has thrown something.
    Bolt(crate::fauna::Bolt),
    /// Foes' blows near by, that came down this tick.
    Blows(crate::fauna::Blows),
    /// No more shots until a reload finishes.
    EmptyRifle(RifleSkin),
    /// The shooter is omitted on their own echo.
    Shot {
        who: Option<u32>,
        from: DVec3,
        to: DVec3,
        hit: Impact,
        /// The pack's thing it's from, if it is from one: that it was fired was
        /// told before (`Fired`).
        of: Option<u8>,
    },
    /// What you may do here: sent on joining and when it changes.
    Standing(running::Standing),
    /// This is a dedicated server, whose `server.toml` sets these rules each
    /// time it starts: sent on joining.
    Dedicated(Vec<String>),
    /// The people asked for (`Admin::Look`), as they are now.
    People(running::People),
    /// How a job of the client's gets on.
    Progress(works::Progress),
    /// What came of something asked for with `Admin`.
    Done(String),
    /// Everyone who's here, by their ids, you too: sent when it changes, their
    /// pings every other second at most.
    Here {
        you: u32,
        all: Vec<Present>,
    },
    /// Lamps anywhere in the world that throw a beam (`beam.rs`), however far
    /// from the client, where that's not as the seed alone has it: all of them
    /// on joining, then what changes.
    Beams(Vec<(BeamOf, Shining)>),
    /// Circuits of the backrooms' lamps (`circuit.rs`) that went dead, or are
    /// back, wherever they are: all that are dead on joining, then what
    /// changes. And the boxes (by brick position) that blew up.
    Circuits {
        dead: Vec<Circuit>,
        back: Vec<Circuit>,
        blown: Vec<[i64; 3]>,
    },
    /// How a section that isn't as generated looks from afar (packed,
    /// `far::Shown`), however far off it is; none: as the seed has it.
    Far {
        section: SectionPos,
        shown: Option<Vec<u8>>,
    },
    /// The client should drop what it was sent of those in `layer` in square
    /// (x, z) of `far::PLOT` columns a side: it's too far off to see.
    ForgetFar {
        x: i32,
        z: i32,
        layer: Layer,
    },
    /// What the world's packs add, all of it: before `Welcome`, if there are
    /// any, and again when they've changed (the same things, with other numbers
    /// and files).
    Packs(Vec<crate::pack::Held>),
    /// Some of a file asked for (`ClientMsg::Want`), from byte `at` on, of `all`.
    Piece {
        of: crate::pack::Hash,
        at: u32,
        all: u32,
        bytes: Vec<u8>,
    },
    /// Somebody else fired a pack's thing: a bolt's on its way.
    Fired {
        who: u32,
        thing: u8,
        from: DVec3,
        dir: DVec3,
    },
    /// The thing didn't fire: it's too hot.
    Spent(u8),
    /// The sounds the packs' mods may make, sent after `Packs`.
    PackSounds(Vec<crate::pack::Sounds>),
    /// One of those is heard at a place.
    Sound {
        which: u8,
        at: DVec3,
    },
}

/// Whose beam it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum BeamOf {
    /// The lamp of this brick.
    Lamp([i64; 3]),
    /// One of those of a construct that's too far from everyone for clients to
    /// have, and which of them.
    Away(u32, u8),
}

/// What there is of a beam.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Shining {
    Beam(crate::beam::Beam),
    /// Nothing, though the seed has a lighthouse there.
    Dark,
    /// What the seed has: a lighthouse as generated, or nothing.
    AsSeeded,
}

/// Where a driver sits in their vehicle, in the construct's own frame:
/// relative to its `centre`, before its rotation.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Ride {
    pub id: u32,
    /// The middle of the seat's top.
    pub seat: [f64; 3],
    /// Which way the seat faces (unit, horizontal).
    pub forward: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum SectionData {
    /// Exactly as generated by the given generator version: the client
    /// generates it itself.
    Pristine { gen_version: u16 },
    /// A compressed section blob (`encode` + `compress`).
    Full(Vec<u8>),
}

/// Every how many ticks a client's told of a moving construct (`ConstructsMove`)
/// that's a way off; of one near it's every tick.
pub const FAR_MOVES: u64 = 8;

/// Columns are addressed as (x, z) in sections.
pub fn column_of(pos: SectionPos) -> (i32, i32) {
    (pos.0.x, pos.0.z)
}

pub fn section_in(x: i32, y: i32, z: i32) -> SectionPos {
    SectionPos(IVec3::new(x, y, z))
}

/// Seconds in a game day.
pub const DAY_SECONDS: f64 = 20.0 * 60.0;
/// The time of day a new world starts at.
pub const START_OF_DAY: f64 = 0.35;

/// What's heard and seen of a hard blow.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Crash {
    pub at: [f64; 3],
    /// How hard (joules, as weights here go).
    pub lost: f32,
    /// The colour of the bits that fly, if something broke.
    pub bits: Option<u16>,
}

#[cfg(test)]
mod tests;
