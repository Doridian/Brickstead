//! Which way water runs that has run somewhere: a river let into a cave, a
//! spill, what a spring gives. The server only says how high it stands
//! (`flow.rs` there), so it's by how its surface slopes. (The land's own
//! rivers know their current: `rivers.rs` in worldgen.)

use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::water::{Fluid, Q};
use brickstead_common::world::World;
use glam::DVec3;

/// Which way it runs and how fast (x and z, units a second), and how much
/// foam there is on it, 0 to 1.
pub type Run = [f32; 3];

/// How far (units) over and under the eye water is looked for.
const NEAR: i64 = 500;
/// How many columns to each side its slope is taken over.
const REACH: i64 = 4;
/// How far (units) up or down to the next column it's the same water, and
/// how far down it falls over an edge.
const STEP: i64 = 14;
const DROP: i64 = 160;
/// Slopes (units a unit) up to this are none: a pool at rest isn't quite
/// level, and what's drawn is held to three quarters of a unit
/// (`water::steady`).
const LEVEL: f64 = 0.012;
/// Units a second at a slope of one, going with its root, and at most.
const SPEED: f64 = 180.0;
const FASTEST: f64 = 120.0;

/// The top of the water in column (x, z) that's nearest to `y` (units), from
/// `down` under it to `up` over it, in units, and whether it's loose.
fn top(world: &World, (x, z): (i64, i64), y: f64, down: i64, up: i64) -> Option<(f64, bool)> {
    let y0 = y.floor() as i64;
    (world
        .fluid_spans(x, z, (y0 - down) * Q, (y0 + up) * Q)
        .iter())
    .filter(|s| s.3 == Fluid::Water)
    .map(|s| (s.1 as f64 / Q as f64, !s.2))
    .min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs()))
}

/// How the loose water nearest over or under `at` runs, if there's any.
pub fn run(world: &World, at: DVec3) -> Option<Run> {
    let stud = UNITS_PER_STUD as f64;
    let (cx, cz) = ((at.x / stud).floor() as i64, (at.z / stud).floor() as i64);
    let (here, true) = top(world, (cx, cz), at.y, NEAR, NEAR)? else {
        return None;
    };
    // How high it stands as far as it goes that way, and how far that is.
    let end = |dx: i64, dz: i64| {
        let mut last = (here, 0.0);
        for k in 1..=REACH {
            let c = (cx + dx * k, cz + dz * k);
            if let Some((h, _)) = top(world, c, last.0, STEP, STEP) {
                last = (h, k as f64 * stud);
            } else {
                if top(world, c, last.0, DROP, 0).is_some() {
                    // Over an edge.
                    last = (last.0 - STEP as f64, k as f64 * stud);
                }
                break;
            }
        }
        last
    };
    let slope = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0) / (a.1 + b.1).max(stud);
    let down = glam::DVec2::new(slope(end(-1, 0), end(1, 0)), slope(end(0, -1), end(0, 1)));
    let steep = down.length();
    if steep <= LEVEL {
        return Some([0.0; 3]);
    }
    let v = down / steep * (SPEED * (steep - LEVEL).sqrt()).min(FASTEST);
    let foam = ((steep - 0.3) / 0.6).clamp(0.0, 1.0);
    Some([v.x as f32, v.y as f32, foam as f32])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Water in a channel along x, its top at `top(x)`, loose or the land's.
    fn channel(top: impl Fn(i64) -> i64, natural: bool) -> World {
        let mut world = World::new();
        for x in 0..20 {
            for z in 0..4 {
                let t = top(x);
                world.set_water(x, z, 0, 400 * Q, &[((t - 6) * Q, t * Q, natural)]);
            }
        }
        world
    }

    #[test]
    fn water_runs_down_its_slope_and_a_pool_is_still() {
        let at = DVec3::new(105.0, 120.0, 25.0);
        let [x, z, _] = run(&channel(|x| 100 - x, false), at).unwrap();
        assert!(x > 30.0 && z.abs() < 1.0, "down along x: {x} {z}");
        let [steeper, ..] = run(&channel(|x| 140 - 4 * x, false), at).unwrap();
        assert!(steeper > x + 20.0, "faster where it's steeper: {steeper}");
        assert_eq!(run(&channel(|_| 100, false), at), Some([0.0; 3]));
    }

    #[test]
    fn water_runs_towards_the_edge_it_falls_over() {
        let world = channel(|x| if x < 13 { 100 } else { 20 }, false);
        let [x, ..] = run(&world, DVec3::new(115.0, 120.0, 25.0)).unwrap();
        assert!(x > 30.0, "{x}");
    }

    #[test]
    fn the_lands_own_water_and_dry_land_have_no_runoff() {
        let at = DVec3::new(105.0, 120.0, 25.0);
        assert_eq!(run(&channel(|x| 100 - x, true), at), None);
        assert_eq!(run(&World::new(), at), None);
    }
}
