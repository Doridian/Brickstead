//! Heavenly cities: on a few large islands of their own, white and gold and
//! glass, made for living well.
//!
//! A city is round, in four terraces going up to the hall in its middle.
//! Broad ways lead up to that from four sides, over stairs; between them, on
//! the diagonals, water runs out from round the hall, falls from terrace to
//! terrace and off the island's edge. On the second terrace are towers, a
//! skywalk from one to the next, and what's everyone's (baths, a library, a
//! theatre, a glasshouse), on the third homes, on the lowest orchards and
//! sails that drink the light.
//!
//! All of it is made by the column (`City::column`): what's built at a stud
//! follows from the city's plan alone. So each section is made by itself, and
//! the far view (`client/src/lod/sky.rs`) asks the same.

use super::*;

mod stack;
#[cfg(test)]
mod tests;
mod works;

pub use stack::{Stack, Stuff};
use stack::{off_nearest, turns};
use works::{Palette, SKYWALK, What, Work};

/// How large a city is (its radius), of its island.
const SHARE: f64 = 0.82;
/// How far out its terraces go, of all of it, from the middle; and how high
/// (units) each is over the lowest.
const RINGS: [f64; 3] = [0.24, 0.52, 0.8];
const LEVELS: [i64; 3] = [29 * COURSE, 18 * COURSE, 9 * COURSE];
/// Half how wide the ways up are, and their stairs' slope.
const WAY: f64 = 60.0;
const SLOPE: f64 = 0.4;
/// Half how wide the water is, how deep, and how far under its banks.
const CANAL: f64 = 36.0;
const DEEP: i64 = 28;
const LOW: i64 = 4;
/// Where it's round the hall.
const MOAT: (f64, f64) = (326.0, 372.0);
/// Under each fall: how far out and how wide the pool is.
const POOL: (f64, f64) = (96.0, 74.0);
/// How far down (units) it falls off the edge.
const FALLS: f64 = 900.0;
/// The walk round each terrace: from its inner edge, and how wide.
const WALK: (f64, f64) = (26.0, 96.0);
/// How far over its lowest terrace anything of a city goes.
pub(super) const TALL: i64 = 1700;
/// How far under the lowest terrace what's drawn from afar begins.
const UNDER: i64 = 100;
/// Lamps are this far apart (units) along the ways.
const LAMPS: i64 = 180;

/// The city of an island.
pub struct City {
    /// Its middle, the height of its lowest terrace, and its radius.
    c: DVec2,
    y: i64,
    r: f64,
    look: Palette,
    works: Vec<Work>,
    /// How far out towers stand, and which way each is from the middle.
    towers: (f64, Vec<DVec2>),
    /// How far out the island's edge is along each diagonal.
    edges: [f64; 4],
    seed: u64,
}

/// `cos` and `sin` of a 32nd of a turn and of three: the middles between the
/// ways and the water, halved again.
const MID: (f64, f64) = (0.923_879_532_511, 0.382_683_432_365);
const Q1: (f64, f64) = (0.980_785_280_403, 0.195_090_322_016);
const Q3: (f64, f64) = (0.831_469_612_303, 0.555_570_233_020);

/// The `k`th of eight ways out that are `at` round from an axis or, every
/// other one, from the next as far back: so it's the same to both sides.
fn eighth(k: usize, (a, b): (f64, f64)) -> DVec2 {
    let v = [
        (a, b),
        (b, a),
        (-b, a),
        (-a, b),
        (-a, -b),
        (-b, -a),
        (b, -a),
        (a, -b),
    ][k % 8];
    DVec2::new(v.0, v.1)
}

/// How high the ground is over a city's lowest terrace, `v` from the middle
/// of one of radius `r`; none outside, where the island goes on as it likes
/// (but for the water's beds).
pub(super) fn ground(v: DVec2, r: f64) -> Option<i64> {
    let rho = v.length();
    let (lane, along) = (v.abs().min_element(), v.abs().max_element());
    let level = |rho: f64| {
        let ring = RINGS.iter().position(|&q| rho < q * r);
        ring.map_or(0, |k| LEVELS[k])
    };
    // The water, out along the diagonals.
    let s = (v.x.abs() + v.y.abs()) * std::f64::consts::FRAC_1_SQRT_2;
    let off = (v.x.abs() - v.y.abs()).abs() * std::f64::consts::FRAC_1_SQRT_2;
    if s > MOAT.0 && off < CANAL {
        return Some(level(rho) - DEEP);
    }
    if rho >= r {
        return None;
    }
    if (MOAT.0..MOAT.1).contains(&rho) && lane >= WAY {
        return Some(LEVELS[0] - DEEP);
    }
    for (k, q) in RINGS.iter().enumerate() {
        let wall = q * r;
        let low = LEVELS.get(k + 1).copied().unwrap_or(0);
        if off < POOL.1 && (wall..wall + POOL.0).contains(&rho) {
            return Some(low - DEEP);
        }
        // The stairs, out from each wall.
        let down = plates((along - wall).max(0.0) * SLOPE);
        if lane < WAY && rho >= wall && down < LEVELS[k] - low {
            return Some(LEVELS[k] - down);
        }
    }
    Some(level(rho))
}

