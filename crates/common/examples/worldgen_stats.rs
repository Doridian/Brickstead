//! Generate an area and report brick counts, blob sizes and timings.
//!
//! cargo run --release -p superbrick-common --example worldgen_stats [radius]

use std::time::{Duration, Instant};

use glam::{I64Vec3, IVec3};
use superbrick_common::compress::compress;
use superbrick_common::encode::{SectionMeta, encode};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::worldgen::WorldGen;
use superbrick_common::worldgen::realms::Layer;

#[derive(Default)]
struct Stats {
    sections: usize,
    bricks: usize,
    max_bricks: usize,
    bytes: usize,
    max_bytes: usize,
    gen_time: Duration,
    encode_time: Duration,
}

impl Stats {
    fn print(&self, name: &str) {
        let n = self.sections.max(1);
        println!(
            "{name:>8}: {:>5} sections | bricks avg {:>6} max {:>6} | blob avg {:>6} B max {:>6} B | gen {:>6.2} ms, encode+zstd {:>5.2} ms per section",
            self.sections,
            self.bricks / n,
            self.max_bricks,
            self.bytes / n,
            self.max_bytes,
            self.gen_time.as_secs_f64() * 1e3 / n as f64,
            self.encode_time.as_secs_f64() * 1e3 / n as f64,
        );
    }
}

fn main() {
    let radius: i32 = std::env::args()
        .nth(1)
        .map_or(4, |r| r.parse().expect("radius"));
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    let size = SECTION_SIZE as i64;

    let (mut surface, mut buried, mut empty) = (Stats::default(), Stats::default(), 0);
    for z in -radius..radius {
        for x in -radius..radius {
            // Surface range of this column, sampled coarsely.
            let o = SectionPos(IVec3::new(x, 0, z)).origin();
            let samples = (0..=8).flat_map(|i| (0..=8).map(move |j| (i, j)));
            let heights: Vec<i64> = samples
                .map(|(i, j)| wg.surface_height(o.x + i * size / 8, o.z + j * size / 8))
                .collect();
            let top = SectionPos::containing(I64Vec3::new(0, *heights.iter().max().unwrap(), 0))
                .0
                .y;
            let bottom = SectionPos::containing(I64Vec3::new(0, *heights.iter().min().unwrap(), 0))
                .0
                .y;
            for y in bottom - 2..=top + 1 {
                let pos = SectionPos(IVec3::new(x, y, z));
                let t = Instant::now();
                let section = wg.generate(&reg, pos);
                let gen_time = t.elapsed();
                if section.is_empty() {
                    empty += 1;
                    continue;
                }
                let t = Instant::now();
                let bytes = compress(&encode(&section, &reg, SectionMeta::default())).len();
                let encode_time = t.elapsed();
                let s = if y < bottom {
                    &mut buried
                } else {
                    &mut surface
                };
                s.sections += 1;
                s.bricks += section.len();
                s.max_bricks = s.max_bricks.max(section.len());
                s.bytes += bytes;
                s.max_bytes = s.max_bytes.max(bytes);
                s.gen_time += gen_time;
                s.encode_time += encode_time;
            }
        }
    }
    let side = 2 * radius as i64 * size;
    println!(
        "area {side}×{side} units ({0}×{0} sections), {empty} empty sections skipped",
        2 * radius
    );
    surface.print("surface");
    buried.print("buried");
    // The sky and the depths: every section that's streamed.
    for (layer, name) in [(Layer::Sky, "sky"), (Layer::Hell, "depths")] {
        let (mut full, mut empty, mut empty_time) = (Stats::default(), 0, Duration::ZERO);
        let t = Instant::now();
        let columns =
            (-3 * radius..3 * radius).flat_map(|z| (-3 * radius..3 * radius).map(move |x| (x, z)));
        let mut bounds_time = Duration::ZERO;
        for (x, z) in columns {
            let t = Instant::now();
            let (lo, hi) = wg.layer_bounds(layer, x, z);
            bounds_time += t.elapsed();
            for y in lo..=hi {
                let t = Instant::now();
                let section = wg.generate(&reg, SectionPos(IVec3::new(x, y, z)));
                let took = t.elapsed();
                if section.is_empty() {
                    empty += 1;
                    empty_time += took;
                    continue;
                }
                full.sections += 1;
                full.bricks += section.len();
                full.max_bricks = full.max_bricks.max(section.len());
                full.gen_time += took;
            }
        }
        let n = (6 * radius * 6 * radius) as f64;
        full.print(name);
        println!(
            "          {empty} empty ones in {:.1} ms, bounds {:.3} ms a column, {:.2} ms a column in all",
            empty_time.as_secs_f64() * 1e3,
            bounds_time.as_secs_f64() * 1e3 / n,
            t.elapsed().as_secs_f64() * 1e3 / n,
        );
    }
}
