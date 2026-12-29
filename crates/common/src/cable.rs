//! Cables (§5.4): wires that carry power and light-pipe fibres that carry
//! signals, strung between two connectors. A wire runs between two 2 × 2
//! wire connectors, leaving each from its front; a fibre between two
//! 1 × 1 fibre holders, its tips stuck in their holes. Cables aren't
//! bricks: each is kept by the section its first end is in, and drawn as
//! a smooth tube, a wire hanging slack and a fibre pulled taut.

use glam::{I64Vec3, IVec3, Vec3};

use crate::lattice::{SectionPos, WorldBox};
use crate::orientation::Dir;
use crate::plumb::Fixture;
use crate::shape::{Colour, ConnectorKind, ShapeRegistry};
use crate::world::{Brick, World};

/// Longest a cable may be, in units, end to end.
pub const MAX_LEN: i64 = 640;
/// Shortest, in units.
pub const MIN_LEN: i64 = 10;
/// Most cables a section keeps.
pub const MAX_PER_SECTION: usize = 256;
/// The size of a cell, in units.
pub const CELL: I64Vec3 = crate::power::CELL;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum CableKind {
    /// Carries power, like copper; hangs.
    Wire,
    /// Carries a signal, like a light pipe; taut.
    Fiber,
    /// Carries turning from pulley to pulley (§5.5), round their rims.
    Belt,
    /// Carries nothing: string, tied from any stud to any other.
    Rope,
    /// Carries water between the ports of plumbing (`plumb.rs`).
    Hose,
}

impl CableKind {
    pub fn index(self) -> u8 {
        match self {
            CableKind::Wire => 0,
            CableKind::Fiber => 1,
            CableKind::Belt => 2,
            CableKind::Rope => 3,
            CableKind::Hose => 4,
        }
    }

    pub fn from_index(i: u8) -> Option<Self> {
        match i {
            0 => Some(CableKind::Wire),
            1 => Some(CableKind::Fiber),
            2 => Some(CableKind::Belt),
            3 => Some(CableKind::Rope),
            4 => Some(CableKind::Hose),
            _ => None,
        }
    }

    /// The connector it plugs into.
    pub fn connector(self) -> &'static str {
        match self {
            CableKind::Wire => "wire_connector",
            CableKind::Fiber => "fiber_hub",
            CableKind::Belt => "pulley",
            CableKind::Rope => "stud",
            CableKind::Hose => "water_pipe",
        }
    }

    /// How thick it is, in units.
    pub fn radius(self) -> f32 {
        match self {
            CableKind::Wire => 1.3,
            CableKind::Fiber => 0.8,
            CableKind::Belt => 1.5,
            CableKind::Rope => 1.1,
            CableKind::Hose => 2.2,
        }
    }

    /// How far its middle hangs below the line between its ends, per unit
    /// of length across, plus a little.
    fn slack(self) -> (f32, f32) {
        match self {
            CableKind::Wire => (0.14, 3.0),
            CableKind::Fiber => (0.01, 0.3),
            CableKind::Belt => (0.0, 0.0),
            CableKind::Rope => (0.05, 0.4),
            CableKind::Hose => (0.12, 2.0),
        }
    }

    /// How far it runs straight out of its connector before it bends, at
    /// most, in units.
    fn stiff(self) -> f32 {
        match self {
            CableKind::Wire => 18.0,
            CableKind::Fiber => 40.0,
            CableKind::Hose => 22.0,
            CableKind::Belt | CableKind::Rope => 0.0,
        }
    }
}

