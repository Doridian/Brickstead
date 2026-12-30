//! Settlements (§10): magical towns, science stations, holiday resorts,
//! villages, castles, airstrips and harbours. (Cities are a biome: see `city`, which
//! builds some of its things with what's here.)
//!
//! At most one per town cell, picked by the cell's hash and the biome at
//! its middle, on a square of land flattened to one height that eases
//! back into the hills around it. The cell at the origin always has one.
//! Everything is planned from the cell alone, so any section can ask
//! which town reaches it, and the whole plan is worked out only once.

use std::sync::Arc;

use glam::I64Vec3;

use super::biome::{self, Biome};
use super::features::{Build, Piece, palm, treasure};
use super::harbour::{self, Docks, Frame, Trade};
use super::kept::{Kept, Latest};
use super::lighthouses::Pier;
use super::noise::{hash2, pick, range, rnd};
use super::underground::Hollow;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::shape::Colour;

mod airstrip;
mod castle;
mod magic;
mod parts;
mod paved;
mod quay;
mod site;
mod village;

use airstrip::*;
pub(crate) use magic::*;
pub(crate) use parts::*;
use paved::*;
use quay::*;
use site::*;
use village::*;

/// Towns are planned on cells this wide.
pub const TOWN: i64 = 3840;
/// How far round a town the land eases back to its own height.
pub(super) const FALL: i64 = 320;
/// Out of 100 cells, how many have a town.
const CHANCE: u64 = 30;
const SALT: u64 = 0x7a1e_0000_0000_0041;
/// One storey: six courses of wall and a two-plate floor.
pub(super) const STOREY: i64 = 6 * COURSE + 2 * PLATE;
/// Tile footprints, largest first.
pub(crate) const TILES: &[(i64, i64)] = &[(4, 4), (2, 4), (4, 2), (2, 2), (1, 2), (2, 1), (1, 1)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Not a town: where a road runs on into a city's streets (`roads`).
    City,
    Magic,
    Station,
    Resort,
    Village,
    Castle,
    /// A runway in the country, with a hangar.
    Airstrip,
    /// Houses along a quay, and jetties out from it.
    Harbour,
}

#[derive(Clone, Debug)]
pub struct Town {
    pub kind: Kind,
    /// The flattened square, in units, and its ground height.
    pub x0: i64,
    pub z0: i64,
    pub size: i64,
    pub ground: i64,
    /// The biome at its middle, for its style.
    biome: Biome,
    seed: u64,
    /// How far the square's cut off at its corners (studs): low x and z,
    /// high x and low z, low x and high z, high x and z.
    cut: [i64; 4],
    /// A harbour's docks, out in the sea off the square.
    docks: Option<(Frame, Arc<Pier>)>,
}

/// How many studs out to sea a harbour's jetties may go.
const OUT: i64 = 48;

static TOWNS: Kept<Arc<Option<Town>>> = Kept::new(1 << 13);
static PIECES: Kept<Arc<Vec<Piece>>> = Kept::new(256);
static TOPS: Kept<i64> = Kept::new(1024);
thread_local! {
    static LAST_TOWNS: Latest<Arc<Option<Town>>> = const { Latest::new() };
}

pub(crate) fn may_have_town(seed: u64, tx: i64, tz: i64) -> bool {
    (tx, tz) == (0, 0) || hash2(seed ^ SALT, tx, tz) % 100 < CHANCE
}

/// The town in town cell (tx, tz), if there is one.
pub fn town(seed: u64, tx: i64, tz: i64) -> Arc<Option<Town>> {
    if !may_have_town(seed, tx, tz) {
        return Arc::new(None);
    }
    TOWNS.get_near(&LAST_TOWNS, (seed, tx, tz), || Arc::new(plan(seed, tx, tz)))
}

/// How far (x, z) is outside the square, in units (0 inside).
fn outside(t: &Town, x: f64, z: f64) -> f64 {
    let dx = (t.x0 as f64 - x).max(x - (t.x0 + t.size) as f64).max(0.0);
    let dz = (t.z0 as f64 - z).max(z - (t.z0 + t.size) as f64).max(0.0);
    dx.max(dz)
}

