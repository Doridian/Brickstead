//! Roads between towns (§10): each town is joined to the nearest town
//! east of it and south of it, in the next town cell or (past an empty
//! one) the one after.
//!
//! A road runs from the middle of one town to the middle of the other in
//! an L (along x, then along z, or the other way round for a road south),
//! cut off where it's inside either town's square. Its height follows the
//! land, smoothed over several metres and never below the sea, so it cuts
//! through hills and crosses low ground and inlets on a causeway; the land
//! eases back to its own height either side. Roads are part of the
//! surface (`surface_height`), so far terrain, trees and caves see them,
//! and paved with tiles on top: asphalt with lane markings between cities
//! and towns, a dirt lane between villages.
//!
//! Like towns, a road is planned from its two towns alone, so any section
//! can ask which roads reach it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::biome;
use super::features::{Build, Piece};
use super::towns::{self, Kind, TOWN, Town};
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use crate::colour;
use crate::shape::Colour;

/// How far beyond its edge a road eases back into the land, in units.
const BANK: i64 = 240;
/// The road's height is the land's averaged over this far either way.
const SMOOTH: i64 = 400;
/// Heights along a road are kept every this many units.
const STEP: i64 = 40;
/// Street lamps along a freeway, this many studs apart.
const LAMPS: i64 = 32;

/// Kinds of road, widest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Between two cities: six lanes' worth, with lamps.
    Freeway,
    /// Between paved towns.
    Road,
    /// To a village, a castle or a magical town: a dirt lane.
    Lane,
}

impl Class {
    /// Width in studs.
    fn width(self) -> i64 {
        match self {
            Class::Freeway => 12,
            Class::Road => 8,
            Class::Lane => 4,
        }
    }
}

/// A straight piece of a road's middle line, along x or z, in units.
#[derive(Clone, Copy, Debug)]
struct Leg {
    /// Along x (else z).
    along_x: bool,
    /// The fixed coordinate of the middle line.
    at: i64,
    /// The range along it (lo < hi).
    lo: i64,
    hi: i64,
    /// Distance along the whole road where `from` is, and which end that
    /// is (the road runs from lo to hi, or hi to lo).
    s0: i64,
    from: i64,
}

pub struct Road {
    pub class: Class,
    legs: Vec<Leg>,
    /// The road's height every `STEP` along it.
    heights: Vec<i64>,
    /// The squares of the towns at its ends (x0, z0, size), which it
    /// leaves alone.
    ends: [(i64, i64, i64); 2],
    /// Where its two legs meet.
    corner: (i64, i64),
}

/// The land's height without roads (what towns make of the natural land).
fn land(seed: u64, x: i64, z: i64) -> i64 {
    let (x, z) = (x as f64, z as f64);
    towns::flatten(seed, x, z, biome::natural_height(seed, x, z)).floor() as i64
}

/// A point's place by a road: how far from its paved edge (negative
/// inside), and how far along it.
struct Near {
    out: i64,
    s: i64,
    leg: Leg,
}

impl Road {
    fn half(&self) -> i64 {
        self.class.width() * STUD / 2
    }

    /// The road's height `s` units along it.
    fn height(&self, s: i64) -> i64 {
        let i = (s / STEP).clamp(0, self.heights.len() as i64 - 1) as usize;
        let j = (i + 1).min(self.heights.len() - 1);
        let f = (s - i as i64 * STEP).clamp(0, STEP);
        let h = self.heights[i] + (self.heights[j] - self.heights[i]) * f / STEP;
        (h + PLATE / 2).div_euclid(PLATE) * PLATE
    }

    fn near(&self, x: i64, z: i64) -> Option<Near> {
        let half = self.half();
        if self
            .ends
            .iter()
            .any(|&(x0, z0, size)| (x0..x0 + size).contains(&x) && (z0..z0 + size).contains(&z))
        {
            return None;
        }
        self.legs
            .iter()
            .filter_map(|&leg| {
                let (t, p) = if leg.along_x { (x, z) } else { (z, x) };
                // Square ends, so legs meet in a square corner.
                let dt = (leg.lo - t).max(t - leg.hi).max(0);
                let out = dt.max((p - leg.at).abs()) - half;
                let s = leg.s0 + (t.clamp(leg.lo, leg.hi) - leg.from).abs();
                (out < BANK).then_some(Near { out, s, leg })
            })
            .min_by_key(|n| n.out)
    }

