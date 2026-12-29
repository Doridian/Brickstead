//! Of the whole: in the sea as it's generated.

use super::*;
use crate::camera::Camera;
use brickstead_worldgen::biome::Ocean;

const SEED: u64 = 154415763;

fn now(eye: DVec3, day: f64) -> Now {
    Now {
        day,
        view: View::new(&Camera::new(eye), 1.78),
        eye,
    }
}

/// The sea about where a player found it empty, `y` up, `round` sections of
/// it.
fn sea(y: f64, round: i32) -> (Terrain, DVec3) {
    let eye = DVec3::new(15781.0, y, 48059.0);
    let mut t = Terrain::new(SEED);
    t.lay_land(eye.as_i64vec3(), round);
    (t, eye)
}

#[test]
fn the_sea_is_full_of_life_and_none_of_it_leaves_the_water() {
    let (t, eye) = sea(-731.0, 2);
    let (mut all, meshes) = SeaLife::new(3, 1);
    let mut kinds = Vec::new();
    for k in 0..30 * 30 {
        // (Somebody swims along.)
        let at = eye + DVec3::X * k as f64 * 0.3;
        all.step(1.0 / 30.0, &now(at, 0.5), &t, std::iter::once(at));
        for g in &all.groups {
            let (kind, places): (Kind, Vec<DVec3>) = match &g.life {
                Life::Shoal(s) => (s.kind, s.all.iter().map(|f| f.at).collect()),
                Life::Colony(c) => (c.kind, c.all.iter().map(|d| d.at + DVec3::Y).collect()),
            };
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
            for p in places {
                assert!(
                    p.y < SEA_LEVEL as f64 && p.y > t.ground(p.x, p.z) - 12.0,
                    "{kind:?} at {p}"
                );
            }
        }
    }
    let many: usize = all.groups.iter().map(|g| g.life.many()).sum();
    assert!(kinds.len() >= 3 && many > 40, "{many} of {kinds:?}");
    assert!(many < MOST + 80, "{many}");
    all.pose(&now(eye, 0.5).view);
    let parts = 3..3 + meshes.len();
    assert!(all.placed().count() > 0);
    assert!(all.placed().all(|p| parts.contains(&p.0)));
}

#[test]
fn nothing_lives_where_theres_no_water_by_nature() {
    let mut t = Terrain::new(SEED);
    // (Somewhere it's dry all round.)
    let dry = |x: f64, z: f64| {
        (0..100).all(|k| {
            let (i, j) = ((k % 10 - 5) as f64 * 500.0, (k / 10 - 5) as f64 * 500.0);
            water::level(&t, x + i, z + j).is_none()
        })
    };
    let x = (0..400).map(|k| k as f64 * 900.0).find(|&x| dry(x, 0.0));
    let x = x.expect("dry land");
    let ground = t.ground(x, 0.0);
    let at = DVec3::new(x, ground + 40.0, 0.0);
    t.lay_land(at.as_i64vec3(), 1);
    let (mut all, _) = SeaLife::new(0, 1);
    for _ in 0..200 {
        all.step(1.0 / 30.0, &now(at, 0.5), &t, std::iter::empty());
    }
    assert!(all.squares.is_empty() && all.homes.is_empty() && all.groups.is_empty());
}

#[test]
fn they_come_to_be_out_of_sight() {
    let (t, eye) = sea(-731.0, 3);
    let (mut all, _) = SeaLife::new(0, 1);
    all.was = eye;
    all.fresh = 0.0;
    let now = now(eye, 0.5);
    let mut seen = Vec::new();
    for _ in 0..600 {
        all.step(1.0 / 30.0, &now, &t, std::iter::empty());
        for g in &all.groups {
            if !seen.contains(&g.key) {
                seen.push(g.key);
                let at = g.life.home();
                let far = at.distance(eye);
                // (An anchor may be some way off from where it was looked for.)
                let hidden = far > UNSEEN.0 - 400.0 || !now.view.shows(at, 0.0);
                assert!(hidden, "{far} off, in view");
            }
        }
    }
    assert!(!seen.is_empty());
}

/// Run with `cargo test --release -p brickstead-client --lib -- --ignored
/// --nocapture what_sealife_costs`.
#[test]
#[ignore = "a measurement"]
fn what_sealife_costs() {
    let warm = Ocean::Warm.nearest(SEED, 0.0, 0.0);
    let (warm_x, warm_z) = warm.expect("a warm ocean");
    let places = [
        ("where it was empty", DVec3::new(15781.0, -731.0, 48059.0)),
        ("a warm ocean", DVec3::new(warm_x, -700.0, warm_z)),
        ("on land", DVec3::new(0.0, 200.0, 0.0)),
    ];
    println!("where | in groups | step, µs (99%, most) | pose, µs | parts");
    for (name, eye) in places {
        let mut t = Terrain::new(SEED);
        t.lay_land(eye.as_i64vec3(), 3);
        let (mut all, _) = SeaLife::new(0, 1);
        let at = now(eye, 0.5);
        let mut steps = Vec::new();
        let (mut pose, mut parts) = (0.0, 0);
        for k in 0..3600 {
            let from = std::time::Instant::now();
            all.step(1.0 / 60.0, &at, &t, std::iter::once(eye));
            if k > 600 {
                steps.push(from.elapsed().as_secs_f64() * 1e6);
            }
            let from = std::time::Instant::now();
            all.pose(&at.view);
            pose += from.elapsed().as_secs_f64() * 1e6 / 3600.0;
            parts = all.placed().count();
        }
        let mean = steps.iter().sum::<f64>() / steps.len() as f64;
        steps.sort_by(f64::total_cmp);
        let (p99, most) = (steps[steps.len() * 99 / 100], steps[steps.len() - 1]);
        let many: usize = all.groups.iter().map(|g| g.life.many()).sum();
        println!(
            "{name} | {many} in {} | {mean:.0} ({p99:.0}, {most:.0}) | {pose:.0} | {parts}",
            all.groups.len()
        );
    }
}
