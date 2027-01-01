//! The way a railway takes from the edge of one city to the edge of another:
//! the cheapest along a grid that keeps off all that's in the way, then the
//! pieces of track along that.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::network::{GRID, Pair, ROUND};
use super::*;
use crate::{biome, city, rivers, roads, towns, volcano};

/// Keeps so far from towns, cities and the like, and from roads beside it.
const ROOM: i64 = 300;
const BY_ROAD: i64 = 420;
/// How many of the grid's squares a line runs straight on from where it
/// begins, and how far to the sides its stations may be.
const OUT: i64 = 2;
const ASIDE: i64 = 8;
/// How far out of a city's middle its edge is looked for, in squares.
const EDGE: i64 = 18;
/// What a bend costs, and crossing a road, in units of way.
const BEND: i64 = 900;
const CROSSING: i64 = 700;
/// Deeper water has no bridges.
const DEEPEST: i64 = SEA_LEVEL - 24 * COURSE;
/// How steep the land along the grid may be before it costs more: what a
/// train climbs, in the quarters of a square its heights are taken at.
const STEEP: i64 = 42;
/// No line's of fewer pieces: one can walk that far.
const SHORTEST: i64 = 40;
/// How near a line comes to itself again.
const APART: i64 = 400;
/// How often another way's tried when one turns out not to do.
const TRIES: usize = 24;

/// A place on the grid, in squares from the corner of what's searched.
type Node = (i64, i64);

/// Where a line may begin: there, and the way out of the city.
type Start = (Node, u8);

/// What's been found out of the land the line may take.
struct Grid {
    seed: u64,
    /// Its corner (units) and how many places it has each way.
    x0: i64,
    z0: i64,
    w: i64,
    h: i64,
    /// What going on from each place along x, or along z, costs, and whether
    /// it can turn there, once asked for.
    steps: Vec<Option<Option<i64>>>,
    turns: Vec<Option<Option<i64>>>,
    /// Steps that turned out not to do.
    barred: Vec<bool>,
}

/// The line between two cities, if there's a way for one.
pub(super) fn plan(seed: u64, pair: &Pair) -> Option<Line> {
    let all = pair.round();
    let down = |v: i64| v.div_euclid(GRID);
    let (x0, z0) = (down(all.x.0) * GRID, down(all.z.0) * GRID);
    let (w, h) = (down(all.x.1 - x0) + 1, down(all.z.1 - z0) + 1);
    let n = (w * h) as usize;
    let mut grid = Grid {
        seed,
        x0,
        z0,
        w,
        h,
        steps: vec![None; 2 * n],
        turns: vec![None; n],
        barred: vec![false; 2 * n],
    };
    let from = grid.starts(pair.a, pair.b);
    let to = grid.starts(pair.b, pair.a);
    let mut seen = profile::Seen::default();
    for _ in 0..TRIES {
        let way = grid.find(&from, &to)?;
        let track = grid.track(&way);
        if (track.len() as i64) < SHORTEST {
            return None;
        }
        if let Some(at) = crosses_itself(&track) {
            grid.bar(at, &way);
            continue;
        }
        match profile::line(seed, &track, &mut seen) {
            Ok(line) => return Some(line),
            Err(at) => grid.bar(at, &way),
        }
    }
    None
}

/// Where a way comes back to where it's been, if it does.
fn crosses_itself(track: &[Part]) -> Option<(i64, i64)> {
    // (Round a bend it's near itself, but not for long.)
    const ON: i64 = 1400;
    let mut before: Vec<(i64, Rect)> = Vec::with_capacity(track.len());
    let mut s = 0;
    for p in track {
        let own = p.ground();
        let wide = own.grown(APART);
        let back = before.iter().take_while(|b| b.0 < s - ON);
        if back.into_iter().any(|b| b.1.meets(&wide)) {
            return Some(p.at);
        }
        s += p.long();
        before.push((s, own));
    }
    None
}

impl Grid {
    fn place(&self, n: Node) -> (i64, i64) {
        (self.x0 + n.0 * GRID, self.z0 + n.1 * GRID)
    }

    fn index(&self, n: Node) -> Option<usize> {
        let (xs, zs) = (0..self.w, 0..self.h);
        (xs.contains(&n.0) && zs.contains(&n.1)).then_some((n.1 * self.w + n.0) as usize)
    }