/// The same of what's flattened: a corner that's cut off isn't.
fn uneven(t: &Town, x: f64, z: f64) -> f64 {
    let d = outside(t, x, z);
    if t.cut == [0; 4] || d >= FALL as f64 {
        return d;
    }
    let (a, b) = (x - t.x0 as f64, z - t.z0 as f64);
    let (c, e) = (t.size as f64 - a, t.size as f64 - b);
    let off = |k: usize, sum: f64| {
        let cut = (t.cut[k] * STUD) as f64;
        if cut > 0.0 {
            (cut - sum) * std::f64::consts::FRAC_1_SQRT_2
        } else {
            0.0
        }
    };
    d.max(off(0, a + b))
        .max(off(1, c + b))
        .max(off(2, a + e))
        .max(off(3, c + e))
}

/// What's been dug or raised in a town at (x, z): how high the land is
/// there, and the level of the water over it if there's any.
pub(super) fn dug(seed: u64, x: i64, z: i64) -> Option<(i64, Option<i64>)> {
    let town = at(seed, x, z, false)?;
    let t = town.as_ref().as_ref()?;
    match t.kind {
        Kind::Castle => castle::land(seed, t, x, z),
        _ => None,
    }
}

/// The land's height at (x, z) given its natural height: flattened under
/// a town and eased back to its own around it.
pub fn flatten(seed: u64, x: f64, z: f64, natural: f64) -> f64 {
    let (tx, tz) = (
        (x.floor() as i64).div_euclid(TOWN),
        (z.floor() as i64).div_euclid(TOWN),
    );
    if !may_have_town(seed, tx, tz) {
        return natural;
    }
    let town = town(seed, tx, tz);
    let Some(t) = town.as_ref() else {
        return natural;
    };
    let d = uneven(t, x, z);
    // (A quay's a wall, with the sea right by it.)
    if d >= FALL as f64 || d > 0.0 && t.at_sea(x.floor() as i64, z.floor() as i64) {
        return natural;
    }
    let k = d / FALL as f64;
    let k = k * k * (3.0 - 2.0 * k);
    t.ground as f64 + (natural - t.ground as f64) * k
}

/// The town whose square (with its eased edge, if `edge`) holds (x, z).
pub fn at(seed: u64, x: i64, z: i64, edge: bool) -> Option<Arc<Option<Town>>> {
    let (tx, tz) = (x.div_euclid(TOWN), z.div_euclid(TOWN));
    if !may_have_town(seed, tx, tz) {
        return None;
    }
    let town = town(seed, tx, tz);
    let t = town.as_ref().as_ref()?;
    let reach = if edge { FALL as f64 } else { 0.0 };
    (outside(t, x as f64, z as f64) <= reach).then(|| town.clone())
}

/// Whether any town square (with its eased edge) overlaps x0..x1, z0..z1.
pub fn covers(seed: u64, (x0, x1): (i64, i64), (z0, z1): (i64, i64)) -> bool {
    // A square and its edge lie inside its cell.
    for tz in z0.div_euclid(TOWN)..=(z1 - 1).div_euclid(TOWN) {
        for tx in x0.div_euclid(TOWN)..=(x1 - 1).div_euclid(TOWN) {
            if !may_have_town(seed, tx, tz) {
                continue;
            }
            if let Some(t) = town(seed, tx, tz).as_ref() {
                let (a, b) = (t.x0 - FALL, t.x0 + t.size + FALL);
                let (c, d) = (t.z0 - FALL, t.z0 + t.size + FALL);
                if a < x1 && b > x0 && c < z1 && d > z0 || t.meets((x0, x1), (z0, z1)) {
                    return true;
                }
            }
        }
    }
    false
}

/// Every town piece overlapping the region.
pub fn for_each(
    wg: &WorldGen,
    x: (i64, i64),
    y: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(Piece),
) {
    let s = &wg.structures;
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            let town = town(wg.seed, tx, tz);
            let Some(t) = town.as_ref() else {
                continue;
            };
            if !t.meets(x, z) {
                continue;
            }
            let pieces = PIECES.get((wg.seed, tx, tz), || Arc::new(build(wg, t)));
            for &(p, shape, o, c) in pieces.iter() {
                let size = s.size(shape, o);
                let hits = p.x < x.1
                    && p.x + size.x as i64 > x.0
                    && p.z < z.1
                    && p.z + size.z as i64 > z.0
                    && p.y < y.1
                    && p.y + size.y as i64 > y.0;
                if hits {
                    emit((p, shape, o, c));
                }
            }
        }
    }
}

