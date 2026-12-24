//! What hell's rock is cut and hung from: rifts, domes, shafts, piers, falls
//! and what drips.

use super::*;

/// A crack that winds across the land, through into the caves under it; and
/// some of them up through the roof too.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rift {
    pub(super) points: [DVec2; Rift::POINTS],
    wide: [f64; Rift::POINTS],
    /// Whether the roof's split over it.
    pub(super) up: bool,
    seed: u64,
}

/// A round hole: through the roof, or up into it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Round {
    pub(super) at: DVec2,
    pub(super) r: f64,
    pub(super) seed: u64,
}

/// A pillar where the roof comes down to the ground and that up to it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pier {
    at: DVec2,
    /// How thick it is at its waist, and how far off its foot starts.
    waist: f64,
    foot: f64,
    /// How much of the way the ground comes up to meet the roof; and how
    /// much of it they come at all (a broken one's halves don't meet).
    pub(super) share: f64,
    whole: f64,
    seed: u64,
}

/// Lava falling from the roof, or a cave's ceiling.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fall {
    pub(super) at: DVec2,
    /// How wide it is one way, and the other.
    pub(super) along: DVec2,
    pub(super) wide: f64,
    pub(super) thin: f64,
    /// Whether it starts at the roof, and ends in the lower caves.
    pub(super) high: bool,
    pub(super) low: bool,
}

/// How ragged a hole's edge is at `p`, as a share of how wide it is: never
/// so that a piece of the edge comes off.
fn ragged(seed: u64, p: DVec2) -> f64 {
    0.26 * gradient2(seed, p.x / 300.0, p.y / 300.0)
        + 0.07 * gradient2(seed ^ 1, p.x / 95.0, p.y / 95.0)
}

impl Rift {
    const GRID: f64 = 4600.0;
    pub(super) const POINTS: usize = 7;

    /// How far off its edge `p` is (less than nothing inside), and how wide
    /// it is there. Only roughly when it's further than `REACH`.
    pub(super) fn off(&self, p: DVec2) -> (f64, f64) {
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
    pub(super) fn planned(seed: u64, gx: i64, gz: i64) -> Option<Self> {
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
pub(super) const REACH: f64 = 420.0;

impl Round {
    pub(super) fn off(&self, p: DVec2) -> f64 {
        let d = p.distance(self.at) - self.r;
        if d > REACH {
            return d;
        }
        d - self.r * ragged(self.seed, p)
    }

    /// How big the cells are that have a way in each.
    pub(super) const WAYS: f64 = 3600.0;
    /// And of domes.
    const DOMES: f64 = 2900.0;

    /// The way in through the roof of a cell of the grid: every one has one.
    pub(super) fn shaft(seed: u64, gx: i64, gz: i64) -> Self {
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
    pub(super) fn dome(seed: u64, gx: i64, gz: i64) -> Option<Self> {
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

/// The cells of the grid that ways in are on within `reach` of a box.
pub fn ways(lo: DVec2, hi: DVec2, reach: f64) -> impl Iterator<Item = (i64, i64)> {
    grid(lo, hi, reach, Round::WAYS)
}

/// Where the way in of one is, and how wide.
pub fn way_in(seed: u64, gx: i64, gz: i64) -> (DVec2, f64) {
    let shaft = Round::shaft(seed, gx, gz);
    (shaft.at, shaft.r)
}

/// The cells of a grid within `reach` of a box.
pub(super) fn grid(
    lo: DVec2,
    hi: DVec2,
    reach: f64,
    size: f64,
) -> impl Iterator<Item = (i64, i64)> {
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
            // None in a hole, or on its edge, nor in a city.
            let clear = city::ruins(seed, at.x, at.y) < -0.02
                && rifts_near(seed, at).all(|r| r.off(at).0 > foot + 60.0)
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
    pub(super) fn meet(&self, p: DVec2) -> f64 {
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
    pub(super) fn off(&self, p: DVec2) -> f64 {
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
pub(super) struct Near {
    pub(super) rifts: Vec<Rift>,
    pub(super) shafts: Vec<Round>,
    pub(super) domes: Vec<Round>,
    pub(super) piers: Vec<Pier>,
    pub(super) falls: Vec<Fall>,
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

    pub(super) fn new(seed: u64, x: (i64, i64), z: (i64, i64)) -> Self {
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

/// The holes right through the land and the roof near a box: what nothing
/// can be built over, or under.
pub(crate) struct Gaps {
    rifts: Vec<Rift>,
    shafts: Vec<Round>,
}

pub(crate) fn gaps_near(seed: u64, lo: DVec2, hi: DVec2) -> Gaps {
    let Near { rifts, shafts, .. } = Near::without_falls(seed, lo, hi);
    Gaps { rifts, shafts }
}

impl Gaps {
    pub fn is_empty(&self) -> bool {
        self.rifts.is_empty() && self.shafts.is_empty()
    }

    /// How far `p` is from the edge of the nearest, less than nothing in it.
    pub fn off(&self, p: DVec2) -> f64 {
        let rifts = self.rifts.iter().map(|r| r.off(p).0);
        rifts
            .chain(self.shafts.iter().map(|s| s.off(p)))
            .fold(REACH, f64::min)
    }
}

/// How high the land is over the sea, about.
pub(super) fn broad(seed: u64, p: DVec2) -> f64 {
    50.0 + fbm2(
        seed ^ HELL_SALT,
        p.x,
        p.y,
        &[(5200.0, 520.0), (1700.0, 330.0), (520.0, 90.0)],
    )
}

/// Cones hanging from a ceiling, how far down at `p`: strewn on a grid, up
/// to `long`.
pub(super) fn drips(seed: u64, p: DVec2, long: f64) -> f64 {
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
