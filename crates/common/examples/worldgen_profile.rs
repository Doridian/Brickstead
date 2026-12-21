//! Dev timing: how long surface sections take to generate, over columns
//! far from each other (every plan worked out anew, as where a player
//! arrives) and next to each other (as they stream in while walking).
//! `cargo run --release -p superbrick-common --example worldgen_profile`

use glam::IVec3;
use std::time::Instant;
use superbrick_common::lattice::SectionPos;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::worldgen::WorldGen;

fn main() {
    let reg = ShapeRegistry::builtin();
    let spread = |k: i32| (k % 16 * 37 - 280, k / 16 * 41 - 320);
    let near = |k: i32| (k % 16 + 100, k / 16 - 60);
    type At = fn(i32) -> (i32, i32);
    for (name, at) in [("spread", spread as At), ("near", near)] {
        // A new seed each time, so nothing's cached.
        let wg = WorldGen::new(if name == "near" { 7 } else { 55 }, &reg);
        let (mut times, mut bricks) = (Vec::new(), 0);
        for k in 0..256 {
            let (x, z) = at(k);
            let (lo, hi) = wg.column_bounds(x, z);
            for y in (hi - 4).max(lo)..=hi {
                let start = Instant::now();
                bricks += wg.generate(&reg, SectionPos(IVec3::new(x, y, z))).len();
                times.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        let n = times.len();
        println!(
            "{name}: {n} sections, {bricks} bricks, mean {:.2} ms, median {:.2}, 95% {:.2}, most {:.2}",
            times.iter().sum::<f64>() / n as f64,
            times[n / 2],
            times[n * 95 / 100],
            times[n - 1]
        );
    }
}
