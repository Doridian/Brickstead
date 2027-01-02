//! A river's course: the way it runs along its plan, how wide and how
//! fast, the level of its water, and the lakes and the sinkhole on it.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use brickstead_common::quick::Map;
use glam::DVec2;

use super::*;

const MEANDER_SALT: u64 = 0x51e7_0000_0000_0032;
const LAKE_SALT: u64 = 0x51e7_0000_0000_0033;
const SINK_SALT: u64 = 0x51e7_0000_0000_0034;

/// The grid the course is found on, and how far it strays from the plan
/// (less than half of `GRID`, so rivers side by side stay apart).
const FINE: f64 = 40.0;
pub(super) const STRAY: f64 = 150.0;
/// How much further it may get in being rounded off, at most.
pub(super) const LOOSE: f64 = 80.0;
/// Over how far it wanders where the land doesn't lead it.
const MEANDER_SCALE: f64 = 260.0;

/// The level is worked out this often along the course, this far under
/// the land.
pub(super) const DS: f64 = 5.0;
const SUNK: f64 = COURSE as f64;
/// The highest rise a river cuts through; behind a higher one it stands
/// as a lake, at most this deep and this far across from its middle.
const CUT: f64 = (3 * COURSE) as f64;
const LAKE_DEPTH: f64 = (7 * COURSE) as f64;
pub(super) const LAKE_RADIUS: f64 = 320.0;
/// A lake with no hollow to fill is dug out this wide.
const LAKE_LEAST: f64 = 70.0;
/// A sinkhole's drop to its pool, at least and at most; and how high its
/// bed is over the sea, at least (lower would count as sea).
const DROP: (f64, f64) = (230.0, 340.0);
const SINK_BED: i64 = 40;
/// How deep its pool is.
const SINK_DEPTH: i64 = 4 * COURSE;
/// The directions its shore is looked for in.
pub(super) const RAYS: usize = 64;

/// A river's course: points along its middle from the head (cut into the
/// hillside) down, with how far along each is, half the width and how
/// fast it runs there; the water's level every `DS` along it; and the
/// lakes on it (the pond it flows out of, where there's no slope to rise
/// at, first).
#[derive(Debug)]
pub(super) struct Course {
    pub(super) pts: Vec<DVec2>,
    pub(super) s: Vec<f64>,
    pub(super) width: Vec<f64>,
    speed: Vec<f64>,
    /// (Before it's rounded to plates: `level_at` does that, as both for each
    /// `DS` of thousands of rivers took most of what these take to keep.)
    slope: Vec<f64>,
    /// How far along the spring is (the head's past it, up the slope),
    /// and where.
    pub(super) spring: f64,
    pub(super) spring_at: DVec2,
    pub(super) pond: bool,
    pub(super) lakes: Vec<Lake>,
    /// The sinkhole it ends in, if it does.
    pub(super) sink: Option<Sink>,
}

