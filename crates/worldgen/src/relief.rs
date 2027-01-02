//! Relief (§10): what makes the land wild away from home.
//!
//! - **Mountain ranges.** A slow noise marks where ranges rise; inside
//!   them, ridged noise (one less the size of a gradient noise, squared,
//!   over four octaves) lifts sharp ridges and peaks up to about 40 m
//!   above the land around. The ridges wander, the finer ones are lower on
//!   steep slopes, and water has cut gullies down those, which branch
//!   (`eroded`).
//! - **Cliffs.** In cliff country the land is cut into terraces: gently
//!   tilted shelves between near-vertical faces, at a height step that
//!   wanders between about 1.7 and 2.8 m. The faces follow the land's
//!   contours, wiggled by a small noise.
//! - **Overhangs.** Where cliffs are fully formed, some faces lean out:
//!   the shelf above runs on past the face as a lip a few courses thick,
//!   with the rock under it hollowed out down to the shelf below. A height
//!   field can't hold that, so each column can carry a band to leave
//!   open, which worldgen carves out like a cave (`Open`).
//! - **Arches.** Now and then, on level ground, a fin of rock stands up
//!   with a hole through it, carved the same way.
//!
//! None of it comes near the world's origin, so home stays gentle.
//!
//! Steep columns, cliff faces, lips and arches are rock, in bands of
//! colour (grey stone, or sandstone and reds in the desert). High up the
//! grass gives way to rock and then snow.

use super::biome::Biome;
use super::calm::{Calm, calm, sway};
use super::noise::{fbm2, floor, gradient2, gradient2_slope, hash2, mix, smoothstep};
use super::{COURSE, PLATE, SEA_LEVEL, STUD};
use brickstead_common::colour;
use brickstead_common::shape::Colour;

const RANGE_SALT: u64 = 0x2a96_0000_0000_0061;
const RIDGE_SALT: u64 = 0x21d6_0000_0000_0062;
const CLIFF_SALT: u64 = 0xc11f_0000_0000_0063;
const STEP_SALT: u64 = 0x57e9_0000_0000_0064;
const WARP_SALT: u64 = 0x3a49_0000_0000_0065;
const LIP_SALT: u64 = 0x1192_0000_0000_0066;
const ARCH_SALT: u64 = 0xa7c4_0000_0000_0067;
const LINE_SALT: u64 = 0x5e0a_0000_0000_0068;
const BEND_SALT: u64 = 0xbe4d_0000_0000_0069;
const GULLY_SALT: u64 = 0x6011_0000_0000_006a;
const FLOOR_SALT: u64 = 0xf100_0000_0000_006b;

/// Within this far of the origin the land stays as it was; past `WILD`
/// the relief is at full strength.
const HOME: f64 = 6500.0;
const WILD: f64 = 11000.0;

/// Where mountain ranges are: (wavelength, amplitude).
const RANGES: &[(f64, f64)] = &[(26000.0, 1.0), (9000.0, 0.4)];
/// Ridge octaves, and how high they'd be together with one more: what's finer
/// is `GULLIES`' to shape.
const RIDGES: [(f64, f64); 3] = [(5600.0, 1.0), (2600.0, 0.5), (1150.0, 0.25)];
const RIDGES_ALL: f64 = 1.87;
/// A range's foothills rise this much, and its peaks this much more.
const FOOTHILLS: f64 = 300.0;
const PEAKS: f64 = 4150.0;

/// Ridges are drawn aside by up to this much (units), over this far.
const BEND: f64 = 520.0;
const BEND_OVER: f64 = 2300.0;
/// Gullies: how far apart, and how far up and down from the middle they and
/// the spurs between them go, each running down the sides of those before.
const GULLIES: [(f64, f64); 4] = [(860.0, 118.0), (400.0, 54.0), (185.0, 24.0), (88.0, 10.0)];

