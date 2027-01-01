//! Which cities are joined by rail, and which railways reach a place.

use super::*;
use crate::city::{self, urban};

/// Cities are looked for in squares this wide, at most one in each, at
/// places `GRID` apart.
const CELL: i64 = 24_000;
pub(super) const GRID: i64 = 800;
const LOOK: i64 = 2 * GRID;
/// A bigger city's middle is at least this much of one (`city::urban`), and
/// so many of the 121 places round it are in it.
const DEEP: f64 = 0.09;
const MANY: usize = 14;
/// How near and how far the middles of cities that are joined are, x and z
/// together.
const NEAR: i64 = 14_000;
const FAR: i64 = 46_000;
/// How many squares apart that can be.
const REACH: i64 = 2;
/// A line stays this near to the box round its two cities' middles.
pub(super) const ROUND: i64 = 14 * GRID;
/// Two lines are never nearer to each other than this: the one between cities
/// further apart isn't there.
const APART: i64 = 2 * (HALF + BANK);

/// The squares in which each place's beds are kept.
const PLACE: i64 = 1920;

type Found = Arc<Vec<Arc<Option<Line>>>>;

static SITES: Kept<Option<(i64, i64)>> = Kept::new(1 << 12);
static PAIRS: Kept<Option<Pair>> = Kept::new(1 << 12);
static DRAFTS: Kept<Arc<Option<Line>>> = Kept::new(1 << 9);
static LINES: Kept<Arc<Option<Line>>> = Kept::new(1 << 9);
/// The lines that can reach each `CELL`, and the beds each `PLACE`.
static THERE: Kept<Found> = Kept::new(1 << 10);
static BEDS: Kept<Arc<Vec<Bed>>> = Kept::new(1 << 13);
thread_local! {
    static LAST_THERE: Latest<Found> = const { Latest::new() };
    static LAST_BEDS: Latest<Arc<Vec<Bed>>> = const { Latest::new() };
}

/// Two cities' middles, to be joined.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pair {
    pub a: (i64, i64),
    pub b: (i64, i64),
}

impl Pair {
    /// All the land a line between them may take.
    pub fn round(&self) -> Rect {
        let of = |a: i64, b: i64| (a.min(b), a.max(b));
        Rect {
            x: of(self.a.0, self.b.0),
            z: of(self.a.1, self.b.1),
        }
        .grown(ROUND)
    }

    fn far(&self) -> i64 {
        (self.a.0 - self.b.0).abs() + (self.a.1 - self.b.1).abs()
    }

    /// Which goes first where two lines would be in each other's way.
    fn rank(&self) -> (i64, (i64, i64), (i64, i64)) {
        (self.far(), self.a, self.b)
    }
}

/// The middle of the bigger city in square (cx, cz), if there's one.
fn site(seed: u64, cx: i64, cz: i64) -> Option<(i64, i64)> {
    SITES.get((seed, cx, cz), || {
        let n = CELL / LOOK;
        let at = |k: i64| (cx * CELL + k % n * LOOK, cz * CELL + k / n * LOOK);
        let of = |p: (i64, i64)| urban(seed, p.0 as f64, p.1 as f64);
        let mut best: Option<(f64, (i64, i64))> = None;
        for p in (0..n * n).map(at) {
            let u = of(p);
            if u >= DEEP && best.is_none_or(|(b, _)| u > b) {
                best = Some((u, p));
            }
        }
        let (_, (x, z)) = best?;
        let round = (-5..=5).flat_map(|j| (-5..=5).map(move |i| (x + i * LOOK, z + j * LOOK)));
        (round.filter(|&p| of(p) > 0.0).count() >= MANY).then_some((x, z))
    })
}

/// Whether two places are in one city: no need of a railway.
fn one_city(seed: u64, a: (i64, i64), b: (i64, i64)) -> bool {
    const N: i64 = 24;
    (1..N).all(|k| {
        let at = |a: i64, b: i64| (a + (b - a) * k / N) as f64;
        urban(seed, at(a.0, b.0), at(a.1, b.1)) > city::EDGE
    })
}

/// The city in square (cx, cz) and the nearest one ahead of it (further on in
/// x, or in the same column of squares further on in z).
pub(super) fn pair(seed: u64, cx: i64, cz: i64) -> Option<Pair> {
    PAIRS.get((seed, cx, cz), || {
        let a = site(seed, cx, cz)?;
        let ahead = (0..=REACH).flat_map(|dx| (-REACH..=REACH).map(move |dz| (dx, dz)));
        ahead
            .filter(|&d| d.0 > 0 || d.1 > 0)
            .filter_map(|(dx, dz)| {
                let b = site(seed, cx + dx, cz + dz)?;
                Some(Pair { a, b })
            })
            .filter(|p| (NEAR..=FAR).contains(&p.far()) && !one_city(seed, p.a, p.b))
            .min_by_key(Pair::rank)
    })
}

/// The squares lines start from that may come into `area`.
fn sources(seed: u64, area: Rect) -> impl Iterator<Item = (i64, i64, Pair)> {
    let cells = |r: Range, back: i64, on: i64| {
        (r.0 - ROUND).div_euclid(CELL) - back..=(r.1 + ROUND).div_euclid(CELL) + on
    };
    let (xs, zs) = (cells(area.x, REACH, 0), cells(area.z, REACH, REACH));
    zs.flat_map(move |cz| xs.clone().map(move |cx| (cx, cz)))
        .filter_map(move |(cx, cz)| Some((cx, cz, pair(seed, cx, cz)?)))
        .filter(move |(_, _, p)| p.round().meets(&area))
}

