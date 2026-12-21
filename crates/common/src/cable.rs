//! Cables (§5.4): wires that carry power and light-pipe fibres that carry
//! signals, strung between two connectors. A wire runs between two 2 × 2
//! wire connectors, leaving each from its front; a fibre between two
//! 1 × 1 fibre holders, its tips stuck in their holes. Cables aren't
//! bricks: each is kept by the section its first end is in, and drawn as
//! a smooth tube, a wire hanging slack and a fibre pulled taut.

use glam::{I64Vec3, IVec3, Vec3};

use crate::lattice::{SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD};
use crate::orientation::Dir;
use crate::section::SectionBrick;
use crate::shape::{Colour, ShapeRegistry};
use crate::world::Brick;

/// Longest a cable may be, in units, end to end.
pub const MAX_LEN: i64 = 640;
/// Shortest, in units.
pub const MIN_LEN: i64 = 10;
/// Most cables a section keeps.
pub const MAX_PER_SECTION: usize = 256;
/// The size of a cell, in units.
pub const CELL: I64Vec3 = I64Vec3::new(
    UNITS_PER_STUD as i64,
    UNITS_PER_PLATE as i64,
    UNITS_PER_STUD as i64,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum CableKind {
    /// Carries power, like copper; hangs.
    Wire,
    /// Carries a signal, like a light pipe; taut.
    Fiber,
}

impl CableKind {
    pub fn index(self) -> u8 {
        match self {
            CableKind::Wire => 0,
            CableKind::Fiber => 1,
        }
    }

    pub fn from_index(i: u8) -> Option<Self> {
        match i {
            0 => Some(CableKind::Wire),
            1 => Some(CableKind::Fiber),
            _ => None,
        }
    }

    /// The connector it plugs into.
    pub fn connector(self) -> &'static str {
        match self {
            CableKind::Wire => "wire_connector",
            CableKind::Fiber => "fiber_holder",
        }
    }

    /// How thick it is, in units.
    pub fn radius(self) -> f32 {
        match self {
            CableKind::Wire => 1.3,
            CableKind::Fiber => 0.8,
        }
    }

    /// How far its middle hangs below the line between its ends, per unit
    /// of length across, plus a little.
    fn slack(self) -> (f32, f32) {
        match self {
            CableKind::Wire => (0.14, 3.0),
            CableKind::Fiber => (0.01, 0.3),
        }
    }

    /// How far it runs straight out of its connector before it bends, at
    /// most, in units.
    fn stiff(self) -> f32 {
        match self {
            CableKind::Wire => 18.0,
            CableKind::Fiber => 40.0,
        }
    }
}

/// Where a connector's cable leaves it, as stored facing -z: the point
/// and the kind of cable.
fn exit_local(name: &str) -> Option<(IVec3, CableKind)> {
    match name {
        // The middle of the front of a 2 × 2, two plates high.
        "wire_connector" => Some((IVec3::new(10, 4, 0), CableKind::Wire)),
        // The mouth of a 1 × 1 brick's hole.
        "fiber_holder" => Some((IVec3::new(5, 6, 0), CableKind::Fiber)),
        _ => None,
    }
}

/// Where a cable plugged into `brick` leaves it, the way it points, and
/// which kind of cable it takes; None if it isn't a connector.
pub fn exit(reg: &ShapeRegistry, brick: &Brick) -> Option<(I64Vec3, Dir, CableKind)> {
    let shape = reg.get(brick.kind.shape)?;
    let (local, kind) = exit_local(&shape.name)?;
    let at =
        brick.pos + (shape.placement_offset(brick.orient) + brick.orient.apply(local)).as_i64vec3();
    Some((at, brick.orient.apply_dir(Dir::NegZ), kind))
}

/// As [`exit`], for a brick in a section at `origin`.
pub fn exit_in(
    reg: &ShapeRegistry,
    origin: I64Vec3,
    b: &SectionBrick,
) -> Option<(I64Vec3, Dir, CableKind)> {
    exit(
        reg,
        &Brick {
            kind: b.kind,
            pos: origin + b.pos.get().as_i64vec3(),
            orient: b.orient,
            flags: b.flags,
        },
    )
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

    /// Whether it could be strung at all: the kind and directions known,
    /// and neither too short nor too long.
    pub fn valid(&self) -> bool {
        let len = (self.b() - self.a()).as_dvec3().length();
        CableKind::from_index(self.kind).is_some()
            && self.da < 6
            && self.db < 6
            && len >= MIN_LEN as f64
            && len <= MAX_LEN as f64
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

    /// Points along it, `n + 1` of them from `a` to `b`, relative to
    /// `origin`: it leaves each connector straight, then curves, and
    /// hangs between.
    pub fn curve(&self, origin: I64Vec3, n: usize) -> Vec<Vec3> {
        let a = (self.a() - origin).as_vec3();
        let b = (self.b() - origin).as_vec3();
        let kind = self.kind();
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

    /// How many pieces to draw it in.
    pub fn pieces(&self) -> usize {
        let len = (self.b() - self.a()).as_vec3().length();
        ((len / 6.0) as usize).clamp(8, 64)
    }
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
        }
    }

    /// A connector's cable leaves from its front, wherever it's turned,
    /// and its inner cell is the connector's own.
    #[test]
    fn cables_leave_connectors_from_the_front() {
        let reg = ShapeRegistry::builtin();
        for turns in 0..4 {
            for name in ["wire_connector", "fiber_holder"] {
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
