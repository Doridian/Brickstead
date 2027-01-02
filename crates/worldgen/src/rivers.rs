//! Rivers: each rises at a spring at the foot of a slope, its head cut a
//! couple of studs into the hillside so it starts against a wall, and
//! runs downhill from there to the sea, into a longer river, or to a
//! lake in a hollow it can't leave, only ever one way.
//!
//! A river is worked out in two goes. First its plan, on a coarse grid of
//! the land's height (`GRID`): from the spring always on to the lowest
//! neighbour, and out of a hollow over the lowest way to land lower than
//! it. Where a plan goes on from a point depends on the point alone, so
//! plans that meet run on together: the longest keeps the way on, the
//! others end where they join it, and it widens by what they bring.
//!
//! Then its course, once something near it is looked at: the way along the
//! plan that climbs least and keeps to the valleys, on a grid eight times
//! as fine (`FINE`), rounded off. The water's level follows the land all
//! along it, a little under the lowest of the middle and both sides, and
//! never rises: it cuts through a low rise, and stands as a lake, its
//! shore where the hollow's sides come up out of it, behind a high one.
//!
//! The land is cut down to a bed under the water, a plate-high shore
//! beside it, and eased up into the hills around (but not by the head,
//! which stays a steep cut); where the land is lower than the shore it's
//! built up to it. They go round towns and volcanoes, and there are none
//! right round the origin, where players start.
//!
//! Springs are a function of their cell, and a river of its spring and
//! those of the rivers it meets, so any section can work out which rivers
//! reach it; they're kept once worked out.

mod course;

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ops::Range;
use std::sync::Arc;

use brickstead_common::threads::OnceLock;
use glam::DVec2;

use brickstead_common::quick::Map;

pub use course::Sink;
use course::{Course, LAKE_RADIUS, LOOSE, STRAY, from_line};

use super::kept::{Kept, Latest};
use super::noise::{gradient2, hash2, mix, smoothstep};
use super::{COURSE, PLATE, SEA_LEVEL, STUD, biome, towns, volcano};

const SPRING_SALT: u64 = 0x51e7_0000_0000_0031;

/// The grid a river is planned on, in units.
const GRID: f64 = 320.0;
/// Springs: at most one in each cell this big, in units.
const CELL: f64 = 1600.0;
/// The share of cells that try for a spring.
const SPRINGS: f64 = 0.7;
/// A spring is at least this far above the sea, with the land rising
/// towards a neighbour. It wells up at the foot of the first steep
/// rise that way (`STEEP` within `STEEP_RUN`, a course of it over the
/// head), if one is near (`FOOT`), or else in a pond.
const SPRING_HEIGHT: f64 = (8 * COURSE) as f64;
const STEEP: f64 = (3 * COURSE) as f64;
const STEEP_RUN: f64 = (4 * STUD) as f64;
const FOOT: f64 = 400.0;
/// A spring pond's radius.
const POND: f64 = 40.0;
/// The most grid steps a river runs (longer ones aren't), the fewest it's
/// worth, and the fewest before it joins another.
const MAX_STEPS: usize = 48;
const MIN_STEPS: usize = 5;
const MIN_OWN: usize = 3;
/// The highest a hollow's rim is over its bottom for a river to get out of
/// it, and how many grid points are looked at for a way.
const ESCAPE: f64 = (14 * COURSE) as f64;
const ESCAPE_POINTS: usize = 80;
/// How far the head is cut into the hillside past the spring.
const NOTCH: f64 = (2 * STUD) as f64;

/// Half its width at the spring, the most, and how much river (it and
/// what has joined it, in units of length) makes it that wide.
const MIN_WIDTH: f64 = 9.0;
const MAX_WIDTH: f64 = 55.0;
const WIDENS: f64 = 16000.0;
/// How far up it its banks look, to hold in the water beside them.
const BANK_LOOK: f64 = 25.0;
/// No river's plan comes this near the origin.
const HOME: f64 = 900.0;
/// The index: regions, with the rivers that come near each, and tiles,
/// with the stretches of their region's that come near them. In units.
const REGION: f64 = 4096.0;
const TILE: f64 = 256.0;
/// The furthest a river, or a lake on it, reaches out from its middle.
const REACH: f64 = 3.0 * MAX_WIDTH + 60.0;
const LAKE_VALLEY: f64 = 60.0;
const LAKE_REACH: f64 = LAKE_RADIUS + LAKE_VALLEY;

