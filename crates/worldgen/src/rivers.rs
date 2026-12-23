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

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ops::Range;
use std::sync::Arc;

use glam::DVec2;
use superbrick_common::threads::OnceLock;

use superbrick_common::quick::Map;

use super::kept::{Kept, Latest};
use super::noise::{gradient2, hash2, mix, smoothstep};
use super::{COURSE, PLATE, SEA_LEVEL, STUD, biome, towns, volcano};

const SPRING_SALT: u64 = 0x51e7_0000_0000_0031;
const MEANDER_SALT: u64 = 0x51e7_0000_0000_0032;
const LAKE_SALT: u64 = 0x51e7_0000_0000_0033;
const SINK_SALT: u64 = 0x51e7_0000_0000_0034;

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

/// The grid the course is found on, and how far it strays from the plan
/// (less than half of `GRID`, so rivers side by side stay apart).
const FINE: f64 = 40.0;
const STRAY: f64 = 150.0;
/// How much further it may get in being rounded off, at most.
const LOOSE: f64 = 80.0;
/// Over how far it wanders where the land doesn't lead it.
const MEANDER_SCALE: f64 = 260.0;

/// The level is worked out this often along the course, this far under
/// the land.
const DS: f64 = 5.0;
const SUNK: f64 = COURSE as f64;
/// The highest rise a river cuts through; behind a higher one it stands
/// as a lake, at most this deep and this far across from its middle.
const CUT: f64 = (3 * COURSE) as f64;
const LAKE_DEPTH: f64 = (7 * COURSE) as f64;
const LAKE_RADIUS: f64 = 320.0;
/// A lake with no hollow to fill is dug out this wide.
const LAKE_LEAST: f64 = 70.0;
/// A sinkhole's drop to its pool, at least and at most; and how high its
/// bed is over the sea, at least (lower would count as sea).
const DROP: (f64, f64) = (230.0, 340.0);
const SINK_BED: i64 = 40;
/// How deep its pool is.
const SINK_DEPTH: i64 = 4 * COURSE;
/// The directions its shore is looked for in.
const RAYS: usize = 64;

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

/// A river's course: points along its middle from the head (cut into the
/// hillside) down, with how far along each is, half the width and how
/// fast it runs there; the water's level every `DS` along it; and the
/// lakes on it (the pond it flows out of, where there's no slope to rise
/// at, first).
#[derive(Debug)]
struct Course {
    pts: Vec<DVec2>,
    s: Vec<f64>,
    width: Vec<f64>,
    speed: Vec<f64>,
    level: Vec<i64>,
    /// The level before it's rounded to plates.
    slope: Vec<f64>,
    /// How far along the spring is (the head's past it, up the slope),
    /// and where.
    spring: f64,
    spring_at: DVec2,
    pond: bool,
    lakes: Vec<Lake>,
    /// The sinkhole it ends in, if it does.
    sink: Option<Sink>,
}

/// A sinkhole a river pours into: a sheer pit, with a pool at the bottom
/// that runs on under the rock around it (`underground.rs` makes that).
#[derive(Clone, Copy, Debug)]
pub struct Sink {
    pub at: DVec2,
    /// How far out its walls are, give or take a fifth.
    pub radius: f64,
    /// The level of its pool, and of the river at the top.
    pub pool: i64,
    pub lip: i64,
    seed: u64,
}

impl Sink {
    /// How far its wall is from the middle, towards `p`.
    fn wall(&self, p: DVec2) -> f64 {
        let q = self.at / 60.0 + (p - self.at).normalize_or(DVec2::X) * 1.5;
        self.radius * (1.0 + 0.3 * gradient2(self.seed, q.x, q.y)).clamp(0.8, 1.2)
    }

    /// The bottom of its pool.
    pub fn bed(&self) -> i64 {
        self.pool - SINK_DEPTH
    }

    fn holds(&self, p: DVec2) -> bool {
        p.distance(self.at) < self.wall(p)
    }

