//! Builds that break under their own weight (the rule `collapse`;
//! docs/survival.md §7a). Where somebody has built or broken something,
//! what hangs together there is gathered, a bit each tick, and a thread of
//! its own (`ahead.rs`) works out which studs bear too much (`solve.rs`).
//! What they held falls (`falling.rs`).
//!
//! Gathering takes some 2 µs a brick; solving 40 to 650 ms for 4000 of them,
//! and 3 s for the worst there is (`what_strain_costs`).

use std::collections::VecDeque;

use brickstead_common::connect;
use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::{Map, Set};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::{Brick, BrickKey};

use brickstead_worldgen::realms::space;

use crate::{Server, TICK_HZ};

mod solve;

/// As much as so many 2 × 4 bricks weigh is what one stud holds, with
/// toughness 1: bricks that each hang on half of the last reach 32 studs
/// (11 m) out.
const GRIP: f64 = 100.0;
/// How big one of those is (cubic units).
const BRICK: f64 = 40.0 * 20.0 * 12.0;
/// How long after something's changed it's looked at (ticks): time to put a
/// prop under it.
const AFTER: u64 = TICK_HZ as u64;
/// Jobs that build or break are waited for, as what's half done may not hold,
/// but for no longer than this.
const JOBS: u64 = 60 * TICK_HZ as u64;
/// Bricks gathered a tick, and for a build in all: those further off than
/// that from the change are taken to stand.
const A_TICK: usize = 300;
const MOST: usize = connect::SEARCH_LIMIT;

/// What hangs together round a brick.
struct Gathering {
    /// Nearest first; those from `next` on haven't been asked what they're
    /// joined to.
    bricks: Vec<Brick>,
    keys: Set<BrickKey>,
    next: usize,
    /// The sections it's looked at, as they were.
    seen: Map<SectionPos, Option<u64>>,
}

/// What a thread's to work out: the bricks, and whether each stands by
/// itself.
#[derive(Default)]
pub struct Task {
    bricks: Vec<(Brick, bool)>,
    grip: f64,
}

/// What's known of builds that may not hold.
#[derive(Default)]
pub(crate) struct Strains {
    /// Bricks round which something changed, and when.
    waiting: VecDeque<(BrickKey, u64)>,
    there: Set<BrickKey>,
    now: Option<Gathering>,
    /// What's being worked out: from which brick, and the sections it's in.
    asked: Option<(Brick, Map<SectionPos, Option<u64>>)>,
}

impl Strains {
    fn note(&mut self, b: &Brick, now: u64) {
        if self.there.insert(b.key()) {
            self.waiting.push_back((b.key(), now));
        }
    }
}

/// What breaks off of `task`, each piece of it by itself.
pub fn solve(reg: &ShapeRegistry, task: Task) -> Vec<Vec<Brick>> {
    let bricks: Vec<Brick> = task.bricks.iter().map(|(b, _)| *b).collect();
    let piece = |(b, fixed): &(Brick, bool)| {
        let shape = reg.get(b.kind.shape);
        let boxes = shape.into_iter().flat_map(|s| s.placed_solid(b.orient));
        let (mut big, mut at) = (0.0, glam::DVec3::ZERO);
        for s in boxes {
            let (lo, hi) = (s.min.as_dvec3(), s.max.as_dvec3());
            let size = (hi - lo).element_product();
            big += size;
            at += (lo + hi) / 2.0 * size;
        }
        let at = b.pos.as_dvec3() + if big > 0.0 { at / big } else { at };
        solve::Piece {
            at,
            weight: big / BRICK * space::weight(at.y),
            fixed: *fixed,
        }
    };
    let pieces: Vec<_> = task.bricks.iter().map(piece).collect();
    let studs = connect::studs(reg, &bricks).into_iter();
    let studs = studs.map(|s| solve::Stud {
        a: s.a,
        b: s.b,
        at: s.at.as_dvec3(),
        way: s.way.vec().as_dvec3(),
        good: s.good as f64,
    });
    let parts = solve::breaks(&pieces, studs.collect(), task.grip);
    let of = |part: Vec<usize>| part.into_iter().map(|i| bricks[i]).collect();
    parts.into_iter().map(of).collect()
}

