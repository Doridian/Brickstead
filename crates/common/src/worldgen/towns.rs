//! Settlements (§10): small modern towns (with a bank whose stairs go down
//! to a vault of gold), magical towns, science stations, holiday resorts,
//! villages, castles and harbours. (Cities are a biome: see `city`.)
//!
//! At most one per town cell, picked by the cell's hash and the biome at
//! its middle, on a square of land flattened to one height that eases
//! back into the hills around it. The cell at the origin always has one.
//! Everything is planned from the cell alone, so any section can ask
//! which town reaches it, and the whole plan is worked out once per
//! thread.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glam::I64Vec3;

use super::biome::{self, Biome};
use super::features::{Build, Piece, palm, treasure};
use super::harbour::{self, Docks, Frame, Trade};
use super::kept::Map;
use super::noise::{hash2, mix};
use super::underground::Hollow;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use crate::colour;
use crate::shape::Colour;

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
pub(super) const TILES: &[(i64, i64)] = &[(4, 4), (2, 4), (4, 2), (2, 2), (1, 2), (2, 1), (1, 1)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Modern streets.
    Town,
    /// Not a town: where a road runs on into a city's streets (`roads`).
    City,
    Magic,
    Station,
    Resort,
    Village,
    Castle,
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
    /// A modern town's blocks per side.
    blocks: i64,
    /// The biome at its middle, for its style.
    biome: Biome,
    seed: u64,
    /// Hollows dug for it (the bank's stairs and vault).
    hollows: Vec<Hollow>,
    /// The bank's corner, for its vault.
    bank: Option<(i64, i64)>,
    /// A harbour's docks, out in the sea off the square.
    docks: Option<(Frame, Arc<Docks>)>,
}

/// How many studs out to sea a harbour's jetties may go.
const OUT: i64 = 48;

fn rnd(h: u64, k: u64) -> u64 {
    mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

fn range(h: u64, k: u64, lo: i64, hi: i64) -> i64 {
    lo + (rnd(h, k) % (hi - lo).max(1) as u64) as i64
}

fn pick<T: Copy>(h: u64, k: u64, list: &[T]) -> T {
    list[(rnd(h, k) % list.len() as u64) as usize]
}

type Cache<T> = RefCell<Map<(u64, i64, i64), Rc<T>>>;
const CACHE: usize = 256;

thread_local! {
    static TOWNS: Cache<Option<Town>> = RefCell::new(Map::default());
    static PIECES: Cache<Vec<Piece>> = RefCell::new(Map::default());
    static TOPS: Cache<i64> = RefCell::new(Map::default());
}

fn cached<T>(
    cache: &'static std::thread::LocalKey<Cache<T>>,
    key: (u64, i64, i64),
    make: impl FnOnce() -> T,
) -> Rc<T> {
    if let Some(v) = cache.with(|c| c.borrow().get(&key).cloned()) {
        return v;
    }
    let v = Rc::new(make());
    cache.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, v.clone());
    });
    v
}

pub(crate) fn may_have_town(seed: u64, tx: i64, tz: i64) -> bool {
    (tx, tz) == (0, 0) || hash2(seed ^ SALT, tx, tz) % 100 < CHANCE
}

/// The town in town cell (tx, tz), if there is one.
pub fn town(seed: u64, tx: i64, tz: i64) -> Rc<Option<Town>> {
    if !may_have_town(seed, tx, tz) {
        return Rc::new(None);
    }
    cached(&TOWNS, (seed, tx, tz), || plan(seed, tx, tz))
}

fn plan(seed: u64, tx: i64, tz: i64) -> Option<Town> {
    let h = hash2(seed ^ SALT, tx, tz);
    let tries = if (tx, tz) == (0, 0) { 16 } else { 1 };
    (0..tries).find_map(|t| try_town(seed, tx, tz, if t == 0 { h } else { rnd(h, 500 + t) }))
}

fn try_town(seed: u64, tx: i64, tz: i64, h: u64) -> Option<Town> {
    let (ox, oz) = (tx * TOWN, tz * TOWN);
    let mid = (ox + TOWN / 2, oz + TOWN / 2);
    let biome = biome::biome(seed, mid.0 as f64, mid.1 as f64).builds_as();
    if super::city::near(seed, (ox, ox + TOWN), (oz, oz + TOWN)) {
        return None;
    }
    let roll = rnd(h, 7) % 100;
    let spawn = (tx, tz) == (0, 0);
    if !spawn && let Some(t) = by_sea(seed, (ox, oz), biome, h) {
        return Some(t);
    }
    let kind = match biome {
        Biome::Temperate | Biome::Forest if spawn => Kind::Town,
        Biome::Temperate | Biome::Forest if roll < 45 => Kind::Town,
        Biome::Temperate | Biome::Forest if roll < 80 => Kind::Village,
        Biome::Temperate | Biome::Forest => Kind::Castle,
        Biome::Rainforest if roll < 35 => Kind::Station,
        Biome::Jungle if roll < 30 => Kind::Resort,
        Biome::Jungle | Biome::Rainforest => Kind::Village,
        Biome::Magical => Kind::Magic,
        Biome::Desert if roll < 40 => Kind::Station,
        Biome::Snowy if roll < 40 => Kind::Station,
        Biome::Snowy if roll >= 70 => Kind::Castle,
        Biome::Desert | Biome::Snowy => Kind::Village,
        Biome::Tropical if roll < 70 => Kind::Resort,
        Biome::Tropical => Kind::Village,
        _ => unreachable!("built as another biome's"),
    };
    // Modern towns come in 3 × 3 to 6 × 6 blocks, smaller where the land
    // isn't flat enough for the size picked; only the one by spawn's bigger
    // than 4 × 4.
    let most = match kind {
        Kind::Town if spawn => [3, 4, 4, 5, 5, 6][(rnd(h, 8) % 6) as usize],
        Kind::Town => [3, 4, 4, 3, 3, 4][(rnd(h, 8) % 6) as usize],
        _ => 3,
    };
    let (blocks, x0, z0, size, ground) = (3..=most).rev().find_map(|blocks| {
        let studs = match kind {
            Kind::Town => 8 + 32 * blocks,
            Kind::Magic => 88,
            Kind::Station => 64,
            Kind::Resort => 80,
            Kind::Village => 72,
            Kind::Castle => 80,
            Kind::City | Kind::Harbour => unreachable!("planned elsewhere"),
        };
        let size = studs * STUD;
        let margin = FALL + 100;
        let snap = |v: i64| v.div_euclid(8 * STUD) * 8 * STUD;
        let x0 = snap(ox + range(h, 1, margin, TOWN - margin - size));
        let z0 = snap(oz + range(h, 2, margin, TOWN - margin - size));
        if super::volcano::covers(seed, (x0, x0 + size), (z0, z0 + size), FALL + 200) {
            return None;
        }
        let (mut lo, mut hi, mut sum, mut n) = (f64::MAX, f64::MIN, 0.0, 0.0);
        let mut x = x0;
        while x <= x0 + size {
            let mut z = z0;
            while z <= z0 + size {
                let v = biome::natural_height(seed, x as f64, z as f64);
                lo = lo.min(v);
                hi = hi.max(v);
                sum += v;
                n += 1.0;
                z += 80;
            }
            x += 80;
        }
        if lo < (SEA_LEVEL + COURSE) as f64 || hi - lo > 360.0 {
            return None;
        }
        let ground = ((sum / n) / COURSE as f64).round() as i64 * COURSE;
        Some((blocks, x0, z0, size, ground.max(SEA_LEVEL + 2 * COURSE)))
    })?;
    let mut t = Town {
        kind,
        x0,
        z0,
        size,
        ground,
        blocks,
        biome,
        seed: h,
        hollows: Vec::new(),
        bank: None,
        docks: None,
    };
    if kind == Kind::Town {
        // The bank takes a block; under it, stairs and a vault.
        let block = (rnd(h, 3) % (blocks * blocks) as u64) as i64;
        let (bx, bz) = block_corner(&t, block % blocks, block / blocks);
        t.bank = Some((bx, bz));
        let (stairs, vault) = bank_digs(bx, bz, ground);
        t.hollows.extend(stairs);
        t.hollows.push(vault);
    }
    Some(t)
}

impl Town {
    /// Where a road runs into a city at (x, z), `ground` high.
    pub(super) fn gate(x: i64, z: i64, ground: i64) -> Self {
        Self {
            kind: Kind::City,
            x0: x,
            z0: z,
            size: 0,
            ground,
            blocks: 0,
            biome: Biome::City,
            seed: 0,
            hollows: Vec::new(),
            bank: None,
            docks: None,
        }
    }