/// A point in or by a river (or a lake on it).
#[derive(Clone, Copy, Debug)]
pub struct River {
    /// The water's level, in units (a multiple of a plate).
    pub level: i64,
    /// How far the point is from the river's middle, in units.
    pub off: f64,
    /// Half the river's width, in units: the water reaches this far.
    pub width: f64,
    /// Which way the water runs (unit length), and how fast in units a
    /// second.
    pub dir: DVec2,
    pub speed: f64,
    /// How near the spring the river rises from: 1 over it, 0 a little
    /// past its water.
    pub spring: f64,
    /// The highest the river stands right by the point, up it: by a fall,
    /// its banks hold the upper pool's water in, not the lower's.
    pub bank: i64,
    /// Whether the point's beside the stretch, not past an end of it.
    beside: bool,
    /// The level before it's rounded to plates, which the land around is
    /// eased down to.
    slope: f64,
    /// How far out from the middle the land is eased down to it.
    valley: f64,
}

impl River {
    /// Whether the point is under the river's water.
    pub fn wet(&self) -> bool {
        self.off < self.width
    }

    /// Whether water whose top is at `y` at the point is the river's: at
    /// its level, or coming down a fall.
    pub fn stands_at(&self, y: i64) -> bool {
        (self.level..=self.bank).contains(&y) && self.off < self.width + STUD as f64
    }

    /// The bed at a point under its water, given what the land would be.
    fn bed(&self, land: i64) -> i64 {
        let depth = (0.5 * self.width).clamp(8.0, 30.0);
        let t = self.off / self.width;
        land.min(self.level - (depth * (1.0 - t * t)).round() as i64 - PLATE)
    }

    /// The land at a dry point by it, eased up from the shore into the
    /// land around.
    fn eased(&self, land: i64) -> i64 {
        let shore = self.slope + PLATE as f64;
        if land as f64 <= shore {
            return land;
        }
        let ease = smoothstep(self.width, self.valley, self.off);
        (shore + (land as f64 - shore) * ease).round() as i64
    }

    /// How high its banks are built up at a dry point, to hold it in.
    fn banked(&self) -> Option<i64> {
        (self.bank > SEA_LEVEL && self.off < self.width + 2.0 * STUD as f64)
            .then_some(self.bank + PLATE)
    }
}

/// A river as planned on the coarse grid.
#[derive(Debug)]
struct Plan {
    cell: (i64, i64),
    nodes: Vec<(i64, i64)>,
    /// Where each node is in `nodes`.
    index: Map<(i64, i64), usize>,
    /// The nodes' corners.
    lo: (i64, i64),
    hi: (i64, i64),
    /// Whether it gets to the sea.
    sea: bool,
    /// The steepest way up from the spring.
    up: DVec2,
    /// The node it joins a longer river at, and that river.
    joins: OnceLock<Option<(usize, Arc<Plan>)>>,
    course: OnceLock<Course>,
}

