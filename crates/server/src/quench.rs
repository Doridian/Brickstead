//! Two fluids that touch: one of them hardens (`Fluid::hardens`: lava in
//! water, aether in either), into a plate where it was. `flow.rs` finds
//! where, as it works through the cells that move, and notes it down; each
//! time it's lava's turn the notes are gone through here.
//!
//! - One of the two has to be loose. The land's own lava and water lie side
//!   by side for good, or it would change just because somebody came near.
//! - It takes `ENOUGH` of both. So running lava can't pave the sea without
//!   end: some way out it's too thin, and lies there as it would on land.
//!   What's hardened keeps the rest apart, which ends it everywhere else.
//! - Of the other, what's loose in the cell that touched boils off. Seas
//!   and lakes stay as they are.
//! - Only the land's own lava and aether leave anything rare, once, as what
//!   runs in after it is loose. So a spring by a lava lake makes basalt for
//!   ever, but no more obsidian than there was lava.
//! - Nothing hardens where somebody, an animal or something loose is, or
//!   right over somebody's head: it waits till they've gone.
//!
//! Players are sent the plate while the fluid's still there, and then that
//! it's gone, which is how they know to let off steam
//! (`terrain/steam.rs`).

use std::collections::VecDeque;

use brickstead_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use brickstead_common::orientation::Orientation;
use brickstead_common::quick::Set;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::BrickKind;
use brickstead_common::water::{CELL, Fluid};
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use crate::Server;
use crate::edits::Changing;
use crate::flow::{Cell, Solid, cell_box, section_of};

/// How much (steps) of each there has to be: an eighth of a cell.
pub(crate) const ENOUGH: i64 = CELL / 8;
/// Most plates made in a turn, and most notes looked at.
const AT_ONCE: usize = 48;
const LOOKS: usize = 256;
/// Most notes kept.
const MOST: usize = 1 << 13;
/// How far (units) over people's heads stays open, for them to get out.
const WAY_OUT: f64 = 40.0;
/// How far (units) to each side of them does: they move on meanwhile.
const ASIDE: f64 = 2.0;

/// What's in a cell: how much, whether it's natural, and of what.
type Held = (i64, bool, Fluid);

/// Where two fluids touch: the cell that hardens, and the one that makes it.
/// (Rain does by itself: then it's the same one.)
type Meet = (Cell, Cell);

#[derive(Default)]
pub(crate) struct Meets {
    queue: VecDeque<Meet>,
    waiting: Set<Meet>,
}

impl Meets {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Note down `m`. False if there are too many.
    fn note(&mut self, m: Meet) -> bool {
        if self.waiting.contains(&m) {
            return true;
        }
        let room = self.queue.len() < MOST;
        if room {
            self.waiting.insert(m);
            self.queue.push_back(m);
        }
        room
    }

    fn next(&mut self) -> Option<Meet> {
        let m = self.queue.pop_front()?;
        self.waiting.remove(&m);
        Some(m)
    }
}

/// Whether `a` hardens where `b` touches it.
fn hardens(a: Held, b: Held) -> bool {
    a.0 >= ENOUGH && b.0 >= ENOUGH && !(a.1 && b.1) && a.2.hardens(b.2, a.1).is_some()
}

/// Whoever and whatever nothing hardens in.
struct There {
    /// People, and animals.
    alive: Vec<(DVec3, DVec3)>,
    loose: Vec<WorldBox>,
}

enum Outcome {
    Made,
    /// Somebody's in the way.
    Waits,
    /// They don't touch any more.
    Over,
}

impl Server {
    /// What's in cell `c`, `mine`, touches what's in `n`, `other`.
    pub(crate) fn meet(&mut self, (c, mine): (Cell, Held), (n, other): (Cell, Held)) {
        let m = if hardens(mine, other) {
            (c, n)
        } else if hardens(other, mine) {
            (n, c)
        } else {
            return;
        };
        if !self.flow.meets.note(m) {
            // (It'll find out again.)
            self.flow.wake(c);
        }
    }

    /// Rain falls on what's in cell `c`.
    pub(crate) fn rain_in(&mut self, c: Cell) {
        self.flow.meets.note((c, c));
    }

    /// Harden the lava in `cells` and, where it can be two by two, beside
    /// them, however little there is: more has run over it. At once, as it's
    /// gone with the next turn.
    pub(crate) fn crust_over(&mut self, cells: &[Cell]) {
        if cells.is_empty() {
            return;
        }
        let there = self.all_there();
        let mut solid = std::mem::take(&mut self.flow.solid);
        let mut at = Changing::default();
        let mut made = 0;
        for &c in cells {
            if made >= AT_ONCE {
                break;
            }
            let (x, z) = (c.0 & !1, c.2 & !1);
            for n in [(0, 0), (1, 0), (0, 1), (1, 1)].map(|d| (x + d.0, c.1, z + d.1)) {
                let (a, natural, fluid) = self.held(n);
                if (1..ENOUGH).contains(&a) && !natural && fluid == Fluid::Lava {
                    self.hold(n, ENOUGH, fluid);
                }
            }
            if let Outcome::Made = self.harden(&mut solid, (c, c), &there, &mut at) {
                made += 1;
            }
        }
        self.all_changed(at);
        self.flow.solid = solid;
    }