    /// Whether what's built of it, docks and all, is in x.0..x.1, z.0..z.1.
    fn meets(&self, x: (i64, i64), z: (i64, i64)) -> bool {
        let (mut lo, mut hi) = (
            (self.x0, self.z0),
            (self.x0 + self.size, self.z0 + self.size),
        );
        if let Some((f, _)) = &self.docks {
            let (a, b) = (f.place(0, 0), f.place(f.w - 1, f.d - 1));
            lo = (lo.0.min(a.0.min(b.0) * STUD), lo.1.min(a.1.min(b.1) * STUD));
            hi = (
                hi.0.max((a.0.max(b.0) + 1) * STUD),
                hi.1.max((a.1.max(b.1) + 1) * STUD),
            );
        }
        lo.0 < x.1 && hi.0 > x.0 && lo.1 < z.1 && hi.1 > z.0
    }

    /// Whether (x, z) is straight out to sea off a harbour's quay.
    pub(super) fn at_sea(&self, x: i64, z: i64) -> bool {
        // (The docks' front is on the land's side.)
        self.docks.as_ref().is_some_and(|(f, _)| match f.turn {
            0 => z >= self.z0 + self.size,
            1 => x >= self.x0 + self.size,
            2 => z < self.z0,
            _ => x < self.x0,
        })
    }
}

/// A harbour town on the shore in the cell at (ox, oz), if there's a good
/// place for one: its square on land, with deep enough water off one side.
fn by_sea(seed: u64, (ox, oz): (i64, i64), biome: Biome, h: u64) -> Option<Town> {
    const SIZE: i64 = 64 * STUD;
    let land = |x: i64, z: i64| biome::land_height(seed, x as f64, z as f64) - SEA_LEVEL as f64;
    // Most cells are all land or all sea.
    let grid = |k: i64| (ox + k % 4 * TOWN / 3, oz + k / 4 * TOWN / 3);
    let wet = (0..16)
        .filter(|&k| land(grid(k).0, grid(k).1) < 0.0)
        .count();
    if !(2..15).contains(&wet) {
        return None;
    }
    let margin = FALL + 100;
    let (lo, hi) = (margin, TOWN - margin);
    (0..12).find_map(|k| {
        let hk = rnd(h, 700 + k);
        // The way the sea is, as the docks' front faces land: they go on
        // out to high z, high x, low z, low x.
        let turn = (hk % 4) as u8;
        let (dx, dz) = [(0, 1), (1, 0), (0, -1), (-1, 0)][turn as usize];
        let across = range(hk, 1, lo + SIZE / 2, hi - SIZE / 2);
        let point = |t: i64, off: i64| {
            let t = if dx + dz > 0 { t } else { TOWN - t };
            if dx != 0 {
                (ox + t, oz + across + off)
            } else {
                (ox + across + off, oz + t)
            }
        };
        // Along that way, where land ends in sea.
        let (first, last) = (lo + SIZE, hi - OUT * STUD);
        let shore = (first..last).step_by(80).find(|&t| {
            let ((x0, z0), (x1, z1)) = (point(t - 80, 0), point(t, 0));
            land(x0, z0) >= 0.0 && land(x1, z1) < 0.0
        })?;
        // Deep enough for boats all along, a little way out?
        let deep = [-SIZE / 3, SIZE / 3].into_iter().all(|off| {
            let (x, z) = point(shore + 16 * STUD, off);
            land(x, z) < (-2 * COURSE) as f64
        });
        if !deep {
            return None;
        }
        // The middle of the square, a little inland of it.
        let (mx, mz) = point(shore - SIZE / 2 + 20, 0);
        let snap = |v: i64| (v - SIZE / 2 + 4 * STUD).div_euclid(8 * STUD) * 8 * STUD;
        let (x0, z0) = (snap(mx), snap(mz));
        if super::volcano::covers(seed, (x0, x0 + SIZE), (z0, z0 + SIZE), FALL + 200) {
            return None;
        }
        let mut sum = 0.0;
        for k in 0..81 {
            let (x, z) = (x0 + k % 9 * SIZE / 8, z0 + k / 9 * SIZE / 8);
            let v = biome::natural_height(seed, x as f64, z as f64);
            sum += v;
            let fits = (SEA_LEVEL - 14 * COURSE) as f64..=(SEA_LEVEL + 40 * COURSE) as f64;
            if !fits.contains(&v) {
                return None;
            }
        }
        // No higher than boats can be got at from.
        let quay = harbour::quay(seed, mx as f64, mz as f64);
        let ground = (sum / 81.0).clamp(quay, quay + (3 * COURSE) as f64);
        let ground = (ground / COURSE as f64).round() as i64 * COURSE;
        let (s, out) = (SIZE / STUD, OUT);
        let (x, z) = (x0 / STUD, z0 / STUD);
        let (x, z) = match turn {
            0 => (x, z + s),
            1 => (x + s, z),
            2 => (x, z - out),
            _ => (x - out, z),
        };
        let frame = Frame {
            x,
            z,
            w: s,
            d: out,
            turn,
        };
        let docks = Docks::plan(seed, frame, ground, Trade::Fishing, rnd(hk, 2) % 5 < 2, hk);
        if docks.jetties() < 2 {
            return None;
        }
        Some(Town {
            kind: Kind::Harbour,
            x0,
            z0,
            size: SIZE,
            ground,
            blocks: 0,
            biome,
            seed: hk,
            hollows: Vec::new(),
            bank: None,
            docks: Some((frame, Arc::new(docks))),
        })
    })
}

/// How far (x, z) is outside the square, in units (0 inside).
fn outside(t: &Town, x: f64, z: f64) -> f64 {
    let dx = (t.x0 as f64 - x).max(x - (t.x0 + t.size) as f64).max(0.0);
    let dz = (t.z0 as f64 - z).max(z - (t.z0 + t.size) as f64).max(0.0);
    dx.max(dz)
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
    let d = outside(t, x, z);
    // (A quay's a wall, with the sea right by it.)
    if d >= FALL as f64 || d > 0.0 && t.at_sea(x.floor() as i64, z.floor() as i64) {
        return natural;
    }
    let k = d / FALL as f64;
    let k = k * k * (3.0 - 2.0 * k);
    t.ground as f64 + (natural - t.ground as f64) * k
}

/// The town whose square (with its eased edge, if `edge`) holds (x, z).
pub fn at(seed: u64, x: i64, z: i64, edge: bool) -> Option<Rc<Option<Town>>> {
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

/// The hollows towns dug that reach into x0..x1, z0..z1.
pub fn hollows(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let mut out = Vec::new();
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            if let Some(t) = town(seed, tx, tz).as_ref() {
                out.extend(t.hollows.iter().filter(|h| h.overlaps(x, z)).cloned());
            }
        }
    }
    out.extend(super::city::hollows(seed, x, z));
    out
}

/// Every town piece overlapping the region.
pub fn for_each(
    wg: &WorldGen,
    x: (i64, i64),
    y: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(I64Vec3, crate::shape::ShapeId, crate::orientation::Orientation, Colour),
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
            let pieces = cached(&PIECES, (wg.seed, tx, tz), || build(wg, t));
            for &(p, shape, o, c) in pieces.iter() {
                let size = s.size(shape, o);
                let hits = p.x < x.1
                    && p.x + size.x as i64 > x.0
                    && p.z < z.1
                    && p.z + size.z as i64 > z.0
                    && p.y < y.1
                    && p.y + size.y as i64 > y.0;
                if hits {
                    emit(p, shape, o, c);
                }
            }
        }
    }
}

/// The boats tied up at the harbours that reach into an area (units).
pub fn berths(
    wg: &WorldGen,
    reg: &crate::shape::ShapeRegistry,
    x: (i64, i64),
    z: (i64, i64),
) -> Vec<harbour::Berth> {
    let mut out = Vec::new();
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            let town = town(wg.seed, tx, tz);
            if let Some(t) = town.as_ref()
                && let Some((_, docks)) = t.docks.as_ref().filter(|_| t.meets(x, z))
            {
                out.extend(docks.berths(wg, reg));
            }
        }
    }
    out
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
            let high = cached(&TOPS, (wg.seed, tx, tz), || {
                let pieces = cached(&PIECES, (wg.seed, tx, tz), || build(wg, t));
                let s = &wg.structures;
                pieces
                    .iter()
                    .map(|&(p, shape, o, _)| p.y + s.size(shape, o).y as i64)
                    .max()
                    .unwrap_or(t.ground)
            });
            top = top.max(Some(*high));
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
            let pieces = cached(&PIECES, (wg.seed, tx, tz), || build(wg, t));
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
        Kind::Town => modern(wg, &mut b, t),
        Kind::City => {}
        Kind::Magic => magic(&mut b, t),
        Kind::Station => station(&mut b, t),
        Kind::Resort => resort(wg, &mut b, t),
        Kind::Village => village(&mut b, t),
        Kind::Harbour => harbour(wg, &mut b, t),
        Kind::Castle => castle(&mut b, t, super::roads::sides_reached(wg.seed, t)),
    }
    b.out
}