/// Where cliff country is.
const CLIFFS: &[(f64, f64)] = &[(12000.0, 1.0), (4000.0, 0.4)];
/// The fraction of a terrace step that is its face, and how much the
/// shelf rises across the rest.
const FACE: f64 = 0.05;
const TILT: f64 = 0.18;
/// The fraction of a step a lip reaches out past its face.
const REACH: f64 = 0.11;
/// The furthest a lip reaches out from its face, in units.
const OUT: i64 = 100;
/// A lip's thickness, in units.
const LIP: f64 = (3 * COURSE) as f64;

/// Arches are planned one per cell this wide at most.
const ARCH: i64 = 2560;

/// Above this the ground is bare rock; above the snow line (which
/// wanders a little), snow. Nothing grows above the rock line.
pub const ROCK_LINE: i64 = 1150;
const SNOW_LINE: f64 = 1750.0;

/// A column of the natural land: its height, the band of it to leave
/// open under an overhang or through an arch, and whether it's bare rock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relief {
    pub height: f64,
    pub carve: Option<(f64, f64)>,
    pub rock: bool,
}

impl Relief {
    pub fn plain(height: f64) -> Self {
        Self {
            height,
            carve: None,
            rock: false,
        }
    }
}

/// How wild the land is at (x, z): 0 at home, 1 far from it.
pub fn wild(x: f64, z: f64) -> f64 {
    smoothstep(HOME * HOME, WILD * WILD, x * x + z * z)
}

/// How near a mountain range (x, z) is: over 0.08 they start to rise.
pub fn range(seed: u64, x: f64, z: f64) -> f64 {
    fbm2(mix(seed ^ RANGE_SALT), x, z, RANGES)
}

/// Whether there's no mountain range in the block round (x, z) (`calm.rs`).
pub(crate) fn is_low(seed: u64, x: f64, z: f64) -> bool {
    range(seed, x, z) + const { sway(RANGES) } < 0.08
}

/// Whether there are no cliffs in it.
pub(crate) fn is_gentle(seed: u64, x: f64, z: f64) -> bool {
    fbm2(mix(seed ^ CLIFF_SALT), x, z, CLIFFS) + const { sway(CLIFFS) } < 0.1
}

/// How much a mountain range lifts (x, z), at full wildness.
pub fn mountains(seed: u64, x: f64, z: f64) -> f64 {
    if calm(seed, x, z).is(Calm::NO_RANGE) {
        return 0.0;
    }
    let range = smoothstep(0.08, 0.42, range(seed, x, z));
    if range <= 0.0 {
        return 0.0;
    }
    let bend = |k: u64| {
        let s = mix((seed ^ BEND_SALT).wrapping_add(k));
        BEND * gradient2(s, x / BEND_OVER, z / BEND_OVER)
    };
    let (bx, bz) = (x + bend(0), z + bend(1));
    let total = RIDGES_ALL;
    let mut ridge = 0.05;
    // Which way it rises (how much in a unit, as it stands at its highest).
    let mut rise = (0.0, 0.0);
    // The same of the broad ones alone: that's where water runs to.
    let mut runs = (0.0, 0.0);
    for (i, &(wavelength, amplitude)) in RIDGES.iter().enumerate() {
        let (g, gx, gz) = gradient2_slope(
            mix((seed ^ RIDGE_SALT).wrapping_add(i as u64)),
            bx / wavelength,
            bz / wavelength,
        );
        let v = 1.0 - g.abs();
        // What's steep has been worn smooth.
        let worn = 1.0 / (1.0 + 0.5 * (rise.0 * rise.0 + rise.1 * rise.1));
        let amplitude_here = if i < 2 { amplitude } else { amplitude * worn };
        ridge += v * v * amplitude_here;
        let k = -2.0 * v * g.signum() * amplitude_here / wavelength * PEAKS;
        rise = (rise.0 + gx * k, rise.1 + gz * k);
        if i < 2 {
            runs = rise;
        }
    }
    let ridge = ridge / total;
    let slope = (rise.0 * rise.0 + rise.1 * rise.1).sqrt();
    // (The height goes with the ridge squared.)
    let steep = smoothstep(0.15, 1.0, slope * 2.0 * ridge / total);
    let worn = if steep > 0.0 {
        // Crests stay crests, and beds beds.
        let high = 2.0 * smoothstep(0.1, 0.6, ridge * ridge) - 1.0;
        eroded(seed, x, z, runs, steep, high)
    } else {
        0.0
    };
    range * (FOOTHILLS + PEAKS * ridge * ridge + worn)
}