/// The middle of any side of a 2 × 2, two plates high; the front first.
const WIRE_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(10, 4, 0), Dir::NegZ),
    (IVec3::new(10, 4, 20), Dir::PosZ),
    (IVec3::new(0, 4, 10), Dir::NegX),
    (IVec3::new(20, 4, 10), Dir::PosX),
];
/// Logic parts (§5.3) take fibres where they'd meet a light pipe: in the
/// middle of a 2 × 2 plate's sides, near the bottom (its front first),
/// and a hub on top too.
const HUB_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(10, 2, 20), Dir::PosZ),
    (IVec3::new(10, 2, 0), Dir::NegZ),
    (IVec3::new(0, 2, 10), Dir::NegX),
    (IVec3::new(20, 2, 10), Dir::PosX),
    (IVec3::new(10, 4, 10), Dir::PosY),
];
/// A key sensor's sides, as a hub's, and the top of its cap.
const KEY_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(10, 2, 20), Dir::PosZ),
    (IVec3::new(10, 2, 0), Dir::NegZ),
    (IVec3::new(0, 2, 10), Dir::NegX),
    (IVec3::new(20, 2, 10), Dir::PosX),
    (IVec3::new(10, 8, 10), Dir::PosY),
];
/// A gate's output at its front, and its inputs at its sides.
const GATE_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(10, 2, 20), Dir::PosZ),
    (IVec3::new(0, 2, 10), Dir::NegX),
    (IVec3::new(20, 2, 10), Dir::PosX),
];
/// A NOT gate's output at its front, and its input at its back.
const NOT_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(10, 2, 20), Dir::PosZ),
    (IVec3::new(10, 2, 0), Dir::NegZ),
];
/// A switch's ends and sides (a 1 × 2 plate).
const SWITCH_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(5, 2, 20), Dir::PosZ),
    (IVec3::new(5, 2, 0), Dir::NegZ),
    (IVec3::new(0, 2, 10), Dir::NegX),
    (IVec3::new(10, 2, 10), Dir::PosX),
];
/// A daylight sensor's sides (a 1 × 1 plate), and a spring's or drain's.
const SENSOR_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(5, 2, 10), Dir::PosZ),
    (IVec3::new(5, 2, 0), Dir::NegZ),
    (IVec3::new(0, 2, 5), Dir::NegX),
    (IVec3::new(10, 2, 5), Dir::PosX),
];
/// A motor's inputs: the marks along either side, forwards (the half
/// nearest its output) first.
const MOTOR_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(20, 10, 12), Dir::PosX),
    (IVec3::new(0, 10, 12), Dir::NegX),
    (IVec3::new(20, 10, 26), Dir::PosX),
    (IVec3::new(0, 10, 26), Dir::NegX),
];

/// A servo's inputs, one on each side.
const SERVO_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(20, 10, 6), Dir::PosX),
    (IVec3::new(0, 10, 6), Dir::NegX),
    (IVec3::new(10, 20, 6), Dir::PosY),
    (IVec3::new(10, 0, 6), Dir::NegY),
];

/// A pulley's middle, on its axis (which is -z, as a gear's), for each
/// size.
const PULLEY_SMALL_EXITS: &[(IVec3, Dir)] = &[(IVec3::new(10, 10, 5), Dir::NegZ)];
const PULLEY_LARGE_EXITS: &[(IVec3, Dir)] = &[(IVec3::new(20, 20, 5), Dir::NegZ)];

/// Where a connector's cables can leave it, as stored: the points and
/// which way each points, and the kind of cable it takes. The first is
/// its front. A belt's end is its pulley's middle, pointing along its
/// axis.
/// A motor's power ports, for a wire straight into it: the middle of
/// its back half, top and bottom.
const MOTOR_POWER: &[(IVec3, Dir)] = &[
    (IVec3::new(10, 20, 30), Dir::PosY),
    (IVec3::new(10, 0, 30), Dir::NegY),
];

/// A jet engine's inputs, on either side near its front and its back, and
/// between them where wires go straight in.
const JET_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(40, 20, 14), Dir::PosX),
    (IVec3::new(0, 20, 14), Dir::NegX),
    (IVec3::new(40, 20, 42), Dir::PosX),
    (IVec3::new(0, 20, 42), Dir::NegX),
];
const JET_POWER: &[(IVec3, Dir)] = &[
    (IVec3::new(40, 20, 28), Dir::PosX),
    (IVec3::new(0, 20, 28), Dir::NegX),
];

/// A pump's and a valve's inputs, on either side, and where a wire goes
/// into a pump, on top.
const PUMP_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(0, 10, 15), Dir::NegX),
    (IVec3::new(10, 10, 15), Dir::PosX),
];
const PUMP_POWER: &[(IVec3, Dir)] = &[(IVec3::new(5, 16, 15), Dir::PosY)];
const VALVE_EXITS: &[(IVec3, Dir)] = &[
    (IVec3::new(0, 6, 5), Dir::NegX),
    (IVec3::new(10, 6, 5), Dir::PosX),
];

