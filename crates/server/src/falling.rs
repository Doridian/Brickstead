//! What's left with nothing to hold it: looking for it, and having it fall.
//!
//! Looking takes 2 µs a brick, and up to 4096 of them hang together
//! (`connect::SEARCH_LIMIT`); taking those out of the world and telling
//! players as long again. So it's done a bit each tick (`A_TICK`), and a
//! great building starts to fall a few ticks late, but all of it at once.
//! Nothing's saved meanwhile, or it would hang in the air if the server
//! stopped right then.

use std::collections::VecDeque;
use std::collections::hash_map::Entry;

use brickstead_common::connect::{self, Found, Search};
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::quick::Map;
use brickstead_common::section::BrickFlags;
use brickstead_common::world::Brick;
use glam::DVec3;

use crate::Server;
use crate::edits::Changing;
use crate::sections::sections_round;

/// Bricks looked at, or taken out, a tick. (What hangs together is taken out
/// all at once, however much it is.)
const A_TICK: usize = 1000;
/// The same after a storm: in a dense city each takes 10 µs, and there's more
/// to look for nearly every tick.
const BLOWN_A_TICK: usize = 400;
/// As often as something changed where it's looking it starts anew, and then
/// does it all at once: somebody may be building there for good.
const TRIES: u32 = 4;
/// How long the land to fall to is waited for at most (ticks).
const LAND_TICKS: u32 = 15;

/// Bricks that may have nothing to hold them any more.
struct Loosened {
    freed: Vec<Brick>,
    /// Who cut them loose: they fall away from there.
    cutter: Option<DVec3>,
    /// A storm did: what's little, or too much with all that moves already,
    /// is gone with it.
    blown: bool,
    tries: u32,
}

/// Looking for what falls of some of them.
struct Looking {
    of: Loosened,
    search: Search,
    /// The sections it's looked at, as they were.
    seen: Map<SectionPos, Option<u64>>,
    /// What's found, to be taken out next.
    found: Option<Vec<Brick>>,
    /// How many ticks the land it falls to has been waited for.
    waited: u32,
}

#[derive(Default)]
pub(crate) struct Falls {
    waiting: VecDeque<Loosened>,
    /// What's known to have broken off, each piece together.
    broken: VecDeque<Vec<Brick>>,
    now: Option<Looking>,
}

impl Falls {
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty() && self.broken.is_empty() && self.now.is_none()
    }
}

impl Server {
    /// The components of those of `from` still in the world that reach no
    /// anchor.
    pub(crate) fn unheld(&mut self, from: &[Brick]) -> Vec<Vec<Brick>> {
        let from = self.as_they_are(from);
        let mut seen = Map::default();
        connect::unsupported_with(|b| self.held_by(b, &mut seen), &from)
    }

    /// Those of `from` still in the world.
    fn as_they_are(&mut self, from: &[Brick]) -> Vec<Brick> {
        // (Checked as it's come to: in worlds saved up to 0.2.2 all of a
        // stack that was set down counts as lying on something.)
        let from: Vec<Brick> = (from.iter())
            .filter_map(|b| self.world.get(self.world.find(&self.reg, b.key())?))
            .collect();
        from.into_iter().map(|b| self.as_it_lies(b)).collect()
    }

    /// What `b` is connected to, all it could be loaded and noted in `seen`.
    pub(crate) fn held_by(
        &mut self,
        b: &Brick,
        seen: &mut Map<SectionPos, Option<u64>>,
    ) -> Vec<Brick> {
        for pos in sections_round(self.reach(b)) {
            if let Entry::Vacant(new) = seen.entry(pos) {
                self.load(pos);
                new.insert(self.version(pos));
            }
        }
        (connect::connected(&self.reg, &self.world, b).into_iter())
            .map(|n| self.as_it_lies(n))
            .collect()
    }

    pub(crate) fn version(&self, pos: SectionPos) -> Option<u64> {
        self.world.section(pos).map(|s| s.version())
    }

    /// `b`, without `RESTING` if it lies on nothing.
    pub(crate) fn as_it_lies(&mut self, b: Brick) -> Brick {
        if !b.flags.contains(BrickFlags::RESTING) {
            return b;
        }
        self.load_around(self.reach(&b));
        if self.lies_on(&b, |_| true) {
            return b;
        }
        let flags = BrickFlags(b.flags.0 & !BrickFlags::RESTING.0);
        Brick { flags, ..b }
    }

    /// Have every component that can no longer reach an anchor from `freed`
    /// fall, pushed over away from `cutter`: this tick or in the next few.
    pub(crate) fn detach_unsupported(&mut self, freed: Vec<Brick>, cutter: Option<DVec3>) {
        self.look_for(freed, cutter, false);
    }

    /// The same for what a storm tore loose.
    pub(crate) fn blow_loose(&mut self, freed: Vec<Brick>) {
        self.strain(&freed);
        self.look_for(freed, None, true);
    }

