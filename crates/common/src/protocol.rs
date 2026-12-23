//! Messages between client and server (§7), and the in-process transport.
//!
//! Only section streaming exists so far. Over the network messages are
//! [`to_wire`]/[`from_wire`] (`bitcode`); in-process they travel as values
//! over channels.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use glam::{DVec3, I64Vec3, IVec3};

use crate::cable::Cable;
use crate::colour::COLOURS;
use crate::lattice::{self, SectionPos};
use crate::layer::Layer;
use crate::orientation::Orientation;
use crate::section::BrickFlags;
use crate::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use crate::survival::bag::Bag;
use crate::survival::health::Harm;
use crate::survival::material::Tool;
use crate::world::{Brick, BrickKey};

/// A player's lasting identity (unlike the per-connection ids in
/// [`PlayerState`]): over the network, a UUID, an account's or following
/// from the player's key (`auth.rs`).
pub type PlayerId = [u8; 16];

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
    /// The tool the player has in hand now, for others to see: sent when
    /// it changes. (Moving with it is the client's own affair, like
    /// walking.)
    Hold(Holding),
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
}

/// How a player holds themselves on foot. (Their box is as wide whichever
/// it is.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Posture {
    #[default]
    Standing,
    Crouched,
    Prone,
}

impl Posture {
    /// How high (units) the eye is over the feet.
    pub fn eye(self) -> f64 {
        match self {
            Posture::Standing => 50.0,
            Posture::Crouched => 31.0,
            Posture::Prone => 14.0,
        }
    }

    /// How tall it is: crouched they fit under three bricks, and lying
    /// down through a gap of two.
    pub fn height(self) -> f64 {
        match self {
            Posture::Standing => 56.0,
            Posture::Crouched => 36.0,
            Posture::Prone => 19.0,
        }
    }

    /// How near animals let them come, as a share of how near when they
    /// stand.
    pub fn noticed(self) -> f64 {
        match self {
            Posture::Standing => 1.0,
            Posture::Crouched => 0.6,
            Posture::Prone => 0.4,
        }
    }
}

/// The tool a player has in hand, as others see it.
#[derive(Clone, Copy, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Holding {
    #[default]
    Nothing,
    /// Ice picks, and where they're dug into a wall, if they are.
    Picks(Option<DVec3>),
    /// The same with climbing claws, and with gecko gloves.
    Claws(Option<DVec3>),
    Gloves(Option<DVec3>),
    /// A compass, held up to look at.
    Compass,
    /// A grappling hook, and what it has caught on.
    Hook(Option<DVec3>),
    /// A glider, and whether it's spread.
    Glider(bool),
    /// What they mine with.
    Tool(Tool),
}

impl Holding {
    /// Where someone climbs with it, if they do.
    pub fn climbs(&self) -> Option<DVec3> {
        match *self {
            Holding::Picks(at) | Holding::Claws(at) | Holding::Gloves(at) => at,
            _ => None,
        }
    }

    /// Furthest a hook holds from whoever threw it (units, about 30 m).
    pub const ROPE: f64 = 860.0;

    /// Whether it's something a client whose eye is at `eye` could have
    /// sent: what it has hold of is within reach. (With some to spare, as
    /// where it is was said a moment before.)
    pub fn sane(&self, eye: DVec3) -> bool {
        match self {
            Holding::Picks(Some(at))
            | Holding::Claws(Some(at))
            | Holding::Gloves(Some(at))
            | Holding::Hook(Some(at)) => at.is_finite() && at.distance(eye) < 2.0 * Self::ROPE,
            _ => true,
        }
    }
}

/// What a player keeps between visits besides where they are and which
/// way they face: how they look and move, and their hotbar. The server
/// saves it with the player, and gives it back in `Welcome`. Peers are
/// untrusted: [`Kept::sane`].
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Kept {
    /// Radians above the horizon.
    pub pitch: f32,
    pub walking: bool,
    /// Fly speed, studs per second.
    pub speed: f32,
    pub hotbar: Hotbar,
}