/// Every set of exits a shape has, each for a kind of cable: its main
/// one first.
pub(crate) fn exit_sets(name: &str) -> Vec<(&'static [(IVec3, Dir)], CableKind)> {
    let mut sets: Vec<_> = exits_local(name).into_iter().collect();
    if name == "motor" {
        sets.push((MOTOR_POWER, CableKind::Wire));
    }
    if name == "jet_engine" {
        sets.push((JET_POWER, CableKind::Wire));
    }
    match crate::plumb::fixture(name) {
        Some(Fixture::Pump { .. }) => {
            sets.push((PUMP_EXITS, CableKind::Fiber));
            sets.push((PUMP_POWER, CableKind::Wire));
        }
        Some(Fixture::Valve { .. }) => sets.push((VALVE_EXITS, CableKind::Fiber)),
        _ => {}
    }
    if let Some(sockets) = crate::plumb::sockets(name) {
        sets.push((sockets, CableKind::Hose));
    }
    sets
}

fn exits_local(name: &str) -> Option<(&'static [(IVec3, Dir)], CableKind)> {
    match name {
        "wire_connector" => Some((WIRE_EXITS, CableKind::Wire)),
        "fiber_hub" => Some((HUB_EXITS, CableKind::Fiber)),
        "gate_and" | "gate_or" | "gate_xor" => Some((GATE_EXITS, CableKind::Fiber)),
        "gate_not" | "diode" | "inverter" | "attenuator" | "amplifier" => {
            Some((NOT_EXITS, CableKind::Fiber))
        }
        "relay" | "relay_optic" | "relay_changeover" => Some((&HUB_EXITS[..4], CableKind::Fiber)),
        "key_sensor" => Some((KEY_EXITS, CableKind::Fiber)),
        "switch_off" | "switch_on" => Some((SWITCH_EXITS, CableKind::Fiber)),
        "daylight_sensor" | "spring" | "drain" => Some((SENSOR_EXITS, CableKind::Fiber)),
        "motor" => Some((MOTOR_EXITS, CableKind::Fiber)),
        "jet_engine" => Some((JET_EXITS, CableKind::Fiber)),
        "servo" => Some((SERVO_EXITS, CableKind::Fiber)),
        "pulley_small" => Some((PULLEY_SMALL_EXITS, CableKind::Belt)),
        "pulley_large" => Some((PULLEY_LARGE_EXITS, CableKind::Belt)),
        _ => None,
    }
}

/// Where a cable plugged into `brick` can leave it and the way it points
/// there, and which kind of cable it takes; None if it isn't a connector
/// (rope aside, which ties to anything with studs).
pub fn exits(reg: &ShapeRegistry, brick: &Brick) -> Option<(Vec<(I64Vec3, Dir)>, CableKind)> {
    placed_sets(reg, brick)
        .into_iter()
        .find(|s| s.1 != CableKind::Rope)
}

/// Each set of `brick`'s exits, placed, with the kind it takes.
fn placed_sets(reg: &ShapeRegistry, brick: &Brick) -> Vec<(Vec<(I64Vec3, Dir)>, CableKind)> {
    let Some(shape) = reg.get(brick.kind.shape) else {
        return Vec::new();
    };
    let base = brick.pos + shape.placement_offset(brick.orient).as_i64vec3();
    let studs: Vec<(IVec3, Dir)> = shape
        .connectors
        .iter()
        .filter(|c| c.kind == ConnectorKind::Stud)
        .map(|c| (c.pos, c.dir))
        .collect();
    let rope = (!studs.is_empty()).then_some((&studs[..], CableKind::Rope));
    exit_sets(&shape.name)
        .into_iter()
        .chain(rope)
        .map(|(local, kind)| {
            let out = local
                .iter()
                .map(|&(p, d)| {
                    (
                        base + brick.orient.apply(p).as_i64vec3(),
                        brick.orient.apply_dir(d),
                    )
                })
                .collect();
            (out, kind)
        })
        .collect()
}

/// Where a `kind` cable can be plugged into `brick`; None if nowhere (a
/// motor takes fibres at its inputs and wires at its power ports).
pub fn exits_of(
    reg: &ShapeRegistry,
    brick: &Brick,
    kind: CableKind,
) -> Option<Vec<(I64Vec3, Dir)>> {
    placed_sets(reg, brick)
        .into_iter()
        .find(|s| s.1 == kind)
        .map(|s| s.0)
}

/// Every exit of `brick`, whatever cable it takes.
pub fn all_exits(reg: &ShapeRegistry, brick: &Brick) -> Vec<(I64Vec3, Dir)> {
    placed_sets(reg, brick)
        .into_iter()
        .flat_map(|s| s.0)
        .collect()
}

