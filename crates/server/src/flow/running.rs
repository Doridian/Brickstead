//! How water that lies on something runs on: with momentum (as would any fluid
//! with a [`Nature`]; lava creeps, `creeping.rs`, and aether only spreads,
//! `flow.rs`). Each cell of it
//! has a speed along x and z. What goes from cell to cell takes its speed
//! along, so:
//!
//! - It gathers speed down a slope of its surface, and over an edge it falls
//!   from, and loses it to what it runs over (the less the deeper it is).
//! - It runs on by that speed, over level ground too, and up a step or two if
//!   it's fast enough, which costs it what it got for coming down them.
//! - Walls turn it: what runs against one goes on along it. So in a bowl what
//!   comes in along the rim goes round and round, a whirlpool, with nothing
//!   here knowing of bowls.
//! - What's slow spreads to all sides, as it has the time to. What's fast is
//!   past the edge beside it before it falls off.
//!
//! It's most of what a flood costs (`what_a_flood_costs`: 2.2 ms a tick for a
//! river 8 studs wide, 3.5 for one 48 wide, on a Ryzen 9 7940HS), so what's
//! known of the cells beside one is looked up once a step.
//!
//! Water at rest has no speed, and what's left of it dies down, so pools come
//! to rest. Nor does it have pressure: what stands higher doesn't push up
//! what's in the other leg of a U-bend.

use super::cells::Held;
use super::{BESIDE, Cell, Running, SPREADS};
use brickstead_common::lattice::UNITS_PER_PLATE;
use brickstead_common::water::{CELL, Fluid, LEAP};

/// That speed is a stud a round (`ROUNDS`): 1200 units a second.
pub(crate) const WHOLE: i64 = 4096;
/// The fastest it runs, each way.
const FASTEST: i64 = 1400;
/// How one of the fluids runs.
#[derive(Clone, Copy)]
pub(super) struct Nature {
    /// How much speed a round a step of difference to both sides gives, in
    /// 64ths: what weight does to it.
    pulls: i64,
    /// What its bed takes: 1 of so many parts, and by the square of its
    /// speed, over how deep it is, 1 of these.
    slows: i64,
    rough: i64,
}

/// How `fluid` runs, if it gathers speed. The others only spread.
pub(super) fn nature(fluid: Fluid) -> Option<Nature> {
    match fluid {
        Fluid::Water => Some(Nature {
            pulls: 6,
            slows: 1024,
            rough: 3000,
        }),
        Fluid::Lava | Fluid::Aether => None,
    }
}

/// How much more what falls over an edge is pulled there (8ths).
const STEEP: i64 = 18;
/// Thinner than this (steps) it gathers none, so a film comes to rest.
const FILM: i64 = 4;
/// Its bed slows it as if it was so many steps deeper: even a film doesn't
/// stop at once.
const THIN: i64 = 200;
/// How much of the difference to the water under it goes a round (1 of).
const DRAGS: i64 = 256;
/// As fast as this it doesn't spread sideways at all.
const HOLDS: i64 = 400;
/// What a plate's climb takes off the square of its speed, and how many it
/// climbs at once.
const CLIMB: i64 = 91_000;
const STEPS: i64 = 2;
/// Slower than this it falls straight down, and isn't any faster for it.
const FALLS: i64 = 100;
/// The tallest (plates) of the land's falls that are known for one.
const TALLEST: i64 = 256;
/// What's as deep as this (steps) goes on by whole steps.
const THICK: i64 = 8;
/// As deep as this (steps) it spreads at least so much, however fast it is.
const DEEP: i64 = 24;
const EVENS: i64 = 8;
/// It runs down so many plates a stud, the steeper the faster it gets; off
/// what's higher it only falls.
const SLOPE: i64 = 6;

/// What's in the cell beside, and under that.
#[derive(Clone, Copy, Default)]
struct Side {
    shut: bool,
    held: i16,
    /// How far (plates) what goes there falls, if it isn't a film.
    drop: i16,
    /// The land's own water takes it in.
    sea: bool,
}