/// How much water has taken and left at (x, z), on a slope that rises along
/// `up`, `steep` from 0 to 1, and `high` from -1 (a bed) to 1 (a crest).
///
/// After Rune Skovbo Johansen's erosion filter (written anew from his
/// description of it, 2026): furrows straight down the slope, then finer ones
/// down the sides of those and so on, which makes them branch. Where there's
/// no side to run down, as along crests and beds, the finer fade into what's
/// there already, so those stay whole.
fn eroded(seed: u64, x: f64, z: f64, up: (f64, f64), steep: f64, high: f64) -> f64 {
    let eased = |t: f64| 1.0 - (1.0 - t) * (1.0 - t);
    let (mut up, mut much) = (towards(up.0, up.1), eased(steep));
    let (mut at, mut out) = (high, 0.0);
    for (i, &(apart, rise)) in GULLIES.iter().enumerate() {
        if much < 0.01 {
            out += rise * (at - high);
            continue;
        }
        let along = (-up.1, up.0);
        let seed = mix((seed ^ GULLY_SALT).wrapping_add(i as u64));
        let (crest, side) = furrows(seed, x / apart, z / apart, along);
        at += (crest - at) * much;
        out += rise * (at - high);
        // How steep the sides are, as if they were even all the way: so
        // those that run down them are straight.
        let k = -side.signum() * 4.0 * rise / apart;
        up = towards(up.0 + along.0 * k, up.1 + along.1 * k);
        much = eased(much) * eased(side.abs());
    }
    out
}

/// That way, one long.
fn towards(x: f64, z: f64) -> (f64, f64) {
    let long = (x * x + z * z).sqrt().max(1e-9);
    (x / long, z / long)
}

/// Furrows a unit apart across `along`: from 1 on a crest to -1 in a bed, and
/// the same a quarter further on, which says how it falls. Each spot has some
/// of its own, and a place is a blend of those round it: so they run on into
/// each other, join and part as the slope turns.
fn furrows(seed: u64, x: f64, z: f64, along: (f64, f64)) -> (f64, f64) {
    let (cx, cz) = (floor(x).0, floor(z).0);
    let (mut cos, mut sin, mut weight) = (0.0, 0.0, 0.0);
    for dz in -1..=1 {
        for dx in -1..=1 {
            let h = hash2(seed, cx + dx, cz + dz);
            let part = |k: u32| (h >> k & 0xffff) as f64 / 65536.0;
            let ox = x - ((cx + dx) as f64 + part(0));
            let oz = z - ((cz + dz) as f64 + part(16));
            let near = 1.0 - (ox * ox + oz * oz);
            if near <= 0.0 {
                continue;
            }
            let near = near * near;
            let turn = ox * along.0 + oz * along.1 + part(32);
            cos += near * wave(turn + 0.25);
            sin += near * wave(turn);
            weight += near;
        }
    }
    // Where they cancel out there's a crest or a bed all the same, but for
    // right where nothing's left of them.
    let long = (cos * cos + sin * sin).sqrt() / weight.max(0.05);
    let k = (2.0 * long).min(1.0) / (long * weight.max(0.05)).max(1e-9);
    (cos * k, sin * k)
}

/// About the sine of so many turns (to 0.001), and the same everywhere.
fn wave(turns: f64) -> f64 {
    let t = turns - floor(turns + 0.5).1;
    let y = t * (8.0 - 16.0 * t.abs());
    y * (0.775 + 0.225 * y.abs())
}

