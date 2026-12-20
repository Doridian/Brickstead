//! Biomes and the shape of the land (§10): continents and oceans, and per
//! place a climate that picks what the ground is made of and what grows.
//!
//! Climate is two smooth noises, temperature and moisture, over a few
//! kilometres. Oceans come from a third, even slower, "continent" noise:
//! where it dips, the land sinks to a deep sea floor, with shallow shelves
//! along the coasts. The land around the world's origin is always land.

use super::noise::{fbm2, gradient2, mix};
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
}

const TEMP_SALT: u64 = 0x7e3b_0000_0000_0011;
const WET_SALT: u64 = 0x3e7d_0000_0000_0012;
const CONTINENT_SALT: u64 = 0xc0a7_0000_0000_0013;
const FLOOR_SALT: u64 = 0xf1a0_0000_0000_0014;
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
    super::volcano::raise(seed, x, z, land_height(seed, x, z))
}

/// The land's height without volcanoes, in units.
pub fn land_height(seed: u64, x: f64, z: f64) -> f64 {
    let land = fbm2(seed, x, z, OCTAVES);
    let sea = oceanness(seed, x, z);
    if sea <= 0.0 {
        return land;
    }
    let floor = OCEAN_FLOOR + fbm2(mix(seed ^ FLOOR_SALT), x, z, FLOOR_ROLL);
    // Coasts shelve off: the land is pulled under, then down to the floor.
    land + (floor.min(land) - land) * sea
}

/// Temperature and moisture at (x, z), each roughly -1..1.
pub fn climate(seed: u64, x: f64, z: f64) -> (f64, f64) {
    (
        fbm2(mix(seed ^ TEMP_SALT), x, z, CLIMATE),
        fbm2(mix(seed ^ WET_SALT), x, z, CLIMATE),
    )
}

pub fn biome(seed: u64, x: f64, z: f64) -> Biome {
    let (t, m) = climate(seed, x, z);
    if t < -0.28 {
        Biome::Snowy
    } else if t > 0.3 {
        if m < 0.0 {
            Biome::Desert
        } else {
            Biome::Tropical
        }
    } else if m > 0.35 && gradient2(mix(seed ^ MAGIC_SALT), x / 3000.0, z / 3000.0) > 0.1 {
        Biome::Magical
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
    let b = biome(seed, x as f64, z as f64);
    if h < SEA_LEVEL {
        return if b == Biome::Snowy {
            colour::ICE
        } else {
            colour::WATER
        };
    }
    ground(b, h, 0)
}