/// A ground plan: what covers each stud cell of a town's square.
struct Plan {
    w: i64,
    cells: Vec<Option<Colour>>,
}

impl Plan {
    fn new(w: i64) -> Self {
        Self {
            w,
            cells: vec![None; (w * w) as usize],
        }
    }

    fn paint(&mut self, x: i64, z: i64, w: i64, d: i64, c: Option<Colour>) {
        for j in z.max(0)..(z + d).min(self.w) {
            for i in x.max(0)..(x + w).min(self.w) {
                self.cells[(j * self.w + i) as usize] = c;
            }
        }
    }

    /// Lay tiles over every painted cell, each colour on its own.
    fn tile(&self, b: &mut Build, t: &Town) {
        let mut colours: Vec<Colour> = Vec::new();
        for c in self.cells.iter().flatten() {
            if !colours.contains(c) {
                colours.push(*c);
            }
        }
        for c in colours {
            let mut mask: Vec<bool> = self.cells.iter().map(|&k| k == Some(c)).collect();
            b.cover(
                t.x0, t.ground, t.z0, self.w, self.w, &mut mask, "tile", TILES, c,
            );
        }
    }
}

/// A two-plate deck over `w` × `d` studs, its layers' joints staggered so
/// every piece is held by the ones it overlaps.
pub(super) fn deck(b: &mut Build, x: i64, y: i64, z: i64, w: i64, d: i64, c: Colour) {
    b.fill(x, y, z, w, d, true, c);
    let (sx, sz) = (4.min(w), 4.min(d));
    let y = y + PLATE;
    let (ox, oz) = (sx * STUD, sz * STUD);
    b.fill(x, y, z, sx, sz, true, c);
    b.fill(x + ox, y, z, w - sx, sz, true, c);
    b.fill(x, y, z + oz, sx, d - sz, true, c);
    b.fill(x + ox, y, z + oz, w - sx, d - sz, true, c);
}

/// The floor in a doorway `gate` studs wide, in the middle of a front `w`
/// long whose corner is at `x`, `z`.
pub(super) fn sill(b: &mut Build, (x, y, z): (i64, i64, i64), w: i64, gate: i64, c: Colour) {
    let x = x + (w - gate) / 2 * STUD;
    let mut mask = vec![true; gate as usize];
    b.cover(x, y, z, gate, 1, &mut mask, "tile", TILES, c);
}

/// One course of a one-stud wall round `w` × `d` studs: windows (`glass`)
/// two studs wide every four, away from the corners, if asked; a doorway
/// two studs wide in the middle of the front (low z) if asked.
#[allow(clippy::too_many_arguments)]
pub(super) fn wall_course(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    wall: Colour,
    glass: Option<Colour>,
    door: bool,
) {
    wall_ring(b, (x, y, z), (w, d), &|side, i, len| {
        let door = side == 0 && door;
        if door && (len / 2 - 1..len / 2 + 1).contains(&i) {
            None
        } else if let Some(g) = glass
            && i >= 2
            && i < len - 2
            && (i % 4 == 1 || i % 4 == 2)
            && !(door && (len / 2 - 2..len / 2 + 2).contains(&i))
        {
            Some(g)
        } else {
            Some(wall)
        }
    });
}

/// One course of a one-stud wall round `w` × `d` studs, of what `of` says
/// for each side (0 the front at low z, 1 the back, 2 at low x, 3 at high
/// x), stud along it (the front and back have the corners) and its length.
pub(super) fn wall_ring(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    of: &dyn Fn(usize, i64, i64) -> Option<Colour>,
) {
    let side =
        |k: usize, len: i64| -> Vec<Option<Colour>> { (0..len).map(|i| of(k, i, len)).collect() };
    let mut row = |cells: Vec<Option<Colour>>, at: &dyn Fn(i64) -> (i64, i64), along_x: bool| {
        let mut i = 0;
        while i < cells.len() {
            let Some(c) = cells[i] else {
                i += 1;
                continue;
            };
            let mut n = 1;
            while i + n < cells.len() && cells[i + n] == Some(c) && n < 8 {
                n += 1;
            }
            let n = [8, 6, 4, 3, 2, 1]
                .into_iter()
                .find(|&k| k <= n)
                .expect("1 fits");
            let (px, pz) = at(i as i64);
            let (sx, sz) = if along_x {
                (n as i64, 1)
            } else {
                (1, n as i64)
            };
            b.fill(px, y, pz, sx, sz, false, c);
            i += n;
        }
    };
    row(side(0, w), &|i| (x + i * STUD, z), true);
    row(side(1, w), &|i| (x + i * STUD, z + (d - 1) * STUD), true);
    row(side(2, d - 2), &|j| (x, z + (j + 1) * STUD), false);
    row(
        side(3, d - 2),
        &|j| (x + (w - 1) * STUD, z + (j + 1) * STUD),
        false,
    );
}

/// A building of `storeys` with glass windows, a door at the front (low
/// z), a tiled ground floor, decks between storeys and a parapet round
/// the roof.
#[allow(clippy::too_many_arguments)]
fn building(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    storeys: i64,
    wall: Colour,
    glass: Colour,
    trim: Colour,
    floor: Option<Colour>,
) {
    debug_assert!(colour::is_glass(glass), "windows of glass");
    if let Some(f) = floor {
        let mut mask = vec![true; ((w - 2) * (d - 2)) as usize];
        b.cover(
            x + STUD,
            y,
            z + STUD,
            w - 2,
            d - 2,
            &mut mask,
            "tile",
            TILES,
            f,
        );
        sill(b, (x, y, z), w, 2, f);
    }
    for s in 0..storeys {
        let fy = y + s * STOREY;
        for c in 0..6 {
            let window = (1..=4).contains(&c);
            let door = s == 0 && c < 5;
            wall_course(
                b,
                (x, fy + c * COURSE, z),
                (w, d),
                wall,
                window.then_some(glass),
                door,
            );
        }
        deck(
            b,
            x,
            fy + 6 * COURSE,
            z,
            w,
            d,
            if s + 1 == storeys { trim } else { wall },
        );
    }
    let top = y + storeys * STOREY;
    wall_course(b, (x, top, z), (w, d), trim, None, false);
}

/// How far over its foot a street light's lamp is.
pub(crate) const LAMP_UP: i64 = 5 * COURSE;

/// A solar street light at (x, z) on y: a post, a battery, the lamp, and
/// a 3 × 3 solar panel centred over it that keeps it lit through the
/// night (§5.2).
pub(crate) fn street_lamp(b: &mut Build, x: i64, y: i64, z: i64) {
    for k in 0..4 {
        b.put(
            "round_brick_1x1",
            x,
            y + k * COURSE,
            z,
            0,
            colour::DARK_GREY,
        );
    }
    solar_lamp(b, x, y + 4 * COURSE, z);
}

/// A battery at (x, z) on y, a lamp on it and a solar panel on that: two
/// courses and a plate, enough to keep the lamp lit all night.
pub(crate) fn solar_lamp(b: &mut Build, x: i64, y: i64, z: i64) {
    b.put("battery_1x1", x, y, z, 0, colour::BLACK);
    b.put("round_brick_1x1", x, y + COURSE, z, 0, colour::LAMP);
    b.put(
        "solar_panel_3x3",
        x - STUD,
        y + 2 * COURSE,
        z - STUD,
        0,
        colour::DARK_BLUE,
    );
}

/// A small park tree on a 4 × 4 spot.
pub(super) fn park_tree(b: &mut Build, x: i64, y: i64, z: i64, leaves: Colour) {
    for k in 0..3 {
        b.put(
            "trunk_2x2",
            x + STUD,
            y + k * COURSE,
            z + STUD,
            0,
            colour::BARK,
        );
    }
    b.put("brick_4x4", x, y + 3 * COURSE, z, 0, leaves);
    b.put("brick_2x2", x + STUD, y + 4 * COURSE, z + STUD, 0, leaves);
}

