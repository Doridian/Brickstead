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

use std::cell::RefCell;
use std::rc::Rc;
use superbrick_common::water::Fluid;

use glam::{DVec2, DVec3, I64Vec3};

use super::features::{Build, Piece};
use super::noise::{gradient2, gradient3, hash2, mix};
use super::structures::{CELL, Shapes};
use super::{BEACH_HEIGHT, COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use superbrick_common::colour;
use superbrick_common::quick::Map;
use superbrick_common::shape::Colour;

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
const HEADINGS: [(f64, f64); 16] = [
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

fn rnd(h: u64, k: u64) -> u64 {
    mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// A number in `lo..hi` from `h`'s `k`th draw.
fn range(h: u64, k: u64, lo: i64, hi: i64) -> i64 {
    lo + (rnd(h, k) % (hi - lo) as u64) as i64
}

/// The most lobes a cavern has.
const LOBES: usize = 4;

/// A cavern: overlapping blobs round `c`, their surfaces warped by
/// noise, roughest overhead; a floor cut level (bumpy) through the lower
/// part; and here and there a pillar of rock from floor to ceiling.
#[derive(Clone, Copy, Debug)]
struct Cavern {
    c: DVec3,
    /// Each lobe's offset from `c` and radii; the first is the main one.
    lobes: [(DVec3, DVec3); LOBES],
    n: usize,
    floor: f64,
    seed: u64,
    /// Whether pillars stand in it.
    pillars: bool,
}

/// How far noise moves a cavern's surface, in the squared normalised
/// distance: up overhead, less underfoot.
const WARP_UP: f64 = 0.55;
const WARP_DOWN: f64 = 0.25;

impl Cavern {
    /// The squared normalised distance to the nearest lobe, with radii
    /// grown by `grow` units.
    fn field(&self, p: DVec3, grow: f64) -> f64 {
        self.lobes[..self.n]
            .iter()
            .map(|&(off, r)| ((p - self.c - off) / (r + grow)).length_squared())
            .fold(f64::MAX, f64::min)
    }

    /// Whether squared normalised distance `f` at `p` is inside the
    /// warped surface: two octaves of noise, the finer only asked for
    /// when the coarser leaves it in doubt.
    fn within(&self, p: DVec3, f: f64) -> bool {
        let amp = if p.y > self.c.y { WARP_UP } else { WARP_DOWN };
        if f < 1.0 - amp {
            return true;
        }
        if f >= 1.0 + amp {
            return false;
        }
        let coarse = 1.0 + gradient3(self.seed, p.x / 140.0, p.y / 90.0, p.z / 140.0) * 0.65 * amp;
        let fine = 0.35 * amp;
        if f < coarse - fine {
            return true;
        }
        if f >= coarse + fine {
            return false;
        }
        f < coarse + gradient3(self.seed ^ 1, p.x / 45.0, p.y / 35.0, p.z / 45.0) * fine
    }

    fn floor_at(&self, p: DVec3) -> f64 {
        self.floor + 10.0 * gradient2(self.seed ^ 2, p.x / 70.0, p.z / 70.0)
    }

    fn pillar(&self, p: DVec3) -> bool {
        self.pillars && gradient2(self.seed ^ 3, p.x / 90.0, p.z / 90.0) > 0.52
    }

    /// Whether `p` is inside, its walls grown by `grow`.
    fn contains(&self, p: DVec3, grow: f64) -> bool {
        let f = self.field(p, grow);
        if f >= 1.0 + WARP_UP {
            return false;
        }
        if p.y < self.floor_at(p) - grow || (grow == 0.0 && self.pillar(p)) {
            return false;
        }
        self.within(p, f)
    }
}

#[derive(Clone, Debug)]
enum Kind {
    /// A stretch of tunnel from `a` to `b`, its radius going from `ra` to
    /// `rb` and wobbling, its floor flattened.
    Tube {
        a: DVec3,
        b: DVec3,
        ra: f64,
        rb: f64,
        seed: u64,
    },
    Cavern(Box<Cavern>),
    /// A tall narrow crack along `a` + t `dir` (t in 0..len) in plan,
    /// `a.y` its middle height: widest there and in its middle, closing
    /// up and down and at its ends, and wandering sideways.
    Fissure {
        a: DVec3,
        dir: DVec3,
        len: f64,
        half: f64,
        height: f64,
        seed: u64,
    },
    Box,
}

/// How much a tunnel's radius wobbles, as a share of it.
const TUBE_WOBBLE: f64 = 0.25;

#[derive(Clone, Debug)]
pub struct Hollow {
    lo: DVec3,
    hi: DVec3,
    kind: Kind,
    /// Carved even close under (or over) the surface.
    pub(crate) roofless: bool,
    /// Walls within reach of it take this colour.
    tint: Option<Colour>,
    /// Lava fills it up to here.
    lava: Option<f64>,
    /// That lava's held in all round, so it's the real thing (`melt`);
    /// else those cells are solid magma, not open.
    molten: bool,
    /// Under the sea somewhere: open to it through the seabed, and full
    /// of water up to sea level.
    pub(crate) wet: bool,
    /// Under the land, how high water stands in it, if it does.
    water: Option<i64>,
    /// Which of its cell's caves it's part of: those run into each other,
    /// so water stands as high in all of them.
    system: u64,
}

impl Hollow {
    fn tube(a: DVec3, b: DVec3, ra: f64, rb: f64, seed: u64) -> Self {
        let r = ra.max(rb) * (1.0 + TUBE_WOBBLE);
        Self {
            lo: a.min(b) - r,
            hi: a.max(b) + r,
            kind: Kind::Tube { a, b, ra, rb, seed },
            roofless: false,
            tint: None,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            system: 0,
        }
    }

    fn cavern(cavern: Cavern, tint: Option<Colour>) -> Self {
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for &(off, r) in &cavern.lobes[..cavern.n] {
            // Warped out to at most √(1 + WARP_UP) < 1.25 of its radii,
            // and the shell round it reaches 60 further, for tints.
            let reach = (r + 60.0) * 1.25;
            lo = lo.min(cavern.c + off - reach);
            hi = hi.max(cavern.c + off + reach);
        }
        Self {
            lo,
            hi,
            kind: Kind::Cavern(Box::new(cavern)),
            roofless: false,
            tint,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            system: 0,
        }
    }

    fn fissure(a: DVec3, dir: DVec3, len: f64, half: f64, height: f64, seed: u64) -> Self {
        let b = a + dir * len;
        let side = half + 40.0;
        Self {
            lo: DVec3::new(a.x.min(b.x) - side, a.y - height, a.z.min(b.z) - side),
            hi: DVec3::new(a.x.max(b.x) + side, a.y + height, a.z.max(b.z) + side),
            kind: Kind::Fissure {
                a,
                dir,
                len,
                half,
                height,
                seed,
            },
            roofless: false,
            tint: None,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            system: 0,
        }
    }

    pub(crate) fn room(lo: I64Vec3, hi: I64Vec3, roofless: bool, tint: Option<Colour>) -> Self {
        Self {
            lo: lo.as_dvec3(),
            hi: hi.as_dvec3(),
            kind: Kind::Box,
            roofless,
            tint,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            system: 0,
        }
    }

    fn contains(&self, p: DVec3) -> bool {
        if p.cmplt(self.lo).any() || p.cmpge(self.hi).any() {
            return false;
        }
        match &self.kind {
            Kind::Box => true,
            Kind::Cavern(c) => c.contains(p, 0.0),
            &Kind::Tube { a, b, ra, rb, seed } => {
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                let axis = a + ab * t;
                let r = ra + (rb - ra) * t;
                let d2 = (axis - p).length_squared();
                // A flatter floor: nothing much below the axis.
                if p.y < axis.y - r * 0.62 {
                    return false;
                }
                let (lo, hi) = (r * (1.0 - TUBE_WOBBLE), r * (1.0 + TUBE_WOBBLE));
                if d2 < lo * lo {
                    return true;
                }
                if d2 >= hi * hi {
                    return false;
                }
                let w =
                    r * (1.0 + TUBE_WOBBLE * gradient3(seed, p.x / 55.0, p.y / 40.0, p.z / 55.0));
                d2 < w * w
            }
            &Kind::Fissure {
                a,
                dir,
                len,
                half,
                height,
                seed,
            } => {
                let (dx, dz) = (p.x - a.x, p.z - a.z);
                let t = dx * dir.x + dz * dir.z;
                if t <= 0.0 || t >= len {
                    return false;
                }
                let v = (p.y - a.y) / height;
                // Narrowing up and down, and to its ends.
                let along = (4.0 * t * (len - t) / (len * len)).min(1.0);
                let w = half * (1.0 - v * v) * along;
                if w <= 0.0 {
                    return false;
                }
                let side = dz * dir.x - dx * dir.z
                    + 30.0 * gradient3(seed, p.x / 120.0, p.y / 110.0, p.z / 120.0);
                side.abs() < w
            }
        }
    }

    /// Whether `p` is open: inside, and over any magma.
    fn opens(&self, p: DVec3) -> bool {
        self.contains(p) && (self.molten || self.lava.is_none_or(|l| p.y >= l))
    }

    /// Whether `p` is in the shell round a tinted cavern or room (or in
    /// its lava, or the obsidian lava cools to round its shore).
    fn tints(&self, p: DVec3) -> Option<Colour> {
        if let (Some(l), Kind::Cavern(c)) = (self.lava, &self.kind) {
            if p.y < l && !self.molten && self.contains(p) {
                return Some(colour::MAGMA);
            }
            let shore = p.y < l + COURSE as f64 && p.y > l - 3.0 * COURSE as f64;
            if shore && c.contains(p, 50.0) {
                return Some(colour::OBSIDIAN);
            }
        }
        let tint = self.tint?;
        let Kind::Cavern(c) = &self.kind else {
            let inside = p.cmpge(self.lo - 30.0).all() && p.cmplt(self.hi + 30.0).all();
            return inside.then_some(tint);
        };
        c.contains(p, 60.0).then_some(tint)
    }

    /// Whether it's a box (a mine's stairway or corridor, a vault).
    pub fn is_room(&self) -> bool {
        matches!(self.kind, Kind::Box)
    }

    /// The highest point of its axis (a cave mouth's opening), in units.
    pub fn top(&self) -> (i64, i64, i64) {
        let p = match &self.kind {
            &Kind::Tube { a, b, .. } => {
                if a.y > b.y {
                    a
                } else {
                    b
                }
            }
            Kind::Cavern(c) => c.c,
            &Kind::Fissure { a, .. } => a,
            Kind::Box => (self.lo + self.hi) / 2.0,
        };
        (p.x as i64, p.y as i64, p.z as i64)
    }

    /// The surface of the lava lake in it, if it has one.
    pub fn lava(&self) -> Option<i64> {
        self.lava.map(|l| l as i64)
    }

    /// The heights it can open in the column through (x, z), at most:
    /// none if it misses the column. (Not its tinted shell.)
    fn column(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        if x < self.lo.x || x >= self.hi.x || z < self.lo.z || z >= self.hi.z {
            return None;
        }
        match &self.kind {
            Kind::Box => Some((self.lo.y, self.hi.y)),
            &Kind::Tube { a, b, ra, rb, .. } => {
                let r = ra.max(rb) * (1.0 + TUBE_WOBBLE);
                let (dx, dz) = (b.x - a.x, b.z - a.z);
                let flat = dx * dx + dz * dz;
                // Where along it the column comes nearest, in plan.
                let t = if flat > 0.0 {
                    (((x - a.x) * dx + (z - a.z) * dz) / flat).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (nx, nz) = (a.x + dx * t - x, a.z + dz * t - z);
                if nx * nx + nz * nz >= r * r {
                    return None;
                }
                // Within r of the column, the axis is at most this far
                // along from there.
                let span = if flat > 0.0 { r / flat.sqrt() } else { 1.0 };
                let (t0, t1) = ((t - span).max(0.0), (t + span).min(1.0));
                let (y0, y1) = (a.y + (b.y - a.y) * t0, a.y + (b.y - a.y) * t1);
                Some((y0.min(y1) - r, y0.max(y1) + r))
            }
            Kind::Cavern(c) => {
                let mut out: Option<(f64, f64)> = None;
                for &(off, r) in &c.lobes[..c.n] {
                    let (u, v) = ((x - c.c.x - off.x) / r.x, (z - c.c.z - off.z) / r.z);
                    // As far as warping reaches: √(1 + WARP_UP) < 1.25.
                    if u * u + v * v >= 1.25 * 1.25 {
                        continue;
                    }
                    let h = r.y * 1.25;
                    let y = c.c.y + off.y;
                    out = Some(out.map_or((y - h, y + h), |(a, b)| (a.min(y - h), b.max(y + h))));
                }
                out.map(|(a, b)| (a.max(c.floor - 12.0), b))
            }
            &Kind::Fissure { a, dir, half, .. } => {
                let side = (z - a.z) * dir.x - (x - a.x) * dir.z;
                (side.abs() < half + 31.0).then_some((self.lo.y, self.hi.y))
            }
        }
    }

    /// Whether it's carved right up through ground of height `surface`:
    /// a cave mouth, or a wet hollow under the sea, open to it.
    fn carves_under(&self, surface: i64) -> bool {
        self.roofless || (self.wet && surface < SEA_LEVEL)
    }

    /// Whether it's open to the sea in structure cell (x0, z0): caves
    /// under it have no roof kept over them.
    fn breaks_seabed(&self, wg: &WorldGen, (x0, z0): (i64, i64)) -> bool {
        (0..=2).any(|j| {
            (0..=2).any(|i| {
                let ground = wg.surface_height(x0 + i * CELL / 2, z0 + j * CELL / 2);
                ground < SEA_LEVEL && self.hi.y as i64 > ground - ROOF
            })
        })
    }

    /// How high water stands in it, if it does.
    fn level(&self) -> Option<i64> {
        self.wet.then_some(SEA_LEVEL).or(self.water)
    }

    /// What fills it, and how high, if anything does.
    fn filled(&self) -> Option<(i64, Fluid)> {
        let lava = self.lava.filter(|_| self.molten);
        self.level()
            .map(|l| (l, Fluid::Water))
            .or(lava.map(|l| (l as i64, Fluid::Lava)))
    }

    /// Whether it and `o` run into each other (or nearly) under `level`.
    pub(super) fn meets(&self, o: &Hollow, level: i64) -> bool {
        const STEP: f64 = 20.0;
        let lo = self.lo.max(o.lo) - STEP;
        let hi = (self.hi.min(o.hi) + STEP).min(DVec3::new(f64::MAX, level as f64, f64::MAX));
        if lo.cmpge(hi).any() {
            return false;
        }
        let near = |h: &Hollow, p: DVec3| {
            h.contains(p)
                || [DVec3::X, DVec3::Y, DVec3::Z]
                    .iter()
                    .any(|&d| h.contains(p + d * STEP) || h.contains(p - d * STEP))
        };
        let n = ((hi - lo) / STEP).ceil();
        (0..n.y as i64).any(|j| {
            (0..n.z as i64).any(|k| {
                (0..n.x as i64).any(|i| {
                    let p = lo + DVec3::new(i as f64, j as f64, k as f64) * STEP;
                    near(self, p) && near(o, p)
                })
            })
        })
    }

    /// A point on its axis (or its middle), for asking what's over it.
    fn top_point(&self) -> DVec3 {
        let (x, y, z) = self.top();
        DVec3::new(x as f64, y as f64, z as f64)
    }

    /// The lowest point it can reach, in units.
    pub fn bottom(&self) -> i64 {
        self.lo.y.floor() as i64
    }

    pub(crate) fn overlaps(&self, (x0, x1): (i64, i64), (z0, z1): (i64, i64)) -> bool {
        self.hi.x > x0 as f64
            && self.lo.x < x1 as f64
            && self.hi.z > z0 as f64
            && self.lo.z < z1 as f64
    }
}

/// The caves and caverns of cave cell (cx, cz), planned once per thread.
fn caves(wg: &WorldGen, cx: i64, cz: i64) -> Rc<Vec<Hollow>> {
    let key = (wg.seed, cx, cz);
    if let Some(c) = CAVES.with(|c| c.borrow().get(&key).cloned()) {
        return c;
    }
    let mut out = (*dug(wg, cx, cz)).clone();
    melt(wg, cx, cz, &mut out);
    flood(wg, cx, cz, &mut out);
    let out = Rc::new(out);
    CAVES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}

/// The same before any of them are flooded.
fn dug(wg: &WorldGen, cx: i64, cz: i64) -> Rc<Vec<Hollow>> {
    let key = (wg.seed, cx, cz);
    if let Some(c) = DUG.with(|c| c.borrow().get(&key).cloned()) {
        return c;
    }
    let out = Rc::new(plan_caves(wg, cx, cz));
    DUG.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}

/// Let water stand in some of cell (cx, cz)'s caves, more of those by a
/// river: partway up most, to the roof in some. It's laid as still water
/// (nothing runs until something's dug), so only where it's held in: each
/// system as high all through, under any way out into the open, and only
/// if no other cave, mine or vault runs into it under water.
fn flood(wg: &WorldGen, cx: i64, cz: i64, caves: &mut [Hollow]) {
    let h = hash2(wg.seed ^ FLOOD_SALT, cx, cz);
    let mut systems: Vec<u64> = caves.iter().map(|c| c.system).collect();
    systems.dedup();
    for system in systems {
        let own: Vec<&Hollow> = caves.iter().filter(|c| c.system == system).collect();
        let set = |c: &&Hollow| c.wet || c.lava.is_some() || c.water.is_some();
        if system == 0 || own.iter().any(set) {
            continue;
        }
        let by_river = own.iter().any(|c| {
            let p = c.top_point();
            let near = [(0, 0), (300, 0), (-300, 0), (0, 300), (0, -300)];
            near.iter()
                .any(|&(dx, dz)| wg.river(p.x as i64 + dx, p.z as i64 + dz).is_some())
        });
        let odds = if by_river { 75 } else { 25 };
        if range(h, 3 * system, 0, 100) >= odds {
            continue;
        }
        let low = own.iter().map(|c| c.lo.y).fold(f64::MAX, f64::min);
        let high = own
            .iter()
            .filter(|c| !c.roofless)
            .map(|c| c.hi.y)
            .fold(f64::MIN, f64::max);
        let share = if range(h, 3 * system + 1, 0, 5) == 0 {
            1.0
        } else {
            range(h, 3 * system + 2, 25, 65) as f64 / 100.0
        };
        let mut level = (low + (high - low) * share) as i64;
        // Well under the ground anywhere over it or right beside it: by a
        // cliff, or under an overhang, that can be lower than its roof.
        const APART: i64 = 2 * STUD;
        let round =
            |lo: f64, hi: f64| ((lo as i64 - APART)..=(hi as i64 + APART)).step_by(APART as usize);
        for m in &own {
            for z in round(m.lo.z, m.hi.z) {
                for x in round(m.lo.x, m.hi.x) {
                    let by = [(0, 0), (APART, 0), (-APART, 0), (0, APART), (0, -APART)];
                    let bottom = (by.iter())
                        .filter_map(|&(dx, dz)| m.column((x + dx) as f64, (z + dz) as f64))
                        .map(|(bottom, _)| bottom)
                        .fold(f64::MAX, f64::min);
                    if bottom < level as f64 {
                        let c = wg.column(x, z);
                        let ground = c.carve.map_or(c.height, |(from, _)| from.min(c.height));
                        level = level.min(ground - 3 * COURSE);
                    }
                }
            }
        }
        let level = level.div_euclid(PLATE) * PLATE;
        if (level as f64) < low + 2.0 * COURSE as f64 {
            continue;
        }
        // Everything else that might run into it.
        let span = |f: fn(DVec3) -> f64| {
            let lo = own.iter().map(|c| f(c.lo)).fold(f64::MAX, f64::min);
            let hi = own.iter().map(|c| f(c.hi)).fold(f64::MIN, f64::max);
            (lo as i64 - 2 * STUD, hi as i64 + 2 * STUD)
        };
        let (x, z) = (span(|p| p.x), span(|p| p.z));
        let cells = |(a, b): (i64, i64)| (a - CAVE).div_euclid(CAVE)..=(b + CAVE).div_euclid(CAVE);
        let mut others: Vec<Hollow> = super::city::hollows(wg.seed, x, z);
        for oz in cells(z) {
            for ox in cells(x) {
                let theirs = dug(wg, ox, oz);
                let apart = |o: &&Hollow| (ox, oz) != (cx, cz) || o.system != system;
                others.extend(theirs.iter().filter(apart).cloned());
            }
        }
        for (mx, mz) in mine_cells(x, z) {
            if let Some(m) = mine(wg, mx, mz).as_ref() {
                others.extend(m.hollows.iter().cloned());
            }
        }
        if own.iter().any(|c| others.iter().any(|o| c.meets(o, level))) {
            continue;
        }
        for c in caves.iter_mut().filter(|c| c.system == system) {
            c.water = Some(level);
        }
    }
}

/// The lava lakes of cell (cx, cz)'s caverns, where nothing else runs into
/// them under the lava for it to pour out by: those are real lava.
fn melt(wg: &WorldGen, cx: i64, cz: i64, caves: &mut [Hollow]) {
    for (k, own) in caves.iter_mut().enumerate() {
        let Some(level) = own.lava else { continue };
        let (x, z) = (
            (own.lo.x as i64 - 2 * STUD, own.hi.x as i64 + 2 * STUD),
            (own.lo.z as i64 - 2 * STUD, own.hi.z as i64 + 2 * STUD),
        );
        let cells = |(a, b): (i64, i64)| (a - CAVE).div_euclid(CAVE)..=(b + CAVE).div_euclid(CAVE);
        let clear = |o: &Hollow| {
            // (Water mustn't get at it from over it, either.)
            let to = if o.wet { SEA_LEVEL } else { level as i64 };
            !own.meets(o, to)
        };
        let mut held = super::city::hollows(wg.seed, x, z).iter().all(clear);
        for oz in cells(z) {
            for ox in cells(x) {
                held = held
                    && dug(wg, ox, oz)
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| (ox, oz, i) != (cx, cz, k))
                        .all(|(_, o)| clear(o));
            }
        }
        for (mx, mz) in mine_cells(x, z) {
            if let Some(m) = mine(wg, mx, mz).as_ref() {
                held = held && m.hollows.iter().all(clear);
            }
        }
        own.molten = held;
    }
}

/// A cavern at `c` with main radii `r`: one to three more lobes round
/// it, a floor cut through at `flat` of the way down, from draws `k..`
/// of `h`.
fn cavern(h: u64, k: u64, c: DVec3, r: DVec3, flat: f64, pillars: bool) -> Cavern {
    let mut lobes = [(DVec3::ZERO, r); LOBES];
    let n = 1 + (rnd(h, k) % 3) as usize + 1;
    for (i, lobe) in lobes.iter_mut().enumerate().take(n).skip(1) {
        let d = k + 10 * i as u64;
        let pct = |j: u64, lo: i64, hi: i64| range(h, d + j, lo, hi) as f64 / 100.0;
        let off = DVec3::new(
            r.x * pct(1, -85, 86),
            r.y * pct(2, -20, 30),
            r.z * pct(3, -85, 86),
        );
        let s = DVec3::new(pct(4, 35, 80), pct(5, 45, 90), pct(6, 35, 80));
        *lobe = (off, r * s);
    }
    Cavern {
        c,
        lobes,
        n,
        floor: c.y - r.y * flat,
        seed: rnd(h, k + 99),
        pillars,
    }
}

/// The system a sinkhole's caverns are.
const SUNKEN: u64 = 16;
/// How far from its sinkhole one can reach.
const SUNKEN_REACH: i64 = 700;

/// What's hollow round sinkhole `s`: its pit (first, as a room: the land
/// itself is dug out there), and the flooded cavern its pool runs on
/// into, if the ground around holds it in.
fn sunken(wg: &WorldGen, s: &super::rivers::Sink) -> Vec<Hollow> {
    let h = mix(s.at.x.to_bits() ^ s.at.y.to_bits().rotate_left(17));
    let out = s.radius * 1.2 + STUD as f64;
    let pit = Hollow::room(
        I64Vec3::new((s.at.x - out) as i64, s.bed(), (s.at.y - out) as i64),
        I64Vec3::new((s.at.x + out) as i64, s.lip, (s.at.y + out) as i64),
        false,
        None,
    );
    let r = DVec3::new(
        range(h, 1, 210, 330) as f64,
        range(h, 2, 100, 135) as f64,
        range(h, 3, 210, 330) as f64,
    );
    // Off to a side, but with all of the pit's pool in it.
    let (dx, dz) = HEADINGS[range(h, 4, 0, 16) as usize];
    let c = DVec3::new(s.at.x + dx * 60.0, s.pool as f64 + 25.0, s.at.y + dz * 60.0);
    let tint = (h >> 20 & 3 == 0).then_some(colour::DARK_BLUE);
    let mut cav = Hollow::cavern(cavern(h, 10, c, r, 0.8, h >> 22 & 1 == 0), tint);
    cav.water = Some(s.pool);
    cav.system = SUNKEN;
    let held = (cav.lo.z as i64..cav.hi.z as i64).step_by(40).all(|z| {
        (cav.lo.x as i64..cav.hi.x as i64).step_by(40).all(|x| {
            let in_pit = DVec2::new(x as f64, z as f64).distance(s.at) < out;
            in_pit || wg.surface_height(x, z) > s.pool + ROOF
        })
    });
    let mut out = vec![pit];
    out.extend(held.then_some(cav));
    out
}

/// Whether the ground over any of `points` is under the sea.
fn under_sea(wg: &WorldGen, points: impl IntoIterator<Item = DVec3>) -> bool {
    points
        .into_iter()
        .any(|p| wg.surface_height(p.x as i64, p.z as i64) < SEA_LEVEL)
}

/// A winding tunnel from `p` heading `heading` for `steps` stretches,
/// each a little wider or narrower than the last, from draws of `hw`.
fn worm(
    hw: u64,
    mut p: DVec3,
    mut heading: usize,
    steps: u64,
    out: &mut Vec<Hollow>,
) -> Vec<DVec3> {
    let mut r = range(hw, 5, 40, 80) as f64;
    let mut axis = vec![p];
    for s in 0..steps {
        let len = range(hw, 10 + s, 90, 160) as f64;
        heading = (heading + [15, 0, 1, 1, 15][(rnd(hw, 20 + s) % 5) as usize]) % 16;
        let (dx, dz) = HEADINGS[heading];
        let dy = range(hw, 30 + s, -45, 46) as f64;
        let q = p + DVec3::new(dx * len, dy, dz * len);
        let next = (r + range(hw, 50 + s, -18, 19) as f64).clamp(28.0, 95.0);
        out.push(Hollow::tube(p, q, r, next, rnd(hw, 60 + s)));
        p = q;
        r = next;
        axis.push(p);
    }
    axis
}

fn plan_caves(wg: &WorldGen, cx: i64, cz: i64) -> Vec<Hollow> {
    let h = hash2(wg.seed ^ CAVE_SALT, cx, cz);
    let (ox, oz) = (cx * CAVE, cz * CAVE);
    let mut out = Vec::new();
    // Now and then a cavern, deep down; a third of them (all of them in
    // magical woods) full of crystals.
    let mut hall = None;
    if h >> 40 & 3 == 0 {
        let (x, z) = (
            ox + range(h, 50, 300, CAVE - 300),
            oz + range(h, 51, 300, CAVE - 300),
        );
        let ground = wg.surface_height(x, z);
        let r = DVec3::new(
            range(h, 52, 160, 380) as f64,
            range(h, 53, 90, 170) as f64,
            range(h, 54, 160, 380) as f64,
        );
        let c = DVec3::new(
            x as f64,
            (ground - 600 - range(h, 55, 0, 400)) as f64,
            z as f64,
        );
        let magic = wg.biome(x, z) == super::Biome::Magical;
        let shade = if h >> 46 & 1 == 0 {
            colour::PURPLE
        } else {
            colour::DARK_BLUE
        };
        let tint = (magic || h >> 44 & 3 == 0).then_some(shade);
        let cav = cavern(h, 200, c, r, 0.55, h >> 42 & 1 == 0);
        let mut hollow = Hollow::cavern(cav, tint);
        let lobes = cav.lobes[..cav.n].iter().map(|&(o, _)| c + o);
        hollow.wet = under_sea(wg, lobes);
        hollow.system = 1;
        hall = Some((c, cav.floor, hollow.wet));
        out.push(hollow);
    }
    // Worms: a few winding tunnels, each within reach of its start; some
    // fork. The first leads out of the cavern, if there is one.
    for w in 0..(h % 3 + hall.is_some() as u64) {
        let hw = rnd(h, 100 + w);
        let (sx, sz) = (ox + range(hw, 1, 0, CAVE), oz + range(hw, 2, 0, CAVE));
        let ground = wg.surface_height(sx, sz);
        let depth = range(hw, 3, 150, 750);
        let start = match hall {
            Some((c, floor, _)) if w == 0 => DVec3::new(c.x, floor + 50.0, c.z),
            _ => DVec3::new(sx as f64, (ground - depth) as f64, sz as f64),
        };
        let heading = range(hw, 4, 0, 16) as usize;
        let first = out.len();
        let axis = worm(hw, start, heading, 6, &mut out);
        // Half of them fork partway, off to one side.
        if rnd(hw, 41).is_multiple_of(2) {
            let at = axis[range(hw, 42, 2, 5) as usize];
            let turn = [4, 12][(rnd(hw, 43) % 2) as usize];
            let more = worm(rnd(hw, 44), at, (heading + turn) % 16, 3, &mut out);
            let _ = more;
        }
        let mut wet = hall.is_some_and(|h| h.2 && w == 0);
        wet |= under_sea(wg, out[first..].iter().map(|t| t.top_point()));
        // A third of them open to the sky: a tunnel climbing back from the
        // start, away from where the worm heads, to the hillside.
        if rnd(hw, 40).is_multiple_of(3) && !wet {
            let (dx, dz) = HEADINGS[(heading + 8) % 16];
            if let Some(m) = mouth(wg, (cx, cz), start, (dx, dz), range(hw, 5, 40, 80) as f64) {
                out.push(m);
            }
        }
        // Half the wet ones climb to the seabed and open into the sea.
        if wet && rnd(hw, 45).is_multiple_of(2) {
            let (dx, dz) = HEADINGS[(heading + 8) % 16];
            if let Some(m) = sea_mouth(wg, (cx, cz), start, (dx, dz), range(hw, 5, 40, 80) as f64) {
                out.push(m);
            }
        }
        for t in &mut out[first..] {
            t.wet = wet;
            // (The first is the cavern's, if there's one.)
            t.system = 1 + w;
        }
        // The cavern and the tunnel out of it are one: wet or dry alike.
        if wet && w == 0 && hall.is_some() {
            out[0].wet = true;
        }
    }
    // A third of cells have a fissure: a tall crack in the rock.
    if h >> 36 & 3 == 1 {
        let (x, z) = (
            ox + range(h, 70, 100, CAVE - 100),
            oz + range(h, 71, 100, CAVE - 100),
        );
        let ground = wg.surface_height(x, z);
        let height = range(h, 72, 120, 320) as f64;
        let mid = (ground - ROOF - 40) as f64 - height - range(h, 73, 0, 400) as f64;
        let (dx, dz) = HEADINGS[range(h, 74, 0, 16) as usize];
        let len = range(h, 75, 300, 750) as f64;
        let a = DVec3::new(x as f64, mid, z as f64);
        let dir = DVec3::new(dx, 0.0, dz);
        let mut f = Hollow::fissure(a, dir, len, range(h, 76, 12, 26) as f64, height, rnd(h, 77));
        f.system = 8;
        f.wet = under_sea(wg, [a, a + dir * (len / 2.0), a + dir * len]);
        out.push(f);
    }
    // Rarely, far down in the deep layers, a great cavern with a lake of
    // lava across its floor.
    if h >> 48 & 15 == 0 {
        let (x, z) = (
            ox + range(h, 60, 200, CAVE - 200),
            oz + range(h, 61, 200, CAVE - 200),
        );
        let r = DVec3::new(
            range(h, 62, 400, 800) as f64,
            range(h, 63, 220, 340) as f64,
            range(h, 64, 400, 800) as f64,
        );
        let c = DVec3::new(x as f64, range(h, 65, -2700, -2300) as f64, z as f64);
        let mut cav = Hollow::cavern(cavern(h, 300, c, r, 0.85, true), None);
        let level = (c.y - r.y * 0.4) as i64;
        cav.lava = Some(level.div_euclid(PLATE) as f64 * PLATE as f64);
        out.push(cav);
    }
    // Sinkholes: what would run into one isn't there.
    let near = super::rivers::sinks(
        wg.seed,
        (ox - 2 * CAVE, ox + 3 * CAVE),
        (oz - 2 * CAVE, oz + 3 * CAVE),
    );
    for s in near {
        let mut hollows = sunken(wg, &s);
        let mut gone: Vec<u64> = Vec::new();
        for c in &out {
            if c.system != 0 && hollows.iter().any(|h| c.meets(h, s.lip)) {
                gone.push(c.system);
            }
        }
        out.retain(|c| !gone.contains(&c.system));
        if (s.at.x as i64).div_euclid(CAVE) == cx && (s.at.y as i64).div_euclid(CAVE) == cz {
            out.extend(hollows.drain(1..));
        }
    }
    // Nor what would run into a road's tunnel.
    // (Asked only of the ground they're in: finding roads is slow.)
    let round = |of: fn(&DVec3) -> f64| {
        let lo = out.iter().map(|c| of(&c.lo)).fold(f64::MAX, f64::min);
        let hi = out.iter().map(|c| of(&c.hi)).fold(f64::MIN, f64::max);
        (lo.floor() as i64 - 40, hi.ceil() as i64 + 40)
    };
    let bored = if out.is_empty() {
        Vec::new()
    } else {
        super::roads::bored(wg.seed, round(|p| p.x), round(|p| p.z))
    };
    if !bored.is_empty() {
        let into = |c: &Hollow| bored.iter().any(|b| c.meets(b, i64::MAX));
        let gone: Vec<u64> = out.iter().filter(|c| into(c)).map(|c| c.system).collect();
        out.retain(|c| !gone.contains(&c.system));
    }
    out
}

/// Whether hollow `h`, open to the sky, would cut into a river's bed or
/// the banks that hold it in (its water's laid still: it wouldn't run in).
fn cuts_river(wg: &WorldGen, h: &Hollow) -> bool {
    // Its banks, and a stud beyond.
    let edge = 3 * STUD;
    let studs = |lo: f64, hi: f64| {
        let from = (lo as i64 - edge).div_euclid(STUD) * STUD + STUD / 2;
        (from..hi as i64 + edge).step_by(STUD as usize)
    };
    studs(h.lo.z, h.hi.z).any(|z| {
        studs(h.lo.x, h.hi.x).any(|x| {
            let Some(r) = wg.river(x, z) else {
                return false;
            };
            // Under it, with rock between, is fine.
            let over = || {
                let bed = wg.surface_height(x, z).min(r.level) - ROOF;
                [(0, 0), (edge, 0), (-edge, 0), (0, edge), (0, -edge)]
                    .iter()
                    .filter_map(|&(dx, dz)| h.column((x + dx) as f64, (z + dz) as f64))
                    .any(|(_, top)| top.min(h.hi.y) > bed as f64)
            };
            r.wet() && over()
        })
    })
}

/// Whether hollow `h` of cave cell `cell` keeps within `CAVE` of it: what
/// goes further isn't found by all it reaches.
fn found(h: &Hollow, (cx, cz): (i64, i64)) -> bool {
    let within =
        |lo: f64, hi: f64, c: i64| lo > ((c - 1) * CAVE) as f64 && hi < ((c + 2) * CAVE) as f64;
    within(h.lo.x, h.hi.x, cx) && within(h.lo.z, h.hi.z, cz)
}

/// A cave mouth from `start` up towards heading (dx, dz): the first point
/// on a slope of about 1 in 2 that's in the open, a little above the
/// ground, and not in a town or under the sea; or none within reach.
fn mouth(
    wg: &WorldGen,
    cell: (i64, i64),
    start: DVec3,
    (dx, dz): (f64, f64),
    r: f64,
) -> Option<Hollow> {
    for step in 1..=24 {
        let run = step as f64 * 50.0;
        let q = start + DVec3::new(dx * run, run * 0.55, dz * run);
        let (x, z) = (q.x as i64, q.z as i64);
        let ground = wg.surface_height(x, z);
        if q.y < (ground + r as i64 / 3) as f64 {
            continue;
        }
        let wet = ground < SEA_LEVEL + BEACH_HEIGHT;
        let built = super::towns::at(wg.seed, x, z, true).is_some()
            || super::roads::covers(wg.seed, (x - 200, x + 200), (z - 200, z + 200))
            || super::city::covers(wg.seed, (x - 200, x + 200), (z - 200, z + 200));
        if wet || built {
            return None;
        }
        let mut h = Hollow::tube(start, q, r, r * 0.8, mix(start.x.to_bits() ^ q.z.to_bits()));
        h.roofless = true;
        if !found(&h, cell) || cuts_river(wg, &h) {
            return None;
        }
        return Some(h);
    }
    None
}

/// A way up from `start` towards heading (dx, dz) to the seabed: the
/// first point on a slope of about 1 in 2 past the seabed, still under
/// the sea; or none within reach.
fn sea_mouth(
    wg: &WorldGen,
    cell: (i64, i64),
    start: DVec3,
    (dx, dz): (f64, f64),
    r: f64,
) -> Option<Hollow> {
    for step in 1..=40 {
        let run = step as f64 * 50.0;
        let q = start + DVec3::new(dx * run, run * 0.55, dz * run);
        let ground = wg.surface_height(q.x as i64, q.z as i64);
        if ground >= SEA_LEVEL {
            return None;
        }
        if q.y > ground as f64 + r / 3.0 {
            // Not under jetties, whose piles stand there.
            let (x, z) = (q.x as i64, q.z as i64);
            let (xs, zs) = ((x - 200, x + 200), (z - 200, z + 200));
            if super::towns::covers(wg.seed, xs, zs) || super::city::covers(wg.seed, xs, zs) {
                return None;
            }
            let seed = mix(q.x.to_bits() ^ start.z.to_bits());
            return Some(Hollow::tube(start, q, r, r, seed)).filter(|h| found(h, cell));
        }
    }
    None
}

/// An old mine: a stairway down from a hillside, then corridors.
pub struct Mine {
    hollows: Vec<Hollow>,
    /// The stairway's footprint, which structures keep clear of.
    entrance: (i64, i64, i64, i64),
    /// Corridors as (x0, z0, x1, z1, floor, along x).
    corridors: Vec<(i64, i64, i64, i64, i64, bool)>,
    /// Stair slices as (x0, z0, x1, z1, floor, along x).
    steps: Vec<(i64, i64, i64, i64, i64, bool)>,
    /// Dead ends, where chests stand: (x, z) of a 4 × 2 spot, and floor.
    ends: Vec<(i64, i64, i64)>,
    seed: u64,
}

type Cache<T> = RefCell<Map<(u64, i64, i64), Rc<T>>>;
/// Plans kept per thread before the caches start over.
const CACHE: usize = 512;

thread_local! {
    static MINES: Cache<Option<Mine>> = RefCell::new(Map::default());
    static MINE_PIECES: Cache<Vec<Piece>> = RefCell::new(Map::default());
    static CAVES: Cache<Vec<Hollow>> = RefCell::new(Map::default());
    static DUG: Cache<Vec<Hollow>> = RefCell::new(Map::default());
    static CAVERN_PIECES: Cache<Vec<Piece>> = RefCell::new(Map::default());
}

/// Whether mine cell (mx, mz) is one that might have a mine (cheap).
fn may_have_mine(wg: &WorldGen, mx: i64, mz: i64) -> bool {
    (mx, mz) == HOME_MINE || hash2(wg.seed ^ MINE_SALT, mx, mz) % 100 < MINE_CHANCE
}

/// The mine in mine cell (mx, mz), if there is one, planned once per
/// thread (it's a pure function of the seed and cell).
pub fn mine(wg: &WorldGen, mx: i64, mz: i64) -> Rc<Option<Mine>> {
    if !may_have_mine(wg, mx, mz) {
        return Rc::new(None);
    }
    let key = (wg.seed, mx, mz);
    if let Some(m) = MINES.with(|c| c.borrow().get(&key).cloned()) {
        return m;
    }
    let m = Rc::new(plan_mine(wg, mx, mz));
    MINES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, m.clone());
    });
    m
}

