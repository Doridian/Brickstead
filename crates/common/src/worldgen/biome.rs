//! Biomes and the shape of the land (§10): continents and oceans, and per
//! place a climate that picks what the ground is made of and what grows.
//!
//! Climate is two smooth noises, temperature and moisture, over a few
//! kilometres. Oceans come from a third, even slower, "continent" noise:
//! where it dips, the land sinks to a deep sea floor, with shallow shelves
//! along the coasts. The land around the world's origin is always land.

use super::noise::{fbm2, gradient2, hash2, mix};
use super::relief::{self, Relief};
use super::{OCTAVES, SEA_LEVEL};
use crate::colour;
use crate::shape::Colour;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Biome {
    /// Green hills, woods, flowers and rocks.
    Temperate,
    /// Sand and sandstone, cacti, pyramids.
    Desert,
    /// Snow over the ground, ice over the water, pines and snowmen.
    Snowy,
    /// Warm and wet: palms, big flowers, bright plants.
    Tropical,
    /// Rare: giant mushrooms, glowing crystals, lavender flowers.
    Magical,
    /// Temperate and wetter: dense woods of oaks, birches and spruces.
    Forest,
    /// Warm and wet: a tangle of trees hung with vines over ferns.
    Jungle,
    /// Warm and wettest: giants with buttress roots towering over a
    /// lower canopy, on dark, fern-covered ground.
    Rainforest,
}

const TEMP_SALT: u64 = 0x7e3b_0000_0000_0011;
const WET_SALT: u64 = 0x3e7d_0000_0000_0012;
const CONTINENT_SALT: u64 = 0xc0a7_0000_0000_0013;
const FLOOR_SALT: u64 = 0xf1a0_0000_0000_0014;
const BLEND_SALT: u64 = 0xb1e4_0000_0000_0016;
const MAGIC_SALT: u64 = 0x3a61_0000_0000_0015;

/// Climate octaves: big, gentle regions.
const CLIMATE: &[(f64, f64)] = &[(8000.0, 1.0), (2500.0, 0.35)];
const CONTINENT: &[(f64, f64)] = &[(36000.0, 1.0), (11000.0, 0.45), (3000.0, 0.12)];
/// The deep sea floor, in units, and how much it rolls.
pub const OCEAN_FLOOR: f64 = -1100.0;
const FLOOR_ROLL: &[(f64, f64)] = &[(3000.0, 160.0), (700.0, 50.0)];
/// Within this many units of the origin it's always land.
const HOME: f64 = 6000.0;

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of an ocean (x, z) is: 0 on land, 1 out at sea.
pub fn oceanness(seed: u64, x: f64, z: f64) -> f64 {
    let c = fbm2(mix(seed ^ CONTINENT_SALT), x, z, CONTINENT);
    let home = (1.0 - (x * x + z * z) / (HOME * HOME)).max(0.0);
    smoothstep(-0.12, -0.42, c + home * 0.8)
}

/// The land's height before anything is built on it, in units:
/// volcanoes included.
pub fn natural_height(seed: u64, x: f64, z: f64) -> f64 {
    natural_relief(seed, x, z).height
}

/// The land before anything is built on it: its height (volcanoes and
/// arches included), what's hollowed out of it, and whether it's rock.
pub fn natural_relief(seed: u64, x: f64, z: f64) -> Relief {
    let wild = relief::wild(x, z);
    let land = land_relief(seed, x, z, wild);
    let mut out = relief::arch(seed, x, z, land.height, wild, |x, z| {
        land_relief(seed, x, z, wild).height
    })
    .unwrap_or(land);
    let raised = super::volcano::raise(seed, x, z, out.height);
    if raised != out.height {
        out = Relief::plain(raised);
    }
    out
}

/// The land's height without volcanoes or arches, in units.
pub fn land_height(seed: u64, x: f64, z: f64) -> f64 {
    land_relief(seed, x, z, relief::wild(x, z)).height
}

/// The land without volcanoes or arches: hills, mountain ranges and
/// cliffs, shelving off into the oceans.
fn land_relief(seed: u64, x: f64, z: f64, wild: f64) -> Relief {
    let mut land = fbm2(seed, x, z, OCTAVES);
    let sea = oceanness(seed, x, z);
    // Ranges and cliffs fade out towards the sea.
    let wild = wild * (1.0 - sea);
    let mut out = if wild > 0.0 {
        land += relief::mountains(seed, x, z) * wild;
        relief::terrace(seed, x, z, land, wild, |x, z| {
            fbm2(seed, x, z, OCTAVES) + relief::mountains(seed, x, z) * wild
        })
    } else {
        Relief::plain(land)
    };
    if sea <= 0.0 {
        return out;
    }
    let land = out.height;
    let floor = OCEAN_FLOOR + fbm2(mix(seed ^ FLOOR_SALT), x, z, FLOOR_ROLL);
    // Coasts shelve off: the land is pulled under, then down to the floor.
    out.height = land + (floor.min(land) - land) * sea;
    out.carve = None;
    out
}