    /// Bounds of the road with its banks: (x0, x1, z0, z1).
    fn bounds(&self) -> (i64, i64, i64, i64) {
        let r = self.half() + BANK;
        let mut b = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        for l in &self.legs {
            let (x0, x1, z0, z1) = if l.along_x {
                (l.lo, l.hi, l.at, l.at)
            } else {
                (l.at, l.at, l.lo, l.hi)
            };
            b = (
                b.0.min(x0 - r),
                b.1.max(x1 + r),
                b.2.min(z0 - r),
                b.3.max(z1 + r),
            );
        }
        b
    }
}

type Cache = RefCell<HashMap<(u64, i64, i64, bool), Rc<Option<Road>>>>;
type Found = Rc<Vec<Rc<Option<Road>>>>;
thread_local! {
    static ROADS: Cache = RefCell::new(HashMap::new());
    /// The roads that can reach each town cell asked about lately.
    static NEAR: RefCell<HashMap<(u64, i64, i64), Found>> = RefCell::new(HashMap::new());
}

/// Towns are joined to towns at most this many town cells away.
const REACH: i64 = 3;

/// Every road that can reach town cell (tx, tz).
fn roads_of_cell(seed: u64, tx: i64, tz: i64) -> Found {
    let key = (seed, tx, tz);
    if let Some(found) = NEAR.with(|n| n.borrow().get(&key).cloned()) {
        return found;
    }
    let (x0, z0) = (tx * TOWN, tz * TOWN);
    let mut found = Vec::new();
    // A road runs from its first town to one up to `REACH` cells further
    // on in x, and as far either way in z, staying in the cells between.
    for sz in tz - REACH..=tz + REACH {
        for sx in tx - REACH..=tx {
            if !towns::may_have_town(seed, sx, sz) {
                continue;
            }
            for city in [false, true] {
                let r = road(seed, sx, sz, city);
                if let Some(road) = r.as_ref() {
                    let (bx0, bx1, bz0, bz1) = road.bounds();
                    if bx0 < x0 + TOWN && bx1 > x0 && bz0 < z0 + TOWN && bz1 > z0 {
                        found.push(r.clone());
                    }
                }
            }
        }
    }
    found.sort_by_key(|r| r.as_ref().as_ref().map(|r| r.class));
    let found = Rc::new(found);
    NEAR.with(|n| {
        let mut n = n.borrow_mut();
        if n.len() > 64 {
            n.clear();
        }
        n.insert(key, found.clone());
    });
    found
}

/// Every road that can reach a point (x, z).
fn roads_at(seed: u64, x: i64, z: i64) -> Found {
    roads_of_cell(seed, x.div_euclid(TOWN), z.div_euclid(TOWN))
}

/// The road from the town in cell (tx, tz) to the nearest town ahead of
/// it (further on in x, or in the same column further on in z), or with
/// `city` from a city to the nearest city ahead; if it's worth building
/// and doesn't run through another town.
fn road(seed: u64, tx: i64, tz: i64, city: bool) -> Rc<Option<Road>> {
    let key = (seed, tx, tz, city);
    if let Some(r) = ROADS.with(|c| c.borrow().get(&key).cloned()) {
        return r;
    }
    let r = Rc::new(find_road(seed, tx, tz, city));
    ROADS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 256 {
            c.clear();
        }
        c.insert(key, r.clone());
    });
    r
}

fn find_road(seed: u64, tx: i64, tz: i64, city: bool) -> Option<Road> {
    let a = towns::town(seed, tx, tz);
    let a = a.as_ref().as_ref()?;
    if city && a.kind != Kind::City {
        return None;
    }
    let pa = middle(a);
    let mut best: Option<(i64, Rc<Option<Town>>)> = None;
    for dx in 0..=REACH {
        for dz in -REACH..=REACH {
            if dx == 0 && dz <= 0 {
                continue;
            }
            let b = towns::town(seed, tx + dx, tz + dz);
            let Some(t) = b.as_ref() else { continue };
            if city && t.kind != Kind::City {
                continue;
            }
            let pb = middle(t);
            let d = (pb.0 - pa.0).pow(2) + (pb.1 - pa.1).pow(2);
            if best.as_ref().is_none_or(|(e, _)| d < *e) {
                best = Some((d, b.clone()));
            }
        }
    }
    let (_, b) = best?;
    let b = b.as_ref().as_ref().expect("a town");
    // Between cities, the freeway does.
    if !city && a.kind == Kind::City && b.kind == Kind::City {
        return None;
    }
    plan(seed, a, b, true).or_else(|| plan(seed, a, b, false))
}

