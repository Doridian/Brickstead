//! Wakes and splashes: a small patch of simulated waves around a player,
//! on top of the swell (`swell.rs`). Boats moving through the water push
//! it up ahead of them and let it fall behind, things dropping in throw
//! it up, and that spreads out in rings, runs off along the water and
//! stops (reflects) at shores and bricks.
//!
//! The patch is a square of `SIDE` × `SIDE` cells `CELL` units across,
//! following its player in whole cells. Each cell is open water (its four
//! stud columns wet to within a unit of the same top, at least `MIN_DEPTH`
//! deep) or a wall. The surface's height over its rest and how fast it
//! rises run a damped wave equation, one step a server tick: waves travel
//! at `sqrt(g · depth)`, at most `SPEED`, and die down over a few seconds,
//! sooner in a band round the patch's edge, so nothing reflects off the
//! edge. Which cells are water is surveyed from the world a few rows a
//! tick, so the patch keeps up with water that ran and bricks placed.
//!
//! The server runs a patch per player and floats bodies on it as on the
//! swell; clients run their own around the camera, fed the same
//! disturbances (`ServerMsg::Waves`) and their own splashes, and draw it.
//! Gentle for now; `strength` takes the waters' roughness
//! (`swell::roughness`) so rougher waters can make more of it.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::swell::GRAVITY;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, UNITS_PER_STUD};
use brickstead_common::section::Section;
use brickstead_common::water::{COLS, Fluid, Q};
use brickstead_common::world::World;
use glam::IVec3;

/// A cell, in units (2 × 2 studs).
pub const CELL: i64 = 20;
/// Cells along a side: 32 m (`WAVE_SIDE` in parts/sea.wgsl too).
pub const SIDE: usize = 160;
/// The fastest waves go (units a second), however deep the water.
pub const SPEED: f64 = 150.0;
/// Water shallower than this (units) is a wall to waves.
pub const MIN_DEPTH: i64 = 4;
/// How quickly waves die down everywhere, and at most in the band round
/// the edge (per second), and how wide that band is (cells).
const DAMPING: f64 = 0.35;
const EDGE_DAMPING: f64 = 6.0;
const EDGE: usize = 16;
/// A pull back to rest (per second squared), so the surface doesn't stay
/// raised where water was pushed and nothing moved it on.
const RESTORE: f64 = 0.6;
/// How far (units) the surface can be raised or lowered at most, on
/// waters of roughness 1.
pub const MOST: f64 = 8.0;
/// How much a body moving in the water raises it: units of height per
/// unit of how much deeper over the cell it reaches into the water.
pub const GAIN: f64 = 0.7;
/// Cells surveyed a tick.
const SURVEY: usize = 320;
/// How far (cells) the player strays from the patch's middle before it
/// moves after them.
const SLACK: i64 = 16;
/// Below this (units, and units a second) the patch is at rest.
const STILL: f32 = 0.01;

/// How strongly the water moves for `roughness` (`swell::roughness`):
/// gentle at 1.
pub fn strength(roughness: f64) -> f64 {
    // (Rough waters have waves enough of their own.)
    1.0 + 0.2 * (roughness - 1.0)
}

/// The cell (x, z) a point (units) is in.
pub fn cell_of(x: f64, z: f64) -> (i64, i64) {
    (
        (x / CELL as f64).floor() as i64,
        (z / CELL as f64).floor() as i64,
    )
}

pub struct Patch {
    /// The cell at the patch's corner (index 0).
    origin: (i64, i64),
    /// The surface over its rest (units) and how fast it rises (units a
    /// second).
    h: Vec<f32>,
    v: Vec<f32>,
    /// Per cell, (wave speed / cell)², 0 for a wall.
    c2: Vec<f32>,
    /// How much of the waves is left after a second, by how far a cell
    /// is from the edge.
    keep: [f32; EDGE + 1],
    /// Cells still to survey (world cells), and the next row of the
    /// sweep that keeps surveying them all.
    stale: VecDeque<(i64, i64)>,
    sweep: usize,
    /// The cells to survey in this tick, by columns of sections, and the
    /// water of those.
    asked: Vec<(Waters, Vec<(i64, i64)>)>,
    /// The height (units) the patch looks for water around.
    y: i64,
    /// `strength` of the waters here.
    pub strength: f64,
    still: bool,
}

