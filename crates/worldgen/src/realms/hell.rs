//! The depths: a burning land between a floor full of caves and a roof
//! full of them.
//!
//! Every stud column of it is the same few heights ([`Rock`]), from the
//! bottom up: the floor of the lower caves and their ceiling, the open
//! land, the roof's underside, the floor and ceiling of the roof's caves,
//! and the crust on top of everything. Where two of them meet, what's
//! between is gone: a cave ends, a pillar joins floor and roof, or (where
//! it's rock that's gone) the open land breaks through into the caves. So
//! near and far terrain are both drawn from one function, and nothing it
//! makes can hang in the air, as long as no hole goes all the way round a
//! piece of rock: holes are each in one piece, and keep clear of others.

use super::*;
use superbrick_common::threads::OnceLock;

const RIFT_SALT: u64 = 0x4e11_0000_0000_0051;
const DOME_SALT: u64 = 0x4e11_0000_0000_0052;
const SHAFT_SALT: u64 = 0x4e11_0000_0000_0053;
const PIER_SALT: u64 = 0x4e11_0000_0000_0054;
const FALL_SALT: u64 = 0x4e11_0000_0000_0055;
const DRIP_SALT: u64 = 0x4e11_0000_0000_0056;
const CAVE_SALT: u64 = 0x4e11_0000_0000_0057;
const ROOF_SALT: u64 = 0x4e11_0000_0000_0058;

/// Over this there's nothing but the crust on top of it all.
pub const ROOF_TOP: f64 = LAVA_LEVEL as f64 + CRUST - 200.0;

/// The level of the sea of lava that somebody at height `y` sees: the open
/// land's, or the one in the caves under it.
pub fn lava_level(y: f64) -> i64 {
    if y < (LAVA_LEVEL - 200) as f64 {
        UNDER_LEVEL
    } else {
        LAVA_LEVEL
    }
}

/// The level of the lava that floods the lower caves.
pub const UNDER_LEVEL: i64 = LAVA_LEVEL - 1300;

/// How high over the sea of lava the roof hangs, about, and where in the
/// rock over that its caves are, and its top.
const ROOF: f64 = 1750.0;
const LOFTS: f64 = 2950.0;
const CRUST: f64 = 3660.0;

/// The least rock there is between caves and the open.
const THICK: f64 = 110.0;
/// The least room under the roof, but for where it comes down to the
/// ground.
const ROOM: f64 = 330.0;

/// What the land down there is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Burnt {
    /// Dunes of ash, burnt trees and old bones.
    Ash,
    /// Columns of basalt, stepped like a giant's stairs.
    Basalt,
    /// Red ground under huge glowing fungi.
    Crimson,
    /// Ridges of black glass.
    Obsidian,
}

/// A stud column of the depths, from the bottom up. There's rock from the
/// abyss to `deep`, from `lid` to `land`, from `roof` to `loft` and from
/// `vault` to `crust`; where one of those ends no higher than it starts
/// there's none.
#[derive(Clone, Copy, Debug)]
pub struct Rock {
    /// The floor and ceiling of the lower caves.
    pub deep: i64,
    pub lid: i64,
    /// The open land, and the roof's underside over it.
    pub land: i64,
    pub roof: i64,
    /// The floor and ceiling of the roof's caves.
    pub loft: i64,
    pub vault: i64,
    /// The top of it all.
    pub crust: i64,
    pub kind: Burnt,
    /// How much of its kind it is: 1 well inside, down to a half (or, of
    /// ash, less) where it runs over into another.
    pub much: f64,
    /// How much of the crimson ground there is.
    crimson: f64,
    /// The colours of the land, of the roof over it, and of the crust.
    pub top: Colour,
    pub under: Colour,
    pub shell: Colour,
    /// How far it is to where the land, or the roof, is broken through
    /// (less than nothing inside).
    edge: f64,
    /// Patches, some 85 to 300 units across: about -0.3 to 0.3.
    patch: f64,
    /// Lava that falls here, from and to where.
    fall: Option<(i64, i64)>,
}

/// Rock of a column, from the bottom up: from and to, and what colour it
/// is on top, underneath and down its sides.
#[derive(Clone, Copy, Debug)]
pub struct Slab {
    pub lo: i64,
    pub hi: i64,
    pub top: Colour,
    pub under: Colour,
    pub side: Colour,
}

impl Rock {
    /// Whether there's a sea of lava here.
    pub fn sea(&self) -> bool {
        self.land < LAVA_LEVEL && self.lid < self.land
    }

    /// Whether the lower caves are flooded here.
    pub fn flooded(&self) -> bool {
        self.deep < UNDER_LEVEL && self.deep < self.lid
    }

    /// The rock in it, with lava's surface as that of rock.
    fn slabs(&self) -> impl Iterator<Item = Slab> {
        let rock = self.rock(LAVA_LEVEL);
        let lower = |top| if top == self.top { colour::BASALT } else { top };
        let one = |lo: i64, hi: i64, top, under| Slab {
            lo,
            hi,
            top,
            under,
            side: rock,
        };
        let deep = if self.flooded() {
            one(ABYSS, UNDER_LEVEL.min(self.lid), colour::LAVA, rock)
        } else {
            one(ABYSS, self.deep, self.floor(), rock)
        };
        let land = if self.sea() {
            one(self.lid, LAVA_LEVEL, colour::LAVA, rock)
        } else {
            one(self.lid, self.land, self.top, rock)
        };
        let all = [
            deep,
            land,
            one(self.roof, self.loft, colour::CINDER, self.under),
            one(self.vault, self.crust, self.shell, lower(self.under)),
        ];
        // Those that meet are one.
        let mut out: Vec<Slab> = Vec::with_capacity(4);
        for s in all.into_iter().filter(|s| s.lo < s.hi) {
            match out.last_mut() {
                Some(l) if l.hi >= s.lo => {
                    l.hi = s.hi;
                    l.top = s.top;
                }
                _ => out.push(s),
            }
        }
        out.into_iter()
    }

    /// What colour its rock is `y` high: in beds, a little askew.
    fn rock(&self, y: i64) -> Colour {
        let bed = (y - ABYSS + (self.patch * 130.0) as i64).div_euclid(120);
        match (self.kind, rnd(0x51ab, bed as u64) % 8) {
            (Burnt::Obsidian, 0..=4) => colour::OBSIDIAN,
            (Burnt::Crimson, 0..=2) => colour::SCORCHED,
            (_, 0 | 1) => colour::CINDER,
            (_, 7) => colour::LAVA_CRUST,
            _ => colour::BASALT,
        }
    }

    /// The colour of the lower caves' floor.
    fn floor(&self) -> Colour {
        let over = (self.deep - UNDER_LEVEL) as f64 + 40.0 * self.patch;
        if over < 13.0 {
            colour::MAGMA
        } else if over < 55.0 {
            colour::LAVA_CRUST
        } else if self.patch > 0.06 {
            colour::OBSIDIAN
        } else {
            colour::BASALT
        }
    }
}

/// A crack that winds across the land, through into the caves under it; and
/// some of them up through the roof too.
#[derive(Clone, Copy, Debug)]
struct Rift {
    points: [DVec2; Rift::POINTS],
    wide: [f64; Rift::POINTS],
    /// Whether the roof's split over it.
    up: bool,
    seed: u64,
}

/// A round hole: through the roof, or up into it.
#[derive(Clone, Copy, Debug)]
struct Round {
    at: DVec2,
    r: f64,
    seed: u64,
}

/// A pillar where the roof comes down to the ground and that up to it.
#[derive(Clone, Copy, Debug)]
struct Pier {
    at: DVec2,
    /// How thick it is at its waist, and how far off its foot starts.
    waist: f64,
    foot: f64,
    /// How much of the way the ground comes up to meet the roof; and how
    /// much of it they come at all (a broken one's halves don't meet).
    share: f64,
    whole: f64,
    seed: u64,
}