/// The cell beside `c`, by `BESIDE`.
fn beside(c: Cell, way: usize) -> Cell {
    let (dx, dz) = BESIDE[way];
    (c.0 + dx, c.1, c.2 + dz)
}

fn root(v: i64) -> i64 {
    (v.max(0) as f64).sqrt() as i64
}

impl Running<'_> {
    /// What's `beside` cell `c`, which holds `mine`.
    fn side(&mut self, c: Cell, mine: Held, way: usize) -> Side {
        let to = beside(c, way);
        let at = self.cells.place(self.land, to);
        let other = self.cells.held_at(at);
        if self.keeps_out((c, mine), (to, other)) || self.cells.blocked_at(self.land, to, at) {
            return Side {
                shut: true,
                ..Side::default()
            };
        }
        let (held, lands, _) = other;
        let it = Side {
            held: held as i16,
            ..Side::default()
        };
        if held >= CELL {
            return it;
        }
        let under = (to.0, to.1 - 1, to.2);
        let at = self.cells.place(self.land, under);
        let (b, under_lands, f) = self.cells.held_at(at);
        let full = b >= CELL && f == mine.2;
        Side {
            drop: if full || mine.0 < FILM {
                0
            } else {
                let room = self.cells.room(self.land, under, at, SLOPE);
                room.unwrap_or(1) as i16
            },
            sea: lands || held == 0 && full && under_lands || mine.1 && self.joins(c, under),
            ..it
        }
    }

    /// Whether the land's own water goes on right down there, from `c` or a little
    /// under it: water of its own beside that, in `from`, runs down to it already,
    /// as it's drawn, and nothing runs out. (What's dug beside it has a floor of
    /// its own.) Further down only if that stands in its column all the way, as
    /// in the land's falls: a lake let out at the top of a cliff has a bed.
    fn joins(&mut self, from: Cell, c: Cell) -> bool {
        for down in 0..TALLEST {
            if down >= LEAP / UNITS_PER_PLATE as i64 {
                let (held, lands, _) = self.held((from.0, c.1 - down, from.2));
                if held == 0 || !lands {
                    return false;
                }
            }
            let c = (c.0, c.1 - down, c.2);
            let at = self.cells.place(self.land, c);
            if let (1.., true, Fluid::Water) = self.cells.held_at(at) {
                return true;
            }
            if self.cells.blocked_at(self.land, c, at) {
                return false;
            }
        }
        false
    }

    /// What slows water in `c` down for a round.
    fn slowed(&mut self, c: Cell, (a, fluid, by): (i64, Fluid, Nature), v: [i64; 2]) -> [i64; 2] {
        let under = (c.0, c.1 - 1, c.2);
        let (b, lands, f) = self.held(under);
        if b >= CELL && f == fluid {
            let u = self.cells.speed(self.land, under).map(i64::from);
            let take: [i64; 2] = std::array::from_fn(|k| (v[k] - u[k]) / DRAGS);
            if !lands && take != [0; 2] {
                let u = std::array::from_fn(|k| (u[k] + take[k]) as i16);
                self.cells.set_speed(self.land, under, u);
            }
            return std::array::from_fn(|k| v[k] - take[k] - v[k].signum());
        }
        let fast = v[0].abs().max(v[1].abs()) + v[0].abs().min(v[1].abs()) / 2;
        let part = self.chance(c);
        v.map(|v| {
            let much = v.abs() * WHOLE;
            let by = much / by.slows + much / by.rough * fast / (a + THIN);
            let by = (by + part) / WHOLE + i64::from(fast < FALLS);
            v.signum() * (v.abs() - by).max(0)
        })
    }

    /// Where what runs `way` against something solid gets to if that's no more
    /// than a step, and how fast (0 if it's too slow for it).
    fn climbs(&mut self, (c, fluid): (Cell, Fluid), way: usize, v: i64) -> Option<(Cell, i64)> {
        let (dx, dz) = BESIDE[way];
        for up in 1..=STEPS {
            let over = (c.0, c.1 + up, c.2);
            if self.held(over).0 >= CELL || self.cells.blocked(self.land, over) {
                return None;
            }
            let to = (c.0 + dx, c.1 + up, c.2 + dz);
            let (h, lands, f) = self.held(to);
            if !self.cells.blocked(self.land, to) {
                let takes = h < CELL && !lands && (h == 0 || f == fluid);
                return takes.then(|| (to, root(v * v - up * CLIMB)));
            }
        }
        None
    }

    /// Have what's in `c`, `mine`, on something that holds it up, run on for
    /// a round as is its nature. Returns whether any moved.
    pub(super) fn run(&mut self, c: Cell, mine: Held, by: Nature) -> bool {
        let (a, natural, fluid) = mine;
        let sides = [0, 1, 2, 3].map(|way| self.side(c, mine, way));
        let old = self.cells.speed(self.land, c).map(i64::from);
        let mut v = old;
        if v != [0; 2] {
            v = self.slowed(c, (a, fluid, by), v);
        }
        if a >= FILM {
            let high = |s: &Side| match s {
                s if s.shut => a,
                // (Natural water doesn't spill over the same lower down.)
                s if natural && s.sea => a,
                s if s.drop > 0 => -CELL * i64::from(s.drop) * STEEP / 8,
                s => i64::from(s.held),
            };
            for (k, v) in v.iter_mut().enumerate() {
                let [mut pos, mut neg] = [high(&sides[2 * k]), high(&sides[2 * k + 1])];
                // (What runs on from an edge isn't pulled back to it: it has
                // paid for coming up that.)
                if *v >= FALLS {
                    neg = neg.max(0);
                } else if *v <= -FALLS {
                    pos = pos.max(0);
                }
                let pull = (neg - pos) * by.pulls / 64;
                *v = (*v + pull).clamp(-FASTEST, FASTEST);
            }
        }
        let fast = root(v[0] * v[0] + v[1] * v[1]);
        // (Less than a step goes now and then, or thin water would stop.)
        let part = if fast < FALLS || a >= THICK {
            WHOLE / 2
        } else {
            self.chance(c)
        };
        // (What lies on more water doesn't climb, or pools would slop over
        // their walls.)
        let on_bed = self.cells.blocked(self.land, (c.0, c.1 - 1, c.2));
        let mut left = a;
        let mut next = v;
        // By its speed, the way it's fastest first.
        let first = usize::from(v[1].abs() > v[0].abs());
        for k in [first, 1 - first] {
            let speed = v[k].abs();
            if speed == 0 {
                continue;
            }
            let way = 2 * k + usize::from(v[k] < 0);
            let s = sides[way];
            let goes = ((a * speed + part) / WHOLE).min(left);
            if !s.shut {
                if natural && s.sea {
                    continue;
                }
                let goes = if s.sea {
                    goes
                } else {
                    goes.min(CELL - i64::from(s.held))
                };
                self.give((beside(c, way), s), (goes, fluid), v);
                left -= goes;
            } else if let Some((to, still)) = self.climbs((c, fluid), way, speed).filter(|_| on_bed)
            {
                if still == 0 {
                    // (As a slope does.)
                    next[k] -= v[k].signum() * (CELL * by.pulls * STEEP / 512).min(speed);
                    continue;
                }
                let h = self.held(to).0;
                let goes = goes.min(CELL - h);
                if goes > 0 {
                    let mut up = v;
                    up[k] = v[k].signum() * still;
                    self.cells
                        .pour(self.land, to, (h, goes, fluid), up.map(|v| v as i16));
                    self.wake(to);
                    left -= goes;
                }
            } else {
                next = turned(next, k, &sides);
            }
        }
        // And to all sides, the lowest first.
        // (Or what's deep would have a surface that goes up and down in waves.)
        let least = if a >= DEEP { EVENS } else { 0 };
        let share = (SPREADS * (HOLDS - fast).max(0) / HOLDS).max(least);
        if share > 0 {
            for way in lowest_first(&sides) {
                let s = sides[way];
                let here = if natural { a } else { left };
                if s.shut || natural && s.sea {
                    continue;
                }
                let h = match s.sea {
                    true => i64::from(s.held),
                    false => self.held(beside(c, way)).0,
                };
                if h + 1 >= here {
                    continue;
                }
                // (At least a step, if it's slow.)
                let goes = ((here - h) * share / 256).max(i64::from(fast < FALLS));
                self.give((beside(c, way), s), (goes, fluid), v);
                left -= goes;
            }
        }
        let moved = left != a;
        let runs = moved || fast >= FALLS && next != [0; 2];
        if !runs {
            next = [0; 2];
        } else if !moved && a >= THICK {
            // (There's no room for it.)
            next = next.map(|v| v / 2);
        }
        if next != old {
            self.cells.set_speed(self.land, c, next.map(|v| v as i16));
        }
        if moved && !natural {
            self.hold(c, left, fluid);
        }
        runs
    }

    /// Some number under [`WHOLE`], for cell `c` this round: over any few
    /// rounds evenly spread, so that what runs steadily goes on steadily.
    fn chance(&self, c: Cell) -> i64 {
        // (Steps of the golden ratio; cells beside start elsewhere.)
        let (x, y, z) = c;
        (self.round * 2531 + x * 1741 + y * 977 + z * 3093).rem_euclid(WHOLE)
    }

    /// `goes` of what runs at `v` goes to the cell beside.
    fn give(&mut self, (to, s): (Cell, Side), (goes, fluid): (i64, Fluid), v: [i64; 2]) {
        if goes > 0 && !s.sea {
            let h = self.held(to).0;
            self.cells
                .pour(self.land, to, (h, goes, fluid), v.map(|v| v as i16));
        }
    }
}