impl Patch {
    /// A patch round `(x, y, z)`, all of it still to survey.
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        let (cx, cz) = cell_of(x, z);
        let half = SIDE as i64 / 2;
        let mut p = Self {
            origin: (cx - half, cz - half),
            h: vec![0.0; SIDE * SIDE],
            v: vec![0.0; SIDE * SIDE],
            c2: vec![0.0; SIDE * SIDE],
            keep: std::array::from_fn(|d| {
                let t = 1.0 - d as f64 / EDGE as f64;
                (-(DAMPING + EDGE_DAMPING * t * t)).exp() as f32
            }),
            stale: VecDeque::new(),
            sweep: 0,
            asked: Vec::new(),
            y: y.floor() as i64,
            strength: 1.0,
            still: true,
        };
        // Rows from the middle out, so what's near is ready first.
        for k in 0..SIDE as i64 {
            let row = half + if k % 2 == 0 { k / 2 } else { -(k + 1) / 2 };
            if (0..SIDE as i64).contains(&row) {
                p.stale_row(row as usize);
            }
        }
        p
    }

    fn stale_row(&mut self, row: usize) {
        let (ox, oz) = self.origin;
        for x in 0..SIDE as i64 {
            self.stale.push_back((ox + x, oz + row as i64));
        }
    }

    /// The world cell at the patch's corner, in units.
    pub fn corner(&self) -> (f64, f64) {
        ((self.origin.0 * CELL) as f64, (self.origin.1 * CELL) as f64)
    }

    /// Index of world cell (x, z), if it's in the patch.
    fn index(&self, x: i64, z: i64) -> Option<usize> {
        let (i, j) = (x - self.origin.0, z - self.origin.1);
        let n = SIDE as i64;
        ((0..n).contains(&i) && (0..n).contains(&j)).then(|| (j * n + i) as usize)
    }

    /// Keep up with a player at `(x, y, z)`: move the patch after them if
    /// they've strayed from its middle (what it held stays where it was in
    /// the world; what comes in is still and still to survey), then survey
    /// some cells of `world`.
    pub fn follow(&mut self, world: &World, x: f64, y: f64, z: f64) {
        self.ask(world, x, y, z);
        self.look();
    }

    /// The same, but for the surveying, which `look` does.
    pub fn ask(&mut self, world: &World, x: f64, y: f64, z: f64) {
        self.y = y.floor() as i64;
        let (cx, cz) = cell_of(x, z);
        let half = SIDE as i64 / 2;
        let (dx, dz) = (cx - half - self.origin.0, cz - half - self.origin.1);
        if dx.abs() > SLACK || dz.abs() > SLACK {
            self.shift(dx, dz);
        }
        for _ in 0..SURVEY {
            let Some((x, z)) = self.stale.pop_front() else {
                // Round again.
                self.stale_row(self.sweep);
                self.sweep = (self.sweep + 1) % SIDE;
                continue;
            };
            if self.index(x, z).is_none() {
                continue;
            }
            // (A row goes through few columns of sections.)
            let of = Waters::column(x, z);
            match self.asked.last_mut() {
                Some((waters, cells)) if waters.of == of => cells.push((x, z)),
                _ => {
                    let waters = Waters::of(world, of, self.y);
                    self.asked.push((waters, vec![(x, z)]));
                }
            }
        }
    }

    /// Survey what `ask` found is next. It has all it needs for that with it,
    /// so any thread can: with many players it's a good part of a server's
    /// tick.
    pub fn look(&mut self) {
        for (waters, cells) in std::mem::take(&mut self.asked) {
            for (x, z) in cells {
                let Some(i) = self.index(x, z) else {
                    continue;
                };
                self.c2[i] = waters.survey(x, z);
                if self.c2[i] == 0.0 {
                    self.h[i] = 0.0;
                    self.v[i] = 0.0;
                }
            }
        }
    }

    fn shift(&mut self, dx: i64, dz: i64) {
        let n = SIDE as i64;
        let old = (
            self.origin,
            std::mem::take(&mut self.h),
            std::mem::take(&mut self.v),
            std::mem::take(&mut self.c2),
        );
        self.origin = (self.origin.0 + dx, self.origin.1 + dz);
        self.h = vec![0.0; SIDE * SIDE];
        self.v = vec![0.0; SIDE * SIDE];
        self.c2 = vec![0.0; SIDE * SIDE];
        let ((ox, oz), h, v, c2) = old;
        for j in 0..n {
            for i in 0..n {
                let (x, z) = (self.origin.0 + i, self.origin.1 + j);
                let (oi, oj) = (x - ox, z - oz);
                let k = (j * n + i) as usize;
                if (0..n).contains(&oi) && (0..n).contains(&oj) {
                    let o = (oj * n + oi) as usize;
                    (self.h[k], self.v[k], self.c2[k]) = (h[o], v[o], c2[o]);
                } else {
                    self.stale.push_back((x, z));
                }
            }
        }
    }

    /// Raise the surface of world cell (x, z) by `dh` units (if it's in
    /// the patch and water).
    pub fn push(&mut self, x: i64, z: i64, dh: f64) {
        if let Some(i) = self.index(x, z)
            && self.c2[i] > 0.0
        {
            let most = (MOST * self.strength) as f32;
            self.h[i] = (self.h[i] + dh as f32).clamp(-most, most);
            self.still = false;
        }
    }

    /// Throw the water up round (x, z) (units), over `radius` units, by
    /// at most `height`.
    pub fn splash(&mut self, x: f64, z: f64, radius: f64, height: f64) {
        let c = CELL as f64;
        let r = (radius / c).ceil() as i64;
        let (cx, cz) = cell_of(x, z);
        for gz in cz - r..=cz + r {
            for gx in cx - r..=cx + r {
                let (mx, mz) = ((gx as f64 + 0.5) * c - x, (gz as f64 + 0.5) * c - z);
                let d = (mx * mx + mz * mz).sqrt() / radius.max(1.0);
                if d < 1.0 {
                    let w = 1.0 - d * d;
                    self.push(gx, gz, height * w * w);
                }
            }
        }
    }

    /// Whether nothing's moving.
    pub fn still(&self) -> bool {
        self.still
    }

    /// Run the waves on by `dt` seconds (a tick: at most about a tenth of
    /// a second keeps it stable).
    pub fn step(&mut self, dt: f64) {
        if self.still {
            return;
        }
        let n = SIDE;
        let dtf = dt as f32;
        let restore = (RESTORE * dt) as f32;
        // (By how far the row is from the edge, and the cell along it.)
        let keep = self.keep.map(|k| k.powf(dtf));
        let along = |e: usize| std::array::from_fn(|i| keep[e.min(i).min(n - 1 - i)]);
        let keep: [[f32; SIDE]; EDGE + 1] = std::array::from_fn(along);
        // The heights, and how fast waves go, in the row before, this and the
        // next: past the patch it's water at rest. (All of known length, and
        // nothing but sums and choices, so the compiler does many at once.)
        type Row = ([f32; SIDE + 2], [f32; SIDE + 2]);
        let row = |j: Option<usize>| -> Row {
            let (mut h, mut c2) = ([0.0; SIDE + 2], [1.0; SIDE + 2]);
            if let Some(j) = j.filter(|j| *j < n) {
                h[1..=n].copy_from_slice(&self.h[j * n..][..n]);
                c2[1..=n].copy_from_slice(&self.c2[j * n..][..n]);
            }
            (h, c2)
        };
        let (mut before, mut here) = (row(None), row(Some(0)));
        for (j, v) in self.v.chunks_exact_mut(n).enumerate() {
            let after = row(Some(j + 1));
            let v: &mut [f32; SIDE] = v.try_into().expect("a row");
            if here.1[1..=n].iter().any(|c2| *c2 > 0.0) {
                let keep = &keep[j.min(n - 1 - j).min(EDGE)];
                for i in 0..SIDE {
                    let (h0, c2) = (here.0[i + 1], here.1[i + 1]);
                    // A wall's side is as high as this one: waves reflect off
                    // it. Nine points, so rings spread the same way round.
                    let at = |of: &Row, i: usize| if of.1[i] > 0.0 { of.0[i] } else { h0 };
                    let beside =
                        at(&here, i) + at(&here, i + 2) + at(&before, i + 1) + at(&after, i + 1);
                    let lap = (4.0 * beside
                        + at(&before, i)
                        + at(&before, i + 2)
                        + at(&after, i)
                        + at(&after, i + 2)
                        - 20.0 * h0)
                        / 6.0;
                    let on = (v[i] + dtf * c2 * lap - restore * h0) * keep[i];
                    v[i] = if c2 > 0.0 { on } else { v[i] };
                }
            }
            (before, here) = (here, after);
        }
        let most = (MOST * self.strength) as f32;
        let mut moving = 0;
        for (h, v) in self.h.iter_mut().zip(&self.v) {
            *h = (*h + dtf * v).max(-most).min(most);
            moving |= (h.abs() > STILL) as u32 | (v.abs() > STILL) as u32;
        }
        if moving == 0 {
            self.h.fill(0.0);
            self.v.fill(0.0);
            self.still = true;
        }
    }

    /// The height at cell index (i, j) (0 outside or for a wall), faded
    /// out towards the edge.
    fn cell_h(&self, i: i64, j: i64) -> f32 {
        let n = SIDE as i64;
        if !(0..n).contains(&i) || !(0..n).contains(&j) {
            return 0.0;
        }
        let e = i.min(n - 1 - i).min(j).min(n - 1 - j) as f32;
        self.h[(j * n + i) as usize] * (e / (EDGE / 2) as f32).min(1.0)
    }

    /// How far (units) the waves raise the surface at (x, z): between the
    /// cells' middles, interpolated; nothing off the patch.
    pub fn height(&self, x: f64, z: f64) -> f64 {
        if self.still {
            return 0.0;
        }
        let c = CELL as f64;
        let (fx, fz) = (
            x / c - 0.5 - self.origin.0 as f64,
            z / c - 0.5 - self.origin.1 as f64,
        );
        let (i, j) = (fx.floor(), fz.floor());
        let (tx, tz) = ((fx - i) as f32, (fz - j) as f32);
        let (i, j) = (i as i64, j as i64);
        let a = self.cell_h(i, j) * (1.0 - tx) + self.cell_h(i + 1, j) * tx;
        let b = self.cell_h(i, j + 1) * (1.0 - tx) + self.cell_h(i + 1, j + 1) * tx;
        (a * (1.0 - tz) + b * tz) as f64
    }

    /// Whether the water at (x, z) is moving noticeably.
    pub fn moving(&self, x: f64, z: f64) -> bool {
        let (cx, cz) = cell_of(x, z);
        self.index(cx, cz)
            .is_some_and(|k| self.h[k].abs() > 0.2 || self.v[k].abs() > 1.0)
    }

    /// The waves' energy (for tests): their speeds and the surface's
    /// slopes squared.
    pub fn energy(&self) -> f64 {
        let n = SIDE;
        let mut e = 0.0;
        for j in 0..n {
            for i in 0..n {
                let k = j * n + i;
                let c2 = self.c2[k] as f64;
                if c2 == 0.0 {
                    continue;
                }
                let h = self.h[k] as f64;
                e += (self.v[k] as f64).powi(2) + RESTORE * h * h;
                for k2 in [(i + 1 < n).then_some(k + 1), (j + 1 < n).then_some(k + n)]
                    .into_iter()
                    .flatten()
                {
                    if self.c2[k2] > 0.0 {
                        e += c2 * (h - self.h[k2] as f64).powi(2);
                    }
                }
            }
        }
        e
    }

    /// For drawing, per cell (rows along z): the height, the height
    /// smoothed over the cells round it (for coarse geometry) and its
    /// slope along x and z; all faded out towards the edge.
    pub fn texels(&self, out: &mut Vec<[f32; 4]>) {
        out.clear();
        let n = SIDE as i64;
        let c = CELL as f32;
        for j in 0..n {
            for i in 0..n {
                let h = self.cell_h(i, j);
                let wall = self.c2[(j * n + i) as usize] == 0.0;
                if wall || self.still {
                    out.push([0.0; 4]);
                    continue;
                }
                // Walls as high as this: no slope into them.
                let at = |a: i64, b: i64| {
                    let inside = (0..n).contains(&a) && (0..n).contains(&b);
                    if inside && self.c2[(b * n + a) as usize] == 0.0 {
                        h
                    } else {
                        self.cell_h(a, b)
                    }
                };
                let sx = (at(i + 1, j) - at(i - 1, j)) / (2.0 * c);
                let sz = (at(i, j + 1) - at(i, j - 1)) / (2.0 * c);
                let mut smooth = 0.0;
                for (dj, wj) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                    for (di, wi) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                        smooth += self.cell_h(i + di, j + dj) * wi * wj;
                    }
                }
                out.push([h, smooth / 16.0, sx, sz]);
            }
        }
    }
}

