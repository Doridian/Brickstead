//! Laying, taking down, swapping and painting, a piece at a time: whether it
//! may be done now, and doing it.

use std::collections::HashSet;

use brickstead_common::cable::{self, Cable};
use brickstead_common::connect;
use brickstead_common::lattice::{UNITS_PER_STUD, WorldBox};
use brickstead_common::power;
use brickstead_common::protocol::EditOp;
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::bag::{Cost, ROOM, cost};
use brickstead_common::survival::material::bulk;
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use super::{CHANGE, Deed, Did, MAKE, Run, SECTION, Site, Step, Way, Why};
use crate::edits::round_cable;
use crate::{Server, TICK_HZ};

impl Server {
    /// Do `step` of `run`, if it can be done now.
    pub(super) fn try_step(&mut self, step: &Step, run: &mut Run, site: &mut Site) -> Did {
        if let Some(b) = step.brick() {
            let mut round = self.reach(b);
            if !site.reaches(round) {
                return Did::Later(Why::Nearer);
            }
            // (A door may be open, and reaches further then.)
            if let Some(other) = power::flipped(&self.reg, b) {
                let more = self.reach(&other);
                round.min = round.min.min(more.min);
                round.max = round.max.max(more.max);
            }
            if self.ahead.is_some() {
                if !self.make_ahead(round) {
                    return Did::Later(Why::Land);
                }
            } else {
                let before = self.loaded.len();
                self.load_around(round);
                site.spend((self.loaded.len() - before) * MAKE);
            }
        }
        match *step {
            Step::Lay(b) => self.lay_step(b, run, site),
            Step::Take(b) => self.take_step(b, run, site),
            Step::Paint(b) => match self.there(&b) {
                // (A piece with colours of its own stays as it is.)
                Some(old) if old.kind == b.kind => Did::Done,
                Some(old) => {
                    let mut new = old;
                    new.kind.colour = b.kind.colour;
                    self.swap_step(old, new, run, site)
                }
                None => Did::LeftOut,
            },
            Step::Swap(b) => {
                let way = self.world.overlapping(&self.reg, &b);
                match way[..] {
                    [old] if old.kind == b.kind && old.orient == b.orient => Did::Done,
                    [old] if self.reach(&old) == self.reach(&b) => {
                        self.swap_step(old, b, run, site)
                    }
                    _ => Did::LeftOut,
                }
            }
            Step::Back(new, old) => match self.there(&new) {
                Some(there) if there.kind.colour == new.kind.colour => {
                    // What was only painted stays thrown, or open.
                    let old = (there.kind.shape != new.kind.shape)
                        .then_some(old)
                        .and_then(|old| power::flipped(&self.reg, &old))
                        .unwrap_or(old);
                    let way = self.world.overlapping(&self.reg, &old);
                    match way.iter().all(|o| *o == there) {
                        true => self.swap_step(there, old, run, site),
                        false => Did::LeftOut,
                    }
                }
                _ => Did::LeftOut,
            },
            Step::String(c) => {
                if !site.reaches(ends(&c)) {
                    return Did::Later(Why::Nearer);
                }
                if self.ahead.is_some() && !self.make_ahead(round_cable(&c)) {
                    return Did::Later(Why::Land);
                }
                site.spend(5 * CHANGE);
                if !self.can_string(&c) {
                    return Did::LeftOut;
                }
                let Some(section) = self.world.add_cable(&c) else {
                    return Did::LeftOut;
                };
                let (section, from) = self.touched(section);
                site.spend(SECTION);
                self.broadcast_edit(section, from, EditOp::Cable(c), None);
                run.did.push(Deed::Strung(c));
                Did::Done
            }
            Step::Unstring(c) => {
                if !site.reaches(ends(&c)) {
                    return Did::Later(Why::Nearer);
                }
                self.load(c.section());
                let Some(section) = self.world.remove_cable(&c) else {
                    return Did::LeftOut;
                };
                let (section, from) = self.touched(section);
                site.spend(SECTION);
                self.broadcast_edit(section, from, EditOp::Uncable(c), None);
                run.did.push(Deed::Unstrung(c));
                Did::Done
            }
        }
    }

