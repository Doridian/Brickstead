//! A job that sets something down loose, as one thing (a vehicle, a
//! contraption), and undoing it.
//!
//! Its pieces are never in the world: it takes as long as laying them would,
//! and then it's there, or, undone, gone. What it takes leaves the bag as it
//! comes to be, all at once, and that very stuff comes back as it's undone.
//! So whoever stops, leaves or dies before that has lost nothing.

use std::sync::Arc;
use std::sync::mpsc::{TryRecvError, channel};

use glam::{DVec3, I64Vec3};
use superbrick_common::cable::Cable;
use superbrick_common::craft::Craft;
use superbrick_common::goals::Feat;
use superbrick_common::lattice::WorldBox;
use superbrick_common::plan::Bill;
use superbrick_common::power;
use superbrick_common::protocol::ServerMsg;
use superbrick_common::protocol::works::{Stage, Want};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::survival::bag::{Bag, ROOM};
use superbrick_common::threads::{self, OnceLock};
use superbrick_common::world::Brick;

use super::{AGAIN, BEHIND, PATIENCE, Run, Site, Step, Way};
use crate::Server;
use crate::crafts::{BETWEEN, HIGHEST};

/// Something that's one loose thing, or is to be.
pub(super) struct Whole {
    /// Where it was said to go.
    pub bricks: Vec<Brick>,
    pub cables: Vec<Cable>,
    bill: Bill,
    /// It as it was set down, while it's there.
    pub stands: Option<Stands>,
}

pub(super) struct Stands {
    /// Which construct it is.
    id: u32,
    /// Its pieces where they came to be.
    bricks: Vec<Brick>,
    /// How full its batteries were.
    full: f32,
    /// What it took out of the bag.
    paid: Bag,
}

impl Whole {
    pub fn len(&self) -> usize {
        self.bricks.len() + self.cables.len()
    }
}

/// `craft` as something that can be set down, if it's all as it should be.
fn checked(reg: &ShapeRegistry, craft: &Craft) -> Option<Box<Whole>> {
    let (bricks, cables) = craft.sound(reg)?;
    Some(Box::new(Whole {
        bill: Bill::of(reg, &craft.bricks),
        bricks,
        cables,
        stands: None,
    }))
}

/// `run` is about what came of that. Whether anything did.
fn take_checked(run: &mut Run, got: Option<Box<Whole>>) -> bool {
    run.of = got.as_ref().map_or(run.of, |w| w.len() as u32);
    run.whole = got;
    run.whole.is_some()
}

/// What went out of a bag that was `before` and is `after`.
fn spent(before: &Bag, after: &Bag) -> Bag {
    let mut paid = before.clone();
    for (c, n) in &mut paid.stuff {
        *n -= after.stuff.get(c).copied().unwrap_or(0).min(*n);
    }
    for (name, n) in &mut paid.parts {
        *n -= after.parts.get(name).copied().unwrap_or(0).min(*n);
    }
    paid.stuff.retain(|_, n| *n > 0);
    paid.parts.retain(|_, n| *n > 0);
    paid
}

/// `bag` without what all of `bricks` take. None if it's not all there.
fn without(reg: &ShapeRegistry, bag: &Bag, bricks: &[Brick]) -> Option<Bag> {
    let mut left = bag.clone();
    bricks
        .iter()
        .all(|b| left.spend(reg, b.kind))
        .then_some(left)
}

/// What `bricks` are, whatever order they're in and however their switches
/// are thrown and doors stand.
fn alike(reg: &ShapeRegistry, bricks: &[Brick]) -> Vec<([i64; 3], u16, u16, u8)> {
    let mut all: Vec<_> = (bricks.iter())
        .map(|b| {
            let other = power::flipped(reg, b).filter(|o| o.kind.shape.0 < b.kind.shape.0);
            let b = other.unwrap_or(*b);
            let kind = b.kind;
            (
                b.pos.to_array(),
                kind.shape.0,
                kind.colour.0,
                b.orient.index(),
            )
        })
        .collect();
    all.sort_unstable();
    all
}

impl Server {
    /// Get on with `run`, that sets a loose thing down or takes it back. How
    /// it ended, if it's over.
    pub(super) fn go_on_whole(&mut self, run: &mut Run, site: &mut Site) -> Option<Stage> {
        if site.survival && run.pieces() > site.trowel.most {
            self.wait(run, Want::Tool);
            return None;
        }
        if run.whole.is_none() && !self.make_whole(run, site)? {
            self.say_of_whole(site.i, "that can't be set down loose");
            return Some(Stage::Stopped);
        }
        let mut whole = run.whole.take()?;
        let over = if run.way == Way::Undo {
            self.take_whole_back(&mut whole, run, site)
        } else {
            self.set_whole_down(&mut whole, run, site)
        };
        run.whole = Some(whole);
        over
    }