/// The middle of a town, on the stud grid.
fn middle(t: &Town) -> (i64, i64) {
    let m = |v: i64| v.div_euclid(2 * STUD) * 2 * STUD;
    (m(t.x0 + t.size / 2), m(t.z0 + t.size / 2))
}

fn inside(t: &Town, x: i64, z: i64) -> bool {
    (t.x0..t.x0 + t.size).contains(&x) && (t.z0..t.z0 + t.size).contains(&z)
}

/// Whether any town but `a` and `b` is in x0..x1, z0..z1.
fn blocked(seed: u64, a: &Town, b: &Town, (x0, x1, z0, z1): (i64, i64, i64, i64)) -> bool {
    for tz in (z0 - TOWN).div_euclid(TOWN)..=(z1 + TOWN).div_euclid(TOWN) {
        for tx in (x0 - TOWN).div_euclid(TOWN)..=(x1 + TOWN).div_euclid(TOWN) {
            let t = towns::town(seed, tx, tz);
            if let Some(t) = t.as_ref()
                && (t.x0, t.z0) != (a.x0, a.z0)
                && (t.x0, t.z0) != (b.x0, b.z0)
                && t.x0 < x1
                && t.x0 + t.size > x0
                && t.z0 < z1
                && t.z0 + t.size > z0
            {
                return true;
            }
        }
    }
    false
}

/// A road from `a` to `b`, along x first (or z first).
fn plan(seed: u64, a: &Town, b: &Town, x_first: bool) -> Option<Road> {
    let paved = |k: Kind| matches!(k, Kind::City | Kind::Station | Kind::Resort);
    let class = match (a.kind, b.kind) {
        (Kind::City, Kind::City) => Class::Freeway,
        (p, q) if paved(p) && paved(q) => Class::Road,
        _ => Class::Lane,
    };
    let (pa, pb) = (middle(a), middle(b));
    let corner = if x_first { (pb.0, pa.1) } else { (pa.0, pb.1) };
    let mut legs = Vec::new();
    let mut s = 0;
    for (p, q) in [(pa, corner), (corner, pb)] {
        let along_x = p.1 == q.1 && p.0 != q.0;
        if p == q {
            continue;
        }
        let (from, to, at) = if along_x {
            (p.0, q.0, p.1)
        } else {
            (p.1, q.1, p.0)
        };
        let len = (to - from).abs();
        // Clip off what's inside either town, walking it in steps of a
        // stud: what's left is one stretch (the towns are at its ends).
        let dir = (to - from).signum();
        let point = |t: i64| if along_x { (t, at) } else { (at, t) };
        let outside = |t: i64| {
            let (x, z) = point(t);
            !inside(a, x, z) && !inside(b, x, z)
        };
        let ts: Vec<i64> = (0..=len / STUD)
            .map(|k| from + dir * k * STUD)
            .filter(|&t| outside(t))
            .collect();
        if let (Some(&f), Some(&l)) = (ts.first(), ts.last()) {
            legs.push(Leg {
                along_x,
                at,
                lo: f.min(l),
                hi: f.max(l),
                s0: s + (f - from).abs(),
                from: f,
            });
        }
        s += len;
    }
    if legs.is_empty() {
        return None;
    }
    let r = (Class::Freeway.width() * STUD) / 2 + BANK;
    let through = legs.iter().any(|l| {
        let b_ = if l.along_x {
            (l.lo - r, l.hi + r, l.at - r, l.at + r)
        } else {
            (l.at - r, l.at + r, l.lo - r, l.hi + r)
        };
        blocked(seed, a, b, b_)
    });
    if through {
        return None;
    }
    // Heights along the whole L, then smoothed, kept above the sea.
    let total = s;
    let at = |d: i64| -> (i64, i64) {
        let d = d.clamp(0, total);
        let first = (corner.0 - pa.0).abs() + (corner.1 - pa.1).abs();
        let (p, q, d) = if d <= first {
            (pa, corner, d)
        } else {
            (corner, pb, d - first)
        };
        (
            p.0 + (q.0 - p.0).signum() * d,
            p.1 + (q.1 - p.1).signum() * d,
        )
    };
    let raw: Vec<i64> = (0..=total / STEP + 1)
        .map(|k| {
            let (x, z) = at(k * STEP);
            land(seed, x, z)
        })
        .collect();
    let wet = raw.iter().filter(|&&h| h < SEA_LEVEL).count();
    let deep = raw.iter().any(|&h| h < SEA_LEVEL - 10 * COURSE);
    if deep || wet * 2 > raw.len() {
        return None;
    }
    let w = (SMOOTH / STEP) as usize;
    let heights = (0..raw.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(w), (i + w).min(raw.len() - 1));
            let avg = raw[lo..=hi].iter().sum::<i64>() / (hi - lo + 1) as i64;
            let h = avg.max(SEA_LEVEL + COURSE);
            // Meet each town at its own ground, easing away from it.
            let (x, z) = at(i as i64 * STEP);
            let (d, ground) = [a, b]
                .iter()
                .map(|t| {
                    let dx = (t.x0 - x).max(x - (t.x0 + t.size)).max(0);
                    let dz = (t.z0 - z).max(z - (t.z0 + t.size)).max(0);
                    (dx.max(dz), t.ground)
                })
                .min()
                .expect("two towns");
            let k = (d as f64 / SMOOTH as f64).min(1.0);
            let k = k * k * (3.0 - 2.0 * k);
            (ground as f64 + (h - ground) as f64 * k).floor() as i64
        })
        .collect();
    Some(Road {
        class,
        legs,
        heights,
        ends: [(a.x0, a.z0, a.size), (b.x0, b.z0, b.size)],
        corner,
    })
}