/// A hotbar as kept: every page's slots (shapes by name, so they survive
/// the registry changing, and colours), and which page and slot are in
/// use, whether the hand is empty, and how the piece held is turned
/// (`Orientation::index`).
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Hotbar {
    pub pages: Vec<Vec<(String, u16)>>,
    pub page: u8,
    pub selected: u8,
    pub empty: bool,
    pub orient: u8,
}

impl Kept {
    /// Most pages, slots on a page, and characters in a shape's name.
    const MOST: usize = 32;

    /// Whether it's something a client could have sent.
    pub fn sane(&self) -> bool {
        let h = &self.hotbar;
        self.pitch.is_finite()
            && self.pitch.abs() <= 2.0
            && self.speed.is_finite()
            && (0.0..=1e4).contains(&self.speed)
            && h.pages.len() <= Self::MOST
            && h.pages
                .iter()
                .all(|p| p.len() <= Self::MOST && p.iter().all(|(n, _)| n.len() <= Self::MOST * 2))
    }
}

/// A column of a section's water on the wire: its index (x + z × 64) and
/// its spans (lo, hi, kind; section-local steps of a sixteenth of a unit, `water::Span`).
/// Peers are untrusted: [`WaterColumn::spans`] checks them.
#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct WaterColumn {
    pub index: u16,
    pub spans: Vec<(u16, u16, u8)>,
}

impl WaterColumn {
    /// Column (x, z) of `water` as sent.
    pub fn of(water: &crate::water::Water, x: usize, z: usize) -> Self {
        Self {
            index: (x + z * crate::water::COLS) as u16,
            spans: water
                .column(x, z)
                .iter()
                .map(|s| (s.lo, s.hi, s.kind()))
                .collect(),
        }
    }

    /// Its column (x, z) and spans, if they make sense.
    pub fn spans(&self) -> Option<(usize, usize, Vec<crate::water::Span>)> {
        use crate::water::{COLS, HEIGHT, Span};
        let i = self.index as usize;
        if i >= COLS * COLS
            || self.spans.len() > HEIGHT as usize
            || self
                .spans
                .iter()
                .any(|&(lo, hi, _)| lo >= hi || hi > HEIGHT)
        {
            return None;
        }
        let spans = self
            .spans
            .iter()
            .map(|&(lo, hi, kind)| Span::of_kind(lo, hi, kind))
            .collect::<Option<_>>()?;
        Some((i % COLS, i / COLS, spans))
    }
}

/// How far a player's hands reach from their eye, in units.
pub const REACH: f64 = 400.0;

/// Longest chat line the server passes on, in characters.
pub const CHAT_MAX: usize = 8192;

/// A brick on the wire. Peers are untrusted, so it is checked when turned
/// back into a [`Brick`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct WireBrick {
    pub shape: u16,
    pub colour: u16,
    pub pos: [i64; 3],
    pub orient: u8,
    /// Its setting (a key sensor's key).
    pub state: u32,
}

impl EditOp {
    /// The brick placed or removed, if it's about a brick.
    pub fn wire(&self) -> Option<&WireBrick> {
        match self {
            EditOp::Place(w) | EditOp::Remove(w) => Some(w),
            EditOp::Cable(_) | EditOp::Uncable(_) | EditOp::Configure { .. } => None,
        }
    }

    /// The section it changes.
    pub fn section(&self) -> SectionPos {
        match self {
            EditOp::Place(w) | EditOp::Remove(w) | EditOp::Configure { brick: w, .. } => {
                SectionPos::containing(w.position())
            }
            EditOp::Cable(c) | EditOp::Uncable(c) => c.section(),
        }
    }

    /// The edit that undoes it.
    pub fn inverse(self) -> EditOp {
        match self {
            EditOp::Place(b) => EditOp::Remove(b),
            EditOp::Remove(b) => EditOp::Place(b),
            EditOp::Cable(c) => EditOp::Uncable(c),
            EditOp::Uncable(c) => EditOp::Cable(c),
            EditOp::Configure { brick, from } => EditOp::Configure {
                brick: WireBrick {
                    state: from,
                    ..brick
                },
                from: brick.state,
            },
        }
    }
}

