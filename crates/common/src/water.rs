//! Water and the other fluids (`Fluid`), kept apart from the bricks: per
//! section, each stud column's wet spans, in sixteenths of a unit (so a level can sit between plates, and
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

/// What fills a span.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fluid {
    #[default]
    Water,
    /// Molten rock: runs slowly, glows.
    Lava,
    /// The sky islands' light: it runs upwards, pools under ceilings, and
    /// rising free it's gone after `RISE`.
    Aether,
}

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
/// we draw it moved: three quarters of a unit.
const HOLD: u16 = (Q * 3 / 4) as u16;

/// A column's water as the server sends it (`new`), held steady against
/// what a client has of it (`old`), so a surface that wobbles a step or two
/// (water running on for ever settles into a small cycle, not a fixed
/// point: `flow.rs`) isn't drawn flickering across a unit and meshed
/// again each tick. Spans less than half a unit apart are one (the gap
/// wouldn't show); an end within `HOLD` of where an overlapping span of
/// ours ends stays where ours does. Water that's really rising or
/// falling still moves, by `HOLD` at a time.
pub fn steady(old: &[Span], new: &[Span]) -> Vec<Span> {
    let mut joined: Vec<Span> = Vec::with_capacity(new.len());
    for &s in new {
        match joined.last_mut() {
            Some(last) if s.fluid == last.fluid && s.lo < last.hi + (Q / 2) as u16 => {
                last.hi = last.hi.max(s.hi)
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
    }
}