/// A float to order by, for heaps.
#[derive(Clone, Copy, PartialEq)]
struct By(f64);
impl Eq for By {}
impl PartialOrd for By {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for By {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

/// A river near a tile: which stretches of its course (segments) and
/// lakes are.
struct Near {
    plan: Arc<Plan>,
    stretches: Vec<Range<usize>>,
    lakes: Vec<usize>,
}

static HEIGHTS: Kept<f64> = Kept::new(1 << 20);
static PLANS: Kept<Option<Arc<Plan>>> = Kept::new(1 << 18);
static REGIONS: Kept<Arc<Vec<Arc<Plan>>>> = Kept::new(1 << 14);
static TILES: Kept<Arc<Vec<Near>>> = Kept::new(1 << 18);

/// How much higher towns and volcanoes count as than the land there, so
/// rivers go round them.
const WALL: f64 = 1e5;

/// Whether there's a town or a volcano at `p`, or right by it.
fn walled(seed: u64, p: DVec2) -> bool {
    let (x, z) = (p.x as i64, p.y as i64);
    let r = MAX_WIDTH as i64 + 2 * STUD;
    towns::covers(seed, (x - r, x + r), (z - r, z + r))
        || volcano::covers(seed, (x - r, x + r), (z - r, z + r), 300)
}

/// The land's height at a grid point, for planning.
fn height(seed: u64, i: i64, j: i64) -> f64 {
    HEIGHTS.get((seed, i, j), || {
        let p = DVec2::new(i as f64, j as f64) * GRID;
        let wall = if walled(seed, p) { WALL } else { 0.0 };
        biome::land_height(seed, p.x, p.y) + wall
    })
}

const AROUND: [(i64, i64); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// Out of the hollow at `from`: the way with the lowest rim to a grid
/// point lower than it, if there's one near enough.
fn escape(seed: u64, from: (i64, i64)) -> Option<Vec<(i64, i64)>> {
    let bottom = height(seed, from.0, from.1);
    let mut came = Map::from_iter([(from, from)]);
    let mut next = BinaryHeap::from([Reverse((By(bottom), from))]);
    for _ in 0..ESCAPE_POINTS {
        let Reverse((By(h), at)) = next.pop()?;
        if h < bottom {
            let mut way = vec![at];
            while *way.last().unwrap() != from {
                way.push(came[way.last().unwrap()]);
            }
            way.pop();
            way.reverse();
            return Some(way);
        }
        if h > bottom + ESCAPE {
            return None;
        }
        for (di, dj) in AROUND {
            let n = (at.0 + di, at.1 + dj);
            came.entry(n).or_insert_with(|| {
                next.push(Reverse((By(height(seed, n.0, n.1)), n)));
                at
            });
        }
    }
    None
}

/// The river rising in cell (ci, cj), as planned, if one does.
fn plan(seed: u64, ci: i64, cj: i64) -> Option<Plan> {
    let h = hash2(mix(seed ^ SPRING_SALT), ci, cj);
    if (h & 0xffff) as f64 / 65536.0 >= SPRINGS {
        return None;
    }
    let jx = ((h >> 16) & 0xffff) as f64 / 65536.0;
    let jz = ((h >> 32) & 0xffff) as f64 / 65536.0;
    let at = DVec2::new((ci as f64 + jx) * CELL, (cj as f64 + jz) * CELL);
    let start = ((at.x / GRID).round() as i64, (at.y / GRID).round() as i64);
    // Where it's dry, fewer rivers.
    let wet = biome::climate(seed, at.x, at.y).1;
    if wet < -0.35 + 0.5 * ((h >> 48) & 0xff) as f64 / 256.0 - 0.25 {
        return None;
    }
    // None rise in cities, though they run through.
    let at = DVec2::new(start.0 as f64, start.1 as f64) * GRID;
    if super::city::urban(seed, at.x, at.y) > -0.02 {
        return None;
    }
    let h0 = height(seed, start.0, start.1);
    if !(SEA_LEVEL as f64 + SPRING_HEIGHT..WALL / 2.0).contains(&h0) {
        return None;
    }
    // The foot of a slope: the steepest way up is the wall the head is
    // cut into.
    let (up, rise) = AROUND
        .iter()
        .map(|&(di, dj)| {
            let d = DVec2::new(di as f64, dj as f64);
            let h = height(seed, start.0 + di, start.1 + dj);
            (d.normalize(), (h - h0) / d.length())
        })
        .filter(|&(_, rise)| rise < WALL / 4.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if rise <= 0.0 {
        return None;
    }
    // Downhill, grid point by grid point.
    let mut nodes = vec![start];
    let sea = loop {
        let (i, j) = *nodes.last().unwrap();
        let here = height(seed, i, j);
        if here < (SEA_LEVEL - COURSE) as f64 {
            break true;
        }
        let (h, n) = AROUND
            .iter()
            .map(|&(di, dj)| (i + di, j + dj))
            .map(|n| (height(seed, n.0, n.1), n))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let on = if h < here {
            vec![n]
        } else if here < SEA_LEVEL as f64 {
            break true;
        } else if let Some(way) = escape(seed, (i, j)) {
            way
        } else {
            break false;
        };
        for n in on {
            // Out of a hollow the way it came in: not in at all.
            if let Some(k) = nodes.iter().position(|&m| m == n) {
                nodes.truncate(k);
            }
            nodes.push(n);
        }
        if nodes.len() > MAX_STEPS {
            return None;
        }
    };
    let near_home = |&(i, j): &(i64, i64)| DVec2::new(i as f64, j as f64).length() * GRID < HOME;
    if nodes.len() < MIN_STEPS || nodes[0] != start || nodes.iter().any(near_home) {
        return None;
    }
    let (mut lo, mut hi) = (start, start);
    for n in &nodes {
        lo = (lo.0.min(n.0), lo.1.min(n.1));
        hi = (hi.0.max(n.0), hi.1.max(n.1));
    }
    Some(Plan {
        cell: (ci, cj),
        index: nodes.iter().enumerate().map(|(k, &n)| (n, k)).collect(),
        nodes,
        lo,
        hi,
        sea,
        up,
        joins: OnceLock::new(),
        course: OnceLock::new(),
    })
}

fn planned(seed: u64, ci: i64, cj: i64) -> Option<Arc<Plan>> {
    PLANS.get((seed, ci, cj), || plan(seed, ci, cj).map(Arc::new))
}

/// The plans of all rivers that may come between `lo` and `hi` (units).
fn plans_near(seed: u64, lo: DVec2, hi: DVec2) -> impl Iterator<Item = Arc<Plan>> {
    let far = (MAX_STEPS + 1) as f64 * GRID;
    let (c0, c1) = (((lo - far) / CELL).floor(), ((hi + far) / CELL).floor());
    (c0.y as i64..=c1.y as i64)
        .flat_map(move |cj| (c0.x as i64..=c1.x as i64).map(move |ci| (ci, cj)))
        .filter_map(move |(ci, cj)| planned(seed, ci, cj))
}

impl Plan {
    /// Those longer keep the way where rivers meet.
    fn rank(&self) -> (usize, (i64, i64)) {
        (self.nodes.len(), self.cell)
    }

    /// The other rivers that share a node with it.
    fn meets(&self, seed: u64) -> impl Iterator<Item = Arc<Plan>> {
        let at = |n: (i64, i64)| DVec2::new(n.0 as f64, n.1 as f64) * GRID;
        plans_near(seed, at(self.lo), at(self.hi)).filter(|o| {
            o.cell != self.cell
                && o.lo.0 <= self.hi.0
                && o.lo.1 <= self.hi.1
                && o.hi.0 >= self.lo.0
                && o.hi.1 >= self.lo.1
                && self.nodes.iter().any(|n| o.index.contains_key(n))
        })
    }

    /// The node it joins a longer river at, and which. (Which rivers there
    /// are depends only on longer ones, so this ends.)
    fn joins(&self, seed: u64) -> Option<&(usize, Arc<Plan>)> {
        self.joins
            .get_or_init(|| {
                self.meets(seed)
                    .filter(|o| o.rank() > self.rank() && o.is_river(seed))
                    .map(|o| {
                        let k = self.nodes.iter().position(|n| o.index.contains_key(n));
                        (k.expect("they meet"), o)
                    })
                    // Of those that share the node, the one that keeps it.
                    .min_by_key(|(k, o)| (*k, Reverse(o.rank())))
            })
            .as_ref()
    }

    /// Whether it's long enough before it joins another to be one.
    fn is_river(&self, seed: u64) -> bool {
        self.joins(seed).is_none_or(|j| j.0 >= MIN_OWN)
    }

    /// The nodes that are its own (and the one it joins another at).
    fn own(&self, seed: u64) -> &[(i64, i64)] {
        let end = self.joins(seed).map_or(self.nodes.len(), |j| j.0 + 1);
        &self.nodes[..end]
    }

    /// The corners of all it may reach.
    fn bounds(&self) -> (DVec2, DVec2) {
        let reach = FOOT + NOTCH + STRAY + REACH.max(LAKE_REACH);
        (
            DVec2::new(self.lo.0 as f64, self.lo.1 as f64) * GRID - reach,
            DVec2::new(self.hi.0 as f64, self.hi.1 as f64) * GRID + reach,
        )
    }

    /// Whether its course may come near enough the box from `lo` to `hi` to
    /// matter there: a quick look, as courses take long to work out.
    fn may_reach(&self, seed: u64, lo: DVec2, hi: DVec2) -> bool {
        let line: Vec<DVec2> = (self.own(seed).iter())
            .map(|&(i, j)| DVec2::new(i as f64, j as f64) * GRID)
            .collect();
        let mid = (lo + hi) / 2.0;
        let reach = lo.distance(hi) / 2.0 + STRAY + REACH.max(LAKE_REACH) + LOOSE;
        // The head may be further up the slope, and the end is wherever
        // the river it joins really runs.
        line[0].distance(mid) < reach + FOOT + NOTCH
            || line[line.len() - 1].distance(mid) < reach + STRAY + LOOSE
            || from_line(&line, mid).0 < reach
    }

    fn course(&self, seed: u64) -> &Course {
        self.course.get_or_init(|| Course::new(seed, self))
    }
}

/// The rivers that may come near region (ri, rj).
fn near_region(seed: u64, ri: i64, rj: i64) -> Arc<Vec<Arc<Plan>>> {
    REGIONS.get((seed, ri, rj), || {
        let lo = DVec2::new(ri as f64, rj as f64) * REGION;
        let hi = lo + REGION;
        let reach = FOOT + NOTCH + STRAY + REACH.max(LAKE_REACH);
        Arc::new(
            plans_near(seed, lo - reach, hi + reach)
                .filter(|c| {
                    let (a, b) = c.bounds();
                    a.cmple(hi).all() && b.cmpge(lo).all()
                })
                .filter(|c| c.is_river(seed))
                .collect(),
        )
    })
}

/// The rivers near tile (ti, tj), and what of them is.
fn near_tile(seed: u64, ti: i64, tj: i64) -> Arc<Vec<Near>> {
    TILES.get_near(&LAST, (seed, ti, tj), || {
        let lo = DVec2::new(ti as f64, tj as f64) * TILE;
        let hi = lo + TILE;
        let region = ((lo + hi) / 2.0 / REGION).floor();
        let region = near_region(seed, region.x as i64, region.y as i64);
        let near = |plan: &Arc<Plan>| {
            let (a, b) = plan.bounds();
            if a.cmpgt(hi).any() || b.cmplt(lo).any() || !plan.may_reach(seed, lo, hi) {
                return None;
            }
            let c = plan.course(seed);
            let mut stretches: Vec<Range<usize>> = Vec::new();
            for (k, w) in c.pts.windows(2).enumerate() {
                let (a, b) = (w[0].min(w[1]) - REACH, w[0].max(w[1]) + REACH);
                if a.cmpgt(hi).any() || b.cmplt(lo).any() {
                    continue;
                }
                match stretches.last_mut() {
                    Some(r) if r.end == k => r.end = k + 1,
                    _ => stretches.push(k..k + 1),
                }
            }
            let lakes: Vec<usize> = (0..c.lakes.len())
                .filter(|&k| {
                    let at = c.lakes[k].centre;
                    at.distance(at.clamp(lo, hi)) < LAKE_REACH
                })
                .collect();
            stretches.shrink_to_fit();
            (!stretches.is_empty() || !lakes.is_empty()).then(|| Near {
                plan: plan.clone(),
                stretches,
                lakes,
            })
        };
        let mut all: Vec<Near> = region.iter().filter_map(near).collect();
        // (A hundred thousand of these are kept, most of them with nothing.)
        if all.is_empty() {
            return NONE.get_or_init(Default::default).clone();
        }
        all.shrink_to_fit();
        Arc::new(all)
    })
}

/// What's near most tiles.
static NONE: OnceLock<Arc<Vec<Near>>> = OnceLock::new();

thread_local! {
    static LAST: Latest<Arc<Vec<Near>>> = const { Latest::new() };
}

/// The rivers near the tile (x, z) is in.
fn tile_at(seed: u64, x: f64, z: f64) -> Arc<Vec<Near>> {
    near_tile(seed, (x / TILE).floor() as i64, (z / TILE).floor() as i64)
}

/// The sinkhole at `p`, if there's one, of the rivers near.
fn sink_at(seed: u64, near: &[Near], p: DVec2) -> Option<Sink> {
    let mut sinks = near.iter().filter_map(|n| n.plan.course(seed).sink);
    sinks.find(|s| s.holds(p))
}

/// The sinkholes with their middle in a box.
pub fn sinks(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Sink> {
    let lo = DVec2::new(x.0 as f64, z.0 as f64);
    let hi = DVec2::new(x.1 as f64, z.1 as f64);
    let (r0, r1) = ((lo / REGION).floor(), (hi / REGION).floor());
    let mut out: Vec<Sink> = Vec::new();
    for rj in r0.y as i64..=r1.y as i64 {
        for ri in r0.x as i64..=r1.x as i64 {
            for plan in near_region(seed, ri, rj).iter() {
                // (Only courses that may end here are worked out.)
                let end = plan.nodes[plan.nodes.len() - 1];
                let end = DVec2::new(end.0 as f64, end.1 as f64) * GRID;
                let far = end.distance(end.clamp(lo, hi)) > GRID;
                if plan.sea || far || plan.joins(seed).is_some() {
                    continue;
                }
                let sink = plan.course(seed).sink;
                out.extend(sink.filter(|s| {
                    let new = out.iter().all(|o| o.at != s.at);
                    new && s.at.cmpge(lo).all() && s.at.cmplt(hi).all()
                }));
            }
        }
    }
    out
}

/// Every river (and lake) of those near whose valley `p` is in: each river where it's
/// nearest. Returns how high banks there are built up, for any stretch the
/// point's beside: round a tight bend, the nearest may be the lower.
fn each(seed: u64, near: &[Near], p: DVec2, mut f: impl FnMut(River)) -> Option<i64> {
    let mut bank = None;
    for n in near.iter() {
        let c = n.plan.course(seed);
        let edge = |r: &River| r.off - r.width;
        let nearest = n
            .stretches
            .iter()
            .flat_map(|r| r.clone())
            .filter_map(|k| c.by(k, p))
            .inspect(|r| {
                if r.beside {
                    bank = bank.max(r.banked());
                }
            })
            .min_by(|a, b| edge(a).total_cmp(&edge(b)));
        nearest.into_iter().for_each(&mut f);
        for &l in &n.lakes {
            let r = c.lakes[l].at(p);
            if r.off < r.valley {
                bank = bank.max(r.banked());
                f(r);
            }
        }
    }
    bank
}

/// Whether `a` is more the river at a point than `b`: water before land,
/// the lower water, then the nearer.
fn before(a: &River, b: &River) -> bool {
    match (a.wet(), b.wet()) {
        (true, true) if a.level != b.level => a.level < b.level,
        (true, false) => true,
        (false, true) => false,
        _ => a.off - a.width < b.off - b.width,
    }
}

/// The river at (x, z), if it's in one or in its valley.
pub fn at(seed: u64, x: f64, z: f64) -> Option<River> {
    let p = DVec2::new(x, z);
    let near = tile_at(seed, x, z);
    if let Some(s) = sink_at(seed, &near, p) {
        return Some(s.river(p));
    }
    let mut best: Option<River> = None;
    each(seed, &near, p, |r| {
        if best.as_ref().is_none_or(|b| before(&r, b)) {
            best = Some(r);
        }
    });
    best
}

/// The land at (x, z) as rivers leave it, given what it would be without
/// them, and the level of the river's water there if it's in one. `None`
/// where there's no river near.
pub fn shape(seed: u64, x: f64, z: f64, land: i64) -> Option<(i64, Option<i64>)> {
    let p = DVec2::new(x, z);
    let near = tile_at(seed, x, z);
    if near.is_empty() {
        return None;
    }
    if let Some(s) = sink_at(seed, &near, p) {
        return Some((s.bed(), Some(s.pool)));
    }
    let mut any = false;
    let mut water: Option<i64> = None;
    let (mut bed, mut dry, mut bank) = (land, land, i64::MIN);
    let beside = each(seed, &near, p, |r| {
        any = true;
        if r.wet() {
            water = Some(water.map_or(r.level, |w| w.min(r.level)));
            bed = bed.min(r.bed(land));
        } else {
            dry = dry.min(r.eased(land));
            bank = bank.max(r.banked().unwrap_or(i64::MIN));
        }
    });
    any.then_some(match water {
        Some(level) => (bed, Some(level)),
        None => (dry.max(bank).max(beside.unwrap_or(i64::MIN)), None),
    })
}

#[cfg(test)]
mod tests;
