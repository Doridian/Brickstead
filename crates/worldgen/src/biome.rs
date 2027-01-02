//! Biomes and the shape of the land (§10): continents and oceans, and per
//! place a climate that picks what the ground is made of and what grows.
//!
//! Climate is two smooth noises, temperature and moisture, over half a
//! kilometre and more, so a desert or a forest is somewhere to travel
//! through; a third, variety, picks between biomes the same climate suits.
//! Round the origin it's always mild. Oceans come from a third, even slower, "continent" noise:
//! where it dips, the land sinks to a deep sea floor, with shallow shelves
//! along the coasts. The land around the world's origin is always land.

use super::calm::{Calm, calm, sway};
use super::city;
use super::noise::{fbm2, gradient2, hash2, mix, smoothstep};
use super::relief::{self, Relief};
use super::{OCTAVES, SEA_LEVEL};
use brickstead_common::colour;
use brickstead_common::shape::Colour;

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
    /// Coldest: bare snow and ice, spikes of it, igloos.
    Arctic,
    /// Cold and wetter: woods of snowy spruces.
    Taiga,
    /// Woods as [`Self::Forest`]'s, in red, orange and yellow.
    Autumn,
    /// Temperate: hardly a tree, but flowers everywhere.
    Meadow,
    /// Dry: tall yellow grass to the horizon.
    Steppe,
    /// Hot and dry: red sand, and pillars of banded rock.
    Badlands,
    /// Streets and houses: see [`super::city`].
    City,
}

impl Biome {
    pub const ALL: [Biome; 15] = [
        Self::Temperate,
        Self::Desert,
        Self::Snowy,
        Self::Tropical,
        Self::Magical,
        Self::Forest,
        Self::Jungle,
        Self::Rainforest,
        Self::Arctic,
        Self::Taiga,
        Self::Autumn,
        Self::Meadow,
        Self::Steppe,
        Self::Badlands,
        Self::City,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Temperate => "hills",
            Self::Desert => "desert",
            Self::Snowy => "snow",
            Self::Tropical => "tropics",
            Self::Magical => "magic",
            Self::Forest => "forest",
            Self::Jungle => "jungle",
            Self::Rainforest => "rainforest",
            Self::Arctic => "arctic",
            Self::Taiga => "taiga",
            Self::Autumn => "autumn",
            Self::Meadow => "meadow",
            Self::Steppe => "steppe",
            Self::Badlands => "badlands",
            Self::City => "city",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }

    /// Whether snow lies there and the sea freezes over.
    pub fn frozen(self) -> bool {
        matches!(self, Self::Snowy | Self::Arctic | Self::Taiga)
    }

    /// Whether it's all sand.
    pub fn sandy(self) -> bool {
        matches!(self, Self::Desert | Self::Badlands)
    }

    /// The older biome whose way of building its towns have.
    pub fn builds_as(self) -> Self {
        match self {
            Self::Arctic | Self::Taiga => Self::Snowy,
            Self::Autumn => Self::Forest,
            Self::Meadow | Self::Steppe | Self::City => Self::Temperate,
            Self::Badlands => Self::Desert,
            b => b,
        }
    }
}

const TEMP_SALT: u64 = 0x7e3b_0000_0000_0011;
const WET_SALT: u64 = 0x3e7d_0000_0000_0012;
const OCEAN_SALT: u64 = 0x0cea_0000_0000_0018;
const CONTINENT_SALT: u64 = 0xc0a7_0000_0000_0013;
const FLOOR_SALT: u64 = 0xf1a0_0000_0000_0014;
const BLEND_SALT: u64 = 0xb1e4_0000_0000_0016;

const VARIETY_SALT: u64 = 0x7a21_0000_0000_0017;
const FLOE_SALT: u64 = 0x7a21_0000_0000_0f10;