/// The front of `brick`'s [`exits`]: where its cable leaves it if it
/// has only the one.
pub fn exit(reg: &ShapeRegistry, brick: &Brick) -> Option<(I64Vec3, Dir, CableKind)> {
    let (e, kind) = exits(reg, brick)?;
    Some((e[0].0, e[0].1, kind))
}

/// A belt's loop round pulleys of radius `ra` (round `a`) and `rb` (round
/// `b`), both turning about `axis`: `n` points round each rim where it
/// wraps it, joined by its two straight runs, as a closed loop.
pub fn belt_loop(a: Vec3, ra: f32, b: Vec3, rb: f32, axis: Vec3, n: usize) -> Vec<Vec3> {
    let d = b - a;
    let len = d.length();
    if len <= (ra - rb).abs() {
        return Vec::new();
    }
    let u = d / len;
    let v = axis.cross(u);
    // The runs leave each rim where its radius is square to them: at an
    // angle off the line between the middles that the sizes' difference
    // sets.
    let phi = ((ra - rb) / len).clamp(-1.0, 1.0).acos();
    let at = |c: Vec3, r: f32, t: f32| c + (u * t.cos() + v * t.sin()) * r;
    let mut out = Vec::new();
    // Round `a` the far side (from phi to 2π - phi), then round `b` the
    // near side (from -phi to phi).
    for i in 0..=n {
        let t = phi + (std::f32::consts::TAU - 2.0 * phi) * i as f32 / n as f32;
        out.push(at(a, ra, t));
    }
    for i in 0..=n {
        let t = -phi + 2.0 * phi * i as f32 / n as f32;
        out.push(at(b, rb, t));
    }
    out
}

/// Why a cable can't be strung between two connectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    TooFar,
    InTheWay,
}

/// The cable to string from one of the exits `from` to one of `to`: of
/// the pairs in reach, the one whose ends face each other best that
/// doesn't have to go through anything (`top` as for [`Cable::path`]).
pub fn string(
    from: &[(I64Vec3, Dir)],
    to: &[(I64Vec3, Dir)],
    kind: CableKind,
    colour: Colour,
    top: impl Fn(f64, f64, f64, f64) -> Option<f64>,
) -> Result<Cable, Refused> {
    let mut pairs: Vec<(f32, Cable)> = from
        .iter()
        .flat_map(|&a| to.iter().map(move |&b| Cable::new(a, b, kind, colour)))
        .filter(|c| c.valid())
        .map(|c| {
            let ab = (c.b() - c.a()).as_vec3().normalize_or_zero();
            let facing = c.dir_a().vec().as_vec3().dot(ab) - c.dir_b().vec().as_vec3().dot(ab);
            let len = (c.b() - c.a()).as_vec3().length();
            // Facing first; between alike, the shorter.
            (facing * 1000.0 - len, c)
        })
        .collect();
    if pairs.is_empty() {
        return Err(Refused::TooFar);
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    pairs
        .into_iter()
        .map(|(_, c)| c)
        .find(|c| c.path(c.a(), &top).1)
        .ok_or(Refused::InTheWay)
}

fn dir_index(d: Dir) -> u8 {
    Dir::ALL.iter().position(|&x| x == d).unwrap_or(0) as u8
}

/// A cable in the world: where it leaves each connector and which way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub struct Cable {
    pub a: [i64; 3],
    pub b: [i64; 3],
    /// Indices into `Dir::ALL`.
    pub da: u8,
    pub db: u8,
    pub kind: u8,
    pub colour: u16,
}

impl Cable {
    pub fn new(
        (a, da): (I64Vec3, Dir),
        (b, db): (I64Vec3, Dir),
        kind: CableKind,
        colour: Colour,
    ) -> Self {
        Self {
            a: a.to_array(),
            b: b.to_array(),
            da: dir_index(da),
            db: dir_index(db),
            kind: kind.index(),
            colour: colour.0,
        }
    }

    pub fn a(&self) -> I64Vec3 {
        I64Vec3::from_array(self.a)
    }

    pub fn b(&self) -> I64Vec3 {
        I64Vec3::from_array(self.b)
    }

    pub fn dir_a(&self) -> Dir {
        Dir::ALL[self.da as usize % 6]
    }

    pub fn dir_b(&self) -> Dir {
        Dir::ALL[self.db as usize % 6]
    }

    pub fn kind(&self) -> CableKind {
        CableKind::from_index(self.kind).unwrap_or(CableKind::Wire)
    }

    pub fn colour(&self) -> Colour {
        Colour(self.colour)
    }