/// Lava falling from the roof, or a cave's ceiling.
#[derive(Clone, Copy, Debug)]
struct Fall {
    at: DVec2,
    /// How wide it is one way, and the other.
    along: DVec2,
    wide: f64,
    thin: f64,
    /// Whether it starts at the roof, and ends in the lower caves.
    high: bool,
    low: bool,
}

/// How ragged a hole's edge is at `p`, as a share of how wide it is: never
/// so that a piece of the edge comes off.
fn ragged(seed: u64, p: DVec2) -> f64 {
    0.26 * gradient2(seed, p.x / 300.0, p.y / 300.0)
        + 0.07 * gradient2(seed ^ 1, p.x / 95.0, p.y / 95.0)
}

impl Rift {
    const GRID: f64 = 4600.0;
    const POINTS: usize = 7;

    /// How far off its edge `p` is (less than nothing inside), and how wide
    /// it is there. Only roughly when it's further than `REACH`.
    fn off(&self, p: DVec2) -> (f64, f64) {
        let mut best = (f64::MAX, 1.0);
        for k in 0..Self::POINTS - 1 {
            let (a, b) = (self.points[k], self.points[k + 1]);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
            let wide = self.wide[k] + (self.wide[k + 1] - self.wide[k]) * t;
            let d = p.distance(a + ab * t) - wide;
            if d < best.0 {
                best = (d, wide);
            }
        }
        if best.0 < REACH {
            best.0 -= best.1 * ragged(self.seed, p);
        }
        best
    }

    /// The one in a cell of the grid, if there's one.
    fn planned(seed: u64, gx: i64, gz: i64) -> Option<Self> {
        static KEPT: Kept<Option<Rift>> = Kept::new(4096);
        KEPT.get((seed, gx, gz), || {
            let h = hash2(seed ^ RIFT_SALT, gx, gz);
            // A few tries at finding it dry land.
            (0..5).find_map(|k| Self::tried(seed, mix(h ^ k), gx, gz))
        })
    }

    fn tried(seed: u64, h: u64, gx: i64, gz: i64) -> Option<Self> {
        let cell = DVec2::new(gx as f64, gz as f64) * Self::GRID;
        let mid = Self::POINTS / 2;
        let mut points = [DVec2::ZERO; Self::POINTS];
        points[mid] = cell
            + DVec2::new(
                pick(h, 1, 0.3, 0.7) * Self::GRID,
                pick(h, 2, 0.3, 0.7) * Self::GRID,
            );
        let start = way(h, 3);
        let long = pick(h, 4, 260.0, 480.0);
        for (side, sign) in [(1i64, 1.0), (-1, -1.0)] {
            let mut dir = start * sign;
            for k in 1..=mid as i64 {
                // (Turning a little each time: never back onto itself.)
                let turn = pick(h, (40 + 10 * side + k) as u64, -0.55, 0.55);
                dir = (dir + dir.perp() * turn).normalize();
                let i = (mid as i64 + side * k) as usize;
                points[i] = points[(i as i64 - side) as usize] + dir * long;
            }
        }
        let size = pick(h, 5, 110.0, 270.0);
        let mut wide = [0.0; Self::POINTS];
        for (k, w) in wide.iter_mut().enumerate() {
            let end = k == 0 || k == Self::POINTS - 1;
            let share = if end {
                0.3
            } else {
                pick(h, 20 + k as u64, 0.75, 1.25)
            };
            *w = size * share;
        }
        let rift = Self {
            points,
            wide,
            up: h >> 20 & 3 != 0,
            seed: h,
        };
        // All of it in its own cell, clear of the next one's.
        let margin = size * 1.25 + 160.0;
        let inside = |p: &DVec2| {
            let q = *p - cell;
            q.min_element() > margin && q.max_element() < Self::GRID - margin
        };
        if !points.iter().all(inside) {
            return None;
        }
        // And hardly any of it by the sea, which would run into it.
        let dry = |p: DVec2| broad(seed, p) > 70.0;
        let wet = points
            .iter()
            .flat_map(|&p| [p, p + start.perp() * size, p - start.perp() * size])
            .filter(|&p| !dry(p))
            .count();
        (wet <= 2).then_some(rift)
    }
}

/// How far past a hole's edge it matters.
const REACH: f64 = 420.0;

impl Round {
    fn off(&self, p: DVec2) -> f64 {
        let d = p.distance(self.at) - self.r;
        if d > REACH {
            return d;
        }
        d - self.r * ragged(self.seed, p)
    }

    /// How big the cells are that have a way in each.
    const WAYS: f64 = 3600.0;
    /// And of domes.
    const DOMES: f64 = 2900.0;

    /// The way in through the roof of a cell of the grid: every one has one.
    fn shaft(seed: u64, gx: i64, gz: i64) -> Self {
        static KEPT: Kept<Round> = Kept::new(4096);
        KEPT.get((seed, gx, gz), || {
            let h = hash2(seed ^ SHAFT_SALT, gx, gz);
            let r = pick(h, 1, 130.0, 210.0);
            let tried = |k: u64| Self {
                at: DVec2::new(
                    (gx as f64 + pick(h, 10 + k, 0.15, 0.85)) * Self::WAYS,
                    (gz as f64 + pick(h, 30 + k, 0.15, 0.85)) * Self::WAYS,
                ),
                r,
                seed: h,
            };
            let clear = |s: &Self| rifts_near(seed, s.at).all(|c| c.off(s.at).0 > r + 500.0);
            (0..12).map(tried).find(clear).unwrap_or_else(|| tried(0))
        })
    }

    /// The dome in a cell of the grid, if there's one: the open land's air
    /// goes up into the roof's caves.
    fn dome(seed: u64, gx: i64, gz: i64) -> Option<Self> {
        static KEPT: Kept<Option<Round>> = Kept::new(4096);
        KEPT.get((seed, gx, gz), || {
            let h = hash2(seed ^ DOME_SALT, gx, gz);
            let r = pick(h, 1, 240.0, 560.0);
            let margin = r * 1.35 + 80.0;
            let spot = |k| margin + pick(h, k, 0.0, 1.0) * (Self::DOMES - 2.0 * margin);
            let dome = Self {
                at: DVec2::new(gx as f64, gz as f64) * Self::DOMES + DVec2::new(spot(2), spot(3)),
                r,
                seed: h,
            };
            let clear = h >> 40 & 3 != 0
                && rifts_near(seed, dome.at).all(|c| c.off(dome.at).0 > margin + 250.0)
                && shafts_near(seed, dome.at)
                    .all(|s| s.at.distance(dome.at) > margin + s.r * 1.35 + 250.0);
            clear.then_some(dome)
        })
    }
}

/// The cells of a grid within `reach` of a box.
fn grid(lo: DVec2, hi: DVec2, reach: f64, size: f64) -> impl Iterator<Item = (i64, i64)> {
    let a = ((lo - reach) / size).floor().as_i64vec2();
    let b = ((hi + reach) / size).floor().as_i64vec2();
    (a.y..=b.y).flat_map(move |z| (a.x..=b.x).map(move |x| (x, z)))
}

fn rifts_near(seed: u64, p: DVec2) -> impl Iterator<Item = Rift> {
    // (They keep to their cells.)
    grid(p, p, 1100.0, Rift::GRID).filter_map(move |(x, z)| Rift::planned(seed, x, z))
}

fn shafts_near(seed: u64, p: DVec2) -> impl Iterator<Item = Round> {
    grid(p, p, 1100.0, Round::WAYS).map(move |(x, z)| Round::shaft(seed, x, z))
}

impl Pier {
    const GRID: f64 = 1300.0;