/// Stud columns along a cell's side, and along a section's.
const PER: i64 = CELL / UNITS_PER_STUD as i64;
const ALONG: i64 = COLS as i64;
/// How high a section is, as water has it.
const HIGH: i64 = SECTION_SIZE as i64 * Q;
/// Sections over one another that what's looked through can be in.
const SECTIONS: usize = 800 / SECTION_SIZE as usize + 2;

/// The water of a column of sections, from a little above some height down,
/// to survey the cells in it. (A cell is all in one column.)
struct Waters {
    of: (i64, i64),
    lo: i64,
    hi: i64,
    /// Where each section's starts, from the top down: those with any.
    sections: [Option<(i64, Arc<Section>)>; SECTIONS],
}

impl Waters {
    /// The column of sections world cell (x, z) is in.
    fn column(x: i64, z: i64) -> (i64, i64) {
        ((x * PER).div_euclid(ALONG), (z * PER).div_euclid(ALONG))
    }

    fn of(world: &World, of: (i64, i64), y: i64) -> Self {
        let (lo, hi) = ((y - 600) * Q, (y + 200) * Q);
        let at = |sy: i64| {
            let pos = SectionPos(IVec3::new(of.0 as i32, sy as i32, of.1 as i32));
            let section = world.section_arc(pos)?;
            (!section.water().is_empty()).then(|| (sy * HIGH, section.clone()))
        };
        let (first, last) = (lo.div_euclid(HIGH), (hi - 1).div_euclid(HIGH));
        let mut sections = [const { None }; SECTIONS];
        for (k, sy) in (first..=last).rev().enumerate() {
            sections[k] = at(sy);
        }
        Self {
            of,
            lo,
            hi,
            sections,
        }
    }