/// The ways to `sides`, by how much is there. (Always four, so it needn't be a
/// sort that's ready for any number: that took a tenth of `run`.)
fn lowest_first(sides: &[Side; 4]) -> [usize; 4] {
    // (The same height: in order.)
    let mut by: [i16; 4] = std::array::from_fn(|way| sides[way].held << 2 | way as i16);
    for (i, j) in [(0, 1), (2, 3), (0, 2), (1, 3), (1, 2)] {
        (by[i], by[j]) = (by[i].min(by[j]), by[i].max(by[j]));
    }
    by.map(|k| (k & 3) as usize)
}

/// How what runs at `v` goes on that has something solid in its way along
/// axis `k`: a part of that turns along it, the way it goes already, or else
/// where it's lower.
fn turned(v: [i64; 2], k: usize, sides: &[Side; 4]) -> [i64; 2] {
    let j = 1 - k;
    let [pos, neg] = [sides[2 * j], sides[2 * j + 1]];
    let to = match v[j] {
        1.. if !pos.shut => 1,
        ..=-1 if !neg.shut => -1,
        0 if !pos.shut && (neg.shut || pos.held <= neg.held) => 1,
        0 if !neg.shut => -1,
        _ => 0,
    };
    let mut out = v;
    if to == 0 {
        out[k] = v[k] / 2;
        return out;
    }
    out[k] = v[k] - v[k] / 4 - v[k].signum();
    out[j] = to * root(v[j] * v[j] + (v[k] * v[k] - out[k] * out[k]) * 15 / 16).min(FASTEST);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_spreads_to_the_lowest_first_and_in_order_to_those_as_high() {
        for k in 0..256 {
            let held = [k & 3, k >> 2 & 3, k >> 4 & 3, k >> 6].map(|h| h as i16 * 21);
            let sides = held.map(|held| Side {
                held,
                ..Side::default()
            });
            let mut want = [0, 1, 2, 3];
            want.sort_by_key(|&w| held[w]);
            assert_eq!(lowest_first(&sides), want, "{held:?}");
        }
    }
}
