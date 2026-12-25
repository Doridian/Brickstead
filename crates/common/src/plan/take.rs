//! Taking a plan from the world: all in a box. (What's joined to one brick
//! is [`Craft::joined_upto`](crate::craft::Craft::joined_upto).)

use glam::I64Vec3;

use super::{MAX_BRICKS, MAX_SIZE};
use crate::cable::Cable;
use crate::craft::cables_between;
use crate::lattice::WorldBox;
use crate::section::BrickFlags;
use crate::shape::{BrickShape, ShapeRegistry};
use crate::world::{Brick, World};

/// What a box has in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    /// No more than a plan may have, though there may be more.
    pub bricks: Vec<Brick>,
    pub cables: Vec<Cable>,
    /// How many there are.
    pub count: usize,
    /// How many are partly in it: those aren't taken.
    pub across: usize,
    /// How many of the land's own are in it that weren't asked for.
    pub land: usize,
}

impl Taken {
    pub fn too_many(&self) -> bool {
        self.count > MAX_BRICKS
    }
}

/// Whether it's the land's own: the ground, or what grows wild on it. (Grass
/// and flowers aren't marked as the ground is, so planted ones count, too.)
fn wild(shape: &BrickShape, brick: &Brick) -> bool {
    brick.flags.contains(BrickFlags::NATURAL) || shape.is_soft()
}

/// All that's wholly in `b`, the land's own bricks too if `land`.
pub fn boxed(reg: &ShapeRegistry, world: &World, b: WorldBox, land: bool) -> Taken {
    let mut out = Taken::default();
    world.query(reg, b, |_, brick| {
        let Some(shape) = reg.get(brick.kind.shape) else {
            return;
        };
        let natural = wild(shape, &brick);
        let at = shape.placed_bounds(brick.orient).to_world(brick.pos);
        if !at.min.cmpge(b.min).all() || !at.max.cmple(b.max).all() {
            // (The ground always goes on.)
            out.across += !natural as usize;
        } else if natural && !land {
            out.land += 1;
        } else {
            out.count += 1;
            if out.count <= MAX_BRICKS {
                out.bricks.push(brick);
            }
        }
    });
    if !out.too_many() {
        out.cables = cables_between(reg, world, &out.bricks);
    }
    out
}

/// `b` just big enough for all that's built and in it, even if only partly,
/// all that stands on that and what it stands on: it grows till nothing sticks out, or till it's
/// as big as a plan may be. (Not to what's beside it: a road would take the
/// whole town along.) None if there's nothing in it.
pub fn fitted(reg: &ShapeRegistry, world: &World, mut b: WorldBox) -> Option<WorldBox> {
    loop {
        let mut round: Option<WorldBox> = None;
        let mut count = 0;
        let touched = WorldBox {
            min: b.min - I64Vec3::Y,
            max: b.max + I64Vec3::Y,
        };
        world.query(reg, touched, |_, brick| {
            let Some(shape) = reg.get(brick.kind.shape) else {
                return;
            };
            if wild(shape, &brick) {
                return;
            }
            count += 1;
            let at = shape.placed_bounds(brick.orient).to_world(brick.pos);
            round = Some(round.map_or(at, |r| WorldBox {
                min: r.min.min(at.min),
                max: r.max.max(at.max),
            }));
        });
        let round = round?;
        let size = round.max - round.min;
        if round.min.cmpge(b.min).all() && round.max.cmple(b.max).all() {
            return Some(round);
        }
        if count > MAX_BRICKS || size.max_element() > MAX_SIZE {
            return Some(b);
        }
        b = WorldBox {
            min: round.min.min(b.min),
            max: round.max.max(b.max),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{GREEN, RED};
    use crate::craft::ready::piece;
    use crate::orientation::Orientation;

    #[test]
    fn a_box_takes_what_is_wholly_in_it_and_the_land_if_asked() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let up = Orientation::IDENTITY;
        let mut put = |name: &str, colour, at: [i64; 3], flags| {
            let b = piece(&reg, name, colour, up, I64Vec3::from_array(at));
            world.place(&reg, Brick { flags, ..b }).unwrap();
        };
        put("plate_8x8", GREEN, [0, -4, 0], BrickFlags::NATURAL);
        put("brick_2x4", RED, [0, 0, 0], BrickFlags::default());
        put("brick_2x4", RED, [0, 12, 0], BrickFlags::default());
        put("brick_2x4", RED, [20, 0, 20], BrickFlags::default());
        let b = WorldBox {
            min: I64Vec3::new(0, -4, 0),
            max: I64Vec3::new(80, 24, 40),
        };
        let some = boxed(&reg, &world, b, false);
        assert_eq!((some.bricks.len(), some.count), (2, 2));
        assert_eq!((some.across, some.land), (1, 0));
        let all = WorldBox {
            max: I64Vec3::new(80, 24, 80),
            ..b
        };
        let without = boxed(&reg, &world, all, false);
        assert_eq!((without.count, without.across, without.land), (3, 0, 1));
        assert_eq!(boxed(&reg, &world, all, true).count, 4);
    }

    #[test]
    fn a_box_grows_till_nothing_sticks_out_and_leaves_no_room() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let up = Orientation::IDENTITY;
        let mut put = |name: &str, at: [i64; 3], flags| {
            let b = piece(&reg, name, RED, up, I64Vec3::from_array(at));
            world.place(&reg, Brick { flags, ..b }).unwrap();
        };
        put("plate_8x8", [0, -4, 0], BrickFlags::NATURAL);
        // Each sticks out of a box round the last.
        let step = reg.get(reg.by_name("brick_2x4").unwrap()).unwrap();
        let long = step.placed_bounds(up).size();
        for k in 0..4 {
            put("brick_2x4", [10 * k, 12 * k, 0], BrickFlags::default());
        }
        let b = |min: [i64; 3], max: [i64; 3]| WorldBox {
            min: I64Vec3::from_array(min),
            max: I64Vec3::from_array(max),
        };
        let all = fitted(&reg, &world, b([0, -4, 0], [10, 4, 10])).unwrap();
        let [x, y, z] = long.as_i64vec3().to_array();
        assert_eq!(all, b([0, 0, 0], [30 + x, 36 + y, z]));
        assert_eq!(fitted(&reg, &world, all), Some(all));
        let top = b([30, 37, 0], [31, 38, 1]);
        assert_eq!(fitted(&reg, &world, top), Some(all));
        assert_eq!(fitted(&reg, &world, b([0, 90, 0], [80, 99, 80])), None);
    }
}
