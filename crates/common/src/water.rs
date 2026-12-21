//! Water, kept apart from the bricks: per section, each stud column's wet
//! spans, in sixteenths of a unit (so a level can sit between plates, and
//! a pool settles all but flat). A span is
//! natural (worldgen's seas and lakes, which never run dry: water taken
//! from them is made good, as in a sandbox game's infinite sea) or loose
//! (water that has run somewhere, and keeps running until it settles).
//! Spans are kept sorted, apart and merged where they touch and are of
//! the same kind.

use std::collections::BTreeMap;

use crate::lattice::{SECTION_SIZE, UNITS_PER_PLATE, UNITS_PER_STUD};

/// Steps of water level per unit.
pub const Q: i64 = 16;
/// Stud columns along a section's side.
pub const COLS: usize = (SECTION_SIZE / UNITS_PER_STUD) as usize;
/// A section's height in steps.
pub const HEIGHT: u16 = (SECTION_SIZE as i64 * Q) as u16;
/// A water cell's height (a plate), in steps.
pub const CELL: i64 = UNITS_PER_PLATE as i64 * Q;
const STUD: i64 = UNITS_PER_STUD as i64;

/// Wet from `lo` up to `hi` (section-local steps of `1 / Q` unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub lo: u16,
    pub hi: u16,
    pub natural: bool,
}

/// A section's water.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Water {
    cols: BTreeMap<u16, Vec<Span>>,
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
    for s in spans {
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

    /// Wet (x, z) from `lo` to `hi` too.
    pub fn add(&mut self, x: usize, z: usize, lo: u16, hi: u16, natural: bool) -> bool {
        let mut spans = self.column(x, z).to_vec();
        spans.push(Span { lo, hi, natural });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn s(lo: u16, hi: u16, natural: bool) -> Span {
        Span { lo, hi, natural }
    }

    #[test]
    fn spans_merge_and_cut() {
        assert_eq!(
            normalise(vec![s(10, 20, true), s(0, 10, true), s(30, 40, false), s(20, 25, false)]),
            vec![s(0, 20, true), s(20, 25, false), s(30, 40, false)]
        );
        assert_eq!(cut(&[s(0, 100, true)], 40, 60), vec![s(0, 40, true), s(60, 100, true)]);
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
}