impl Mine {
    /// The stairway's footprint.
    pub fn entrance(&self) -> (i64, i64, i64, i64) {
        self.entrance
    }

    /// The middle of the cavern the mine broke into, if it did.
    pub fn cavern(&self) -> Option<DVec3> {
        self.hollows.iter().find_map(|h| match &h.kind {
            Kind::Cavern(c) => Some(c.c),
            _ => None,
        })
    }

    /// Points along the mine, a corridor's middle and dead end each.
    pub fn places(&self) -> Vec<(i64, i64)> {
        self.corridors
            .iter()
            .flat_map(|&(x0, z0, x1, z1, _, _)| {
                [((x0 + x1) / 2, (z0 + z1) / 2), (x0, z0), (x1, z1)]
            })
            .collect()
    }
}

/// The floor rectangle `from..from + len` studs along `dir` of a corridor
/// whose start edge is centred on (x, z).
fn rect(x: i64, z: i64, dir: (i64, i64), from: i64, len: i64) -> (i64, i64, i64, i64) {
    let half = WIDE / 2 * STUD;
    let (a, b) = (from * STUD, (from + len) * STUD);
    match dir {
        (1, 0) => (x + a, z - half, x + b, z + half),
        (-1, 0) => (x - b, z - half, x - a, z + half),
        (0, 1) => (x - half, z + a, x + half, z + b),
        _ => (x - half, z - b, x + half, z - a),
    }
}