    fn planned(seed: u64, gx: i64, gz: i64) -> Option<Self> {
        static KEPT: Kept<Option<Pier>> = Kept::new(16_384);
        KEPT.get((seed, gx, gz), || {
            let h = hash2(seed ^ PIER_SALT, gx, gz);
            if h & 7 < 3 {
                return None;
            }
            let at = DVec2::new(
                (gx as f64 + pick(h, 1, 0.0, 1.0)) * Self::GRID,
                (gz as f64 + pick(h, 2, 0.0, 1.0)) * Self::GRID,
            );
            // (Most are slim, a few huge.)
            let size = pick(h, 3, 0.0, 1.0);
            let waist = 34.0 + 150.0 * size * size * size;
            let foot = waist * 1.5 + pick(h, 4, 130.0, 300.0);
            // None in a hole, or on its edge.
            let clear = rifts_near(seed, at).all(|r| r.off(at).0 > foot + 60.0)
                && shafts_near(seed, at).all(|s| s.at.distance(at) > s.r * 1.35 + foot + 60.0)
                && grid(at, at, 0.0, Round::DOMES)
                    .filter_map(|(x, z)| Round::dome(seed, x, z))
                    .all(|d| d.at.distance(at) > d.r * 1.35 + 60.0);
            clear.then_some(Self {
                at,
                waist,
                foot,
                share: pick(h, 5, 0.3, 0.6),
                whole: if h >> 30 & 3 == 0 {
                    pick(h, 6, 0.5, 0.85)
                } else {
                    1.0
                },
                seed: h,
            })
        })
    }

    /// How much of the way to each other the ground and the roof go at `p`:
    /// from 0 to 1, and a bit over.
    fn meet(&self, p: DVec2) -> f64 {
        let d = p.distance(self.at);
        if d > self.foot * 1.5 {
            return 0.0;
        }
        let rough = 1.0
            + 0.4 * gradient2(self.seed, p.x / 150.0, p.y / 150.0)
            + 0.16 * gradient2(self.seed ^ 1, p.x / 52.0, p.y / 52.0);
        let rough = rough.max(0.67);
        // (A broken one's halves come to a point.)
        let waist = if self.whole < 1.0 { 0.0 } else { self.waist };
        let u = (self.foot - d * rough) / (self.foot - waist);
        let u = u.clamp(0.0, 1.1);
        self.whole * u * u * (0.35 + 0.65 * u * u)
    }
}

impl Fall {
    const GRID: f64 = 1800.0;

    /// The most it's across, either way.
    const MOST: f64 = 90.0;

    fn planned(seed: u64, gx: i64, gz: i64) -> Option<Self> {
        static KEPT: Kept<Option<Fall>> = Kept::new(16_384);
        KEPT.get((seed, gx, gz), || {
            let h = hash2(seed ^ FALL_SALT, gx, gz);
            (0..4).find_map(|k| Self::tried(seed, mix(h ^ k), k, gx, gz))
        })
    }

    fn tried(seed: u64, h: u64, k: u64, gx: i64, gz: i64) -> Option<Self> {
        let at = DVec2::new(
            (gx as f64 + pick(h, 1, 0.1, 0.9)) * Self::GRID,
            (gz as f64 + pick(h, 2, 0.1, 0.9)) * Self::GRID,
        );
        let size = pick(h, 3, 0.0, 1.0);
        let thin = 11.0 + 29.0 * size * size;
        let wide = thin
            * if h >> 20 & 3 == 0 {
                pick(h, 4, 1.5, 2.2)
            } else {
                1.2
            };
        // (The last try's for one in the lower caves.)
        let high = k < 3;
        let mut fall = Self {
            at,
            along: way(h, 5),
            wide,
            thin,
            high,
            low: !high,
        };
        // Lava all round where it lands, and nothing in its way.
        let near = Near::without_falls(seed, at - 1.0, at + 1.0);
        let round = [0.0, 1.0, 1.9].into_iter().flat_map(|r| {
            [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
                .map(|(x, z)| at + DVec2::new(x, z) * (r * wide + 12.0 * r))
        });
        let rocks: Vec<Rock> = round
            .map(|p| rock_at(seed, p.x as i64, p.y as i64, 0, &near))
            .collect();
        let sea = rocks.iter().all(|r| r.sea() && r.land < LAVA_LEVEL - 30);
        let pit = rocks
            .iter()
            .all(|r| r.lid >= r.land && r.deep < UNDER_LEVEL - 30);
        let cave = rocks
            .iter()
            .all(|r| r.lid > UNDER_LEVEL + 200 && r.lid < r.land && r.deep < UNDER_LEVEL - 30);
        fall.low |= pit;
        // (Not out of a way in: there's no roof there.)
        let roofed = rocks.iter().all(|r| r.vault < r.crust);
        let fits = if high { (sea || pit) && roofed } else { cave };
        fits.then_some(fall)
    }

    /// How far off its middle `p` is, its edge being at 1.
    fn off(&self, p: DVec2) -> f64 {
        let v = p - self.at;
        let q = DVec2::new(
            v.dot(self.along) / self.wide,
            v.perp_dot(self.along) / self.thin,
        );
        let rough = 1.0 + 0.35 * gradient2(DRIP_SALT, p.x / 31.0, p.y / 31.0);
        q.length() * rough
    }
}

/// What there is of all that near a place, so it needn't be looked for over
/// and over.
#[derive(Debug, Default)]
struct Near {
    rifts: Vec<Rift>,
    shafts: Vec<Round>,
    domes: Vec<Round>,
    piers: Vec<Pier>,
    falls: Vec<Fall>,
}

impl Near {
    fn without_falls(seed: u64, lo: DVec2, hi: DVec2) -> Self {
        let close = |at: DVec2, r: f64| at.distance(at.clamp(lo, hi)) < r;
        Self {
            rifts: grid(lo, hi, REACH, Rift::GRID)
                .filter_map(|(x, z)| Rift::planned(seed, x, z))
                .filter(|r| {
                    let most = r.wide.iter().copied().fold(0.0, f64::max) * 1.4 + REACH;
                    let a = r.points.iter().copied().reduce(DVec2::min).expect("some");
                    let b = r.points.iter().copied().reduce(DVec2::max).expect("some");
                    (a - most).cmplt(hi).all() && (b + most).cmpgt(lo).all()
                })
                .collect(),
            shafts: grid(lo, hi, 300.0 + REACH, Round::WAYS)
                .map(|(x, z)| Round::shaft(seed, x, z))
                .filter(|s| close(s.at, s.r * 1.35 + REACH))
                .collect(),
            domes: grid(lo, hi, REACH, Round::DOMES)
                .filter_map(|(x, z)| Round::dome(seed, x, z))
                .filter(|d| close(d.at, d.r * 1.35 + REACH))
                .collect(),
            piers: grid(lo, hi, 900.0, Pier::GRID)
                .filter_map(|(x, z)| Pier::planned(seed, x, z))
                .filter(|p| close(p.at, p.foot * 1.5))
                .collect(),
            falls: Vec::new(),
        }
    }

    fn new(seed: u64, x: (i64, i64), z: (i64, i64)) -> Self {
        let lo = DVec2::new(x.0 as f64, z.0 as f64);
        let hi = DVec2::new(x.1 as f64, z.1 as f64);
        let mut out = Self::without_falls(seed, lo, hi);
        let reach = 2.0 * Fall::MOST;
        out.falls = grid(lo, hi, reach, Fall::GRID)
            .filter_map(|(x, z)| Fall::planned(seed, x, z))
            .filter(|f| f.at.distance(f.at.clamp(lo, hi)) < reach)
            .collect();
        out
    }
}

/// How high the land is over the sea, about.
fn broad(seed: u64, p: DVec2) -> f64 {
    50.0 + fbm2(
        seed ^ HELL_SALT,
        p.x,
        p.y,
        &[(5200.0, 520.0), (1700.0, 330.0), (520.0, 90.0)],
    )
}

/// Cones hanging from a ceiling, how far down at `p`: strewn on a grid, up
/// to `long`.
fn drips(seed: u64, p: DVec2, long: f64) -> f64 {
    const W: f64 = 120.0;
    let q = p / W - 0.5;
    let at = q.floor().as_i64vec2();
    let mut out: f64 = 0.0;
    // (None's wider than half a cell, so only four can reach.)
    for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (gx, gz) = (at.x + i, at.y + j);
        let h = hash2(seed, gx, gz);
        let c = DVec2::new(
            (gx as f64 + pick(h, 1, 0.0, 1.0)) * W,
            (gz as f64 + pick(h, 2, 0.0, 1.0)) * W,
        );
        let size = pick(h, 3, 0.1, 1.0);
        let r = 14.0 + 40.0 * size;
        let d = c.distance(p) / r;
        if d < 1.0 {
            let k = 1.0 - d;
            out = out.max(long * size * k * (0.45 + 0.55 * k));
        }
    }
    out
}

