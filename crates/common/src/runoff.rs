//! Which way water runs that has run somewhere: a river let into a cave, a
//! spill, what a spring gives. The server says so of what has any speed
//! (`flow/running.rs` there), and where it hasn't it's by how its surface
//! slopes: for how it's drawn, and for what it
//! carries along, players on the client and the rest on the server. (The land's own
//! rivers know their current: `rivers.rs` in worldgen.)

use glam::DVec3;

use crate::lattice::UNITS_PER_STUD;
use crate::water::{CELL, Fluid, Q};
use crate::world::World;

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
/// level, and what's drawn is held to a unit
/// (`water::steady`).
const LEVEL: f64 = 0.012;
/// Units a second at a slope of one, going with its root, and at most.
const SPEED: f64 = 180.0;
const FASTEST: f64 = 120.0;

/// The fastest (units a second) water that the server says runs is drawn and
/// carries anything: down a slide it's faster than one could follow.
const SWIFT: f32 = 220.0;

/// How water runs at column (x, z), by how each of those round it does: what
/// `told` has of one, if there's water there that goes with this. None if
/// that's known of none of them.
pub fn told((x, z): (i64, i64), told: impl Fn((i64, i64)) -> Option<[f32; 2]>) -> Option<[f32; 2]> {
    // (Its own counts as much as two of them: cells differ a good deal.)
    let round = (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)));
    let (mut sum, mut of) = ([0.0; 2], 0.0);
    for (dx, dz) in round {
        if let Some(r) = told((x + dx, z + dz)) {
            let much = if (dx, dz) == (0, 0) { 2.0 } else { 1.0 };
            sum = [sum[0] + r[0] * much, sum[1] + r[1] * much];
            of += much;
        }
    }
    let v = sum.map(|v: f32| v / of);
    let fast = v[0].hypot(v[1]);
    (of > 0.0 && fast > 1.0).then(|| v.map(|v| v * (SWIFT / fast).min(1.0)))
}

/// As [`told`], of the water of `world` that has its top at `here` (units).
pub fn told_in(world: &World, column: (i64, i64), here: f64) -> Option<[f32; 2]> {
    let (lo, hi) = (here as i64 - STEP, here as i64 + STEP);
    told(column, |(x, z)| {
        let spans = world.fluid_spans(x, z, lo * Q, hi * Q);
        let top = spans.iter().rfind(|s| s.3 == Fluid::Water && !s.2)?;
        world.run_at(x, z, top.1)
    })
}

/// The water in column (x, z) whose top is nearest to `y` (units), from `down`
/// under it to `up` over it: its top and how deep it is, in units, and whether
/// it's loose.
fn top(world: &World, (x, z): (i64, i64), y: f64, down: i64, up: i64) -> Option<(f64, f64, bool)> {
    let y0 = y.floor() as i64;
    let units = |v: i64| v as f64 / Q as f64;
    (world
        .fluid_spans(x, z, (y0 - down) * Q, (y0 + up) * Q)
        .iter())
    .filter(|s| s.3 == Fluid::Water)
    .map(|s| (units(s.1), units(s.1 - s.0), !s.2))
    .min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs()))
}

/// How much of the foam there is on water `deep` units deep that runs at
/// `speed` is for its being shallow. A thin sheet running fast froths where a
/// river as fast is smooth: it's how fast it is beside its own waves, which
/// are slow where it's shallow (its Froude number).
fn froth(speed: f64, deep: f64) -> f64 {
    const SHALLOW: f64 = 16.0;
    ((speed - 20.0) / 50.0).clamp(0.0, 1.0) * (1.0 - deep / SHALLOW).max(0.0)
}

/// The water nearest over or under a point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Nearest {
    /// There's none within reach.
    #[default]
    None,
    /// The land's own. (A river knows its current.)
    Lands,
    /// Loose, and how it runs.
    Loose(Run),
}

/// The water nearest over or under `at`, where an eye is: that it's in, or else
/// that under it. What's over it is further off than it is (`OVER` times), as
/// one seldom sees its top: it runs in a pipe overhead, say.
pub fn nearest(world: &World, at: DVec3) -> Nearest {
    const OVER: i64 = 16;
    let column = column(at);
    let y = at.y.floor() as i64 * Q;
    let far = |lo: i64, hi: i64| match (lo > y, hi < y) {
        (true, _) => (lo - y) * OVER,
        (_, true) => y - hi,
        _ => 0,
    };
    let all = world.fluid_spans(column.0, column.1, y - NEAR * Q, y + NEAR * Q);
    let water = all.iter().filter(|s| s.3 == Fluid::Water);
    let Some(&(lo, hi, lands, _)) = water.min_by_key(|s| far(s.0, s.1)) else {
        return Nearest::None;
    };
    let (here, deep, loose) = (hi as f64 / Q as f64, (hi - lo) as f64 / Q as f64, !lands);
    if !loose {
        return Nearest::Lands;
    }
    let [mut x, mut z, foam] = sloping(column, here, |c, y, down, up| {
        top(world, c, y, down, up).map(|t| t.0)
    });
    if let Some(run) = told_in(world, column, here) {
        [x, z] = run;
    }
    let froth = froth(x.hypot(z) as f64, deep) as f32;
    Nearest::Loose([x, z, foam.max(froth)])
}

/// The stud column `at` is in.
pub fn column(at: DVec3) -> (i64, i64) {
    let stud = UNITS_PER_STUD as f64;
    ((at.x / stud).floor() as i64, (at.z / stud).floor() as i64)
}

