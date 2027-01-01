//! Ground cover (§10.2): grass, short and tall, and a wild flower here
//! and there, over all the land that's turf. Unlike structures it's
//! planned a stud column at a time, in drifts that a noise field makes
//! thick or thin, wherever nothing else stands.
//!
//! Each tuft is a brick like any other, not natural: it stands on the stud
//! under it. It's soft (`BrickShape::is_soft`), so it's walked through and
//! built over, and is gone when the ground under it is.

use glam::I64Vec3;

use super::biome::Biome;
use super::columns::Heights;
use super::noise::{fbm2, hash2};
use super::structures::CELL;
use super::{BEACH_HEIGHT, COURSE, PLATE, SEA_LEVEL, SIZE, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::lattice::WorldBox;
use brickstead_common::shape::{Colour, ShapeId};

const SALT: u64 = 0x67a5_5000_0000_0077;
/// How high the highest of it stands, in units.
pub(super) const HEIGHT: i64 = 3 * COURSE;

/// Round where everyone starts (the origin) it's left clear this far.
const CLEARING: i64 = 4 * STUD;

/// What grows in a biome: how many of a thousand columns have some where
/// it's of middling thickness, how many more or fewer in the thickest and
/// thinnest drifts, how many of a hundred are flowers, and its colours.
struct Growth {
    mean: f64,
    vary: f64,
    flowers: u64,
    greens: &'static [Colour],
}

fn growth(b: Biome) -> Growth {
    const GREENS: &[Colour] = &[colour::GREEN, colour::GREEN, colour::DARK_GREEN];
    let (mean, vary, flowers, greens): (f64, f64, u64, &[Colour]) = match b {
        Biome::City => (30.0, 120.0, 8, GREENS),
        Biome::Temperate => (75.0, 290.0, 5, GREENS),
        Biome::Forest => (45.0, 200.0, 2, &[colour::GREEN, colour::DARK_GREEN]),
        Biome::Jungle => (70.0, 200.0, 3, GREENS),
        Biome::Rainforest => (60.0, 160.0, 1, &[colour::DARK_GREEN, colour::GREEN]),
        Biome::Tropical => (60.0, 260.0, 4, GREENS),
        Biome::Magical => (45.0, 220.0, 8, &[colour::SAND_GREEN, colour::TEAL]),
        Biome::Snowy => (5.0, 25.0, 0, &[colour::DARK_TAN]),
        Biome::Desert | Biome::Badlands => (3.0, 16.0, 0, &[colour::DARK_TAN, colour::TAN]),
        Biome::Arctic => (0.0, 0.0, 0, &[colour::DARK_TAN]),
        Biome::Taiga => (12.0, 60.0, 0, &[colour::DARK_GREEN, colour::DARK_TAN]),
        Biome::Autumn => (
            60.0,
            200.0,
            2,
            &[colour::DARK_TAN, colour::ORANGE, colour::GREEN],
        ),
        Biome::Meadow => (125.0, 200.0, 38, GREENS),
        Biome::Steppe => (
            170.0,
            200.0,
            1,
            &[
                colour::DARK_TAN,
                colour::TAN,
                colour::YELLOW,
                colour::DARK_TAN,
            ],
        ),
    };
    Growth {
        mean,
        vary,
        flowers,
        greens,
    }
}

/// Every tuft standing in the section at `origin`, clear of `stands` (what
/// structures and roads build), where `open(x, y, z)` (a plate cell, in
/// studs and plates) doesn't say there's a hole for ground.
pub(super) fn for_each(
    wg: &WorldGen,
    heights: &Heights,
    origin: I64Vec3,
    stands: &[WorldBox],
    open: impl Fn(i64, i64, i64) -> bool,
    mut emit: impl FnMut(I64Vec3, ShapeId, Colour),
) {
    for cz in 0..SIZE / CELL {
        for cx in 0..SIZE / CELL {
            let (x0, z0) = (origin.x + cx * CELL, origin.z + cz * CELL);
            let (xs, zs) = ((x0, x0 + CELL), (z0, z0 + CELL));
            if super::underground::reserved(wg, x0.div_euclid(CELL), z0.div_euclid(CELL))
                || super::towns::covers(wg.seed, xs, zs)
                || super::volcano::covers(wg.seed, xs, zs, 0)
            {
                continue;
            }
            let near: Vec<&WorldBox> = stands
                .iter()
                .filter(|b| b.min.x < xs.1 && b.max.x > xs.0 && b.min.z < zs.1 && b.max.z > zs.0)
                .collect();
            for z in (zs.0..zs.1).step_by(STUD as usize) {
                for x in (xs.0..xs.1).step_by(STUD as usize) {
                    if let Some((p, shape, c)) = tuft(wg, heights, x, z)
                        && (origin.y..origin.y + SIZE).contains(&p.y)
                        && !open(x / STUD, p.y / PLATE - 1, z / STUD)
                        && !near.iter().any(|b| {
                            let lo = p;
                            let hi = p + I64Vec3::new(STUD, HEIGHT, STUD);
                            b.min.cmplt(hi).all() && b.max.cmpgt(lo).all()
                        })
                        && super::roads::paving(wg.seed, x, z).is_none()
                        && super::railways::paving(wg.seed, x, z).is_none()
                    {
                        emit(p, shape, c);
                    }
                }
            }
        }
    }
}

/// What grows on the column at (x, z), if anything does and nothing is in
/// its way.
fn tuft(wg: &WorldGen, heights: &Heights, x: i64, z: i64) -> Option<(I64Vec3, ShapeId, Colour)> {
    let h = hash2(wg.seed ^ SALT, x / STUD, z / STUD);
    let roll = (h % 1000) as f64;
    // Most columns have none however thick it is.
    if roll >= 250.0 || (x.abs() < CLEARING && z.abs() < CLEARING) {
        return None;
    }
    let surface = heights.at(x, z);
    let top = (surface + PLATE / 2).div_euclid(PLATE) * PLATE;
    if !(SEA_LEVEL + BEACH_HEIGHT..super::relief::ROCK_LINE).contains(&surface)
        || heights.water_at(x, z) > surface
        || heights.rocky_at(x, z).0
        || heights.built_at(x, z)
    {
        return None;
    }
    let biome = heights.biome_at(x, z);
    let g = growth(biome);
    let drift = fbm2(
        wg.seed ^ SALT,
        x as f64,
        z as f64,
        &[(700.0, 1.0), (170.0, 0.5)],
    );
    if roll >= g.mean + g.vary * drift {
        return None;
    }
    let r = h >> 20;
    let shape;
    let c;
    if r % 100 < g.flowers {
        shape = if r >> 8 & 1 == 0 {
            "flower_tall"
        } else {
            "tulip"
        };
        // One colour or two to a meadow.
        let bed = hash2(wg.seed ^ SALT, x.div_euclid(900), z.div_euclid(900));
        const PETALS: [Colour; 7] = [
            colour::RED,
            colour::YELLOW,
            colour::WHITE,
            colour::PINK,
            colour::LAVENDER,
            colour::ORANGE,
            colour::MEDIUM_BLUE,
        ];
        c = PETALS[((bed + (r >> 9 & 1)) % 7) as usize];
    } else {
        // Tall in the thick of a drift.
        let steppe = biome == Biome::Steppe;
        let tall = (steppe || drift > 0.22) && r >> 8 & 3 != 0 || r >> 8 & 15 == 0;
        shape = if tall { "grass_tall" } else { "grass_short" };
        c = g.greens[((r >> 12) % g.greens.len() as u64) as usize];
    }
    Some((I64Vec3::new(x, top, z), wg.structures.get(shape), c))
}