/// A sinkhole a river pours into: a sheer pit, with a pool at the bottom
/// that runs on under the rock around it (`underground` makes that).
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

    pub(super) fn holds(&self, p: DVec2) -> bool {
        p.distance(self.at) < self.wall(p)
    }

    /// The pool, at `p` in it.
    pub(super) fn river(&self, p: DVec2) -> River {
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
pub(super) struct Lake {
    pub(super) centre: DVec2,
    pub(super) level: i64,
    /// How far its shore is in each of `RAYS` directions.
    shore: Vec<f64>,
    /// Which way what's in it drifts.
    dir: DVec2,
}

/// How far `p` is from the line through `pts`, and how far along it (in
/// points) the nearest place is.
pub(super) fn from_line(pts: &[DVec2], p: DVec2) -> (f64, f64) {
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
pub(super) fn plate(h: f64) -> i64 {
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

    pub(super) fn towards(k: usize) -> DVec2 {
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
    pub(super) fn fill(seed: u64, centre: DVec2, low: i64, high: i64) -> Self {
        const OUT: usize = (LAKE_RADIUS / STUD as f64) as usize;
        // As high as the sides looked at so far hold it.
        let mut level = high.max(low);
        // The highest land up to each step out, each way: no further than to
        // where it holds the lake as high as the others do. (What's past that
        // can't matter, and this is much of what rivers take to plan.)
        let mut rays = Vec::with_capacity(RAYS);
        for k in 0..RAYS {
            let d = Self::towards(k);
            let (mut ray, mut most) = (Vec::with_capacity(OUT), f64::MIN);
            for r in 0..OUT {
                let p = centre + d * (r as f64 * STUD as f64);
                most = most.max(biome::land_height(seed, p.x, p.y));
                ray.push(most);
                if most >= level as f64 && plate(most - PLATE as f64) >= level {
                    break;
                }
            }
            level = level.min(plate(most - PLATE as f64)).max(low);
            rays.push(ray);
        }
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

    pub(super) fn at(&self, p: DVec2) -> River {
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
    pub(super) fn new(seed: u64, plan: &Plan) -> Self {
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
            slope: Vec::new(),
            spring,
            spring_at,
            pond,
            lakes: Vec::new(),
            sink: None,
        };
        let mut ground = c.land_along(seed, end);
        let steps = ground.len();
        // Down to the river it joins just before it.
        let from = (((end - mouth) / DS).max(0.0) as usize).min(steps - 1);
        if into.is_some() {
            ground[from..].fill(end_level as f64);
        }
        if pond {
            // The pond it flows out of is level with where it does.
            let out = (((POND + STUD as f64) / DS) as usize).min(steps);
            let low = ground[..out].iter().copied().fold(f64::MAX, f64::min);
            ground[..out].fill(low);
        }
        let till = if plan.sea || into.is_some() {
            from
        } else {
            steps
        };
        c.fill_lakes(seed, &mut ground, end_level, till);
        // The level: never rising.
        let mut lowest = f64::MAX;
        c.slope = ground
            .iter()
            .map(|&h| {
                lowest = lowest.min(h).max(end_level as f64);
                lowest
            })
            .collect();
        if !plan.sea && into.is_none() {
            c.come_to_an_end(seed, plan.cell, end);
        }
        if pond {
            let mut pond = Lake::round(c.pts[0], c.level_at(0.0), POND);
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
    /// `ground` is up to their levels then. There's none that would reach on
    /// past `till`: from there it's level with what it runs into.
    fn fill_lakes(&mut self, seed: u64, ground: &mut [f64], end_level: i64, till: usize) {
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
            if past > till {
                k = until;
                continue;
            }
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
        // (The last there is.)
        let low = self.level_at(end + DS);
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
            let before = self.level_at(end - 2.0 * LAKE_RADIUS);
            let at = *self.pts.last().unwrap();
            let high = before.min(low + LAKE_DEPTH as i64);
            let mut lake = Lake::fill(seed, at, low, high);
            lake.dir = (at - self.pts[self.pts.len() - 2]).normalize_or(DVec2::X);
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
    pub(super) fn place(&self, s: f64) -> DVec2 {
        let i = self.s.partition_point(|&v| v <= s);
        let i = i.clamp(1, self.s.len() - 1);
        let t = (s - self.s[i - 1]) / (self.s[i] - self.s[i - 1]);
        self.pts[i - 1].lerp(self.pts[i], t.clamp(0.0, 1.0))
    }

    /// The water's level every `DS` along.
    #[cfg(test)]
    pub(super) fn levels(&self) -> Vec<i64> {
        self.slope.iter().map(|&h| plate(h)).collect()
    }

    /// The water's level `s` units along.
    fn level_at(&self, s: f64) -> i64 {
        plate(self.slope[((s / DS).max(0.0) as usize).min(self.slope.len() - 1)])
    }

    /// Where `p` is by segment `k` of the course, if it's in its valley.
    pub(super) fn by(&self, k: usize, p: DVec2) -> Option<River> {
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