/// The depths at (x, z).
pub fn hell_ground(seed: u64, x: i64, z: i64) -> Rock {
    rock_at(seed, x, z, 0, &Near::new(seed, (x, x + 1), (z, z + 1)))
}

/// The same with what's near given, and as seen from so far off that it's
/// drawn in cells `cell` big: without what's finer than those, which would
/// only be noise.
fn rock_at(seed: u64, x: i64, z: i64, cell: i64, near: &Near) -> Rock {
    let s = seed ^ HELL_SALT;
    let p = DVec2::new(x as f64, z as f64);
    // Noise with waves this long, if they show.
    let wave = |k: u64, long: f64| {
        if long < 2.5 * cell as f64 {
            return 0.0;
        }
        gradient2(s ^ k, p.x / long, p.y / long)
    };

    // Where it's broken through: how far to the edge of a hole in the land,
    // of one in the roof, and of one right through that; and how much the
    // first are open, 0 at the edge to 1 in the middle.
    let (mut pit, mut split, mut hole) = (REACH, REACH, REACH);
    let (mut open, mut up_open) = (0.0f64, 0.0f64);
    let into = |off: f64, wide: f64| (-off / wide).clamp(0.0, 1.0);
    for r in &near.rifts {
        let (off, wide) = r.off(p);
        pit = pit.min(off);
        open = open.max(into(off, wide));
        if r.up {
            // (Narrower up there, and gone where it's narrow.)
            let off = off + 30.0;
            split = split.min(off);
            up_open = up_open.max(into(off, 0.8 * wide));
        }
    }
    for d in &near.domes {
        let off = d.off(p);
        split = split.min(off);
        up_open = up_open.max(into(off, 0.75 * d.r));
    }
    for d in &near.shafts {
        hole = hole.min(d.off(p));
    }

    // How high over the lava, about.
    let broad = broad(seed, p);
    // Smooth along the shore, so that's one line and not a lot of specks;
    // and there's a bank there, up out of the lava and down into it.
    let up = broad + 18.0 * wave(10, 150.0) * smooth(30.0, 180.0, broad.abs());
    // No lava by a hole in the land, to run into it; and under a way in
    // there's a mound to come down on.
    let dry = smooth(REACH - 20.0, 130.0, pit);
    let up = up + (up.max(170.0) - up) * dry;
    let mound = smooth(380.0, -120.0, hole);
    let up = up + (up.max(190.0) - up) * mound;
    let bank = |v: f64| 24.0 * smooth(3.0, 40.0, v);
    let up = up + bank(up) - bank(-up);
    // (What's under the lava can't be seen: it's no deeper than it need be.)
    let up = if up < 0.0 {
        260.0 * up / (260.0 - up)
    } else {
        up
    };

    // Ragged where they meet, in bays, tongues and nooks.
    let rough = |k: u64| 0.1 * wave(k, 420.0) + 0.045 * wave(k ^ 16, 130.0);
    let a = wave(1, 3600.0) + rough(2);
    let b = wave(3, 3000.0) + rough(4);
    // How much of each there is; it's what there's most of.
    let basalt = smooth(0.0, 0.3, -a);
    let crimson = smooth(0.0, 0.3, a);
    let glass = smooth(0.0, 0.3, b) * (1.0 - basalt) * (1.0 - crimson);
    let ash = 1.0 - basalt.max(crimson).max(glass);
    let (kind, much) = if basalt > 0.5 {
        (Burnt::Basalt, basalt)
    } else if crimson > 0.5 {
        (Burnt::Crimson, crimson)
    } else if glass > 0.5 {
        (Burnt::Obsidian, glass)
    } else {
        (Burnt::Ash, ash)
    };
    let mut land = up;

    // The roof hangs lower or higher by region, with folds in it.
    let folds = 1.0 - 2.4 * wave(21, 760.0).abs();
    let mut roof =
        ROOF + fbm2(
            seed ^ ROOF_SALT,
            p.x,
            p.y,
            &[(4400.0, 760.0), (1350.0, 420.0)],
        ) - 260.0 * folds.max(0.0) * folds.max(0.0)
            + 40.0 * wave(22, 170.0);

    // Where in a basalt column's cell it is, if in any: each is one height.
    let mut site = p;
    if basalt > 0.0 && cell < 80 {
        // The column it's in: the nearest of points strewn on a grid.
        const W: f64 = 46.0;
        let (gx, gz) = ((p.x / W).floor() as i64, (p.y / W).floor() as i64);
        let mut best = (f64::MAX, 0u64);
        for j in gz - 1..=gz + 1 {
            for i in gx - 1..=gx + 1 {
                let k = hash2(s ^ 5, i, j);
                let c = DVec2::new(
                    (i as f64 + pick(k, 1, 0.15, 0.85)) * W,
                    (j as f64 + pick(k, 2, 0.15, 0.85)) * W,
                );
                let d = c.distance_squared(p);
                if d < best.0 {
                    best = (d, k);
                    site = c;
                }
            }
        }
        // (Its steps keep to their side of the lava's level, and are lower
        // by the shore.)
        let step = ((up / 48.0).floor() + 0.5) * 48.0;
        let step = step + pick(best.1, 3, -50.0, 65.0) * smooth(40.0, 220.0, up.abs());
        land += (step - up) * basalt;
        // And they hang from the roof as they stand on the ground.
        let long = pick(best.1, 4, 0.0, 1.0);
        let hang = (roof / 90.0).floor() * 90.0 - long * long * long * 210.0;
        roof += (hang - roof) * basalt;
        site = if basalt > 0.5 { site } else { p };
    }
    if glass > 0.0 {
        // Ridges of it, sharp along the top, and as sharp hanging down.
        let blade = |k: u64| {
            let v = 1.0 - 2.4 * gradient2(s ^ k, p.x / 260.0, p.y / 260.0).abs();
            v.max(0.0) * v.max(0.0)
        };
        let where_ = smooth(-0.1, 0.35, gradient2(s ^ 7, p.x / 620.0, p.y / 620.0));
        land += blade(6) * 230.0 * where_ * glass * smooth(20.0, 160.0, up);
        roof -= blade(26) * 420.0 * where_ * glass;
    }
    if crimson > 0.0 {
        // Swollen masses.
        let swell = 0.5 - gradient2(s ^ 27, p.x / 330.0, p.y / 330.0).abs();
        roof -= 260.0 * swell.max(0.0) * crimson;
    }

    // Lava falling: all it needs is a smooth lip to come from.
    let mut spout = 0.0f64;
    let mut falls = None;
    for f in near.falls.iter() {
        let off = f.off(p);
        if off < 1.0 {
            falls = Some((f.high, f.low));
        }
        if off < 4.0 && f.high {
            spout = spout.max(1.0 - off / 4.0);
        }
    }

    if cell < 60 {
        let where_ = smooth(-0.15, 0.4, wave(23, 900.0)) * smooth(0.25, 0.0, spout);
        if where_ > 0.0 {
            roof -= drips(s ^ DRIP_SALT, p, 330.0 * where_) * (1.0 - 0.7 * basalt);
        }
    }
    roof -= 90.0 * spout * spout;
    // The land falls away towards a hole in it, the roof rises to one.
    let lip = |off: f64, wide: f64| {
        let k = (1.0 - off.max(0.0) / wide).max(0.0);
        k * k
    };
    land -= 70.0 * lip(pit, 150.0);
    let rise = 170.0 * lip(split, 240.0) + 330.0 * lip(hole, 260.0);
    roof = roof.max(land + ROOM) + rise;

    // Pillars: the ground goes up and the roof comes down.
    let gap = roof - land;
    let (mut rises, mut sinks) = (0.0f64, 0.0f64);
    for g in &near.piers {
        let k = g.meet(site);
        rises = rises.max(k * g.share);
        sinks = sinks.max(k * (1.0 - g.share));
    }
    if rises > 0.0 {
        // (Its foot is out of the lava or well under it, as a shore is.)
        land += rises * gap;
        roof -= sinks * gap;
    }

    // The caves under the land: wide halls with pillars left standing.
    let c = seed ^ CAVE_SALT;
    let cave = |k: u64, long: f64| gradient2(c ^ k, p.x / long, p.y / long);
    let halls = cave(1, 1700.0) + 0.55 * cave(2, 620.0) + 0.2 * cave(3, 210.0) + 0.2;
    let under = UNDER_LEVEL as f64 - LAVA_LEVEL as f64;
    let deep = under - 110.0
        + 300.0 * cave(4, 800.0)
        + 110.0 * cave(5, 260.0)
        + 260.0 * (0.12 - halls).max(0.0);
    let mut lid = under - 90.0 + 1050.0 * smooth(-0.05, 0.75, halls) + 90.0 * cave(6, 240.0);
    if cell < 60 {
        lid -= drips(c, p, 230.0);
    }
    let mut lid = lid.min(land.min(up) - THICK);
    let mut deep = deep.max((ABYSS - LAVA_LEVEL + 60) as f64);
    if lid < deep + 30.0 {
        // (Solid.)
        (deep, lid) = (deep.min(lid), deep.min(lid));
    }

    // Those in the roof: smaller, and dry.
    let lofts = cave(11, 1500.0) + 0.6 * cave(12, 560.0) + 0.2 * cave(13, 190.0) + 0.02;
    let mid = LOFTS + 260.0 * cave(14, 2300.0);
    let tall = smooth(0.0, 0.6, lofts);
    let mut loft = mid - 230.0 * tall + 55.0 * cave(15, 230.0);
    let mut vault = mid + 480.0 * tall + 60.0 * cave(16, 280.0);
    if cell < 60 {
        vault -= drips(c ^ 9, p, 170.0);
    }
    let crust = CRUST
        + 170.0 * cave(17, 2400.0)
        + 70.0 * cave(18, 520.0)
        // A raised lip round a way in.
        + 230.0 * lip(hole, 170.0);
    vault = vault.min(crust - THICK);
    loft = loft.max(roof + THICK);
    if lofts <= 0.0 || vault < loft + 40.0 {
        (loft, vault) = (mid.max(roof + THICK), mid.max(roof + THICK));
    }

    // Now what's broken through. Down a rift are the caves under it, with
    // the land's edge fallen in here and there for a way down.
    if pit < 0.0 {
        let fallen = smooth(-0.1, 0.25, wave(31, 700.0));
        let slope = fallen * (1.0 - open * 1.3).max(0.0);
        // (In ledges.)
        let ledge = slope * (land - deep) / 84.0;
        let ledge = ledge.floor() + smooth(0.25, 0.75, ledge - ledge.floor());
        deep = deep.min(under + 60.0).max(deep + ledge * 84.0);
        lid = deep.max(lid).max(land);
        land = lid;
    }
    if split < 0.0 && hole > 0.0 {
        let high = roof + (mid + 420.0 - roof) * (1.0 - (1.0 - up_open) * (1.0 - up_open));
        vault = vault.max(high).min(crust - THICK).max(roof);
        roof = vault;
        loft = vault;
    }
    if hole < 0.0 {
        roof = crust;
        loft = crust;
        vault = crust;
    }
    let whole = |v: f64| (LAVA_LEVEL as f64 + v).floor() as i64;
    let deep = whole(deep);
    let lid = whole(lid).max(deep);
    let land = whole(land).max(lid);
    let roof = whole(roof).max(land);
    let loft = whole(loft).max(roof);
    let vault = whole(vault).max(loft);
    let crust = whole(crust).max(vault);

    // Its colour: from one kind's to the next by way of what's between,
    // each running into the other in patches.
    let patch = 0.2 * wave(11, 300.0) + 0.16 * wave(12, 85.0);
    let v = 1.0 - ash + patch;
    let ground = if v < 0.26 {
        // (Darker in places.)
        if wave(13, 900.0) + 1.5 * patch > 0.34 {
            colour::CINDER
        } else {
            colour::ASH
        }
    } else if crimson > basalt.max(glass) {
        if v < 0.6 {
            colour::SCORCHED
        } else {
            colour::DARK_RED
        }
    } else if v < 0.52 {
        colour::CINDER
    } else if basalt > glass || v < 0.72 {
        colour::BASALT
    } else {
        colour::OBSIDIAN
    };
    let over = land - LAVA_LEVEL;
    let shore = over as f64 + 40.0 * patch;
    let top = if over < 2 * PLATE || shore < 13.0 {
        colour::MAGMA
    } else if shore < 62.0 {
        colour::LAVA_CRUST
    } else if shore < 100.0 && ground != colour::OBSIDIAN {
        colour::BASALT
    } else if kind == Burnt::Basalt || cell > 20 {
        ground
    } else {
        // Fields of cracks with the glow coming through, down by the lava.
        let low = 1.0 - smooth(120.0, 420.0, over as f64);
        let wide = 0.07 * low * smooth(0.12, 0.4, wave(9, 1100.0));
        // (No hairlines: they'd be specks from further off.)
        if wide < 0.025 {
            ground
        } else {
            let crack = gradient2(s ^ 8, p.x / 420.0, p.y / 420.0).abs();
            if crack < wide {
                colour::MAGMA
            } else if crack < 2.2 * wide + 0.03 * patch {
                colour::LAVA_CRUST
            } else {
                ground
            }
        }
    };
    // The roof's as the ground is, but for the ash, which doesn't stick to
    // it; and it glows where lava comes through.
    let under = if spout > 0.62 + 0.2 * patch {
        colour::MAGMA
    } else if spout > 0.4 + 0.3 * patch {
        colour::LAVA_CRUST
    } else {
        match ground {
            colour::ASH => colour::CINDER,
            colour::CINDER => colour::BASALT,
            c => c,
        }
    };
    // The crust's cracked, and glows round the ways in, to find them by.
    let wide = 0.055 * smooth(0.0, 0.35, wave(42, 1500.0));
    let seam = if wide < 0.02 {
        1.0
    } else {
        wave(41, 640.0).abs() / wide
    };
    let rim = hole + 90.0 * patch;
    let shell = if rim < 34.0 || seam < 1.0 {
        colour::MAGMA
    } else if rim < 90.0 || seam < 2.4 {
        colour::LAVA_CRUST
    } else if patch > 0.03 {
        colour::CINDER
    } else {
        colour::BASALT
    };
    let fall = falls.and_then(|(high, low)| {
        let to = if low { UNDER_LEVEL } else { LAVA_LEVEL };
        let from = if high { roof } else { lid };
        (from > to).then_some((to, from))
    });
    Rock {
        deep,
        lid,
        land,
        roof,
        loft,
        vault,
        crust,
        kind,
        much,
        crimson,
        top,
        under,
        shell,
        edge: pit.min(hole),
        patch,
        fall,
    }
}