impl Server {
    /// Something was built or broken beside each of `bricks` (or is them).
    pub(crate) fn strain(&mut self, bricks: &[Brick]) {
        if !self.rules.collapse {
            return;
        }
        for b in bricks.iter().filter(|b| !b.flags.anchors()) {
            self.strains.note(b, self.ticks);
        }
    }

    /// A tick's share of finding out what doesn't hold.
    pub(crate) fn bear(&mut self) {
        if !self.rules.collapse {
            if !self.strains.waiting.is_empty() {
                self.strains = Strains::default();
            }
            return;
        }
        if self.strains.asked.is_some() {
            return; // One at a time.
        }
        let Some(mut g) = self.strains.now.take().or_else(|| self.next_strained()) else {
            return;
        };
        for _ in 0..A_TICK {
            if g.next == g.bricks.len() || g.bricks.len() >= MOST {
                self.have_solved(g);
                return;
            }
            let b = g.bricks[g.next];
            g.next += 1;
            if b.flags.anchors() {
                continue;
            }
            for n in self.held_by(&b, &mut g.seen) {
                if g.keys.insert(n.key()) {
                    g.bricks.push(n);
                }
            }
        }
        self.strains.now = Some(g);
    }

    /// The next place to look at, if it's time.
    fn next_strained(&mut self) -> Option<Gathering> {
        let busy = self.clients.iter().any(|c| !c.works.is_idle());
        let wait = if busy { JOBS } else { AFTER };
        while let Some(&(key, since)) = self.strains.waiting.front() {
            if self.ticks < since + wait {
                return None;
            }
            self.strains.waiting.pop_front();
            // (Not if it was gathered with another.)
            if !self.strains.there.remove(&key) {
                continue;
            }
            let found = self.world.find(&self.reg, key);
            let Some(b) = found.and_then(|r| self.world.get(r)) else {
                continue;
            };
            let b = self.as_it_lies(b);
            if !b.flags.anchors() {
                return Some(Gathering {
                    bricks: vec![b],
                    keys: Set::from_iter([b.key()]),
                    next: 0,
                    seen: Map::default(),
                });
            }
        }
        None
    }

    fn have_solved(&mut self, g: Gathering) {
        let first = g.bricks[0];
        if !self.is_as(&g.seen) {
            self.strains.note(&first, self.ticks);
            return;
        }
        for k in &g.keys {
            self.strains.there.remove(k);
        }
        // (Nothing to work out for the many that stand on the land itself
        // with nothing on them.)
        let whole = |i: usize, b: &Brick| b.flags.anchors() || i >= g.next;
        let bricks = g.bricks.iter().enumerate();
        let task = Task {
            bricks: bricks.map(|(i, b)| (*b, whole(i, b))).collect(),
            grip: GRIP * self.rules.toughness as f64,
        };
        self.strains.asked = Some((first, g.seen));
        match &mut self.ahead {
            Some(ahead) => ahead.ask_strain(task),
            None => {
                let parts = solve(&self.reg, task);
                self.give_way(parts);
            }
        }
    }

    fn is_as(&self, seen: &Map<SectionPos, Option<u64>>) -> bool {
        seen.iter().all(|(&pos, &v)| self.version(pos) == v)
    }

    /// `parts` of what was asked for don't hold.
    pub(crate) fn give_way(&mut self, parts: Vec<Vec<Brick>>) {
        let Some((first, seen)) = self.strains.asked.take() else {
            return;
        };
        if parts.is_empty() || !self.rules.collapse {
            return;
        }
        if self.is_as(&seen) {
            parts.into_iter().for_each(|p| self.have_fall(p));
        } else {
            self.strains.note(&first, self.ticks);
        }
    }
}