/// A town block's corner (inside its sidewalk), for block (i, j).
fn block_corner(t: &Town, i: i64, j: i64) -> (i64, i64) {
    (
        t.x0 + (8 + 32 * i + 2) * STUD,
        t.z0 + (8 + 32 * j + 2) * STUD,
    )
}

/// The bank's stairs (one course down every two studs, along x, inside
/// its walls) and the vault under it, for a bank at (x, z) on `ground`.
pub(super) fn bank_digs(x: i64, z: i64, ground: i64) -> (Vec<Hollow>, Hollow) {
    let mut stairs = Vec::new();
    let floor = ground - 9 * COURSE;
    for k in 0..9 {
        let y = ground - (k + 1) * COURSE;
        stairs.push(Hollow::room(
            I64Vec3::new(x + (1 + 2 * k) * STUD, y, z + 12 * STUD),
            I64Vec3::new(x + (3 + 2 * k) * STUD, ground, z + 16 * STUD),
            true,
            None,
        ));
    }
    let vault = Hollow::room(
        I64Vec3::new(x + STUD, floor, z + 2 * STUD),
        I64Vec3::new(x + 19 * STUD, ground - 3 * COURSE, z + 18 * STUD),
        true,
        Some(colour::LIGHT_GREY),
    );
    (stairs, vault)
}

fn modern(wg: &WorldGen, b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let n = t.blocks;
    let mut plan = Plan::new(w);
    // Roads every 32 studs, 8 wide, with dashes down the middle.
    for k in 0..=n {
        let r = 32 * k;
        plan.paint(r, 0, 8, w, Some(colour::ASPHALT));
        plan.paint(0, r, w, 8, Some(colour::ASPHALT));
    }
    for k in 0..=n {
        let r = 32 * k;
        let mut s = 0;
        while s < w {
            let crossing = (s % 32) < 8;
            if !crossing && s % 8 < 4 {
                plan.paint(r + 3, s, 2, 4, Some(colour::WHITE));
                plan.paint(s, r + 3, 4, 2, Some(colour::WHITE));
            }
            s += 4;
        }
    }
    // A park in every nine blocks or so.
    let parks: Vec<i64> = (0..(n * n + 4) / 9)
        .map(|k| (rnd(h, 4 + k as u64) % (n * n) as u64) as i64)
        .collect();
    for j in 0..n {
        for i in 0..n {
            let (bx, bz) = (8 + 32 * i, 8 + 32 * j);
            // Sidewalk round the block, lamps at its corners.
            plan.paint(bx, bz, 24, 24, Some(colour::LIGHT_GREY));
            plan.paint(bx + 2, bz + 2, 20, 20, None);
            for (cx, cz) in [(0, 0), (23, 0), (0, 23), (23, 23)] {
                plan.paint(bx + cx, bz + cz, 1, 1, None);
                street_lamp(b, t.x0 + (bx + cx) * STUD, y, t.z0 + (bz + cz) * STUD);
            }
            let (x, z) = (t.x0 + (bx + 2) * STUD, t.z0 + (bz + 2) * STUD);
            let k = j * n + i;
            let hk = rnd(h, 100 + k as u64);
            if Some((x, z)) == t.bank {
                bank(wg, b, y, x, z);
                for k in 0..4 {
                    let px = bx + 2 + 1 + 5 * k - (k == 3) as i64;
                    plan.paint(px, bz + 1, 1, 1, None);
                }
            } else if parks.contains(&k) {
                city_park(b, x, y, z, hk);
            } else {
                // Taller towards the middle of town, towers downtown in
                // the biggest.
                let c = (n - 1) as f64 / 2.0;
                let inward = |v: i64| (c - (v as f64 - c).abs()).round() as i64;
                let middle = inward(i) + inward(j);
                let storeys = (range(hk, 1, 1, 4) + middle * range(hk, 2, 1, 4)).min(10);
                let wall = pick(
                    hk,
                    3,
                    &[
                        colour::WHITE,
                        colour::LIGHT_GREY,
                        colour::TAN,
                        colour::MEDIUM_BLUE,
                        colour::DARK_GREY,
                        colour::CREAM,
                        colour::RED,
                        colour::SAND_GREEN,
                    ],
                );
                let glass = pick(
                    hk,
                    4,
                    &[
                        colour::GLASS,
                        colour::GLASS,
                        colour::BLUE_GLASS,
                        colour::TEAL_GLASS,
                    ],
                );
                let trim = pick(
                    hk,
                    5,
                    &[
                        colour::WHITE,
                        colour::DARK_GREY,
                        colour::BLACK,
                        colour::DARK_BLUE,
                    ],
                );
                let (inset, bw) = if hk >> 30 & 1 == 0 { (0, 20) } else { (2, 16) };
                building(
                    b,
                    (x + inset * STUD, y, z + inset * STUD),
                    (bw, bw),
                    storeys,
                    wall,
                    glass,
                    trim,
                    Some(colour::LIGHT_GREY),
                );
                if inset > 0 {
                    // A front yard: hedges along the sides.
                    b.fill(x, y, z, 1, 20, false, colour::LEAF_DARK);
                    b.fill(x + 19 * STUD, y, z, 1, 20, false, colour::LEAF_DARK);
                }
            }
        }
    }
    plan.tile(b, t);
}

/// A fountain on 8 × 8 studs.
pub(super) fn fountain(b: &mut Build, fx: i64, y: i64, fz: i64) {
    b.ring(fx, y, fz, 8, 8, 1, 0, colour::LIGHT_GREY);
    // Water round a pillar (water holds nothing up), the spout on that.
    for (i, j, w, d) in [(0, 0, 6, 2), (0, 4, 6, 2), (0, 2, 2, 2), (4, 2, 2, 2)] {
        b.fill(
            fx + (1 + i) * STUD,
            y,
            fz + (1 + j) * STUD,
            w,
            d,
            false,
            colour::WATER,
        );
    }
    b.fill(
        fx + 3 * STUD,
        y,
        fz + 3 * STUD,
        2,
        2,
        false,
        colour::LIGHT_GREY,
    );
    b.put(
        "round_brick_2x2",
        fx + 3 * STUD,
        y + COURSE,
        fz + 3 * STUD,
        0,
        colour::LIGHT_GREY,
    );
}

fn city_park(b: &mut Build, x: i64, y: i64, z: i64, h: u64) {
    // A fountain in the middle, trees and flowers round it.
    let (fx, fz) = (x + 6 * STUD, z + 6 * STUD);
    fountain(b, fx, y, fz);
    for (tx, tz) in [(1, 1), (15, 1), (1, 15), (15, 15)] {
        park_tree(b, x + tx * STUD, y, z + tz * STUD, colour::LEAF);
    }
    for k in 0..12 {
        let f = rnd(h, 200 + k);
        let (i, j) = ((f % 20) as i64, ((f >> 8) % 20) as i64);
        let busy = |a: i64, b: i64| (5..15).contains(&a) && (5..15).contains(&b);
        let tree = |a: i64, b: i64| {
            [(1, 1), (15, 1), (1, 15), (15, 15)]
                .iter()
                .any(|&(p, q)| (p..p + 4).contains(&a) && (q..q + 4).contains(&b))
        };
        if busy(i, j) || tree(i, j) {
            continue;
        }
        let c = pick(
            f,
            1,
            &[colour::RED, colour::YELLOW, colour::WHITE, colour::PINK],
        );
        b.put("flower", x + i * STUD, y, z + j * STUD, 0, c);
    }
}

