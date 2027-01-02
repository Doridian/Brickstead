//! Water and the other fluids (`Fluid`), kept apart from the bricks: per
//! section, each stud column's wet spans, in sixteenths of a unit (so a level can sit between plates, and
//! a pool settles all but flat). A span is
//! natural (worldgen's seas and lakes, which never run dry: water taken
//! from them is made good, as in a sandbox game's infinite sea) or loose
//! (water that has run somewhere, and keeps running until it settles).
//! Spans are kept sorted, apart and merged where they touch and are of
//! the same kind.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::lattice::{SECTION_SIZE, UNITS_PER_PLATE, UNITS_PER_STUD};

/// Steps of water level per unit.
pub const Q: i64 = 16;
/// Stud columns along a section's side.
pub const COLS: usize = (SECTION_SIZE / UNITS_PER_STUD) as usize;
/// A section's height in steps.
pub const HEIGHT: u16 = (SECTION_SIZE as i64 * Q) as u16;
/// A water cell's height (a plate), in steps.
pub const CELL: i64 = UNITS_PER_PLATE as i64 * Q;
/// Loose water holding this much (steps) where it lies is seen. At rest what
/// has run out is a step deep here and there; with more than that it's still
/// running, or a puddle.
pub const FILM: i64 = 2;
const STUD: i64 = UNITS_PER_STUD as i64;

/// What fills a span.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fluid {
    #[default]
    Water,
    /// Molten rock: runs slowly, glows.
    Lava,
    /// The sky islands' light: it runs upwards, pools under ceilings, and
    /// rising free it's gone after `RISE`.
    Aether,
}

/// How far down (units) from one column to another beside it the land's own
/// water still goes on from one to the other: it's drawn running down there, so
/// there's no more to run out.
pub const LEAP: i64 = 60;

/// How far (units) aether rises with nothing over it before it's gone:
/// twenty bricks.
pub const RISE: i64 = 20 * crate::lattice::UNITS_PER_BRICK as i64;

impl Fluid {
    pub const ALL: [Fluid; 3] = [Fluid::Water, Fluid::Lava, Fluid::Aether];

    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn from_index(i: u8) -> Option<Self> {
        Self::ALL.get(i as usize).copied()
    }

    /// The palette colour it's drawn with.
    pub fn colour(self) -> crate::shape::Colour {
        match self {
            Fluid::Water => crate::colour::WATER,
            Fluid::Lava => crate::colour::LAVA,
            Fluid::Aether => crate::colour::AETHER,
        }
    }

    /// What this turns into where `other` touches it (`quench.rs` in the
    /// server), if it's the one that hardens. What's `natural` leaves
    /// something rarer: there's only so much of it.
    pub fn hardens(self, other: Fluid, natural: bool) -> Option<crate::shape::Colour> {
        use crate::colour as c;
        Some(match (self, other) {
            (Fluid::Lava, Fluid::Water) if natural => c::OBSIDIAN,
            (Fluid::Lava, Fluid::Water) => c::BASALT,
            (Fluid::Aether, Fluid::Water) if natural => c::CRYSTAL_CLEAR,
            (Fluid::Aether, Fluid::Water) => c::ICE,
            (Fluid::Aether, Fluid::Lava) if natural => c::CRYSTAL_AMBER,
            (Fluid::Aether, Fluid::Lava) => c::GLASS,
            _ => return None,
        })
    }

    /// Whether that may be what's left of it: something of colour `c`.
    pub fn left(self, c: crate::shape::Colour) -> bool {
        (Self::ALL.iter())
            .flat_map(|&other| [true, false].map(|natural| self.hardens(other, natural)))
            .any(|of| of == Some(c))
    }

    /// Whether it runs up instead of down.
    pub fn rises(self) -> bool {
        self == Fluid::Aether
    }
}

/// Wet from `lo` up to `hi` (section-local steps of `1 / Q` unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub lo: u16,
    pub hi: u16,
    pub natural: bool,
    pub fluid: Fluid,
}

impl Span {
    /// Its kind as a byte (saves, the wire): natural in the lowest bit,
    /// then the fluid.
    pub fn kind(&self) -> u8 {
        self.natural as u8 | self.fluid.index() << 1
    }

    /// The span from `lo` to `hi` of kind `kind`, if that makes sense.
    pub fn of_kind(lo: u16, hi: u16, kind: u8) -> Option<Self> {
        Some(Self {
            lo,
            hi,
            natural: kind & 1 != 0,
            fluid: Fluid::from_index(kind >> 1)?,
        })
    }
}

