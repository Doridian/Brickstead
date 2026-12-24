//! What a city makes of one stud column: runs of bricks, water and air over
//! each other, painted one over the other; and the sums the shapes are made
//! of (no sines: they differ from machine to machine).

use super::super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuff {
    /// Built: it falls when what holds it goes.
    Brick(Colour),
    /// Part of the ground: paving, walls round terraces, leaves.
    Ground(Colour),
    Water,
    /// Nothing, not even the ground.
    Air,
}

/// Runs from, up to (units): none in another.
#[derive(Default)]
pub struct Stack {
    pub runs: Vec<(i64, i64, Stuff)>,
    /// As seen from afar: buildings are solid, without what's inside.
    pub far: bool,
}

impl Stack {
    pub fn far() -> Self {
        Self {
            far: true,
            ..Self::default()
        }
    }

    pub(super) fn put(&mut self, lo: i64, hi: i64, what: Stuff) {
        if lo >= hi {
            return;
        }
        for k in (0..self.runs.len()).rev() {
            let (a, b, was) = self.runs[k];
            if b <= lo || a >= hi {
                continue;
            }
            self.runs.swap_remove(k);
            if a < lo {
                self.runs.push((a, lo, was));
            }
            if b > hi {
                self.runs.push((hi, b, was));
            }
        }
        self.runs.push((lo, hi, what));
    }

    pub(super) fn fill(&mut self, lo: i64, hi: i64, c: Colour) {
        self.put(lo, hi, Stuff::Brick(c));
    }

    pub(super) fn lay(&mut self, lo: i64, hi: i64, c: Colour) {
        self.put(lo, hi, Stuff::Ground(c));
    }

    pub(super) fn clear(&mut self, lo: i64, hi: i64) {
        self.put(lo, hi, Stuff::Air);
    }

    /// From `lo` to `hi`, `step` by `step`, what `f` says is at each height.
    pub(super) fn by(
        &mut self,
        (lo, hi): (i64, i64),
        step: i64,
        f: impl Fn(i64) -> Option<Colour>,
    ) {
        let (mut from, mut was) = (lo, None);
        for y in (lo..hi).step_by(step as usize).chain([hi]) {
            let now = if y < hi { f(y) } else { None };
            if now != was {
                if let Some(c) = was {
                    self.fill(from, y, c);
                }
                (from, was) = (y, now);
            }
        }
    }
}

/// Where `v` is round the middle, in turns: 0 along x, on towards z, to 1.
/// (Within 0.1 % of a turn.)
pub(super) fn turns(v: DVec2) -> f64 {
    let a = v.abs();
    let t = a.min_element() / a.max_element().max(1e-9);
    let eighth = t * (std::f64::consts::FRAC_PI_4 + 0.273 * (1.0 - t)) / std::f64::consts::TAU;
    let quarter = if a.x >= a.y { eighth } else { 0.25 - eighth };
    match (v.x >= 0.0, v.y >= 0.0) {
        (true, true) => quarter,
        (false, true) => 0.5 - quarter,
        (false, false) => 0.5 + quarter,
        (true, false) => 1.0 - quarter,
    }
}

/// Of `n` places evenly round a ring of radius `r`: how far (units, along
/// the ring) one that's at `turn` is from the nearest, before or after it.
pub(super) fn off_nearest(turn: f64, n: f64, r: f64) -> f64 {
    ((turn * n + 0.5).fract() - 0.5) * std::f64::consts::TAU * r / n
}

/// How high a ball `r` round is, `far` from its middle.
pub(super) fn ball(r: f64, far: f64) -> f64 {
    (r * r - far * far).max(0.0).sqrt()
}
