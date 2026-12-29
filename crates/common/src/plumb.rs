//! Plumbing: pipes, hoses, tanks, pumps, valves and mouths, and how they
//! join. A piece has ports, points on its sides; two pieces whose ports
//! meet face to face are joined, and a hose joins the two ports it's
//! plugged into. All that's joined without a pump or a shut valve between
//! is one *line*: what's in it is in its tanks alone, as pipes and hoses
//! hold nothing. The server moves the water (`plumbing.rs` there).
//!
//! Amounts are in steps of water over a stud column (`water::Q` a unit),
//! as in the world's own water: `water::CELL` of them fill a stud, a plate
//! high.

use std::collections::HashMap;

use glam::{I64Vec3, IVec3};

use crate::lattice::{UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use crate::orientation::{Dir, Orientation};
use crate::power::{Part, Role};
use crate::quick::Map;
use crate::shape::PartLook;
use crate::threads::OnceLock;
use crate::water::Q;

const S: i32 = UNITS_PER_STUD;
const P: i32 = UNITS_PER_PLATE;
const B: i32 = UNITS_PER_BRICK;

/// What a pump moves in a tick, running flat out (steps): fifteen studs a
/// plate deep in a second.
pub const RATE: i64 = 32;
/// Power it draws then, in watts.
pub const PUMP_LOAD: f32 = 2.0;
/// Most pipes, hoses and tanks in a line. A longer one doesn't work, and its pumps
/// say so.
pub const MAX_LINE: usize = 1000;
/// How high a pipe's middle is over its foot.
pub const MIDDLE: i32 = P;
/// The steps a tank's level is told in ([`tank_look`]).
pub const LEVELS: u32 = 240;
/// A tank's metal foot and lid; its water is between.
pub const FOOT: i32 = 2 * P;
pub const LID: i32 = P;

/// A piece of plumbing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fixture {
    /// This many studs long, along z.
    Pipe(u8),
    /// This many studs square.
    Tank(u8),
    /// Pumps from its back (-z) to its front, or the other way.
    Pump {
        back: bool,
    },
    Valve {
        open: bool,
    },
    /// Where a line opens into the world: at its front, or underneath.
    Mouth {
        down: bool,
    },
}

const NAMES: [(&str, Fixture); 12] = [
    ("water_pipe_1x1", Fixture::Pipe(1)),
    ("water_pipe_1x2", Fixture::Pipe(2)),
    ("water_pipe_1x4", Fixture::Pipe(4)),
    ("water_mouth", Fixture::Mouth { down: false }),
    ("water_mouth_down", Fixture::Mouth { down: true }),
    ("water_pump", Fixture::Pump { back: false }),
    ("water_pump_back", Fixture::Pump { back: true }),
    ("water_valve_open", Fixture::Valve { open: true }),
    ("water_valve_shut", Fixture::Valve { open: false }),
    ("water_tank_2x2", Fixture::Tank(2)),
    ("water_tank_4x4", Fixture::Tank(4)),
    ("water_tank_6x6", Fixture::Tank(6)),
];

/// Every piece, by its shape's name.
pub fn all() -> impl Iterator<Item = (&'static str, Fixture)> {
    NAMES.into_iter()
}

/// The two states of a pump, and of a valve.
pub const PUMPS: [&str; 2] = ["water_pump", "water_pump_back"];
pub const VALVES: [&str; 2] = ["water_valve_open", "water_valve_shut"];

pub fn fixture(name: &str) -> Option<Fixture> {
    NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// A point where a piece can be joined, on its surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    pub at: IVec3,
    pub dir: Dir,
    /// The arm that shows it's joined there (`Cue::Joint`), if there is one.
    pub arm: Option<u8>,
}

impl Fixture {
    /// How big it is, as stored.
    pub fn size(self) -> IVec3 {
        let v = IVec3::new;
        match self {
            Fixture::Pipe(n) => v(S, 2 * P, n as i32 * S),
            Fixture::Mouth { .. } => v(S, 2 * P, S),
            Fixture::Pump { .. } => v(S, 4 * P, 3 * S),
            Fixture::Valve { .. } => v(S, 4 * P, S),
            Fixture::Tank(n) => {
                let h = match n {
                    2 => 4 * B,
                    4 => 6 * B,
                    _ => 8 * B,
                };
                v(n as i32 * S, h, n as i32 * S)
            }
        }
    }

    /// How high the water in a full tank stands over its foot, in units.
    pub fn depth(self) -> i64 {
        (self.size().y - FOOT - LID) as i64
    }