    /// The piece at `b`'s place, turned as it is and of its shape, though a
    /// switch may be thrown or a door opened since.
    fn there(&self, b: &Brick) -> Option<Brick> {
        power::there(&self.reg, &self.world, b)
    }

    fn lay_step(&mut self, b: Brick, run: &mut Run, site: &mut Site) -> Did {
        let clear = run.clear && !site.survival;
        let way = self.world.overlapping(&self.reg, &b);
        if let [there] = way[..]
            && there.key() == b.key()
            && there.kind == b.kind
        {
            return Did::Done;
        }
        // (Or it's there but thrown, or open.)
        if way.len() == 1 && (self.there(&b)).is_some_and(|t| t.kind.colour == b.kind.colour) {
            return Did::Done;
        }
        if clear {
            if way.iter().any(|o| run.own.contains(&o.key())) {
                return Did::LeftOut;
            }
        } else if !connect::gives_way(&self.reg, &b, &way) {
            return Did::LeftOut;
        }
        // (What the land had is put back whether anything holds it or not:
        // it holds itself.)
        if !b.flags.contains(BrickFlags::NATURAL) {
            let mut held = connect::connected(&self.reg, &self.world, &b);
            held.retain(|o| !way.contains(o));
            if held.is_empty() {
                return Did::Hangs;
            }
        }
        if self.somebody_in(&b, site) {
            return Did::Later(Why::Way);
        }
        if site.survival {
            if let Some(why) = self.lacks(&b, site.i) {
                return Did::Later(why);
            }
            if !self.has_time(site) {
                return Did::NotYet;
            }
        }
        for o in way {
            // (Grass that's built over is gone, as it is by hand; but in
            // creative it's back when that's undone.)
            self.take_off(&o, run, site, !site.survival);
        }
        self.dry(&b);
        if !self.put_there(&b, site) {
            return Did::LeftOut;
        }
        self.mods_hear(site.i, crate::mods::Did::Placed, &b);
        if site.survival {
            self.settle_up(site.i, &b, true);
            site.settled = true;
            if run.way != Way::Undo {
                self.count_put(site.i, &b, true);
            }
        }
        if clear {
            run.own.insert(b.key());
        }
        run.did.push(Deed::Laid(b));
        run.holds(&b, &self.reg);
        Did::Done
    }

    fn take_step(&mut self, b: Brick, run: &mut Run, site: &mut Site) -> Did {
        let Some(there) = self.there(&b) else {
            // Gone already: all the better, but it's not undone by us.
            return match run.way {
                Way::Do => Did::Done,
                _ => Did::LeftOut,
            };
        };
        // What somebody painted since is theirs.
        if run.way != Way::Do && there.kind.colour != b.kind.colour {
            return Did::LeftOut;
        }
        if site.survival {
            if self.no_room_for(&there, site.i) {
                return Did::Later(Why::Room);
            }
            // (What one's just built comes down as quickly as it went up.)
            let own = run.way != Way::Do;
            match self.is_dug(&there, own, site) {
                None => return Did::LeftOut,
                Some(false) => return Did::NotYet,
                Some(true) => {}
            }
        }
        self.take_off(&there, run, site, true);
        self.mods_hear(site.i, crate::mods::Did::Broke, &there);
        if site.survival {
            self.settle_up(site.i, &there, false);
            site.settled = true;
            if run.way == Way::Undo {
                let counted = &mut self.clients[site.i].works.counted;
                *counted.entry(b.kind).or_default() += 1;
            }
        }
        Did::Done
    }