/// The mine in mine cell (mx, mz), if there is one.
fn plan_mine(wg: &WorldGen, mx: i64, mz: i64) -> Option<Mine> {
    let h = hash2(wg.seed ^ MINE_SALT, mx, mz);
    // The mine by the origin tries harder to find a place.
    let tries = if (mx, mz) == HOME_MINE { 24 } else { 1 };
    (0..tries).find_map(|t| try_mine(wg, mx, mz, if t == 0 { h } else { rnd(h, 1000 + t) }))
}

fn try_mine(wg: &WorldGen, mx: i64, mz: i64, h: u64) -> Option<Mine> {
    let (ox, oz) = (mx * MINE, mz * MINE);
    let snap = |v: i64| v.div_euclid(STUD) * STUD;
    let (ex, ez) = (
        snap(ox + range(h, 1, 700, MINE - 700)),
        snap(oz + range(h, 2, 700, MINE - 700)),
    );
    let ground = wg.surface_height(ex, ez);
    if ground < SEA_LEVEL + BEACH_HEIGHT {
        return None;
    }
    // Dig into the hill: towards the highest ground nearby.
    let dirs = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let dir = *dirs
        .iter()
        .max_by_key(|(dx, dz)| wg.surface_height(ex + dx * 300, ez + dz * 300))
        .expect("four directions");
    let lowest = (-6..=6)
        .flat_map(|j| (-6..=6).map(move |i| (i, j)))
        .map(|(i, j)| wg.surface_height(ex + i * 200, ez + j * 200))
        .min()
        .expect("samples");
    let top = (ground - PLATE).div_euclid(COURSE) * COURSE;
    let floor = (lowest - MINE_DEPTH).div_euclid(COURSE) * COURSE;
    if floor >= top {
        return None;
    }
    let inside = |(x0, z0, x1, z1): (i64, i64, i64, i64)| {
        x0 >= ox + 100 && z0 >= oz + 100 && x1 <= ox + MINE - 100 && z1 <= oz + MINE - 100
    };
    let mut m = Mine {
        hollows: Vec::new(),
        entrance: (0, 0, 0, 0),
        corridors: Vec::new(),
        steps: Vec::new(),
        ends: Vec::new(),
        seed: h,
    };
    // The stairway: one course down every two studs.
    let n = (top - floor) / COURSE;
    let along_x = dir.1 == 0;
    let whole = rect(ex, ez, dir, 0, 2 * n);
    if !inside(whole) {
        return None;
    }
    m.entrance = whole;
    // Not into a river: the way in is open to the sky all along.
    let way = |y: i64| I64Vec3::new(whole.0, y, whole.1);
    let way = Hollow::room(
        way(floor),
        I64Vec3::new(whole.2, top + 4 * COURSE, whole.3),
        true,
        None,
    );
    if cuts_river(wg, &way) {
        return None;
    }
    // Nor anywhere near a sinkhole.
    let sinks = |near: i64| {
        super::rivers::sinks(
            wg.seed,
            (ox - near, ox + MINE + near),
            (oz - near, oz + MINE + near),
        )
    };
    if !sinks(600).is_empty() {
        return None;
    }
    // Not into a town or a city, nor through a road.
    let round = (
        (whole.0 - 200, whole.2 + 200),
        (whole.1 - 200, whole.3 + 200),
    );
    if super::towns::covers(wg.seed, round.0, round.1)
        || super::city::covers(wg.seed, round.0, round.1)
        || super::roads::covers(wg.seed, round.0, round.1)
    {
        return None;
    }
    for k in 0..n {
        let (x0, z0, x1, z1) = rect(ex, ez, dir, 2 * k, 2);
        let y = top - k * COURSE;
        m.steps.push((x0, z0, x1, z1, y, along_x));
        // Open to the sky above the step, so the way in is a cutting.
        m.hollows.push(Hollow::room(
            I64Vec3::new(x0, y, z0),
            I64Vec3::new(x1, y + TALL.max(top + 4 * COURSE - y), z1),
            true,
            None,
        ));
    }
    // The main corridor carries on, and branches leave it to both sides.
    let start = 2 * n;
    let mut len = range(h, 3, 40, 100);
    while len > 10 && !inside(rect(ex, ez, dir, start, len)) {
        len -= 10;
    }
    if len <= 10 {
        return None;
    }
    let corridor = |m: &mut Mine, r: (i64, i64, i64, i64), along_x: bool| {
        m.corridors.push((r.0, r.1, r.2, r.3, floor, along_x));
        m.hollows.push(Hollow::room(
            I64Vec3::new(r.0, floor, r.1),
            I64Vec3::new(r.2, floor + TALL, r.3),
            false,
            None,
        ));
    };
    corridor(&mut m, rect(ex, ez, dir, start, len), along_x);
    let (dx, dz) = dir;
    let end = (
        ex + dx * (start + len) * STUD,
        ez + dz * (start + len) * STUD,
    );
    m.ends.push(chest_spot(end, dir, floor));
    let mut ends = vec![(end, dir)];
    for b in 0..range(h, 4, 1, 4) {
        let at = start + range(h, 10 + b as u64, 4, len - WIDE / 2);
        let side = if rnd(h, 20 + b as u64) & 1 == 0 {
            (-dz, dx)
        } else {
            (dz, -dx)
        };
        let (cx, cz) = (ex + dx * at * STUD, ez + dz * at * STUD);
        let mut blen = range(h, 30 + b as u64, 20, 70);
        while blen > 8 && !inside(rect(cx, cz, side, WIDE / 2, blen)) {
            blen -= 8;
        }
        if blen <= 8 {
            continue;
        }
        corridor(&mut m, rect(cx, cz, side, WIDE / 2, blen), side.1 == 0);
        let bend = (
            cx + side.0 * (WIDE / 2 + blen) * STUD,
            cz + side.1 * (WIDE / 2 + blen) * STUD,
        );
        m.ends.push(chest_spot(bend, side, floor));
        ends.push((bend, side));
    }
    // Half the mines (and the one by the origin) broke into a crystal
    // cavern at one of their dead ends.
    if (mx, mz) == HOME_MINE || h >> 50 & 1 == 0 {
        let ((x, z), d) = ends[(rnd(h, 60) % ends.len() as u64) as usize];
        let r = DVec3::new(260.0, 130.0, 260.0);
        let c = DVec3::new(
            (x + d.0 * 240) as f64,
            (floor + 90) as f64,
            (z + d.1 * 240) as f64,
        );
        let tint = if h >> 52 & 1 == 0 {
            colour::PURPLE
        } else {
            colour::DARK_BLUE
        };
        // Its floor level with the corridor's.
        let cav = cavern(h, 400, c, r, 90.0 / r.y, rnd(h, 53).is_multiple_of(2));
        m.hollows.push(Hollow::cavern(cav, Some(tint)));
    }
    // Nor into the flooded cavern of one further off.
    let into = |s: &super::rivers::Sink| {
        let theirs = sunken(wg, s);
        (m.hollows.iter()).any(|h| theirs.iter().any(|o| h.meets(o, s.lip)))
    };
    if sinks(MINE_REACH + SUNKEN_REACH).iter().any(into) {
        return None;
    }
    // Nor into a road's tunnel.
    let near = MINE_REACH;
    let bored = super::roads::bored(
        wg.seed,
        (ox - near, ox + MINE + near),
        (oz - near, oz + MINE + near),
    );
    if (m.hollows.iter()).any(|h| bored.iter().any(|b| h.meets(b, i64::MAX))) {
        return None;
    }
    Some(m)
}