/// The land at height `h` cut into terraces where it's cliff country,
/// with overhanging lips where cliffs are fully formed. `land` gives the
/// land's height, uncut, elsewhere.
pub fn terrace(
    seed: u64,
    x: f64,
    z: f64,
    h: f64,
    wild: f64,
    land: impl Fn(f64, f64) -> f64,
) -> Relief {
    if calm(seed, x, z).is(Calm::NO_CLIFFS) {
        return Relief::plain(h);
    }
    let country = smoothstep(0.1, 0.3, fbm2(mix(seed ^ CLIFF_SALT), x, z, CLIFFS)) * wild;
    if country <= 0.0 {
        return Relief::plain(h);
    }
    // The step at a point where the land's at `h`, and how many steps up
    // that is.
    let steps = |x: f64, z: f64, h: f64| {
        let step = 225.0 + 140.0 * gradient2(mix(seed ^ STEP_SALT), x / 9000.0, z / 9000.0);
        let warp = fbm2(mix(seed ^ WARP_SALT), x, z, &[(900.0, 0.35), (260.0, 0.12)]) * step;
        (step, (h + warp) / step)
    };
    let (step, t) = steps(x, z, h);
    let n = t.floor();
    let f = t - n;
    let base = n * step;
    // Shelves sit about where the land was.
    let lift = 0.35 * step;
    let shelf = |f: f64| base + lift + step * TILT * f / (1.0 - FACE);
    let terraced = if f < 1.0 - FACE {
        shelf(f)
    } else {
        base + lift + step * TILT + step * (1.0 - TILT) * (f - (1.0 - FACE)) / FACE
    };
    let mut out = Relief {
        height: h + (terraced - h) * country,
        carve: None,
        rock: country > 0.5 && f >= 1.0 - FACE,
    };
    // A lip: the shelf above reaching out over the one below.
    let lip = country >= 1.0
        && (1.0 - FACE - REACH..1.0 - FACE).contains(&f)
        && gradient2(mix(seed ^ LIP_SALT), x / 1800.0, z / 1800.0) > -0.05
        && {
            // Only where there's a face near for it to hang from, straight
            // uphill, and it's lip all the way there: a hilltop that comes
            // nearly up to the next shelf has none.
            let at = |dx: f64, dz: f64| steps(x + dx, z + dz, land(x + dx, z + dz)).1;
            let (gx, gz) = (at(5.0, 0.0) - t, at(0.0, 5.0) - t);
            let g = (gx * gx + gz * gz).sqrt().max(1e-12);
            (1..=OUT / STUD)
                .map(|k| (k * STUD) as f64)
                .map(|d| at(gx / g * d, gz / g * d) - n)
                .take_while(|&f| f >= 1.0 - FACE - REACH)
                .any(|f| f >= 1.0 - FACE)
        };
    if lip {
        let floor = shelf(f);
        let top = base + step + lift;
        if floor > (SEA_LEVEL + 2 * COURSE) as f64 && top - LIP - floor >= (3 * COURSE) as f64 {
            out = Relief {
                height: top,
                carve: Some((floor, top - LIP)),
                rock: true,
            };
        }
    }
    out
}

/// An arch's plan: its middle, whether it runs along x, its length,
/// thickness and height, and the ground it stands on.
struct Arch {
    x: f64,
    z: f64,
    along_x: bool,
    length: f64,
    thick: f64,
    high: f64,
}

fn arch_in(seed: u64, ax: i64, az: i64) -> Option<Arch> {
    let h = hash2(seed ^ ARCH_SALT, ax, az);
    if h % 100 >= 22 {
        return None;
    }
    let r = |k: u32, lo: i64, hi: i64| lo + ((h >> k) % (hi - lo) as u64) as i64;
    Some(Arch {
        x: (ax * ARCH + r(8, 700, ARCH - 700)) as f64,
        z: (az * ARCH + r(20, 700, ARCH - 700)) as f64,
        along_x: h >> 32 & 1 == 0,
        length: r(34, 380, 720) as f64,
        thick: r(44, 50, 90) as f64,
        high: r(52, 260, 420) as f64,
    })
}

