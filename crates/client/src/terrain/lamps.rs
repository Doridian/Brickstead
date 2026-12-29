//! What the lamps of a loose construct light about it: a few lights that go
//! with it (`sight/`), each for the lamps near each other that shine the
//! same way. A lamp shines where nothing of the construct is in its way, so
//! headlights do forwards, and one in a closed cabin not at all.

use brickstead_common::lattice::UnitBox;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::World;
use glam::{DVec3, I64Vec3};

/// Lights a construct has at most.
const MOST: usize = 6;
/// Lamps this near each other (units) are one light, to begin with.
const NEAR: f64 = 60.0;
/// How far a lamp's way out is looked along: past the most of any vehicle.
const CLEAR: f64 = 1200.0;

/// Lamps of a construct, as it was built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamps {
    pub at: DVec3,
    /// Which way they shine on the whole; as long as they do so more one way
    /// than others, 1 for all of it.
    pub dir: DVec3,
    /// How many they are.
    pub count: f64,
}

/// The lights of construct `world`, its lamps recoloured as they're lit, but
/// for the lamps at `heads`, which throw beams.
pub fn of(reg: &ShapeRegistry, world: &World, heads: &[I64Vec3]) -> Vec<Lamps> {
    let mut all = Vec::new();
    for (pos, section) in world.sections() {
        for (_, b) in section.iter() {
            let Some(shape) = reg.get(b.kind.shape) else {
                continue;
            };
            if heads.contains(&(pos.origin() + b.pos.get().as_i64vec3())) {
                continue;
            }
            let own = shape.paint.as_ref();
            for (i, s) in shape.placed_solid(b.orient).enumerate() {
                let c = own
                    .filter(|o| i < o.boxes.len())
                    .map(|o| o.as_lit(i, b.kind.colour));
                if crate::light::burns(c.unwrap_or(b.kind.colour)) {
                    let at = pos.origin() + b.pos.get().as_i64vec3();
                    all.extend(one(reg, world, at, s));
                }
            }
        }
    }
    merged(all)
}

/// The lamp filling `s` at `pos`, if it isn't shut in.
fn one(reg: &ShapeRegistry, world: &World, pos: I64Vec3, s: UnitBox) -> Option<Lamps> {
    let half = (s.max - s.min).as_dvec3() / 2.0;
    let middle = pos.as_dvec3() + (s.min + s.max).as_dvec3() / 2.0;
    let (mut out, mut open) = (DVec3::ZERO, 0.0);
    for k in 0..27 {
        let d = glam::IVec3::new(k % 3, k / 3 % 3, k / 9) - 1;
        // Its sides, and the ways between all three.
        if !matches!(d.length_squared(), 1 | 3) {
            continue;
        }
        let d = d.as_dvec3();
        let way = d.normalize();
        // (Just inside: bricks a ray starts in don't stop it.)
        let clear = world.raycast_by(reg, middle + d * (half - 0.05), way, CLEAR, |b| {
            let paint = reg.get(b.kind.shape).and_then(|s| s.paint.as_ref());
            crate::light::stops(paint.map_or(b.kind.colour, |p| p.base()))
        });
        if clear.is_none() {
            out += way;
            open += 1.0;
        }
    }
    if open == 0.0 {
        return None;
    }
    let dir = out / open;
    // From before it, on the side it shines to.
    let at = middle + dir * (half.max_element() + 1.0);
    Some(Lamps {
        at,
        dir,
        count: 1.0,
    })
}

/// Lamps near each other as one, till they're few enough.
fn merged(mut all: Vec<Lamps>) -> Vec<Lamps> {
    let mut near = NEAR;
    loop {
        let mut out: Vec<Lamps> = Vec::new();
        for l in all {
            let with = out.iter_mut().find(|o| {
                // (Those at the front and the back stay apart while they can.)
                let alike = o.dir.distance(l.dir) < 0.6 || near > 1000.0;
                alike && o.at.distance(l.at) < near
            });
            match with {
                Some(o) => {
                    let count = o.count + l.count;
                    o.at = (o.at * o.count + l.at * l.count) / count;
                    o.dir = (o.dir * o.count + l.dir * l.count) / count;
                    o.count = count;
                }
                None => out.push(l),
            }
        }
        if out.len() <= MOST {
            return out;
        }
        all = out;
        near *= 2.0;
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::shape::{BrickKind, Colour};
    use brickstead_common::world::Brick;

    use super::*;

    fn built(bricks: &[([i64; 3], Colour)]) -> Vec<Lamps> {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        for &(at, colour) in bricks {
            let brick = Brick {
                kind: BrickKind {
                    shape: reg.by_name("brick_2x2").unwrap(),
                    colour,
                },
                pos: I64Vec3::from_array(at),
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            };
            world.place(&reg, brick).unwrap();
        }
        of(&reg, &world, &[])
    }

    #[test]
    fn headlights_shine_forwards() {
        let mut bricks = Vec::new();
        for z in 0..4 {
            bricks.push(([0, 0, 20 * z], colour::ROCK));
            bricks.push(([0, 24, 20 * z], colour::ROCK));
            bricks.push(([0, 12, 20 * z], colour::ROCK));
        }
        bricks.push(([20, 12, 0], colour::LAMP));
        bricks.push(([20, 12, 60], colour::LAMP));
        for z in [0, 60] {
            bricks.push(([20, 0, z], colour::ROCK));
            bricks.push(([20, 24, z], colour::ROCK));
        }
        let l = built(&bricks);
        assert_eq!(l.len(), 2, "{l:?}");
        for l in l {
            assert!(l.dir.x > 0.2 && l.dir.y.abs() < 0.1, "{l:?}");
        }
    }

    #[test]
    fn a_lamp_shut_in_lights_nothing_outside() {
        let mut bricks = vec![([20, 12, 20], colour::LAMP)];
        for x in 0..3 {
            for z in 0..3 {
                for y in 0..3 {
                    if (x, y, z) != (1, 1, 1) {
                        bricks.push(([20 * x, 12 * y, 20 * z], colour::ROCK));
                    }
                }
            }
        }
        assert_eq!(built(&bricks), []);
    }

    #[test]
    fn a_ship_hung_with_lamps_has_few_lights() {
        let bricks: Vec<_> = (0..40).map(|x| ([100 * x, 0, 0], colour::LAMP)).collect();
        let l = built(&bricks);
        assert!(!l.is_empty() && l.len() <= MOST);
        assert_eq!(l.iter().map(|l| l.count).sum::<f64>(), 40.0);
    }
}