    /// Client `i`'s job laid `b`: that counts for goals as building by hand
    /// does. But a job's undone and done again at a stroke, so what stands in
    /// for a piece that was undone doesn't count twice. `stands`: it's built
    /// into the world, and may be high up there.
    pub(super) fn count_put(&mut self, i: usize, b: &Brick, stands: bool) {
        let counted = &mut self.clients[i].works.counted;
        if let Some(n) = counted.get_mut(&b.kind) {
            *n -= 1;
            if *n == 0 {
                counted.remove(&b.kind);
            }
        } else {
            self.did_put(i, b);
        }
        // (What's put there again may stand higher.)
        if stands {
            self.did_build_high(i, b);
        }
    }

    /// Have `new` be there instead of `old`, which is.
    fn swap_step(&mut self, old: Brick, new: Brick, run: &mut Run, site: &mut Site) -> Did {
        let paint = old.key() == new.key();
        let natural = old.flags.contains(BrickFlags::NATURAL);
        if !paint && !new.flags.contains(BrickFlags::NATURAL) {
            let mut held = connect::connected(&self.reg, &self.world, &new);
            held.retain(|o| *o != old);
            if held.is_empty() {
                return Did::LeftOut;
            }
        }
        if site.survival {
            if let Some(why) = self.lacks(&new, site.i) {
                return Did::Later(why);
            }
            // (Else rock and ore would come out of the ground at a stroke.)
            match self.is_dug(&old, !natural, site) {
                None => return Did::LeftOut,
                Some(false) => return Did::NotYet,
                Some(true) => {}
            }
        }
        if paint {
            // (What's plugged in and what it holds stay, and a battery as
            // full as it is.)
            self.take_one_out(&old, &mut site.at);
            if self.put_one_in(new, &mut site.at).is_err() {
                return Did::LeftOut;
            }
            site.spend(2 * CHANGE);
        } else {
            let from = run.did.len();
            self.take_off(&old, run, site, true);
            let put = self.put_there(&new, site);
            debug_assert!(put, "it fills the same box");
            // (The piece that went is part of the one deed.)
            run.did.remove(from);
        }
        if site.survival {
            self.settle_up(site.i, &new, true);
            self.settle_up(site.i, &old, false);
            site.settled = true;
        }
        run.did.push(Deed::Swapped(old, new));
        Did::Done
    }

    /// Put `b` where there's room for it, telling clients.
    fn put_there(&mut self, b: &Brick, site: &mut Site) -> bool {
        let sections = site.at.len();
        if let Err(err) = self.put_one_in(*b, &mut site.at) {
            log::warn!("a piece at {} had no room after all: {err}", b.pos);
            return false;
        }
        self.grid.built(b);
        self.strain(&[*b]);
        self.changed_by(b, site, sections);
        true
    }

    /// Take `b` out with what's plugged into it, and note what it held up.
    /// With `keep` that's something to undo.
    fn take_off(&mut self, b: &Brick, run: &mut Run, site: &mut Site, keep: bool) {
        if keep {
            // (First, as swapping goes by that.)
            run.did.push(Deed::Took(*b));
        }
        let sections = site.at.len();
        let exits: HashSet<I64Vec3> = (cable::all_exits(&self.reg, b).into_iter())
            .map(|e| e.0)
            .collect();
        if !exits.is_empty() {
            let cables = self.cables_at(&exits);
            site.spend(cables.len() * SECTION);
            if keep {
                run.did.extend(cables.into_iter().map(Deed::Unstrung));
            }
            self.unplug(b);
        }
        let mut freed = connect::connected(&self.reg, &self.world, b);
        self.take_one_out(b, &mut site.at);
        self.unrest_above(b, &mut freed);
        self.grid.broke(b.pos);
        run.freed.remove(&b.key());
        // (The land itself always holds.)
        freed.retain(|f| !f.flags.contains(BrickFlags::NATURAL));
        run.freed.extend(freed.into_iter().map(|f| (f.key(), f)));
        self.changed_by(b, site, sections);
    }