/// The columns of a section, and of all over and under it.
struct Columns {
    rocks: Vec<Rock>,
    /// What stands there, or reaches in.
    features: Vec<Feature>,
}

impl Columns {
    /// Those at `origin`, kept a while: the sections over one another are
    /// mostly made together, by different threads.
    fn at(seed: u64, origin: I64Vec3) -> Arc<OnceLock<Self>> {
        static KEPT: Kept<Arc<OnceLock<Columns>>> = Kept::new(64);
        let kept = KEPT.get((seed, origin.x, origin.z), Default::default);
        kept.get_or_init(|| {
            let near = Near::new(
                seed,
                (origin.x, origin.x + SIZE),
                (origin.z, origin.z + SIZE),
            );
            let at = |o: i64, i: i64| o + i * STUD + STUD / 2;
            let rocks = (0..N * N)
                .map(|k| rock_at(seed, at(origin.x, k % N), at(origin.z, k / N), 0, &near))
                .collect();
            let (x, z) = (origin.x, origin.z);
            let mut features = Vec::new();
            hell_features(seed, (x, x + SIZE), (z, z + SIZE), |f| features.push(f));
            Self { rocks, features }
        });
        kept
    }
}

/// Everything that stands on the ground of the depths within a box (or
/// reaches in).
pub fn hell_features(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Feature)) {
    const GRID: i64 = 150;
    let reach = FEATURE_REACH;
    let wide = |v: (i64, i64)| (v.0 - reach - GRID, v.1 + reach + GRID);
    let near = Near::new(seed, wide(x), wide(z));
    for gz in (z.0 - reach).div_euclid(GRID)..=(z.1 + reach).div_euclid(GRID) {
        for gx in (x.0 - reach).div_euclid(GRID)..=(x.1 + reach).div_euclid(GRID) {
            let h = hash2(seed ^ DEEP_SALT ^ 1, gx, gz);
            let roll = h % 100;
            if roll >= 30 {
                continue;
            }
            let stud = |g: i64, k: u64| {
                let v = g * GRID + (rnd(h, k) % GRID as u64) as i64;
                v.div_euclid(STUD) * STUD + STUD / 2
            };
            let (px, pz) = (stud(gx, 1), stud(gz, 2));
            let rock = rock_at(seed, px, pz, 0, &near);
            // In the caves under it and over it, where there's room.
            for (k, floor, ceiling) in [(1, rock.deep, rock.lid), (2, rock.loft, rock.vault)] {
                let g = rnd(h, 60 + k);
                if roll >= 14 + 6 * k
                    || ceiling - floor < 200
                    || k == 1 && floor < UNDER_LEVEL + 2 * COURSE
                    || rock.edge < 130.0
                {
                    continue;
                }
                let most = (ceiling - floor) as f64 - 90.0;
                let (what, tall, wide, colour) = match g % 8 {
                    0 | 1 => (What::Needle, 230.0, 30.0, colour::OBSIDIAN),
                    2 => (What::Needle, 160.0, 34.0, colour::BASALT),
                    3 => (What::Fungus, 90.0, 44.0, colour::ORANGE),
                    4 => (What::Fungus, 70.0, 36.0, colour::MAGENTA),
                    // (Still hot: they light the caves up.)
                    5 | 6 => (What::Needle, 110.0, 26.0, colour::MAGMA),
                    _ => (What::Crystal, 190.0, 38.0, colour::CRYSTAL_RUBY),
                };
                let size = pick(g, 1, 0.5, 1.2);
                if tall * size > most {
                    continue;
                }
                f(Feature {
                    what,
                    at: DVec3::new(px as f64, plates(floor as f64) as f64, pz as f64),
                    tall: tall * size,
                    wide: wide * size,
                    colour,
                    seed: g,
                });
            }
            let ground = rock.land;
            if ground < LAVA_LEVEL + 4 * COURSE || rock.edge < 130.0 {
                continue;
            }
            let foot = (ground + PLATE / 2).div_euclid(PLATE) * PLATE;
            let at = DVec3::new(px as f64, foot as f64, pz as f64);
            let room = (rock.roof - ground) as f64;
            // Fewer and smaller towards where another kind starts.
            let inside = smooth(0.45, 0.95, rock.much);
            let size = 0.6 + 0.4 * inside;
            let few = |percent: f64| (roll as f64) < percent * (0.25 + 0.75 * inside);
            let mut one = |what, tall: f64, wide: f64, colour| {
                // (Only where there's room for it.)
                if tall * size + 80.0 < room {
                    f(Feature {
                        what,
                        at,
                        tall: tall * size,
                        wide: wide * size,
                        colour,
                        seed: h,
                    })
                }
            };
            let fungus = |wide: f64| {
                let c = match (h >> 24) % 10 {
                    0..=2 => colour::RED,
                    3..=5 => colour::ORANGE,
                    6..=8 => colour::MAGENTA,
                    _ => colour::PURPLE,
                };
                (What::Fungus, wide * 1.1 + pick(h, 10, 50.0, 190.0), wide, c)
            };
            let rib = (
                What::Rib,
                pick(h, 9, 90.0, 150.0),
                pick(h, 10, 60.0, 90.0),
                colour::CREAM,
            );
            let (what, tall, wide, colour) = match rock.kind {
                Burnt::Crimson if few(24.0) => fungus(pick(h, 9, 45.0, 130.0)),
                // The first small ones, before it's crimson all over.
                Burnt::Ash if rock.crimson > 0.2 && roll < 7 => fungus(pick(h, 9, 36.0, 60.0)),
                Burnt::Ash if few(13.0) => (
                    What::Snag,
                    pick(h, 9, 90.0, 210.0),
                    pick(h, 10, 40.0, 80.0),
                    colour::BLACK,
                ),
                Burnt::Ash if roll == 13 => rib,
                Burnt::Basalt if roll == 0 => rib,
                _ => continue,
            };
            one(what, tall, wide, colour);
        }
    }
}