/// Climate octaves: big, gentle regions, their borders winding a little.
const CLIMATE: &[(f64, f64)] = &[(56_000.0, 1.0), (15_000.0, 0.22), (4000.0, 0.05)];
/// Variety's.
const VARIETY: &[(f64, f64)] = &[(38_000.0, 1.0), (9000.0, 0.2)];
/// Within this many units of the origin the climate turns mild.
const MILD: f64 = 22_000.0;
const CONTINENT: &[(f64, f64)] = &[(36000.0, 1.0), (11000.0, 0.45), (3000.0, 0.12)];
/// Where the great oceans are: a kilometre and more across, with hardly an
/// island in them. None near the origin.
const OCEAN: &[(f64, f64)] = &[(170_000.0, 1.0), (50_000.0, 0.2)];
const INLAND: f64 = 60_000.0;
/// How much further down their floor is, in units.
const OCEAN_DEEP: f64 = 600.0;
/// The deep sea floor, in units, and how much it rolls.
pub const OCEAN_FLOOR: f64 = -1100.0;
const FLOOR_ROLL: &[(f64, f64)] = &[(3000.0, 160.0), (700.0, 50.0)];
/// Within this many units of the origin it's always land.
const HOME: f64 = 6000.0;

/// How far out on a great ocean (x, z) is: 0 off them, 1 well out.
pub fn vastness(seed: u64, x: f64, z: f64) -> f64 {
    if calm(seed, x, z).is(Calm::NO_OCEAN) {
        return 0.0;
    }
    let home = (1.0 - (x * x + z * z) / (INLAND * INLAND)).max(0.0);
    smoothstep(
        0.1,
        0.26,
        fbm2(mix(seed ^ OCEAN_SALT), x, z, OCEAN) - 1.2 * home,
    )
}

/// Whether (x, z) is where the sea freezes over (not all of it does, near
/// the edge: see `iced`). The great oceans don't, however cold: ice drifts
/// on them.
pub fn icebound(seed: u64, x: f64, z: f64) -> bool {
    biome(seed, x, z).frozen() && vastness(seed, x, z) < 0.3
}

/// How far onto the ice (x, z), which is `icebound`, is: 0 at its edge, 1
/// where it's one whole sheet.
fn frost(seed: u64, x: f64, z: f64) -> f64 {
    let cold = (FREEZING - temperature(seed, x, z)) / 0.05;
    let sheltered = (0.3 - vastness(seed, x, z)) / 0.12;
    let wild = -city::urban(seed, x, z) / 0.05;
    cold.min(sheltered).min(wild).clamp(0.0, 1.0)
}

/// Whether there's ice on the sea at (x, z). Towards the edge of where it
/// freezes the sheet cracks, then breaks up into floes, smaller and further
/// apart the further out they are.
pub fn iced(seed: u64, x: f64, z: f64) -> bool {
    if !icebound(seed, x, z) {
        return false;
    }
    let frost = frost(seed, x, z);
    if frost >= 1.0 {
        return true;
    }
    // Big floes, and in what's open between them, small ones.
    let (part, off) = floe(mix(seed ^ FLOE_SALT), x, z, 620.0);
    let (bit, bit_off) = floe(mix(seed ^ FLOE_SALT ^ 1), x, z, 170.0);
    (frost > 0.25 + 0.55 * part && off > 45.0 * (1.0 - frost))
        || (frost > 0.03 + 0.95 * bit && bit_off > 8.0 + 14.0 * (1.0 - frost))
}

/// The floe (x, z) is in, where they're some `size` across: a number of its
/// own (0 to 1), and how far off its nearest side is.
fn floe(seed: u64, x: f64, z: f64, size: f64) -> (f64, f64) {
    let (cx, cz) = ((x / size).floor() as i64, (z / size).floor() as i64);
    let mut middles = [(0.0, 0.0, 0.0); 25];
    for (k, m) in middles.iter_mut().enumerate() {
        let (i, j) = (cx + k as i64 % 5 - 2, cz + k as i64 / 5 - 2);
        let h = hash2(seed, i, j);
        let part = |k: u32| (h >> (16 * k) & 0xffff) as f64 / 65535.0;
        *m = (
            (i as f64 + part(0)) * size - x,
            (j as f64 + part(1)) * size - z,
            part(2),
        );
    }
    let far = |m: &(f64, f64, f64)| m.0 * m.0 + m.1 * m.1;
    let own = *(middles.iter())
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .expect("there are some");
    let side = |m: &(f64, f64, f64)| {
        let (dx, dz) = (m.0 - own.0, m.1 - own.1);
        (far(m) - far(&own)) / (2.0 * (dx * dx + dz * dz).sqrt())
    };
    let off = (middles.iter().filter(|m| **m != own))
        .map(side)
        .fold(f64::MAX, f64::min);
    (own.2, off)
}

