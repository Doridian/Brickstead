//! Where water fell a moment ago. Thin water goes over an edge a few steps now
//! and then, so what falls from there comes in drops, several studs apart, and
//! each stud's would be seen to blink some ten times a second. So the mesher
//! is told where there were such lately and draws the fall through there.

use std::collections::HashMap;
use std::sync::Arc;

use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::Map;
use brickstead_common::water::{COLS, Fluid, HEIGHT, Span};
use glam::IVec3;

/// For so long (seconds) what fell is drawn on. Drops over an edge come every
/// 0.1 to 0.2 s.
const KEEPS: f64 = 0.3;

/// Water that was in a column, and went from there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trail {
    column: u16,
    /// From and to where, and where the water it's of stood or hung, in steps
    /// from the section's bottom.
    pub lo: u16,
    pub hi: u16,
    pub foot: u16,
    /// Whether it was one of several, with air between them: what stands on
    /// the ground never is.
    pub drops: bool,
    at: f64,
}

/// Those of each section, and when the last was noted.
#[derive(Default)]
pub struct Trails {
    sections: Map<SectionPos, (f64, Arc<Vec<Trail>>)>,
}

impl Trails {
    /// Column (x, z) of `pos` had `old` in it and has `new` at `now`.
    pub fn note(
        &mut self,
        pos: SectionPos,
        (x, z): (usize, usize),
        (old, new): (&[Span], &[Span]),
        now: f64,
    ) {
        let loose = |s: &&Span| s.fluid == Fluid::Water && !s.natural;
        let drops = old.iter().filter(loose).count() > 1;
        let mut gone = Vec::new();
        for o in old.iter().filter(loose) {
            let mut lo = o.lo;
            let put = |lo, hi| Trail {
                column: (z * COLS + x) as u16,
                lo,
                hi,
                foot: o.lo,
                drops,
                at: now,
            };
            for n in new.iter().filter(|n| n.hi > o.lo && n.lo < o.hi) {
                if n.lo > lo {
                    gone.push(put(lo, n.lo));
                }
                lo = lo.max(n.hi);
            }
            if lo < o.hi {
                gone.push(put(lo, o.hi));
            }
        }
        if gone.is_empty() {
            return;
        }
        let (last, all) = self.sections.entry(pos).or_insert((now, Arc::default()));
        let all = Arc::make_mut(all);
        // (Many columns change at once: looking through them once is enough.)
        if *last != now {
            all.retain(|t| (0.0..KEEPS).contains(&(now - t.at)));
            *last = now;
        }
        all.extend(gone);
    }

    /// Those in and round `pos` that are drawn at `now`.
    pub fn by(&self, pos: SectionPos, now: f64) -> Fell {
        let mut sections = Vec::new();
        if !self.sections.is_empty() {
            for k in 0..27 {
                let by = IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1);
                if let Some((_, all)) = self.sections.get(&SectionPos(pos.0 + by)) {
                    sections.push((by, all.clone()));
                }
            }
        }
        Fell { now, sections }
    }

    /// The sections where nothing falls any more by `now`, which it forgets.
    pub fn ended(&mut self, now: f64) -> Vec<SectionPos> {
        let mut out = Vec::new();
        self.sections.retain(|&p, (last, _)| {
            let stays = (0.0..KEEPS).contains(&(now - *last));
            if !stays {
                out.push(p);
            }
            stays
        });
        out
    }

    pub fn forget(&mut self, gone: impl Fn(SectionPos) -> bool) {
        self.sections.retain(|&p, _| !gone(p));
    }
}

/// What a section's mesher is told of it.
#[derive(Default)]
pub struct Fell {
    now: f64,
    sections: Vec<(IVec3, Arc<Vec<Trail>>)>,
}

/// From and to where water fell in a column, where that stood or hung, and
/// whether in drops (`Trail`).
pub type Falls = (i64, i64, i64, bool);

impl Fell {
    /// Them by column, in steps and studs from the section's corner.
    pub fn columns(&self) -> HashMap<(i64, i64), Vec<Falls>> {
        let mut out: HashMap<_, Vec<Falls>> = HashMap::new();
        let n = COLS as i64;
        for (by, all) in &self.sections {
            let by = by.as_i64vec3();
            let lively = |t: &&Trail| (0.0..KEEPS).contains(&(self.now - t.at));
            for t in all.iter().filter(lively) {
                let (x, z) = (t.column as i64 % n, t.column as i64 / n);
                let up = |v: u16| v as i64 + by.y * HEIGHT as i64;
                (out.entry((x + by.x * n, z + by.z * n)).or_default()).push((
                    up(t.lo),
                    up(t.hi),
                    up(t.foot),
                    t.drops,
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: SectionPos = SectionPos(IVec3::ZERO);

    fn span(lo: u16, hi: u16) -> Span {
        Span {
            lo,
            hi,
            natural: false,
            fluid: Fluid::Water,
        }
    }

    #[test]
    fn what_fell_a_moment_ago_is_told_and_then_forgotten() {
        let mut t = Trails::default();
        t.note(HERE, (3, 5), (&[span(64, 128)], &[span(0, 32)]), 1.0);
        let fell = |t: &Trails, now| t.by(HERE, now).columns();
        assert_eq!(fell(&t, 1.1)[&(3, 5)], [(64, 128, 64, false)]);
        assert!(fell(&t, 1.5).is_empty());
        assert!(t.ended(1.1).is_empty());
        assert_eq!(t.ended(1.5), [HERE]);
        assert!(t.ended(1.5).is_empty());
    }

    #[test]
    fn only_what_went_is_told_of() {
        let mut t = Trails::default();
        let old = [span(0, 200), span(300, 400)];
        t.note(HERE, (0, 0), (&old, &[span(0, 100), span(320, 380)]), 1.0);
        let all = &t.by(HERE, 1.0).columns()[&(0, 0)];
        assert_eq!(
            *all,
            [
                (100, 200, 0, true),
                (300, 320, 300, true),
                (380, 400, 300, true)
            ]
        );
        // Of the section under it, they're over it.
        let under = t.by(SectionPos(IVec3::NEG_Y), 1.0).columns();
        assert_eq!(under[&(0, 0)][0].0, HEIGHT as i64 + 100);
    }
}