    /// Have what was said of `run` be one thing: that it is, or that it isn't,
    /// once that's known. (It's all laid out to see how it holds together,
    /// which takes 20 to 45 ms for the most there may be: a server of its own
    /// has a thread do it, one at a time for each player. Setting it down is
    /// under 2 ms then, and what's left is its fall: ticks of up to 28 ms for
    /// one of 2048 pieces, 49 for ten players' at once, as with pasted ones:
    /// `the_biggest_things_are_set_down_loose`.)
    fn make_whole(&mut self, run: &mut Run, site: &mut Site) -> Option<bool> {
        if let Some(coming) = &run.checking {
            let got = match coming.try_recv() {
                Err(TryRecvError::Empty) => return None,
                got => got.ok().flatten(),
            };
            run.checking = None;
            return Some(take_checked(run, got));
        }
        if run.left_out > 0 {
            return Some(false);
        }
        let busy = &self.clients[site.i].works.checking;
        if Arc::strong_count(busy) > 1 {
            return None;
        }
        let busy = busy.clone();
        let (mut bricks, mut cables) = (Vec::new(), Vec::new());
        for step in std::mem::take(&mut run.stages).into_iter().flatten() {
            match step {
                Step::Lay(b) => bricks.push(b),
                Step::String(c) => cables.push(c),
                _ => {}
            }
        }
        let craft = Craft::new(&bricks, &cables);
        if self.ahead.is_none() {
            site.spend(bricks.len());
            let got = checked(&self.reg, &craft);
            return Some(take_checked(run, got));
        }
        let (give, coming) = channel();
        threads::spawn("one thing".into(), move || {
            static REG: OnceLock<ShapeRegistry> = OnceLock::new();
            let got = checked(REG.get_or_init(ShapeRegistry::builtin), &craft);
            // (Whoever asked may have stopped it.)
            let _ = give.send(got);
            drop(busy);
        });
        run.checking = Some(coming);
        None
    }

    fn say_of_whole(&mut self, i: usize, what: &str) {
        self.clients[i].send(ServerMsg::Chat(what.into()));
    }

    /// Wait for `want`, to look again in a while.
    fn wait_whole(&self, run: &mut Run, want: Want) -> Option<Stage> {
        self.wait(run, want);
        run.again = self.ticks + AGAIN;
        None
    }

    /// Whether as much time went by as `run`'s pieces take.
    fn has_taken_time(&mut self, run: &mut Run, site: &Site) -> bool {
        let of = run.pieces() as u32;
        while run.done < of && (!site.survival || self.has_time(site)) {
            run.done += 1;
        }
        run.done >= of
    }

    fn set_whole_down(
        &mut self,
        whole: &mut Whole,
        run: &mut Run,
        site: &mut Site,
    ) -> Option<Stage> {
        let bounds = self.around(&whole.bricks);
        if !site.reaches(bounds) {
            return self.wait_whole(run, Want::Nearer);
        }
        // Whether there's room and all it takes is seen to before it's begun,
        // and again as it comes to be; what it takes in between, too.
        if self.ticks < run.again {
            if run.waits.is_some() {
                return None;
            }
        } else {
            if let Some(want) = self.whole_lacks(whole, site) {
                return self.wait_whole(run, want);
            }
            if run.done == 0 && self.room_for_whole(whole, bounds, site)?.is_none() {
                return self.no_room_for_whole(run, site);
            }
            // (Once it's only room that's wanted, that's for so long at most.)
            if run.done == 0 || run.waits.is_some_and(|w| w.1 != Want::Way) {
                run.waits = None;
            }
            run.again = self.ticks + AGAIN;
        }
        if !self.has_taken_time(run, site) {
            return None;
        }
        if self.clients[site.i]
            .pasted
            .is_some_and(|t| self.ticks < t + BETWEEN)
        {
            return None;
        }
        let Some(up) = self.room_for_whole(whole, bounds, site)? else {
            return self.no_room_for_whole(run, site);
        };
        let mut paid = Bag::default();
        if site.survival {
            let player = self.clients[site.i].player;
            let life = player.and_then(|p| self.lives.all.get_mut(&p))?;
            let Some(left) = without(&self.reg, &life.bag, &whole.bricks) else {
                let want = self.whole_lacks(whole, site).unwrap_or(Want::Tool);
                return self.wait_whole(run, want);
            };
            paid = spent(&life.bag, &left);
            life.bag = left;
            self.lives.unsaved = true;
            self.clients[site.i].at_work.built_at = Some(self.ticks);
            site.settled = true;
        }
        self.clients[site.i].pasted = Some(self.ticks);
        // (A battery that's built is empty. Pasted in creative, it's full.)
        let full = if site.survival { 0.0 } else { 1.0 };
        let (bricks, id) = self.set_loose(&whole.bricks, &whole.cables, up, full);
        if site.survival {
            for b in &bricks {
                self.count_put(site.i, b, false);
            }
            if run.plan {
                self.did(site.i, Feat::PlanBuilt(bricks.len() as u32));
            }
        }
        whole.stands = Some(Stands {
            id,
            bricks,
            full,
            paid,
        });
        run.done = run.of;
        Some(Stage::Finished)
    }