/// Every road that can reach into x0..x1, z0..z1.
fn roads_in(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Rc<Option<Road>>> {
    let mut out: Vec<Rc<Option<Road>>> = Vec::new();
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            for r in roads_of_cell(seed, tx, tz).iter() {
                let road = r.as_ref().as_ref().expect("only roads");
                let (x0, x1, z0, z1) = road.bounds();
                let hits = x0 < x.1 && x1 > x.0 && z0 < z.1 && z1 > z.0;
                if hits && !out.iter().any(|o| Rc::ptr_eq(o, r)) {
                    out.push(r.clone());
                }
            }
        }
    }
    // Where roads overlap, the widest one is laid.
    out.sort_by_key(|r| r.as_ref().as_ref().map(|r| r.class));
    out
}

/// The land's height at (x, z), given its height without roads: a road's
/// own on it, eased back to the land's over its banks.
pub fn adjust(seed: u64, x: i64, z: i64, land: i64) -> i64 {
    let mut best: Option<(i64, i64)> = None;
    for r in roads_at(seed, x, z).iter() {
        let road = r.as_ref().as_ref().expect("only roads");
        if let Some(n) = road.near(x, z)
            && best.is_none_or(|(out, _)| n.out < out)
        {
            best = Some((n.out, road.height(n.s)));
        }
    }
    let Some((out, h)) = best else {
        return land;
    };
    if out <= 0 {
        return h;
    }
    let k = out as f64 / BANK as f64;
    let k = k * k * (3.0 - 2.0 * k);
    (h as f64 + (land - h) as f64 * k).floor() as i64
}

/// Whether a road (with a little room either side) crosses x0..x1, z0..z1.
pub fn covers(seed: u64, x: (i64, i64), z: (i64, i64)) -> bool {
    roads_in(seed, x, z).iter().any(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let room = road.half() + 4 * STUD;
        road.legs.iter().any(|l| {
            let (x0, x1, z0, z1) = if l.along_x {
                (l.lo, l.hi, l.at, l.at)
            } else {
                (l.at, l.at, l.lo, l.hi)
            };
            x0 - room < x.1 && x1 + room > x.0 && z0 - room < z.1 && z1 + room > z.0
        })
    })
}

/// What paves stud column (x, z) (its corner), if a road does: the colour
/// of its tile.
pub fn paving(seed: u64, x: i64, z: i64) -> Option<Colour> {
    let (cx, cz) = (x + STUD / 2, z + STUD / 2);
    roads_at(seed, cx, cz).iter().find_map(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let n = road.near(cx, cz)?;
        (n.out < 0).then(|| marking(road, n.leg, cx, cz))
    })
}