    /// The most a tank holds; 0 for anything else.
    pub fn holds(self) -> i64 {
        match self {
            Fixture::Tank(n) => (n as i64).pow(2) * self.depth() * Q,
            _ => 0,
        }
    }

    /// Its ports, as stored. A pump's or valve's back comes first, then its
    /// front.
    pub fn ports(self) -> Vec<Port> {
        let mut out = Vec::new();
        let mut put = |x: i32, y: i32, z: i32, dir: Dir, arm: Option<u8>| {
            out.push(Port {
                at: IVec3::new(x, y, z),
                dir,
                arm,
            })
        };
        let (mid, m) = (S / 2, MIDDLE);
        let long = self.size().z;
        match self {
            Fixture::Pump { .. } | Fixture::Valve { .. } => {
                put(mid, m, 0, Dir::NegZ, None);
                put(mid, m, long, Dir::PosZ, None);
            }
            Fixture::Pipe(n) => {
                put(mid, m, long, Dir::PosZ, Some(8));
                put(mid, m, 0, Dir::NegZ, Some(9));
                for k in 0..n as i32 {
                    let z = k * S + mid;
                    put(S, m, z, Dir::PosX, Some(2 * k as u8));
                    put(0, m, z, Dir::NegX, Some(2 * k as u8 + 1));
                    put(mid, 2 * P, z, Dir::PosY, None);
                    put(mid, 0, z, Dir::NegY, None);
                }
            }
            Fixture::Mouth { down } => {
                put(mid, m, 0, Dir::NegZ, Some(9));
                put(S, m, mid, Dir::PosX, Some(0));
                put(0, m, mid, Dir::NegX, Some(1));
                put(mid, 2 * P, mid, Dir::PosY, None);
                if down {
                    put(mid, m, S, Dir::PosZ, Some(8));
                } else {
                    put(mid, 0, mid, Dir::NegY, None);
                }
            }
            Fixture::Tank(n) => {
                for k in 0..n as i32 {
                    let a = k * S + mid;
                    put(a, m, long, Dir::PosZ, None);
                    put(a, m, 0, Dir::NegZ, None);
                    put(long, m, a, Dir::PosX, None);
                    put(0, m, a, Dir::NegX, None);
                    for j in 0..n as i32 {
                        let b = j * S + mid;
                        put(a, self.size().y, b, Dir::PosY, None);
                        put(a, 0, b, Dir::NegY, None);
                    }
                }
            }
        }
        out
    }

    /// Where it opens into the world whether or not it's joined to anything.
    fn mouth(self) -> Option<(IVec3, Dir)> {
        match self {
            Fixture::Mouth { down: false } => Some((IVec3::new(S / 2, MIDDLE, S), Dir::PosZ)),
            Fixture::Mouth { down: true } => Some((IVec3::new(S / 2, 0, S / 2), Dir::NegY)),
            _ => None,
        }
    }
}

/// Where hoses plug into the shape called `name`: its ports, but for those
/// underneath.
pub fn sockets(name: &str) -> Option<&'static [(IVec3, Dir)]> {
    static ALL: OnceLock<HashMap<&'static str, Vec<(IVec3, Dir)>>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let of = |f: Fixture| {
            let ports = f.ports().into_iter();
            ports
                .filter(|p| p.dir != Dir::NegY)
                .map(|p| (p.at, p.dir))
                .collect()
        };
        NAMES.iter().map(|&(name, f)| (name, of(f))).collect()
    });
    all.get(name).map(|v| v.as_slice())
}

/// How a tank that holds `amount` of the `holds` it can looks: its level, in
/// [`LEVELS`], a whole unit at a time so it isn't drawn anew for less.
pub fn tank_look(tank: Fixture, amount: i64) -> PartLook {
    let (depth, holds) = (tank.depth(), tank.holds().max(1));
    if amount <= 0 {
        return PartLook::default();
    }
    let units = ((amount * depth + holds / 2) / holds).clamp(1, depth);
    PartLook((units * LEVELS as i64 / depth).max(1) as u32)
}

/// The water box of a tank `b` (as placed), as it looks at `level`: up from
/// what's its bottom now, however it's turned.
pub fn filled(b: UnitBox, level: u32) -> Option<UnitBox> {
    let depth = b.max.y - b.min.y;
    let level = level.min(LEVELS) as i32;
    let up = (level * depth + LEVELS as i32 / 2) / LEVELS as i32;
    (level > 0).then(|| UnitBox::new(b.min, b.max.with_y(b.min.y + up.max(1))))
}