/// Temperature and moisture at (x, z), each roughly -1..1.
pub fn climate(seed: u64, x: f64, z: f64) -> (f64, f64) {
    (
        fbm2(mix(seed ^ TEMP_SALT), x, z, CLIMATE),
        fbm2(mix(seed ^ WET_SALT), x, z, CLIMATE),
    )
}

/// The biome by the climate alone, with clean borders: for what has to be
/// whole (ice on the water).
pub fn biome(seed: u64, x: f64, z: f64) -> Biome {
    let (t, m) = climate(seed, x, z);
    of_climate(seed, x, z, t, m)
}

/// How far (in climate) biomes run into each other: their borders wander
/// by the first two, and by the last each stud there is of one or the
/// other by chance, evenly from all of one to all of the other.
const WANDER: [(f64, f64); 2] = [(520.0, 0.055), (140.0, 0.035)];
const MINGLE: f64 = 0.045;

/// The biome as the ground and what grows on it have it: blended at the
/// borders.
pub fn blended(seed: u64, x: f64, z: f64) -> Biome {
    let (mut t, mut m) = climate(seed, x, z);
    let s = mix(seed ^ BLEND_SALT);
    for (k, (size, by)) in WANDER.into_iter().enumerate() {
        let s = s.wrapping_add(2 * k as u64);
        t += by * gradient2(mix(s), x / size, z / size);
        m += by * gradient2(mix(s + 1), x / size, z / size);
    }
    // (Even chances, less often far from the middle.)
    let h = hash2(s, x.floor() as i64, z.floor() as i64);
    let part = |k: u32| (h >> (16 * k) & 0xffff) as f64 / 65535.0;
    t += MINGLE * (part(0) - part(1));
    m += MINGLE * (part(2) - part(3));
    of_climate(seed, x, z, t, m)
}

fn of_climate(seed: u64, x: f64, z: f64, t: f64, m: f64) -> Biome {
    if t < -0.28 {
        Biome::Snowy
    } else if t > 0.3 && m < 0.0 {
        Biome::Desert
    } else if t <= 0.3
        && m > 0.35
        && gradient2(mix(seed ^ MAGIC_SALT), x / 3000.0, z / 3000.0) > 0.1
    {
        Biome::Magical
    } else if t > 0.2 && m > 0.3 {
        Biome::Rainforest
    } else if t > 0.2 && m > 0.12 {
        Biome::Jungle
    } else if t > 0.3 {
        Biome::Tropical
    } else if m > 0.05 {
        Biome::Forest
    } else {
        Biome::Temperate
    }
}

/// Whether water at (x, z) is warm enough for coral.
pub fn warm_water(seed: u64, x: f64, z: f64) -> bool {
    climate(seed, x, z).0 > 0.05
}

/// What the ground is made of in `biome`, `depth` units below its surface
/// (measured from a piece's top), where the surface is at `surface`.
pub fn ground(biome: Biome, surface: i64, depth: i64) -> Colour {
    use super::{BEACH_HEIGHT, COURSE, DIRT_DEPTH, GRASS_DEPTH};
    let beach = surface < SEA_LEVEL + BEACH_HEIGHT;
    let deep_sea = surface < SEA_LEVEL - 20 * COURSE;
    if depth >= DIRT_DEPTH {
        return colour::DARK_GREY;
    }
    match biome {
        Biome::Desert => {
            if depth < 2 * GRASS_DEPTH {
                colour::TAN
            } else {
                colour::SANDSTONE
            }
        }
        _ if depth < GRASS_DEPTH => {
            if deep_sea {
                colour::SAND_GREEN
            } else if beach {
                if biome == Biome::Snowy && surface >= SEA_LEVEL {
                    colour::SNOW
                } else {
                    colour::TAN
                }
            } else {
                match biome {
                    Biome::Snowy => colour::SNOW,
                    Biome::Magical => colour::SAND_GREEN,
                    Biome::Rainforest => colour::DARK_GREEN,
                    _ => colour::GREEN,
                }
            }
        }
        Biome::Snowy if depth < 2 * GRASS_DEPTH && !beach => colour::BROWN,
        _ => colour::BROWN,
    }
}

/// The top of a column whose surface is at `h`, as seen from far away.
pub fn top_colour(seed: u64, x: i64, z: i64, h: i64) -> Colour {
    if let Some(c) = super::volcano::top_colour(seed, x, z, h) {
        return c;
    }
    if h < SEA_LEVEL {
        return if biome(seed, x as f64, z as f64) == Biome::Snowy {
            colour::ICE
        } else {
            colour::WATER
        };
    }
    let b = blended(seed, x as f64, z as f64);
    let rock = h >= relief::ROCK_LINE
        || relief::wild(x as f64, z as f64) > 0.0 && natural_relief(seed, x as f64, z as f64).rock;
    relief::top_colour(seed, b, x, z, h, rock).unwrap_or_else(|| ground(b, h, 0))
}