    /// The section that keeps it: its first end's.
    pub fn section(&self) -> SectionPos {
        SectionPos::containing(self.a())
    }

    /// Whether its ends are somewhere there can be anything.
    pub fn exists(&self) -> bool {
        crate::lattice::exists(self.a()) && crate::lattice::exists(self.b())
    }

    /// Whether it could be strung at all: the kind and directions known,
    /// and neither too short nor too long.
    /// A belt runs between pulleys turning about parallel axes, in the
    /// plane across them.
    pub fn valid(&self) -> bool {
        if !self.exists() || self.colour as usize >= crate::colour::COLOURS.len() {
            return false;
        }
        let len = (self.b() - self.a()).as_dvec3().length();
        let belt_lines_up = || {
            let axis = self.dir_a().vec().abs();
            axis == self.dir_b().vec().abs() && (self.b() - self.a()).dot(axis.as_i64vec3()) == 0
        };
        CableKind::from_index(self.kind).is_some()
            && self.da < 6
            && self.db < 6
            && len >= MIN_LEN as f64
            && len <= MAX_LEN as f64
            && (self.kind() != CableKind::Belt || belt_lines_up())
    }

    /// The same cable strung the other way round counts as the same.
    pub fn same(&self, other: &Cable) -> bool {
        self.kind == other.kind
            && ((self.a == other.a && self.b == other.b)
                || (self.a == other.b && self.b == other.a))
    }

    /// Whether either end is at `p`.
    pub fn ends_at(&self, p: I64Vec3) -> bool {
        self.a() == p || self.b() == p
    }

    /// The cells of the connectors at its ends, just inside where it
    /// leaves them.
    pub fn inner_cells(&self) -> [I64Vec3; 2] {
        let inside = |p: I64Vec3, d: Dir| (p - d.vec().as_i64vec3()).div_euclid(CELL);
        [
            inside(self.a(), self.dir_a()),
            inside(self.b(), self.dir_b()),
        ]
    }

    /// The same cable with its ends moved by `at` and turned by `dir`: set
    /// down with the bricks it's strung between.
    pub fn moved(&self, at: impl Fn(I64Vec3) -> I64Vec3, dir: impl Fn(Dir) -> Dir) -> Cable {
        Cable::new(
            (at(self.a()), dir(self.dir_a())),
            (at(self.b()), dir(self.dir_b())),
            self.kind(),
            Colour(self.colour),
        )
    }

    /// The cells just outside its ends, past the faces it leaves from.
    pub fn outer_cells(&self) -> [I64Vec3; 2] {
        let outside = |p: I64Vec3, d: Dir| (p + d.vec().as_i64vec3()).div_euclid(CELL);
        [
            outside(self.a(), self.dir_a()),
            outside(self.b(), self.dir_b()),
        ]
    }