impl WireBrick {
    pub fn position(&self) -> I64Vec3 {
        I64Vec3::from_array(self.pos)
    }

    pub fn new(b: &Brick) -> Self {
        Self {
            shape: b.kind.shape.0,
            colour: b.kind.colour.0,
            pos: b.pos.to_array(),
            orient: b.orient.index(),
            state: b.state,
        }
    }

    /// The brick, if its shape, colour, orientation and place exist. Bricks
    /// from the network are never natural.
    pub fn brick(&self, reg: &ShapeRegistry) -> Option<Brick> {
        let shape = reg.get(ShapeId(self.shape))?;
        // A shape with colours of its own is always in its base colour.
        let colour = shape
            .paint
            .as_ref()
            .map_or(Colour(self.colour), |p| p.base());
        if colour.0 as usize >= COLOURS.len() || !lattice::exists(self.position()) {
            return None;
        }
        Some(Brick {
            kind: BrickKind {
                shape: ShapeId(self.shape),
                colour,
            },
            pos: I64Vec3::from_array(self.pos),
            orient: Orientation::new(self.orient)?,
            flags: BrickFlags::default(),
            // A setting it can't have is none.
            state: if crate::power::valid_state(reg, ShapeId(self.shape), self.state) {
                self.state
            } else {
                0
            },
        })
    }

