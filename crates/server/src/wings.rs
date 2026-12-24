//! What of a vehicle is wings (§5.5): all that's thin and flat, seen from
//! above.

use std::collections::HashMap;

use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::Brick;

/// The thickest a wing is (units): two plates.
const THIN: i64 = 2 * UNITS_PER_PLATE as i64;

/// How much wing (square metres) `bricks` have: every stud of their outline
/// from above where all they have, top to bottom, is no thicker than that.
/// Its deck counts too where nothing's on it.
pub(crate) fn area(reg: &ShapeRegistry, bricks: &[Brick]) -> f32 {
    let stud = UNITS_PER_STUD as i64;
    let mut columns: HashMap<(i64, i64), (i64, i64)> = HashMap::new();
    for b in bricks {
        let Some(shape) = reg.get(b.kind.shape) else {
            continue;
        };
        let w = shape.placed_bounds(b.orient).to_world(b.pos);
        for z in w.min.z.div_euclid(stud)..=(w.max.z - 1).div_euclid(stud) {
            for x in w.min.x.div_euclid(stud)..=(w.max.x - 1).div_euclid(stud) {
                let c = columns.entry((x, z)).or_insert((w.min.y, w.max.y));
                *c = (c.0.min(w.min.y), c.1.max(w.max.y));
            }
        }
    }
    let thin = columns.values().filter(|(lo, hi)| hi - lo <= THIN).count();
    let side = UNITS_PER_STUD as f64 / crate::physics::UNITS_PER_METRE;
    (thin as f64 * side * side) as f32
}
