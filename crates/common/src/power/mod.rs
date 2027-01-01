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
use crate::circuit::BREAKERS;
use crate::colour;
use crate::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use crate::orientation::{Dir, Orientation};
use crate::plumb::{self, Fixture};
use crate::quick::Map;
use crate::section::SectionBrick;
use crate::shape::{DOORS, PartLook, ShapeId, ShapeRegistry, Signal};
use crate::world::{Brick, World};

mod circuit;
mod flow;
mod gain;
mod keys;
mod net;
#[cfg(test)]
mod tests;

pub use circuit::*;
pub use flow::*;
pub use gain::*;
pub use keys::*;
pub use net::*;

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
    /// A piece of plumbing, turned this way (`plumb.rs`). Pumps take power,
    /// and both they and valves are switched as a tap is.
    Plumb(Fixture, Orientation),
    /// A hose, by where it's plugged in and the way it leaves there.
    Hose([(I64Vec3, Dir); 2]),
}

impl Role {
    /// Whether it carries and draws power.
    pub fn is_power(self) -> bool {
        match self {
            Role::Fiber | Role::Belt(_) | Role::Tap(_) | Role::Hose(_) => false,
            Role::Plumb(f, _) => matches!(f, Fixture::Pump { .. }),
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

/// The other state of a shape that has two: `switch_off` for `switch_on`
/// and back, a door open or shut, a valve too, a pump either way round, and
/// points set straight on or off.
pub fn toggled(reg: &ShapeRegistry, shape: ShapeId) -> Option<ShapeId> {
    let name = &reg.get(shape)?.name;
    match name.as_str() {
        "switch_off" => reg.by_name("switch_on"),
        "switch_on" => reg.by_name("switch_off"),
        name => {
            let [left, right] = crate::rail::POINTS;
            for two in [plumb::PUMPS, plumb::VALVES, BREAKERS, left, right] {
                if let Some(k) = two.iter().position(|n| *n == name) {
                    return reg.by_name(two[1 - k]);
                }
            }
            let k = DOORS.iter().position(|d| *d == name)?;
            reg.by_name(DOORS[1 - k])
        }
    }
}

/// `brick` in its other state, if it has one: held by the same studs, though
/// a door that's open reaches out further.
pub fn flipped(reg: &ShapeRegistry, brick: &Brick) -> Option<Brick> {
    let shape = toggled(reg, brick.kind.shape)?;
    let offset = |id| reg.get(id).map(|s| s.placement_offset(brick.orient));
    let by = offset(brick.kind.shape)? - offset(shape)?;
    let mut other = *brick;
    other.kind.shape = shape;
    other.pos += by.as_i64vec3();
    Some(other)
}

/// The piece that's `brick` in `world`, turned as it is and of its shape or
/// in its other state: a switch may be thrown, or a door opened, since.
pub fn there(reg: &ShapeRegistry, world: &World, brick: &Brick) -> Option<Brick> {
    let at = |b: &Brick| world.get(world.find(reg, b.key())?);
    at(brick).or_else(|| at(&flipped(reg, brick)?))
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
        for (name, f) in plumb::all() {
            if let Some(id) = reg.by_name(name) {
                shapes.insert(id, Role::Plumb(f, Orientation::IDENTITY));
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

    /// Whether bricks of `shape` are solar panels.
    pub fn is_panel(&self, shape: ShapeId) -> bool {
        matches!(self.shapes.get(&shape), Some(Role::Panel(_)))
    }

    /// Whether bricks of `shape` hold something that isn't saved with them:
    /// batteries their charge, tanks their water.
    pub fn holds(&self, shape: ShapeId) -> bool {
        matches!(
            self.shapes.get(&shape),
            Some(Role::Battery(_) | Role::Plumb(Fixture::Tank(_), _))
        )
    }

    /// Which piece of plumbing bricks of `shape` are.
    pub fn fixture(&self, shape: ShapeId) -> Option<Fixture> {
        match self.shapes.get(&shape) {
            Some(Role::Plumb(f, _)) => Some(*f),
            _ => None,
        }
    }

    pub fn of(&self, b: &SectionBrick) -> Option<Role> {
        if let Some(&r) = self.shapes.get(&b.kind.shape) {
            Some(match r {
                Role::Gate(g, d) => Role::Gate(g, b.orient.apply_dir(d)),
                Role::Pass(p, d) => Role::Pass(p, b.orient.apply_dir(d)),
                Role::Optic(o, d) => Role::Optic(o, b.orient.apply_dir(d)),
                Role::Plumb(f, _) => Role::Plumb(f, b.orient),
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
