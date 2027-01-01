//! What's under the ground (§10): caves, caverns (some full of glowing
//! crystals), old mines, and far down in the basalt of the deep layers,
//! great caverns with lakes of lava.
//!
//! Everything here is a list of hollows, planned per coarse cell from the
//! cell's hash, so any section can ask which hollows reach it without
//! generating its neighbours. Terrain leaves out every plate cell (one
//! stud by one plate) whose middle is inside a hollow. Natural hollows
//! stay `ROOF` under the surface, so nothing on top loses its footing;
//! only cave mouths and a mine's stairway break out into the open, and
//! structure cells over them are kept clear.
//!
//! Things inside (mine timbers, lamps, rails, carts, chests, crystals,
//! stalagmites) are placed on floors found by asking the same hollows, and
//! only where every cell they fill is open and the cells under them solid.

mod carver;
mod caves;
mod drip;
mod furnish;
mod hollow;
mod mine;
mod network;
#[cfg(test)]
mod survey;
#[cfg(test)]
mod tests;

pub use carver::{Carver, ore};
pub use furnish::for_each;
pub use hollow::Hollow;
pub(crate) use hollow::TUBE_WOBBLE;
pub use mine::{Mine, mine};

use caves::{SUNKEN_REACH, cavern, caves, cuts_river, found, mouth, sea_mouth, sunken, under_sea};
use hollow::{Cavern, Kind, LOBES};
use mine::{may_have_mine, mine_cells};

use brickstead_common::water::Fluid;
use std::sync::Arc;

use glam::{DVec2, DVec3, I64Vec3};

use super::features::{Build, Piece};
use super::kept::Kept;
use super::noise::{Upright, chance, gradient2, hash2, mix, range, rnd};
use super::structures::{CELL, Shapes};
use super::{BEACH_HEIGHT, COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::Colour;

/// Natural hollows keep at least this much ground over them.
pub const ROOF: i64 = 60;
/// Caves and caverns are planned on cells this wide.
const CAVE: i64 = 1280;
/// Mines are planned on cells this wide (a whole number of structure
/// cells).
const MINE: i64 = 2560;
/// Corridors are this many studs wide and units tall.
const WIDE: i64 = 6;
const TALL: i64 = 64;
/// How deep under the lowest ground nearby a mine's corridors run.
const MINE_DEPTH: i64 = 400;
/// The mine cell by spawn that always has a mine (south-west of the
/// origin, clear of the town cell by spawn).
pub const HOME_MINE: (i64, i64) = (-1, -1);
/// Out of 100 mine cells, how many have a mine (`HOME_MINE` always does).
const MINE_CHANCE: u64 = 30;

const CAVE_SALT: u64 = 0xca7e_0000_0000_0031;
const FLOOD_SALT: u64 = 0xf100_d000_0000_0073;
const MINE_SALT: u64 = 0x313e_0000_0000_0032;
const ORE_SALT: u64 = 0x07e5_0000_0000_0033;

/// Sixteen headings around a circle, as (x, z), so worms turn without
/// trigonometry (which isn't bit-identical across platforms).
const H: f64 = std::f64::consts::FRAC_1_SQRT_2;
pub(crate) const HEADINGS: [(f64, f64); 16] = [
    (1.0, 0.0),
    (0.92388, 0.38268),
    (H, H),
    (0.38268, 0.92388),
    (0.0, 1.0),
    (-0.38268, 0.92388),
    (-H, H),
    (-0.92388, 0.38268),
    (-1.0, 0.0),
    (-0.92388, -0.38268),
    (-H, -H),
    (-0.38268, -0.92388),
    (0.0, -1.0),
    (0.38268, -0.92388),
    (H, -H),
    (0.92388, -0.38268),
];

/// Whether structure cell (cx, cz) must stay clear for a mine's way in.
pub fn reserved(wg: &WorldGen, cx: i64, cz: i64) -> bool {
    let (x0, z0) = (cx * CELL, cz * CELL);
    // Cave mouths, with room round them for what stands nearby.
    let (ax, az) = ((x0 - CAVE).div_euclid(CAVE), (z0 - CAVE).div_euclid(CAVE));
    for kz in az..=az + 2 {
        for kx in ax..=ax + 2 {
            let open = caves(wg, kx, kz).iter().any(|h| {
                (h.roofless || h.wet)
                    && h.overlaps((x0 - 80, x0 + CELL + 80), (z0 - 80, z0 + CELL + 80))
                    && (h.roofless || h.breaks_seabed(wg, (x0, z0)))
            });
            if open {
                return true;
            }
        }
    }
    let (mx, mz) = (x0.div_euclid(MINE), z0.div_euclid(MINE));
    if !may_have_mine(wg, mx, mz) {
        return false;
    }
    mine(wg, mx, mz).as_ref().as_ref().is_some_and(|m| {
        let (a, b, c, d) = m.entrance;
        a < x0 + CELL && c > x0 && b < z0 + CELL && d > z0
    })
}

/// Every hollow that reaches into x0..x1, z0..z1.
pub fn hollows(wg: &WorldGen, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let mut out = Vec::new();
    let (cx0, cx1) = ((x.0 - CAVE).div_euclid(CAVE), (x.1 + CAVE).div_euclid(CAVE));
    let (cz0, cz1) = ((z.0 - CAVE).div_euclid(CAVE), (z.1 + CAVE).div_euclid(CAVE));
    for cz in cz0..=cz1 {
        for cx in cx0..=cx1 {
            out.extend(
                caves(wg, cx, cz)
                    .iter()
                    .filter(|h| h.overlaps(x, z))
                    .cloned(),
            );
        }
    }
    for (mx, mz) in mine_cells(x, z) {
        if let Some(m) = mine(wg, mx, mz).as_ref() {
            out.extend(m.hollows.iter().filter(|h| h.overlaps(x, z)).cloned());
        }
    }
    out.extend(super::city::hollows(wg.seed, x, z));
    out.extend(super::roads::hollows(wg.seed, x, z));
    out.extend(super::railways::hollows(wg.seed, x, z));
    out.extend(super::realms::chimneys_above(wg, x, z));
    out
}

/// The caves that reach into x0..x1, z0..z1, and nothing else.
pub(crate) fn caves_in(wg: &WorldGen, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let cells = |(a, b): (i64, i64)| (a - CAVE).div_euclid(CAVE)..=(b + CAVE).div_euclid(CAVE);
    let mut out = Vec::new();
    for (cx, cz) in cells(z).flat_map(|cz| cells(x).map(move |cx| (cx, cz))) {
        out.extend(
            caves(wg, cx, cz)
                .iter()
                .filter(|h| h.overlaps(x, z))
                .cloned(),
        );
    }
    out
}