    /// The pool, at `p` in it.
    fn river(&self, p: DVec2) -> River {
        River {
            level: self.pool,
            off: p.distance(self.at),
            width: self.wall(p),
            dir: DVec2::X,
            speed: 0.0,
            spring: 0.0,
            bank: self.lip,
            beside: true,
            slope: self.pool as f64,
            valley: self.radius,
        }
    }
}

#[derive(Clone, Debug)]
struct Lake {
    centre: DVec2,
    level: i64,
    /// How far its shore is in each of `RAYS` directions.
    shore: Vec<f64>,
    /// Which way what's in it drifts.
    dir: DVec2,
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

/// How far `p` is from the line through `pts`, and how far along it (in
/// points) the nearest place is.
fn from_line(pts: &[DVec2], p: DVec2) -> (f64, f64) {
    pts.windows(2)
        .enumerate()
        .map(|(k, w)| {
            let d = w[1] - w[0];
            let t = ((p - w[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
            (p.distance(w[0] + d * t), k as f64 + t)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((f64::MAX, 0.0))
}

/// The way from the first to the last of `line`, keeping near it, that
/// climbs least over the lowest it has been, keeps to valleys, and
/// wanders where the land doesn't lead.
fn route(seed: u64, line: &[DVec2]) -> Vec<DVec2> {
    type P = (i64, i64);
    let at = |(i, j): P| DVec2::new(i as f64, j as f64) * FINE;
    let on = |p: DVec2| ((p.x / FINE).round() as i64, (p.y / FINE).round() as i64);
    let (from, to) = (on(line[0]), on(*line.last().unwrap()));
    let mut lands: Map<P, f64> = Map::default();
    let mut land = |n: P| {
        *lands.entry(n).or_insert_with(|| {
            let p = at(n);
            biome::land_height(seed, p.x, p.y)
        })
    };
    // Per point: what crossing it costs a unit (`None`: too far out).
    let mut costs: Map<P, Option<f64>> = Map::default();
    // The least it has cost to get to each, and from where.
    let mut best: Map<P, (f64, P)> = Map::from_iter([(from, (0.0, from))]);
    let mut next = BinaryHeap::from([Reverse((By(0.0), from, By(land(from))))]);
    while let Some(Reverse((By(cost), n, By(low)))) = next.pop() {
        if n == to {
            break;
        }
        if cost > best[&n].0 {
            continue;
        }
        for (di, dj) in AROUND {
            let m = (n.0 + di, n.1 + dj);
            let each = *costs.entry(m).or_insert_with(|| {
                let p = at(m);
                if m != to && from_line(line, p).0 > STRAY {
                    return None;
                }
                if walled(seed, p) {
                    return Some(200.0);
                }
                let sides = [(2, 0), (-2, 0), (0, 2), (0, -2)];
                let around: f64 = sides.iter().map(|s| land((m.0 + s.0, m.1 + s.1))).sum();
                let ridge = land(m) - around / 4.0;
                let q = p / MEANDER_SCALE;
                let wander = gradient2(mix(seed ^ MEANDER_SALT), q.x, q.y);
                Some((1.5 + 2.0 * wander + (ridge / 8.0).clamp(-0.6, 3.0)).max(0.3))
            });
            let Some(each) = each else { continue };
            let h = land(m);
            let length = if di != 0 && dj != 0 {
                std::f64::consts::SQRT_2
            } else {
                1.0
            };
            let cost = cost + length * (each + (h - low).max(0.0) / 6.0);
            if best.get(&m).is_none_or(|b| cost < b.0) {
                best.insert(m, (cost, n));
                next.push(Reverse((By(cost), m, By(low.min(h)))));
            }
        }
    }
    let mut way = vec![*line.last().unwrap()];
    let mut n = to;
    while n != from && best.contains_key(&n) {
        n = best[&n].1;
        way.push(at(n));
    }
    way.pop();
    way.push(line[0]);
    way.reverse();
    way
}

/// Rounded off: each point the middle of those around it (keeping the
/// ends), every other one, and its corners cut.
fn rounded(way: Vec<DVec2>) -> Vec<DVec2> {
    let n = way.len();
    let smooth: Vec<DVec2> = (0..n)
        .map(|k| {
            let r = k.min(n - 1 - k).min(2);
            way[k - r..=k + r].iter().sum::<DVec2>() / (2 * r + 1) as f64
        })
        .collect();
    let mut pts: Vec<DVec2> = smooth.iter().copied().step_by(2).collect();
    if n.is_multiple_of(2) {
        pts.push(smooth[n - 1]);
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        out.push(w[0].lerp(w[1], 0.25));
        out.push(w[0].lerp(w[1], 0.75));
    }
    out.push(*pts.last().unwrap());
    out.dedup_by(|a, b| a.distance(*b) < 1.0);
    out
}

/// How far along each point is.
fn lengths(pts: &[DVec2]) -> Vec<f64> {
    let mut s = vec![0.0; pts.len()];
    for k in 1..pts.len() {
        s[k] = s[k - 1] + pts[k].distance(pts[k - 1]);
    }
    s
}

/// The plate at or under `h`, no lower than the sea.
fn plate(h: f64) -> i64 {
    ((h / PLATE as f64).floor() as i64 * PLATE).max(SEA_LEVEL)
}

impl Lake {
    /// Which of the directions `d` is in, and how far to the next (going
    /// round by a square's corners, not by angle: sines aren't the same
    /// everywhere).
    fn ray(d: DVec2) -> f64 {
        let sum = d.x.abs() + d.y.abs();
        if sum < 1e-9 {
            return 0.0;
        }
        let (x, y) = (d.x / sum, d.y / sum);
        let round = if y >= 0.0 { 1.0 - x } else { 3.0 + x };
        round / 4.0 * RAYS as f64
    }

    fn towards(k: usize) -> DVec2 {
        let round = k as f64 / RAYS as f64 * 4.0;
        let d = if round < 2.0 {
            DVec2::new(1.0 - round, 1.0 - (1.0 - round).abs())
        } else {
            DVec2::new(round - 3.0, (round - 3.0).abs() - 1.0)
        };
        d.normalize()
    }

    /// A round one.
    fn round(centre: DVec2, level: i64, radius: f64) -> Self {
        Self {
            centre,
            level,
            shore: vec![radius; RAYS],
            dir: DVec2::X,
        }
    }

    /// The lake filling the hollow at `centre`, as high as its sides hold
    /// it, from `low` up to `high`.
    fn fill(seed: u64, centre: DVec2, low: i64, high: i64) -> Self {
        // The highest land up to each step out, each way.
        const OUT: usize = (LAKE_RADIUS / STUD as f64) as usize;
        let rays: Vec<Vec<f64>> = (0..RAYS)
            .map(|k| {
                let d = Self::towards(k);
                let mut most = f64::MIN;
                (0..OUT)
                    .map(|r| {
                        let p = centre + d * (r as f64 * STUD as f64);
                        most = most.max(biome::land_height(seed, p.x, p.y));
                        most
                    })
                    .collect()
            })
            .collect();
        let sides = rays.iter().map(|r| r[OUT - 1]).fold(f64::MAX, f64::min);
        let level = high.min(plate(sides - PLATE as f64)).max(low);
        let mut shore: Vec<f64> = rays
            .iter()
            .enumerate()
            .map(|(k, r)| {
                // Where it's dug, not quite round.
                let q = (centre + Self::towards(k) * LAKE_LEAST) / 90.0;
                let least = LAKE_LEAST * (1.0 + 0.6 * gradient2(mix(seed ^ LAKE_SALT), q.x, q.y));
                let out = r.partition_point(|&h| h < level as f64);
                let out = out as f64 * STUD as f64;
                // Open that way: only as far as it's dug.
                if out >= LAKE_RADIUS {
                    least
                } else {
                    out.max(least)
                }
            })
            .collect();
        // No sudden turns, which its banks couldn't follow.
        for k in (0..2 * RAYS).chain((0..2 * RAYS).rev()) {
            let (a, b) = (k % RAYS, (k + 1) % RAYS);
            shore[a] = shore[a].min(shore[b] * 1.1);
            shore[b] = shore[b].min(shore[a] * 1.1);
        }
        Self {
            centre,
            level,
            shore,
            dir: DVec2::X,
        }
    }

    fn at(&self, p: DVec2) -> River {
        let d = p - self.centre;
        let ray = Self::ray(d);
        let (k, t) = (ray.floor() as usize, ray.fract());
        let (a, b) = (self.shore[k % RAYS], self.shore[(k + 1) % RAYS]);
        let width = a + (b - a) * t;
        River {
            level: self.level,
            off: d.length(),
            width,
            dir: self.dir,
            speed: 0.0,
            spring: 0.0,
            bank: self.level,
            beside: true,
            slope: self.level as f64,
            valley: width + LAKE_VALLEY,
        }
    }
}

impl Course {
    fn new(seed: u64, plan: &Plan) -> Self {
        let own = plan.own(seed);
        let mut line: Vec<DVec2> = own
            .iter()
            .map(|&(i, j)| DVec2::new(i as f64, j as f64) * GRID)
            .collect();
        // How much river there is at each node: it, and what has joined.
        let mut flow: Vec<f64> = (0..own.len()).map(|k| k as f64 * GRID).collect();
        for o in plan.meets(seed) {
            if o.rank() > plan.rank() || !o.is_river(seed) {
                continue;
            }
            if let Some(k) = own.iter().position(|n| o.index.contains_key(n)) {
                let brings = (o.own(seed).len() - 1) as f64 * GRID;
                flow[k..].iter_mut().for_each(|f| *f += brings);
            }
        }
        // It starts at the foot of a steep rise up from the spring, or
        // in a pond where there's none.
        let start = line[0];
        let natural = |t: f64| {
            let q = start + plan.up * t;
            biome::land_height(seed, q.x, q.y)
        };
        let foot = (0..=(FOOT / STUD as f64) as i64)
            .map(|k| k as f64 * STUD as f64)
            .find(|&t| {
                let h = natural(t);
                natural(t + STEEP_RUN) - h >= STEEP && natural(t + NOTCH) - h >= COURSE as f64
            });
        let pond = foot.is_none();
        let spring_at = start + plan.up * foot.unwrap_or(0.0);
        if foot.is_some_and(|t| t > 0.0) {
            line.insert(0, spring_at);
            flow.insert(0, 0.0);
        }
        // Into the river it joins, where that really runs.
        let into = plan.joins(seed).map(|(_, o)| o.course(seed));
        if let Some(o) = into {
            let end = *line.last().unwrap();
            let k = from_line(&o.pts, end).1;
            line.push(o.along(k));
            flow.push(*flow.last().unwrap());
        }
        let width = |f: f64| MIN_WIDTH + (MAX_WIDTH - MIN_WIDTH) * (f / WIDENS).min(1.0).sqrt();
        let mut pts = rounded(route(seed, &line));
        // It ends where it first comes up to that river, at a level.
        let mut end_level = SEA_LEVEL;
        let mut mouth = 0.0;
        if let Some(o) = into {
            let meets = |p: DVec2| {
                let (off, k) = from_line(&o.pts, p);
                (off < o.width[k as usize] + 20.0).then_some(k)
            };
            let first = (1..pts.len()).find_map(|n| Some((n, meets(pts[n])?)));
            let (n, k) =
                first.unwrap_or((pts.len() - 1, from_line(&o.pts, line[line.len() - 1]).1));
            pts.truncate(n + 1);
            // On to its middle, a little down it.
            let k = (k + 0.5).min((o.pts.len() - 1) as f64);
            pts.push(o.along(k));
            let m = (k as usize).min(o.s.len() - 2);
            let s = o.s[m] + (o.s[m + 1] - o.s[m]) * (k - m as f64);
            end_level = o.level_at(s);
            mouth = o.width[m] + 25.0;
        }
        // The head, cut into the slope.
        if !pond {
            pts.insert(0, spring_at + plan.up * NOTCH);
        }
        let s = lengths(&pts);
        let end = *s.last().unwrap();
        let spring = if pond { 0.0 } else { NOTCH };
        let width: Vec<f64> = pts
            .iter()
            .map(|&p| {
                let along = from_line(&line, p).1;
                let k = (along as usize).min(flow.len() - 2);
                width(flow[k] + (flow[k + 1] - flow[k]) * (along - k as f64))
            })
            .collect();
        let mut c = Course {
            pts,
            s,
            width,
            speed: Vec::new(),
            level: Vec::new(),
            slope: Vec::new(),
            spring,
            spring_at,
            pond,
            lakes: Vec::new(),
            sink: None,
        };
        let mut ground = c.land_along(seed, end);
        let steps = ground.len();
        if into.is_some() {
            // Down to the river it joins just before it.
            let from = (((end - mouth) / DS).max(0.0) as usize).min(steps - 1);
            ground[from..].fill(end_level as f64);
        }
        if pond {
            // The pond it flows out of is level with where it does.
            let out = (((POND + STUD as f64) / DS) as usize).min(steps);
            let low = ground[..out].iter().copied().fold(f64::MAX, f64::min);
            ground[..out].fill(low);
        }
        c.fill_lakes(seed, &mut ground, end_level);
        // The level: never rising.
        let mut lowest = f64::MAX;
        c.slope = ground
            .iter()
            .map(|&h| {
                lowest = lowest.min(h).max(end_level as f64);
                lowest
            })
            .collect();
        c.level = c.slope.iter().map(|&h| plate(h)).collect();
        if !plan.sea && into.is_none() {
            c.come_to_an_end(seed, plan.cell, end);
        }
        if pond {
            let mut pond = Lake::round(c.pts[0], c.level[0], POND);
            pond.dir = (c.pts[1] - c.pts[0]).normalize_or(DVec2::X);
            c.lakes.insert(0, pond);
        }
        c.speed = c.speeds(end);
        c
    }

    /// The land all along it: the lowest of its middle and sides.
    fn land_along(&self, seed: u64, end: f64) -> Vec<f64> {
        let steps = (end / DS).ceil() as usize + 1;
        let mut seg = 0;
        (0..steps)
            .map(|n| {
                let at = (n as f64 * DS).clamp(self.spring, end);
                while seg + 2 < self.s.len() && self.s[seg + 1] < at {
                    seg += 1;
                }
                let d = self.pts[seg + 1] - self.pts[seg];
                let t = (at - self.s[seg]) / d.length();
                let p = self.pts[seg] + d * t;
                let side = d.perp() / d.length() * (self.width[seg] + STUD as f64);
                [p, p - side, p + side]
                    .map(|q| biome::land_height(seed, q.x, q.y))
                    .into_iter()
                    .fold(f64::MAX, f64::min)
                    - SUNK
            })
            .collect()
    }

    /// Lakes: wherever the land after a hollow is too high to cut through.
    /// `ground` is up to their levels then.
    fn fill_lakes(&mut self, seed: u64, ground: &mut [f64], end_level: i64) {
        let steps = ground.len();
        let mut k = 0;
        while k < steps {
            // The lowest so far, and the highest until it's lower again.
            let low = ground[k];
            let rest = ground[k + 1..].iter().position(|&h| h < low);
            let until = rest.map_or(steps, |r| k + 1 + r);
            let rim = ground[k..until].iter().copied().fold(low, f64::max);
            if rest.is_none() || low <= end_level as f64 || rim - low <= CUT {
                k = until;
                continue;
            }
            let before = ground[..k].iter().copied().fold(f64::MAX, f64::min);
            let high = before.min(rim).min(low + LAKE_DEPTH);
            let at = self.place(k as f64 * DS);
            let mut lake = Lake::fill(seed, at, plate(low), plate(high));
            lake.dir = (self.place(k as f64 * DS + 20.0) - at).normalize_or(DVec2::X);
            // Up to its level from where the land's first under it, until
            // the land's under it past the rim.
            let level = lake.level as f64;
            let top = k + ground[k..until].iter().position(|&h| h >= rim).unwrap_or(0);
            let past = ground[top..].iter().position(|&h| h < level);
            let past = past.map_or(steps, |r| top + r);
            // And at least until it's out of the lake.
            let inside = |n: &usize| {
                let r = lake.at(self.place(*n as f64 * DS));
                r.off < r.width + STUD as f64
            };
            let past = past.max((k..steps).find(|n| !inside(n)).unwrap_or(steps));
            let from = ground[..k].iter().position(|&h| h < level).unwrap_or(k);
            for h in &mut ground[from..past] {
                *h = h.max(level);
            }
            self.lakes.push(lake);
            k = past;
        }
    }

    /// The end of one that comes to neither the sea nor another river: down a
    /// sinkhole, or in a lake.
    fn come_to_an_end(&mut self, seed: u64, cell: (i64, i64), end: f64) {
        let low = *self.level.last().unwrap();
        let h = hash2(mix(seed ^ SINK_SALT), cell.0, cell.1);
        let drop = DROP.0 + (DROP.1 - DROP.0) * (h >> 8 & 0xff) as f64 / 255.0;
        let sink = Sink {
            at: *self.pts.last().unwrap(),
            radius: self.width.last().unwrap() + 45.0 + (h >> 16 & 31) as f64,
            pool: plate(low as f64 - drop),
            lip: low,
            seed: h,
        };
        if !h.is_multiple_of(3) && low as f64 - drop > (SEA_LEVEL + SINK_BED + SINK_DEPTH) as f64 {
            self.sink = Some(sink);
        }
        if self.sink.is_none() {
            let low = *self.level.last().unwrap();
            let before = self.level_at(end - 2.0 * LAKE_RADIUS);
            let at = *self.pts.last().unwrap();
            let high = before.min(low + LAKE_DEPTH as i64);
            let mut lake = Lake::fill(seed, at, low, high);
            lake.dir = (at - self.pts[self.pts.len() - 2]).normalize_or(DVec2::X);
            for l in &mut self.level {
                *l = (*l).max(lake.level);
            }
            for l in &mut self.slope {
                *l = l.max(lake.level as f64);
            }
            self.lakes.push(lake);
        }
    }

    /// How fast it runs at each of its points.
    fn speeds(&self, end: f64) -> Vec<f64> {
        // Faster where it falls, slow as it wells up and as it comes into
        // a lake.
        self.s
            .iter()
            .zip(&self.pts)
            .map(|(&s, &p)| {
                let grade = (self.level_at(s - 100.0) - self.level_at(s + 100.0)) as f64 / 200.0;
                let base = (30.0 + 450.0 * grade).min(120.0);
                let still = self.lakes[self.pond as usize..].iter().map(|l| {
                    let r = l.at(p);
                    0.15 + 0.85 * smoothstep(-40.0, 60.0, r.off - r.width)
                });
                let still = still.fold(1.0, f64::min);
                // Racing to the edge of a sinkhole.
                let base = if self.sink.is_some() {
                    base.max(110.0 * smoothstep(end - 400.0, end - 100.0, s))
                } else {
                    base
                };
                base * smoothstep(self.spring, self.spring + 120.0, s) * still
            })
            .collect()
    }

    /// The point `k` points along.
    fn along(&self, k: f64) -> DVec2 {
        let i = (k as usize).min(self.pts.len() - 2);
        self.pts[i].lerp(self.pts[i + 1], k - i as f64)
    }

    /// The point `s` units along.
    fn place(&self, s: f64) -> DVec2 {
        let i = self.s.partition_point(|&v| v <= s);
        let i = i.clamp(1, self.s.len() - 1);
        let t = (s - self.s[i - 1]) / (self.s[i] - self.s[i - 1]);
        self.pts[i - 1].lerp(self.pts[i], t.clamp(0.0, 1.0))
    }

    /// The water's level `s` units along.
    fn level_at(&self, s: f64) -> i64 {
        self.level[((s / DS).max(0.0) as usize).min(self.level.len() - 1)]
    }

    /// Where `p` is by segment `k` of the course, if it's in its valley.
    fn by(&self, k: usize, p: DVec2) -> Option<River> {
        let (a, b) = (self.pts[k], self.pts[k + 1]);
        let d = b - a;
        let len2 = d.length_squared();
        if len2 < 1e-9 {
            return None;
        }
        let t = (p - a).dot(d) / len2;
        // Nothing past the head: it ends against the hillside.
        if k == 0 && t < 0.0 && !self.pond {
            return None;
        }
        let beside = (0.0..=1.0).contains(&t);
        let t = t.clamp(0.0, 1.0);
        let off = p.distance(a + d * t);
        let width = self.width[k] + (self.width[k + 1] - self.width[k]) * t;
        let s = self.s[k] + t * len2.sqrt();
        // A steep cut by the head, the valley opening out below it.
        let full = 3.0 * width + 60.0;
        let least = width + STUD as f64;
        let opened = if self.pond {
            1.0
        } else {
            smoothstep(self.spring, self.spring + 400.0, s)
        };
        let valley = least + (full - least) * opened;
        // (The banks reach further than a steep cut.)
        (off < valley.max(width + 2.0 * STUD as f64)).then(|| River {
            level: self.level_at(s),
            off,
            width,
            dir: d / len2.sqrt(),
            speed: self.speed[k] + (self.speed[k + 1] - self.speed[k]) * t,
            spring: 1.0 - smoothstep(0.3 * width, width + 30.0, p.distance(self.spring_at)),
            bank: self.level_at(s - BANK_LOOK),
            beside,
            slope: {
                let n = (s / DS).min((self.slope.len() - 1) as f64);
                let (i, t) = (n as usize, n.fract());
                let next = self.slope[(i + 1).min(self.slope.len() - 1)];
                self.slope[i] + (next - self.slope[i]) * t
            },
            valley,
        })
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
            (!stretches.is_empty() || !lakes.is_empty()).then(|| Near {
                plan: plan.clone(),
                stretches,
                lakes,
            })
        };
        Arc::new(region.iter().filter_map(near).collect())
    })
}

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
mod tests {
    use super::*;

    #[test]
    fn rivers_run_in_channels_with_banks() {
        // Find stretches of river in a patch of land and check its shape.
        let seed = 1;
        let mut wet = 0;
        let mut checked = 0;
        for j in 0..200 {
            for i in 0..200 {
                let (x, z) = (i as f64 * 37.0, j as f64 * 41.0 - 3000.0);
                let Some(r) = at(seed, x, z) else { continue };
                assert_eq!(r.level.rem_euclid(PLATE), 0);
                assert!(r.level >= SEA_LEVEL && r.bank >= r.level);
                assert!((r.dir.length() - 1.0).abs() < 1e-6);
                assert!((0.0..=120.0).contains(&r.speed) && (0.0..=1.0).contains(&r.spring));
                let shaped = |land| shape(seed, x, z, land).expect("a river");
                if r.wet() {
                    wet += 1;
                    let (bed, level) = shaped(r.level + 100);
                    assert!(bed < r.level, "bed under the water");
                    assert_eq!(level, Some(r.level));
                } else if r.level > SEA_LEVEL && r.off < r.width + 15.0 {
                    assert!(shaped(r.level - 50).0 > r.level, "banks hold it");
                }
                checked += 1;
            }
        }
        assert!(wet > 20, "some river in {checked} points by one: {wet}");
    }

    /// The rivers of a wide patch of land.
    fn rivers(seed: u64) -> Vec<Arc<Plan>> {
        (-12..12)
            .flat_map(|cj| (-12..12).map(move |ci| (ci, cj)))
            .filter_map(|(ci, cj)| planned(seed, ci, cj))
            .filter(|p| p.is_river(seed))
            .collect()
    }

    #[test]
    fn rivers_run_one_way_from_a_spring_to_the_sea_or_a_lake() {
        let seed = 4;
        let (mut heads, mut ponds, mut seas, mut lakes, mut joined) = (0, 0, 0, 0, 0);
        for plan in rivers(seed) {
            let c = plan.course(seed);
            assert!(c.level.windows(2).all(|w| w[1] <= w[0]), "never rising");
            assert!(c.s.windows(2).all(|w| w[1] >= w[0]));
            let end = *c.pts.last().unwrap();
            let last = *c.level.last().unwrap();
            if let Some((_, o)) = plan.joins(seed) {
                joined += 1;
                // Into the other's water, at its level.
                let into = o.course(seed);
                let (off, k) = from_line(&into.pts, end);
                assert!(off < 1.0);
                assert_eq!(
                    last,
                    into.by((k - 0.01).max(0.0) as usize, end).unwrap().level
                );
            } else if plan.sea {
                seas += 1;
                assert_eq!(last, SEA_LEVEL);
            } else {
                lakes += 1;
                match c.sink {
                    Some(s) => assert!(s.lip == last && s.pool < last && s.holds(end)),
                    None => assert_eq!(c.lakes.last().unwrap().level, last),
                }
            }
            if c.pond {
                ponds += 1;
            } else {
                heads += 1;
                // The head is cut into rising land, well above the water,
                // and there's nothing of it beyond the head.
                let h = c.pts[0];
                let wall = biome::land_height(seed, h.x, h.y) - c.level[0] as f64;
                assert!(wall >= (2 * COURSE) as f64, "a wall over the head");
                let past = h + (c.pts[0] - c.pts[1]).normalize() * 3.0;
                assert!(c.by(0, past).is_none());
            }
            // Downstream along its course, where it runs.
            let mid = c.pts.len() / 2;
            let r = c.by(mid, c.pts[mid]).unwrap();
            assert!(r.dir.dot(c.pts[mid + 1] - c.pts[mid]) > 0.0);
        }
        assert!(
            heads > 0 && ponds > 0 && seas > 0 && lakes > 0 && joined > 0,
            "{heads} {ponds} {seas} {lakes} {joined}"
        );
    }

    /// The water keeps a little under the land it runs over, rather than
    /// in a deep cut or up on banks.
    /// Nothing of a course is out of where it's looked for.
    #[test]
    fn courses_keep_to_their_plans() {
        let seed = 1;
        for plan in rivers(seed) {
            let c = plan.course(seed);
            let lakes = c.lakes.iter().map(|l| (l.centre, LAKE_REACH));
            for (p, reach) in c.pts.iter().map(|&p| (p, REACH)).chain(lakes) {
                for d in [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y] {
                    let q = p + d * reach;
                    assert!(plan.may_reach(seed, q, q), "{p} of {:?}", plan.cell);
                    let (lo, hi) = plan.bounds();
                    assert!(q.cmpge(lo).all() && q.cmple(hi).all(), "{p}");
                }
            }
        }
    }

    #[test]
    fn rivers_follow_the_land() {
        let (mut near, mut all) = (0, 0);
        for plan in rivers(4) {
            let c = plan.course(4);
            for (k, &level) in c.level.iter().enumerate() {
                let p = c.place(k as f64 * DS);
                let lake = c.lakes.iter().any(|l| l.at(p).wet());
                if level == SEA_LEVEL || lake {
                    continue;
                }
                let over = biome::land_height(4, p.x, p.y) - level as f64;
                all += 1;
                near += (0.0..=(4 * COURSE) as f64).contains(&over) as usize;
            }
        }
        assert!(near * 10 > all * 8, "{near} of {all} near the land");
    }

    #[test]
    fn no_river_near_home() {
        for j in -20..20 {
            for i in -20..20 {
                assert!(at(1, i as f64 * 20.0, j as f64 * 20.0).is_none_or(|r| !r.wet()));
            }
        }
    }
}