/// The colour of the road surface at (x, z), inside a road on `leg`.
fn marking(road: &Road, leg: Leg, x: i64, z: i64) -> Colour {
    let (t, p) = if leg.along_x { (x, z) } else { (z, x) };
    // Stud across the road, from its low side.
    let across = (p - (leg.at - road.half())).div_euclid(STUD);
    let dash = t.div_euclid(4 * STUD).rem_euclid(2) == 0;
    // Not where the legs meet: the lines run on into the town it meets,
    // making a T with the street there.
    let c = if leg.along_x {
        road.corner.0
    } else {
        road.corner.1
    };
    let inner = (t - c).abs() > road.half();
    match road.class {
        Class::Lane => colour::DARK_TAN,
        Class::Road if inner && dash && (across == 3 || across == 4) => colour::WHITE,
        Class::Freeway if inner && (across == 5 || across == 6) => colour::YELLOW,
        Class::Freeway if inner && dash && (across == 2 || across == 9) => colour::WHITE,
        _ => colour::ASPHALT,
    }
}

/// Every piece of road (tiles, and lamps along freeways) whose stud
/// columns are in x0..x1, z0..z1, which must be on the stud grid.
pub fn for_each(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Piece)) {
    let seed = wg.seed;
    let found = roads_in(seed, x, z);
    if found.is_empty() {
        return;
    }
    let (w, d) = ((x.1 - x.0) / STUD, (z.1 - z.0) / STUD);
    // Tiles: each stud column's colour and height, then covered a height
    // and colour at a time.
    let mut cells: Vec<Option<(i64, Colour)>> = vec![None; (w * d) as usize];
    let mut lamps = Vec::new();
    for r in &found {
        let road = r.as_ref().as_ref().expect("only roads");
        for j in 0..d {
            for i in 0..w {
                let (cx, cz) = (x.0 + i * STUD, z.0 + j * STUD);
                if cells[(j * w + i) as usize].is_some() {
                    continue;
                }
                let (mx, mz) = (cx + STUD / 2, cz + STUD / 2);
                if let Some(n) = road.near(mx, mz)
                    && n.out < 0
                {
                    let top = super::structures::column_top(wg, cx, cz);
                    cells[(j * w + i) as usize] = Some((top, marking(road, n.leg, mx, mz)));
                }
            }
        }
        if road.class == Class::Freeway {
            for l in &road.legs {
                let first = (l.lo + road.half()).div_euclid(LAMPS * STUD) + 1;
                let last = (l.hi - road.half()).div_euclid(LAMPS * STUD);
                for k in first..=last {
                    let t = k * LAMPS * STUD;
                    for side in [-1, 1] {
                        let p = l.at + side * (road.half() + STUD) - (side < 0) as i64 * STUD;
                        let (lx, lz) = if l.along_x { (t, p) } else { (p, t) };
                        if (x.0..x.1).contains(&lx) && (z.0..z.1).contains(&lz) {
                            lamps.push((lx, lz));
                        }
                    }
                }
            }
        }
    }
    let mut b = Build::new(&wg.structures);
    let mut kinds: Vec<(i64, Colour)> = cells.iter().flatten().copied().collect();
    kinds.sort_by_key(|&(h, c)| (h, c.0));
    kinds.dedup();
    for (h, c) in kinds {
        let mut mask: Vec<bool> = cells.iter().map(|&k| k == Some((h, c))).collect();
        b.cover(x.0, h, z.0, w, d, &mut mask, "tile", TILES, c);
    }
    for (lx, lz) in lamps {
        // Not on the road itself (where another leg passes).
        if paving(seed, lx, lz).is_none() {
            let top = super::structures::column_top(wg, lx, lz);
            towns::street_lamp(&mut b, lx, top, lz);
        }
    }
    for p in b.out {
        emit(p);
    }
}

const TILES: &[(i64, i64)] = &[(4, 4), (2, 4), (4, 2), (2, 2), (1, 2), (2, 1), (1, 1)];

/// The pieces of every road with a stud column in the area, for tests.
#[cfg(test)]
pub fn pieces_in(wg: &WorldGen, x: (i64, i64), z: (i64, i64)) -> Vec<Piece> {
    let mut out = Vec::new();
    for_each(wg, x, z, |p| out.push(p));
    out
}

/// The roads near spawn, as (class, a point on each), for tests.
#[cfg(test)]
pub fn sample(seed: u64, r: i64) -> Vec<(Class, glam::I64Vec3)> {
    let mut out = Vec::new();
    for tz in -r..=r {
        for tx in -r..=r {
            for city in [false, true] {
                if let Some(road) = road(seed, tx, tz, city).as_ref() {
                    let l = road.legs[0];
                    let t = (l.lo + l.hi) / 2;
                    let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
                    let s = l.s0 + (t - l.from).abs();
                    out.push((road.class, glam::I64Vec3::new(x, road.height(s), z)));
                }
            }
        }
    }
    out
}