    /// The step from `n` the way of `dir`: where it's kept.
    fn edge(&self, n: Node, dir: u8) -> Option<usize> {
        let to = on(n, dir, 1);
        let low = if dir < 2 { n } else { to };
        self.index(n).and(self.index(to))?;
        Some(2 * self.index(low)? + (dir % 2) as usize)
    }

    /// Where a line may begin at the edge of the city at `a` to one at `b`.
    fn starts(&mut self, a: (i64, i64), b: (i64, i64)) -> Vec<Start> {
        let near = |v: i64, o: i64| (v - o + GRID / 2).div_euclid(GRID);
        let mid = (near(a.0, self.x0), near(a.1, self.z0));
        let mut out = Vec::new();
        for dir in 0..4u8 {
            let (u, side) = (step(dir), right(dir));
            if (b.0 - a.0) * u.0 + (b.1 - a.1) * u.1 <= 0 {
                continue;
            }
            for aside in (-ASIDE..=ASIDE).step_by(2) {
                let from = on(mid, side, aside);
                let at = (0..EDGE).map(|k| on(from, dir, k)).find(|&n| {
                    let (x, z) = self.place(n);
                    city::urban(self.seed, x as f64, z as f64) <= 0.0
                });
                // (Or a little further out, past the last houses.)
                let fits =
                    at.and_then(|n| (0..3).map(|k| on(n, dir, k)).find(|&n| self.begins(n, dir)));
                if let Some(n) = fits {
                    out.push((n, dir));
                }
            }
        }
        out
    }

    /// Whether there's room for a station at `n`, and a way straight on.
    fn begins(&mut self, n: Node, dir: u8) -> bool {
        let at = self.place(n);
        let yard = Rect::of(at, dir, (-BY_ROAD, GRID), (-BY_ROAD, BY_ROAD));
        let heights: Vec<i64> = (0..=4)
            .flat_map(|i| [-100, 0, 160].map(|a| (i * 200, a)))
            .map(|(t, a)| Rect::of(at, dir, (t, t), (a, a)))
            .map(|p| land(self.seed, p.x.0, p.z.0))
            .collect();
        let (lo, hi) = (heights.iter().min(), heights.iter().max());
        let flat = hi.zip(lo).is_some_and(|(hi, lo)| hi - lo < 200);
        let dry = lo.is_some_and(|&lo| lo > SEA_LEVEL + COURSE)
            && (0..=4).all(|i| {
                let p = Rect::of(at, dir, (i * 200, i * 200), (0, 0));
                let sides = [-160, 0, 160].map(|a| Rect::of(at, dir, (i * 200, i * 200), (a, a)));
                let wet = |p: &Rect| rivers::at(self.seed, p.x.0 as f64, p.z.0 as f64);
                !sides.iter().chain([&p]).any(|p| wet(p).is_some())
            });
        flat && dry
            && !roads::any_in(self.seed, yard.x, yard.z)
            && (0..OUT).all(|k| self.step(on(n, dir, k), dir).is_some())
    }

    /// What it costs to go one square on from `n`, if that can be.
    fn step(&mut self, n: Node, dir: u8) -> Option<i64> {
        let k = self.edge(n, dir)?;
        if self.barred[k] {
            return None;
        }
        if let Some(known) = self.steps[k] {
            return known;
        }
        let low = if dir < 2 { n } else { on(n, dir, 1) };
        let cost = self.look(low, dir % 2);
        self.steps[k] = Some(cost);
        cost
    }

    /// The same, looked at: from `n` on along x (0) or z (1).
    fn look(&self, n: Node, dir: u8) -> Option<i64> {
        let (seed, at) = (self.seed, self.place(n));
        let mut cost = GRID;
        let mut last = None;
        for k in 0..=4 {
            let p = (
                at.0 + step(dir).0 * k * GRID / 4,
                at.1 + step(dir).1 * k * GRID / 4,
            );
            let h = land(seed, p.0, p.1);
            if h < DEEPEST {
                return None;
            }
            let wet = h < SEA_LEVEL || rivers::at(seed, p.0 as f64, p.1 as f64).is_some();
            if wet {
                cost += 150;
            }
            let h = h.max(SEA_LEVEL);
            if let Some(last) = last.replace(h) {
                let climb: i64 = (h - last).abs();
                cost += climb + 12 * (climb - STEEP).max(0);
            }
        }
        let way = Rect::of(at, dir, (0, GRID), (0, 0));
        let round = way.grown(ROOM);
        let clear = !volcano::covers(seed, round.x, round.z, 0)
            && !towns::covers(seed, round.x, round.z)
            && !(city::near(seed, round.x, round.z) && city::covers(seed, round.x, round.z));
        if !clear {
            return None;
        }
        let (line, along) = if dir == 0 {
            ((true, at.1), way.x)
        } else {
            ((false, at.0), way.z)
        };
        let crossed = roads::crossings(seed, line, along, BY_ROAD)?;
        Some(cost + CROSSING * crossed.len() as i64)
    }