/// Whether loose water falls through column (x, z) near `at`'s height, and
/// where it lands: it's only thin there, each cell of it with air over it.
pub fn falls(world: &World, (x, z): (i64, i64), at: DVec3) -> Option<DVec3> {
    /// Less than this (units) is only a step.
    const TALL: i64 = 40;
    let y = at.y.floor() as i64;
    let spans = world.fluid_spans(x, z, (y - 2 * NEAR) * Q, (y + NEAR) * Q);
    // (Its bottom, its top and how much is in it, so far.)
    let mut one: Option<(i64, i64, i64)> = None;
    let mut best = None;
    let fell = |one: Option<(i64, i64, i64)>| {
        one.filter(|(lo, hi, held)| hi - lo >= TALL * Q && held * 4 < (hi - lo) * 3)
    };
    for s in spans.iter().filter(|s| s.3 == Fluid::Water && !s.2) {
        one = match one {
            Some((lo, hi, held)) if s.0 - hi < CELL => Some((lo, s.1, held + s.1 - s.0)),
            _ => {
                best = best.or(fell(one));
                Some((s.0, s.1, s.1 - s.0))
            }
        };
    }
    let (lo, ..) = best.or(fell(one))?;
    let stud = UNITS_PER_STUD as f64;
    Some(DVec3::new(
        (x as f64 + 0.5) * stud,
        lo as f64 / Q as f64,
        (z as f64 + 0.5) * stud,
    ))
}

/// How water runs whose top is at `here` (units) in column (cx, cz), by
/// `top`: that of the water in a column nearest to a height, from so far
/// under it to so far over it, if there's any.
pub fn sloping(
    (cx, cz): (i64, i64),
    here: f64,
    top: impl Fn((i64, i64), f64, i64, i64) -> Option<f64>,
) -> Run {
    let stud = UNITS_PER_STUD as f64;
    // How high it stands as far as it goes that way, and how far that is.
    let end = |dx: i64, dz: i64| {
        let mut last = (here, 0.0);
        for k in 1..=REACH {
            let c = (cx + dx * k, cz + dz * k);
            if let Some(h) = top(c, last.0, STEP, STEP) {
                last = (h, k as f64 * stud);
            } else {
                if top(c, last.0, DROP, 0).is_some() {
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
        return [0.0; 3];
    }
    let v = down / steep * (SPEED * (steep - LEVEL).sqrt()).min(FASTEST);
    let foam = ((steep - 0.3) / 0.6).clamp(0.0, 1.0);
    [v.x as f32, v.y as f32, foam as f32]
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

    fn run(world: &World, at: DVec3) -> Option<Run> {
        match nearest(world, at) {
            Nearest::Loose(run) => Some(run),
            _ => None,
        }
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
    fn water_told_to_run_does_whatever_its_slope() {
        use crate::lattice::SectionPos;
        let mut world = channel(|_| 100, false);
        let pos = SectionPos::containing(glam::I64Vec3::new(105, 99, 25));
        for (x, z) in (9..12).flat_map(|x| (1..4).map(move |z| (x, z))) {
            world.set_runs(pos, (x, z), vec![(24, [0, 10])]);
        }
        let [x, z, _] = run(&world, DVec3::new(105.0, 120.0, 25.0)).unwrap();
        assert!(x == 0.0 && z > 40.0, "{x} {z}");
    }

    #[test]
    fn water_runs_towards_the_edge_it_falls_over() {
        let world = channel(|x| if x < 13 { 100 } else { 20 }, false);
        let [x, ..] = run(&world, DVec3::new(115.0, 120.0, 25.0)).unwrap();
        assert!(x > 30.0, "{x}");
    }

    #[test]
    fn a_thin_sheet_froths_where_deep_water_is_smooth() {
        let at = DVec3::new(105.0, 120.0, 25.0);
        // (A unit down a stud.)
        let foam = |deep: i64| {
            let mut world = World::new();
            for (x, z) in (0..20).flat_map(|x| (0..4).map(move |z| (x, z))) {
                let t = 100 - x;
                let all = [((t - deep) * Q, t * Q, false)];
                world.set_water(x, z, 0, 400 * Q, &all);
            }
            run(&world, at).unwrap()[2]
        };
        assert!(foam(2) > 0.5, "{}", foam(2));
        assert_eq!(foam(40), 0.0);
    }

    #[test]
    fn water_under_the_eye_goes_before_what_runs_overhead() {
        let mut world = channel(|_| 100, false);
        for (x, z) in (0..20).flat_map(|x| (0..4).map(move |z| (x, z))) {
            let t = 220 - 2 * x;
            world.set_water(x, z, 180 * Q, 240 * Q, &[((t - 4) * Q, t * Q, false)]);
        }
        let [x, ..] = run(&world, DVec3::new(105.0, 160.0, 25.0)).unwrap();
        assert_eq!(x, 0.0, "that under it lies still");
        let [x, ..] = run(&world, DVec3::new(105.0, 205.0, 25.0)).unwrap();
        assert!(x > 30.0, "{x}");
    }

    #[test]
    fn the_lands_own_water_is_told_from_loose() {
        let at = DVec3::new(105.0, 120.0, 25.0);
        let lands = nearest(&channel(|x| 100 - x, true), at);
        assert_eq!(lands, Nearest::Lands);
        assert_eq!(nearest(&World::new(), at), Nearest::None);
    }
}
