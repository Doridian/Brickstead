//! Dev timing: how long surface sections take to generate, over columns
//! far from each other (every plan worked out anew, as where a player
//! arrives) and next to each other (as they stream in while walking).
//! `cargo run --release -p superbrick-worldgen --example worldgen_profile`
//!
//! With a number of threads, how long that many take together to load the
//! columns round some places, as a player arrives there, and what a section
//! costs each of them: more than one alone when they wait for each other or
//! work out the same things.

use glam::IVec3;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use superbrick_common::lattice::SectionPos;
use superbrick_common::shape::ShapeRegistry;
use superbrick_worldgen::WorldGen;

/// Load `SIDE`² columns round a few places with `threads` threads.
fn load(reg: &ShapeRegistry, threads: usize) {
    const SIDE: i32 = 20;
    let wg = WorldGen::new(55, reg);
    let (start, spent) = (Instant::now(), AtomicUsize::new(0));
    let made = AtomicUsize::new(0);
    for (x, z) in [(0, 0), (150, -90), (-400, 260), (900, 700)] {
        // The columns nearest first, and their sections one job each.
        let mut columns: Vec<_> = (0..SIDE * SIDE)
            .map(|k| (k % SIDE - SIDE / 2, k / SIDE - SIDE / 2))
            .collect();
        columns.sort_by_key(|&(i, j)| i * i + j * j);
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let begun = Instant::now();
                    while let Some(&(i, j)) = columns.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (lo, hi) = wg.column_bounds(x + i, z + j);
                        for y in lo..=hi {
                            wg.generate(reg, SectionPos(IVec3::new(x + i, y, z + j)));
                            made.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    spent.fetch_add(begun.elapsed().as_micros() as usize, Ordering::Relaxed);
                });
            }
        });
    }
    let n = made.into_inner();
    println!(
        "{threads} threads: {n} sections in {:.2} s, {:.2} ms of a thread each",
        start.elapsed().as_secs_f64(),
        spent.into_inner() as f64 / 1e3 / n as f64
    );
}

fn main() {
    let reg = ShapeRegistry::builtin();
    if let Some(n) = std::env::args().nth(1) {
        return load(&reg, n.parse().expect("a number of threads"));
    }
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