    /// What it costs to turn at `n`, if that can be.
    fn turn(&mut self, n: Node) -> Option<i64> {
        let k = self.index(n)?;
        if let Some(known) = self.turns[k] {
            return known;
        }
        let (x, z) = self.place(n);
        let round = Rect {
            x: (x, x),
            z: (z, z),
        }
        .grown(WIDE);
        let at = [
            (x, z),
            (x - WIDE, z),
            (x + WIDE, z),
            (x, z - WIDE),
            (x, z + WIDE),
        ];
        let heights = at.map(|p| land(self.seed, p.0, p.1));
        let (lo, hi) = (heights.iter().min(), heights.iter().max());
        let apart = hi.zip(lo).map_or(0, |(hi, lo)| hi - lo);
        let far = round.grown(BY_ROAD);
        let deep = lo.is_some_and(|&lo| lo < DEEPEST);
        let can = !deep && apart < 500 && !roads::any_in(self.seed, far.x, far.z);
        let cost = can.then_some(BEND + 3 * apart);
        self.turns[k] = Some(cost);
        cost
    }

    /// The cheapest way from one of `from` to one of `to`: its ends and where
    /// it turns.
    fn find(&mut self, from: &[Start], to: &[Start]) -> Option<Vec<Node>> {
        // (Goes straight on for a while from either end.)
        let ends: Vec<(Node, u8, Node)> = (to.iter())
            .map(|&(n, dir)| (on(n, dir, OUT), (dir + 2) % 4, n))
            .collect();
        let left = |n: Node| {
            let all = ends
                .iter()
                .map(|e| (e.0.0 - n.0).abs() + (e.0.1 - n.1).abs());
            all.min().unwrap_or(0) * GRID
        };
        let n = (self.w * self.h * 4) as usize;
        let mut best = vec![i64::MAX; n];
        let mut came: Vec<Option<(Node, u8)>> = vec![None; n];
        // (Those that cost the same by where they are, so it's always the
        // same one.)
        let mut open = BinaryHeap::new();
        for &(start, dir) in from {
            let at = on(start, dir, OUT);
            let Some(k) = self.index(at) else { continue };
            let Some(cost) = (0..OUT)
                .map(|k| self.step(on(start, dir, k), dir))
                .sum::<Option<i64>>()
            else {
                continue;
            };
            let k = 4 * k + dir as usize;
            if cost < best[k] {
                best[k] = cost;
                came[k] = None;
                open.push(Reverse((cost + left(at), at, dir, cost)));
            }
        }
        while let Some(Reverse((_, at, dir, cost))) = open.pop() {
            let k = 4 * self.index(at)? + dir as usize;
            if cost > best[k] {
                continue;
            }
            if let Some(end) = ends.iter().find(|e| (e.0, e.1) == (at, dir)) {
                let whole = (0..OUT).all(|k| self.step(on(at, dir, k), dir).is_some());
                if whole {
                    return Some(self.back(&came, (at, dir), end.2));
                }
                continue;
            }
            for to in [dir, left_of(dir), right(dir)] {
                let bend = if to == dir { Some(0) } else { self.turn(at) };
                let (Some(bend), Some(step)) = (bend, self.step(at, to)) else {
                    continue;
                };
                let next = on(at, to, 1);
                let Some(k) = self.index(next) else { continue };
                let (k, cost) = (4 * k + to as usize, cost + bend + step);
                if cost < best[k] {
                    best[k] = cost;
                    came[k] = Some((at, dir));
                    open.push(Reverse((cost + left(next), next, to, cost)));
                }
            }
        }
        None
    }

