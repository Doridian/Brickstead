//! Where the ruined cities of the depths are, and what the ground's like
//! there: what `region` is to those above.

use glam::DVec2;

use super::plan::Rect;
use super::region::{OFF, TAMED};
use crate::noise::{fbm2, gradient2, mix, smoothstep};
use crate::realms::{LAVA_LEVEL, gaps_near};
use crate::{STUD, towns};

const SALT: u64 = 0xc171_0000_0000_0098;
const CORE_SALT: u64 = 0xc171_0000_0000_0099;
const LIE_SALT: u64 = 0xc171_0000_0000_009a;

/// Broad, middling and small lobes, as (wavelength, amplitude), and how high
/// they are where a city starts.
const BROAD: f64 = 18_000.0;
const LOBES: &[(f64, f64)] = &[(7000.0, 0.16), (2900.0, 0.05)];
const OVER: f64 = 0.24;
/// `urban` of places far from any.
const NONE: f64 = -1.0;

/// The most storeys anything has: the roof's not much higher.
pub const STOREYS: i64 = 19;

/// How far into a ruined city (x, z) is, on the scale of `region::urban`.
pub fn urban(seed: u64, x: f64, z: f64) -> f64 {
    let s = mix(seed ^ SALT);
    let broad = gradient2(s, x / BROAD, z / BROAD) - OVER;
    let most: f64 = LOBES.iter().map(|l| l.1).sum();
    if broad + most < OFF {
        return NONE;
    }
    let u = broad + fbm2(s.wrapping_add(1), x, z, LOBES);
    if u < OFF { NONE } else { u }
}

/// How far the ground is a city's own there: 0 to 1 at its edge.
pub fn tamed(urban: f64) -> f64 {
    smoothstep(OFF, TAMED, urban)
}

/// How much of a centre it is, 0 to 1.
pub fn centre(seed: u64, x: f64, z: f64, urban: f64) -> f64 {
    const CORES: &[(f64, f64)] = &[(5200.0, 1.0), (2300.0, 0.4)];
    let core = 0.55 + 1.1 * fbm2(mix(seed ^ CORE_SALT), x, z, CORES);
    core.clamp(0.0, 1.0) * smoothstep(0.02, 0.16, urban)
}

/// The city's ground, well over the lava.
pub fn level(seed: u64, x: f64, z: f64) -> f64 {
    const SLOPES: &[(f64, f64)] = &[(9000.0, 170.0), (3000.0, 60.0)];
    LAVA_LEVEL as f64 + 190.0 + fbm2(mix(seed ^ LIE_SALT), x, z, SLOPES).max(-100.0)
}

/// How high over the lava the depths' roof is over a city, at least.
pub fn roof() -> f64 {
    (STOREYS * towns::STOREY) as f64 + 750.0
}

/// Whether the ground's whole all over `at` (studs), and for `by` units
/// round it: no rift or shaft through it.
pub fn sound(seed: u64, at: Rect, by: f64) -> bool {
    let corner = |x: i64, z: i64| DVec2::new((x * STUD) as f64, (z * STUD) as f64);
    let (lo, hi) = (corner(at.x, at.z), corner(at.x + at.w, at.z + at.d));
    let near = gaps_near(seed, lo, hi);
    if near.is_empty() {
        return true;
    }
    const EVERY: f64 = 80.0;
    let n = ((hi - lo) / EVERY).ceil().as_i64vec2();
    (0..=n.y).all(|j| {
        (0..=n.x).all(|i| {
            let p = lo + (hi - lo) * DVec2::new(i as f64 / n.x as f64, j as f64 / n.y as f64);
            near.off(p) > by
        })
    })
}
