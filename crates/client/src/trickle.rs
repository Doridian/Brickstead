//! Water that trickles, drawn as if it ran on. What runs thin goes from cell
//! to cell in drops (`flow.rs` in the server): a cell it runs through is wet,
//! dry and wet again many times a second. Drawn as it is, a brook flickers
//! from end to end, and a cascade's surface jumps up and down. So a cell that has come back after running dry is known
//! to have water running through it, and stays as wet as it was until none
//! has come for `RUNS_ON`. One that runs dry for good the first time does so
//! at once, as a pool that's let out does.
//!
//! Measured on a brook down a cave with a cascade in it, 2300 corners of its
//! surface: of those, 56 jumped (by over 5 units) each time the server told of
//! it and 54 came or went; held so it's 5 and 3, and a ninth as many columns
//! are drawn anew.

use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::Map;
use brickstead_common::water::{CELL, COLS, Fluid, Span, normalise};

/// How long (seconds) after the last drop a cell is still drawn wet. Of the
/// gaps between two in a brook down a cave, 97 in 100 are under 0.7 s and
/// 99 under 1.4.
const RUNS_ON: f64 = 1.5;
/// Cells where nothing has changed for this long aren't kept any more.
const FORGOTTEN: f64 = 6.0;
/// How often (seconds) it's looked for what has stopped.
const LOOKS: f64 = 0.2;

/// A cell whose water comes and goes.
#[derive(Clone, Copy, Debug)]
struct Cell {
    /// Its layer in the section.
    y: u16,
    /// How much was in it at most (steps).
    most: u16,
    /// Since when it's less than that, if it is.
    less: Option<f64>,
    /// When that last changed.
    at: f64,
    /// Whether it has come back after being less.
    runs: bool,
}

impl Cell {
    fn held(&self, now: f64) -> bool {
        self.runs && self.less.is_some_and(|t| now - t < RUNS_ON)
    }
}

#[derive(Default)]
struct Column {
    /// What the server last said is in it.
    real: Vec<Span>,
    cells: Vec<Cell>,
}

/// A column of a section, and what's in it.
pub type Filled = (usize, usize, Vec<Span>);

/// The columns where water has changed lately, by section.
#[derive(Default)]
pub struct Trickles {
    sections: Map<SectionPos, Map<u16, Column>>,
    looked: f64,
}

/// How much loose water is in layer `y` of `spans`; none if there's anything
/// else in it.
fn wet(spans: &[Span], y: u16) -> Option<u16> {
    let (lo, hi) = (y * CELL as u16, (y + 1) * CELL as u16);
    let mut all = 0;
    for s in spans.iter().filter(|s| s.lo < hi && lo < s.hi) {
        if s.natural || s.fluid != Fluid::Water {
            return None;
        }
        all += s.hi.min(hi) - s.lo.max(lo);
    }
    Some(all)
}

/// The layers `spans` has loose water in.
fn layers(spans: &[Span]) -> impl Iterator<Item = u16> {
    (spans.iter())
        .filter(|s| !s.natural && s.fluid == Fluid::Water && s.lo < s.hi)
        .flat_map(|s| s.lo / CELL as u16..=(s.hi - 1) / CELL as u16)
}

impl Column {
    /// It has `new` in it from `now` on.
    fn change(&mut self, new: &[Span], now: f64) {
        for y in layers(&self.real).chain(layers(new)) {
            if let Err(i) = self.cells.binary_search_by_key(&y, |c| c.y) {
                let cell = Cell {
                    y,
                    most: wet(&self.real, y).unwrap_or(0),
                    less: None,
                    at: now,
                    runs: false,
                };
                self.cells.insert(i, cell);
            }
        }
        for c in &mut self.cells {
            let Some(v) = wet(new, c.y) else {
                // (Another fluid's there, or the sea.)
                (c.most, c.less, c.runs) = (0, None, false);
                continue;
            };
            if v >= c.most {
                c.runs |= c.less.take().is_some() && v > 0;
                (c.most, c.at) = (v, now);
            } else if c.less.is_none() {
                (c.less, c.at) = (Some(now), now);
            }
        }
        self.real = new.to_vec();
    }