    /// The way that led to `at`, and on to `end`.
    fn back(&self, came: &[Option<(Node, u8)>], mut at: (Node, u8), end: Node) -> Vec<Node> {
        let mut way = vec![end];
        while let Some((n, dir)) = self.index(at.0).and_then(|k| came[4 * k + at.1 as usize]) {
            if dir != at.1 {
                way.push(n);
            }
            at = (n, dir);
        }
        way.push(on(at.0, at.1, -OUT));
        way.reverse();
        way
    }

    /// The pieces along `way`, all level as yet: each bend a wide one, and
    /// between them short ones, as many as it takes, then long ones.
    fn track(&self, way: &[Node]) -> Vec<Part> {
        let mut out: Vec<Part> = Vec::new();
        let mut at = self.place(way[0]);
        let last = way.len() - 2;
        for (k, pair) in way.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let d = (b.0 - a.0, b.1 - a.1);
            let dir = (0..4).find(|&q| {
                let u = step(q);
                u.0 * d.0 + u.1 * d.1 > 0
            });
            let dir = dir.expect("places apart along the grid");
            let (u, to) = (step(dir), self.place(b));
            let far = (to.0 - at.0) * u.0 + (to.1 - at.1) * u.1;
            let far = far - if k < last { WIDE } else { 0 };
            // (A few units off the grid, to end at a whole piece.)
            let n = (far + SHORT / 2).div_euclid(SHORT);
            let (long, short) = (n / (LONG / SHORT), n % (LONG / SHORT));
            let mut put = |rail, long: i64| {
                out.push(Part {
                    rail,
                    at,
                    dir,
                    y: 0,
                    on: On::Ground,
                });
                at = (at.0 + u.0 * long, at.1 + u.1 * long);
            };
            // (After a station, not in it.)
            let first = if k == 0 { station::PARTS as i64 } else { 0 };
            (0..first.min(long)).for_each(|_| put(Rail::Straight, LONG));
            (0..short).for_each(|_| put(Rail::Short, SHORT));
            (first..long).for_each(|_| put(Rail::Straight, LONG));
            if k < last {
                let c = way[k + 2];
                let v = step(left(dir));
                let turns_left = (c.0 - b.0) * v.0 + (c.1 - b.1) * v.1 > 0;
                let v = if turns_left { v } else { step(right(dir)) };
                let end = (at.0 + WIDE * (u.0 + v.0), at.1 + WIDE * (u.1 + v.1));
                // (To the right it's one to the left from its other end.)
                let (at_, dir) = if turns_left {
                    (at, dir)
                } else {
                    (end, left(dir))
                };
                out.push(Part {
                    rail: Rail::Wide,
                    at: at_,
                    dir,
                    y: 0,
                    on: On::Ground,
                });
                at = end;
            }
        }
        out
    }

    /// Never to take the step of `way` nearest to `at` again.
    fn bar(&mut self, at: (i64, i64), way: &[Node]) {
        let mut best: Option<(i64, usize)> = None;
        for pair in way.windows(2) {
            let d = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            let n = d.0.abs() + d.1.abs();
            let dir = (0..4)
                .find(|&q| (step(q).0, step(q).1) == (d.0.signum(), d.1.signum()))
                .expect("along the grid");
            for k in 0..n {
                let from = on(pair[0], dir, k);
                let (x, z) = self.place(from);
                let mid = (x + step(dir).0 * GRID / 2, z + step(dir).1 * GRID / 2);
                let off = (mid.0 - at.0).abs() + (mid.1 - at.1).abs();
                if best.is_none_or(|(o, _)| off < o)
                    && let Some(e) = self.edge(from, dir)
                {
                    best = Some((off, e));
                }
            }
        }
        if let Some((_, e)) = best {
            self.barred[e] = true;
        }
    }
}

fn left_of(dir: u8) -> u8 {
    left(dir)
}

fn on(n: Node, dir: u8, by: i64) -> Node {
    (n.0 + step(dir).0 * by, n.1 + step(dir).1 * by)
}

/// Roughly how high the land is, without roads or rivers.
fn land(seed: u64, x: i64, z: i64) -> i64 {
    biome::natural_height(seed, x as f64, z as f64).floor() as i64
}

const _: () = assert!(ROUND >= (EDGE - 4) * GRID);