/// A bank on ground at `y`, with what's in its vault (`bank_digs`).
pub(super) fn bank(wg: &WorldGen, b: &mut Build, y: i64, x: i64, z: i64) {
    // Its floor is tiled round the stairwell.
    let mut mask = vec![true; 18 * 18];
    for j in 10..14 {
        for i in 0..18 {
            mask[j * 18 + i] = false;
        }
    }
    b.cover(
        x + STUD,
        y,
        z + STUD,
        18,
        18,
        &mut mask,
        "tile",
        TILES,
        colour::WHITE,
    );
    building(
        b,
        (x, y, z),
        (20, 20),
        2,
        colour::WHITE,
        colour::GLASS,
        colour::GOLD,
        None,
    );
    // Columns along the front.
    for k in 0..4 {
        let cx = x + (1 + 5 * k) * STUD - if k == 3 { STUD } else { 0 };
        for c in 0..5 {
            b.put(
                "round_brick_1x1",
                cx,
                y + c * COURSE,
                z - STUD,
                0,
                colour::WHITE,
            );
        }
    }
    // The vault: gold on steel plates, chests, coins, lamps.
    let floor = y - 9 * COURSE;
    let mut v = Build::new(&wg.structures);
    for row in 0..3 {
        let rz = z + (3 + 4 * row) * STUD;
        v.fill(x + 3 * STUD, floor, rz, 8, 2, true, colour::LIGHT_GREY);
        for k in 0..8 {
            v.put(
                "gold_bar",
                x + (3 + k) * STUD,
                floor + PLATE,
                rz,
                0,
                colour::GOLD,
            );
        }
    }
    treasure(&mut v, x + 13 * STUD, floor, z + 3 * STUD);
    treasure(&mut v, x + 13 * STUD, floor, z + 7 * STUD);
    for (cx, cz) in [(2, 3), (18, 3), (2, 16), (18, 16)] {
        v.put(
            "round_brick_1x1",
            x + (cx - 1) * STUD,
            floor,
            z + cz * STUD,
            0,
            colour::FLAME,
        );
    }
    for k in 0..6 {
        v.put(
            "coin",
            x + (12 + k) * STUD,
            floor,
            z + 11 * STUD,
            0,
            colour::GOLD,
        );
    }
    b.out.extend(v.out);
}

fn magic(b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    // Paths: a cross and a ring round the middle.
    plan.paint(w / 2 - 2, 0, 4, w, Some(colour::TAN));
    plan.paint(0, w / 2 - 2, w, 4, Some(colour::TAN));
    plan.paint(w / 2 - 14, w / 2 - 14, 28, 28, Some(colour::TAN));
    plan.paint(w / 2 - 10, w / 2 - 10, 20, 20, None);
    // The wizard's tower in the middle.
    let (cx, cz) = (t.x0 + (w / 2 - 5) * STUD, t.z0 + (w / 2 - 5) * STUD);
    tower(b, cx, y, cz, 10, 20, colour::LAVENDER, colour::DARK_BLUE, h);
    // Crystal lamps along the paths.
    for k in 0..(w / 8) {
        let s = k * 8 + 2;
        if (w / 2 - 14..w / 2 + 14).contains(&s) {
            continue;
        }
        // On alternate sides of each path.
        let side = if k % 2 == 0 { w / 2 - 3 } else { w / 2 + 2 };
        for (px, pz) in [(side, s), (s, side)] {
            plan.paint(px, pz, 1, 1, None);
            let (x, z) = (t.x0 + px * STUD, t.z0 + pz * STUD);
            b.put("round_brick_1x1", x, y, z, 0, colour::WHITE);
            b.put("round_brick_1x1", x, y + COURSE, z, 0, colour::WHITE);
            let c = if k % 2 == 0 {
                colour::CRYSTAL_PINK
            } else {
                colour::CRYSTAL_BLUE
            };
            b.put("crystal_1x1", x, y + 2 * COURSE, z, 0, c);
        }
    }
    // Mushroom houses and towers in the four quarters.
    let quarter = w / 2 - 2;
    for (qi, (qx, qz)) in [
        (0, 0),
        (w / 2 + 2, 0),
        (0, w / 2 + 2),
        (w / 2 + 2, w / 2 + 2),
    ]
    .into_iter()
    .enumerate()
    {
        for k in 0..2 {
            let hk = rnd(h, 300 + (qi * 2 + k) as u64);
            let (hx, hz) = (
                qx + 3 + k as i64 * (quarter / 2),
                qz + 3 + ((hk % 2) as i64) * (quarter / 2 - 2),
            );
            if hx + 12 > qx + quarter || hz + 12 > qz + quarter {
                continue;
            }
            let near_ring = |a: i64| (w / 2 - 16..w / 2 + 16).contains(&a);
            if near_ring(hx) && near_ring(hz) || near_ring(hx + 10) && near_ring(hz + 10) {
                continue;
            }
            let (x, z) = (t.x0 + hx * STUD, t.z0 + hz * STUD);
            if hk >> 20 & 3 == 0 {
                let stone = pick(
                    hk,
                    1,
                    &[colour::WHITE, colour::LIGHT_GREY, colour::LAVENDER],
                );
                let roof = pick(
                    hk,
                    2,
                    &[
                        colour::PURPLE,
                        colour::DARK_BLUE,
                        colour::MAGENTA,
                        colour::TEAL,
                    ],
                );
                tower(
                    b,
                    x + 2 * STUD,
                    y,
                    z + 2 * STUD,
                    6,
                    range(hk, 3, 10, 18),
                    stone,
                    roof,
                    hk,
                );
            } else {
                mushroom_house(b, x, y, z, hk);
            }
            // A garden of lavender and plants round it.
            for f in 0..6 {
                let g = rnd(hk, 50 + f);
                let (i, j) = ((g % 12) as i64, ((g >> 8) % 12) as i64);
                if (1..11).contains(&i) && (1..11).contains(&j) {
                    continue;
                }
                let c = pick(g, 1, &[colour::LAVENDER, colour::MAGENTA, colour::PINK]);
                b.put("flower", x + i * STUD, y, z + j * STUD, 0, c);
            }
        }
    }
    plan.tile(b, t);
}

/// A square tower `w` studs wide and `courses` tall, with slit windows,
/// a door, and a cone roof.
#[allow(clippy::too_many_arguments)]
pub(super) fn tower(
    b: &mut Build,
    x: i64,
    y: i64,
    z: i64,
    w: i64,
    courses: i64,
    stone: Colour,
    roof: Colour,
    h: u64,
) {
    for c in 0..courses {
        let window = c % 6 == 2 || c % 6 == 3;
        wall_course(
            b,
            (x, y + c * COURSE, z),
            (w, w),
            stone,
            window.then_some(colour::GLASS),
            c < 5,
        );
    }
    let top = y + courses * COURSE;
    deck(b, x, top, z, w, w, stone);
    let top = top + 2 * PLATE;
    let mut wb = w;
    let (mut cx, mut cz, mut cy) = (x, z, top);
    // Step in to a 4 × 4 top, then the cone.
    while wb > 4 {
        let next = wb - 2;
        cx += STUD;
        cz += STUD;
        b.fill(cx, cy, cz, next, next, false, roof);
        cy += COURSE;
        wb = next;
    }
    b.put("cone_4x4", cx, cy, cz, 0, roof);
    let _ = h;
}

/// A round-ish house with a door, windows and a spotted mushroom cap.
fn mushroom_house(b: &mut Build, x: i64, y: i64, z: i64, h: u64) {
    let (wx, wz) = (x + 2 * STUD, z + 2 * STUD);
    for c in 0..6 {
        let window = c == 2 || c == 3;
        wall_course(
            b,
            (wx, y + c * COURSE, wz),
            (8, 8),
            colour::CREAM,
            window.then_some(colour::GLASS),
            c < 5,
        );
    }
    let cap = pick(
        h,
        1,
        &[
            colour::RED,
            colour::PURPLE,
            colour::MAGENTA,
            colour::ORANGE,
            colour::TEAL,
        ],
    );
    let top = y + 6 * COURSE;
    deck(b, x, top, z, 12, 12, cap);
    let top = top + 2 * PLATE;
    b.fill(x + STUD, top, z + STUD, 10, 10, false, cap);
    b.fill(x + 2 * STUD, top + COURSE, z + 2 * STUD, 8, 8, false, cap);
    b.put(
        "dome_4x4",
        x + 4 * STUD,
        top + 2 * COURSE,
        z + 4 * STUD,
        0,
        cap,
    );
    // White spots, on the ring of the lower layer the upper one leaves
    // bare.
    for (i, j) in [(1, 4), (10, 6), (4, 1), (6, 10)] {
        b.put(
            "round_plate_1x1",
            x + i * STUD,
            top + COURSE,
            z + j * STUD,
            0,
            colour::WHITE,
        );
    }
}