/// Where a 4 × 2 chest goes at the dead end (x, z) of a corridor heading
/// `dir`: against the end wall, in the middle.
fn chest_spot((x, z): (i64, i64), dir: (i64, i64), floor: i64) -> (i64, i64, i64) {
    match dir {
        (1, 0) => (x - 4 * STUD, z - STUD, floor),
        (-1, 0) => (x, z - STUD, floor),
        (0, 1) => (x - 2 * STUD, z - 2 * STUD, floor),
        _ => (x - 2 * STUD, z, floor),
    }
}

/// How far past its cell a mine can reach (its cavern, beyond a dead end
/// near the cell's edge).
const MINE_REACH: i64 = 600;

/// The mine cells whose mines can reach into an area.
fn mine_cells(x: (i64, i64), z: (i64, i64)) -> impl Iterator<Item = (i64, i64)> {
    let r = MINE_REACH;
    let (mx0, mx1) = ((x.0 - r).div_euclid(MINE), (x.1 - 1 + r).div_euclid(MINE));
    let (mz0, mz1) = ((z.0 - r).div_euclid(MINE), (z.1 - 1 + r).div_euclid(MINE));
    (mz0..=mz1).flat_map(move |mz| (mx0..=mx1).map(move |mx| (mx, mz)))
}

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
    out
}