    pub fn key(&self, reg: &ShapeRegistry) -> Option<BrickKey> {
        self.brick(reg).map(|b| b.key())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum EditOp {
    Place(WireBrick),
    /// Remove the brick with this key; colour is ignored.
    Remove(WireBrick),
    /// String a cable between two connectors (§5.4).
    Cable(Cable),
    /// Take a cable down.
    Uncable(Cable),
    /// Change a brick's setting (a key sensor's key) from `from` to its
    /// `state`.
    Configure {
        brick: WireBrick,
        from: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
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
    pub posture: Posture,
}

/// A disturbance: the surface of cell (x, z) raised by `dh` units (in
/// 64ths), as the server sends it.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Push {
    pub x: i32,
    pub z: i32,
    pub dh: i16,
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
    /// Every other player the client can see, replacing the last list.
    /// Sent when it changes, at most a few times a second.
    Players(Vec<PlayerState>),
    /// Sections of column (x, z) above `top` are empty and won't be sent.
    /// Sent before any section of the column. This goes for the part of
    /// the column in `layer`: each layer comes (and is forgotten) by
    /// itself, as the client gets near it.
    Column {
        x: i32,
        z: i32,
        top: i32,
        layer: Layer,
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
    /// Construct `id` has moved: a point `p` of it as spawned is now at
    /// `centre + offset + rot * (p - centre)`.
    ConstructMove {
        id: u32,
        offset: DVec3,
        /// Quaternion, x y z w.
        rot: [f32; 4],
    },
    /// The construct was set back into the world: its bricks are placed
    /// by `Edit`s sent just before. `landed`: the pose (offset and
    /// rotation, as `ConstructMove`'s) it would be drawn at to sit where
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
    /// The light pipes and fibres on construct `id` carrying a signal
    /// now, all of them (as in its `ConstructSpawn`: bricks by position,
    /// fibres by their first end; none when it isn't driven), and how
    /// many gauge segments its batteries show (those not said: none).
    ConstructLit {
        id: u32,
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
    /// Be here (their eye): they got up again, or were where nobody could
    /// have got to.
    Place(DVec3),
    /// The bags lying about where somebody died, all of them.
    Dropped(Vec<DVec3>),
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

/// A message as bytes for the network.
pub fn to_wire<T: bitcode::Encode>(msg: &T) -> Vec<u8> {
    bitcode::encode(msg)
}

/// A message from network bytes. Peers are untrusted: errors are expected.
pub fn from_wire<'a, T: bitcode::Decode<'a>>(bytes: &'a [u8]) -> Result<T, bitcode::Error> {
    bitcode::decode(bytes)
}

/// Every how many ticks a client's told of a moving construct (`ConstructMove`)
/// that's a way off; of one near it's every tick.
pub const FAR_MOVES: u64 = 8;

/// How long (seconds) to take over moving a construct where the server says it
/// is, `since` the last time it said: as long as that was for one a way off,
/// so it doesn't go by jerks.
pub fn move_lasts(since: f64) -> f64 {
    const TICK: f64 = 1.0 / 30.0;
    if since > 4.0 * TICK {
        since.min(FAR_MOVES as f64 * TICK)
    } else {
        TICK
    }
}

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

/// Largest network frame accepted, in bytes.
pub const MAX_FRAME: usize = 16 << 20;

/// A message as sent on a stream: its `bitcode` length (u32 little-endian),
/// then the bytes.
pub fn frame<M: bitcode::Encode>(msg: &M) -> Vec<u8> {
    let body = to_wire(msg);
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// The message at the start of `buf`, of at most `max` bytes, removed from
/// it; none while it's still arriving.
pub fn take_frame<M: bitcode::DecodeOwned>(
    buf: &mut Vec<u8>,
    max: usize,
) -> Option<Result<M, String>> {
    let (len, rest) = buf.split_first_chunk::<4>()?;
    let len = u32::from_le_bytes(*len) as usize;
    if len > max {
        return Some(Err(format!("frame of {len} bytes")));
    }
    let msg = from_wire(rest.get(..len)?).map_err(|e| e.to_string());
    buf.drain(..4 + len);
    Some(msg)
}

/// Every complete message at the start of `buf`, removed from it; what's
/// left is the start of a frame still arriving. Stops at the first frame
/// that's too large or doesn't decode: the stream can't be trusted past it.
pub fn take_frames<M: bitcode::DecodeOwned>(buf: &mut Vec<u8>) -> Vec<Result<M, String>> {
    let mut out = Vec::new();
    let mut at = 0;
    while buf.len() - at >= 4 {
        let len = u32::from_le_bytes(buf[at..at + 4].try_into().expect("4 bytes")) as usize;
        if len > MAX_FRAME {
            out.push(Err(format!("frame of {len} bytes")));
            break;
        }
        if buf.len() - at - 4 < len {
            break;
        }
        match from_wire(&buf[at + 4..at + 4 + len]) {
            Ok(m) => out.push(Ok(m)),
            Err(e) => {
                out.push(Err(e.to_string()));
                break;
            }
        }
        at += 4 + len;
    }
    buf.drain(..at);
    out
}

/// One end of a connection.
pub struct Endpoint<Send, Recv> {
    tx: Tx<Send>,
    rx: Rx<Recv>,
}

/// The sending half of an [`Endpoint`], which knows how many messages the
/// other end has yet to take: whoever's sent more than they can keep up with
/// can be waited for.
pub struct Tx<T> {
    tx: Sender<T>,
    waiting: Arc<AtomicUsize>,
}

/// The receiving half.
pub struct Rx<T> {
    rx: Receiver<T>,
    waiting: Arc<AtomicUsize>,
}

fn pipe<T>() -> (Tx<T>, Rx<T>) {
    let (tx, rx) = channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let there = waiting.clone();
    let rx = Rx { rx, waiting: there };
    (Tx { tx, waiting }, rx)
}

impl<T> Clone for Tx<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            waiting: self.waiting.clone(),
        }
    }
}

impl<T> Tx<T> {
    pub fn send(&self, msg: T) -> Result<(), Disconnected> {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        self.tx.send(msg).map_err(|_| Disconnected)
    }

    /// How many messages haven't been taken yet.
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::Relaxed)
    }
}

impl<T> Rx<T> {
    /// Wait for the next message.
    pub fn recv(&self) -> Result<T, Disconnected> {
        let msg = self.rx.recv().map_err(|_| Disconnected)?;
        self.waiting.fetch_sub(1, Ordering::Relaxed);
        Ok(msg)
    }

