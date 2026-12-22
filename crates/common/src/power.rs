//! Electricity (§5.2): lamps need power. Solar panels make it while the
//! sun shines, batteries keep what's left over for the night, and copper
//! carries it. Pieces that touch (share a face of a stud × plate cell)
//! join into one network.
//!
//! What a network does is worked out from what it's made of alone, with
//! no state kept: its day is simulated twice over, starting with full
//! batteries, and the second day says when it can keep its lamps lit. A
//! network with too few panels or batteries goes dark part of the night,
//! the same every night, and every client works out the same.
//!
//! Logic (§5.3) runs on top: light pipes carry on/off signals between
//! switches, daylight sensors and gates, which all need power to work.
//! Light pipes join into signal networks the way copper joins into power
//! networks, but the two never mix. A signal network is on while anything
//! driving it is. Lamps touching a light pipe light only while it's on.

use std::collections::{HashMap, HashSet};

use glam::I64Vec3;

use crate::cable::{Cable, CableKind};
use crate::colour;
use crate::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use crate::orientation::Dir;
use crate::section::SectionBrick;
use crate::shape::{PartLook, ShapeId, ShapeRegistry, Signal};

/// Power a lamp draws, in watts (an arbitrary unit).
pub const LAMP: f32 = 1.0;
/// Power a 2 × 2 solar panel makes in full sun overhead.
pub const PANEL: f32 = 5.0;
/// Energy a 1 × 1 battery holds, in watt-days (a lamp lit for a day). A
/// 2 × 2 holds four times as much.
pub const BATTERY: f32 = 1.0;
/// Steps the day's sunshine is cut into.
pub const SLOTS: usize = 96;
/// How full a network's batteries must be again, of what they hold, to
/// give power once they ran flat (so it doesn't flicker on and off).
pub const RESTART: f32 = 0.05;
/// Power a gate, switch or sensor draws.
pub const LOGIC: f32 = 0.1;
/// The cells parts are cut into to see what touches what: half a stud
/// across, so a light pipe running between studs (§5.3) meets the middle
/// of a gate's side without touching the pipe beside it, and a plate
/// high.
pub const CELL: I64Vec3 = I64Vec3::new(
    UNITS_PER_STUD as i64 / 2,
    UNITS_PER_PLATE as i64,
    UNITS_PER_STUD as i64 / 2,
);

/// A key the pilot of a vehicle can hold, which a key sensor (§5.3) can
/// be set to read: a letter, a digit, Space, Shift, Control or an arrow.
/// Its bit in [`protocol::ClientMsg::Drive`](crate::protocol)'s `keys`
/// is its code; E and T aren't among them (they get out and chat).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key(u8);

/// Each key's name, by code (none is 0: a sensor not set reads W): the
/// keyboard's, then a gamepad's buttons (from 44), then its sticks and
/// triggers (from 58), which read how far they're pushed.
const KEY_NAMES: [&str; 72] = [
    "",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "Space",
    "Shift",
    "Ctrl",
    "Up",
    "Down",
    "Left",
    "Right",
    // Buttons.
    "Pad A",
    "Pad B",
    "Pad X",
    "Pad Y",
    "Pad LB",
    "Pad RB",
    "Pad Back",
    "Pad Start",
    "Pad L3",
    "Pad R3",
    "Pad Up",
    "Pad Down",
    "Pad Left",
    "Pad Right",
    // Sticks, each way across (-100% to +100%: left to right, down to
    // up), then each half (0 to +100%), then the triggers (0 to +100%).
    "Left stick X",
    "Left stick Y",
    "Right stick X",
    "Right stick Y",
    "Left stick right",
    "Left stick left",
    "Left stick up",
    "Left stick down",
    "Right stick right",
    "Right stick left",
    "Right stick up",
    "Right stick down",
    "Left trigger",
    "Right trigger",
];

/// The first gamepad button's code.
const PAD: u8 = 44;
/// The first stick or trigger's code.
const ANALOG: u8 = 58;

/// What the pilot holds (§5.3): keys and gamepad buttons (a bit each, by
/// [`Key::bit`]), and how far a gamepad's sticks and triggers are pushed,
/// in percent (`Input::LEFT_X` and on; up is +).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Input {
    pub keys: u64,
    pub axes: [i8; 6],
}

impl Input {
    pub const LEFT_X: usize = 0;
    pub const LEFT_Y: usize = 1;
    pub const RIGHT_X: usize = 2;
    pub const RIGHT_Y: usize = 3;
    pub const LEFT_TRIGGER: usize = 4;
    pub const RIGHT_TRIGGER: usize = 5;

    /// Holding just `keys`.
    pub fn keys(keys: u64) -> Self {
        Self { keys, axes: [0; 6] }
    }
}

impl Key {
    pub const A: Key = Key(1);
    pub const D: Key = Key(4);
    pub const S: Key = Key(19);
    pub const W: Key = Key(23);
    pub const SPACE: Key = Key(37);
    pub const SHIFT: Key = Key(38);
    pub const CTRL: Key = Key(39);
    pub const UP: Key = Key(40);
    pub const DOWN: Key = Key(41);
    pub const LEFT: Key = Key(42);
    pub const RIGHT: Key = Key(43);
    pub const PAD_A: Key = Key(PAD);
    pub const PAD_B: Key = Key(PAD + 1);
    pub const PAD_X: Key = Key(PAD + 2);
    pub const PAD_Y: Key = Key(PAD + 3);
    pub const PAD_LB: Key = Key(PAD + 4);
    pub const PAD_RB: Key = Key(PAD + 5);
    pub const PAD_BACK: Key = Key(PAD + 6);
    pub const PAD_START: Key = Key(PAD + 7);
    pub const PAD_L3: Key = Key(PAD + 8);
    pub const PAD_R3: Key = Key(PAD + 9);
    pub const PAD_UP: Key = Key(PAD + 10);
    pub const PAD_DOWN: Key = Key(PAD + 11);
    pub const PAD_LEFT: Key = Key(PAD + 12);
    pub const PAD_RIGHT: Key = Key(PAD + 13);
    pub const LEFT_X: Key = Key(ANALOG);
    pub const LEFT_Y: Key = Key(ANALOG + 1);
    pub const RIGHT_X: Key = Key(ANALOG + 2);
    pub const RIGHT_Y: Key = Key(ANALOG + 3);
    pub const LEFT_RIGHT: Key = Key(ANALOG + 4);
    pub const LEFT_LEFT: Key = Key(ANALOG + 5);
    pub const LEFT_UP: Key = Key(ANALOG + 6);
    pub const LEFT_DOWN: Key = Key(ANALOG + 7);
    pub const RIGHT_RIGHT: Key = Key(ANALOG + 8);
    pub const RIGHT_LEFT: Key = Key(ANALOG + 9);
    pub const RIGHT_UP: Key = Key(ANALOG + 10);
    pub const RIGHT_DOWN: Key = Key(ANALOG + 11);
    pub const LEFT_TRIGGER: Key = Key(ANALOG + 12);
    pub const RIGHT_TRIGGER: Key = Key(ANALOG + 13);

    /// The key with this code, if it's one a sensor can read: not E (5)
    /// or T (20).
    pub fn from_code(code: u32) -> Option<Key> {
        let k = Key(u8::try_from(code).ok()?);
        (code >= 1 && code < KEY_NAMES.len() as u32 && code != 5 && code != 20).then_some(k)
    }

    /// The `n`th letter, from A (0).
    pub fn letter(n: u8) -> Option<Key> {
        if n < 26 {
            Key::from_code(n as u32 + 1)
        } else {
            None
        }
    }

    /// The digit `n`.
    pub fn digit(n: u8) -> Option<Key> {
        (n < 10).then(|| Key(27 + n))
    }

    /// Every key a sensor can read.
    pub fn all() -> impl Iterator<Item = Key> {
        (0..KEY_NAMES.len() as u32).filter_map(Key::from_code)
    }