/// The line from the city in a square as it is by itself.
fn draft(seed: u64, cx: i64, cz: i64) -> Arc<Option<Line>> {
    DRAFTS.get((seed, cx, cz), || {
        Arc::new(pair(seed, cx, cz).and_then(|p| route::plan(seed, &p)))
    })
}

/// The same, if no other's in its way that goes first.
fn line(seed: u64, cx: i64, cz: i64) -> Arc<Option<Line>> {
    LINES.get((seed, cx, cz), || {
        let own = draft(seed, cx, cz);
        let (Some(line), Some(pair)) = (own.as_ref(), pair(seed, cx, cz)) else {
            return own;
        };
        let wide = line.bounds.grown(APART);
        let blocked = sources(seed, wide)
            .filter(|(_, _, p)| p.rank() < pair.rank())
            .any(|(x, z, _)| (draft(seed, x, z).as_ref().as_ref()).is_some_and(|o| meet(line, o)));
        if blocked { Arc::new(None) } else { own }
    })
}

/// Whether two lines come too near each other.
fn meet(a: &Line, b: &Line) -> bool {
    let all = |l: &Line| -> Vec<Rect> {
        let own = l.parts.iter().map(Part::ground);
        own.chain(l.stations.iter().map(Station::ground)).collect()
    };
    let (a, b) = (all(a), all(b));
    (a.iter()).any(|r| {
        let wide = r.grown(APART);
        b.iter().any(|o| wide.meets(o))
    })
}

/// Every line that reaches into `area`.
pub(super) fn lines_in(seed: u64, area: Rect) -> Vec<Arc<Option<Line>>> {
    let mut out: Vec<Arc<Option<Line>>> = Vec::new();
    for cz in area.z.0.div_euclid(CELL)..=(area.z.1 - 1).div_euclid(CELL) {
        for cx in area.x.0.div_euclid(CELL)..=(area.x.1 - 1).div_euclid(CELL) {
            for l in there(seed, cx, cz).iter() {
                let line = l.as_ref().as_ref().expect("only lines");
                // (One forgotten and planned again is the same line.)
                let same = |o: &Arc<Option<Line>>| {
                    (o.as_ref().as_ref()).is_some_and(|o| o.parts[0].at == line.parts[0].at)
                };
                if line.bounds.meets(&area) && !out.iter().any(same) {
                    out.push(l.clone());
                }
            }
        }
    }
    out
}

/// Every line with something in square (cx, cz).
fn there(seed: u64, cx: i64, cz: i64) -> Found {
    THERE.get_near(&LAST_THERE, (seed, cx, cz), || {
        let of = |c: i64| (c * CELL, (c + 1) * CELL);
        let area = Rect {
            x: of(cx),
            z: of(cz),
        };
        let found = sources(seed, area)
            .map(|(x, z, _)| line(seed, x, z))
            .filter(|l| (l.as_ref().as_ref()).is_some_and(|l| l.bounds.meets(&area)));
        Arc::new(found.collect())
    })
}

/// The beds whose banks reach the square round (x, z).
pub(super) fn near(seed: u64, x: i64, z: i64) -> Arc<Vec<Bed>> {
    let (px, pz) = (x.div_euclid(PLACE), z.div_euclid(PLACE));
    BEDS.get_near(&LAST_BEDS, (seed, px, pz), || {
        let of = |c: i64| (c * PLACE, (c + 1) * PLACE);
        let area = Rect {
            x: of(px),
            z: of(pz),
        }
        .grown(BANK);
        let mut out = Vec::new();
        for l in lines_in(seed, area) {
            let line = l.as_ref().as_ref().expect("only lines");
            let over = line.tunnels.iter().map(|t| {
                let (along, across) = ((t.t0, t.t1), (t.at - HALF, t.at + HALF));
                let (x, z) = if t.along_x {
                    (along, across)
                } else {
                    (across, along)
                };
                Bed::Under(Rect { x, z }, t.along_x)
            });
            let level = line
                .stations
                .iter()
                .map(|s| Bed::Level(s.ground(), s.land()));
            let track = line.parts.iter().map(|&p| Bed::Track(p));
            // (Of those as near the first counts: what's over a tunnel.)
            let all = over.chain(track).chain(level);
            out.extend(all.filter(|b| b.rect().meets(&area)));
        }
        Arc::new(out)
    })
}

/// The lines from the squares up to `r` from the origin's, and how many
/// pairs of cities there are, for tests.
#[cfg(test)]
pub fn sample(seed: u64, r: i64) -> (Vec<Arc<Option<Line>>>, usize) {
    let cells = (-r..=r).flat_map(|cz| (-r..=r).map(move |cx| (cx, cz)));
    let paired: Vec<_> = cells.filter(|&(x, z)| pair(seed, x, z).is_some()).collect();
    let lines = paired.iter().map(|&(x, z)| line(seed, x, z));
    (lines.filter(|l| l.is_some()).collect(), paired.len())
}