/// Answers which plate cells are open, from a set of hollows.
pub struct Carver<'a> {
    wg: &'a WorldGen,
    hollows: Vec<Hollow>,
}

impl<'a> Carver<'a> {
    pub fn new(wg: &'a WorldGen, x: (i64, i64), z: (i64, i64)) -> Self {
        Self {
            wg,
            hollows: hollows(wg, x, z),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hollows.is_empty()
    }

    /// Whether the cell of stud column (x, z) (its corner) and the plate
    /// starting at `y` is open, given the column's surface height.
    pub fn open_under(&self, x: i64, y: i64, z: i64, surface: i64) -> bool {
        let p = DVec3::new(
            (x + STUD / 2) as f64,
            (y + PLATE / 2) as f64,
            (z + STUD / 2) as f64,
        );
        let roofed = y + PLATE <= surface - ROOF;
        self.hollows
            .iter()
            .any(|h| (roofed || h.carves_under(surface)) && h.opens(p))
    }

    /// Whether the cell is full of water or lava: open in a flooded hollow, under
    /// its level (the sea's, in a wet one) and under the ground.
    fn flooded(&self, x: i64, y: i64, z: i64) -> bool {
        let s = self.surface(x, z);
        let ground = (s + PLATE / 2).div_euclid(PLATE) * PLATE;
        if y + PLATE > ground {
            return false;
        }
        let p = DVec3::new(
            (x + STUD / 2) as f64,
            (y + PLATE / 2) as f64,
            (z + STUD / 2) as f64,
        );
        let roofed = y + PLATE <= s - ROOF;
        self.hollows
            .iter()
            .filter(|h| h.filled().is_some_and(|(l, _)| y + PLATE <= l))
            .any(|h| (roofed || h.carves_under(s)) && h.opens(p))
    }

    fn surface(&self, x: i64, z: i64) -> i64 {
        self.wg.surface_height(x + STUD / 2, z + STUD / 2)
    }

    pub fn open(&self, x: i64, y: i64, z: i64) -> bool {
        self.open_under(x, y, z, self.surface(x, z))
    }

    /// Whether the cell is ground: under the (plate-rounded) surface and
    /// not hollowed out.
    fn solid(&self, x: i64, y: i64, z: i64) -> bool {
        let s = self.surface(x, z);
        y + PLATE <= (s + PLATE / 2).div_euclid(PLATE) * PLATE && !self.open_under(x, y, z, s)
    }

    /// The tint of the wall at point `p`, if any.
    pub fn tint(&self, p: DVec3) -> Option<Colour> {
        self.hollows.iter().find_map(|h| h.tints(p))
    }

    /// Call `f` with every open cell of the region, as (x / STUD, y /
    /// PLATE, z / STUD), given each column's surface, and what
    /// it's full of: under its level in a flooded hollow, and under the
    /// ground (over it is the sea's).
    pub fn each_open(
        &self,
        x: (i64, i64),
        y: (i64, i64),
        z: (i64, i64),
        surface: impl Fn(i64, i64) -> i64,
        mut f: impl FnMut(i64, i64, i64, Option<Fluid>),
    ) {
        for h in &self.hollows {
            let lo =
                |v: f64, min: i64, step: i64| ((v.floor() as i64).div_euclid(step) * step).max(min);
            let hi = |v: f64, max: i64| (v.ceil() as i64).min(max);
            let (x0, x1) = (lo(h.lo.x, x.0, STUD), hi(h.hi.x, x.1));
            let (z0, z1) = (lo(h.lo.z, z.0, STUD), hi(h.hi.z, z.1));
            let mut cz = z0;
            while cz < z1 {
                let mut cx = x0;
                while cx < x1 {
                    let Some((ylo, yhi)) = h.column((cx + STUD / 2) as f64, (cz + STUD / 2) as f64)
                    else {
                        cx += STUD;
                        continue;
                    };
                    let (y0, y1) = (lo(ylo.max(h.lo.y), y.0, PLATE), hi(yhi.min(h.hi.y), y.1));
                    if y0 >= y1 {
                        cx += STUD;
                        continue;
                    }
                    let s = surface(cx, cz);
                    let roofed_below = s - ROOF;
                    let open_above = h.carves_under(s);
                    let ground = (s + PLATE / 2).div_euclid(PLATE) * PLATE;
                    let mut cy = y0;
                    while cy < y1 {
                        let p = DVec3::new(
                            (cx + STUD / 2) as f64,
                            (cy + PLATE / 2) as f64,
                            (cz + STUD / 2) as f64,
                        );
                        if (open_above || cy + PLATE <= roofed_below) && h.opens(p) {
                            let flooded = h
                                .filled()
                                .filter(|(l, _)| cy + PLATE <= (*l).min(ground))
                                .map(|(_, fluid)| fluid);
                            f(
                                cx / STUD,
                                cy.div_euclid(PLATE),
                                cz.div_euclid(STUD),
                                flooded,
                            );
                        }
                        cy += PLATE;
                    }
                    cx += STUD;
                }
                cz += STUD;
            }
        }
    }

    /// Whether a piece of `size` at `p` fits: every cell it fills is open,
    /// and (if `standing`) every cell under its footprint is ground.
    fn fits(&self, p: I64Vec3, size: glam::IVec3, standing: bool) -> bool {
        let (w, d, t) = (
            size.x as i64 / STUD,
            size.z as i64 / STUD,
            (size.y as i64 + PLATE - 1) / PLATE,
        );
        (0..d).all(|j| {
            (0..w).all(|i| {
                let (x, z) = (p.x + i * STUD, p.z + j * STUD);
                (0..t).all(|k| {
                    let y = p.y + k * PLATE;
                    self.open(x, y, z) && !self.flooded(x, y, z)
                }) && (!standing || self.solid(x, p.y - PLATE, z))
            })
        })
    }
}

/// Ore: some deep stone is gold or iron instead.
pub fn ore(wg: &WorldGen, p: I64Vec3) -> Option<Colour> {
    let h = hash2(
        wg.seed ^ ORE_SALT ^ (p.y as u64).wrapping_mul(0x2545_f491_4f6c_dd1d),
        p.x,
        p.z,
    );
    match h % 1000 {
        0..12 => Some(colour::GOLD_ORE),
        12..30 => Some(colour::IRON_ORE),
        _ => None,
    }
}

/// Pieces of a group, kept only if all of them fit.
struct Group<'a, 'b> {
    carver: &'a Carver<'b>,
    s: &'a Shapes,
    b: Build<'a>,
    /// Which pieces must stand on ground.
    standing: Vec<bool>,
}

impl<'a, 'b> Group<'a, 'b> {
    fn new(carver: &'a Carver<'b>, s: &'a Shapes) -> Self {
        Self {
            carver,
            s,
            b: Build::new(s),
            standing: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, name: &str, x: i64, y: i64, z: i64, yaw: u8, c: Colour, standing: bool) {
        self.b.put(name, x, y, z, yaw, c);
        self.standing.push(standing);
    }

    fn fill(&mut self, x: i64, y: i64, z: i64, w: i64, d: i64, c: Colour) {
        let before = self.b.out.len();
        self.b.fill(x, y, z, w, d, true, c);
        self.standing.resize(self.b.out.len().max(before), false);
    }

    fn finish(self, out: &mut Vec<Piece>) {
        let ok = self
            .b
            .out
            .iter()
            .zip(&self.standing)
            .all(|(&(p, shape, o, _), &standing)| {
                self.carver.fits(p, self.s.size(shape, o), standing)
            });
        if ok {
            out.extend(self.b.out);
        }
    }
}

/// The pieces inside a mine: timbers with lamps, rails, carts, chests,
/// and the crystals of its cavern.
fn mine_pieces(wg: &WorldGen, mx: i64, mz: i64) -> Rc<Vec<Piece>> {
    let key = (wg.seed, mx, mz);
    if let Some(p) = MINE_PIECES.with(|c| c.borrow().get(&key).cloned()) {
        return p;
    }
    let plan = mine(wg, mx, mz);
    let pieces = Rc::new(match plan.as_ref() {
        Some(m) => furnish(wg, m, mx, mz),
        None => Vec::new(),
    });
    MINE_PIECES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, pieces.clone());
    });
    pieces
}

