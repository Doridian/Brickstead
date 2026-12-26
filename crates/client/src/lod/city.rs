//! Heavenly cities from afar: by columns finer than the cells of the island
//! they're on, asked of the same plan their bricks are laid by, so towers
//! stay slender and domes round.

use brickstead_common::colour::{TURF, WATER, WHITE};
use brickstead_worldgen::realms::{Built, Stack, Stuff};

use super::*;

/// A run of one colour: from, to, colour.
type Run = (i32, i32, u16);

/// The columns of a node, `n` a side, with a border of one all round.
pub(super) struct Columns {
    n: i32,
    all: Vec<Vec<Run>>,
}

/// Faces of one plane and colour that can be drawn as one: which way they
/// face, where the plane is, the colour, and from and to along the one side.
type Strip = (u32, i32, u16, i32, i32);

impl Columns {
    /// What's built in the node from (ox, oz), in columns `unit` wide.
    pub fn new(built: &Built, (ox, oz): (i64, i64), unit: i64, n: i32) -> Self {
        let side = n as i64 + 2;
        let mut stack = Stack::far();
        let all = (0..side * side)
            .map(|k| {
                let at = |o: i64, i: i64| o + (i - 1) * unit + unit / 2;
                built.far(at(ox, k % side), at(oz, k / side), &mut stack);
                runs(&mut stack, unit)
            })
            .collect();
        Self { n, all }
    }

    pub fn lowest(&self) -> Option<i32> {
        self.all.iter().flatten().map(|r| r.0).min()
    }

    fn at(&self, i: i32, j: i32) -> &[Run] {
        &self.all[((j + 1) * (self.n + 2) + i + 1) as usize]
    }

    /// Their faces, `base` (in units) being the node's bottom.
    pub fn faces(&self, base: i32, quads: &mut Vec<Quad>) {
        let mut strips: Vec<(Strip, i32)> = Vec::new();
        for j in 0..self.n {
            for i in 0..self.n {
                let here = self.at(i, j);
                for (k, &(lo, hi, c)) in here.iter().enumerate() {
                    if here.get(k + 1).is_none_or(|r| r.0 > hi) {
                        strips.push(((2, hi, c, i, i + 1), j));
                    }
                    if k == 0 || here[k - 1].1 < lo {
                        strips.push(((3, lo, c, i, i + 1), j));
                    }
                }
                for (dx, dz, face) in [(1, 0, 0u32), (-1, 0, 1), (0, 1, 4), (0, -1, 5)] {
                    let beside = self.at(i + dx, j + dz);
                    let (plane, along) = if dx != 0 {
                        (i + dx.max(0), j)
                    } else {
                        (j + dz.max(0), i)
                    };
                    for &(lo, hi, c) in here {
                        let mut from = lo;
                        for &(a, b, _) in beside.iter().filter(|r| r.1 > lo && r.0 < hi) {
                            if a > from {
                                strips.push(((face, plane, c, from, a), along));
                            }
                            from = b;
                        }
                        if from < hi {
                            strips.push(((face, plane, c, from, hi), along));
                        }
                    }
                }
            }
        }
        // Tops and undersides along x first, then all of them along the
        // other way.
        strips.sort_unstable_by_key(|&((f, p, c, a, b), s)| (f, p, c, s, a, b));
        strips.dedup_by(|b, a| {
            let ((f, p, c, _, end), s) = *a;
            let flat = f == 2 || f == 3;
            let on = flat && (b.0.0, b.0.1, b.0.2, b.0.3, b.1) == (f, p, c, end, s);
            if on {
                a.0.4 = b.0.4;
            }
            on
        });
        strips.sort_unstable();
        let mut strips = strips.into_iter().peekable();
        while let Some((strip, from)) = strips.next() {
            let mut to = from + 1;
            while strips.next_if_eq(&(strip, to)).is_some() {
                to += 1;
            }
            let (face, plane, c, a, b) = strip;
            let (at, u, v) = match face {
                2 | 3 => ([a, plane - base, from], to - from, b - a),
                0 | 1 => ([plane, a - base, from], b - a, to - from),
                _ => ([from, a - base, plane], to - from, b - a),
            };
            put(quads, at, u, v, face, c);
        }
    }
}

/// A column's runs in units, from the lowest up.
fn runs(stack: &mut Stack, unit: i64) -> Vec<Run> {
    stack.runs.retain(|r| r.2 != Stuff::Air);
    stack.runs.sort_unstable_by_key(|r| r.0);
    let mut out: Vec<Run> = Vec::new();
    let mut end = i64::MIN;
    for &(lo, hi, what) in &stack.runs {
        let part = |y: i64| (y + unit / 2).div_euclid(unit) as i32;
        let last = out.last().map_or(i32::MIN, |r| r.1);
        let from = part(lo).max(last);
        let mut to = part(hi);
        // (What's thin and by itself is still there.)
        if to <= from && lo > end {
            to = from + 1;
        }
        end = hi;
        if to <= from {
            continue;
        }
        let c = match what {
            Stuff::Brick(c) | Stuff::Ground(c) => c.0,
            // (Falling, it's all foam.)
            Stuff::Water if hi - lo > 60 => WHITE.0,
            Stuff::Water => WATER.0,
            Stuff::Air => TURF.0,
        };
        match out.last_mut() {
            Some(r) if r.1 == from && r.2 == c => r.1 = to,
            _ => out.push((from, to, c)),
        }
    }
    out
}