    /// The next message, if one is waiting.
    pub fn try_recv(&self) -> Result<Option<T>, Disconnected> {
        match self.rx.try_recv() {
            Ok(m) => {
                self.waiting.fetch_sub(1, Ordering::Relaxed);
                Ok(Some(m))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Disconnected),
        }
    }
}

/// The connection is gone.
#[derive(Debug, PartialEq, Eq)]
pub struct Disconnected;

impl std::fmt::Display for Disconnected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the other side hung up")
    }
}

impl std::error::Error for Disconnected {}

impl<S, R> Endpoint<S, R> {
    pub fn send(&self, msg: S) -> Result<(), Disconnected> {
        self.tx.send(msg)
    }

    /// How many messages sent the other end hasn't taken yet.
    pub fn unsent(&self) -> usize {
        self.tx.waiting()
    }

    /// Another way to send, for another thread.
    pub fn sender(&self) -> Tx<S> {
        self.tx.clone()
    }

    /// Wait for the next message.
    pub fn recv(&self) -> Result<R, Disconnected> {
        self.rx.recv()
    }

    /// The sending and receiving halves, to use from different threads.
    pub fn into_parts(self) -> (Tx<S>, Rx<R>) {
        (self.tx, self.rx)
    }

    /// The next message, if one is waiting.
    pub fn try_recv(&self) -> Result<Option<R>, Disconnected> {
        self.rx.try_recv()
    }
}

pub type ClientEnd = Endpoint<ClientMsg, ServerMsg>;
pub type ServerEnd = Endpoint<ServerMsg, ClientMsg>;

/// A connected pair for a server running in the same process.
pub fn in_process() -> (ClientEnd, ServerEnd) {
    let (ctx, srx) = pipe();
    let (stx, crx) = pipe();
    (Endpoint { tx: ctx, rx: crx }, Endpoint { tx: stx, rx: srx })
}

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
mod tests {
    #[test]
    fn frames_split_anywhere_reassemble() {
        let msgs = vec![
            ClientMsg::Look {
                yaw: 0.5,
                pitch: -0.25,
            },
            ClientMsg::Position(DVec3::new(1.0, 2.0, 3.0)),
            ClientMsg::Resend {
                x: -3,
                z: 9,
                layer: Layer::Air,
            },
        ];
        let wire: Vec<u8> = msgs.iter().flat_map(frame).collect();
        for cut in 0..wire.len() {
            let mut buf = wire[..cut].to_vec();
            let mut got: Vec<ClientMsg> = take_frames(&mut buf)
                .into_iter()
                .map(Result::unwrap)
                .collect();
            buf.extend(&wire[cut..]);
            got.extend(take_frames(&mut buf).into_iter().map(Result::unwrap));
            assert_eq!(got, msgs, "cut at {cut}");
            assert!(buf.is_empty());
        }
        // An absurd length is refused.
        let mut bad = u32::MAX.to_le_bytes().to_vec();
        assert!(take_frames::<ClientMsg>(&mut bad)[0].is_err());
    }

    use super::*;