/// A great ocean, by what its water's like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ocean {
    Any,
    Cold,
    Warm,
}

impl Ocean {
    pub const ALL: [Ocean; 3] = [Ocean::Any, Ocean::Cold, Ocean::Warm];

    pub fn name(self) -> &'static str {
        match self {
            Ocean::Any => "ocean",
            Ocean::Cold => "cold-ocean",
            Ocean::Warm => "warm-ocean",
        }
    }

    /// The one (x, z) is well out on, if it is.
    pub fn at(seed: u64, x: f64, z: f64) -> Option<Ocean> {
        (vastness(seed, x, z) > 0.8).then(|| {
            if biome(seed, x, z).frozen() {
                Ocean::Cold
            } else if warm_water(seed, x, z) {
                Ocean::Warm
            } else {
                Ocean::Any
            }
        })
    }

    /// The nearest place to (x, z) well out on one like this.
    pub fn nearest(self, seed: u64, x: f64, z: f64) -> Option<(f64, f64)> {
        ring(x, z, |x, z| {
            Ocean::at(seed, x, z).is_some_and(|o| self == Ocean::Any || o == self)
                && oceanness(seed, x, z) > 0.99
        })
    }
}

/// How warm (1) or cold (-1) the water of the great ocean at (x, z) looks;
/// 0 for other seas.
pub fn water_warmth(seed: u64, x: f64, z: f64) -> f64 {
    let v = vastness(seed, x, z);
    if v <= 0.0 {
        return 0.0;
    }
    (climate(seed, x, z).0 / 0.2).clamp(-1.0, 1.0) * v
}

/// How much of an ocean (x, z) is: 0 on land, 1 out at sea.
pub fn oceanness(seed: u64, x: f64, z: f64) -> f64 {
    if calm(seed, x, z).is(Calm::INLAND) {
        return 0.0;
    }
    let c = fbm2(mix(seed ^ CONTINENT_SALT), x, z, CONTINENT);
    let home = (1.0 - (x * x + z * z) / (HOME * HOME)).max(0.0);
    let sea = |vast: f64| smoothstep(-0.12, -0.42, c - 0.95 * vast + home * 0.8);
    // Mostly it's the same however far out on a great ocean: all land even
    // well out on one, or all sea off them.
    if sea(1.0) == 0.0 {
        return 0.0;
    }
    if sea(0.0) == 1.0 {
        return 1.0;
    }
    sea(vastness(seed, x, z))
}