impl City {
    /// The city on island `i`, if that's one with a city.
    pub(super) fn of(i: &Island) -> Option<Arc<City>> {
        static KEPT: Kept<Arc<City>> = Kept::new(500);
        (i.kind == Isle::City).then(|| KEPT.get((i.seed, 0, 0), || Arc::new(Self::plan(i))))
    }

    fn plan(i: &Island) -> Self {
        let (h, r) = (i.seed, radius(i.r));
        let look = Palette {
            glass: [colour::GLASS, colour::BLUE_GLASS, colour::TEAL_GLASS]
                [(rnd(h, 40) % 3) as usize],
            accent: [
                colour::LAVENDER,
                colour::MEDIUM_BLUE,
                colour::SAND_GREEN,
                colour::CORAL,
            ][(rnd(h, 41) % 4) as usize],
            crystal: i.gem,
        };
        let y = plates(i.y);
        let mut works = Vec::new();
        let mut put = |what, at: DVec2, level: i64, front: DVec2, tall| {
            // (On whole studs, so it's as round one way as the other.)
            let at = (at / STUD as f64).round() * STUD as f64;
            let seed = rnd(h, 100 + works.len() as u64);
            works.push(Work {
                what,
                at,
                y: y + level,
                front,
                tall,
                seed,
            });
        };
        put(What::Hall, DVec2::ZERO, LEVELS[0], DVec2::X, 0);
        // The second terrace: a tower, something for everyone, and so on
        // round.
        let commons = [What::Baths, What::Library, What::Theatre, What::Glasshouse];
        let first = rnd(h, 42) as usize;
        let mid = (RINGS[0] + RINGS[1]) / 2.0 * r + 52.0;
        let mut towers = Vec::new();
        for k in 0..8 {
            let d = eighth(k, MID);
            if (k + first).is_multiple_of(2) {
                let turns = 4 + (rnd(h, 50 + k as u64) % 3) as i64;
                put(What::Tower, d * mid, LEVELS[1], -d, turns * SKYWALK / 3);
                towers.push((d * mid / STUD as f64).round() * STUD as f64);
            } else {
                let what = commons[(k / 2 + first) % 4];
                put(what, d * mid, LEVELS[1], -d, 0);
            }
        }
        // The third: homes, and a place to sit among them.
        for k in 0..8 {
            let j = 60 + k as u64;
            // (One further out, the next further in; and pavilions under the
            // orchard's trees.)
            let (in_, out) = (RINGS[1] * r + 240.0, RINGS[2] * r - 146.0);
            for (n, (at, far)) in [(Q1, out), (MID, in_), (Q3, out), (Q1, 0.9 * r)]
                .into_iter()
                .enumerate()
            {
                let d = eighth(k, at);
                // (Clear of the ways and of the water.)
                let v = d * far;
                let lane = v.abs().min_element();
                let off = (v.x.abs() - v.y.abs()).abs() * std::f64::consts::FRAC_1_SQRT_2;
                if n == 3 {
                    if off > CANAL + 90.0 && lane > WAY + 90.0 {
                        put(What::Pavilion, v, 0, -d, 0);
                    }
                } else if off > CANAL + 116.0 && lane > WAY + 116.0 {
                    let storeys = 2 + (rnd(h, j + 10 * n as u64) % 3 / 2) as i64;
                    put(What::Home, v, LEVELS[2], -d, storeys * 7 * COURSE);
                }
            }
        }
        // The lowest: sails by the edge, facing out.
        for k in 0..8 {
            let d = eighth(k, MID);
            put(
                What::Sail,
                d * (0.955 * r - 60.0),
                0,
                d,
                620 + 40 * (rnd(h, 80 + k as u64) % 4) as i64,
            );
        }
        let edges = std::array::from_fn(|k| {
            let d = eighth(
                2 * k,
                (
                    std::f64::consts::FRAC_1_SQRT_2,
                    std::f64::consts::FRAC_1_SQRT_2,
                ),
            );
            let mut s = r;
            while i.out(i.c + d * s) < 1.0 && s < 2.0 * i.r {
                s += STUD as f64;
            }
            s
        });
        Self {
            c: i.c,
            y,
            r,
            look,
            works,
            towers: (mid, towers),
            edges,
            seed: h,
        }
    }