fn furnish(wg: &WorldGen, m: &Mine, mx: i64, mz: i64) -> Vec<Piece> {
    let s = &wg.structures;
    let carver = Carver::new(
        wg,
        (mx * MINE - CAVE, (mx + 1) * MINE + CAVE),
        (mz * MINE - CAVE, (mz + 1) * MINE + CAVE),
    );
    let mut out = Vec::new();
    let timber = colour::PLANKS;
    // A frame across a corridor at the strip (x0, z0)-(x1, z1), one stud
    // deep, on `floor`.
    let frame =
        |out: &mut Vec<Piece>, (x0, z0, x1, z1): (i64, i64, i64, i64), floor: i64, lamp: bool| {
            let mut g = Group::new(&carver, s);
            let (far_x, far_z) = (x1 - STUD, z1 - STUD);
            for k in 0..5 {
                g.put("brick_1x1", x0, floor + k * COURSE, z0, 0, timber, k == 0);
                g.put(
                    "brick_1x1",
                    far_x,
                    floor + k * COURSE,
                    far_z,
                    0,
                    timber,
                    k == 0,
                );
            }
            g.fill(
                x0,
                floor + 5 * COURSE,
                z0,
                (x1 - x0) / STUD,
                (z1 - z0) / STUD,
                timber,
            );
            if lamp {
                let (mx, mz) = ((x0 + x1) / 2, (z0 + z1) / 2);
                let (lx, lz) = (
                    (mx - STUD / 2).div_euclid(STUD) * STUD,
                    (mz - STUD / 2).div_euclid(STUD) * STUD,
                );
                g.put(
                    "round_plate_1x1",
                    lx,
                    floor + 5 * COURSE - PLATE,
                    lz,
                    0,
                    colour::FLAME,
                    false,
                );
            }
            g.finish(out);
        };
    let strip = |(x0, z0, x1, z1): (i64, i64, i64, i64), along_x: bool, t: i64| {
        if along_x {
            (x0 + t * STUD, z0, x0 + (t + 1) * STUD, z1)
        } else {
            (x0, z0 + t * STUD, x1, z0 + (t + 1) * STUD)
        }
    };
    for (k, &(x0, z0, x1, z1, floor, along_x)) in m.steps.iter().enumerate() {
        if k % 4 == 2 {
            frame(
                &mut out,
                strip((x0, z0, x1, z1), along_x, 0),
                floor,
                k % 16 == 10,
            );
        }
    }
    for (c, &(x0, z0, x1, z1, floor, along_x)) in m.corridors.iter().enumerate() {
        let r = (x0, z0, x1, z1);
        let len = if along_x {
            (x1 - x0) / STUD
        } else {
            (z1 - z0) / STUD
        };
        let mut t = 4;
        while t < len - 1 {
            frame(&mut out, strip(r, along_x, t), floor, (t / 8) % 4 == 1);
            t += 8;
        }
        // Rails down the middle, with now and then a cart of gold on them.
        let mut cart_at = if rnd(m.seed, 70 + c as u64).is_multiple_of(3) {
            range(m.seed, 80 + c as u64, 6, (len - 6).max(7))
        } else {
            -100
        };
        // No cart where another corridor crosses (it'd sit on its rails).
        let (cx, cz) = if along_x {
            (x0 + cart_at * STUD, z0 + STUD)
        } else {
            (x0 + STUD, z0 + cart_at * STUD)
        };
        if m.corridors
            .iter()
            .enumerate()
            .any(|(o, &(a0, b0, a1, b1, _, _))| {
                o != c && a0 < cx + 4 * STUD && a1 > cx && b0 < cz + 4 * STUD && b1 > cz
            })
        {
            cart_at = -100;
        }
        let mut t = 0;
        while t + 2 <= len {
            // Rails are two studs long: none that reach under the cart.
            if t + 2 > cart_at && t < cart_at + 4 {
                t += 2;
                continue;
            }
            // Not under a chest.
            let (rx, rz) = if along_x {
                (x0 + t * STUD, z0)
            } else {
                (x0, z0 + t * STUD)
            };
            let (rw, rd) = if along_x {
                (2 * STUD, z1 - z0)
            } else {
                (x1 - x0, 2 * STUD)
            };
            let chest = m.ends.iter().any(|&(cx, cz, _)| {
                cx < rx + rw && cx + 4 * STUD > rx && cz < rz + rd && cz + 2 * STUD > rz
            });
            if chest {
                t += 2;
                continue;
            }
            let mut g = Group::new(&carver, s);
            for rail in [WIDE / 2 - 1, WIDE / 2] {
                let (x, z, yaw) = if along_x {
                    (x0 + t * STUD, z0 + rail * STUD, 1)
                } else {
                    (x0 + rail * STUD, z0 + t * STUD, 0)
                };
                g.put("tile_1x2", x, floor, z, yaw, colour::DARK_GREY, true);
            }
            g.finish(&mut out);
            t += 2;
        }
        if cart_at >= 0 {
            let mut g = Group::new(&carver, s);
            let (x, z) = if along_x {
                (x0 + cart_at * STUD, z0 + STUD)
            } else {
                (x0 + STUD, z0 + cart_at * STUD)
            };
            g.put("plate_4x4", x, floor, z, 0, colour::DARK_GREY, true);
            let y = floor + PLATE;
            if along_x {
                g.put("brick_1x4", x, y, z, 1, colour::PLANKS_DARK, false);
                g.put(
                    "brick_1x4",
                    x,
                    y,
                    z + 3 * STUD,
                    1,
                    colour::PLANKS_DARK,
                    false,
                );
                g.put("brick_1x2", x, y, z + STUD, 0, colour::PLANKS_DARK, false);
                g.put(
                    "brick_1x2",
                    x + 3 * STUD,
                    y,
                    z + STUD,
                    0,
                    colour::PLANKS_DARK,
                    false,
                );
            } else {
                g.put("brick_1x4", x, y, z, 0, colour::PLANKS_DARK, false);
                g.put(
                    "brick_1x4",
                    x + 3 * STUD,
                    y,
                    z,
                    0,
                    colour::PLANKS_DARK,
                    false,
                );
                g.put("brick_1x2", x + STUD, y, z, 1, colour::REDDISH_BROWN, false);
                g.put(
                    "brick_1x2",
                    x + STUD,
                    y,
                    z + 3 * STUD,
                    1,
                    colour::REDDISH_BROWN,
                    false,
                );
            }
            g.put("gold_bar", x + STUD, y, z + STUD, 0, colour::GOLD, false);
            g.put(
                "gold_bar",
                x + 2 * STUD,
                y,
                z + STUD,
                0,
                colour::GOLD,
                false,
            );
            g.finish(&mut out);
        }
    }
    for &(x, z, floor) in &m.ends {
        let mut g = Group::new(&carver, s);
        let mut b = Build::new(s);
        super::features::treasure(&mut b, x, floor, z);
        for (i, &(p, shape, o, c)) in b.out.iter().enumerate() {
            g.b.out.push((p, shape, o, c));
            g.standing.push(i == 0);
        }
        g.finish(&mut out);
    }
    for h in &m.hollows {
        cavern_pieces(&carver, s, h, m.seed, &mut out);
    }
    out
}