    /// Points along it, `n + 1` of them from `a` to `b`, relative to
    /// `origin`: it leaves each connector straight, then curves, and
    /// hangs between.
    pub fn curve(&self, origin: I64Vec3, n: usize) -> Vec<Vec3> {
        let kind = self.kind();
        // A rope's tied round the studs, a little up them.
        let up = if kind == CableKind::Rope { 1.2 } else { 0.0 };
        let a = (self.a() - origin).as_vec3() + self.dir_a().vec().as_vec3() * up;
        let b = (self.b() - origin).as_vec3() + self.dir_b().vec().as_vec3() * up;
        let len = a.distance(b);
        let reach = (len * 0.35).min(kind.stiff());
        let (c0, c1) = (
            a + self.dir_a().vec().as_vec3() * reach,
            b + self.dir_b().vec().as_vec3() * reach,
        );
        let across = Vec3::new(b.x - a.x, 0.0, b.z - a.z).length();
        let (per, plus) = kind.slack();
        let sag = across * per + plus;
        (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let u = 1.0 - t;
                let p = a * (u * u * u)
                    + c0 * (3.0 * u * u * t)
                    + c1 * (3.0 * u * t * t)
                    + b * (t * t * t);
                // Hanging, mostly away from the ends.
                let s = 16.0 * t * t * u * u;
                p - Vec3::Y * sag * s
            })
            .collect()
    }

    /// How many pieces to draw it in: short enough that none passes
    /// through a plate unseen.
    pub fn pieces(&self) -> usize {
        let len = (self.b() - self.a()).as_vec3().length();
        ((len / 3.0) as usize).clamp(8, 160)
    }

    /// Where it runs: its [`curve`](Self::curve), `pieces() + 1` points
    /// relative to `origin`, draped over whatever is in the way, resting
    /// on it as a cable lies on the ground. `top(x, z, lo, hi)`: the top
    /// of the highest solid in the world column at `x`, `z` that reaches
    /// into heights `lo..hi`. Also whether it's clear: no cable can be
    /// pulled up above the line between its ends, so where it would have
    /// to be, it can't be strung.
    pub fn path(
        &self,
        origin: I64Vec3,
        top: impl Fn(f64, f64, f64, f64) -> Option<f64>,
    ) -> (Vec<Vec3>, bool) {
        let n = self.pieces();
        let mut pts = self.curve(origin, n);
        // A belt runs taut through the air from rim to rim.
        if self.kind() == CableKind::Belt {
            return (pts, true);
        }
        let r = self.kind().radius() as f64;
        let o = origin.as_dvec3();
        let (a, b) = (pts[0], pts[n]);
        let line = |i: usize| (a.y + (b.y - a.y) * (i as f32 / n as f32)) as f64 + o.y;
        // Whatever is between it and the line its ends make holds it up:
        // it rests on the highest, on its studs.
        let mut ys: Vec<f64> = pts.iter().map(|p| p.y as f64 + o.y).collect();
        let hangs = ys.clone();
        let mut floor = vec![f64::MIN; n + 1];
        for i in 1..n {
            let at = pts[i].as_dvec3() + o;
            if let Some(t) = top(at.x, at.z, at.y - r, line(i).max(at.y) + r) {
                floor[i] = t + r + STUD_LIFT;
                ys[i] = ys[i].max(floor[i]);
            }
        }
        // Bent smoothly over what holds it, never down into it: near
        // anything it rests on, each point eases towards its neighbours.
        let near: Vec<bool> = (0..=n)
            .map(|i| {
                floor[i.saturating_sub(3)..=(i + 3).min(n)]
                    .iter()
                    .any(|&f| f > f64::MIN)
            })
            .collect();
        for _ in 0..12 {
            for i in 1..n {
                if near[i] {
                    let eased = 0.5 * ys[i] + 0.25 * (ys[i - 1] + ys[i + 1]);
                    ys[i] = eased.max(floor[i]);
                }
            }
        }
        let mut clear = true;
        for i in 1..n {
            // Pushed up past both where it would hang and the line between
            // its ends: something's in its way.
            if floor[i] > line(i).max(hangs[i]) + r + STUD_LIFT + 0.5 {
                clear = false;
            }
            pts[i].y = (ys[i] - o.y) as f32;
        }
        (pts, clear)
    }
}

/// A rope tying a construct to the world: a boat to its jetty. `a` is a
/// stud in the world, `b` one of the construct's, where it was as built;
/// they're never further apart than `length` (units), but for how a rope
/// gives.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Mooring {
    pub rope: Cable,
    pub length: f32,
}

/// How far (units) round the stud it's tied to a mooring rope runs before
/// it drops: clear of the bollard and the edge that's on.
const OVER_EDGE: f32 = 6.5;

impl Mooring {
    /// Points along it from `a` to `b` (where its ends are now), hanging as
    /// slack as it is.
    pub fn hangs(&self, a: Vec3, b: Vec3) -> Vec<Vec3> {
        const N: usize = 12;
        // Round the studs, a little up them.
        let (a, b) = (a + Vec3::Y * 1.2, b + Vec3::Y * 1.2);
        let out = (b - a).with_y(0.0).normalize_or_zero() * OVER_EDGE;
        let from = a + out;
        let chord = from.distance(b);
        // A shallow parabola as long as what's left of it: how far its
        // middle hangs follows from that.
        let slack = (self.length - OVER_EDGE - chord).max(0.0);
        let sag = (0.375 * chord * slack).sqrt() + 0.4;
        std::iter::once(a)
            .chain((0..=N).map(|i| {
                let t = i as f32 / N as f32;
                from.lerp(b, t) - Vec3::Y * (4.0 * sag * t * (1.0 - t))
            }))
            .collect()
    }
}

/// How far above what a cable lies on its middle is: its radius, and
/// the studs it rests on.
const STUD_LIFT: f64 = 1.8;