    /// What a key sensor's setting is for it: its code.
    pub fn code(self) -> u32 {
        self.0 as u32
    }

    /// Its bit in [`Input::keys`]: none for a stick or trigger.
    pub fn bit(self) -> u64 {
        if self.0 < ANALOG { 1 << self.0 } else { 0 }
    }

    /// Whether it's on a gamepad.
    pub fn is_pad(self) -> bool {
        self.0 >= PAD
    }

    /// How far it's pushed given `input`: 0 or 1 for a key or button, -1
    /// to 1 for a stick across, 0 to 1 for half a stick or a trigger.
    pub fn value(self, input: &Input) -> f32 {
        if self.0 < ANALOG {
            return if input.keys & self.bit() != 0 {
                1.0
            } else {
                0.0
            };
        }
        let axis = |i: usize| input.axes[i] as f32 / 100.0;
        match self.0 - ANALOG {
            n @ 0..4 => axis(n as usize),
            n @ 4..12 => {
                let n = n - 4;
                let v = axis((n / 2) as usize);
                (if n % 2 == 0 { v } else { -v }).max(0.0)
            }
            12 => axis(Input::LEFT_TRIGGER).max(0.0),
            _ => axis(Input::RIGHT_TRIGGER).max(0.0),
        }
    }

    pub fn name(self) -> &'static str {
        KEY_NAMES[self.0 as usize]
    }

    /// What a key sensor set to `state` reads (its low byte): W unless
    /// set.
    pub fn of_state(state: u32) -> Key {
        Key::from_code(state & 0xff).unwrap_or(Key::W)
    }
}

/// Signal levels (§5.3) are set in steps of 5%, from -100% to +100%.
pub const LEVEL_STEP: f32 = 0.05;
/// Steps from +100% down to -100%.
pub const LEVEL_STEPS: u32 = 40;

/// The level a key sensor set to `state` drives its fibres at while its
/// key is held: its second byte, in steps down from +100% (so 0, as
/// built, is +100%).
pub fn key_level(state: u32) -> f32 {
    1.0 - ((state >> 8) & 0xff).min(LEVEL_STEPS) as f32 * LEVEL_STEP
}

/// A key sensor's state for reading `key` and driving at `level` (rounded
/// to a step).
pub fn key_state(key: Key, level: f32) -> u32 {
    let steps = ((1.0 - level.clamp(-1.0, 1.0)) / LEVEL_STEP).round() as u32;
    let code = if key == Key::W { 0 } else { key.code() };
    code | steps.min(LEVEL_STEPS) << 8
}

/// How an attenuator or amplifier changes a signal: by a fixed amount,
/// or by a share of it, in steps of 5% up to 100%. Kept in its brick's
/// state: the step in its low byte (0 as built: 50%), and bit 8 for a
/// fixed amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Gain {
    pub fixed: bool,
    pub step: u8,
}

/// Steps of a [`Gain`]'s amount.
pub const GAIN_STEPS: u8 = 20;
const GAIN_DEFAULT: u8 = 10;

impl Default for Gain {
    fn default() -> Self {
        Gain {
            fixed: false,
            step: GAIN_DEFAULT,
        }
    }
}

impl Gain {
    pub fn from_state(state: u32) -> Option<Gain> {
        if state >> 9 != 0 {
            return None;
        }
        let step = match (state & 0xff) as u8 {
            0 => GAIN_DEFAULT,
            s if s <= GAIN_STEPS => s,
            _ => return None,
        };
        Some(Gain {
            fixed: state & 0x100 != 0,
            step,
        })
    }

    pub fn state(self) -> u32 {
        let step = if self.step == GAIN_DEFAULT {
            0
        } else {
            self.step as u32
        };
        step | (self.fixed as u32) << 8
    }

    /// How much, 0.05 to 1: a level, or a share.
    pub fn amount(self) -> f32 {
        self.step as f32 * LEVEL_STEP
    }

    /// `v` made weaker, towards 0 but never past it.
    pub fn down(self, v: f32) -> f32 {
        if self.fixed {
            v.signum() * (v.abs() - self.amount()).max(0.0)
        } else {
            v * (1.0 - self.amount())
        }
    }

    /// `v` made stronger, the way it already is (nothing stays nothing),
    /// at most to ±1.
    pub fn up(self, v: f32) -> f32 {
        if v == 0.0 {
            0.0
        } else if self.fixed {
            v.signum() * (v.abs() + self.amount()).min(1.0)
        } else {
            (v * (1.0 + self.amount())).clamp(-1.0, 1.0)
        }
    }
}

/// A one-way signal piece (§5.3): it reads the fibres at its back and
/// drives those at its front with what it makes of them, never the other
/// way. Only an amplifier needs power.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pass {
    /// The same.
    Diode,
    /// The other way: its sign turned over.
    Inverter,
    Attenuator(Gain),
    Amplifier(Gain),
}

/// Whether a brick of `shape` can have setting `state` (0 for
/// anything).
pub fn valid_state(reg: &ShapeRegistry, shape: ShapeId, state: u32) -> bool {
    state == 0
        || match reg.get(shape).map(|s| s.name.as_str()) {
            Some("key_sensor") => {
                state >> 16 == 0
                    && (state & 0xff == 0 || Key::from_code(state & 0xff).is_some())
                    && (state >> 8) & 0xff <= LEVEL_STEPS
            }
            Some("motor") => crate::kinetic::MotorSetting::from_state(state).is_some(),
            Some("attenuator" | "amplifier") => Gain::from_state(state).is_some(),
            _ => false,
        }
}

/// Whether a brick of `shape` has settings to change: a key sensor (its
/// key and level), a motor (its speed and torque), an attenuator or an
/// amplifier (how much).
pub fn configurable(reg: &ShapeRegistry, shape: ShapeId) -> bool {
    reg.get(shape).is_some_and(|s| {
        matches!(
            s.name.as_str(),
            "key_sensor" | "motor" | "attenuator" | "amplifier"
        )
    })
}

/// A relay that switches light (§5.3): it reads the signal at its back
/// and, while it has power and its control (its sides) is on, passes it
/// out of its front as a diode would. At rest (control off, or no
/// power), a plain relay passes nothing and a changeover passes it out
/// of its right side instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Optic {
    /// Normally open: its control is either side.
    Relay,
    /// Normally open at its front, normally closed at its right; its
    /// control is its left.
    Changeover,
}

/// A piece that makes or takes water (the server's `flow.rs`): it works
/// the water cell on top of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tap {
    /// Keeps the cell full of loose water.
    Spring,
    /// Empties the cell (the water is gone).
    Drain,
}

/// What a logic gate does with its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gate {
    Not,
    And,
    Or,
    Xor,
}

/// What a piece is to electricity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// Copper of any shape: carries power.
    Wire,
    /// A wire connector: carries power like copper, and is the only part
    /// a motor takes power from by touching it.
    Connector,
    /// Draws power, and carries it.
    Lamp,
    /// Makes this much power in full sun.
    Panel(f32),
    /// Holds this much energy.
    Battery(f32),
    /// A light pipe: carries a signal, not power. Everything driving a
    /// network of them adds up, at most ±1.
    Fiber,
    /// A gate whose output faces this way (its inputs are its left and
    /// right sides, or its back for NOT).
    Gate(Gate, Dir),
    /// A switch, on or off: drives the light pipes beside it.
    Switch(bool),
    /// A key sensor: drives the light pipes beside it at its level while
    /// the pilot of the vehicle it's on holds its key.
    Key(Key, f32),
    /// A one-way signal piece whose output faces this way (its input is
    /// its back).
    Pass(Pass, Dir),
    /// On while the sun is up: drives the light pipes beside it.
    Sensor,
    /// Carries power while a light pipe beside it is on, and otherwise
    /// joins nothing: a power switch worked by logic.
    Relay,
    /// A relay switching light, whose front faces this way.
    Optic(Optic, Dir),
    /// A turning part (§5.5). Only motors take power.
    Turning(crate::kinetic::Turning),
    /// A belt, from the pulley whose middle is its part's `pos` to the
    /// one whose middle is this: carries no power, only turning.
    Belt(I64Vec3),
    /// A spring or drain: needs no power, and runs unless the light pipes
    /// beside it are off, as a lamp lights.
    Tap(Tap),
}