    /// Harden what has met, as much as a turn has time for.
    pub(crate) fn quench(&mut self) {
        if self.flow.meets.queue.is_empty() {
            return;
        }
        let there = self.all_there();
        // (What's known of the cells stays true, but for those filled here.)
        let mut solid = std::mem::take(&mut self.flow.solid);
        let mut at = Changing::default();
        let mut made = 0;
        for _ in 0..self.flow.meets.queue.len().min(LOOKS) {
            if made >= AT_ONCE {
                break;
            }
            let Some(m) = self.flow.meets.next() else {
                break;
            };
            match self.harden(&mut solid, m, &there, &mut at) {
                Outcome::Made => made += 1,
                Outcome::Waits => {
                    self.flow.meets.note(m);
                }
                Outcome::Over => {}
            }
        }
        self.all_changed(at);
        self.flow.solid = solid;
    }

    fn all_there(&self) -> There {
        let mut alive = self.people_about();
        for (lo, hi) in &mut alive {
            *lo -= DVec3::new(ASIDE, 0.0, ASIDE);
            *hi += DVec3::new(ASIDE, WAY_OUT, ASIDE);
        }
        alive.extend(self.fauna.animals.iter().map(|a| a.room()));
        let loose = (self.constructs.iter())
            .map(|c| self.physics.bounds(c.body))
            .collect();
        There { alive, loose }
    }

    /// Whether anybody or anything loose is in `b`.
    fn is_taken(&self, b: WorldBox, there: &There) -> bool {
        // (Things lie a hair inside of one another.)
        let (min, max) = (b.min.as_dvec3() + 0.5, b.max.as_dvec3() - 0.5);
        let hit = |&(lo, hi): &(DVec3, DVec3)| lo.cmplt(max).all() && hi.cmpgt(min).all();
        there.alive.iter().any(hit)
            || there.loose.iter().any(|l| l.intersects(b))
                && self.physics.boxes_in(b, None).iter().any(hit)
    }

    /// Harden what's in cell `c`, for touching what's in `by`.
    fn harden(
        &mut self,
        solid: &mut Solid,
        (c, by): Meet,
        there: &There,
        at: &mut Changing,
    ) -> Outcome {
        let mine = self.held(c);
        let rain = by == c;
        let other = if rain {
            (CELL, false, Fluid::Water)
        } else {
            self.held(by)
        };
        if !hardens(mine, other) || self.blocked(solid, c) {
            return Outcome::Over;
        }
        let Some(colour) = mine.2.hardens(other.2, mine.1) else {
            return Outcome::Over;
        };
        // Four at once where there's as much of it, as it goes cold a little
        // way in: a quarter as many bricks.
        let corner = (c.0 & !1, c.1, c.2 & !1);
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| (corner.0 + x, c.1, corner.2 + z));
        let alike = four.iter().all(|&n| {
            let (amount, natural, fluid) = self.held(n);
            amount >= ENOUGH && (natural, fluid) == (mine.1, mine.2) && !self.blocked(solid, n)
        });
        let whole = WorldBox {
            min: cell_box(four[0]).min,
            max: cell_box(four[3]).max,
        };
        let (name, cells, bounds) = if alike && !self.is_taken(whole, there) {
            ("plate_2x2", &four[..], whole)
        } else if !self.is_taken(cell_box(c), there) {
            ("plate_1x1", std::slice::from_ref(&c), cell_box(c))
        } else {
            return Outcome::Waits;
        };
        let Some(shape) = self.reg.by_name(name) else {
            return Outcome::Over;
        };
        let brick = Brick {
            kind: BrickKind { shape, colour },
            pos: bounds.min,
            orient: Orientation::IDENTITY,
            // (What the land's own leaves is the land's, and a volcano's.
            // The rest lies there as debris does, on the fluid if need be.)
            flags: if mine.1 || self.hot.has(c) {
                BrickFlags::NATURAL
            } else {
                BrickFlags::RESTING
            },
            state: 0,
        };
        self.flatten(&brick);
        if let Err(err) = self.put_one_in(brick, at) {
            log::warn!("nothing hardened at {}: {err:?}", brick.pos);
            return Outcome::Over;
        }
        for &n in cells {
            self.hold(n, 0, mine.2);
            solid.entry(section_of(n)).or_default().insert(n, true);
        }
        if !rain && !other.1 {
            self.hold(by, 0, other.2);
            self.stir(cell_box(by));
        }
        self.stir(bounds);
        let beside = I64Vec3::new(
            UNITS_PER_STUD as i64,
            UNITS_PER_PLATE as i64,
            UNITS_PER_STUD as i64,
        );
        let round = WorldBox {
            min: bounds.min - beside,
            max: bounds.max + beside,
        };
        if there.loose.iter().any(|l| l.intersects(round)) {
            self.wake_near(round);
        }
        Outcome::Made
    }
}
