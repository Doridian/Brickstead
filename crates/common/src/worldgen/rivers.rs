//! Rivers: each rises at a spring at the foot of a slope, its head cut a
//! couple of studs into the hillside so it starts against a wall, and
//! runs downhill from there to the sea or to a lake in a hollow, only
//! ever one way. Its water's level steps down (two courses at a time,
//! at falls) and never up.
//!
//! The course is planned on a coarse grid of the land's height (`GRID`):
//! from the spring, always on to the lowest neighbour, through low rises
//! (cut through as a gorge) when there's nothing lower, until it's
//! under the sea or stands in a hollow it can't leave, where it ends in
//! a lake. Two rivers that reach the same point of the grid run on
//! together from there. The grid's corners are rounded off and the
//! course pushed about a little by noise, so it meanders.
//!
//! The land is cut down to a bed under the water, a plate-high shore
//! beside it, and eased up into the hills around (but not by the head,
//! which stays a steep cut); where the land is lower than the shore it's
//! built up to it. There are none right round the origin, where players
//! start.
//!
//! Springs are a function of their cell, and a river of its spring, so
//! any section can work out which rivers reach it; they're kept once
//! planned.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use glam::DVec2;

use super::noise::{gradient2, hash2, mix};
use super::{COURSE, PLATE, SEA_LEVEL, STUD, biome};

const SPRING_SALT: u64 = 0x51e7_0000_0000_0031;
const MEANDER_SALT: u64 = 0x51e7_0000_0000_0032;

/// The grid the course is planned on, in units.
const GRID: f64 = 320.0;
/// Springs: at most one in each cell this big, in units.
const CELL: f64 = 1600.0;
/// The share of cells that try for a spring.
const SPRINGS: f64 = 0.7;
/// A spring is at least this far above the sea, with the land rising
/// towards a neighbour. It wells up at the foot of the first steep
/// rise that way (`STEEP` within `STEEP_RUN`), if one is near
/// (`FOOT`), or else in a pond.
const SPRING_HEIGHT: f64 = (8 * COURSE) as f64;
const STEEP: f64 = (3 * COURSE) as f64;
const STEEP_RUN: f64 = (4 * STUD) as f64;
const FOOT: f64 = 400.0;
/// A spring pond's radius.
const POND: f64 = 70.0;
/// The most grid steps a river runs, and the fewest it's worth.
const MAX_STEPS: usize = 40;
const MIN_STEPS: usize = 5;
/// The highest rise a river cuts through to get out of a hollow.
const BREACH: f64 = (4 * COURSE) as f64;
/// How far the head is cut into the hillside past the spring.
const NOTCH: f64 = (2 * STUD) as f64;
/// The steps a river's level takes, and how far under the land at its
/// spring it starts.
const STEP: i64 = 2 * COURSE;
const SUNK: f64 = (3 * COURSE) as f64;
/// Half its width at the spring, the most, and how far it runs to get
/// that wide.
const MIN_WIDTH: f64 = 12.0;
const MAX_WIDTH: f64 = 50.0;
const WIDENS: f64 = 6000.0;
/// How far the course is pushed about, and over what.
const MEANDER: f64 = 45.0;
const MEANDER_SCALE: f64 = 500.0;
/// No river comes this near the origin.
const HOME: f64 = 700.0;
/// The index: regions, with the rivers that come near each, and tiles,
/// with those of their region's that come near them. In units.
const REGION: f64 = 4096.0;
const TILE: f64 = 512.0;
/// The furthest a river or its lake reaches out from its course.
const REACH: f64 = 3.0 * 240.0 + 60.0;

/// A point in or by a river (or the lake it ends in).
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
    /// The highest the river stands near the point, up it: by a fall,
    /// its banks hold the upper pool's water in, not the lower's.
    pub bank: i64,
    /// How far out from the middle the land is eased down to it.
    valley: f64,
}

impl River {
    /// Whether the point is under the river's water.
    pub fn wet(&self) -> bool {
        self.off < self.width
    }