fn station(b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    plan.paint(0, 0, w, w, Some(colour::LIGHT_GREY));
    let at = |i: i64, j: i64| (t.x0 + i * STUD, t.z0 + j * STUD);
    // The main dome.
    plan.paint(4, 4, 16, 16, None);
    let (dx, dz) = at(4, 4);
    // Six courses, so its doorway (five) is tall enough to walk through.
    for c in 0..6 {
        let window = (1..=4).contains(&c);
        wall_course(
            b,
            (dx, y + c * COURSE, dz),
            (16, 16),
            colour::WHITE,
            window.then_some(colour::BLUE_GLASS),
            c < 5,
        );
    }
    let mut top = y + 6 * COURSE;
    deck(b, dx, top, dz, 16, 16, colour::WHITE);
    top += 2 * PLATE;
    let (mut cx, mut cz, mut wb) = (dx, dz, 16);
    while wb > 4 {
        wb -= 2;
        cx += STUD;
        cz += STUD;
        // Two studs thick, so each ring sits on the one below.
        b.ring(cx, top, cz, wb, wb, 2, 0, colour::WHITE);
        top += COURSE;
    }
    b.fill(cx, top, cz, 4, 4, true, colour::WHITE);
    b.put("dome_4x4", cx, top + PLATE, cz, 0, colour::GLASS);
    // Labs.
    for (k, (i, j)) in [(28, 4), (28, 20), (4, 28)].into_iter().enumerate() {
        let hk = rnd(h, 400 + k as u64);
        plan.paint(i, j, 16, 10, None);
        let (x, z) = at(i, j);
        let trim = pick(hk, 1, &[colour::ORANGE, colour::RED, colour::DARK_BLUE]);
        building(
            b,
            (x, y, z),
            (16, 10),
            range(hk, 2, 1, 3),
            colour::WHITE,
            colour::BLUE_GLASS,
            trim,
            Some(colour::WHITE),
        );
    }
    // A satellite dish and a radio mast with a light on top.
    plan.paint(50, 6, 4, 4, None);
    let (sx, sz) = at(50, 6);
    b.put(
        "round_brick_2x2",
        sx + STUD,
        y,
        sz + STUD,
        0,
        colour::LIGHT_GREY,
    );
    b.put(
        "round_brick_2x2",
        sx + STUD,
        y + COURSE,
        sz + STUD,
        0,
        colour::LIGHT_GREY,
    );
    b.put("dish_4x4", sx, y + 2 * COURSE, sz, 0, colour::WHITE);
    plan.paint(56, 16, 1, 1, None);
    let (mx, mz) = at(56, 16);
    for k in 0..14 {
        let c = if k % 4 < 2 {
            colour::RED
        } else {
            colour::WHITE
        };
        b.put("round_brick_1x1", mx, y + k * COURSE, mz, 0, c);
    }
    solar_lamp(b, mx, y + 14 * COURSE, mz);
    // Solar panels in rows.
    for row in 0..3 {
        for k in 0..4 {
            let (i, j) = (26 + 6 * k, 38 + 6 * row);
            plan.paint(i, j, 4, 2, None);
            let (x, z) = at(i, j);
            b.put("brick_2x4", x, y, z, 1, colour::LIGHT_GREY);
            for k in 0..2 {
                b.put(
                    "solar_panel_2x2",
                    x + 2 * k * STUD,
                    y + COURSE,
                    z,
                    0,
                    colour::DARK_BLUE,
                );
            }
        }
    }
    // Fuel tanks.
    for k in 0..3 {
        plan.paint(6 + 4 * k, 44, 2, 2, None);
        let (x, z) = at(6 + 4 * k, 44);
        for c in 0..4 {
            let col = if c % 2 == 0 {
                colour::ORANGE
            } else {
                colour::WHITE
            };
            b.put("round_brick_2x2", x, y + c * COURSE, z, 0, col);
        }
    }
    plan.tile(b, t);
}

fn resort(wg: &WorldGen, b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    let at = |i: i64, j: i64| (t.x0 + i * STUD, t.z0 + j * STUD);
    plan.paint(0, 0, w, w, Some(colour::WHITE));
    // The hotel along the back.
    plan.paint(8, 58, 32, 14, None);
    let (hx, hz) = at(8, 58);
    let glass = pick(
        h,
        1,
        &[colour::TEAL_GLASS, colour::BLUE_GLASS, colour::GLASS],
    );
    building(
        b,
        (hx, y, hz),
        (32, 14),
        range(h, 2, 3, 6),
        colour::WHITE,
        glass,
        colour::CORAL,
        Some(colour::CREAM),
    );
    // A pool with a rim.
    plan.paint(10, 14, 28, 16, None);
    let (px, pz) = at(10, 14);
    b.ring(px, y, pz, 28, 16, 1, 0, colour::TEAL);
    b.fill(px + STUD, y, pz + STUD, 26, 14, false, colour::WATER);
    // Palms, umbrellas and towels.
    for k in 0..6 {
        let (i, j) = (48 + 10 * (k % 3), 8 + 22 * (k / 3));
        plan.paint(i, j, 8, 8, None);
        let mut p = Build::new(&wg.structures);
        if palm(wg, &mut p, at(i, j), rnd(h, 600 + k as u64)).is_some() {
            b.out.extend(p.out);
        }
    }
    for k in 0..8 {
        let (i, j) = (6 + 8 * (k % 4), 36 + 10 * (k / 4));
        let colourful = [
            colour::RED,
            colour::YELLOW,
            colour::ORANGE,
            colour::MAGENTA,
            colour::TEAL,
            colour::BLUE,
        ];
        let c = pick(h, 700 + k as u64, &colourful);
        plan.paint(i + 1, j + 1, 1, 1, None);
        let (x, z) = at(i, j);
        for s in 0..4 {
            b.put(
                "round_brick_1x1",
                x + STUD,
                y + s * COURSE,
                z + STUD,
                0,
                colour::WHITE,
            );
        }
        b.put("dome_4x4", x, y + 4 * COURSE, z, 0, c);
        plan.paint(i + 3, j, 2, 4, Some(pick(h, 800 + k as u64, &colourful)));
    }
    plan.tile(b, t);
}

/// A row of slopes `w` studs long at (x, y, z), facing +z (yaw 0) or -z
/// (yaw 2), longest pieces first.
pub(super) fn slope_row(b: &mut Build, x: i64, y: i64, z: i64, w: i64, yaw: u8, c: Colour) {
    let mut i = 0;
    while i < w {
        let n = [4, 2, 1].into_iter().find(|&k| k <= w - i).expect("1 fits");
        b.put(&format!("slope_{n}x2"), x + i * STUD, y, z, yaw, c);
        i += n;
    }
}

/// A pitched roof over `w` × `d` studs (d even) on walls topped at `y`:
/// rows of slopes stepping in a stud a course from the front and back to a
/// ridge along x, with the side walls built up into gables.
#[allow(clippy::too_many_arguments)]
pub(super) fn gable_roof(
    b: &mut Build,
    x: i64,
    y: i64,
    z: i64,
    w: i64,
    d: i64,
    roof: Colour,
    wall: Colour,
) {
    let courses = (d - 2) / 2;
    for k in 0..courses {
        let yy = y + k * COURSE;
        slope_row(b, x, yy, z + k * STUD, w, 2, roof);
        slope_row(b, x, yy, z + (d - 2 - k) * STUD, w, 0, roof);
        let (g0, g1) = (k + 2, d - 2 - k);
        if g1 > g0 {
            b.fill(x, yy, z + g0 * STUD, 1, g1 - g0, false, wall);
            b.fill(
                x + (w - 1) * STUD,
                yy,
                z + g0 * STUD,
                1,
                g1 - g0,
                false,
                wall,
            );
        }
    }
    b.fill(
        x,
        y + courses * COURSE,
        z + courses * STUD,
        w,
        2,
        true,
        roof,
    );
}

/// A cottage: five courses of wall with windows and a door at the front
/// (low z), a tiled floor, and a pitched roof (or a flat one with a
/// parapet, where `roof` is none).
#[allow(clippy::too_many_arguments)]
fn cottage(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    wall: Colour,
    roof: Option<Colour>,
    floor: Colour,
) {
    let mut mask = vec![true; ((w - 2) * (d - 2)) as usize];
    b.cover(
        x + STUD,
        y,
        z + STUD,
        w - 2,
        d - 2,
        &mut mask,
        "tile",
        TILES,
        floor,
    );
    sill(b, (x, y, z), w, 2, floor);
    for c in 0..5 {
        let window = (c == 2 || c == 3).then_some(colour::GLASS);
        wall_course(b, (x, y + c * COURSE, z), (w, d), wall, window, true);
    }
    let top = y + 5 * COURSE;
    match roof {
        Some(r) => gable_roof(b, x, top, z, w, d, r, wall),
        None => {
            deck(b, x, top, z, w, d, wall);
            wall_course(b, (x, top + 2 * PLATE, z), (w, d), wall, None, false);
        }
    }
}

