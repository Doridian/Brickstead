//! Water whose level has just changed glides to where it is: the server says
//! how high it stands some fifteen times a second, in steps that would be
//! seen. So the mesher is told how far each column is drawn from its new
//! level (`lift`) and how much it foams, both dying down at a set pace, and
//! the vertex shader has them do so (`MOVES` in mesh/water.rs).
//!
//! As they die down exponentially, one that changes again halfway starts from
//! where it's seen: what's left of the old step and the new one add up. It
//! doesn't matter when a section is meshed either, so neighbours meshed at
//! different times keep together.

use std::sync::Arc;

use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::quick::Map;
use brickstead_common::water::{COLS, Fluid, HEIGHT, Q, Span};
use glam::{DVec3, IVec3};

/// Seconds in which what's left of a step and of the foam goes down to 1/e.
/// (As in fluids.wgsl.)
pub const LIFT_FADES: f64 = 0.13;
pub const FOAM_FADES: f64 = 1.1;
/// The same for lava, which is told of six times a second.
pub const LAVA_FADES: f64 = 0.3;
/// The most of a step that's drawn, in units.
pub const MOST: f32 = 31.0;
/// Foam less than this isn't drawn, and a section where nothing has moved for
/// this long (seconds) is meshed again without any of it.
const LEAST_FOAM: f32 = 0.06;
const RESTS: f64 = 3.5;
/// Water rising by this much (units) at once begins to foam, and by this
/// much more it's white.
const CALM: f32 = 2.0;
const WILD: f32 = 8.0;
/// The time is told in these parts of a second, and goes round after so many
/// seconds, as the shader's does.
const TICKS: f64 = 64.0;
pub const ROUND: f64 = 1000.0;

/// A column's water that moved.
#[derive(Clone, Copy, Debug)]
struct Moved {
    /// Its top, in steps from the section's bottom.
    top: u16,
    lift: f32,
    foam: f32,
    at: f64,
    /// How fast its lift goes: `LIFT_FADES`, or lava's.
    fades: f64,
}

type Columns = Vec<Option<Moved>>;

/// Where water moved lately, by section.
#[derive(Default)]
pub struct Glides {
    sections: Map<SectionPos, (f64, Arc<Columns>)>,
    trails: crate::trails::Trails,
}

/// Water that came where there was none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Front {
    pub at: DVec3,
    /// How many columns of it this one stands for.
    pub wide: usize,
}

fn faded(v: f32, age: f64, fades: f64) -> f32 {
    v * (-age.max(0.0) / fades).exp() as f32
}

impl Glides {
    /// Column (x, z) of `pos` had `old` in it and has `new` at `now`. Whether
    /// water came there that wasn't.
    pub fn note(
        &mut self,
        pos: SectionPos,
        (x, z): (usize, usize),
        (old, new): (&[Span], &[Span]),
        now: f64,
    ) -> bool {
        self.trails.note(pos, (x, z), (old, new), now);
        // Of the surfaces in it the one that moved most.
        let moved = (new.iter())
            .filter(|s| !s.fluid.rises() && (s.hi as i64) < HEIGHT as i64)
            .filter_map(|s| {
                let was =
                    (old.iter()).rfind(|o| o.fluid == s.fluid && o.lo <= s.hi && s.lo <= o.hi);
                let from = was.map_or(s.lo, |o| o.hi);
                let by = (from as f32 - s.hi as f32) / Q as f32;
                (by != 0.0).then_some((s, was.map(|o| o.hi), by))
            })
            .max_by(|a, b| a.2.abs().total_cmp(&b.2.abs()));
        let Some((s, was, by)) = moved else {
            return false;
        };
        let (last, columns) =
            (self.sections.entry(pos)).or_insert_with(|| (now, Arc::new(vec![None; COLS * COLS])));
        *last = now;
        let slot = &mut Arc::make_mut(columns)[z * COLS + x];
        let left = slot.filter(|m| Some(m.top) == was).map_or((0.0, 0.0), |m| {
            (
                faded(m.lift, now - m.at, m.fades),
                faded(m.foam, now - m.at, FOAM_FADES),
            )
        });
        let lava = s.fluid == Fluid::Lava;
        let foam = match was {
            _ if lava => 0.0,
            None => 1.0,
            Some(_) => ((by.abs() - CALM) / WILD).clamp(0.0, 1.0),
        };
        *slot = Some(Moved {
            top: s.hi,
            lift: (left.0 + by).clamp(-MOST, MOST),
            foam: foam.max(left.1),
            at: now,
            fades: if lava { LAVA_FADES } else { LIFT_FADES },
        });
        was.is_none() && !lava
    }