/// The top of the highest solid brick box (not water) in the world
/// column at `x`, `z` that reaches into heights `lo..hi`.
pub fn column_top(
    reg: &ShapeRegistry,
    world: &World,
    x: f64,
    z: f64,
    lo: f64,
    hi: f64,
) -> Option<f64> {
    let (cx, cz) = (x.floor() as i64, z.floor() as i64);
    let mut top: Option<f64> = None;
    world.query(
        reg,
        WorldBox {
            min: I64Vec3::new(cx, lo.floor() as i64, cz),
            max: I64Vec3::new(cx + 1, hi.ceil() as i64 + 1, cz + 1),
        },
        |_, b| {
            if crate::colour::is_water(b.kind.colour) {
                return;
            }
            let Some(shape) = reg.get(b.kind.shape) else {
                return;
            };
            for bx in shape.placed_solid(b.orient) {
                let (min, max) = (
                    (b.pos + bx.min.as_i64vec3()).as_dvec3(),
                    (b.pos + bx.max.as_i64vec3()).as_dvec3(),
                );
                if x >= min.x && x < max.x && z >= min.z && z < max.z && max.y > lo && min.y < hi {
                    top = Some(top.map_or(max.y, |t| t.max(max.y)));
                }
            }
        },
    );
    top
}

/// A cable kept by a section, as stored: its first end section-local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalCable {
    pub a: IVec3,
    pub to_b: IVec3,
    pub da: u8,
    pub db: u8,
    pub kind: CableKind,
    pub colour: Colour,
}

impl LocalCable {
    pub fn world(&self, section: SectionPos) -> Cable {
        let a = section.origin() + self.a.as_i64vec3();
        Cable {
            a: a.to_array(),
            b: (a + self.to_b.as_i64vec3()).to_array(),
            da: self.da,
            db: self.db,
            kind: self.kind.index(),
            colour: self.colour.0,
        }
    }

    pub fn local(c: &Cable) -> Self {
        let section = c.section();
        Self {
            a: (c.a() - section.origin()).as_ivec3(),
            to_b: (c.b() - c.a()).as_ivec3(),
            da: c.da,
            db: c.db,
            kind: c.kind(),
            colour: c.colour(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orientation::Orientation;
    use crate::section::BrickFlags;
    use crate::shape::BrickKind;

    fn connector(reg: &ShapeRegistry, name: &str, pos: [i64; 3], turns: u8) -> Brick {
        Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: Colour(1),
            },
            pos: I64Vec3::from_array(pos),
            orient: Orientation::yaw(turns),
            flags: BrickFlags::default(),
            state: 0,
        }
    }

    /// A connector's cable leaves from its front, wherever it's turned,
    /// and its inner cell is the connector's own.
    #[test]
    fn cables_leave_connectors_from_the_front() {
        let reg = ShapeRegistry::builtin();
        for turns in 0..4 {
            for name in ["wire_connector", "fiber_hub"] {
                let b = connector(&reg, name, [100, 40, 200], turns);
                let (at, dir, _) = exit(&reg, &b).unwrap();
                let shape = reg.get(b.kind.shape).unwrap();
                let bounds = shape.placed_bounds(b.orient).to_world(b.pos);
                let n = dir.vec().as_i64vec3();
                // On the bounds' face, pointing out.
                let inside = at - n;
                assert!(inside.cmpge(bounds.min).all() && inside.cmplt(bounds.max).all());
                let outside = at + n;
                assert!(!(outside.cmpge(bounds.min).all() && outside.cmplt(bounds.max).all()));
                let c = Cable::new(
                    (at, dir),
                    (at + I64Vec3::new(300, 0, 300), dir),
                    CableKind::Wire,
                    Colour(1),
                );
                let cell = c.inner_cells()[0] * CELL;
                assert!(cell.cmpge(bounds.min).all() && cell.cmplt(bounds.max).all());
            }
        }
    }

    /// On the ground, a wire lies on it rather than sagging into it; a
    /// low step it drapes over; a wall taller than its ends stops it.
    #[test]
    fn cables_lie_on_what_is_under_them() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let put = |world: &mut World, name: &str, pos: [i64; 3], turns: u8| {
            let b = connector(&reg, name, pos, turns);
            world.place(&reg, b).unwrap();
            b
        };
        for x in 0..10 {
            put(&mut world, "plate_4x4", [x * 40, 0, 0], 0);
        }
        // Facing each other along x, 30 studs apart.
        let towards = |d: Dir| {
            (0..4)
                .find(|&t| Orientation::yaw(t).apply_dir(Dir::NegZ) == d)
                .unwrap()
        };
        let a = put(
            &mut world,
            "wire_connector",
            [20, 4, 10],
            towards(Dir::PosX),
        );
        let b = put(
            &mut world,
            "wire_connector",
            [340, 4, 10],
            towards(Dir::NegX),
        );
        let (ea, eb) = (exit(&reg, &a).unwrap(), exit(&reg, &b).unwrap());
        let c = Cable::new((ea.0, ea.1), (eb.0, eb.1), CableKind::Wire, Colour(1));
        let top = |x, z, lo, hi| column_top(&reg, &world, x, z, lo, hi);
        let (pts, clear) = c.path(I64Vec3::ZERO, top);
        assert!(clear);
        let r = CableKind::Wire.radius();
        let low = pts.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        // On the plates' studs: their top is 4.
        assert!(low >= 4.0 + r, "{low}");
        assert!(low < 4.0 + r + 2.5, "lying on them: {low}");
        // A low step in the way: draped over.
        let mut stepped = world.clone();
        stepped
            .place(&reg, connector(&reg, "plate_1x4", [180, 4, 10], 0))
            .unwrap();
        let (_, clear) = c.path(I64Vec3::ZERO, |x, z, lo, hi| {
            column_top(&reg, &stepped, x, z, lo, hi)
        });
        assert!(clear);
        // A wall: no way through.
        let mut walled = world.clone();
        walled
            .place(&reg, connector(&reg, "brick_1x4", [180, 4, 10], 0))
            .unwrap();
        let (_, clear) = c.path(I64Vec3::ZERO, |x, z, lo, hi| {
            column_top(&reg, &walled, x, z, lo, hi)
        });
        assert!(!clear);
    }