    /// Have `bricks` fall, though they're still joined to others: those
    /// studs have given way.
    pub(crate) fn have_fall(&mut self, bricks: Vec<Brick>) {
        self.falls.broken.push_back(bricks);
    }

    /// The next of those, as it is, to be taken out.
    fn next_broken(&mut self) -> Option<Looking> {
        let bricks = self.falls.broken.pop_front()?;
        let bricks = self.as_they_are(&bricks);
        let seen = (bricks.iter().map(|b| SectionPos::containing(b.pos)))
            .map(|pos| (pos, self.version(pos)))
            .collect();
        Some(Looking {
            of: Loosened {
                freed: bricks.clone(),
                cutter: None,
                blown: false,
                tries: 0,
            },
            search: Search::new(Vec::new()),
            seen,
            found: (!bricks.is_empty()).then_some(bricks),
            waited: 0,
        })
    }

    fn look_for(&mut self, freed: Vec<Brick>, cutter: Option<DVec3>, blown: bool) {
        if !freed.is_empty() {
            self.falls.waiting.push_back(Loosened {
                freed,
                cutter,
                blown,
                tries: 0,
            });
        }
    }

    /// Have a tick's worth of what's come loose fall.
    pub(crate) fn let_fall(&mut self) {
        if self.falls.is_empty() {
            self.know_joints_ahead();
        }
        let now = self.falls.now.as_ref().map(|l| &l.of);
        let blown = (now.into_iter().chain(&self.falls.waiting)).all(|l| l.blown);
        self.fall(if blown { BLOWN_A_TICK } else { A_TICK });
    }

    /// Have all fall that's come loose.
    pub(crate) fn all_fall(&mut self) {
        self.fall(usize::MAX);
    }

    /// Whether the land `bricks` would fall to first is loaded; if it isn't
    /// it's being made. (Loaded as they start to fall it took 5 to 8 ms, on
    /// four threads.)
    fn is_land_ready(&mut self, bricks: &[Brick]) -> bool {
        if self.ahead.is_none() {
            return true;
        }
        let round = (bricks.iter().map(|b| self.reach(b))).reduce(|a, b| WorldBox {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        });
        let round = round.map(|b| self.physics.surroundings(b));
        let mut ready = true;
        for part in round.into_iter().flatten() {
            ready &= self.make_ahead(part);
        }
        ready
    }

    fn fall(&mut self, most: usize) {
        // (After a storm it's many little bits, close together.)
        let mut at = Changing::default();
        self.fall_a_bit(most, &mut at);
        self.all_changed(at);
    }

    fn fall_a_bit(&mut self, most: usize, at: &mut Changing) {
        let mut left = most;
        let mut at_once = most == usize::MAX;
        if let Some(l) = &self.falls.now
            && l.seen.iter().any(|(&p, &v)| self.version(p) != v)
        {
            let l = self.falls.now.take().expect("just seen");
            let tries = l.of.tries + 1;
            if tries >= TRIES {
                left = usize::MAX;
                at_once = true;
            }
            self.falls.waiting.push_front(Loosened { tries, ..l.of });
        }
        loop {
            let now = self.falls.now.take().or_else(|| self.next_broken());
            let mut now = match now {
                Some(now) => now,
                None => {
                    let Some(of) = self.falls.waiting.pop_front() else {
                        return;
                    };
                    Looking {
                        search: Search::new(self.as_they_are(&of.freed)),
                        of,
                        seen: Map::default(),
                        found: None,
                        waited: 0,
                    }
                }
            };
            let found = match now.found.take() {
                Some(bricks) => Found::Falls(bricks),
                None => (now.search).go_on(&mut left, |b| self.held_by(b, &mut now.seen)),
            };
            match found {
                // (What else waits has the next tick.)
                Found::Done if at_once && most != usize::MAX => return,
                Found::Done => continue,
                Found::More => {
                    self.falls.now = Some(now);
                    return;
                }
                // (Not on top of a lot else in one tick.)
                Found::Falls(bricks) if !at_once && bricks.len() > left && left < most => {
                    now.found = Some(bricks);
                    self.falls.now = Some(now);
                    return;
                }
                Found::Falls(bricks)
                    if !at_once && now.waited < LAND_TICKS && !self.is_land_ready(&bricks) =>
                {
                    now.waited += 1;
                    now.found = Some(bricks);
                    self.falls.now = Some(now);
                    return;
                }
                Found::Falls(bricks) => {
                    left = left.saturating_sub(bricks.len());
                    // Grass whose ground is gone is gone with it, rather
                    // than lying about as a hundred loose tufts.
                    let gone = now.of.blown && self.is_blown_away(&bricks);
                    if gone || bricks.iter().all(|b| self.is_soft(b)) {
                        bricks.iter().for_each(|b| self.take_one_out(b, at));
                    } else {
                        self.lift_out(bricks, now.of.cutter);
                    }
                    // (That's no reason to start anew.)
                    for (&pos, version) in &mut now.seen {
                        *version = self.version(pos);
                    }
                    self.falls.now = Some(now);
                }
            }
        }
    }
}