    /// What's drawn of it at `now`.
    fn drawn(&self, now: f64) -> Vec<Span> {
        let mut out = self.real.clone();
        for c in self.cells.iter().filter(|c| c.held(now)) {
            let lo = c.y * CELL as u16;
            out.push(Span {
                lo,
                hi: lo + c.most,
                natural: false,
                fluid: Fluid::Water,
            });
        }
        normalise(out)
    }

    /// Let go of what has stopped by `now`. Whether that's seen.
    fn rest(&mut self, now: f64) -> bool {
        let mut seen = false;
        let real = &self.real;
        self.cells.retain_mut(|c| match c.less {
            Some(t) if now - t >= RUNS_ON => {
                seen |= c.runs;
                (c.most, c.less, c.runs) = (wet(real, c.y).unwrap_or(0), None, false);
                c.most > 0
            }
            Some(_) => true,
            None => now - c.at < FORGOTTEN,
        });
        seen
    }
}

impl Trickles {
    /// Column (x, z) of `pos`, where `drawn` is drawn, has `new` in it at
    /// `now`: what to draw.
    pub fn note(
        &mut self,
        pos: SectionPos,
        (x, z): (usize, usize),
        (drawn, new): (&[Span], &[Span]),
        now: f64,
    ) -> Vec<Span> {
        let columns = self.sections.entry(pos).or_default();
        let column = (columns.entry((z * COLS + x) as u16)).or_insert_with(|| Column {
            real: drawn.to_vec(),
            cells: Vec::new(),
        });
        column.change(new, now);
        column.drawn(now)
    }

    /// The columns where some has stopped running by `now`, and what's to be
    /// drawn there.
    pub fn stopped(&mut self, now: f64) -> Vec<(SectionPos, Vec<Filled>)> {
        if (0.0..LOOKS).contains(&(now - self.looked)) {
            return Vec::new();
        }
        self.looked = now;
        let mut out = Vec::new();
        self.sections.retain(|&pos, columns| {
            let mut here = Vec::new();
            columns.retain(|&k, column| {
                if column.rest(now) {
                    let k = k as usize;
                    here.push((k % COLS, k / COLS, column.drawn(now)));
                }
                !column.cells.is_empty()
            });
            if !here.is_empty() {
                out.push((pos, here));
            }
            !columns.is_empty()
        });
        out
    }

    pub fn forget(&mut self, gone: impl Fn(SectionPos) -> bool) {
        self.sections.retain(|&p, _| !gone(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec3;

    const HERE: SectionPos = SectionPos(IVec3::ZERO);

    fn drop(cell: u16, steps: u16) -> Span {
        Span {
            lo: cell * CELL as u16,
            hi: cell * CELL as u16 + steps,
            natural: false,
            fluid: Fluid::Water,
        }
    }

    #[test]
    fn a_trickle_is_drawn_without_gaps_until_it_stops() {
        let mut t = Trickles::default();
        let mut drawn = Vec::new();
        // A drop falls past three cells again and again.
        for k in 0..30u16 {
            let real = [drop(2 - k % 3, 1)];
            drawn = t.note(HERE, (3, 5), (&drawn, &real), k as f64 / 15.0);
            if k >= 5 {
                assert_eq!(drawn, [drop(0, 1), drop(1, 1), drop(2, 1)], "{k}");
            }
        }
        drawn = t.note(HERE, (3, 5), (&drawn, &[]), 2.0);
        assert_eq!(drawn.len(), 3);
        assert!(t.stopped(2.3).is_empty());
        let stopped = t.stopped(4.0);
        assert_eq!(stopped, [(HERE, vec![(3, 5, Vec::new())])]);
        assert!(t.sections.is_empty());
    }

    #[test]
    fn a_pool_let_out_sinks_at_once() {
        let mut t = Trickles::default();
        let mut drawn = vec![drop(0, 200)];
        for k in 1..20u16 {
            let real = [drop(0, 200 - 10 * k)];
            drawn = t.note(HERE, (0, 0), (&drawn, &real), k as f64 / 15.0);
            assert_eq!(drawn, real);
        }
    }
}