/// A fenced field of crops on `w` × `d` studs (w a multiple of 4, d too).
fn field(b: &mut Build, x: i64, y: i64, z: i64, w: i64, d: i64, crop: Colour) {
    b.fill(x, y, z, w, d, true, colour::SOIL);
    for j in (0..d).step_by(2) {
        for i in (0..w).step_by(2) {
            b.put("plant", x + i * STUD, y + PLATE, z + j * STUD, 0, crop);
        }
    }
    for i in (0..w).step_by(4) {
        b.put(
            "fence_1x4",
            x + i * STUD,
            y,
            z - STUD,
            0,
            colour::PLANKS_DARK,
        );
        b.put(
            "fence_1x4",
            x + i * STUD,
            y,
            z + d * STUD,
            0,
            colour::PLANKS_DARK,
        );
    }
    for j in (0..d).step_by(4) {
        b.put(
            "fence_1x4",
            x - STUD,
            y,
            z + j * STUD,
            1,
            colour::PLANKS_DARK,
        );
        b.put(
            "fence_1x4",
            x + w * STUD,
            y,
            z + j * STUD,
            1,
            colour::PLANKS_DARK,
        );
    }
}

/// A village: paths in a cross round a well, and in each quarter a
/// cottage or two, or a field. Its look follows the biome.
fn village(b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let (walls, roof, path): (&[Colour], Option<&[Colour]>, Colour) = match t.biome {
        Biome::Snowy => (
            &[colour::PLANKS, colour::PLANKS_DARK],
            Some(&[colour::SNOW]),
            colour::LIGHT_GREY,
        ),
        Biome::Desert => (&[colour::SANDSTONE, colour::TAN], None, colour::DARK_TAN),
        Biome::Tropical | Biome::Jungle | Biome::Rainforest => (
            &[colour::TAN, colour::CREAM],
            Some(&[colour::DARK_TAN, colour::GREEN]),
            colour::TAN,
        ),
        _ => (
            &[colour::WHITE, colour::CREAM, colour::TAN],
            Some(&[colour::RED, colour::DARK_GREY, colour::BROWN]),
            colour::TAN,
        ),
    };
    let mut plan = Plan::new(w);
    plan.paint(w / 2 - 2, 0, 4, w, Some(path));
    plan.paint(0, w / 2 - 2, w, 4, Some(path));
    plan.paint(w / 2 - 4, w / 2 - 4, 8, 8, Some(path));
    // The well.
    let (wx, wz) = (t.x0 + (w / 2 - 2) * STUD, t.z0 + (w / 2 - 2) * STUD);
    plan.paint(w / 2 - 2, w / 2 - 2, 4, 4, None);
    for c in 0..2 {
        b.ring(wx, y + c * COURSE, wz, 4, 4, 1, 0, colour::LIGHT_GREY);
    }
    b.fill(wx + STUD, y, wz + STUD, 2, 2, false, colour::WATER);
    let quarter = w / 2 - 2;
    let mut fields = 0;
    for q in 0..4 {
        let hq = rnd(h, 300 + q);
        let (qx, qz) = ((q % 2) as i64 * (w / 2 + 2), (q / 2) as i64 * (w / 2 + 2));
        let (ox, oz) = (t.x0 + qx * STUD, t.z0 + qz * STUD);
        // Towards the paths: the inner corner of the quarter.
        let left = q % 2 == 0;
        let near = q / 2 == 0;
        if hq.is_multiple_of(4) && fields < 2 {
            fields += 1;
            let (fw, fd) = (16, 20);
            let fx = if left { quarter - 3 - fw } else { 3 };
            let fz = if near { quarter - 3 - fd } else { 3 };
            let crop = pick(hq, 3, &[colour::GREEN, colour::YELLOW, colour::LIME]);
            field(b, ox + fx * STUD, y, oz + fz * STUD, fw, fd, crop);
            continue;
        }
        let houses = 1 + (hq >> 8) % 2;
        for k in 0..houses as i64 {
            let hk = rnd(hq, 10 + k as u64);
            let hw = [8, 10, 12][(hk % 3) as usize];
            let hd = [8, 10][((hk >> 4) % 2) as usize];
            // Along the path, one after the other.
            let along = 2 + k * 16;
            let hx = if left {
                quarter - 2 - hw - along + 2
            } else {
                along
            };
            let hz = if near { quarter - 2 - hd } else { 2 };
            let wall = pick(hk, 8, walls);
            let r = roof.map(|r| pick(hk, 12, r));
            cottage(
                b,
                (ox + hx * STUD, y, oz + hz * STUD),
                (hw, hd),
                wall,
                r,
                colour::PLANKS_DARK,
            );
        }
        if houses == 1 {
            let tx = if left { 2 } else { quarter - 6 };
            let tz = if near { 2 } else { quarter - 6 };
            park_tree(b, ox + tx * STUD, y, oz + tz * STUD, colour::LEAF_DARK);
        }
    }
    plan.tile(b, t);
}