    /// World cell (x, z)'s (wave speed / cell)²: 0 unless each of its stud
    /// columns is wet to within a unit of the same top, at least `MIN_DEPTH`
    /// deep.
    fn survey(&self, x: i64, z: i64) -> f32 {
        if self.sections.iter().all(Option::is_none) {
            return 0.0;
        }
        let (mut lo_top, mut hi_top, mut depth) = (i64::MAX, i64::MIN, i64::MAX);
        for k in 0..PER * PER {
            let cx = (x * PER + k % PER).rem_euclid(ALONG) as usize;
            let cz = (z * PER + k / PER).rem_euclid(ALONG) as usize;
            // The topmost water, and how far down it's wet without a break.
            let mut wet: Option<(i64, i64)> = None;
            'down: for (base, section) in self.sections.iter().flatten() {
                for sp in section.water().column(cx, cz).iter().rev() {
                    let a = (base + sp.lo as i64).max(self.lo);
                    let b = (base + sp.hi as i64).min(self.hi);
                    if b <= a || sp.fluid != Fluid::Water {
                        continue;
                    }
                    wet = match wet {
                        None => Some((a, b)),
                        Some((bottom, top)) if b >= bottom => Some((a, top)),
                        _ => break 'down,
                    };
                }
            }
            let Some((bottom, top)) = wet else {
                return 0.0;
            };
            lo_top = lo_top.min(top);
            hi_top = hi_top.max(top);
            depth = depth.min(top - bottom);
        }
        if hi_top - lo_top > Q || depth < MIN_DEPTH * Q {
            return 0.0;
        }
        let speed = (GRAVITY * depth as f64 / Q as f64).sqrt().min(SPEED);
        (speed * speed / (CELL * CELL) as f64) as f32
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::protocol::Push;