/// How what lies in a cell runs along x and z, in [`RUN`]s. Only the server
/// knows, as it works it out (`flow/running.rs` there), and tells clients.
pub type Runs = [i8; 2];

/// Units a second one of those is.
pub const RUN: f32 = 6.0;

/// A section's water.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Water {
    cols: BTreeMap<u16, Vec<Span>>,
    /// Of each column with water that runs: the cells it does in and how,
    /// from the bottom up. It isn't saved.
    runs: BTreeMap<u16, Vec<(u8, Runs)>>,
}

fn key(x: usize, z: usize) -> u16 {
    debug_assert!(x < COLS && z < COLS);
    (x + z * COLS) as u16
}

/// Sorted, apart, merged where they touch and match, and none empty.
pub fn normalise(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|s| s.hi > s.lo);
    spans.sort_by_key(|s| (s.lo, s.hi));
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for mut s in spans {
        // Two fluids don't share a place: the lower keeps it.
        if let Some(l) = out.last()
            && l.fluid != s.fluid
        {
            s.lo = s.lo.max(l.hi);
            if s.lo < s.hi {
                out.push(s);
            }
            continue;
        }
        match out.last_mut() {
            Some(l) if s.lo <= l.hi && (l.natural == s.natural || s.lo < l.hi) => {
                // Touching and the same kind, or overlapping (which shouldn't
                // happen; natural wins).
                l.natural |= s.natural && s.lo < l.hi;
                l.hi = l.hi.max(s.hi);
            }
            _ => out.push(s),
        }
    }
    out
}

impl Water {
    pub fn is_empty(&self) -> bool {
        self.cols.is_empty()
    }

    /// Column (x, z)'s spans (section-local studs).
    pub fn column(&self, x: usize, z: usize) -> &[Span] {
        self.cols.get(&key(x, z)).map_or(&[], |v| v.as_slice())
    }

    /// The cells of column (x, z) whose water runs, and how.
    pub fn runs(&self, x: usize, z: usize) -> &[(u8, Runs)] {
        self.runs.get(&key(x, z)).map_or(&[], |v| v.as_slice())
    }

    /// The columns with such cells.
    pub fn running(&self) -> impl Iterator<Item = (usize, usize)> {
        let all = self.runs.keys().map(|&k| k as usize);
        all.map(|k| (k % COLS, k / COLS))
    }

    /// Have just those cells of column (x, z) run, in order up.
    pub fn set_runs(&mut self, x: usize, z: usize, runs: Vec<(u8, Runs)>) {
        if runs.is_empty() {
            self.runs.remove(&key(x, z));
        } else {
            self.runs.insert(key(x, z), runs);
        }
    }

    /// Every wet column: (x, z, spans).
    pub fn columns(&self) -> impl Iterator<Item = (usize, usize, &[Span])> {
        self.cols
            .iter()
            .map(|(&k, v)| (k as usize % COLS, k as usize / COLS, v.as_slice()))
    }

    /// Set column (x, z)'s spans. Returns whether that changed anything.
    pub fn set(&mut self, x: usize, z: usize, spans: Vec<Span>) -> bool {
        let spans = normalise(spans);
        let k = key(x, z);
        if self.cols.get(&k).map_or(&[][..], |v| v.as_slice()) == spans.as_slice() {
            return false;
        }
        if spans.is_empty() {
            self.cols.remove(&k);
        } else {
            self.cols.insert(k, spans);
        }
        true
    }