/// A harbour: a paved quay with stalls and crates, a row of houses looking
/// out over it, a fish hall, and more houses behind; and the docks.
fn harbour(wg: &WorldGen, b: &mut Build, t: &Town) {
    let Some((docks_at, docks)) = &t.docks else {
        return;
    };
    let h = t.seed;
    let (walls, roofs, stone): (&[Colour], Option<&[Colour]>, Colour) = match t.biome {
        Biome::Snowy => (
            &[colour::RED, colour::DARK_RED, colour::YELLOW, colour::WHITE],
            Some(&[colour::SNOW, colour::DARK_GREY]),
            colour::LIGHT_GREY,
        ),
        Biome::Desert => (
            &[colour::SANDSTONE, colour::WHITE, colour::TAN],
            None,
            colour::DARK_TAN,
        ),
        Biome::Tropical | Biome::Jungle | Biome::Rainforest => (
            &[colour::CREAM, colour::TEAL, colour::PINK, colour::WHITE],
            Some(&[colour::DARK_TAN, colour::GREEN]),
            colour::TAN,
        ),
        _ => (
            &[
                colour::WHITE,
                colour::CREAM,
                colour::BLUE,
                colour::RED,
                colour::YELLOW,
            ],
            Some(&[colour::RED, colour::DARK_GREY, colour::BROWN]),
            colour::LIGHT_GREY,
        ),
    };
    // Laid out with the sea at the front (low z), then turned to it.
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    plan.paint(0, 0, w, 10, Some(stone));
    plan.paint(w / 2 - 2, 10, 4, w - 10, Some(stone));
    plan.paint(0, 27, w, 4, Some(stone));
    let house = |b: &mut Build, plan: &mut Plan, x: i64, z: i64, w: i64, k: u64| {
        let hk = rnd(h, 100 + k);
        // (Neighbours differ.)
        let wall = walls[((rnd(h, 99) + k) % walls.len() as u64) as usize];
        let roof = roofs.map(|r| pick(hk, 2, r));
        plan.paint(x, z, w, 12, None);
        let mut y = y;
        // A storey more for some, of plain walls and a deck.
        if hk % 5 < 3 {
            let mut mask = vec![true; ((w - 2) * 10) as usize];
            let floor = colour::PLANKS_DARK;
            let (x, z) = (x * STUD, z * STUD);
            b.cover(
                x + STUD,
                y,
                z + STUD,
                w - 2,
                10,
                &mut mask,
                "tile",
                TILES,
                floor,
            );
            sill(b, (x, y, z), w, 2, floor);
            for c in 0..6 {
                let window = (c == 2 || c == 3).then_some(colour::GLASS);
                // (No doorway over the door.)
                let door = c < 5;
                wall_course(b, (x, y + c * COURSE, z), (w, 12), wall, window, door);
            }
            y += 6 * COURSE;
            deck(b, x, y, z, w, 12, wall);
            y += 2 * PLATE;
            for c in 0..5 {
                let window = (c == 2 || c == 3).then_some(colour::GLASS);
                wall_course(b, (x, y + c * COURSE, z), (w, 12), wall, window, false);
            }
            let top = y + 5 * COURSE;
            match roof {
                Some(r) => gable_roof(b, x, top, z, w, 12, r, wall),
                None => deck(b, x, top, z, w, 12, wall),
            }
            return;
        }
        cottage(
            b,
            (x * STUD, y, z * STUD),
            (w, 12),
            wall,
            roof,
            colour::PLANKS,
        );
    };
    // The front row, with the fish hall at one end of it.
    let hall = h & 512 == 0;
    let mut n = 0;
    for side in [0, 1] {
        let from = side * (w / 2 + 2);
        if (side == 0) == hall {
            let (x, z, hw) = (from + 3, 12, 24);
            plan.paint(x, z, hw, 14, None);
            let wall = colour::PLANKS_DARK;
            for c in 0..6 {
                let (x, z) = (x * STUD, z * STUD);
                wall_ring(b, (x, y + c * COURSE, z), (hw, 14), &|side, i, len| {
                    // Wide doors to the quay.
                    let open = side == 0 && (c < 5) && (len / 2 - 4..len / 2 + 4).contains(&i);
                    (!open).then_some(wall)
                });
            }
            let top = y + 6 * COURSE;
            let roof = roofs.map_or(colour::TAN, |r| pick(h, 5, r));
            gable_roof(b, x * STUD, top, z * STUD, hw, 14, roof, wall);
            for k in 0..4 {
                let (name, c) = pick(
                    h,
                    20 + k as u64,
                    &[
                        ("brick_2x4", colour::PLANKS),
                        ("round_brick_2x2", colour::BROWN),
                        ("brick_2x2", colour::BLUE),
                    ],
                );
                b.put(name, (x + 2 + 5 * k) * STUD, y, (z + 8) * STUD, 0, c);
            }
            continue;
        }
        let mut x = from + 1;
        while x + 8 <= from + w / 2 - 2 {
            let hw = [8, 10][(rnd(h, 60 + n) % 2) as usize];
            if x + hw > from + w / 2 - 2 {
                break;
            }
            house(b, &mut plan, x, 12, hw, n);
            n += 1;
            x += hw + 1;
        }
    }
    // Behind: houses here and there, trees between.
    for k in 0..6 {
        let hk = rnd(h, 200 + k);
        let (i, j) = ((k % 4) as i64, (k / 4) as i64);
        let x = i * 15 + if i >= 2 { 5 } else { 1 };
        let z = 33 + j * 16;
        if hk % 10 < 7 {
            house(b, &mut plan, x, z, 10, 20 + k);
        } else if t.biome != Biome::Desert {
            let c = pick(hk, 3, &[colour::LEAF, colour::LEAF_DARK]);
            park_tree(b, (x + 3) * STUD, y, (z + 4) * STUD, c);
        }
    }
    // On the quay: lamps, stalls, crates and a boat hauled out.
    for x in [6, w / 2 - 8, w / 2 + 8, w - 7] {
        plan.paint(x, 2, 1, 1, None);
        street_lamp(b, x * STUD, y, 2 * STUD);
    }
    for (k, x) in [10, 17, 43, 50].into_iter().enumerate() {
        let hk = rnd(h, 300 + k as u64);
        let (sx, sz) = (x * STUD, 3 * STUD);
        match hk % 4 {
            0 => {
                // A stall: four posts and a bright roof, a table under.
                plan.paint(x, 3, 4, 4, None);
                for (i, j) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
                    for c in 0..4 {
                        let (x, z) = (sx + i * STUD, sz + j * STUD);
                        b.put("round_brick_1x1", x, y + c * COURSE, z, 0, colour::WHITE);
                    }
                }
                let c = pick(hk, 1, &[colour::RED, colour::BLUE, colour::YELLOW]);
                b.put("plate_4x4", sx, y + 4 * COURSE, sz, 0, c);
                b.put("brick_2x2", sx + STUD, y, sz + STUD, 0, colour::PLANKS);
            }
            1 => {
                plan.paint(x, 3, 4, 4, None);
                b.put("brick_2x4", sx, y, sz, 0, colour::PLANKS_DARK);
                b.put("brick_2x2", sx, y + COURSE, sz + STUD, 0, colour::PLANKS);
                b.put("round_brick_2x2", sx + 2 * STUD, y, sz, 0, colour::BROWN);
            }
            2 => {
                // Upside down on the quay, keel up.
                plan.paint(x, 2, 4, 8, None);
                let c = pick(hk, 1, &[colour::BLUE, colour::DARK_GREEN, colour::RED]);
                b.fill(sx, y, 2 * STUD, 4, 8, false, c);
                b.fill(sx + STUD, y + COURSE, 3 * STUD, 2, 6, false, colour::PLANKS);
            }
            _ => {}
        }
    }
    plan.tile(
        b,
        &Town {
            x0: 0,
            z0: 0,
            ..t.clone()
        },
    );
    Frame {
        x: t.x0 / STUD,
        z: t.z0 / STUD,
        w,
        d: w,
        turn: (docks_at.turn + 2) % 4,
    }
    .turn(b);
    b.out.extend(docks.build(wg));
}

/// A castle: towers with pointed roofs at the corners joined by walls with
/// battlements, a gate at the front (low z) and in every other wall a road
/// comes in at (`sides`: low z, high z, low x, high x), each with torches
/// and a path to the keep in the middle. In the snow it's a palace of
/// white with blue roofs.
fn castle(b: &mut Build, t: &Town, sides: [bool; 4]) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let (stone, roof) = match t.biome {
        Biome::Snowy => (colour::WHITE, colour::MEDIUM_BLUE),
        _ => (
            colour::LIGHT_GREY,
            pick(h, 3, &[colour::RED, colour::DARK_BLUE, colour::MEDIUM_BLUE]),
        ),
    };
    let (x0, z0) = (t.x0, t.z0);
    let at = |i: i64, j: i64| (x0 + i * STUD, z0 + j * STUD);
    // Corner towers.
    for (i, j) in [(0, 0), (w - 10, 0), (0, w - 10), (w - 10, w - 10)] {
        let (x, z) = at(i, j);
        tower(b, x, y, z, 10, 10, stone, roof, h);
    }
    // Walls between them, two studs thick and seven courses high, with
    // gateways and battlements on top. Each wall: its corner (in studs),
    // whether it runs along x, and which of its two studs across is the
    // outer (battlements; torches stand on the inner).
    let len = w - 20;
    let gate = (len - 6) / 2;
    let gated = [true, sides[1], sides[2], sides[3]];
    let walls = [
        ((10, 4), true, 0),
        ((10, w - 6), true, 1),
        ((4, 10), false, 0),
        ((w - 6, 10), false, 1),
    ];
    for (&((i, j), along_x, outer), &open) in walls.iter().zip(&gated) {
        let piece = |b: &mut Build, k: i64, n: i64, yy: i64| {
            let (x, z) = if along_x { at(i + k, j) } else { at(i, j + k) };
            let (dx, dz) = if along_x { (n, 2) } else { (2, n) };
            b.fill(x, yy, z, dx, dz, false, stone);
        };
        for c in 0..7 {
            let yy = y + c * COURSE;
            if open && c < 5 {
                piece(b, 0, gate, yy);
                piece(b, gate + 6, len - gate - 6, yy);
            } else {
                piece(b, 0, len, yy);
            }
        }
        let top = y + 7 * COURSE;
        let (crest, inner) = if along_x {
            (j + outer, j + 1 - outer)
        } else {
            (i + outer, i + 1 - outer)
        };
        for k in (0..len).step_by(4) {
            let (x, z) = if along_x {
                at(i + k, crest)
            } else {
                at(crest, j + k)
            };
            b.put("brick_1x2", x, top, z, if along_x { 1 } else { 0 }, stone);
        }
        if open {
            // Torches on the wall either side of the gate.
            for dk in [gate - 1, gate + 6] {
                let (x, z) = if along_x {
                    at(i + dk, inner)
                } else {
                    at(inner, j + dk)
                };
                b.put("round_brick_1x1", x, top, z, 0, colour::FLAME);
            }
        }
    }
    // The keep, and paths to it from the gates.
    let (kx, kz) = at(w / 2 - 8, w / 2 - 8);
    tower(b, kx, y, kz, 16, 14, stone, roof, h);
    let mut plan = Plan::new(w);
    let path = Some(colour::DARK_TAN);
    plan.paint(w / 2 - 3, 0, 6, w / 2 - 8, path);
    if gated[1] {
        plan.paint(w / 2 - 3, w / 2 + 8, 6, w / 2 - 8, path);
    }
    if gated[2] {
        plan.paint(0, w / 2 - 3, w / 2 - 8, 6, path);
    }
    if gated[3] {
        plan.paint(w / 2 + 8, w / 2 - 3, w / 2 - 8, 6, path);
    }
    plan.tile(b, t);
}