pub(super) fn hell(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
    let columns = Columns::at(wg.seed, origin);
    let Columns { rocks, features } = columns.get().expect("worked out");
    let (lo, hi) = (origin.y, origin.y + SIZE);
    let nothing = |r: &Rock| {
        let open = |a: i64, b: i64| a <= lo && b >= hi;
        !r.sea() && r.fall.is_none() && open(r.land, r.roof) || r.crust <= lo
    };
    let near =
        |f: &&Feature| f.at.y - 100.0 < hi as f64 && f.at.y + FEATURE_TALL as f64 > lo as f64;
    if rocks.iter().all(nothing) && !features.iter().any(|f| near(&f)) {
        return Section::new();
    }
    let mut c = Canvas::new(origin);
    for (k, r) in rocks.iter().enumerate() {
        let (i, j) = (k as i64 % N, k as i64 / N);
        let (sx, sz) = (origin.x / STUD + i, origin.z / STUD + j);
        let mut fill = |from: i64, to: i64, thick: i64, top: Colour, under: Colour| {
            if from < to && from < hi && to > lo {
                let last = std::cell::Cell::new((i64::MIN, colour::BLACK));
                c.column(sx, sz, from, to, |y| {
                    if to - y <= thick {
                        top
                    } else if y < from + COURSE {
                        under
                    } else {
                        // (In whole courses, for whole bricks.)
                        let course = (y - lo) / COURSE;
                        if last.get().0 != course {
                            last.set((course, r.rock(lo + course * COURSE)));
                        }
                        last.get().1
                    }
                });
            }
        };
        let thick = match (r.kind, r.top) {
            (Burnt::Basalt, _) => PLATE,
            (_, colour::MAGMA) => COURSE,
            _ => 2 * COURSE,
        };
        fill(ABYSS, r.deep, COURSE, r.floor(), colour::BLACK);
        fill(r.lid, r.land, thick, r.top, r.rock(r.lid));
        fill(r.roof, r.loft, COURSE, colour::CINDER, r.under);
        fill(r.vault, r.crust, COURSE, r.shell, r.rock(r.vault));
        if r.flooded() {
            c.pour(sx, sz, r.deep, UNDER_LEVEL.min(r.lid), Fluid::Lava);
        }
        if r.sea() {
            c.pour(sx, sz, r.land, LAVA_LEVEL, Fluid::Lava);
        }
        // What grows down from the red roof, some of it with a glowing tip.
        let wild = smooth(0.5, 0.9, r.crimson) * smooth(0.0, 0.16, r.patch);
        let h = hash2(wg.seed ^ DRIP_SALT, sx, sz);
        if (h & 0xffff) as f64 <= wild * 1100.0 && r.roof < r.loft && r.fall.is_none() {
            let long = pick(h, 1, 0.1, 1.0) * (r.roof - r.land - 120).min(360) as f64;
            let tip = r.roof - long as i64;
            c.column(sx, sz, tip, r.roof, |y| {
                if h >> 20 & 1 == 0 && y < tip + COURSE {
                    colour::MAGMA
                } else {
                    colour::DARK_RED
                }
            });
        }
        if let Some((from, to)) = r.fall {
            c.pour(sx, sz, from, to, Fluid::Lava);
        }
    }
    for f in features.iter().filter(near) {
        c.stand(f, |x, z| {
            let k = (z - origin.z).div_euclid(STUD) * N + (x - origin.x).div_euclid(STUD);
            let r = &rocks[k as usize];
            [r.deep, r.land, r.loft]
        });
    }
    c.build(wg, reg)
}