    /// Have cells of column (x, z), each (its layer, how much is in it, of
    /// what) and in order up, hold loose fluid in place of what's in them.
    /// Returns whether that changed anything. `new` is for the work, and can be
    /// used again: this is asked thousands of times a tick.
    pub fn refill(
        &mut self,
        x: usize,
        z: usize,
        cells: &[(u16, u16, Fluid)],
        new: &mut Vec<Span>,
    ) -> bool {
        // (Looked up once: that's most of the work.)
        let entry = self.cols.entry(key(x, z));
        let was = match &entry {
            Entry::Occupied(e) => e.get().as_slice(),
            Entry::Vacant(_) => &[],
        };
        new.clear();
        let mut add = |s: Span| match new.last_mut() {
            _ if s.lo >= s.hi => {}
            Some(l) if l.hi == s.lo && (l.natural, l.fluid) == (s.natural, s.fluid) => l.hi = s.hi,
            _ => new.push(s),
        };
        let mut old = was.iter().copied().peekable();
        for &(y, amount, fluid) in cells {
            let (lo, hi) = (y * CELL as u16, (y + 1) * CELL as u16);
            // What's under it stays, and what reaches over it does there.
            while let Some(s) = old.peek_mut()
                && s.lo < lo
            {
                add(Span {
                    hi: s.hi.min(lo),
                    ..*s
                });
                if s.hi > lo {
                    s.lo = lo;
                    break;
                }
                old.next();
            }
            let (from, to) = if fluid.rises() {
                (hi - amount, hi)
            } else {
                (lo, lo + amount)
            };
            add(Span {
                lo: from,
                hi: to,
                natural: false,
                fluid,
            });
            while let Some(s) = old.peek_mut()
                && s.lo < hi
            {
                if s.hi > hi {
                    s.lo = hi;
                    break;
                }
                old.next();
            }
        }
        old.for_each(add);
        if was == new.as_slice() {
            return false;
        }
        match entry {
            Entry::Occupied(e) if new.is_empty() => drop(e.remove()),
            Entry::Occupied(mut e) => e.get_mut().clone_from(new),
            Entry::Vacant(e) => drop(e.insert(new.clone())),
        }
        true
    }

    /// Wet (x, z) from `lo` to `hi` too.
    pub fn add(&mut self, x: usize, z: usize, lo: u16, hi: u16, natural: bool) -> bool {
        let mut spans = self.column(x, z).to_vec();
        spans.push(Span {
            lo,
            hi,
            natural,
            fluid: Fluid::Water,
        });
        self.set(x, z, spans)
    }

    /// Dry (x, z) from `lo` to `hi`.
    pub fn remove(&mut self, x: usize, z: usize, lo: u16, hi: u16) -> bool {
        let spans = cut(self.column(x, z), lo, hi);
        self.set(x, z, spans)
    }

    /// How much water there is, in step-high columns: for tests.
    pub fn volume(&self) -> u64 {
        self.cols
            .values()
            .flatten()
            .map(|s| (s.hi - s.lo) as u64)
            .sum()
    }
}

/// `spans` with `lo..hi` taken out.
pub fn cut(spans: &[Span], lo: u16, hi: u16) -> Vec<Span> {
    let mut out = Vec::with_capacity(spans.len() + 1);
    for &s in spans {
        if s.hi <= lo || s.lo >= hi {
            out.push(s);
            continue;
        }
        if s.lo < lo {
            out.push(Span { hi: lo, ..s });
        }
        if s.hi > hi {
            out.push(Span { lo: hi, ..s });
        }
    }
    out
}

/// The stud column a world point (units) is in.
pub fn column_of(x: i64, z: i64) -> (i64, i64) {
    (x.div_euclid(STUD), z.div_euclid(STUD))
}

/// How far (steps of `water::Q` a unit) a water surface may move before
/// we draw it moved: a unit.
const HOLD: u16 = Q as u16;