/// What a pump's up to, for whoever looks at it: in its look
/// ([`PartLook`]), over the bits that all looks have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Says {
    #[default]
    Nothing,
    Pumping,
    NoPower,
    Off,
    /// Nothing's joined to the side it pumps from, or to, and it isn't open.
    NoSource,
    NoSink,
    /// What it pumps from is empty, or what it pumps to full.
    Dry,
    Full,
    /// There's lava or aether at the end of its line.
    Hot,
    TooLong,
    /// Both its sides are one line.
    Round,
    /// Nobody's near enough for the water it's at to be there.
    Far,
    /// It's looking at how big a pool it's at.
    Looking,
    /// It's on something that moves.
    Aboard,
}

impl Says {
    const ALL: [Says; 14] = [
        Says::Nothing,
        Says::Pumping,
        Says::NoPower,
        Says::Off,
        Says::NoSource,
        Says::NoSink,
        Says::Dry,
        Says::Full,
        Says::Hot,
        Says::TooLong,
        Says::Round,
        Says::Far,
        Says::Looking,
        Says::Aboard,
    ];
    const SHIFT: u32 = 24;

    pub fn on(self, look: PartLook) -> PartLook {
        PartLook(look.0 & !(15 << Self::SHIFT) | (self as u32) << Self::SHIFT)
    }

    pub fn of(look: PartLook) -> Self {
        let k = (look.0 >> Self::SHIFT & 15) as usize;
        Self::ALL.get(k).copied().unwrap_or_default()
    }

    /// In words, for players.
    pub fn text(self) -> &'static str {
        match self {
            Says::Nothing => "",
            Says::Pumping => "pumping",
            Says::NoPower => "no power: join it to a battery or solar panel with copper or a wire",
            Says::Off => "switched off",
            Says::NoSource => "nothing to pump from: join a pipe or tank to its back",
            Says::NoSink => "nowhere to pump to: join a pipe or tank to its front",
            Says::Dry => "nothing left to pump",
            Says::Full => "full",
            Says::Hot => "it pumps water only: that would melt it",
            Says::TooLong => "too much pipe: a line can have 1000 pieces",
            Says::Round => "its pipe goes round to itself",
            Says::Far => "waiting for somebody to come near",
            Says::Looking => "finding how big the pool is",
            Says::Aboard => "pumps only work on what stands still",
        }
    }
}

/// Where a line opens into the world: at a mouth, or at a port of a pump or
/// valve that nothing's joined to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Opening {
    pub at: I64Vec3,
    pub dir: Dir,
}

impl Opening {
    /// The cells of water (stud column x, plate layer, stud column z) it
    /// opens on, the lowest first.
    pub fn cells(&self) -> Vec<(i64, i64, i64)> {
        let (stud, plate) = (S as i64, P as i64);
        // (Just outside it.)
        let p = self.at + self.dir.vec().as_i64vec3().min(I64Vec3::ZERO);
        let (x, z) = (p.x.div_euclid(stud), p.z.div_euclid(stud));
        let mut out = vec![(x, p.y.div_euclid(plate), z)];
        if self.dir.vec().y == 0 {
            let low = (p.y - 1).div_euclid(plate);
            if low != out[0].1 {
                out.insert(0, (x, low, z));
            }
        }
        out
    }
}

/// A line: what's joined without a pump or shut valve between.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// Its tanks (by brick position), and which each is.
    pub tanks: Vec<(I64Vec3, Fixture)>,
    pub openings: Vec<Opening>,
    /// How many pipes and hoses there are in it.
    pub pipes: usize,
}

impl Line {
    pub fn is_open(&self) -> bool {
        !self.tanks.is_empty() || !self.openings.is_empty()
    }

    pub fn too_long(&self) -> bool {
        self.pipes + self.tanks.len() > MAX_LINE
    }
}

/// A pump among some parts: its part, and the lines at its back and front.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pump {
    pub part: usize,
    pub lines: [usize; 2],
    pub back: bool,
}

/// The plumbing among some parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plumbing {
    pub lines: Vec<Line>,
    pub pumps: Vec<Pump>,
    /// The arms each part shows, one bit each.
    pub arms: Vec<(usize, u32)>,
}