/// Crystals in a tinted cavern, stalagmites in a plain one.
fn cavern_pieces(carver: &Carver, s: &Shapes, h: &Hollow, seed: u64, out: &mut Vec<Piece>) {
    let Kind::Cavern(cav) = &h.kind else {
        return;
    };
    let c = cav.c;
    // One colour to a cavern, that goes with its walls.
    let crystals = h.tint.map(|t| {
        let suited = if t == colour::PURPLE {
            [
                colour::CRYSTAL_PINK,
                colour::CRYSTAL_AMETHYST,
                colour::CRYSTAL_RUBY,
                colour::CRYSTAL_AMBER,
            ]
        } else {
            [
                colour::CRYSTAL_BLUE,
                colour::CRYSTAL_EMERALD,
                colour::CRYSTAL_SAPPHIRE,
                colour::CRYSTAL_CLEAR,
            ]
        };
        suited[(hash2(seed ^ 0xc7a2, c.x as i64, c.z as i64) % 4) as usize]
    });
    let snap = |v: f64| (v.floor() as i64).div_euclid(3 * STUD) * 3 * STUD;
    let (x0, x1) = (snap(h.lo.x), snap(h.hi.x));
    let (z0, z1) = (snap(h.lo.z), snap(h.hi.z));
    let mut z = z0;
    while z <= z1 {
        let mut x = x0;
        while x <= x1 {
            let k = hash2(seed ^ 0xc7a1, x, z);
            let roll = k % 100;
            let want = match crystals {
                Some(_) => roll < 14,
                None => roll < 5,
            };
            if want {
                // Down from the middle to the floor.
                let mut y = (c.y as i64).div_euclid(PLATE) * PLATE;
                let lowest = h.lo.y as i64 - PLATE;
                while y > lowest && carver.open(x, y - PLATE, z) {
                    y -= PLATE;
                }
                let on_lava = h.lava.is_some_and(|l| y as f64 <= l);

                if y > lowest && carver.open(x, y, z) && !on_lava {
                    let mut g = Group::new(carver, s);
                    let big = k >> 20 & 3 == 0;
                    match crystals {
                        Some(c) => g.put(
                            if big { "crystal_2x2" } else { "crystal_1x1" },
                            x,
                            y,
                            z,
                            0,
                            c,
                            true,
                        ),
                        None => g.put(
                            if big { "cone_2x2" } else { "cone_1x1" },
                            x,
                            y,
                            z,
                            0,
                            if h.lava.is_some() {
                                colour::BASALT
                            } else {
                                colour::LIGHT_GREY
                            },
                            true,
                        ),
                    }
                    g.finish(out);
                }
            }
            x += 3 * STUD;
        }
        z += 3 * STUD;
    }
}