    /// What `whole` takes that's not in the bag, if anything: what most is
    /// missing of.
    fn whole_lacks(&self, whole: &Whole, site: &Site) -> Option<Want> {
        if !site.survival {
            return None;
        }
        let life = (self.clients[site.i].player).and_then(|p| self.lives.all.get(&p));
        let none = Bag::default();
        let bag = life.map_or(&none, |l| &l.bag);
        let (stuff, found) = whole.bill.short(&self.reg, bag);
        let most = stuff.into_iter().max_by_key(|s| s.1);
        let stuff = most.map(|(colour, more)| Want::Stuff { colour, more });
        stuff.or_else(|| found.into_keys().next().map(Want::Piece))
    }

    /// How far up `whole` has to go for there to be room, if there's any; or
    /// none yet, if the land there isn't known.
    fn room_for_whole(
        &mut self,
        whole: &Whole,
        bounds: WorldBox,
        site: &mut Site,
    ) -> Option<Option<I64Vec3>> {
        let round = WorldBox {
            max: bounds.max + I64Vec3::Y * HIGHEST,
            ..bounds
        };
        if self.ahead.is_some() && !self.make_ahead(round) {
            return None;
        }
        site.spend(whole.bricks.len());
        let up = self.clear_over(&whole.bricks).filter(|&up| {
            // (Nobody's to be in it: it would throw them.)
            !whole.bricks.iter().any(|b| {
                let b = Brick {
                    pos: b.pos + up,
                    ..*b
                };
                let hit = |&(lo, hi): &(DVec3, DVec3)| {
                    let at = self.reach(&b);
                    lo.cmplt(at.max.as_dvec3()).all() && hi.cmpgt(at.min.as_dvec3()).all()
                };
                site.people.iter().any(hit)
            })
        });
        Some(up)
    }

    /// Wait for whatever's in the way to go, but not for good.
    fn no_room_for_whole(&mut self, run: &mut Run, site: &Site) -> Option<Stage> {
        let long = |w: (u64, Want)| w.1 == Want::Way && self.ticks > w.0 + PATIENCE;
        if run.waits.is_some_and(long) {
            self.say_of_whole(site.i, "there's no room to set that down here");
            return Some(Stage::Stopped);
        }
        if run.waits.is_some_and(|w| w.1 != Want::Way) {
            run.waits = None;
        }
        self.wait_whole(run, Want::Way)
    }

    fn take_whole_back(
        &mut self,
        whole: &mut Whole,
        run: &mut Run,
        site: &mut Site,
    ) -> Option<Stage> {
        let Some(stands) = &whole.stands else {
            return Some(Stage::Stopped);
        };
        let Some(k) = self.stands_as_set_down(stands, &whole.cables) else {
            // Somebody drives it, charged it, broke some of it or built it in:
            // it's what it is, and stays.
            run.done = 0;
            run.left_out = run.of;
            whole.stands = None;
            run.spoilt = true;
            return Some(Stage::Finished);
        };
        let far = self.distance_to(self.constructs[k].body, site.eye);
        if site.survival && far > site.trowel.reach + BEHIND {
            return self.wait_whole(run, Want::Nearer);
        }
        let life = (self.clients[site.i].player).and_then(|p| self.lives.all.get(&p));
        let paid = stands.paid.full(&self.reg);
        let has = life.map_or(0, |l| l.bag.full(&self.reg));
        if paid > 0 && has.saturating_add(paid) > ROOM {
            return self.wait_whole(run, Want::Room);
        }
        run.waits = None;
        if !self.has_taken_time(run, site) {
            return None;
        }
        let mut stands = whole.stands.take()?;
        self.do_away_with(k);
        let player = self.clients[site.i].player;
        if let Some(life) = player.and_then(|p| self.lives.all.get_mut(&p))
            && !stands.paid.is_empty()
        {
            life.bag.take_from(&self.reg, &mut stands.paid);
            self.lives.unsaved = true;
            site.settled = true;
        }
        if site.survival {
            let counted = &mut self.clients[site.i].works.counted;
            for b in &stands.bricks {
                *counted.entry(b.kind).or_default() += 1;
            }
        }
        run.done = run.of;
        Some(Stage::Finished)
    }

    /// Which construct `s` is, if it's there with all it had and no more: in
    /// one piece, with its cables, nobody in it, tied to nothing, and its
    /// batteries as full as they were.
    fn stands_as_set_down(&self, s: &Stands, cables: &[Cable]) -> Option<usize> {
        let k = self.constructs.iter().position(|c| c.id == s.id)?;
        let c = &self.constructs[k];
        let free = c.ride.is_none() && c.rotor.is_none() && c.ropes.is_empty();
        let whole = c.bricks.len() == s.bricks.len() && c.cables.len() == cables.len();
        if !free || !whole {
            return None;
        }
        let fills = c.fills_now();
        let as_full = fills.values().all(|f| (f - s.full).abs() < 1e-3);
        let same = as_full && alike(&self.reg, &c.bricks) == alike(&self.reg, &s.bricks);
        same.then_some(k)
    }
}
