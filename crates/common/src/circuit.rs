//! The circuits the backrooms' lamps are on. Which lamps are on which, and
//! where the box is that has its breaker, follows from the seed
//! (`worldgen/src/realms/rooms/breakers.rs`); which are dead is the server's
//! to say, wherever one is.

use glam::{DVec3, IVec3};

use crate::lattice::SectionPos;
use crate::shape::ShapeRegistry;
use crate::world::Brick;

/// The box a circuit's breaker is in, on and off.
pub const BREAKERS: [&str; 2] = ["breaker_on", "breaker_off"];

/// Whether someone whose eye's at `eye` can get at the switches of `b`: a
/// breaker's box, set in a wall, only from its front.
pub fn within_grasp(reg: &ShapeRegistry, b: &Brick, eye: DVec3) -> bool {
    let shape = reg.get(b.kind.shape);
    let Some(box_) = shape.filter(|s| BREAKERS.contains(&s.name.as_str())) else {
        return true;
    };
    let bounds = box_.placed_bounds(b.orient);
    let middle = b.pos.as_dvec3() + (bounds.min + bounds.max).as_dvec3() / 2.0;
    (eye - middle).dot(b.orient.apply(IVec3::Z).as_dvec3()) > 0.0
}

/// How many sections wide the part of a floor is that its circuits are in.
pub const PLOT: i32 = 4;

/// Some lamps on a floor of the backrooms.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, bitcode::Encode, bitcode::Decode,
)]
pub struct Circuit {
    /// The section its storey is, how many-eth floor of that from the top.
    pub storey: i32,
    pub floor: u8,
    /// Which plot of the floor, and which part of that.
    pub plot: [i32; 2],
    pub part: u8,
}

impl Circuit {
    /// Whether any of it may be in section `pos`.
    pub fn may_reach(&self, pos: SectionPos) -> bool {
        let within =
            |v: i32, plot: i32| (0..=PLOT as i64).contains(&(v as i64 - plot as i64 * PLOT as i64));
        pos.0.y == self.storey && within(pos.0.x, self.plot[0]) && within(pos.0.z, self.plot[1])
    }

    /// The sections it may be in: those of its plot, and the next ones, which
    /// its last rooms reach into.
    pub fn sections(&self) -> impl Iterator<Item = SectionPos> {
        let (y, [px, pz]) = (self.storey, self.plot);
        let first = [px, pz].map(|p| p.saturating_mul(PLOT));
        const WIDE: i32 = PLOT + 1;
        (0..WIDE * WIDE).map(move |k| {
            let x = first[0].saturating_add(k % WIDE);
            let z = first[1].saturating_add(k / WIDE);
            SectionPos(IVec3::new(x, y, z))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orientation::Orientation;
    use crate::section::BrickFlags;
    use crate::shape::{BrickKind, Colour};
    use glam::I64Vec3;

    #[test]
    fn a_box_in_a_wall_is_only_used_from_its_front() {
        let reg = ShapeRegistry::builtin();
        for turn in 0..4 {
            let one = |name: &str| Brick {
                kind: BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour: Colour(0),
                },
                pos: I64Vec3::new(100, 0, 100),
                orient: Orientation::yaw(turn),
                flags: BrickFlags::default(),
                state: 0,
            };
            let out = Orientation::yaw(turn).apply(IVec3::Z).as_dvec3() * 40.0;
            let at = DVec3::new(105.0, 12.0, 105.0);
            for name in BREAKERS {
                assert!(within_grasp(&reg, &one(name), at + out));
                assert!(!within_grasp(&reg, &one(name), at - out));
            }
            assert!(within_grasp(&reg, &one("switch_on"), at - out));
        }
    }
}