    /// The land at the point, given what it would be without the river.
    pub fn shape(&self, land: i64) -> i64 {
        let level = self.level;
        let shore = self.bank + PLATE;
        if self.wet() {
            let depth = (0.5 * self.width).clamp(12.0, 30.0);
            let t = self.off / self.width;
            let bed = level - (depth * (1.0 - t * t)).round() as i64 - PLATE;
            return land.min(bed);
        }
        let t = ((self.off - self.width) / (self.valley - self.width)).clamp(0.0, 1.0);
        if land > shore {
            // Eased up from the shore into the land around.
            let ease = t * t * (3.0 - 2.0 * t);
            shore + ((land - shore) as f64 * ease).round() as i64
        } else if self.bank > SEA_LEVEL && self.off < self.width + 2.0 * STUD as f64 {
            // A bank built up to hold the water in.
            shore
        } else {
            land
        }
    }
}

/// A river's planned course: points along its middle from the head
/// (cut into the hillside) down, with how far along each is, the
/// water's level, half the width and how fast it runs there; and the
/// lake it ends in, if it doesn't reach the sea.
#[derive(Debug)]
pub(crate) struct Course {
    pts: Vec<DVec2>,
    s: Vec<f64>,
    level: Vec<i64>,
    width: Vec<f64>,
    speed: Vec<f64>,
    /// How far along the spring is (the head's past it, up the slope),
    /// and where.
    spring: f64,
    spring_at: DVec2,
    /// The pond it flows out of, where there's no slope to rise at.
    pond: Option<Lake>,
    lake: Option<Lake>,
    /// The corners of everything it reaches.
    lo: DVec2,
    hi: DVec2,
}