/// The arch over (x, z), if one stands there: the column it makes of the
/// land at `h`. `land` gives the land's height elsewhere, to find level
/// ground for it.
pub fn arch(
    seed: u64,
    x: f64,
    z: f64,
    h: f64,
    wild: f64,
    land: impl Fn(f64, f64) -> f64,
) -> Option<Relief> {
    if wild < 1.0 {
        return None;
    }
    let (ax, az) = ((x as i64).div_euclid(ARCH), (z as i64).div_euclid(ARCH));
    let a = arch_in(seed, ax, az)?;
    let (u, v) = if a.along_x {
        (x - a.x, z - a.z)
    } else {
        (z - a.z, x - a.x)
    };
    let half = a.length / 2.0;
    let from_end = half - u.abs();
    if from_end < 0.0 {
        return None;
    }
    // Rounded ends: the fin narrows over its last thickness.
    let hw = a.thick / 2.0 * (0.4 + from_end / a.thick).min(1.0);
    if v.abs() > hw {
        return None;
    }
    // On level, dry ground only, in a land with room for it: desert and
    // cliff country, mostly.
    let samples = [
        (a.x, a.z),
        if a.along_x {
            (a.x - half, a.z)
        } else {
            (a.x, a.z - half)
        },
        if a.along_x {
            (a.x + half, a.z)
        } else {
            (a.x, a.z + half)
        },
        if a.along_x {
            (a.x, a.z - a.thick)
        } else {
            (a.x - a.thick, a.z)
        },
        if a.along_x {
            (a.x, a.z + a.thick)
        } else {
            (a.x + a.thick, a.z)
        },
    ];
    let heights: Vec<f64> = samples.iter().map(|&(x, z)| land(x, z)).collect();
    let lo = heights.iter().copied().fold(f64::MAX, f64::min);
    let hi = heights.iter().copied().fold(f64::MIN, f64::max);
    if hi - lo > 100.0 || lo < (SEA_LEVEL + 3 * COURSE) as f64 {
        return None;
    }
    let by_city = |x: f64, z: f64| super::city::tamed(super::city::urban(seed, x, z)) > 0.0;
    if by_city(a.x, a.z) || by_city(a.x + half, a.z + half) || by_city(a.x - half, a.z - half) {
        return None;
    }
    if super::volcano::covers(
        seed,
        ((a.x - half) as i64 - 200, (a.x + half) as i64 + 200),
        ((a.z - half) as i64 - 200, (a.z + half) as i64 + 200),
        0,
    ) {
        return None;
    }
    let g = lo;
    // Full height a fifth of the way in from each end; a rounded top.
    let rise = (0.6 + 0.4 * from_end / (0.2 * a.length)).min(1.0);
    let across = v / (a.thick / 2.0);
    let top = g + a.high * rise - 20.0 * across * across;
    let height = h.max(top);
    // The hole: a parabola over the middle, its apex well under the top.
    let span = 0.32 * a.length;
    let carve = (u.abs() < span).then(|| {
        let k = u / span;
        (h, g + (a.high - 80.0) * (1.0 - k * k))
    });
    let carve = carve.filter(|&(lo, hi)| hi - lo >= (2 * COURSE) as f64);
    Some(Relief {
        height,
        carve,
        rock: true,
    })
}

/// The snow line at (x, z).
fn snow_line(seed: u64, x: i64, z: i64) -> f64 {
    SNOW_LINE + 160.0 * gradient2(mix(seed ^ LINE_SALT), x as f64 / 2200.0, z as f64 / 2200.0)
}

/// Bands of rock, tilted a little: the colour of rock at `(x, y, z)`.
pub fn strata(biome: Biome, x: i64, y: i64, z: i64) -> Colour {
    let band = (y + (x * 3 + z * 5).div_euclid(64)).div_euclid(2 * COURSE);
    let pick = mix(band as u64 ^ 0x5717_a7a0) % 16;
    if biome == Biome::Badlands {
        match pick {
            0..6 => colour::RED_SAND,
            6..9 => colour::REDDISH_BROWN,
            9..12 => colour::ORANGE,
            12..14 => colour::SANDSTONE,
            14 => colour::CREAM,
            _ => colour::DARK_RED,
        }
    } else if biome == Biome::Desert {
        match pick {
            0..6 => colour::SANDSTONE,
            6..10 => colour::DARK_TAN,
            10..13 => colour::SAND,
            13..15 => colour::REDDISH_BROWN,
            _ => colour::ORANGE,
        }
    } else {
        match pick {
            0..10 => colour::ROCK,
            10..14 => colour::ROCK_LIGHT,
            _ => colour::SOIL,
        }
    }
}