    /// `b` came or went: count it, and wake what lies there.
    fn changed_by(&mut self, b: &Brick, site: &mut Site, sections: usize) {
        site.spend(CHANGE + (site.at.len() - sections) * SECTION);
        let round = self.reach(b);
        if site.loose.iter().any(|l| near(*l, round)) {
            self.wake_near(round);
        }
    }

    /// Whether `b` would be built into somebody, or something loose.
    fn somebody_in(&self, b: &Brick, site: &Site) -> bool {
        if self.is_soft(b) {
            return false;
        }
        let round = self.reach(b);
        let mut there = if site.loose.iter().any(|l| near(*l, round)) {
            self.physics.boxes_in(round, None)
        } else {
            Vec::new()
        };
        there.extend(&site.people);
        self.boxes_of(b).iter().any(|x| {
            // (Things lie a hair inside of one another.)
            let (min, max) = (x.min.as_dvec3() + 0.5, x.max.as_dvec3() - 0.5);
            let hit = |&(lo, hi): &(DVec3, DVec3)| lo.cmplt(max).all() && hi.cmpgt(min).all();
            there.iter().any(hit)
        })
    }

    /// What client `i` lacks to build `b`, if anything.
    fn lacks(&self, b: &Brick, i: usize) -> Option<Why> {
        let life = (self.clients[i].player).and_then(|p| self.lives.all.get(&p));
        if life.is_some_and(|l| l.bag.enough_for(&self.reg, b.kind) > 0) {
            return None;
        }
        match self.reg.get(b.kind.shape).map(cost) {
            Some(Cost::Found) => Some(Why::Piece(b.kind.shape.0)),
            _ => Some(Why::Stuff),
        }
    }

    /// Whether what `b` gives wouldn't all go into client `i`'s bag.
    fn no_room_for(&self, b: &Brick, i: usize) -> bool {
        let life = (self.clients[i].player).and_then(|p| self.lives.all.get(&p));
        let size = match b.flags.contains(BrickFlags::GIVEN) {
            true => 0,
            false => self.reg.get(b.kind.shape).map_or(0, bulk),
        };
        life.is_some_and(|l| l.bag.full(&self.reg).saturating_add(size) > ROOM)
    }

    /// Whether there's time for another piece this tick: then it's taken.
    pub(super) fn has_time(&mut self, site: &Site) -> bool {
        let now = self.ticks as f64;
        let free = &mut self.clients[site.i].works.free_at;
        if *free >= now + 1.0 {
            return false;
        }
        *free = free.max(now) + TICK_HZ as f64 / site.trowel.speed;
        true
    }

    /// Whether client `i` is through with digging `b` out; none if nobody
    /// ever is. `quick`: it only takes as long as putting it there.
    fn is_dug(&mut self, b: &Brick, quick: bool, site: &Site) -> Option<bool> {
        let shape = self.reg.get(b.kind.shape)?;
        let takes = self.kit(site.i).seconds(shape, b)? as f64 * TICK_HZ as f64;
        if quick || self.clients[site.i].at_work.just_built(&b.key()) {
            return Some(self.has_time(site));
        }
        let now = self.ticks as f64;
        let c = &mut self.clients[site.i];
        match c.works.digging {
            Some((key, done)) if key == b.key() => {
                let through = now >= done;
                if through {
                    c.works.digging = None;
                }
                Some(through)
            }
            _ => {
                // (Not while they're mining something else by hand.)
                let done = c.at_work.busy_for(now, takes);
                c.works.digging = Some((b.key(), done));
                Some(false)
            }
        }
    }
}

/// Whether `a` and `b` are no more than a stud apart.
fn near(a: WorldBox, b: WorldBox) -> bool {
    let by = I64Vec3::splat(UNITS_PER_STUD as i64);
    a.min.cmple(b.max + by).all() && a.max.cmpge(b.min - by).all()
}

/// The box round a cable's ends.
fn ends(c: &Cable) -> WorldBox {
    WorldBox {
        min: c.a().min(c.b()),
        max: c.a().max(c.b()),
    }
}
