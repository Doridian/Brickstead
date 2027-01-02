//! Where cities are, and the lie of the land in them.
//!
//! How much of a city a place is comes from one smooth, slow noise, less
//! what keeps cities away: cold and heat, mountains, the open sea, home.
//! Over nought it's the city biome, and the higher the further in. Just
//! outside, the land's hills and cliffs ease into gentle slopes that
//! streets can climb.

use crate::biome;
use crate::calm::{Calm, calm, sway};
use crate::noise::{fbm2, gradient2, mix, smoothstep};
use crate::relief;

const SALT: u64 = 0xc171_0000_0000_0091;
const CORE_SALT: u64 = 0xc171_0000_0000_0092;
const WORKS_SALT: u64 = 0xc171_0000_0000_0093;

/// Broad, middling and small lobes: (wavelength, amplitude).
const BROAD: f64 = 58_000.0;
const LOBES: &[(f64, f64)] = &[(19_000.0, 0.34), (6000.0, 0.09)];
/// How high the noise is where a city starts.
const OVER: f64 = 0.17;
/// How much more of a city a place is for being by the sea.
const SHORE: f64 = 0.06;
/// Less than this and a place has nothing to do with any city.
pub const OFF: f64 = -0.07;
/// From here on in the land is all the city's own.
pub const TAMED: f64 = -0.025;
/// What `urban` says of places far from any city.
const NONE: f64 = -1.0;
/// Nothing of a city is this near the origin; past `HOME.1` all may be.
pub const HOME: (f64, f64) = (12_000.0, 19_000.0);

/// How far into a city (x, z) is: over 0 in one, some 0.3 in the middle of
/// a big one, and under `OFF` out in the country.
pub fn urban(seed: u64, x: f64, z: f64) -> f64 {
    let d2 = x * x + z * z;
    if d2 < HOME.0 * HOME.0 || calm(seed, x, z).is(Calm::NO_CITY) {
        return NONE;
    }
    // Most places can be told by the first noise alone.
    let s = mix(seed ^ SALT);
    let broad = gradient2(s, x / BROAD, z / BROAD) - OVER;
    let most: f64 = LOBES.iter().map(|l| l.1).sum();
    if broad + most < OFF - SHORE {
        return NONE;
    }
    let u = broad + fbm2(s.wrapping_add(1), x, z, LOBES);
    if u < OFF - SHORE {
        return NONE;
    }
    let mut u = u - 2.0 * (1.0 - smoothstep(HOME.0 * HOME.0, HOME.1 * HOME.1, d2));
    u -= 3.0 * (biome::temperature(seed, x, z).abs() - 0.12).max(0.0);
    if u < OFF - SHORE {
        return NONE;
    }
    u -= 8.0 * (relief::range(seed, x, z) + 0.02).max(0.0);
    if u < OFF - SHORE {
        return NONE;
    }
    // Rather by the sea than not, but not far out in it.
    let sea = biome::oceanness(seed, x, z);
    u + SHORE * smoothstep(0.02, 0.2, sea) - 0.8 * (sea - 0.36).max(0.0)
}

/// Whether all of the block round (x, z) is far from any city (`calm.rs`).
pub(crate) fn is_country(seed: u64, x: f64, z: f64) -> bool {
    let s = mix(seed ^ SALT);
    let u = gradient2(s, x / BROAD, z / BROAD) - OVER + fbm2(s.wrapping_add(1), x, z, LOBES);
    u + const { sway(&[(BROAD, 1.0)]) + sway(LOBES) } < OFF - SHORE
}

/// How far the land is the city's gentle own, by how `urban` it is there:
/// 0 out in the country, 1 from just outside the city on.
pub fn tamed(urban: f64) -> f64 {
    smoothstep(OFF, TAMED, urban)
}

/// The land of a city, before any sea takes it: long slopes, and low ground
/// filled in so it's seldom a lake.
pub fn land(seed: u64, x: f64, z: f64) -> f64 {
    const SLOPES: &[(f64, f64)] = &[(16000.0, 700.0), (4000.0, 380.0), (1500.0, 60.0)];
    const LOW: f64 = -40.0;
    let h = fbm2(seed, x, z, SLOPES);
    if h < LOW { LOW + (h - LOW) * 0.3 } else { h }
}

/// How much of a centre a place in a city is, 0 to 1: a big city has
/// several, a small one often a little one.
pub fn centre(seed: u64, x: f64, z: f64, urban: f64) -> f64 {
    const CORES: &[(f64, f64)] = &[(8500.0, 1.0), (3300.0, 0.4)];
    let core = 0.42 + 1.1 * fbm2(mix(seed ^ CORE_SALT), x, z, CORES);
    core.clamp(0.0, 1.0) * smoothstep(0.03, 0.24, urban)
}

/// Whether it's a place for industry.
pub fn works(seed: u64, x: f64, z: f64) -> bool {
    gradient2(mix(seed ^ WORKS_SALT), x / 7000.0, z / 7000.0) > 0.3
}