/// Call `emit` with every underground piece overlapping the region.
pub fn for_each(
    wg: &WorldGen,
    x: (i64, i64),
    y: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(
        I64Vec3,
        superbrick_common::shape::ShapeId,
        superbrick_common::orientation::Orientation,
        Colour,
    ),
) {
    let s = &wg.structures;
    let mut each = |pieces: &[Piece]| {
        for &(p, shape, o, c) in pieces {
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
    };
    for (mx, mz) in mine_cells(x, z) {
        if may_have_mine(wg, mx, mz) {
            each(&mine_pieces(wg, mx, mz));
        }
    }
    // Caverns' own pieces, by the cave cell that plans them.
    let (cx0, cx1) = ((x.0 - CAVE).div_euclid(CAVE), (x.1 + CAVE).div_euclid(CAVE));
    let (cz0, cz1) = ((z.0 - CAVE).div_euclid(CAVE), (z.1 + CAVE).div_euclid(CAVE));
    for cz in cz0..=cz1 {
        for cx in cx0..=cx1 {
            if caves(wg, cx, cz)
                .iter()
                .any(|h| matches!(h.kind, Kind::Cavern(_)) && h.overlaps(x, z))
            {
                each(&cavern_furnishings(wg, cx, cz));
            }
        }
    }
}

/// The pieces in cave cell (cx, cz)'s caverns, worked out once per thread.
fn cavern_furnishings(wg: &WorldGen, cx: i64, cz: i64) -> Rc<Vec<Piece>> {
    let key = (wg.seed, cx, cz);
    if let Some(p) = CAVERN_PIECES.with(|c| c.borrow().get(&key).cloned()) {
        return p;
    }
    let mut out = Vec::new();
    for h in caves(wg, cx, cz)
        .iter()
        .filter(|h| matches!(h.kind, Kind::Cavern(_)))
    {
        let carver = Carver::new(
            wg,
            (h.lo.x as i64 - STUD, h.hi.x as i64 + STUD),
            (h.lo.z as i64 - STUD, h.hi.z as i64 + STUD),
        );
        cavern_pieces(&carver, &wg.structures, h, hash2(wg.seed, cx, cz), &mut out);
    }
    let out = Rc::new(out);
    CAVERN_PIECES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use superbrick_common::shape::ShapeRegistry;

    const SEED: u64 = 0x5eed;

    /// Rivers pour into sinkholes, whose pools run on into caverns; and
    /// nothing dry is beside the water in either.
    #[test]
    fn sinkholes_open_into_flooded_caverns() {
        let reg = superbrick_common::shape::ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let r = 40_000;
        let sinks = super::super::rivers::sinks(wg.seed, (-r, r), (-r, r));
        eprintln!("{} sinkholes", sinks.len());
        assert!(sinks.len() > 5);
        let mut caverns = 0;
        for s in &sinks {
            eprintln!("{s:?}");
            let (sx, sz) = (s.at.x as i64, s.at.y as i64);
            assert_eq!(wg.surface_height(sx, sz), s.bed());
            assert_eq!(wg.water_level(sx, sz), s.pool);
            let out = 500;
            let carver = Carver::new(&wg, (sx - out, sx + out), (sz - out, sz + out));
            caverns += carver.hollows.iter().any(|h| h.system == SUNKEN) as usize;
            // The pit's own water beside open, dry cells.
            for z in (sz - 200..sz + 200).step_by(10) {
                for x in (sx - 200..sx + 200).step_by(10) {
                    let at = |x: i64, z: i64| {
                        let (cx, cz) = (x.div_euclid(STUD) * STUD, z.div_euclid(STUD) * STUD);
                        (cx, cz, wg.water_level(cx + 5, cz + 5) == s.pool)
                    };
                    let (cx, cz, pit) = at(x, z);
                    if !pit {
                        continue;
                    }
                    for (dx, dz) in [(10, 0), (-10, 0), (0, 10), (0, -10)] {
                        let (nx, nz, too) = at(cx + dx, cz + dz);
                        let mut y = s.bed().div_euclid(PLATE) * PLATE + PLATE;
                        while !too && y + PLATE <= s.pool {
                            assert!(
                                !carver.open(nx, y, nz) || carver.flooded(nx, y, nz),
                                "dry beside the pool at {nx}, {y}, {nz}"
                            );
                            y += PLATE;
                        }
                    }
                }
            }
        }
        assert!(caverns * 3 > sinks.len(), "{caverns} caverns");
    }

    /// Some caves have water standing in them, held in all round: no open,
    /// dry cell is beside it or under it.
    #[test]
    fn flooded_caves_hold_their_water() {
        let reg = superbrick_common::shape::ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let r = 7000;
        let all = hollows(&wg, (-r, r), (-r, r));
        let flooded: Vec<_> = all.iter().filter(|h| h.water.is_some()).collect();
        let tubes = all.iter().filter(|h| h.system > 0).count();
        eprintln!("{} of {tubes} stretches of cave flooded", flooded.len());
        assert!(flooded.len() * 20 > tubes && flooded.len() * 2 < tubes);
        let mut cells = 0;
        for h in flooded.iter().step_by(flooded.len() / 60 + 1) {
            let grid = |v: f64, step: i64| (v as i64).div_euclid(step) * step;
            let x = (grid(h.lo.x, STUD) - STUD, grid(h.hi.x, STUD) + 2 * STUD);
            let z = (grid(h.lo.z, STUD) - STUD, grid(h.hi.z, STUD) + 2 * STUD);
            let y = (grid(h.lo.y, PLATE) - PLATE, h.water.unwrap() + PLATE);
            let carver = Carver::new(&wg, x, z);
            let mut open = std::collections::HashMap::new();
            carver.each_open(
                x,
                y,
                z,
                |x, z| carver.surface(x, z),
                |x, y, z, wet| *open.entry((x, y, z)).or_insert(false) |= wet.is_some(),
            );
            for (&(x, y, z), _) in open.iter().filter(|&(_, &wet)| wet) {
                cells += 1;
                for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)] {
                    let n = open.get(&(x + dx, y + dy, z + dz));
                    assert_ne!(n, Some(&false), "open beside water at {x}, {y}, {z}");
                    // Nor over the land's surface there, or under an
                    // overhang.
                    let c = wg.column((x + dx) * STUD + STUD / 2, (z + dz) * STUD + STUD / 2);
                    let top = c.carve.map_or(c.height, |(from, _)| from.min(c.height));
                    assert!(
                        n.is_some() || (y + dy) * PLATE < top,
                        "open air by water at {x}, {y}, {z}"
                    );
                }
            }
        }
        assert!(cells > 10_000, "{cells} cells of water");
    }

    /// The deep caverns' lakes are real lava, nearly all, and it's held in.
    #[test]
    fn lava_lakes_hold() {
        let reg = superbrick_common::shape::ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let r = 12_000;
        let all = hollows(&wg, (-r, r), (-r, r));
        let lakes: Vec<_> = all.iter().filter(|h| h.lava.is_some()).collect();
        let molten: Vec<_> = lakes.iter().filter(|h| h.molten).collect();
        eprintln!("{} of {} lakes are lava", molten.len(), lakes.len());
        assert!(molten.len() * 2 > lakes.len());
        let mut cells = 0;
        for h in molten.iter().take(4) {
            let grid = |v: f64, step: i64| (v as i64).div_euclid(step) * step;
            let x = (grid(h.lo.x, STUD) - STUD, grid(h.hi.x, STUD) + 2 * STUD);
            let z = (grid(h.lo.z, STUD) - STUD, grid(h.hi.z, STUD) + 2 * STUD);
            let y = (grid(h.lo.y, PLATE) - PLATE, h.lava.unwrap() as i64);
            let carver = Carver::new(&wg, x, z);
            let mut open = std::collections::HashMap::new();
            carver.each_open(
                x,
                y,
                z,
                |x, z| carver.surface(x, z),
                |x, y, z, f| *open.entry((x, y, z)).or_insert(None) = f,
            );
            for (&(x, y, z), _) in open.iter().filter(|(_, f)| **f == Some(Fluid::Lava)) {
                cells += 1;
                for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)] {
                    let n = open.get(&(x + dx, y + dy, z + dz));
                    assert!(matches!(n, None | Some(Some(Fluid::Lava))), "{x}, {y}, {z}");
                }
            }
        }
        assert!(cells > 10_000, "{cells} cells of lava");
        if let Some(h) = molten.first() {
            eprintln!("one at {} {:?}", (h.lo + h.hi) / 2.0, h.lava);
        }
    }

    /// No cave's mouth or mine's way in cuts into a river, whose water
    /// would stand open to it.
    #[test]
    fn rivers_dont_stand_by_open_caves() {
        let reg = superbrick_common::shape::ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let (mut ways, mut near) = (0, 0);
        // (Two mouths did, here.)
        for (cx, cz) in [
            (-8998, 78760),
            (-4381, 82652),
            (6000, 20000),
            (-3000, 40000),
        ] {
            let r = 6000;
            for h in hollows(&wg, (cx - r, cx + r), (cz - r, cz + r)) {
                if !h.roofless {
                    continue;
                }
                ways += 1;
                for z in (h.lo.z as i64..h.hi.z as i64).step_by(10) {
                    for x in (h.lo.x as i64..h.hi.x as i64).step_by(10) {
                        let Some((_, top)) = h.column(x as f64, z as f64) else {
                            continue;
                        };
                        near += wg.river(x, z).is_some() as usize;
                        let bed = wg.surface_height(x, z);
                        let wet = bed > SEA_LEVEL && wg.water_level(x, z) > bed;
                        assert!(!wet || top < bed as f64, "open to a river at {x}, {z}");
                    }
                }
            }
        }
        assert!(ways > 10 && near > 0, "{ways} ways in, {near}");
    }

    /// Caves under the sea are flooded: a tunnel that climbs through the
    /// seabed is full of water all the way, not a dry hole.
    #[test]
    fn sea_caves_are_flooded() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(SEED, &reg);
        let r = 6000;
        let (a, b) = hollows(&wg, (-r, r), (-r, r))
            .into_iter()
            .filter(|h| h.wet)
            .find_map(|h| match h.kind {
                Kind::Tube { a, b, .. } => {
                    let top = if a.y > b.y { a } else { b };
                    let ground = wg.surface_height(top.x as i64, top.z as i64);
                    (top.y >= ground as f64).then_some((a, b))
                }
                _ => None,
            })
            .expect("a wet tunnel up to the seabed");
        let mut checked = 0;
        for k in 1..20 {
            let p = a + (b - a) * (k as f64 / 20.0);
            let ground = wg.surface_height(p.x as i64, p.z as i64);
            if p.y < (ground - PLATE) as f64 && p.y < (SEA_LEVEL - PLATE) as f64 {
                let pos =
                    superbrick_common::lattice::SectionPos::containing(p.floor().as_i64vec3());
                let mut world = superbrick_common::world::World::new();
                world.insert_section(pos, wg.generate(&reg, pos));
                assert!(world.wet_at(p), "dry at {p} (seabed {ground})");
                checked += 1;
            }
        }
        assert!(checked >= 5, "only {checked} points under the seabed");
    }

    /// Caverns aren't ellipsoids: their walls are rough (many columns
    /// open where the main lobe's ellipsoid isn't, or the other way),
    /// their floors flat and their ceilings rough.
    #[test]
    fn caverns_are_irregular_with_flat_floors() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(SEED, &reg);
        let r = 6000;
        let caverns: Vec<Hollow> = hollows(&wg, (-r, r), (-r, r))
            .into_iter()
            .filter(|h| matches!(h.kind, Kind::Cavern(_)) && h.lava.is_none())
            .collect();
        assert!(caverns.len() >= 5, "only {} caverns", caverns.len());
        for h in &caverns {
            let Kind::Cavern(c) = &h.kind else {
                unreachable!()
            };
            let (main, r) = (c.c, c.lobes[0].1);
            let (mut differ, mut cells) = (0, 0);
            let (mut floors, mut ceilings) = (Vec::new(), Vec::new());
            for j in -8i64..=8 {
                for i in -8i64..=8 {
                    let (x, z) = (
                        main.x + r.x * i as f64 / 10.0,
                        main.z + r.z * j as f64 / 10.0,
                    );
                    let (mut lo, mut hi) = (None, None);
                    let mut y = main.y - r.y * 1.3;
                    while y < main.y + r.y * 1.3 {
                        let p = DVec3::new(x, y, z);
                        let open = h.contains(p);
                        let ellipsoid = ((p - main) / r).length_squared() < 1.0;
                        differ += (open != ellipsoid) as usize;
                        cells += 1;
                        if open {
                            lo.get_or_insert(y);
                            hi = Some(y);
                        }
                        y += PLATE as f64;
                    }
                    // Floors and ceilings in the middle, clear of pillars.
                    if i.abs() <= 4
                        && j.abs() <= 4
                        && !c.pillar(DVec3::new(x, 0.0, z))
                        && let (Some(lo), Some(hi)) = (lo, hi)
                    {
                        floors.push(lo);
                        ceilings.push(hi);
                    }
                }
            }
            let share = differ as f64 / cells as f64;
            assert!(
                share > 0.08,
                "cavern at {main} is {:.0}% unlike an ellipsoid",
                share * 100.0
            );
            let spread = |v: &[f64]| {
                let m = v.iter().sum::<f64>() / v.len() as f64;
                (v.iter().map(|y| (y - m) * (y - m)).sum::<f64>() / v.len() as f64).sqrt()
            };
            if floors.len() >= 20 {
                let (f, c) = (spread(&floors), spread(&ceilings));
                assert!(
                    f < c,
                    "cavern at {main}: floor spread {f:.0} not under ceiling's {c:.0}"
                );
            }
        }
    }

    /// Tunnels vary in width as they go, some fork, caverns have a way
    /// out, and there are tall narrow fissures.
    #[test]
    fn tunnels_vary_and_lead_out_of_caverns() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(SEED, &reg);
        let r = 6000;
        let all = hollows(&wg, (-r, r), (-r, r));
        let tubes: Vec<(DVec3, DVec3, f64, f64)> = all
            .iter()
            .filter_map(|h| match h.kind {
                Kind::Tube { a, b, ra, rb, .. } => Some((a, b, ra, rb)),
                _ => None,
            })
            .collect();
        let varying = tubes.iter().filter(|t| (t.2 - t.3).abs() >= 4.0).count();
        assert!(
            varying * 2 > tubes.len(),
            "{varying} of {} tunnels vary",
            tubes.len()
        );
        // A fork: two stretches starting from the same point.
        let forks = tubes
            .iter()
            .filter(|t| tubes.iter().filter(|o| o.0 == t.0).count() >= 2)
            .count();
        assert!(forks >= 3, "only {forks} forks");
        for h in all
            .iter()
            .filter(|h| matches!(h.kind, Kind::Cavern(_)) && h.lava.is_none())
        {
            let Kind::Cavern(c) = &h.kind else {
                unreachable!()
            };
            if mine_cells(
                (c.c.x as i64, c.c.x as i64 + 1),
                (c.c.z as i64, c.c.z as i64 + 1),
            )
            .count()
                > 0
                && h.tint.is_some()
                && !tubes.iter().any(|t| h.contains(t.0))
            {
                // A mine's cavern: the mine is its way in.
                continue;
            }
            assert!(
                tubes
                    .iter()
                    .any(|t| h.contains(t.0) || h.contains(t.0 + DVec3::Y * 20.0)),
                "no tunnel out of the cavern at {}",
                c.c
            );
        }
        let fissures = all
            .iter()
            .filter(|h| matches!(h.kind, Kind::Fissure { half, height, .. } if half <= 26.0 && height >= 120.0))
            .count();
        assert!(fissures >= 3, "only {fissures} fissures");
    }

    /// Dev aid (`--ignored --nocapture`): SUPERBRICK_CAMERA specs looking
    /// along the longest open view from inside caverns, tunnels, fissures
    /// and sea caves near spawn.
    #[test]
    #[ignore]
    fn cave_cameras() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(SEED, &reg);
        let eye0 = wg.surface_height(0, 0) + 60;
        let r = 6000;
        let carver = Carver::new(&wg, (-r - 1500, r + 1500), (-r - 1500, r + 1500));
        let open = |p: DVec3| {
            let c = p.floor().as_i64vec3();
            carver.open(
                c.x.div_euclid(STUD) * STUD,
                c.y.div_euclid(PLATE) * PLATE,
                c.z.div_euclid(STUD) * STUD,
            )
        };
        for h in hollows(&wg, (-4000, 4000), (-4000, 4000)) {
            let (label, eye) = match &h.kind {
                Kind::Cavern(c) if h.lava.is_none() => {
                    ("cavern", DVec3::new(c.c.x, c.floor + 45.0, c.c.z))
                }
                Kind::Tube { a, b, .. } if !h.roofless => ("tube", (*a + *b) / 2.0),
                Kind::Fissure { a, dir, len, .. } => ("fissure", *a + *dir * (*len / 2.0)),
                _ => continue,
            };
            let label = if h.wet {
                format!("wet {label}")
            } else {
                label.to_string()
            };
            if !open(eye) {
                continue;
            }
            let (mut best, mut far) = (0, 0.0);
            for (k, &(dx, dz)) in HEADINGS.iter().enumerate() {
                let d = DVec3::new(dx, 0.0, dz);
                let mut t = 0.0;
                while t < 1500.0 && open(eye + d * t) {
                    t += 5.0;
                }
                if t > far {
                    (best, far) = (k, t);
                }
            }
            let (dx, dz) = HEADINGS[best];
            // Step back to the far side so the view takes in the whole run.
            let yaw = (-dx).atan2(-dz).to_degrees();
            println!(
                "{label} view {far:.0}: SUPERBRICK_CAMERA=\"{:.0},{:.0},{:.0},{yaw:.0},-5\" ground {}",
                eye.x,
                eye.y - eye0 as f64,
                eye.z,
                wg.surface_height(eye.x as i64, eye.z as i64)
            );
        }
    }
}