/// A column's water as the server sends it (`new`), held steady against
/// what a client has of it (`old`), so a surface that wobbles a step or two
/// (water running on for ever settles into a small cycle, not a fixed
/// point: `flow.rs`) isn't drawn flickering across a unit and meshed
/// again each tick. Spans less than a cell apart are one (there's nothing
/// between them but water on its way down); an end within `HOLD` of where an
/// overlapping span of ours ends stays where ours does. Water that's really
/// rising or falling still moves, by `HOLD` at a time.
pub fn steady(old: &[Span], new: &[Span]) -> Vec<Span> {
    let mut joined: Vec<Span> = Vec::with_capacity(new.len());
    for (k, &s) in new.iter().enumerate() {
        match joined.last_mut() {
            Some(last) if s.fluid == last.fluid && (s.lo as i64) < last.hi as i64 + CELL => {
                // (What's on top and has room to fall isn't the surface yet.)
                let on_top = k + 1 == new.len() && !s.fluid.rises();
                let drops = on_top && last.hi + (s.hi - s.lo) <= s.lo;
                if !drops {
                    last.hi = last.hi.max(s.hi);
                }
            }
            _ => joined.push(s),
        }
    }
    let held: Vec<Span> = joined
        .iter()
        .map(|&s| {
            let mut out = s;
            if let Some(o) = old
                .iter()
                .find(|o| o.fluid == s.fluid && o.lo < s.hi && s.lo < o.hi)
            {
                if s.lo.abs_diff(o.lo) <= HOLD {
                    out.lo = o.lo;
                }
                if s.hi.abs_diff(o.hi) <= HOLD {
                    out.hi = o.hi;
                }
            }
            out
        })
        .collect();
    let sound = held.iter().all(|s| s.lo < s.hi)
        && held
            .windows(2)
            .all(|w| w[0].hi < w[1].lo || (w[0].fluid != w[1].fluid && w[0].hi == w[1].lo));
    if sound { held } else { joined }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(lo: u16, hi: u16, natural: bool) -> Span {
        Span {
            lo,
            hi,
            natural,
            fluid: Fluid::Water,
        }
    }

    #[test]
    fn fluids_stay_apart() {
        let lava = |lo, hi| Span {
            fluid: Fluid::Lava,
            ..s(lo, hi, true)
        };
        assert_eq!(
            normalise(vec![s(0, 20, true), lava(10, 30), lava(30, 40)]),
            vec![s(0, 20, true), lava(20, 40)]
        );
        for f in [s(1, 9, false), lava(3, 4)] {
            assert_eq!(Span::of_kind(f.lo, f.hi, f.kind()), Some(f));
        }
        assert_eq!(Span::of_kind(0, 1, 99), None);
    }

    #[test]
    fn spans_merge_and_cut() {
        assert_eq!(
            normalise(vec![
                s(10, 20, true),
                s(0, 10, true),
                s(30, 40, false),
                s(20, 25, false)
            ]),
            vec![s(0, 20, true), s(20, 25, false), s(30, 40, false)]
        );
        assert_eq!(
            cut(&[s(0, 100, true)], 40, 60),
            vec![s(0, 40, true), s(60, 100, true)]
        );
        let mut w = Water::default();
        assert!(w.add(3, 4, 0, 16, true));
        assert!(!w.add(3, 4, 0, 16, true), "no change");
        assert!(w.add(3, 4, 16, 20, true));
        assert_eq!(w.column(3, 4), &[s(0, 20, true)]);
        assert!(w.remove(3, 4, 0, 4));
        assert_eq!(w.column(3, 4), &[s(4, 20, true)]);
        assert_eq!(w.volume(), 16);
        assert!(w.remove(3, 4, 0, HEIGHT));
        assert!(w.is_empty());
    }

    #[test]
    fn refilled_cells_are_as_if_cut_and_wetted() {
        let cell = CELL as u16;
        let old = [s(10, 3 * cell, true), s(4 * cell, 4 * cell + 9, false)];
        let cells = [
            (1, 20, Fluid::Water),
            (2, 0, Fluid::Water),
            (4, 64, Fluid::Aether),
        ];
        let mut w = Water::default();
        w.set(1, 2, old.to_vec());
        let mut new = Vec::new();
        assert!(w.refill(1, 2, &cells, &mut new));
        let aether = Span {
            fluid: Fluid::Aether,
            ..s(4 * cell, 5 * cell, false)
        };
        let want = vec![s(10, cell, true), s(cell, cell + 20, false), aether];
        assert_eq!(w.column(1, 2), want);
        assert!(!w.refill(1, 2, &cells, &mut new), "no change");
        let dry: Vec<_> = (0..5).map(|y| (y, 0, Fluid::Water)).collect();
        assert!(w.refill(1, 2, &dry, &mut new) && w.is_empty());
        assert!(w.refill(
            1,
            2,
            &[(3, 64, Fluid::Water), (4, 5, Fluid::Water)],
            &mut new
        ));
        assert_eq!(w.column(1, 2), [s(3 * cell, 4 * cell + 5, false)]);
    }

    #[test]
    fn water_is_held_steady_against_small_wobbles() {
        let span = |lo, hi| Span {
            lo,
            hi,
            natural: false,
            fluid: Fluid::Water,
        };
        let old = vec![span(0, 148)];
        // A step or four either way, or split at a cell's edge: as it was.
        assert_eq!(steady(&old, &[span(0, 152)]), old);
        assert_eq!(steady(&old, &[span(0, 127), span(128, 145)]), old);
        // Really risen: moved.
        assert_eq!(steady(&old, &[span(0, 170)]), vec![span(0, 170)]);
        // Gone, or new somewhere else.
        assert_eq!(steady(&old, &[]), vec![]);
        assert_eq!(
            steady(&old, &[span(0, 150), span(300, 310)]),
            vec![span(0, 148), span(300, 310)]
        );
        // What's over a cell that isn't full is the same water, and a drop
        // on its way into that isn't its surface.
        let cell = CELL as u16;
        assert_eq!(steady(&[], &[span(0, 40), span(cell, 120)]), [span(0, 120)]);
        assert_eq!(steady(&[], &[span(0, 40), span(cell, 70)]), [span(0, 40)]);
    }
}