/// The boats tied up at the harbours that reach into an area (units), and the
/// jets in airstrips' hangars.
pub fn berths(
    wg: &WorldGen,
    reg: &brickstead_common::shape::ShapeRegistry,
    x: (i64, i64),
    z: (i64, i64),
) -> Vec<harbour::Berth> {
    let mut out = Vec::new();
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            let town = town(wg.seed, tx, tz);
            let Some(t) = town.as_ref().as_ref().filter(|t| t.meets(x, z)) else {
                continue;
            };
            if let Some((_, docks)) = &t.docks {
                out.extend(docks.docks(wg.seed).berths(wg, reg));
            }
            if t.kind == Kind::Airstrip {
                out.extend(parked(reg, t));
            }
        }
    }
    out
}

/// The docks of harbours that reach into an area (units).
pub(super) fn each_pier(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(&Pier)) {
    // (They may go out past the cell of their town.)
    let cells =
        |(a, b): (i64, i64)| (a - OUT * STUD).div_euclid(TOWN)..=(b + OUT * STUD).div_euclid(TOWN);
    for tz in cells(z) {
        for tx in cells(x) {
            let town = town(seed, tx, tz);
            if let Some(t) = town.as_ref()
                && let Some((_, pier)) = t.docks.as_ref().filter(|_| t.meets(x, z))
            {
                f(pier);
            }
        }
    }
}

/// Where harbours in an area may have a lighthouse.
pub(super) fn light_sites(
    seed: u64,
    x: (i64, i64),
    z: (i64, i64),
    f: &mut impl FnMut(super::lighthouses::Site),
) {
    each_pier(seed, x, z, |p| p.site().into_iter().for_each(&mut *f));
}

/// The top (units) of the highest town piece over x0..x1, z0..z1, if any
/// town is there: what's built reaches far above the ground.
pub fn top_in(wg: &WorldGen, x: (i64, i64), z: (i64, i64)) -> Option<i64> {
    let mut top = None;
    for tz in (z.0 - FALL).div_euclid(TOWN)..=(z.1 + FALL).div_euclid(TOWN) {
        for tx in (x.0 - FALL).div_euclid(TOWN)..=(x.1 + FALL).div_euclid(TOWN) {
            let town = town(wg.seed, tx, tz);
            let Some(t) = town.as_ref() else {
                continue;
            };
            if !t.meets(x, z) {
                continue;
            }
            let high = TOPS.get((wg.seed, tx, tz), || {
                let pieces = PIECES.get((wg.seed, tx, tz), || Arc::new(build(wg, t)));
                let s = &wg.structures;
                pieces
                    .iter()
                    .map(|&(p, shape, o, _)| p.y + s.size(shape, o).y as i64)
                    .max()
                    .unwrap_or(t.ground)
            });
            top = top.max(Some(high));
        }
    }
    top
}

/// The bounding boxes (min, max corners in units) and colours of the town
/// pieces above ground in an area, for drawing towns in the distance.
pub fn boxes_in(
    wg: &WorldGen,
    x: (i64, i64),
    z: (i64, i64),
    mut f: impl FnMut(I64Vec3, I64Vec3, Colour),
) {
    let s = &wg.structures;
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            let town = town(wg.seed, tx, tz);
            let Some(t) = town.as_ref() else {
                continue;
            };
            if !t.meets(x, z) {
                continue;
            }
            let pieces = PIECES.get((wg.seed, tx, tz), || Arc::new(build(wg, t)));
            for &(p, shape, o, c) in pieces.iter() {
                let max = p + s.size(shape, o).as_i64vec3();
                let hits = p.x < x.1 && max.x > x.0 && p.z < z.1 && max.z > z.0;
                if hits && max.y > t.ground {
                    f(p, max, c);
                }
            }
        }
    }
}

fn build(wg: &WorldGen, t: &Town) -> Vec<Piece> {
    let mut b = Build::new(&wg.structures);
    match t.kind {
        Kind::City => {}
        Kind::Magic => magic(&mut b, t),
        Kind::Station => station(&mut b, t),
        Kind::Resort => resort(wg, &mut b, t),
        Kind::Village => village(&mut b, t),
        Kind::Airstrip => airstrip(&mut b, t, super::roads::sides_reached(wg.seed, t)),
        Kind::Harbour => harbour(wg, &mut b, t),
        Kind::Castle => castle::castle(&mut b, wg.seed, t),
    }
    b.out
}