    /// Whether any of it may be in a box (units).
    pub(super) fn reaches(&self, x: (i64, i64), z: (i64, i64)) -> bool {
        let r = self.r.max(self.edges.into_iter().fold(0.0, f64::max)) + 80.0;
        let (lo, hi) = (
            DVec2::new(x.0 as f64, z.0 as f64),
            DVec2::new(x.1 as f64, z.1 as f64),
        );
        self.c.clamp(lo, hi).distance_squared(self.c) < r * r
    }

    /// The buildings that reach into a box.
    fn near(&self, x: (i64, i64), z: (i64, i64)) -> Vec<Work> {
        let lo = DVec2::new(x.0 as f64, z.0 as f64) - self.c;
        let hi = DVec2::new(x.1 as f64, z.1 as f64) - self.c;
        let mut out = self.works.clone();
        out.retain(|w| w.at.clamp(lo, hi).distance(w.at) < w.what.reach());
        out
    }

    /// What's built in the column at (x, z), with `works` what's near there.
    fn column(&self, x: i64, z: i64, works: &[Work], s: &mut Stack) {
        let v = DVec2::new(x as f64, z as f64) - self.c;
        let rho = v.length();
        self.water(v, s);
        if rho >= self.r {
            return;
        }
        let Some(up) = ground(v, self.r) else { return };
        let turn = turns(v);
        self.walls(v, rho, turn, up, s);
        self.ways(v, rho, turn, up, s);
        for w in works {
            w.paint(v, &self.look, s);
        }
        self.skywalk(v, rho, turn, s);
    }