    use super::*;

    /// What a cell's surveyed as is by the topmost water of each of its stud
    /// columns, whatever sections and gaps that goes through.
    #[test]
    fn a_cell_is_water_by_what_is_topmost_in_its_columns() {
        let mut world = World::new();
        let per = CELL / UNITS_PER_STUD as i64;
        let mut n = 7u64;
        let mut some = |of: u64| {
            n = crate::noise::mix(n);
            (n % of) as i64
        };
        for x in -40..40 {
            // Two spans, now and then touching, and mostly alike in a cell.
            let mid = -200 + 10 * i64::div_euclid(x, per);
            for z in 0..per {
                let gap = some(3) * some(2) * 5;
                let deep = 5 + some(2) * 400;
                let under = ((mid - gap - deep) * Q, (mid - gap) * Q, true);
                let over = (mid * Q, (mid + 1 + some(12) / 11) * Q, false);
                world.set_water(x, z, -1000 * Q, 1000 * Q, &[under, over]);
            }
        }
        let mut waters = 0;
        for x in -21..21 {
            for y in [-500, -200, 0, 300] {
                let tops = (0..per * per).map(|k| {
                    let (sx, sz) = (x * per + k % per, k / per);
                    let spans = world.water_spans(sx, sz, (y - 600) * Q, (y + 200) * Q);
                    let &(mut bottom, top, _) = spans.last()?;
                    for s in spans.iter().rev().skip(1) {
                        if s.1 < bottom {
                            break;
                        }
                        bottom = s.0;
                    }
                    Some((bottom, top))
                });
                let is = tops.collect::<Option<Vec<_>>>().map_or(0.0, |t| {
                    let lo = t.iter().map(|t| t.1).min().unwrap();
                    let hi = t.iter().map(|t| t.1).max().unwrap();
                    let depth = t.iter().map(|t| t.1 - t.0).min().unwrap();
                    if hi - lo > Q || depth < MIN_DEPTH * Q {
                        return 0.0;
                    }
                    let speed = (GRAVITY * depth as f64 / Q as f64).sqrt().min(SPEED);
                    (speed * speed / (CELL * CELL) as f64) as f32
                });
                let column = Waters::of(&world, Waters::column(x, 0), y);
                assert_eq!(column.survey(x, 0), is, "at {x}, looking from {y}");
                waters += (is > 0.0) as usize;
            }
        }
        assert!((5..160).contains(&waters), "{waters}");
    }