#[derive(Clone, Copy, Debug)]
struct Lake {
    centre: DVec2,
    radius: f64,
    level: i64,
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

type Key = (u64, i64, i64);

/// The land's height at grid points, rivers' courses by their cell, and
/// the rivers near each tile, kept once worked out.
#[derive(Default)]
struct Caches {
    heights: HashMap<Key, f64>,
    courses: HashMap<Key, Option<Arc<Course>>>,
    regions: HashMap<Key, Arc<Vec<Arc<Course>>>>,
    tiles: HashMap<Key, Arc<Vec<Arc<Course>>>>,
}

static CACHES: LazyLock<Mutex<Caches>> = LazyLock::new(Default::default);

/// Forget what's kept of each when it grows past this many.
const KEEP: usize = 1 << 20;
const KEEP_COURSES: usize = 1 << 18;
const KEEP_REGIONS: usize = 1 << 14;
const KEEP_TILES: usize = 1 << 18;

fn height(seed: u64, i: i64, j: i64) -> f64 {
    if let Some(&h) = CACHES.lock().unwrap().heights.get(&(seed, i, j)) {
        return h;
    }
    let h = biome::land_height(seed, i as f64 * GRID, j as f64 * GRID);
    let mut c = CACHES.lock().unwrap();
    if c.heights.len() > KEEP {
        c.heights.clear();
    }
    c.heights.insert((seed, i, j), h);
    h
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

/// The level the water would stand at over land of height `h`.
fn level_of(h: f64) -> i64 {
    (((h - SUNK - SEA_LEVEL as f64) / STEP as f64).floor() as i64 * STEP + SEA_LEVEL).max(SEA_LEVEL)
}

/// The river rising in cell (ci, cj), if one does.
fn plan(seed: u64, ci: i64, cj: i64) -> Option<Course> {
    let h = hash2(mix(seed ^ SPRING_SALT), ci, cj);
    if (h & 0xffff) as f64 / 65536.0 >= SPRINGS {
        return None;
    }
    let jx = ((h >> 16) & 0xffff) as f64 / 65536.0;
    let jz = ((h >> 32) & 0xffff) as f64 / 65536.0;
    let at = DVec2::new((ci as f64 + jx) * CELL, (cj as f64 + jz) * CELL);
    let (mut i, mut j) = ((at.x / GRID).round() as i64, (at.y / GRID).round() as i64);
    // Where it's dry, fewer rivers.
    let wet = biome::climate(seed, at.x, at.y).1;
    if wet < -0.35 + 0.5 * ((h >> 48) & 0xff) as f64 / 256.0 - 0.25 {
        return None;
    }
    let h0 = height(seed, i, j);
    if h0 < SEA_LEVEL as f64 + SPRING_HEIGHT {
        return None;
    }
    // The foot of a slope: the steepest way up is the wall the head is
    // cut into.
    let (up, rise) = AROUND
        .iter()
        .map(|&(di, dj)| {
            let d = DVec2::new(di as f64, dj as f64);
            (
                d.normalize(),
                (height(seed, i + di, j + dj) - h0) / d.length(),
            )
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if rise <= 0.0 {
        return None;
    }
    // Downhill, grid point by grid point.
    let mut nodes = vec![(i, j)];
    let mut hs = vec![h0];
    let mut sea = false;
    let mut here = h0;
    while nodes.len() < MAX_STEPS {
        if here < (SEA_LEVEL - COURSE) as f64 {
            sea = true;
            break;
        }
        let around = |i: i64, j: i64, nodes: &[(i64, i64)]| {
            AROUND
                .iter()
                .map(move |&(di, dj)| (i + di, j + dj))
                .filter(|n| !nodes.contains(n))
                .map(|n| (n, height(seed, n.0, n.1)))
                .collect::<Vec<_>>()
        };
        let lowest = |v: Vec<((i64, i64), f64)>| v.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
        let Some(((ni, nj), nh)) = lowest(around(i, j, &nodes)) else {
            break;
        };
        if nh < here {
            (i, j, here) = (ni, nj, nh);
            nodes.push((i, j));
            hs.push(nh);
            continue;
        }
        // A hollow: cut through a low rise to land lower than here just
        // past it, or end in a lake.
        if here < SEA_LEVEL as f64 {
            break;
        }
        let through = around(i, j, &nodes)
            .into_iter()
            .filter(|&(_, h)| h - here <= BREACH)
            .filter_map(|(n, h)| {
                let mut seen = nodes.clone();
                seen.push(n);
                let (m, mh) = lowest(around(n.0, n.1, &seen))?;
                (mh < here).then_some((n, h, m, mh))
            })
            .min_by(|a, b| a.3.total_cmp(&b.3));
        let Some((n, h, m, mh)) = through else { break };
        nodes.push(n);
        hs.push(h);
        nodes.push(m);
        hs.push(mh);
        (i, j, here) = (m.0, m.1, mh);
    }
    if nodes.len() < MIN_STEPS {
        return None;
    }
    let grid: Vec<DVec2> = nodes
        .iter()
        .map(|&(i, j)| DVec2::new(i as f64, j as f64) * GRID)
        .collect();
    if grid.iter().any(|p| p.length() < HOME) {
        return None;
    }
    // Rounded off (twice), keeping the ends, and pushed about.
    let mut pts = grid.clone();
    for _ in 0..2 {
        let mut out = vec![pts[0]];
        for w in pts.windows(2) {
            out.push(w[0].lerp(w[1], 0.25));
            out.push(w[0].lerp(w[1], 0.75));
        }
        out.push(*pts.last().unwrap());
        pts = out;
    }
    let meander = |p: DVec2| {
        let q = p / MEANDER_SCALE;
        DVec2::new(
            gradient2(mix(seed ^ MEANDER_SALT), q.x, q.y),
            gradient2(mix(seed ^ MEANDER_SALT ^ 1), q.x + 17.3, q.y - 5.1),
        ) * MEANDER
    };
    for (k, p) in pts.iter_mut().enumerate() {
        // Not at the spring, which stays at the slope's foot.
        let keep = smoothstep(0.0, 6.0, k as f64);
        *p += meander(*p) * keep;
    }
    // Up to the foot of a steep rise, and the head cut into it; or a
    // pond where there's none.
    let start = pts[0];
    let natural = |t: f64| {
        let q = start + up * t;
        biome::land_height(seed, q.x, q.y)
    };
    let foot = (0..=(FOOT / STUD as f64) as i64)
        .map(|k| k as f64 * STUD as f64)
        .find(|&t| natural(t + STEEP_RUN) - natural(t) >= STEEP);
    let mut pond = None;
    let mut h0 = h0;
    // Points before the planned start (the head, and the foot), and
    // where the spring is.
    let (head, spring_at) = match foot {
        Some(t) => {
            let mut added = 1;
            if t > 0.0 {
                pts.insert(0, start + up * t);
                h0 = h0.max(natural(t));
                added += 1;
            }
            pts.insert(0, start + up * (t + NOTCH));
            (added, start + up * t)
        }
        None => {
            pond = Some(start);
            (0, start)
        }
    };
    let n = pts.len();
    let mut s = vec![0.0; n];
    for k in 1..n {
        s[k] = s[k - 1] + pts[k].distance(pts[k - 1]);
    }
    // The level: the land's under each point (from the grid it was
    // planned on), never rising.
    let land_at = |p: DVec2| {
        let k = grid
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.distance_squared(p).total_cmp(&b.1.distance_squared(p)))
            .map_or(0, |(k, _)| k);
        hs[k]
    };
    let mut level = Vec::with_capacity(n);
    let mut lowest = i64::MAX;
    for (k, p) in pts.iter().enumerate() {
        let h = if k <= head { h0 } else { land_at(*p) };
        lowest = lowest.min(level_of(h));
        level.push(lowest);
    }
    let width: Vec<f64> = s
        .iter()
        .map(|&s| MIN_WIDTH + (MAX_WIDTH - MIN_WIDTH) * smoothstep(0.0, WIDENS, s))
        .collect();
    let end = s[n - 1];
    let spring = s[head];
    let lake = (!sea).then(|| {
        let radius = (3.0 * width[n - 1]).clamp(100.0, 240.0);
        Lake {
            centre: pts[n - 1],
            radius,
            level: level[n - 1],
        }
    });
    // Faster where it falls, slow as it wells up and as it comes into a
    // lake.
    let speed = (0..n)
        .map(|k| {
            let a = s[k] - 200.0;
            let b = s[k] + 200.0;
            let at = |t: f64| {
                let m = s.partition_point(|&v| v < t).min(n - 1);
                level[m] as f64
            };
            let grade = (at(a) - at(b)) / 400.0;
            let base = (30.0 + 1500.0 * grade).min(120.0);
            let lake_in = if lake.is_some() {
                smoothstep(0.0, 160.0, end - s[k])
            } else {
                1.0
            };
            base * smoothstep(spring, spring + 120.0, s[k]) * lake_in
        })
        .collect();
    let pond = pond.map(|centre| Lake {
        centre,
        radius: POND,
        level: level[0],
    });
    let (mut lo, mut hi) = (pts[0], pts[0]);
    for &p in &pts {
        (lo, hi) = (lo.min(p), hi.max(p));
    }
    let reach = 3.0 * MAX_WIDTH + 60.0;
    let (mut lo, mut hi) = (lo - reach, hi + reach);
    for l in [pond, lake].into_iter().flatten() {
        let r = l.radius + 200.0;
        (lo, hi) = (lo.min(l.centre - r), hi.max(l.centre + r));
    }
    Some(Course {
        pts,
        s,
        level,
        width,
        speed,
        spring,
        spring_at,
        pond,
        lake,
        lo,
        hi,
    })
}

/// The river rising in cell (ci, cj), kept once planned.
fn course(seed: u64, ci: i64, cj: i64) -> Option<Arc<Course>> {
    if let Some(c) = CACHES.lock().unwrap().courses.get(&(seed, ci, cj)) {
        return c.clone();
    }
    let c = plan(seed, ci, cj).map(Arc::new);
    let mut caches = CACHES.lock().unwrap();
    if caches.courses.len() > KEEP_COURSES {
        caches.courses.clear();
    }
    caches.courses.insert((seed, ci, cj), c.clone());
    c
}

/// The rivers whose reach overlaps region (ri, rj).
fn near_region(seed: u64, ri: i64, rj: i64) -> Arc<Vec<Arc<Course>>> {
    if let Some(r) = CACHES.lock().unwrap().regions.get(&(seed, ri, rj)) {
        return r.clone();
    }
    let lo = DVec2::new(ri as f64, rj as f64) * REGION;
    let hi = lo + REGION;
    // A river runs at most this far from its spring's cell.
    let far = MAX_STEPS as f64 * GRID * std::f64::consts::SQRT_2 + FOOT + NOTCH + REACH;
    let (c0, c1) = (((lo - far) / CELL).floor(), ((hi + far) / CELL).floor());
    let mut found = Vec::new();
    for cj in c0.y as i64..=c1.y as i64 {
        for ci in c0.x as i64..=c1.x as i64 {
            if let Some(c) = course(seed, ci, cj)
                && c.lo.cmple(hi).all()
                && c.hi.cmpge(lo).all()
            {
                found.push(c);
            }
        }
    }
    let found = Arc::new(found);
    let mut caches = CACHES.lock().unwrap();
    if caches.regions.len() > KEEP_REGIONS {
        caches.regions.clear();
    }
    caches.regions.insert((seed, ri, rj), found.clone());
    found
}

/// The rivers that come near tile (ti, tj).
fn near_tile(seed: u64, ti: i64, tj: i64) -> Arc<Vec<Arc<Course>>> {
    if let Some(t) = CACHES.lock().unwrap().tiles.get(&(seed, ti, tj)) {
        return t.clone();
    }
    let lo = DVec2::new(ti as f64, tj as f64) * TILE - REACH;
    let hi = lo + TILE + 2.0 * REACH;
    let centre = (lo + hi) / 2.0;
    let region = near_region(
        seed,
        (centre.x / REGION).floor() as i64,
        (centre.y / REGION).floor() as i64,
    );
    let found: Vec<_> = region
        .iter()
        .filter(|c| c.lo.cmple(hi).all() && c.hi.cmpge(lo).all())
        .filter(|c| {
            let lake_near = [c.pond, c.lake]
                .into_iter()
                .flatten()
                .any(|l| l.centre.clamp(lo, hi).distance(l.centre) < l.radius + 200.0);
            lake_near
                || c.pts.windows(2).any(|w| {
                    let (a, b) = (w[0].min(w[1]), w[0].max(w[1]));
                    a.cmple(hi).all() && b.cmpge(lo).all()
                })
        })
        .cloned()
        .collect();
    let found = Arc::new(found);
    let mut caches = CACHES.lock().unwrap();
    if caches.tiles.len() > KEEP_TILES {
        caches.tiles.clear();
    }
    caches.tiles.insert((seed, ti, tj), found.clone());
    found
}

/// Where `p` is by course `c`, if it's in its valley or lake.
fn by(c: &Course, p: DVec2) -> Option<River> {
    let n = c.pts.len();
    let mut best: Option<River> = None;
    let mut consider = |r: River| {
        if r.off < r.valley && best.is_none_or(|b| r.off - r.width < b.off - b.width) {
            best = Some(r);
        }
    };
    for k in 0..n - 1 {
        let (a, b) = (c.pts[k], c.pts[k + 1]);
        let d = b - a;
        let len2 = d.length_squared();
        if len2 < 1e-9 {
            continue;
        }
        let t = (p - a).dot(d) / len2;
        // Nothing past the head: it ends against the hillside.
        if k == 0 && t < 0.0 && c.pond.is_none() {
            continue;
        }
        let t = t.clamp(0.0, 1.0);
        let off = p.distance(a + d * t);
        let width = c.width[k] + (c.width[k + 1] - c.width[k]) * t;
        let s = c.s[k] + t * len2.sqrt();
        // A steep cut by the head, the valley opening out below it.
        let full = 3.0 * width + 60.0;
        let opened = if c.pond.is_some() {
            1.0
        } else {
            smoothstep(c.spring, c.spring + 400.0, s)
        };
        let valley = width + STUD as f64 + (full - width - STUD as f64) * opened;
        if off > valley {
            continue;
        }
        let level = if t < 0.5 { c.level[k] } else { c.level[k + 1] };
        // Up it, as far as its banks reach round a fall.
        let look = width + 2.0 * STUD as f64 + 40.0;
        let mut bank = level;
        let mut j = k + 1;
        while j > 0 && s - c.s[j - 1] < look {
            j -= 1;
            bank = bank.max(c.level[j]);
        }
        let spring = 1.0 - smoothstep(0.3 * width, width + 30.0, p.distance(c.spring_at));
        consider(River {
            level,
            off,
            width,
            dir: d / len2.sqrt(),
            speed: c.speed[k] + (c.speed[k + 1] - c.speed[k]) * t,
            spring,
            bank,
            valley,
        });
    }
    let ends = [
        (c.lake, c.pts[n - 1] - c.pts[n - 2]),
        (c.pond, c.pts[1] - c.pts[0]),
    ];
    for (l, d) in ends {
        let Some(l) = l else { continue };
        let off = p.distance(l.centre);
        consider(River {
            level: l.level,
            off,
            width: l.radius,
            dir: d.normalize_or(DVec2::X),
            speed: 0.0,
            spring: 0.0,
            bank: l.level,
            valley: l.radius + 200.0,
        });
    }
    best
}

/// The river at (x, z), if it's in one or in its valley.
pub fn at(seed: u64, x: f64, z: f64) -> Option<River> {
    let p = DVec2::new(x, z);
    let near = near_tile(seed, (x / TILE).floor() as i64, (z / TILE).floor() as i64);
    near.iter()
        .filter_map(|c| by(c, p))
        .min_by(|a, b| (a.off - a.width).total_cmp(&(b.off - b.width)))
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
                assert!(r.level >= SEA_LEVEL);
                assert!((r.dir.length() - 1.0).abs() < 1e-6);
                assert!((0.0..=120.0).contains(&r.speed) && (0.0..=1.0).contains(&r.spring));
                if r.wet() {
                    wet += 1;
                    assert!(r.shape(r.level + 100) < r.level, "bed under the water");
                } else if r.level > SEA_LEVEL && r.off < r.width + 15.0 {
                    assert!(r.shape(r.level - 50) > r.level, "banks hold it");
                }
                checked += 1;
            }
        }
        assert!(wet > 20, "some river in {checked} points by one: {wet}");
    }