/// Whether all of the block round (x, z) is off the great oceans, and whether
/// it's all land (`calm.rs`).
pub(crate) fn is_inland(seed: u64, x: f64, z: f64) -> (bool, bool) {
    // (Nearer home there's only more land.)
    let vast = fbm2(mix(seed ^ OCEAN_SALT), x, z, OCEAN);
    let land = fbm2(mix(seed ^ CONTINENT_SALT), x, z, CONTINENT);
    let off = vast + const { sway(OCEAN) } < 0.1;
    (off, off && land - const { sway(CONTINENT) } > -0.12)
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
/// cliffs, shelving off into the oceans. (Ranges and cliffs fade out towards
/// the sea.)
fn land_relief(seed: u64, x: f64, z: f64, wild: f64) -> Relief {
    let sea = oceanness(seed, x, z);
    // In and round a city the land's gentler.
    let tamed = city::tamed(city::urban(seed, x, z));
    let mut out = if tamed < 1.0 {
        wild_relief(seed, x, z, wild * (1.0 - sea))
    } else {
        Relief::plain(0.0)
    };
    if tamed > 0.0 {
        let gentle = city::land(seed, x, z);
        out = Relief {
            height: out.height + (gentle - out.height) * tamed,
            carve: None,
            rock: out.rock && tamed < 0.5,
        };
    }
    if sea <= 0.0 {
        return out;
    }
    let land = out.height;
    let floor = OCEAN_FLOOR - OCEAN_DEEP * vastness(seed, x, z)
        + fbm2(mix(seed ^ FLOOR_SALT), x, z, FLOOR_ROLL);
    // Coasts shelve off: the land is pulled under, then down to the floor.
    out.height = land + (floor.min(land) - land) * sea;
    out.carve = None;
    out
}

/// The land as it is far from any city or sea.
fn wild_relief(seed: u64, x: f64, z: f64, wild: f64) -> Relief {
    let mut land = fbm2(seed, x, z, OCTAVES);
    if wild > 0.0 {
        land += relief::mountains(seed, x, z) * wild;
        relief::terrace(seed, x, z, land, wild, |x, z| {
            fbm2(seed, x, z, OCTAVES) + relief::mountains(seed, x, z) * wild
        })
    } else {
        Relief::plain(land)
    }
}

/// The first of `climate`'s two on its own.
pub fn temperature(seed: u64, x: f64, z: f64) -> f64 {
    let home = (1.0 - (x * x + z * z) / (MILD * MILD)).max(0.0);
    fbm2(mix(seed ^ TEMP_SALT), x, z, CLIMATE) * (1.0 - home * home)
}

/// Temperature and moisture at (x, z), each roughly -1..1.
pub fn climate(seed: u64, x: f64, z: f64) -> (f64, f64) {
    let home = (1.0 - (x * x + z * z) / (MILD * MILD)).max(0.0);
    let far = 1.0 - home * home;
    (
        fbm2(mix(seed ^ TEMP_SALT), x, z, CLIMATE) * far,
        fbm2(mix(seed ^ WET_SALT), x, z, CLIMATE) * far,
    )
}

/// What picks between biomes of the same climate, roughly -1..1.
fn variety(seed: u64, x: f64, z: f64) -> f64 {
    fbm2(mix(seed ^ VARIETY_SALT), x, z, VARIETY)
}

/// The biome by the climate alone, with clean borders: for what has to be
/// whole (ice on the water).
pub fn biome(seed: u64, x: f64, z: f64) -> Biome {
    if city::urban(seed, x, z) > 0.0 {
        return Biome::City;
    }
    let (t, m) = climate(seed, x, z);
    of_climate(t, m, variety(seed, x, z))
}

/// How far (in climate) biomes run into each other: their borders wander
/// by the first two, and by the last each stud there is of one or the
/// other by chance, evenly from all of one to all of the other.
const WANDER: [(f64, f64); 2] = [(1400.0, 0.012), (300.0, 0.008)];
const MINGLE: f64 = 0.012;

/// How far into a city (`city::urban`) the ground of what's round it goes.
const CITY_MINGLE: f64 = 0.03;

/// The biome as the ground and what grows on it have it: blended at the
/// borders.
pub fn blended(seed: u64, x: f64, z: f64) -> Biome {
    if let Some(b) = calm(seed, x, z).biome() {
        return b;
    }
    let urban = city::urban(seed, x, z);
    if urban > 0.0 {
        let h = hash2(seed ^ BLEND_SALT ^ 1, x.floor() as i64, z.floor() as i64);
        let part = |k: u32| (h >> (16 * k) & 0xffff) as f64 / 65535.0;
        if urban > CITY_MINGLE * part(0) * part(1) {
            return Biome::City;
        }
    }
    let (mut t, mut m) = climate(seed, x, z);
    let mut v = variety(seed, x, z);
    let s = mix(seed ^ BLEND_SALT);
    for (k, (size, by)) in WANDER.into_iter().enumerate() {
        let s = s.wrapping_add(2 * k as u64);
        t += by * gradient2(mix(s), x / size, z / size);
        let w = by * gradient2(mix(s + 1), x / size, z / size);
        m += w;
        v += w;
    }
    // (Even chances, less often far from the middle.)
    let h = hash2(s, x.floor() as i64, z.floor() as i64);
    let part = |k: u32| (h >> (16 * k) & 0xffff) as f64 / 65535.0;
    t += MINGLE * (part(0) - part(1));
    let by = MINGLE * (part(2) - part(3));
    m += by;
    v += by;
    of_climate(t, m, v)
}

/// The biome all of the block round (x, z) is, if it's one and no city
/// (`calm.rs`).
pub(crate) fn is_all(seed: u64, x: f64, z: f64) -> Option<Biome> {
    // How much the climate turns mild in a block.
    const MILDER: f64 = 0.01;
    const MIXED: f64 = WANDER[0].1 + WANDER[1].1 + MINGLE;
    let (t, m) = climate(seed, x, z);
    let v = variety(seed, x, z);
    let by = const { sway(CLIMATE) + MILDER + MIXED };
    let by_v = const { sway(VARIETY) + MIXED };
    of_climates((t - by, t + by), (m - by, m + by), (v - by_v, v + by_v))
}

/// The biome of all temperatures, moistures and varieties in these ranges, if
/// it's the same.
fn of_climates(t: (f64, f64), m: (f64, f64), v: (f64, f64)) -> Option<Biome> {
    // Everywhere `of_climate` tells two apart.
    const T: [f64; 6] = [-0.38, FREEZING, 0.08, 0.12, 0.15, 0.2];
    const M: [f64; 7] = [-0.16, -0.02, 0.04, 0.06, 0.1, 0.16, 0.24];
    const V: [f64; 4] = [-0.1, 0.06, 0.16, 0.24];
    // From one of those to the next it's all the same: one of each is enough.
    let each = |(lo, hi): (f64, f64), at: &'static [f64]| {
        let between = at.iter().copied().filter(move |a| (lo..=hi).contains(a));
        let between = between.flat_map(|a| [a, a + 1e-9]);
        std::iter::once(lo).chain(between).chain([hi])
    };
    let first = of_climate(t.0, m.0, v.0);
    let same =
        each(t, &T).all(|t| each(m, &M).all(|m| each(v, &V).all(|v| of_climate(t, m, v) == first)));
    same.then_some(first)
}