    /// A patch of open water, walls where `wall` says (cell index).
    fn open(wall: impl Fn(i64, i64) -> bool) -> Patch {
        let mut p = Patch::new(0.0, 0.0, 0.0);
        p.stale.clear();
        let n = SIDE as i64;
        let c2 = (SPEED * SPEED / (CELL * CELL) as f64) as f32;
        for j in 0..n {
            for i in 0..n {
                p.c2[(j * n + i) as usize] = if wall(i, j) { 0.0 } else { c2 };
            }
        }
        p
    }

    const DT: f64 = 1.0 / 30.0;

    /// Left alone, the waves die down and the patch comes to rest.
    #[test]
    fn waves_die_down() {
        let mut p = open(|_, _| false);
        p.splash(0.0, 0.0, 60.0, 6.0);
        let start = p.energy();
        assert!(start > 0.0);
        // Second by second it only ever loses energy.
        let mut last = start;
        let mut most_h: f64 = 0.0;
        for t in 1..=30 * 60 {
            p.step(DT);
            if t % 30 == 0 {
                let e = p.energy();
                assert!(e < last || e == 0.0, "second {}: {e} after {last}", t / 30);
                assert!(
                    t < 30 * 10 || e < start * 0.1,
                    "{e} of {start} after {} s",
                    t / 30
                );
                last = e;
            }
            for x in -20..20 {
                most_h = most_h.max(p.height(x as f64 * 10.0, 35.0).abs());
            }
        }
        assert!(most_h <= MOST, "{most_h}");
        assert!(p.still(), "at rest after a minute: {}", p.energy());
        assert_eq!(p.height(0.0, 0.0), 0.0);
    }