    #[test]
    fn rivers_run_one_way_from_a_spring_to_the_sea_or_a_lake() {
        let seed = 4;
        let (mut heads, mut ponds, mut seas, mut lakes) = (0, 0, 0, 0);
        for cj in -6..6 {
            for ci in -6..6 {
                let Some(c) = course(seed, ci, cj) else {
                    continue;
                };
                assert!(
                    c.level.windows(2).all(|w| w[1] <= w[0]),
                    "never rising: {:?}",
                    c.level
                );
                assert!(c.s.windows(2).all(|w| w[1] >= w[0]));
                let end = *c.pts.last().unwrap();
                match c.lake {
                    Some(l) => {
                        lakes += 1;
                        assert_eq!(l.level, *c.level.last().unwrap());
                    }
                    None => {
                        seas += 1;
                        assert!(biome::land_height(seed, end.x, end.y) < SEA_LEVEL as f64);
                        assert_eq!(*c.level.last().unwrap(), SEA_LEVEL);
                    }
                }
                match c.pond {
                    Some(_) => ponds += 1,
                    None => {
                        heads += 1;
                        // The head is cut into rising land, well above the
                        // water.
                        let h = c.pts[0];
                        assert!(
                            biome::land_height(seed, h.x, h.y) >= (c.level[0] + 2 * COURSE) as f64,
                            "a wall over the head"
                        );
                        // And nothing of it beyond the head.
                        let past = h + (c.pts[0] - c.pts[1]).normalize() * 3.0;
                        assert!(by(&c, past).is_none_or(|r| !r.wet()));
                    }
                }
                // Downstream along its course, where it runs.
                let r = by(&c, c.pts[c.pts.len() / 2]).unwrap();
                let d = c.pts[c.pts.len() / 2 + 1] - c.pts[c.pts.len() / 2];
                assert!(r.dir.dot(d) > 0.0);
            }
        }
        assert!(
            heads > 0 && ponds > 0 && seas > 0 && lakes > 0,
            "{heads} {ponds} {seas} {lakes}"
        );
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
