//! How wet the floors are in the backrooms' pools and boiler rooms: only to
//! look at (`dampness` in parts/water.wgsl) and to hear, not to wade through.

use brickstead_worldgen::realms::rooms::{Floor, Kind};
use glam::DVec3;

use crate::renderer::WAVE_PERIOD;

/// How wet they are about whoever's at `y`, 0 to 1.
pub fn about(seed: u64, y: f64) -> f32 {
    match Floor::at(seed, y as i64).map(|f| f.kind) {
        Some(Kind::Pools) => 1.0,
        Some(Kind::Pipes) => 0.8,
        _ => 0.0,
    }
}

/// Whether there's a puddle at `feet`, as `dampness` has it.
pub fn puddle(seed: u64, feet: DVec3) -> bool {
    let low = |n: f64| tiled_noise([feet.x, feet.z], n);
    about(seed, feet.y) > 0.0 && 0.62 * low(163.0) + 0.38 * low(487.0) > 0.52
}

/// `tiled_noise` in parts/noise.wgsl.
fn tiled_noise(at: [f64; 2], n: f64) -> f64 {
    let p = at.map(|v| v.rem_euclid(WAVE_PERIOD) * n / WAVE_PERIOD);
    let u = p.map(|v| v.fract() * v.fract() * (3.0 - 2.0 * v.fract()));
    let cell = |i: f64, j: f64| {
        let k = [p[0] + i, p[1] + j].map(|v| v.floor().rem_euclid(n) as u32);
        let mut h = k[0].wrapping_mul(0x8da6_b343) ^ k[1].wrapping_mul(0xd816_3841);
        h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
        ((h ^ h >> 12) & 0xffff) as f64 / 65535.0
    };
    let along = |j: f64| cell(0.0, j) + (cell(1.0, j) - cell(0.0, j)) * u[0];
    along(0.0) + (along(1.0) - along(0.0)) * u[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_of_a_pools_floor_is_puddles_and_none_of_a_hotels() {
        let of = |kind: Kind| {
            let floor = (1..=6)
                .flat_map(|d| Floor::all(7, d))
                .find(|f| f.kind == kind);
            let y = floor.expect("one of each").floor as f64 + 1.0;
            let at = |k: i32| DVec3::new((k % 60 * 31) as f64, y, (k / 60 * 31) as f64);
            (0..3600).filter(|&k| puddle(7, at(k))).count()
        };
        assert!(
            (900..2700).contains(&of(Kind::Pools)),
            "{}",
            of(Kind::Pools)
        );
        assert_eq!(of(Kind::Hotel), 0);
    }
}