    /// The water in its beds, and where it falls.
    fn water(&self, v: DVec2, s: &mut Stack) {
        let rho = v.length();
        let along = (v.x.abs() + v.y.abs()) * std::f64::consts::FRAC_1_SQRT_2;
        let off = (v.x.abs() - v.y.abs()).abs() * std::f64::consts::FRAC_1_SQRT_2;
        if along < MOAT.0 - 1.0 || off > POOL.1 {
            if (MOAT.0..MOAT.1).contains(&rho) && v.abs().min_element() >= WAY {
                let top = self.y + LEVELS[0];
                s.put(top - DEEP, top - LOW, Stuff::Water);
            }
            return;
        }
        let quarter = match (v.x >= 0.0, v.y >= 0.0) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        };
        let edge = self.edges[quarter];
        // Piers at either side of a fall.
        for (k, q) in RINGS.iter().enumerate() {
            let low = LEVELS.get(k + 1).copied().unwrap_or(0);
            if (0.0..16.0).contains(&(rho - q * self.r)) && (CANAL..CANAL + 16.0).contains(&off) {
                let (lo, hi) = (self.y + low - DEEP, self.y + LEVELS[k] + COURSE);
                s.lay(lo, hi, colour::WHITE);
                return;
            }
        }
        // A spout of white stone carries it out over the ragged edge.
        let end = if off < CANAL { edge - 5.0 } else { edge + 15.0 };
        if (edge - 200.0..end).contains(&along) && off < CANAL + 16.0 {
            let top = if off < CANAL { -DEEP } else { PLATE };
            let thick = (along - edge + 200.0) as i64 / 4;
            s.lay(self.y - DEEP - thick, self.y + top, colour::WHITE);
        }
        if off < CANAL && along >= edge - 5.0 {
            if along < edge + 30.0 {
                // Off the edge, ever thinner.
                let down = FALLS * (1.0 - 0.8 * off / CANAL);
                s.put(self.y - down as i64, self.y - LOW, Stuff::Water);
            }
            return;
        }
        let Some(bed) = ground(v, self.r) else { return };
        // (Where a bed is, the ground is just so much lower.)
        let level = [LEVELS[0], LEVELS[1], LEVELS[2], 0]
            .into_iter()
            .find(|l| l - DEEP == bed);
        let Some(level) = level else { return };
        let mut top = level - LOW;
        for (k, q) in RINGS.iter().enumerate() {
            if off < CANAL && (q * self.r..q * self.r + 16.0).contains(&rho) {
                top = LEVELS[k] - LOW;
            }
        }
        s.put(self.y + bed, self.y + top, Stuff::Water);
    }

    /// The walls round the terraces: arches in them, a parapet on top, and
    /// gardens hanging down.
    fn walls(&self, v: DVec2, rho: f64, turn: f64, up: i64, s: &mut Stack) {
        let (lane, y) = (v.abs().min_element(), self.y);
        let off = (v.x.abs() - v.y.abs()).abs() * std::f64::consts::FRAC_1_SQRT_2;
        for (k, q) in RINGS.iter().enumerate() {
            let wall = q * self.r;
            if !(wall - 24.0..wall + 10.0).contains(&rho) {
                continue;
            }
            let (high, low) = (LEVELS[k], LEVELS.get(k + 1).copied().unwrap_or(0));
            let (top, foot) = (y + high, y + low);
            let open = lane < WAY || off < CANAL;
            if rho >= wall {
                // What hangs over the edge, more here and less there.
                let lock = (turn * 0.628 * wall) as u64;
                let h = rnd(self.seed ^ k as u64, 500 + lock);
                if lane > WAY + 20.0 && off > CANAL + 12.0 && h % 5 < 3 {
                    let leaf = [
                        colour::LEAF_LIGHT,
                        colour::LEAF_PINK,
                        colour::LEAF_WHITE,
                        colour::LEAF,
                    ];
                    let of = leaf[(rnd(self.seed, 520 + lock / 7) % 4) as usize];
                    let long = 12 + (h >> 8) as i64 % (high - low - 30).max(1);
                    s.lay(top - plates(long as f64), top + COURSE + PLATE, of);
                }
                continue;
            }
            s.lay(foot - COURSE, y + up, colour::WHITE);
            if open {
                continue;
            }
            // Arches along it, a light in each.
            let n = (std::f64::consts::TAU * wall / 80.0).round();
            let x = off_nearest(turn, n, wall).abs();
            if x < 27.0 {
                let arch = foot + 40 + stack::ball(27.0, x) as i64;
                if rho >= wall - 14.0 {
                    s.clear(foot, arch);
                } else {
                    s.lay(foot, arch, self.look.accent);
                    if x < 6.0 {
                        s.lay(foot + 24, foot + 36, colour::LAMP);
                    }
                }
            }
            s.lay(top - COURSE, top, colour::GOLD);
            if rho >= wall - 12.0 {
                s.lay(top, top + COURSE, colour::WHITE);
            }
        }
    }

    /// The ways and walks: their paving, bridges over the water, and lamps.
    fn ways(&self, v: DVec2, rho: f64, turn: f64, up: i64, s: &mut Stack) {
        let (lane, along) = (v.abs().min_element(), v.abs().max_element());
        let off = (v.x.abs() - v.y.abs()).abs() * std::f64::consts::FRAC_1_SQRT_2;
        let top = self.y + up;
        if lane < WAY && rho > 290.0 {
            // Its borders, between which it's of large slabs.
            let slab = (along as i64).div_euclid(40) + (lane >= 20.0) as i64;
            let c = match lane {
                l if l >= WAY - 10.0 => colour::WHITE,
                l if l >= WAY - 20.0 => self.look.accent,
                _ if slab.rem_euclid(2) == 0 => colour::CREAM,
                _ => colour::TAN,
            };
            s.lay(top - PLATE, top, c);
            if lane >= WAY - 10.0
                && RINGS
                    .iter()
                    .any(|q| (0.0..280.0).contains(&(along - q * self.r)))
            {
                // Beside stairs, something to hold on to.
                s.lay(top, top + COURSE, colour::WHITE);
            }
            self.lamp(
                (
                    lane - (WAY - 5.0),
                    (along - 90.0).rem_euclid(LAMPS as f64) - 5.0,
                ),
                top,
                s,
            );
            return;
        }
        if rho < MOAT.0 && rho > 280.0 {
            s.lay(top - PLATE, top, colour::CREAM);
            return;
        }
        // Round each terrace, by the wall of the next.
        let walk = RINGS
            .iter()
            .map(|q| q * self.r + WALK.0)
            .chain([MOAT.1 + 4.0]);
        for (k, from) in walk.enumerate() {
            let wide = if k == 3 { 70.0 } else { WALK.1 };
            let on = rho - from;
            if !(0.0..wide).contains(&on) {
                continue;
            }
            let edge = on < 10.0 || on >= wide - 10.0;
            let level = if k == 3 {
                LEVELS[0]
            } else {
                LEVELS.get(k + 1).copied().unwrap_or(0)
            };
            // Over the water there's a bridge, that starts well before it.
            let span = if k == 3 { CANAL + 34.0 } else { POOL.1 + 34.0 };
            if off < span {
                let over = 22.0 * (1.0 - (off / span) * (off / span));
                let deck = self.y + level + plates(over);
                s.lay(deck - 4 * PLATE, deck, colour::WHITE);
                if edge {
                    s.lay(deck, deck + COURSE, colour::WHITE);
                    s.lay(deck + COURSE, deck + COURSE + PLATE, colour::GOLD);
                }
                return;
            }
            if up == level {
                let c = if edge { colour::WHITE } else { colour::CREAM };
                s.lay(top - PLATE, top, c);
                let n = (std::f64::consts::TAU * from / LAMPS as f64).round();
                let post = off_nearest(turn + 0.5 / n, n, rho);
                self.lamp((on - (wide - 5.0), post), top, s);
            }
            return;
        }
        // Paths out from the walks, to each door and on, with flowers along
        // them.
        let ring = RINGS.iter().take_while(|&&q| rho >= q * self.r).count();
        let on = match ring {
            1 => off_nearest(turn + 1.0 / 16.0, 8.0, rho).abs() - 10.0,
            2 => off_nearest(turn, 32.0, rho).abs(),
            3 if rho < 0.9 * self.r => off_nearest(turn + 1.0 / 16.0, 8.0, rho).abs(),
            _ => return,
        };
        let level = LEVELS.get(ring).copied().unwrap_or(0);
        if up != level || on >= 30.0 || lane < WAY + 30.0 || off < CANAL + 30.0 {
            return;
        }
        if on < 16.0 {
            s.lay(top - PLATE, top, colour::CREAM);
        } else if on >= 20.0 && rho < (RINGS.get(ring).unwrap_or(&1.0) * self.r) - 40.0 {
            const BLOOMS: [Colour; 5] = [
                colour::LEAF_PINK,
                colour::LEAF_WHITE,
                colour::LEAF_YELLOW,
                colour::LAVENDER,
                colour::LEAF_CORAL,
            ];
            let bed = (rho as u64) / 50;
            let of = BLOOMS[(rnd(self.seed ^ ring as u64, 700 + bed) % 5) as usize];
            s.lay(top, top + PLATE, colour::LEAF_LIGHT);
            s.lay(top + PLATE, top + 2 * PLATE, of);
        }
    }

    /// A lamp on a post, that's so far off along both ways.
    fn lamp(&self, (a, b): (f64, f64), y: i64, s: &mut Stack) {
        let far = a.abs().max(b.abs());
        if far < 5.0 {
            s.fill(y, y + 60, colour::WHITE);
        }
        if far < 10.0 {
            s.fill(y + 60, y + 72, colour::LAMP);
            s.fill(y + 72, y + 76, colour::GOLD);
        }
    }

    /// From tower to tower, high over everything: slender, but stouter by
    /// the towers that hold it.
    fn skywalk(&self, v: DVec2, rho: f64, turn: f64, s: &mut Stack) {
        let (mid, towers) = &self.towers;
        let on = (rho - mid).abs();
        if on >= 30.0 {
            return;
        }
        let near = towers
            .iter()
            .map(|t| t.distance(v))
            .fold(f64::MAX, f64::min);
        // (Inside them it's their own floor.)
        if near < 82.0 {
            return;
        }
        let y = self.y + LEVELS[1] + SKYWALK;
        let k = (1.0 - (near - 82.0) / 330.0).max(0.0);
        let thick = 24 + (120.0 * k * k * (1.0 - on / 60.0)) as i64;
        s.fill(y - thick, y, colour::WHITE);
        s.fill(
            y - PLATE,
            y,
            if on < 20.0 {
                colour::CREAM
            } else {
                self.look.accent
            },
        );
        s.clear(y, y + 70);
        if on >= 20.0 {
            s.fill(y, y + COURSE, colour::WHITE);
            let post = off_nearest(turn, 48.0, *mid).abs() < 10.0;
            s.fill(
                y + COURSE,
                y + if post { 2 * COURSE } else { COURSE + PLATE },
                colour::GOLD,
            );
        }
    }

    /// Whether something `room` wide can grow at (x, z): none of the city's
    /// own works are there.
    pub(super) fn is_garden(&self, x: i64, z: i64, room: f64) -> bool {
        let v = DVec2::new(x as f64, z as f64) - self.c;
        let rho = v.length();
        let lane = v.abs().min_element();
        let off = (v.x.abs() - v.y.abs()).abs() * std::f64::consts::FRAC_1_SQRT_2;
        if lane < WAY + room || off < POOL.1 + room {
            return false;
        }
        let walled = RINGS.iter().any(|q| {
            let on = rho - q * self.r;
            on > -24.0 - room && on < WALK.0 + WALK.1 + room
        });
        let paved = rho < MOAT.1 + 84.0 + room;
        let built = self
            .works
            .iter()
            .any(|w| w.at.distance(v) < w.what.reach() + room);
        !walled && !paved && !built
    }

    /// What grows by (x, z), by draw `h`: in rows on the lowest terrace, for
    /// the fruit; how tall it is, how wide and of what colour.
    pub(super) fn tree(&self, x: i64, z: i64, h: u64) -> Option<(f64, f64, Colour)> {
        let v = DVec2::new(x as f64, z as f64) - self.c;
        let wide = pick(h, 9, 38.0, 58.0);
        if !self.is_garden(x, z, wide * 0.8) {
            return None;
        }
        let orchard = v.length() > RINGS[2] * self.r;
        let few = if orchard { 80 } else { 42 };
        let leaves = if orchard {
            [
                colour::LEAF,
                colour::LEAF_LIGHT,
                colour::LEAF_PINK,
                colour::LEAF_ORANGE,
            ]
        } else {
            [
                colour::LEAF_PINK,
                colour::LEAF_WHITE,
                colour::LEAF_PINK,
                colour::LEAF_LIGHT,
            ]
        };
        // (Each kind keeps to its own part.)
        let part = (turns(v) * 16.0) as u64;
        let of = leaves[(rnd(self.seed, 90 + part) % 4) as usize];
        (h % 100 < few).then(|| (wide * 1.5 + pick(h, 10, 46.0, 80.0), wide, of))
    }
}