impl Role {
    /// Whether it carries and draws power.
    pub fn is_power(self) -> bool {
        match self {
            Role::Fiber | Role::Belt(_) | Role::Tap(_) => false,
            Role::Pass(p, _) => matches!(p, Pass::Amplifier(_)),
            Role::Turning(t) => t.kind.is_driver(),
            _ => true,
        }
    }

    /// Whether it's logic that needs power: a gate, switch, sensor,
    /// amplifier or light relay.
    pub fn is_logic(self) -> bool {
        matches!(
            self,
            Role::Gate(..)
                | Role::Switch(_)
                | Role::Sensor
                | Role::Key(..)
                | Role::Pass(Pass::Amplifier(_), _)
                | Role::Optic(..)
        )
    }
}

/// The other state of a switch shape: `switch_off` for `switch_on` and
/// back.
pub fn toggled(reg: &ShapeRegistry, shape: ShapeId) -> Option<ShapeId> {
    let name = &reg.get(shape)?.name;
    match name.as_str() {
        "switch_off" => reg.by_name("switch_on"),
        "switch_on" => reg.by_name("switch_off"),
        _ => None,
    }
}

/// The shapes that have a role whatever their colour. A gate's role is
/// stored facing +z and turned with its brick.
#[derive(Clone, Debug)]
pub struct Roles {
    shapes: HashMap<ShapeId, Role>,
}

impl Roles {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let mut shapes = HashMap::new();
        for (name, role) in [
            ("solar_panel_2x2", Role::Panel(PANEL)),
            // Its cells' area to the 2 × 2's.
            ("solar_panel_3x3", Role::Panel(PANEL * 9.0 / 4.0)),
            ("battery_1x1", Role::Battery(BATTERY)),
            ("battery_2x2", Role::Battery(4.0 * BATTERY)),
            ("light_pipe_1x2", Role::Fiber),
            ("light_pipe_1x4", Role::Fiber),
            ("light_pipe_1x8", Role::Fiber),
            ("light_pipe_up", Role::Fiber),
            ("gate_not", Role::Gate(Gate::Not, Dir::PosZ)),
            ("gate_and", Role::Gate(Gate::And, Dir::PosZ)),
            ("gate_or", Role::Gate(Gate::Or, Dir::PosZ)),
            ("gate_xor", Role::Gate(Gate::Xor, Dir::PosZ)),
            ("switch_off", Role::Switch(false)),
            ("switch_on", Role::Switch(true)),
            ("daylight_sensor", Role::Sensor),
            ("relay", Role::Relay),
            ("relay_optic", Role::Optic(Optic::Relay, Dir::PosZ)),
            (
                "relay_changeover",
                Role::Optic(Optic::Changeover, Dir::PosZ),
            ),
            ("spring", Role::Tap(Tap::Spring)),
            ("drain", Role::Tap(Tap::Drain)),
            ("wire_connector", Role::Connector),
            ("fiber_holder", Role::Fiber),
            ("fiber_hub", Role::Fiber),
            ("pipe_1x2", Role::Fiber),
            ("pipe_1x4", Role::Fiber),
            ("pipe_1x8", Role::Fiber),
            ("key_sensor", Role::Key(Key::W, 1.0)),
            ("diode", Role::Pass(Pass::Diode, Dir::PosZ)),
            ("inverter", Role::Pass(Pass::Inverter, Dir::PosZ)),
            (
                "attenuator",
                Role::Pass(Pass::Attenuator(Gain::default()), Dir::PosZ),
            ),
            (
                "amplifier",
                Role::Pass(Pass::Amplifier(Gain::default()), Dir::PosZ),
            ),
        ] {
            if let Some(id) = reg.by_name(name) {
                shapes.insert(id, role);
            }
        }
        Self { shapes }
    }

    /// Whether bricks of `shape` show how they are: lit, or how full.
    pub fn is_shown(&self, shape: ShapeId) -> bool {
        matches!(
            self.shapes.get(&shape),
            Some(Role::Lamp | Role::Fiber | Role::Battery(_))
        )
    }

    /// Whether bricks of `shape` are batteries.
    pub fn is_battery(&self, shape: ShapeId) -> bool {
        matches!(self.shapes.get(&shape), Some(Role::Battery(_)))
    }

    pub fn of(&self, b: &SectionBrick) -> Option<Role> {
        if let Some(&r) = self.shapes.get(&b.kind.shape) {
            Some(match r {
                Role::Gate(g, d) => Role::Gate(g, b.orient.apply_dir(d)),
                Role::Pass(p, d) => Role::Pass(p, b.orient.apply_dir(d)),
                Role::Optic(o, d) => Role::Optic(o, b.orient.apply_dir(d)),
                r => r,
            })
        } else if b.kind.colour == colour::LAMP {
            Some(Role::Lamp)
        } else if b.kind.colour == colour::COPPER {
            Some(Role::Wire)
        } else {
            None
        }
    }
}

/// A piece with a role: where it is (its brick's position, which names
/// it) and the stud × plate cells it fills, lo inclusive, hi exclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub pos: I64Vec3,
    pub lo: I64Vec3,
    pub hi: I64Vec3,
    pub role: Role,
    /// A cable (§5.4) fills no cells, but joins what fills these two: a
    /// wire the cells just inside its ends' connectors, a fibre those just
    /// outside, where a light pipe would be (so a gate reads it as it
    /// would a pipe). Its `pos` is its first end.
    pub link: Option<[I64Vec3; 2]>,
}

/// The parts among a section's bricks; `origin` is the section's. A key
/// sensor reads the key it's set to, at its level; an attenuator or
/// amplifier changes signals by what it's set to.
pub fn parts(
    reg: &ShapeRegistry,
    roles: &Roles,
    origin: I64Vec3,
    bricks: impl Iterator<Item = SectionBrick>,
) -> Vec<Part> {
    let cell = CELL;
    bricks
        .filter_map(|b| {
            let role = match roles.of(&b) {
                Some(Role::Key(..)) => Some(Role::Key(Key::of_state(b.state), key_level(b.state))),
                Some(Role::Pass(Pass::Attenuator(_), d)) => Some(Role::Pass(
                    Pass::Attenuator(Gain::from_state(b.state).unwrap_or_default()),
                    d,
                )),
                Some(Role::Pass(Pass::Amplifier(_), d)) => Some(Role::Pass(
                    Pass::Amplifier(Gain::from_state(b.state).unwrap_or_default()),
                    d,
                )),
                r => r,
            };
            let role = role.or_else(|| {
                let brick = crate::world::Brick {
                    kind: b.kind,
                    pos: origin + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                };
                crate::kinetic::turning(reg, &brick).map(Role::Turning)
            })?;
            let bounds = b.bounds(reg);
            let (lo, hi) = (
                origin + bounds.min.as_i64vec3(),
                origin + bounds.max.as_i64vec3(),
            );
            Some(Part {
                pos: origin + b.pos.get().as_i64vec3(),
                lo: lo.div_euclid(cell),
                hi: (hi + cell - 1).div_euclid(cell),
                role,
                link: None,
            })
        })
        .collect()
}

/// The parts that are cables: wires join power networks, fibres signal
/// networks. (Rope carries nothing.)
pub fn cable_parts(cables: impl Iterator<Item = Cable>) -> Vec<Part> {
    cables
        .filter(|c| c.kind() != CableKind::Rope)
        .map(|c| {
            let [a, b] = if c.kind() == CableKind::Fiber {
                c.outer_cells()
            } else {
                c.inner_cells()
            };
            Part {
                pos: c.a(),
                lo: a,
                hi: a,
                role: match c.kind() {
                    CableKind::Wire | CableKind::Rope => Role::Wire,
                    CableKind::Fiber => Role::Fiber,
                    CableKind::Belt => Role::Belt(c.b()),
                },
                link: Some([a, b]),
            }
        })
        .collect()
}