/// Work out the plumbing among `parts`, the valves `open` says are.
pub fn plumbing(parts: &[Part], open: impl Fn(usize) -> bool) -> Plumbing {
    // A pump and a valve have two ends, all else one.
    let own = |i: usize, port: usize| 2 * i + port;
    let mut parent: Vec<usize> = (0..2 * parts.len()).collect();
    let mut ports: Map<(I64Vec3, u8), (usize, usize, Option<u8>)> = Map::default();
    let placed = |i: usize| -> Option<(Fixture, Vec<Port>, I64Vec3, Orientation)> {
        let Role::Plumb(f, orient) = parts[i].role else {
            return None;
        };
        let offset = -orient.apply_box(UnitBox::new(IVec3::ZERO, f.size())).min;
        Some((f, f.ports(), parts[i].pos + offset.as_i64vec3(), orient))
    };
    let two_ended = |f: Fixture| matches!(f, Fixture::Pump { .. } | Fixture::Valve { .. });
    for i in 0..parts.len() {
        let Some((f, list, base, orient)) = placed(i) else {
            continue;
        };
        for (k, p) in list.iter().enumerate() {
            let end = own(i, if two_ended(f) { k } else { 0 });
            let at = base + orient.apply(p.at).as_i64vec3();
            let dir = orient.apply_dir(p.dir);
            ports.insert((at, dir as u8), (i, end, p.arm));
        }
        if matches!(f, Fixture::Valve { .. }) && open(i) {
            join(&mut parent, own(i, 0), own(i, 1));
        }
    }
    let mut arms: Map<usize, u32> = Map::default();
    let mut joined: std::collections::HashSet<(I64Vec3, u8)> = Default::default();
    let mut meet = |port: (I64Vec3, u8), with: usize, parent: &mut Vec<usize>| {
        let Some(&(i, end, arm)) = ports.get(&port) else {
            return;
        };
        joined.insert(port);
        join(parent, end, with);
        if let Some(a) = arm {
            *arms.entry(i).or_default() |= 1 << a;
        }
    };
    for (&(at, dir), &(_, end, _)) in &ports {
        let facing = Dir::from_vec(-Dir::ALL[dir as usize].vec()).expect("a direction");
        if ports.contains_key(&(at, facing as u8)) {
            meet((at, facing as u8), end, &mut parent);
        }
    }
    for (i, p) in parts.iter().enumerate() {
        if let Role::Hose(ends) = p.role {
            for (at, dir) in ends {
                meet((at, dir as u8), own(i, 0), &mut parent);
            }
        }
    }
    let mut out = Plumbing::default();
    let mut index: Map<usize, usize> = Map::default();
    let mut line = |end: usize, parent: &mut Vec<usize>, lines: &mut Vec<Line>| {
        *index.entry(find(parent, end)).or_insert_with(|| {
            lines.push(Line::default());
            lines.len() - 1
        })
    };
    for (i, p) in parts.iter().enumerate() {
        if let Role::Hose(_) = p.role {
            let l = line(own(i, 0), &mut parent, &mut out.lines);
            out.lines[l].pipes += 1;
        }
        let Some((f, list, base, orient)) = placed(i) else {
            continue;
        };
        let first = line(own(i, 0), &mut parent, &mut out.lines);
        match f {
            Fixture::Pipe(_) | Fixture::Mouth { .. } => out.lines[first].pipes += 1,
            Fixture::Tank(_) => out.lines[first].tanks.push((p.pos, f)),
            Fixture::Pump { .. } | Fixture::Valve { .. } => {
                let second = line(own(i, 1), &mut parent, &mut out.lines);
                for (port, l) in list.iter().zip([first, second]) {
                    let at = base + orient.apply(port.at).as_i64vec3();
                    let dir = orient.apply_dir(port.dir);
                    if !joined.contains(&(at, dir as u8)) {
                        out.lines[l].openings.push(Opening { at, dir });
                    }
                }
                if let Fixture::Pump { back } = f {
                    out.pumps.push(Pump {
                        part: i,
                        lines: [first, second],
                        back,
                    });
                }
            }
        }
        if let Some((at, dir)) = f.mouth() {
            out.lines[first].openings.push(Opening {
                at: base + orient.apply(at).as_i64vec3(),
                dir: orient.apply_dir(dir),
            });
        }
    }
    out.arms = arms.into_iter().collect();
    out.arms.sort_unstable();
    out
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn join(parent: &mut [usize], a: usize, b: usize) {
    let (a, b) = (find(parent, a), find(parent, b));
    parent[a] = b;
}

#[cfg(test)]
mod tests;