/// The far terrain of the depths: the rock at each of `n` by `n` points
/// `cell` apart from (x, z) on.
pub fn hell_far(seed: u64, (x, z): (i64, i64), n: i64, cell: i64) -> Vec<Vec<Slab>> {
    let near = Near::new(seed, (x, x + n * cell), (z, z + n * cell));
    (0..n * n)
        .map(|k| {
            rock_at(seed, x + k % n * cell, z + k / n * cell, cell, &near)
                .slabs()
                .collect()
        })
        .collect()
}

/// The lava falling in a box, from far off: from and to.
pub fn falls_far(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(DVec3, DVec3)) {
    let near = Near::new(seed, x, z);
    for g in &near.falls {
        let r = rock_at(seed, g.at.x as i64, g.at.y as i64, 0, &near);
        let Some((lo, hi)) = r.fall else {
            continue;
        };
        let half = (g.along.abs() * g.wide + g.along.perp().abs() * g.thin) * 0.85;
        f(
            DVec3::new(g.at.x - half.x, lo as f64, g.at.y - half.y),
            DVec3::new(g.at.x + half.x, hi as f64, g.at.y + half.y),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{held_in, wg};
    use super::*;

    /// Places strewn over the middle of the world.
    fn strewn(n: i64) -> impl Iterator<Item = (i64, i64)> {
        (0..n).map(|k| {
            let h = hash2(9, k, 0);
            let at = |h: u64| (h % 40_000) as i64 - 20_000;
            (at(h), at(h >> 24))
        })
    }

    #[test]
    fn the_depths_burn() {
        let mut kinds = std::collections::HashSet::new();
        let (mut sea, mut land) = (0, 0);
        for (x, z) in strewn(4000) {
            let r = hell_ground(55, x, z);
            kinds.insert(format!("{:?}", r.kind));
            if r.sea() { sea += 1 } else { land += 1 }
        }
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        assert!(sea * 5 > land && land * 3 > sea, "{sea} of lava to {land}");
    }

    /// There's rock over all of the open land, but for the few ways in; its
    /// underside is no ceiling but land of its own.
    #[test]
    fn a_roof_closes_over_the_depths() {
        for seed in [55, 7] {
            let (mut open, mut caves, mut low, mut high) = (0, 0, i64::MAX, 0);
            const COUNT: i64 = 8000;
            for (x, z) in strewn(COUNT) {
                let r = hell_ground(seed, x, z);
                let up = [r.deep, r.lid, r.land, r.roof, r.loft, r.vault, r.crust];
                assert!(up.is_sorted() && r.deep >= ABYSS, "{r:?}");
                assert!(r.crust < (HELL_TO as i64 + 1) * SIZE, "{r:?}");
                open += (r.vault == r.crust) as i64;
                caves += (r.loft < r.vault) as i64;
                if r.land < r.roof {
                    low = low.min(r.roof - r.land);
                    high = high.max(r.roof - r.land);
                }
            }
            assert!(open * 50 < COUNT, "seed {seed}: {open} of {COUNT} open");
            assert!(
                caves * 6 > COUNT,
                "seed {seed}: {caves} in the roof's caves"
            );
            assert!(low < 700 && high > 2500, "seed {seed}: {low} to {high}");
        }
    }

    /// Wherever somebody comes down there's a way in, not far off, that's
    /// open all the way to dry land.
    #[test]
    fn there_are_ways_in() {
        for (x, z) in strewn(200) {
            let p = DVec2::new(x as f64, z as f64);
            let shafts = grid(p, p, Round::WAYS, Round::WAYS);
            let near = shafts
                .map(|(x, z)| Round::shaft(55, x, z))
                .min_by(|a, b| a.at.distance(p).total_cmp(&b.at.distance(p)))
                .unwrap();
            assert!(near.at.distance(p) < 1.2 * Round::WAYS);
            let r = hell_ground(55, near.at.x as i64, near.at.y as i64);
            assert!(r.roof == r.crust && !r.sea(), "{near:?}: {r:?}");
        }
    }

    #[test]
    fn the_lower_caves_are_mostly_flooded() {
        for seed in [55, 7] {
            let (mut open, mut wet) = (0, 0);
            const COUNT: i64 = 8000;
            for (x, z) in strewn(COUNT) {
                let r = hell_ground(seed, x, z);
                open += (r.deep < r.lid) as i64;
                wet += r.flooded() as i64;
                // The sea over them has a bed that holds it.
                assert!(!r.sea() || r.land - r.lid > 60 || r.lid == r.deep, "{r:?}");
            }
            assert!(open * 2 > COUNT, "seed {seed}: {open} of {COUNT}");
            assert!(
                wet * 4 > open * 3 && wet < open,
                "seed {seed}: {wet} of {open}"
            );
        }
    }

    /// In places the open land breaks through into the caves under it and
    /// over it, some at once.
    #[test]
    fn the_land_breaks_through_both_ways() {
        let (mut down, mut both, mut up) = (0, 0, 0);
        for (gx, gz) in (-6..6).flat_map(|z| (-6..6).map(move |x| (x, z))) {
            if let Some(d) = Round::dome(55, gx, gz) {
                let r = hell_ground(55, d.at.x as i64, d.at.y as i64);
                assert!(r.roof == r.loft && r.roof as f64 > LAVA_LEVEL as f64 + LOFTS - 300.0);
                up += 1;
            }
            let Some(rift) = Rift::planned(55, gx, gz) else {
                continue;
            };
            let p = rift.points[Rift::POINTS / 2];
            let r = hell_ground(55, p.x as i64, p.y as i64);
            assert!(r.lid == r.land && r.deep < LAVA_LEVEL - 700, "{r:?}");
            down += 1;
            both += (r.roof == r.loft && r.vault - r.deep > 3500) as i32;
        }
        assert!(down > 30 && both > 10 && up > 30, "{down} {both} {up}");
    }

    /// Lava falls out of rock into lava, and nothing's in its way.
    #[test]
    fn lava_falls_from_the_roof_into_lava() {
        let (reg, wg) = wg();
        let near = Near::new(wg.seed, (-15_000, 15_000), (-15_000, 15_000));
        let mut into = [0; 3];
        for f in &near.falls {
            into[f.high as usize + (f.high && f.low) as usize] += 1;
            for k in 0..60 {
                let p = (f.at + way(k, 3) * pick(k, 4, 0.0, 2.0 * f.wide)).trunc();
                let r = rock_at(wg.seed, p.x as i64, p.y as i64, 0, &near);
                let Some((lo, hi)) = r.fall else {
                    assert!(k > 0 || f.off(p) >= 1.0, "nothing falls: {f:?} {r:?}");
                    continue;
                };
                assert_eq!(hi, if f.high { r.roof } else { r.lid });
                if f.low {
                    assert!(r.flooded() && lo == UNDER_LEVEL, "{f:?} {r:?}");
                    assert!(!f.high || r.lid == r.land, "{f:?} {r:?}");
                } else {
                    assert!(r.sea() && lo == LAVA_LEVEL, "{f:?} {r:?}");
                }
            }
        }
        assert!(into[0] > 5 && into[1] > 30 && into[2] > 3, "{into:?}");
        // As built: lava all the way.
        let f = near.falls.iter().find(|f| f.high && !f.low).unwrap();
        let stud = |v: f64| (v as i64).div_euclid(STUD) * STUD + STUD / 2;
        let (x, z) = (stud(f.at.x), stud(f.at.y));
        let r = rock_at(wg.seed, x, z, 0, &near);
        let (lo, hi) = r.fall.unwrap();
        for y in (lo + 6..hi - 6).step_by(60) {
            let p = I64Vec3::new(x, y, z);
            let pos = SectionPos::containing(p);
            let mut w = superbrick_common::world::World::new();
            w.insert_section(pos, wg.generate(&reg, pos));
            assert_eq!(w.fluid_at(p.as_dvec3()), Some(Fluid::Lava), "{p}");
        }
    }

    /// The lava in a rift, and that of the sea, has nowhere to run.
    #[test]
    fn the_depths_hold_their_lava() {
        let (reg, wg) = wg();
        let rifts: Vec<Rift> = (0..36)
            .filter_map(|k| Rift::planned(wg.seed, k % 6, k / 6))
            .collect();
        // (What's falling runs down, not out.)
        let still = |p: &I64Vec3| {
            let o = SectionPos::containing(*p).origin();
            let near = |v: i64| (v, v + SIZE);
            Near::new(wg.seed, near(o.x), near(o.z)).falls.is_empty()
        };
        let check = |from: &mut dyn Iterator<Item = I64Vec3>| {
            let n: usize = (from.filter(still).take(5))
                .map(|p| held_in(&reg, &wg, SectionPos::containing(p), Fluid::Lava))
                .sum();
            assert!(n > 1000, "{n}");
        };
        check(&mut rifts.iter().map(|r| {
            let p = r.points[2];
            I64Vec3::new(p.x as i64, UNDER_LEVEL - 10, p.y as i64)
        }));
        let sea = |x, z| hell_ground(wg.seed, x, z).sea();
        check(
            &mut strewn(3000)
                .filter(|&(x, z)| sea(x, z) && !sea(x + 300, z))
                .map(|(x, z)| I64Vec3::new(x, LAVA_LEVEL - 10, z)),
        );
    }

    /// All its rock holds together: no piece of it hangs in the air by
    /// itself, whatever holes there are round it.
    #[test]
    fn no_rock_floats_in_the_depths() {
        const STEP: i64 = 20;
        const SIDE: i64 = 330;
        for (seed, x, z) in [(55, 0, 0), (55, -9000, 4000), (7, 3000, -8000)] {
            let near = Near::new(seed, (x, x + SIDE * STEP), (z, z + SIDE * STEP));
            assert!(!near.rifts.is_empty() || !near.domes.is_empty());
            let rocks: Vec<Vec<(i64, i64)>> = (0..SIDE * SIDE)
                .map(|k| {
                    let r = rock_at(seed, x + k % SIDE * STEP, z + k / SIDE * STEP, 0, &near);
                    let all = [
                        (ABYSS, r.deep),
                        (r.lid, r.land),
                        (r.roof, r.loft),
                        (r.vault, r.crust),
                    ];
                    let mut out: Vec<(i64, i64)> = Vec::new();
                    for (lo, hi) in all.into_iter().filter(|s| s.0 < s.1) {
                        match out.last_mut() {
                            Some(l) if l.1 >= lo => l.1 = hi,
                            _ => out.push((lo, hi)),
                        }
                    }
                    out
                })
                .collect();
            // What can be got to from the bottom of a corner, through rock.
            let mut held: Vec<Vec<bool>> = rocks.iter().map(|r| vec![false; r.len()]).collect();
            held[0][0] = true;
            let mut next = vec![(0i64, 0usize)];
            while let Some((k, i)) = next.pop() {
                let (lo, hi) = rocks[k as usize][i];
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (a, b) = (k % SIDE + dx, k / SIDE + dz);
                    if !(0..SIDE).contains(&a) || !(0..SIDE).contains(&b) {
                        continue;
                    }
                    let o = b * SIDE + a;
                    for (j, r) in rocks[o as usize].iter().enumerate() {
                        if r.0 < hi && r.1 > lo && !held[o as usize][j] {
                            held[o as usize][j] = true;
                            next.push((o, j));
                        }
                    }
                }
            }
            for (k, h) in held.iter().enumerate() {
                let (i, j) = (k as i64 % SIDE, k as i64 / SIDE);
                // (What's by the edge may be held from past it.)
                if i.min(j) < 12 || i.max(j) >= SIDE - 12 {
                    continue;
                }
                assert!(
                    h.iter().all(|&h| h),
                    "seed {seed}: {:?} floats at {}, {}",
                    rocks[k],
                    x + i * STEP,
                    z + j * STEP
                );
            }
        }
    }

    /// The ground of the depths is in patches, not specks: hardly a stud
    /// differs in colour from all those round it. And lava has its bank.
    #[test]
    fn the_depths_arent_speckled() {
        for seed in [55, 7] {
            let at = |x: i64, z: i64| {
                let r = hell_ground(seed, 10 * x + 5, 10 * z + 5);
                (r.sea(), r.top)
            };
            let (mut specks, mut bare) = (0, 0);
            const COUNT: i64 = 20_000;
            for k in 0..COUNT {
                let h = hash2(9, k, 0);
                let (x, z) = ((h % 6000) as i64 - 3000, (h >> 20) as i64 % 6000 - 3000);
                let (lava, top) = at(x, z);
                let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(i, j)| at(x + i, z + j));
                specks += beside.iter().all(|b| *b != (lava, top)) as i64;
                // Right by the lava there's nothing but what it's burnt.
                let shore = !lava && beside.iter().any(|b| b.0);
                bare += (shore && matches!(top, colour::ASH | colour::DARK_RED)) as i64;
            }
            assert!(specks * 250 < COUNT, "seed {seed}: {specks} specks");
            assert!(bare * 2000 < COUNT, "seed {seed}: {bare} bare");
        }
    }

    /// One kind of ground gives way to another by way of what's between:
    /// ash and crimson ground never meet.
    #[test]
    fn burnt_ground_blends() {
        let mut between = 0;
        for z in (-20_000..20_000).step_by(410) {
            let near = Near::new(55, (-20_000, 20_000), (z, z + 1));
            let tops = (-2000..2000).map(|x| rock_at(55, 10 * x, z, 40, &near).top);
            let tops: Vec<Colour> = tops.collect();
            for w in tops.windows(2) {
                let pair = |a, b| w == [a, b] || w == [b, a];
                assert!(!pair(colour::ASH, colour::DARK_RED));
                assert!(!pair(colour::ASH, colour::OBSIDIAN));
                between += pair(colour::ASH, colour::SCORCHED) as usize;
            }
        }
        assert!(between > 20, "{between}");
    }

    /// From far off the depths are the same: the land and the roof as high,
    /// broken through in the same places, and mostly of the same colours.
    #[test]
    fn far_depths_match() {
        for cell in [20, 40, 80, 160] {
            let (mut same, mut n, mut off, mut holes) = (0, 0, 0, 0);
            for (x, z) in strewn(3000) {
                let near = Near::new(55, (x, x + 1), (z, z + 1));
                let a = rock_at(55, x, z, 0, &near);
                let b = rock_at(55, x, z, cell, &near);
                n += 1;
                same += (a.top == b.top) as i32;
                off += ((a.land - b.land).abs() > 130 || (a.roof - b.roof).abs() > 260) as i32;
                let open = |r: &Rock| (r.lid == r.land, r.roof == r.loft, r.vault == r.crust);
                holes += (open(&a) != open(&b)) as i32;
            }
            assert!(same * 10 > n * 7, "cell {cell}: {same} of {n}");
            assert!(off * 25 < n, "cell {cell}: {off} of {n} aren't as high");
            assert!(holes * 50 < n, "cell {cell}: {holes} of {n} aren't as open");
        }
    }
}