/// A network's makeup.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Net {
    /// Power its panels make in full sun.
    pub panels: f32,
    /// Energy its batteries can hold.
    pub capacity: f32,
}

/// Which network each part is in (indices into `parts`), and the networks.
/// `closed(i)`: whether relay `i` carries power now; one that doesn't is
/// a network of its own.
pub fn networks(parts: &[Part], closed: impl Fn(usize) -> bool) -> (Vec<usize>, Vec<Net>) {
    let carries =
        |i: usize| parts[i].role.is_power() && (parts[i].role != Role::Relay || closed(i));
    let mut parent: Vec<usize> = (0..parts.len()).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    // A motor or servo takes power only from a connector it touches, or
    // a wire plugged into it: not from copper or a battery it stands on.
    let motor = |i: usize| matches!(parts[i].role, Role::Turning(t) if t.kind.is_driver());
    let touch = |i: usize, j: usize| {
        (!motor(i) || parts[j].role == Role::Connector)
            && (!motor(j) || parts[i].role == Role::Connector)
    };
    let mut cells: HashMap<I64Vec3, usize> = HashMap::new();
    for (i, p) in parts.iter().enumerate() {
        if !carries(i) {
            continue;
        }
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    cells.insert(I64Vec3::new(x, y, z), i);
                }
            }
        }
    }
    for (i, p) in parts.iter().enumerate() {
        if !carries(i) {
            continue;
        }
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    let c = I64Vec3::new(x, y, z);
                    for d in [I64Vec3::X, I64Vec3::Y, I64Vec3::Z] {
                        if let Some(&j) = cells.get(&(c + d))
                            && j != i
                            && touch(i, j)
                        {
                            let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                            parent[a] = b;
                        }
                    }
                }
            }
        }
    }
    for (i, p) in parts.iter().enumerate() {
        if let (Some(ends), true) = (p.link, carries(i)) {
            for e in ends {
                if let Some(&j) = cells.get(&e)
                    && carries(j)
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut nets: Vec<Net> = Vec::new();
    let of: Vec<usize> = (0..parts.len())
        .map(|i| {
            let root = find(&mut parent, i);
            let n = *index.entry(root).or_insert_with(|| {
                nets.push(Net::default());
                nets.len() - 1
            });
            let net = &mut nets[n];
            match parts[i].role {
                Role::Panel(p) => net.panels += p,
                Role::Battery(c) => net.capacity += c,
                _ => {}
            }
            n
        })
        .collect();
    (of, nets)
}

/// How many of a battery gauge's segments are lit when full.
pub const GAUGE: u8 = 4;

/// A power network's energy as time goes by (§5.2): its panels make power
/// as the sun shines on them, what's on draws it, and its batteries, as
/// one store, take what's spare and make up what's short. Run flat, it
/// gives no power until there's enough again: more sun than it draws, or
/// batteries [`RESTART`] full.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    pub panels: f32,
    pub capacity: f32,
    /// Energy its batteries hold now, in watt-days, 0 to `capacity`.
    pub stored: f32,
    /// Whether it gives power now.
    pub on: bool,
}

impl Flow {
    /// Network `net`, its batteries holding `stored`.
    pub fn new(net: &Net, stored: f32) -> Self {
        Self {
            panels: net.panels,
            capacity: net.capacity,
            stored: stored.clamp(0.0, net.capacity),
            on: net.panels > 0.0 || stored > 0.0,
        }
    }

    /// How full its batteries are, 0 to 1 (0 with none).
    pub fn fill(&self) -> f32 {
        if self.capacity > 0.0 {
            self.stored / self.capacity
        } else {
            0.0
        }
    }

    /// How full, in gauge segments (0 to [`GAUGE`]).
    pub fn gauge(&self) -> u8 {
        (self.fill() * GAUGE as f32)
            .round()
            .clamp(0.0, GAUGE as f32) as u8
    }

    /// Run on from time of day `from` to `to` (going round past midnight
    /// if `to` is earlier), with what's on drawing `demand` while it gives
    /// power; `sun` says how strongly the sun shines at a time of day.
    /// Over a long time it goes slot by slot, as the sun changes.
    pub fn advance(&mut self, from: f64, to: f64, demand: f32, sun: impl Fn(f64) -> f32) {
        let mut left = (to - from).rem_euclid(1.0);
        let mut t = from.rem_euclid(1.0);
        if left == 0.0 {
            self.run(0.0, self.panels * sun(t), demand);
            return;
        }
        while left > 1e-12 {
            let edge = ((t * SLOTS as f64).floor() + 1.0) / SLOTS as f64;
            let dt = (edge - t).min(left);
            self.run(dt as f32, self.panels * sun(t), demand);
            t = (t + dt).rem_euclid(1.0);
            left -= dt;
        }
    }

    /// `dt` days making `supply` with `demand` on.
    fn run(&mut self, dt: f32, supply: f32, demand: f32) {
        if self.panels <= 0.0 && self.capacity <= 0.0 {
            self.on = false;
            return;
        }
        if supply >= demand {
            self.on = true;
            self.stored = (self.stored + (supply - demand) * dt).min(self.capacity);
            return;
        }
        let short = (demand - supply) * dt;
        let may = self.on || self.stored >= RESTART * self.capacity && self.stored > 0.0;
        if may && self.stored >= short && (self.stored > 0.0 || short > 0.0) {
            self.stored -= short;
            self.on = true;
        } else {
            // Flat: what's on stops, and the panels charge what's left.
            self.on = false;
            self.stored = if may {
                0.0
            } else {
                (self.stored + supply * dt).min(self.capacity)
            };
        }
    }
}

/// A level as sent and kept for drawing: whole percent, -100 to 100.
pub fn level_code(v: f32) -> i8 {
    (v.clamp(-1.0, 1.0) * 100.0).round() as i8
}

/// The level of the signal networks `nets` together: what they carry
/// added up, at most ±1.
pub fn level(signals: &[f32], nets: &[usize]) -> f32 {
    nets.iter()
        .map(|&n| signals.get(n).copied().unwrap_or(0.0))
        .sum::<f32>()
        .clamp(-1.0, 1.0)
}

/// What each of `nets` power networks would draw now if it had power
/// (`of`: each part's network): every gate, switch, sensor and amplifier,
/// lamps the circuit switches on (or nothing switches), and motors
/// running (as much as they're asked to).
pub fn demand(
    parts: &[Part],
    of: &[usize],
    nets: usize,
    circuit: &Circuit,
    signals: &[f32],
) -> Vec<f32> {
    let mut out = vec![0.0; nets];
    let on = |n: &[usize]| n.is_empty() || level(signals, n) > 0.0;
    let switched: std::collections::HashMap<usize, &Vec<usize>> =
        circuit.lamps.iter().map(|(i, n)| (*i, n)).collect();
    let drive = circuit.motor_drive(signals);
    for (i, p) in parts.iter().enumerate() {
        let draw = match p.role {
            r if r.is_logic() => LOGIC,
            Role::Lamp if switched.get(&i).is_none_or(|n| on(n)) => LAMP,
            Role::Turning(t)
                if t.kind == crate::kinetic::KineticKind::Motor
                    && drive.get(&i).copied().unwrap_or(1.0) != 0.0 =>
            {
                t.motor.power() * drive.get(&i).copied().unwrap_or(1.0).abs()
            }
            Role::Turning(t) if t.kind == crate::kinetic::KineticKind::Servo => {
                crate::kinetic::SERVO_LOAD
            }
            _ => 0.0,
        };
        out[of[i]] += draw;
    }
    out
}

/// The cells just outside `p`'s face towards `d`.
fn face(p: &Part, d: Dir) -> impl Iterator<Item = I64Vec3> + use<> {
    let v = d.vec().as_i64vec3();
    let (lo, hi) = (p.lo, p.hi);
    // The layer on that side: one cell thick, just past the face.
    let (a, b) = (
        I64Vec3::select(
            v.cmpgt(I64Vec3::ZERO),
            hi,
            I64Vec3::select(v.cmplt(I64Vec3::ZERO), lo - 1, lo),
        ),
        I64Vec3::select(
            v.cmpgt(I64Vec3::ZERO),
            hi + 1,
            I64Vec3::select(v.cmplt(I64Vec3::ZERO), lo, hi),
        ),
    );
    (a.z..b.z).flat_map(move |z| {
        (a.y..b.y).flat_map(move |y| (a.x..b.x).map(move |x| I64Vec3::new(x, y, z)))
    })
}

/// Turn horizontal `d` a quarter left (looking down, from +z to -x).
fn left_of(d: Dir) -> Dir {
    match d {
        Dir::PosZ => Dir::NegX,
        Dir::NegX => Dir::NegZ,
        Dir::NegZ => Dir::PosX,
        Dir::PosX => Dir::PosZ,
        d => d,
    }
}

fn opposite(d: Dir) -> Dir {
    Dir::from_vec(-d.vec()).unwrap_or(d)
}

/// A piece of logic in a circuit: what it is, which signal networks feed
/// each of its inputs, and which it drives.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Its index among the parts.
    pub part: usize,
    pub role: Role,
    pub inputs: [Vec<usize>; 2],
    pub outputs: Vec<usize>,
    /// A changeover relay's other output (its right side); empty for
    /// anything else.
    pub alt: Vec<usize>,
}