/// How large the city of an island `r` large is.
pub(super) fn radius(r: f64) -> f64 {
    (r * SHARE / STUD as f64).round() * STUD as f64
}

/// What's built of cities in an area, by the column.
pub struct Built(Vec<(Arc<City>, Vec<Work>)>);

impl Isles {
    /// How high (units) anything stands over the ground of a box.
    pub fn tallest(&self, x: (i64, i64), z: (i64, i64)) -> i64 {
        if self.cities(x, z).is_empty() {
            FEATURE_TALL
        } else {
            TALL
        }
    }

    /// The cities that reach into a box, with what stands there.
    pub fn cities(&self, x: (i64, i64), z: (i64, i64)) -> Built {
        let all = self.0.iter().filter_map(City::of);
        let here = all.filter(|c| c.reaches(x, z));
        Built(here.map(|c| (c.clone(), c.near(x, z))).collect())
    }
}

impl Built {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What's built in the column at (x, z), of the area asked for.
    pub fn at(&self, x: i64, z: i64, out: &mut Stack) {
        out.runs.clear();
        for (city, works) in &self.0 {
            city.column(x, z, works, out);
        }
    }

    /// The same as it's seen from afar, and with the ground it's on.
    pub fn far(&self, x: i64, z: i64, out: &mut Stack) {
        out.runs.clear();
        for (city, works) in &self.0 {
            let v = DVec2::new(x as f64, z as f64) - city.c;
            if v.length() < city.r
                && let Some(up) = ground(v, city.r)
            {
                out.lay(city.y - UNDER, city.y + up, colour::TURF);
            }
            city.column(x, z, works, out);
        }
    }

    /// How high (units) an island is to be drawn under a city from afar in a
    /// cell this large: `far` draws the rest.
    pub fn under(&self, x: i64, z: i64, cell: i64) -> Option<i64> {
        let v = DVec2::new(x as f64, z as f64);
        let over = |c: &City| c.c.distance(v) < c.r - cell as f64;
        self.0
            .iter()
            .find(|(c, _)| over(c))
            .map(|(c, _)| c.y - UNDER)
    }
}