    /// What there is to draw in `pos` and by it, at `now`.
    pub fn by(&self, pos: SectionPos, now: f64) -> Gliding {
        let mut sections = Vec::new();
        if !self.sections.is_empty() {
            for k in 0..27 {
                let n = SectionPos(pos.0 + IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1));
                if let Some((_, c)) = self.sections.get(&n) {
                    sections.push((n, c.clone()));
                }
            }
        }
        Gliding {
            cooled: Default::default(),
            fell: self.trails.by(pos, now),
            now: (now * TICKS).round() / TICKS,
            sections,
        }
    }

    /// Whether any water has moved in `pos`.
    pub fn has(&self, pos: SectionPos) -> bool {
        self.sections.contains_key(&pos)
    }

    /// The sections where it has come to rest by `now`, which it forgets.
    pub fn rested(&mut self, now: f64) -> Vec<SectionPos> {
        let mut out = Vec::new();
        self.sections.retain(|&p, (last, _)| {
            let stays = (0.0..RESTS).contains(&(now - *last));
            if !stays {
                out.push(p);
            }
            stays
        });
        // (Those beside it were drawn with what fell there, too.)
        for p in self.trails.ended(now) {
            let ways = [IVec3::X, IVec3::Y, IVec3::Z];
            let beside = ways.into_iter().flat_map(|w| [w, -w]);
            let all = beside.map(|w| SectionPos(p.0 + w)).filter(|n| self.has(*n));
            out.extend(all);
            out.push(p);
        }
        out
    }

    pub fn forget(&mut self, gone: impl Fn(SectionPos) -> bool) {
        self.trails.forget(&gone);
        self.sections.retain(|&p, _| !gone(p));
    }
}

/// What a section's mesher is told of it.
#[derive(Default)]
pub struct Gliding {
    /// And of lava that went cold there.
    pub cooled: crate::cooling::Cooled,
    /// And where water fell a moment ago.
    pub fell: crate::trails::Fell,
    now: f64,
    sections: Vec<(SectionPos, Arc<Columns>)>,
}

impl Gliding {
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    /// How far (units) the water with its top at `top` (units) in column (x,
    /// z) is drawn over that, and how much it foams.
    pub fn at(&self, x: i64, z: i64, top: i64) -> (f32, f32) {
        let n = COLS as i64;
        // (A top at a section's very top is the one's over it.)
        let p = IVec3::new(
            x.div_euclid(n) as i32,
            top.div_euclid(SECTION_SIZE as i64) as i32,
            z.div_euclid(n) as i32,
        );
        let Some((_, columns)) = self.sections.iter().find(|s| s.0.0 == p) else {
            return (0.0, 0.0);
        };
        let local = top.rem_euclid(SECTION_SIZE as i64);
        (columns[(z.rem_euclid(n) * n + x.rem_euclid(n)) as usize])
            .filter(|m| (m.top as i64 - local * Q).abs() <= Q)
            .map_or((0.0, 0.0), |m| {
                let foam = faded(m.foam, self.now - m.at, FOAM_FADES);
                (
                    faded(m.lift, self.now - m.at, m.fades),
                    if foam < LEAST_FOAM { 0.0 } else { foam },
                )
            })
    }

    /// When that is, as the shader's told: in `TICKS` of a second.
    pub fn stamp(&self) -> u32 {
        ((self.now.rem_euclid(ROUND) * TICKS).round() as u32) % (ROUND * TICKS) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(lo: i64, hi: i64) -> Span {
        Span {
            lo: (lo * Q) as u16,
            hi: (hi * Q) as u16,
            natural: false,
            fluid: Fluid::Water,
        }
    }

    const HERE: SectionPos = SectionPos(IVec3::ZERO);

    #[test]
    fn water_that_rises_again_halfway_goes_on_from_where_it_is_seen() {
        let mut g = Glides::default();
        assert!(!g.note(HERE, (3, 5), (&[span(0, 10)], &[span(0, 18)]), 1.0));
        let (lift, _) = g.by(HERE, 1.0).at(3, 5, 18);
        assert_eq!(lift, -8.0);
        let halfway = 1.0 + 0.125;
        let (lift, _) = g.by(HERE, halfway).at(3, 5, 18);
        assert!(lift > -4.0 && lift < -1.0, "{lift}");
        g.note(HERE, (3, 5), (&[span(0, 18)], &[span(0, 20)]), halfway);
        let (then, _) = g.by(HERE, halfway).at(3, 5, 20);
        assert!((20.0 + then - (18.0 + lift)).abs() < 0.01, "{then}");
    }

    #[test]
    fn water_that_comes_grows_from_the_ground_and_foams() {
        let mut g = Glides::default();
        assert!(g.note(HERE, (0, 0), (&[], &[span(40, 46)]), 2.0));
        assert_eq!(g.by(HERE, 2.0).at(0, 0, 46), (-6.0, 1.0));
        assert_eq!(g.by(HERE, 2.0).at(1, 0, 46), (0.0, 0.0));
        assert!(g.rested(3.0).is_empty() && g.has(HERE));
        assert_eq!(g.rested(6.0), [HERE]);
        assert!(!g.has(HERE));
    }
}