    /// What a step makes of how fast the surface rises, a cell at a time.
    fn plainly(p: &mut Patch, dt: f64) {
        let n = SIDE;
        let dtf = dt as f32;
        let restore = (RESTORE * dt) as f32;
        let keep = p.keep.map(|k| k.powf(dtf));
        for j in 0..n {
            let ej = j.min(n - 1 - j);
            for i in 0..n {
                let k = j * n + i;
                let c2 = p.c2[k];
                if c2 == 0.0 {
                    continue;
                }
                let h0 = p.h[k];
                // A wall's side is as high as this one: waves reflect off
                // it. Past the patch, the water's at rest. Nine points, so
                // rings spread the same way round.
                let at = |di: isize, dj: isize| {
                    let (a, b) = (i as isize + di, j as isize + dj);
                    if a < 0 || b < 0 || a >= n as isize || b >= n as isize {
                        return 0.0;
                    }
                    let k2 = b as usize * n + a as usize;
                    if p.c2[k2] > 0.0 { p.h[k2] } else { h0 }
                };
                let lap = (4.0 * (at(-1, 0) + at(1, 0) + at(0, -1) + at(0, 1))
                    + at(-1, -1)
                    + at(1, -1)
                    + at(-1, 1)
                    + at(1, 1)
                    - 20.0 * h0)
                    / 6.0;
                let e = ej.min(i.min(n - 1 - i)).min(EDGE);
                let v = (p.v[k] + dtf * c2 * lap - restore * h0) * keep[e];
                p.v[k] = v;
            }
        }
    }

    /// Steps come out the same to the last bit as worked out cell by cell,
    /// with walls and at the edges too.
    #[test]
    fn steps_are_as_worked_out_cell_by_cell() {
        let mut p = open(|i, j| (i * 7 + j * 3) % 11 == 0 || (60..70).contains(&j));
        for at in [-1590.0, -700.0, 0.0, 800.0, 1590.0] {
            p.splash(at, at, 90.0, 6.0);
            p.splash(-at, at, 60.0, -4.0);
        }
        for t in 0..90 {
            let mut q = open(|_, _| true);
            (q.h, q.v, q.c2) = (p.h.clone(), p.v.clone(), p.c2.clone());
            plainly(&mut q, DT);
            p.step(DT);
            let bits = |v: &[f32]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
            assert!(bits(&p.v) == bits(&q.v), "after {t}");
        }
        assert!(!p.still());
    }