    #[test]
    fn messages_round_trip_on_the_wire() {
        let client = [
            ClientMsg::Hello {
                gen_version: 3,
                player: [7; 16],
            },
            ClientMsg::Position(DVec3::new(1.5, -2e9, 7.25)),
            ClientMsg::Look {
                yaw: 1.25,
                pitch: 0.0,
            },
            ClientMsg::Edit(
                7,
                EditOp::Remove(WireBrick {
                    shape: 3,
                    colour: 0,
                    pos: [-1, 1 << 40, 5],
                    orient: 23,
                    state: 0,
                }),
            ),
            ClientMsg::Resend {
                x: 1,
                z: 2,
                layer: Layer::Sky,
            },
            ClientMsg::Hold(Holding::Picks(None)),
            ClientMsg::Hold(Holding::Glider(true)),
            ClientMsg::Hold(Holding::Gloves(Some(DVec3::X))),
            ClientMsg::Pose(Posture::Prone),
            ClientMsg::Hold(Holding::Compass),
        ];
        for m in client {
            assert_eq!(from_wire::<ClientMsg>(&to_wire(&m)).unwrap(), m);
        }
        let server = [
            ServerMsg::Welcome {
                seed: u64::MAX,
                gen_version: 1,
                spawn: DVec3::new(0.5, -1e9, 7.0),
                yaw: Some(1.0),
                kept: Some(Kept {
                    pitch: 0.25,
                    walking: true,
                    speed: 30.0,
                    hotbar: Hotbar {
                        pages: vec![vec![("brick_2x4".into(), 4)]],
                        page: 1,
                        selected: 2,
                        empty: true,
                        orient: 5,
                    },
                }),
                day: 0.75,
            },
            ServerMsg::Rules(crate::rules::Rules::new(crate::rules::Mode::Survival)),
            ServerMsg::Players(vec![PlayerState {
                id: 3,
                pos: DVec3::new(-1.5, 2.0, 1e12),
                yaw: -2.5,
                pitch: 0.5,
                seated: true,
                holding: Holding::Hook(Some(DVec3::new(1.0, 2.0, -3.0))),
                posture: Posture::Crouched,
            }]),
            ServerMsg::Column {
                x: -4,
                z: i32::MAX,
                top: -1,
                layer: Layer::Hell,
            },
            ServerMsg::Section {
                pos: section_in(1, -2, 3),
                data: SectionData::Pristine { gen_version: 1 },
            },
            ServerMsg::Section {
                pos: section_in(0, 0, 0),
                data: SectionData::Full(vec![1, 2, 3, 255]),
            },
            ServerMsg::ForgetColumn {
                x: 9,
                z: -9,
                layer: Layer::Void,
            },
        ];
        for m in server {
            assert_eq!(from_wire::<ServerMsg>(&to_wire(&m)).unwrap(), m);
        }
    }

    #[test]
    fn wire_bricks_are_checked() {
        let reg = ShapeRegistry::builtin();
        let ok = WireBrick {
            shape: reg.by_name("brick_2x4").unwrap().0,
            colour: 2,
            pos: [1, 2, 3],
            orient: 5,
            state: 0,
        };
        let b = ok.brick(&reg).unwrap();
        assert_eq!(WireBrick::new(&b), ok);
        assert!(WireBrick { orient: 24, ..ok }.brick(&reg).is_none());
        assert!(WireBrick { shape: 60000, ..ok }.brick(&reg).is_none());
        assert!(
            WireBrick {
                colour: 60000,
                ..ok
            }
            .brick(&reg)
            .is_none()
        );
        let nowhere = WireBrick {
            pos: [0, i64::MIN, 0],
            ..ok
        };
        assert!(nowhere.brick(&reg).is_none());
    }

    #[test]
    fn pristine_sections_are_tiny() {
        let m = ServerMsg::Section {
            pos: section_in(-123, 4, 5678),
            data: SectionData::Pristine { gen_version: 1 },
        };
        let n = to_wire(&m).len();
        assert!(n <= 16, "{n} bytes");
    }

    #[test]
    fn an_end_knows_how_far_behind_the_other_is() {
        let (client, server) = in_process();
        for _ in 0..3 {
            client.send(ClientMsg::Rise).unwrap();
        }
        server.recv().unwrap();
        assert_eq!((client.unsent(), server.unsent()), (2, 0));
        while server.try_recv().unwrap().is_some() {}
        assert_eq!(client.unsent(), 0);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        for bytes in [&[][..], &[0xff; 3], &[7; 64]] {
            let _ = from_wire::<ServerMsg>(bytes);
            let _ = from_wire::<ClientMsg>(bytes);
        }
    }
}