/// The nearest place to (x, z) well inside `want`, on land, looking out
/// some kilometres.
pub fn nearest(seed: u64, x: f64, z: f64, want: Biome) -> Option<(f64, f64)> {
    const IN: f64 = 1000.0;
    let is = |x: f64, z: f64| biome(seed, x, z) == want;
    ring(x, z, |x, z| {
        is(x, z)
            && is(x + IN, z)
            && is(x - IN, z)
            && is(x, z + IN)
            && is(x, z - IN)
            && oceanness(seed, x, z) < 0.1
    })
}

/// The first place that `is` what's wanted, looking round (x, z) further and
/// further out, some kilometres.
pub(crate) fn ring(x: f64, z: f64, is: impl Fn(f64, f64) -> bool) -> Option<(f64, f64)> {
    const STEP: f64 = 1500.0;
    (0..400i64).find_map(|r| {
        let far = r as f64 * STEP;
        let n = (r * 6).max(1);
        (0..n)
            .map(|k| {
                let a = k as f64 / n as f64 * std::f64::consts::TAU;
                (x + far * a.cos(), z + far * a.sin())
            })
            .find(|&(x, z)| is(x, z))
    })
}

/// Colder than this snow lies, and the sea freezes over.
const FREEZING: f64 = -0.2;

/// The biome of temperature `t`, moisture `m` and variety `v`.
fn of_climate(t: f64, m: f64, v: f64) -> Biome {
    if t < -0.38 {
        Biome::Arctic
    } else if t < FREEZING {
        if m > 0.04 { Biome::Taiga } else { Biome::Snowy }
    } else if t > 0.2 && m > 0.24 {
        Biome::Rainforest
    } else if t > 0.2 && m > 0.1 {
        Biome::Jungle
    } else if t > 0.15 && m < -0.02 {
        if v > 0.16 {
            Biome::Badlands
        } else {
            Biome::Desert
        }
    } else if t > 0.2 {
        Biome::Tropical
    } else if m > 0.16 && v > 0.24 {
        Biome::Magical
    } else if m > 0.06 {
        if v < -0.1 && t < 0.12 {
            Biome::Autumn
        } else {
            Biome::Forest
        }
    } else if m < -0.16 || (t > 0.08 && m < -0.02) {
        Biome::Steppe
    } else if v > 0.06 {
        Biome::Meadow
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
        return colour::ROCK;
    }
    match biome {
        Biome::Desert => {
            if depth < 2 * GRASS_DEPTH {
                colour::SAND
            } else {
                colour::SANDSTONE
            }
        }
        Biome::Badlands if depth < 2 * GRASS_DEPTH => colour::RED_SAND,
        _ if depth < GRASS_DEPTH => {
            if deep_sea {
                colour::SAND_GREEN
            } else if beach {
                if biome.frozen() && surface >= SEA_LEVEL {
                    colour::SNOW
                } else {
                    colour::SAND
                }
            } else {
                match biome {
                    b if b.frozen() => colour::SNOW,
                    Biome::Magical => colour::TURF_PALE,
                    Biome::Rainforest => colour::TURF_DARK,
                    Biome::Steppe => colour::TURF_DRY,
                    _ => colour::TURF,
                }
            }
        }
        _ => colour::SOIL,
    }
}