    /// What a step and a tick's surveying cost.
    #[test]
    #[ignore = "a measurement"]
    fn what_waves_cost() {
        let mut p = open(|_, _| false);
        p.splash(0.0, 0.0, 300.0, 8.0);
        let time = |what: &str, each: &mut dyn FnMut()| {
            let since = std::time::Instant::now();
            (0..300).for_each(|_| each());
            println!("{what}: {:?}", since.elapsed() / 300);
        };
        let mut q = open(|_, _| false);
        q.splash(0.0, 0.0, 300.0, 8.0);
        time("half of a step, cell by cell", &mut || plainly(&mut q, 0.0));
        time("a step", &mut || p.step(0.001));
        let mut world = World::new();
        time("surveying where there's nothing", &mut || {
            p.follow(&world, 0.0, 0.0, 0.0)
        });
        for (x, z) in (-200..200).flat_map(|x| (-200..200).map(move |z| (x, z))) {
            world.set_water(x, z, -300 * Q, 0, &[(-300 * Q, 0, true)]);
        }
        time("surveying a sea", &mut || p.follow(&world, 0.0, 0.0, 0.0));
    }

    /// A splash spreads out as a ring at the waves' speed, the same way
    /// round.
    #[test]
    fn a_splash_spreads_as_a_ring() {
        let mut p = open(|_, _| false);
        p.splash(10.0, 10.0, 40.0, 6.0);
        // One second on, the ring is about SPEED out.
        for _ in 0..30 {
            p.step(DT);
        }
        let ring = |dx: f64, dz: f64| {
            (1..40)
                .map(|r| {
                    let r = r as f64 * 10.0;
                    (r, p.height(10.0 + dx * r, 10.0 + dz * r))
                })
                .fold((0.0, 0.0f64), |a, (r, h)| if h > a.1 { (r, h) } else { a })
        };
        let (east, north, diag) = (ring(1.0, 0.0), ring(0.0, 1.0), {
            let d = std::f64::consts::FRAC_1_SQRT_2;
            ring(d, d)
        });
        eprintln!("crest at {east:?} {north:?} {diag:?}");
        for (r, h) in [east, north, diag] {
            assert!((r - SPEED).abs() < 50.0, "crest at {r}");
            assert!(h > 0.05, "crest {h}");
        }
        assert!((east.1 - north.1).abs() < 0.2 * east.1);
        assert!((east.1 - diag.1).abs() < 0.35 * east.1, "{east:?} {diag:?}");
    }

    /// A wall stops waves: nothing gets through, and what reaches it comes
    /// back.
    #[test]
    fn walls_stop_and_reflect_waves() {
        let n = SIDE as i64;
        // A wall across the patch, 15 cells east of the middle.
        let wall_at = n / 2 + 15;
        let mut walled = open(|i, _| i == wall_at);
        let mut free = open(|_, _| false);
        for p in [&mut walled, &mut free] {
            p.splash(10.0, 10.0, 40.0, 6.0);
        }
        // Long enough for the ring to reach the wall and come back some.
        let mut beyond: f64 = 0.0;
        for _ in 0..90 {
            walled.step(DT);
            free.step(DT);
            for z in -10..10 {
                beyond = beyond.max(
                    walled
                        .height(((wall_at - n / 2) * CELL + 40) as f64, z as f64 * 20.0)
                        .abs(),
                );
            }
        }
        assert_eq!(beyond, 0.0, "nothing past the wall");
        // Between the splash and the wall, the echo makes it differ from
        // open water.
        let x = (10 * CELL) as f64;
        let diff = (walled.height(x, 10.0) - free.height(x, 10.0)).abs();
        assert!(diff > 0.02, "reflected: {diff}");
    }

    /// Pushes go out and back over the wire as they were, to a 64th.
    #[test]
    fn pushes_round_trip() {
        let p = Push::new(-3, 7, -1.234);
        assert_eq!((p.x, p.z), (-3, 7));
        assert!((p.height() + 1.234).abs() < 1.0 / 128.0);
    }
}