    /// Two connectors on the ground can be wired whichever way each
    /// faces: the cable leaves by the sides that suit; a wall between
    /// them still stops it.
    #[test]
    fn connectors_wire_up_however_they_face() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        for x in 0..10 {
            for z in 0..4 {
                world
                    .place(
                        &reg,
                        connector(&reg, "plate_4x4", [x * 40, 0, z * 40 - 40], 0),
                    )
                    .unwrap();
            }
        }
        for (name, kind) in [
            ("wire_connector", CableKind::Wire),
            ("fiber_hub", CableKind::Fiber),
        ] {
            for ta in 0..4 {
                for tb in 0..4 {
                    let a = connector(&reg, name, [40, 4, 10], ta);
                    let b = connector(&reg, name, [200, 4, 10], tb);
                    let mut w = world.clone();
                    w.place(&reg, a).unwrap();
                    w.place(&reg, b).unwrap();
                    let (ea, _) = exits(&reg, &a).unwrap();
                    let (eb, _) = exits(&reg, &b).unwrap();
                    let top = |x, z, lo, hi| column_top(&reg, &w, x, z, lo, hi);
                    let c = string(&ea, &eb, kind, Colour(1), top);
                    assert!(c.is_ok(), "{name} turned {ta}, {tb}: {c:?}");
                    let mut walled = w.clone();
                    // Wider than either could swing round, and too tall to
                    // go over from a hub's top.
                    for (z, y) in (-2..3).flat_map(|z| (0..4).map(move |y| (z, y))) {
                        let at = [120, 4 + 12 * y, z * 40 - 10];
                        walled
                            .place(&reg, connector(&reg, "brick_1x4", at, 0))
                            .unwrap();
                    }
                    let top = |x, z, lo, hi| column_top(&reg, &walled, x, z, lo, hi);
                    assert_eq!(
                        string(&ea, &eb, kind, Colour(1), top),
                        Err(Refused::InTheWay),
                        "{name} turned {ta}, {tb}, walled"
                    );
                }
            }
        }
    }

    #[test]
    fn wires_hang_and_fibres_are_taut() {
        let a = I64Vec3::new(5, 100, 5);
        let b = I64Vec3::new(305, 100, 5);
        let low = |k| {
            let c = Cable::new((a, Dir::PosX), (b, Dir::NegX), k, Colour(0));
            assert!(c.valid());
            let pts = c.curve(I64Vec3::ZERO, 20);
            assert_eq!(pts[0], a.as_vec3());
            assert_eq!(pts[20], b.as_vec3());
            pts.iter().map(|p| p.y).fold(f32::MAX, f32::min)
        };
        assert!(low(CableKind::Wire) < 70.0);
        assert!(low(CableKind::Fiber) > 95.0);
        let far = Cable::new(
            (a, Dir::PosX),
            (a + I64Vec3::new(700, 0, 0), Dir::NegX),
            CableKind::Wire,
            Colour(0),
        );
        assert!(!far.valid());
    }
}