/// The top of a column whose surface is at `h` (bare `rock` or not), as
/// seen from far away.
pub fn top_colour(seed: u64, x: i64, z: i64, h: i64, rock: bool) -> Colour {
    if let Some(c) = super::volcano::top_colour(seed, x, z, h) {
        return c;
    }
    if h < SEA_LEVEL {
        return if iced(seed, x as f64, z as f64) {
            colour::ICE
        } else {
            colour::WATER
        };
    }
    let b = blended(seed, x as f64, z as f64);
    let rock = rock || h >= relief::ROCK_LINE;
    relief::top_colour(seed, b, x, z, h, rock).unwrap_or_else(|| ground(b, h, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Great oceans, cold and warm, are there to be found: big, open and
    /// deep, and none by home.
    #[test]
    fn ice_breaks_up_towards_its_edge() {
        // How much ice there is, by how far onto it.
        let mut seen = [(0, 0); 4];
        for i in 0..400 {
            for j in 0..400 {
                let (x, z) = (i as f64 * 1010.0 - 200_000.0, j as f64 * 1010.0 - 200_000.0);
                if !icebound(55, x, z) {
                    assert!(!iced(55, x, z));
                    continue;
                }
                let frost = frost(55, x, z);
                let part = &mut seen[(frost * 3.0) as usize];
                part.0 += iced(55, x, z) as u32;
                part.1 += 1;
            }
        }
        let share = seen.map(|(ice, all)| ice as f64 / all as f64);
        assert_eq!(share[3], 1.0, "{share:?}");
        assert!(share[0] > 0.02 && share[0] < 0.35, "{share:?}");
        assert!(share[1] > share[0] + 0.1, "{share:?}");
        assert!(share[2] > share[1] + 0.1, "{share:?}");
    }

    #[test]
    fn great_oceans_are_big_and_deep() {
        for seed in [1, 7, 55] {
            for want in Ocean::ALL {
                let (x, z) = want
                    .nearest(seed, 0.0, 0.0)
                    .unwrap_or_else(|| panic!("{seed} {want:?}"));
                assert!(x.hypot(z) > 0.5 * INLAND, "{seed}: {want:?} at {x} {z}");
                assert!(!icebound(seed, x, z));
                assert!(land_height(seed, x, z) < SEA_LEVEL as f64 - 1000.0);
            }
            // How much of the world, and how far across.
            let (mut wet, mut runs, mut was) = (0, 0, false);
            for i in 0..20_000 {
                let v = vastness(seed, (i % 2000) as f64 * 1000.0, (i / 2000) as f64 * 3e5) > 0.8;
                wet += v as u32;
                runs += (v && !was) as u32;
                was = v;
            }
            let part = wet as f64 / 20_000.0;
            let across = wet as f64 * 1000.0 / runs.max(1) as f64;
            assert!((0.08..0.4).contains(&part), "{seed}: {part}");
            assert!(across > 30_000.0, "{seed}: {across}");
        }
    }

    /// Every biome is there to be found, big enough to travel through, and
    /// home is mild.
    #[test]
    fn biomes_are_big_and_all_there() {
        for seed in [1, 7, 55] {
            assert!(!biome(seed, 0.0, 0.0).frozen() && !biome(seed, 0.0, 0.0).sandy());
            for b in Biome::ALL {
                assert_eq!(Biome::by_name(b.name()), Some(b));
                let (x, z) = nearest(seed, 0.0, 0.0, b).unwrap_or_else(|| panic!("{seed} {b:?}"));
                assert_eq!(biome(seed, x, z), b);
            }
            // Going straight on, how often the biome changes.
            let (mut changes, mut last) = (0, None);
            for i in 0..4000 {
                let now = biome(seed, i as f64 * 500.0, 70_000.0);
                changes += (last.is_some() && last != Some(now)) as u32;
                last = Some(now);
            }
            let mean = 2_000_000.0 / changes.max(1) as f64;
            assert!(mean > 7000.0, "{seed}: a new one every {mean}");
        }
    }
}