/// The logic among some parts: signal networks of light pipes, and what
/// drives and reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Circuit {
    /// Each part's signal network, if it's a light pipe.
    pub fiber: Vec<Option<usize>>,
    pub signals: usize,
    pub elements: Vec<Element>,
    /// Lamps (their part index) and the signal networks that switch them.
    pub lamps: Vec<(usize, Vec<usize>)>,
    /// Relays (their part index) and the signal networks that close them.
    pub relays: Vec<(usize, Vec<usize>)>,
    /// Motors (their part index) and the signal networks along their
    /// bodies.
    pub motors: Vec<(usize, Vec<usize>)>,
    /// Springs and drains (their part index) and the signal networks that
    /// switch them.
    pub taps: Vec<(usize, Vec<usize>)>,
}

/// Work out the circuit among `parts`.
pub fn circuit(parts: &[Part]) -> Circuit {
    // Light pipes join where they touch, as copper does.
    let fibers: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].role == Role::Fiber)
        .collect();
    let mut cells: HashMap<I64Vec3, usize> = HashMap::new();
    for (k, &i) in fibers.iter().enumerate() {
        let p = &parts[i];
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    cells.insert(I64Vec3::new(x, y, z), k);
                }
            }
        }
    }
    let mut parent: Vec<usize> = (0..fibers.len()).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    // A fibre cable fills the cells just outside its ends, as the end of
    // a pipe there would: it joins what touches them, and what it's
    // plugged into reads it there.
    for (k, &i) in fibers.iter().enumerate() {
        if let Some(ends) = parts[i].link {
            for e in ends {
                match cells.get(&e) {
                    Some(&j) => {
                        let (a, b) = (find(&mut parent, k), find(&mut parent, j));
                        parent[a] = b;
                    }
                    None => {
                        cells.insert(e, k);
                    }
                }
            }
        }
    }
    for (c, &k) in &cells {
        for d in [I64Vec3::X, I64Vec3::Y, I64Vec3::Z] {
            if let Some(&j) = cells.get(&(c + d)) {
                let (a, b) = (find(&mut parent, k), find(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut fiber = vec![None; parts.len()];
    let mut net_of = vec![0; fibers.len()];
    for (k, &i) in fibers.iter().enumerate() {
        let root = find(&mut parent, k);
        let n = index.len();
        let n = *index.entry(root).or_insert(n);
        fiber[i] = Some(n);
        net_of[k] = n;
    }
    let signals = index.len();
    // The signal networks beside a face of a part.
    let beside = |p: &Part, dirs: &[Dir]| -> Vec<usize> {
        let mut out: Vec<usize> = dirs
            .iter()
            .flat_map(|&d| face(p, d))
            .filter_map(|c| cells.get(&c).map(|&k| net_of[k]))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    let sides = [Dir::PosX, Dir::NegX, Dir::PosZ, Dir::NegZ];
    let mut elements = Vec::new();
    let mut lamps = Vec::new();
    let mut relays = Vec::new();
    let mut taps = Vec::new();
    let mut motors = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let mut alt = Vec::new();
        let (inputs, outputs) = match p.role {
            Role::Optic(o, front) => {
                let control = match o {
                    Optic::Relay => beside(p, &[left_of(front), opposite(left_of(front))]),
                    Optic::Changeover => {
                        alt = beside(p, &[opposite(left_of(front))]);
                        beside(p, &[left_of(front)])
                    }
                };
                (
                    [beside(p, &[opposite(front)]), control],
                    beside(p, &[front]),
                )
            }
            Role::Gate(Gate::Not, front) | Role::Pass(_, front) => (
                [beside(p, &[opposite(front)]), Vec::new()],
                beside(p, &[front]),
            ),
            Role::Gate(_, front) => (
                [
                    beside(p, &[left_of(front)]),
                    beside(p, &[opposite(left_of(front))]),
                ],
                beside(p, &[front]),
            ),
            Role::Switch(_) | Role::Sensor => ([Vec::new(), Vec::new()], beside(p, &sides)),
            // A key sensor's fibres can plug into its top too.
            Role::Key(..) => (
                [Vec::new(), Vec::new()],
                beside(p, &[Dir::PosX, Dir::NegX, Dir::PosZ, Dir::NegZ, Dir::PosY]),
            ),
            // A motor or servo reads the pipes along its body.
            Role::Turning(t) if t.kind.is_driver() => {
                let a = t.axis as usize;
                let along: Vec<Dir> = Dir::ALL.into_iter().filter(|d| d.vec()[a] == 0).collect();
                motors.push((i, beside(p, &along)));
                continue;
            }
            Role::Lamp => {
                let by = beside(p, &Dir::ALL);
                if !by.is_empty() {
                    lamps.push((i, by));
                }
                continue;
            }
            Role::Relay => {
                relays.push((i, beside(p, &Dir::ALL)));
                continue;
            }
            Role::Tap(_) => {
                taps.push((i, beside(p, &Dir::ALL)));
                continue;
            }
            _ => continue,
        };
        elements.push(Element {
            part: i,
            role: p.role,
            inputs,
            outputs,
            alt,
        });
    }
    Circuit {
        fiber,
        signals,
        elements,
        lamps,
        relays,
        motors,
        taps,
    }
}

impl Circuit {
    /// Which parts are relays carrying power, given `signals`: those a
    /// signal above 0 reaches.
    pub fn closed(&self, signals: &[f32]) -> HashSet<usize> {
        self.relays
            .iter()
            .filter(|(_, by)| level(signals, by) > 0.0)
            .map(|&(i, _)| i)
            .collect()
    }

    /// Which springs and drains (by part index) run given `signals`: those
    /// nothing is wired to, and those a signal above 0 reaches.
    pub fn running(&self, signals: &[f32]) -> HashSet<usize> {
        self.taps
            .iter()
            .filter(|(_, by)| tap_runs(signals, by))
            .map(|&(i, _)| i)
            .collect()
    }

    /// How each motor (by part index) is asked to turn given `signals`:
    /// the level along it, -1 (backwards, full speed) to 1 (forwards). A
    /// motor nothing is wired to runs forwards.
    pub fn motor_drive(&self, signals: &[f32]) -> HashMap<usize, f32> {
        self.motors
            .iter()
            .map(|(i, by)| {
                (
                    *i,
                    if by.is_empty() {
                        1.0
                    } else {
                        level(signals, by)
                    },
                )
            })
            .collect()
    }

    /// One gate delay on: the signals that follow from `signals`, given
    /// which elements have power (`powered`, by element; only those that
    /// need it look), whether it's day and what the pilot holds. Each network carries what drives it added up, at
    /// most ±1. A gate reads a side as on above 0, and drives 1.
    pub fn step(&self, signals: &[f32], powered: &[bool], day: bool, input: &Input) -> Vec<f32> {
        let mut out = vec![0.0f32; self.signals];
        for (e, &power) in self.elements.iter().zip(powered) {
            let (v, w) = drive(e, signals, power, day, input);
            if v != 0.0 {
                for &o in &e.outputs {
                    out[o] += v;
                }
            }
            if w != 0.0 {
                for &o in &e.alt {
                    out[o] += w;
                }
            }
        }
        for v in &mut out {
            *v = v.clamp(-1.0, 1.0);
        }
        out
    }

    /// How each logic part (by part index) looks given `signals`, as its
    /// insides show it (§5.3): what comes in and goes out, whether it
    /// has power (`powered`, by part) and whether it's switched. Relays
    /// that switch power show whether they're closed.
    pub fn looks(
        &self,
        signals: &[f32],
        powered: impl Fn(usize) -> bool,
        day: bool,
        input: &Input,
    ) -> Vec<(usize, PartLook)> {
        let on = |nets: &[usize]| level(signals, nets) > 0.0;
        let mut out: Vec<(usize, PartLook)> = self
            .elements
            .iter()
            .map(|e| {
                let power = powered(e.part);
                let [a, b] = &e.inputs;
                let (v, w) = drive(e, signals, power, day, input);
                let active = match e.role {
                    Role::Gate(Gate::Xor, _) => on(a) != on(b),
                    Role::Optic(..) => power && on(b),
                    _ => false,
                };
                let look = PartLook::default()
                    .with(Signal::A, level(signals, a))
                    .with(Signal::B, level(signals, b))
                    .with(Signal::Out, v)
                    .with(Signal::Alt, w)
                    .powered(power)
                    .active(active);
                (e.part, look)
            })
            .collect();
        for (i, by) in &self.relays {
            let l = level(signals, by);
            let look = PartLook::default()
                .with(Signal::A, l)
                .powered(powered(*i))
                .active(l > 0.0);
            out.push((*i, look));
        }
        // A spring or drain shows whether it runs.
        for (i, by) in &self.taps {
            let look = PartLook::default()
                .with(Signal::A, level(signals, by))
                .active(tap_runs(signals, by));
            out.push((*i, look));
        }
        out
    }
}

/// Whether a spring or drain switched by `by` runs, given `signals`.
pub fn tap_runs(signals: &[f32], by: &[usize]) -> bool {
    by.is_empty() || level(signals, by) > 0.0
}

/// What element `e` drives out of its output and (a changeover's) other
/// output, given `signals`, whether it has power, whether it's day and
/// what the pilot holds. A gate reads a side as on above 0, and drives
/// 1.
fn drive(e: &Element, signals: &[f32], power: bool, day: bool, input: &Input) -> (f32, f32) {
    let on = |nets: &[usize]| level(signals, nets) > 0.0;
    let high = |b: bool| if b { 1.0 } else { 0.0 };
    let [a, b] = &e.inputs;
    // A changeover at rest passes light without power.
    if let Role::Optic(o, _) = e.role {
        let thrown = power && on(b);
        let l = level(signals, a);
        return match (thrown, o) {
            (true, _) => (l, 0.0),
            (false, Optic::Relay) => (0.0, 0.0),
            (false, Optic::Changeover) => (0.0, l),
        };
    }
    if e.role.is_logic() && !power {
        return (0.0, 0.0);
    }
    let v = match e.role {
        Role::Switch(s) => high(s),
        Role::Sensor => high(day),
        Role::Key(k, l) => k.value(input) * l,
        Role::Gate(Gate::Not, _) => high(!on(a)),
        Role::Gate(Gate::And, _) => high(on(a) && on(b)),
        Role::Gate(Gate::Or, _) => high(on(a) || on(b)),
        Role::Gate(Gate::Xor, _) => high(on(a) != on(b)),
        Role::Pass(Pass::Diode, _) => level(signals, a),
        Role::Pass(Pass::Inverter, _) => -level(signals, a),
        Role::Pass(Pass::Attenuator(g), _) => g.down(level(signals, a)),
        Role::Pass(Pass::Amplifier(g), _) => g.up(level(signals, a)),
        _ => 0.0,
    };
    (v, 0.0)
}

/// How strongly the sun shines on a panel at a time of day, 0 to 1: its
/// strength times how high it stands.
pub fn sun(day: f64) -> f32 {
    let sky = crate::sky::at(day);
    sky.sun.length() * sky.dir.y.max(0.0)
}

/// The sun in each slot of the day.
pub fn suns() -> [f32; SLOTS] {
    std::array::from_fn(|k| sun(k as f64 / SLOTS as f64))
}

/// The slot of a time of day (0 midnight, 0.5 noon).
pub fn slot(day: f64) -> usize {
    ((day.rem_euclid(1.0) * SLOTS as f64) as usize).min(SLOTS - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A switch drives a pipe into an AND gate's left; a sensor drives its
    /// right; its output pipe is on only while both are, given power. A NOT
    /// gate after it inverts that.
    #[test]
    fn gates_follow_their_inputs() {
        let one = I64Vec3::ONE;
        let pipe = |x: i64, z: i64, len: i64| part(x, 0, z, I64Vec3::new(1, 1, len), Role::Fiber);
        let parts = [
            // An AND gate at (0..2, 0..2) facing +z.
            part(
                0,
                0,
                0,
                I64Vec3::new(2, 1, 2),
                Role::Gate(Gate::And, Dir::PosZ),
            ),
            // Its left (-x) input pipe and the switch beside it.
            pipe(-1, 0, 2),
            part(-2, 0, 0, one, Role::Switch(true)),
            // Its right (+x) input pipe and the sensor beside it.
            pipe(2, 0, 2),
            part(3, 0, 0, one, Role::Sensor),
            // Its output pipe, running on to a NOT gate's back.
            pipe(0, 2, 2),
            part(
                0,
                0,
                4,
                I64Vec3::new(2, 1, 2),
                Role::Gate(Gate::Not, Dir::PosZ),
            ),
            pipe(0, 6, 1),
            // A lamp on the NOT's output.
            part(1, 0, 6, one, Role::Lamp),
        ];
        let c = circuit(&parts);
        assert_eq!(c.signals, 4);
        let net = |i: usize| c.fiber[i].unwrap();
        assert_eq!(c.lamps, vec![(8, vec![net(7)])]);
        let settle = |powered: &[bool], day: bool| {
            let mut s = vec![0.0; c.signals];
            for _ in 0..4 {
                s = c.step(&s, powered, day, &Input::default());
            }
            s.iter().map(|&v| v > 0.0).collect::<Vec<bool>>()
        };
        let all = vec![true; c.elements.len()];
        let s = settle(&all, true);
        assert!(s[net(1)] && s[net(3)] && s[net(5)] && !s[net(7)]);
        let s = settle(&all, false);
        assert!(s[net(1)] && !s[net(3)] && !s[net(5)] && s[net(7)]);
        // Without power nothing drives anything.
        let s = settle(&vec![false; c.elements.len()], true);
        assert!(s.iter().all(|&v| !v));
        // Turned: the gate facing -x reads the pipes at its z sides.
        let turned = [
            part(
                0,
                0,
                0,
                I64Vec3::new(2, 1, 2),
                Role::Gate(Gate::Or, Dir::NegX),
            ),
            pipe(0, -1, 1),
            pipe(-1, 0, 1),
        ];
        let c = circuit(&turned);
        assert_eq!(c.elements[0].outputs, vec![c.fiber[2].unwrap()]);
        assert_eq!(c.elements[0].inputs[0], vec![c.fiber[1].unwrap()]);
    }

    /// What drives a network adds up, at most ±1; an inverter turns its
    /// back's level round, an attenuator takes a fixed amount off, an
    /// amplifier (given power) adds a share on, each only from its back to
    /// its front.
    #[test]
    fn signals_add_up_and_pass_one_way() {
        let one = I64Vec3::ONE;
        let pipe = |z: i64| part(0, 0, z, I64Vec3::new(2, 1, 1), Role::Fiber);
        let pass = |z: i64, p: Pass| part(0, 0, z, I64Vec3::new(2, 1, 2), Role::Pass(p, Dir::PosZ));
        let parts = [
            // Keys into the first pipe: W full on, S half back, D full on.
            pipe(-1),
            part(-1, 0, -1, one, Role::Key(Key::W, 1.0)),
            part(2, 0, -1, one, Role::Key(Key::S, -0.5)),
            part(0, 0, -2, one, Role::Key(Key::D, 1.0)),
            pass(0, Pass::Inverter),
            pipe(2),
            pass(
                3,
                Pass::Attenuator(Gain {
                    fixed: true,
                    step: 5,
                }),
            ),
            pipe(5),
            pass(
                6,
                Pass::Amplifier(Gain {
                    fixed: false,
                    step: 10,
                }),
            ),
            pipe(8),
            // A key on the last pipe, which doesn't reach back.
            part(2, 0, 8, one, Role::Key(Key::A, 0.25)),
        ];
        let c = circuit(&parts);
        let net = |i: usize| c.fiber[i].unwrap();
        let amp = c
            .elements
            .iter()
            .position(|e| matches!(e.role, Role::Pass(Pass::Amplifier(_), _)))
            .unwrap();
        let settle = |keys: &[Key], amp_power: bool| {
            let mut powered = vec![true; c.elements.len()];
            powered[amp] = amp_power;
            let bits = keys.iter().fold(0, |b, k| b | k.bit());
            let mut s = vec![0.0; c.signals];
            for _ in 0..6 {
                s = c.step(&s, &powered, true, &Input::keys(bits));
            }
            [net(0), net(5), net(7), net(9)].map(|n| (s[n] * 1000.0).round() / 1000.0)
        };
        // Half on: turned round, a quarter off, half as much again.
        assert_eq!(settle(&[Key::W, Key::S], true), [0.5, -0.5, -0.25, -0.375]);
        // Two full on add up to no more than full.
        assert_eq!(settle(&[Key::W, Key::D], true), [1.0, -1.0, -0.75, -1.0]);
        // A fixed amount off never goes past 0.
        assert_eq!(settle(&[Key::S], true), [-0.5, 0.5, 0.25, 0.375]);
        // The last key adds to the amplifier's output, and nothing back.
        assert_eq!(
            settle(&[Key::W, Key::S, Key::A], true),
            [0.5, -0.5, -0.25, -0.125]
        );
        // Unpowered, the amplifier drives nothing; the rest need no power.
        assert_eq!(settle(&[Key::W, Key::S], false), [0.5, -0.5, -0.25, 0.0]);
        // Lamps light above 0 only.
        assert_eq!(level_code(-0.375), -38);
        assert_eq!(level(&[0.75, 0.5, -2.0], &[0, 1]), 1.0);
        assert_eq!(level(&[0.75, 0.5, -2.0], &[0, 2]), -1.0);
    }

    /// Buttons read as keys; a stick across reads -1 to 1, half of one 0
    /// to 1 its way only, a trigger 0 to 1. A key sensor drives that times
    /// its level, so one at -100% reads a stick backwards.
    #[test]
    fn gamepads_read_how_far() {
        let mut input = Input::keys(Key::PAD_A.bit() | Key::W.bit());
        input.axes[Input::LEFT_X] = -40;
        input.axes[Input::RIGHT_Y] = 75;
        input.axes[Input::LEFT_TRIGGER] = 100;
        assert_eq!(Key::PAD_A.value(&input), 1.0);
        assert_eq!(Key::PAD_B.value(&input), 0.0);
        assert_eq!(Key::W.value(&input), 1.0);
        assert_eq!(Key::LEFT_X.value(&input), -0.4);
        assert_eq!(Key::LEFT_LEFT.value(&input), 0.4);
        assert_eq!(Key::LEFT_RIGHT.value(&input), 0.0);
        assert_eq!(Key::RIGHT_UP.value(&input), 0.75);
        assert_eq!(Key::RIGHT_DOWN.value(&input), 0.0);
        assert_eq!(Key::LEFT_TRIGGER.value(&input), 1.0);
        assert_eq!(Key::RIGHT_TRIGGER.value(&input), 0.0);
        assert_eq!(Key::LEFT_X.bit(), 0, "no bit of its own");
        assert!(Key::all().all(|k| Key::from_code(k.code()) == Some(k)));
        assert_eq!(
            Key::all()
                .filter(|k| k.bit() != 0)
                .map(|k| k.bit())
                .fold(0, |a, b| {
                    assert_eq!(a & b, 0);
                    a | b
                })
                .count_ones(),
            55
        );
        let c = circuit(&[
            part(0, 0, 0, I64Vec3::new(1, 1, 2), Role::Fiber),
            part(1, 0, 0, I64Vec3::ONE, Role::Key(Key::LEFT_X, -1.0)),
        ]);
        let s = c.step(&[0.0], &[true], true, &input);
        assert!((s[0] - 0.4).abs() < 1e-6);
    }

    /// Gains: weaker by a share or a fixed amount, never past 0; stronger
    /// by a share or a fixed amount, never past ±1, and nothing stays
    /// nothing.
    #[test]
    fn gains_go_as_set() {
        let pct = Gain {
            fixed: false,
            step: 5,
        };
        let fix = Gain {
            fixed: true,
            step: 5,
        };
        assert!((pct.down(0.8) - 0.6).abs() < 1e-6);
        assert!((fix.down(0.1)).abs() < 1e-6);
        assert!((fix.down(-0.5) + 0.25).abs() < 1e-6);
        assert!((pct.up(0.8) - 1.0).abs() < 1e-6);
        assert!((fix.up(-0.5) + 0.75).abs() < 1e-6);
        assert_eq!(fix.up(0.0), 0.0);
        for g in [
            pct,
            fix,
            Gain {
                fixed: true,
                step: GAIN_STEPS,
            },
        ] {
            assert_eq!(Gain::from_state(g.state()), Some(g));
        }
        assert_eq!(Gain::from_state(0), Some(Gain::default()));
    }

    /// Light pipes don't carry power, and copper carries no signal.
    #[test]
    fn pipes_and_copper_stay_apart() {
        let one = I64Vec3::ONE;
        let parts = [
            part(0, 0, 0, one, Role::Lamp),
            part(1, 0, 0, one, Role::Fiber),
            part(2, 0, 0, one, Role::Panel(PANEL)),
        ];
        let (of, nets) = networks(&parts, |_| true);
        assert_ne!(of[0], of[2]);
        assert_eq!(nets[of[0]].panels, 0.0);
    }

    /// A sun up from 6:00 to 18:00, strongest at noon.
    fn sun(day: f64) -> f32 {
        let t = (day - 0.25) * 2.0;
        if (0.0..=1.0).contains(&t) {
            (std::f64::consts::PI * t).sin() as f32 * 0.94
        } else {
            0.0
        }
    }

    fn part(x: i64, y: i64, z: i64, size: I64Vec3, role: Role) -> Part {
        let lo = I64Vec3::new(x, y, z);
        Part {
            pos: lo,
            lo,
            hi: lo + size,
            role,
            link: None,
        }
    }

    #[test]
    fn touching_parts_make_one_network() {
        let one = I64Vec3::ONE;
        let parts = [
            part(0, 0, 0, one, Role::Lamp),
            part(1, 0, 0, I64Vec3::new(3, 1, 1), Role::Wire),
            part(4, 0, 0, one, Role::Panel(PANEL)),
            // Diagonal: doesn't touch.
            part(5, 1, 0, one, Role::Lamp),
        ];
        let (of, nets) = networks(&parts, |_| true);
        assert_eq!(of[0], of[2]);
        assert_ne!(of[0], of[3]);
        assert_eq!(nets[of[0]].panels, PANEL);
        let circuit = circuit(&parts);
        assert_eq!(demand(&parts, &of, nets.len(), &circuit, &[])[of[0]], LAMP);
    }

    /// A day of a network drawing `demand`, from midnight, a gate step at
    /// a time: whether it gave power at the end of each slot.
    fn day(flow: &mut Flow, demand: f32) -> Vec<bool> {
        let steps = 8000;
        let mut on = vec![false; SLOTS];
        for k in 0..steps {
            let (a, b) = (k as f64 / steps as f64, (k + 1) as f64 / steps as f64);
            flow.advance(a, b, demand, sun);
            on[slot(a)] = flow.on;
        }
        on
    }

    #[test]
    fn a_solar_street_light_stays_lit() {
        let net = Net {
            panels: PANEL,
            capacity: BATTERY,
        };
        // Starting flat at midnight: dark till the sun's up, then lit
        // through the night after.
        let mut light = Flow::new(&net, 0.0);
        let first = day(&mut light, LAMP);
        assert!(!first[0] && first[SLOTS / 2]);
        assert!(light.fill() > 0.5, "charged by day: {}", light.fill());
        assert!(
            day(&mut light, LAMP).iter().all(|&on| on),
            "and lit all the next"
        );
        // Without the battery it's dark at night, lit at noon.
        let mut bare = Flow::new(
            &Net {
                capacity: 0.0,
                ..net
            },
            0.0,
        );
        let s = day(&mut bare, LAMP);
        assert!(!s[0] && s[SLOTS / 2]);
        // Without the panel it's always dark, once the battery is flat.
        let mut flat = Flow::new(&Net { panels: 0.0, ..net }, BATTERY / 2.0);
        let s = day(&mut flat, LAMP);
        assert!(s[0] && !s[SLOTS - 1] && flat.stored == 0.0, "{s:?}");
        // Drawing nothing, it keeps what it has.
        let mut idle = Flow::new(&Net { panels: 0.0, ..net }, BATTERY / 2.0);
        day(&mut idle, 0.0);
        assert_eq!(idle.stored, BATTERY / 2.0);
    }

    #[test]
    fn a_long_wait_goes_by_the_sun() {
        let net = Net {
            panels: PANEL,
            capacity: 100.0,
        };
        // Midnight to midnight in one go charges as a gate step at a time.
        let mut once = Flow::new(&net, 0.0);
        once.advance(0.0, 0.999999, 0.0, sun);
        let mut steps = Flow::new(&net, 0.0);
        day(&mut steps, 0.0);
        assert!(
            (once.stored - steps.stored).abs() < 0.01 * steps.stored,
            "{once:?} {steps:?}"
        );
        // A flat battery doesn't come back for a trickle at night.
        let mut f = Flow::new(
            &Net {
                panels: 0.0,
                capacity: BATTERY,
            },
            0.0,
        );
        f.advance(0.0, 0.01, LAMP, sun);
        assert!(!f.on);
    }

    /// A light relay passes the light at its back out of its front while
    /// it has power and a side is on; a changeover, at rest (its left off,
    /// or no power), out of its right instead. Their looks say so.
    #[test]
    fn light_relays_switch_light() {
        use crate::shape::{Cue, Signal};
        let one = I64Vec3::ONE;
        for optic in [Optic::Relay, Optic::Changeover] {
            let parts = [
                part(
                    0,
                    0,
                    0,
                    I64Vec3::new(2, 1, 2),
                    Role::Optic(optic, Dir::PosZ),
                ),
                // Its back, lit at -60% by a key.
                part(0, 0, -1, I64Vec3::new(2, 1, 1), Role::Fiber),
                part(0, 0, -2, one, Role::Key(Key::W, -0.6)),
                // Its left, and a key working it.
                part(-1, 0, 0, I64Vec3::new(1, 1, 2), Role::Fiber),
                part(-2, 0, 0, one, Role::Key(Key::S, 1.0)),
                // Its front and right.
                part(0, 0, 2, I64Vec3::new(2, 1, 1), Role::Fiber),
                part(2, 0, 0, I64Vec3::new(1, 1, 2), Role::Fiber),
            ];
            let c = circuit(&parts);
            let net = |i: usize| c.fiber[i].unwrap();
            let relay = c.elements.iter().position(|e| e.part == 0).unwrap();
            let settle = |keys: &[Key], power: bool| {
                let mut powered = vec![true; c.elements.len()];
                powered[relay] = power;
                let bits = keys.iter().fold(0, |b, k| b | k.bit());
                let mut s = vec![0.0; c.signals];
                for _ in 0..4 {
                    s = c.step(&s, &powered, true, &Input::keys(bits));
                }
                let look = c
                    .looks(&s, |i| i != 0 || power, true, &Input::keys(bits))
                    .into_iter()
                    .find(|l| l.0 == 0)
                    .unwrap()
                    .1;
                (
                    (s[net(5)] * 100.0).round(),
                    (s[net(6)] * 100.0).round(),
                    look,
                )
            };
            let rest = if optic == Optic::Changeover {
                -60.0
            } else {
                0.0
            };
            let (front, right, look) = settle(&[Key::W], true);
            assert_eq!((front, right), (0.0, rest), "{optic:?} at rest");
            assert!(!look.cue(Cue::Active) && look.cue(Cue::Power));
            assert_eq!(
                (look.level(Signal::A), look.level(Signal::Alt)),
                (-60, rest as i8)
            );
            let (front, right, look) = settle(&[Key::W, Key::S], true);
            assert_eq!((front, right), (-60.0, 0.0), "{optic:?} thrown");
            assert!(look.cue(Cue::Active) && look.cue(Cue::On(Signal::B)));
            assert_eq!(look.level(Signal::Out), -60);
            let (front, right, look) = settle(&[Key::W, Key::S], false);
            assert_eq!((front, right), (0.0, rest), "{optic:?} without power rests");
            assert!(!look.cue(Cue::Active) && !look.cue(Cue::Power));
        }
    }

    /// Stacked on their studs, logic parts share power (a gate on a gate
    /// on a battery has it), but not signals: a light pipe lying on a
    /// switch isn't lit by it.
    #[test]
    fn stacked_parts_share_power_not_signals() {
        let plate = I64Vec3::new(4, 1, 4);
        let parts = [
            part(0, 0, 0, plate, Role::Battery(BATTERY)),
            part(0, 1, 0, plate, Role::Gate(Gate::Not, Dir::PosZ)),
            part(0, 2, 0, plate, Role::Optic(Optic::Relay, Dir::PosZ)),
            part(0, 3, 0, I64Vec3::new(2, 1, 4), Role::Switch(true)),
            part(0, 4, 0, I64Vec3::new(2, 1, 4), Role::Fiber),
        ];
        let (of, nets) = networks(&parts, |_| true);
        assert!(of[..4].iter().all(|&n| n == of[0]), "{of:?}");
        assert!(nets[of[0]].capacity > 0.0);
        let c = circuit(&parts);
        let mut s = vec![0.0; c.signals];
        for _ in 0..4 {
            s = c.step(&s, &vec![true; c.elements.len()], true, &Input::default());
        }
        assert_eq!(
            s[c.fiber[4].unwrap()],
            0.0,
            "the switch lights only pipes beside it"
        );
    }
}