/// The ground a piece is part of: its column's surface, how far below
/// it the piece's top is, whether the column is rock (a cliff, a lip, an
/// arch, or steep), and how steep it is (the most it differs from a
/// neighbouring column, in units).
#[derive(Clone, Copy, Debug)]
pub struct Ground {
    pub surface: i64,
    pub depth: i64,
    pub rocky: bool,
    pub steep: i64,
}

/// What the ground looks like up high and on rocky columns: rock in
/// bands, or snow on top. `y` is the piece's bottom. None leaves the
/// biome's ground.
pub fn paint(seed: u64, biome: Biome, x: i64, y: i64, z: i64, g: Ground) -> Option<Colour> {
    if g.depth >= super::DIRT_DEPTH || g.surface < SEA_LEVEL + super::BEACH_HEIGHT {
        return None;
    }
    let high = g.surface >= ROCK_LINE;
    if !g.rocky && !high {
        return None;
    }
    // Snow lies on the tops, but slides off faces; the higher, the
    // steeper the slopes it covers.
    let line = snow_line(seed, x, z) + if biome.sandy() { 700.0 } else { 0.0 };
    let above = g.surface as f64 - line;
    let holds = (3 * COURSE) as f64 + (above / 8.0).clamp(0.0, (6 * COURSE) as f64);
    let snowy = (biome.frozen() || above >= 0.0) && (g.steep as f64) <= holds;
    if snowy && g.depth < super::GRASS_DEPTH {
        return Some(colour::SNOW);
    }
    if biome.frozen() && !g.rocky {
        return None;
    }
    // On level ground the bands would lie open as rings and swirls: it's
    // strewn with one stone and another instead.
    if (0..COURSE).contains(&g.steep) && g.depth < super::GRASS_DEPTH {
        let blot = fbm2(
            mix(seed ^ FLOOR_SALT),
            x as f64,
            z as f64,
            &[(420.0, 1.0), (110.0, 0.6)],
        );
        return Some(if biome.sandy() {
            strata(biome, 0, if blot > 0.15 { 0 } else { 2 * COURSE }, 0)
        } else if blot > 0.3 {
            colour::ROCK_LIGHT
        } else {
            colour::ROCK
        });
    }
    Some(strata(biome, x, y, z))
}

/// The top colour of a column far away, if it's rock or snow.
pub fn top_colour(seed: u64, biome: Biome, x: i64, z: i64, h: i64, rock: bool) -> Option<Colour> {
    let g = Ground {
        surface: h,
        depth: 0,
        rocky: rock,
        steep: 0,
    };
    paint(seed, biome, x, h - PLATE, z, g)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long a point's height takes, one after the other along rows as
    /// sections ask for them, and far apart as far terrain does: `cargo test
    /// --release -p brickstead-worldgen -- --ignored --nocapture
    /// what_mountains_cost`.
    #[test]
    #[ignore]
    fn what_mountains_cost() {
        let all = (0..400).flat_map(|i| (0..400).map(move |k| (i, k)));
        let middle = (all.clone())
            .map(|(i, k)| ((i * 997) as f64, (k * 991) as f64))
            .max_by(|a, b| range(1, a.0, a.1).total_cmp(&range(1, b.0, b.1)))
            .expect("some");
        for apart in [10.0, 160.0] {
            let t = std::time::Instant::now();
            let sum: f64 = (all.clone())
                .map(|(i, k)| {
                    mountains(1, middle.0 + i as f64 * apart, middle.1 + k as f64 * apart)
                })
                .sum();
            let each = t.elapsed().as_nanos() / 160_000;
            println!("{apart} units apart: {each} ns each ({sum:.0}) at {middle:?}");
        }
    }
}
