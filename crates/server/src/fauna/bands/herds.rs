//! What each of the deer with a herd does, as the herd does it: graze, with
//! one by turns looking up; go along loosely; line up along the water; lie
//! down, under something from the rain; look at who's there; and run. Fawns
//! keep by the one before them, their mother.

use brickstead_common::fauna::{Act, Species};
use glam::DVec3;

use super::following::{Following, Next, is_young, round};
use crate::fauna::body::roomy;
use crate::fauna::way::{Look, Spot, ahead, towards};
use crate::fauna::{Fauna, Group, Mood, Now};

/// How much room (units) each has: grazing, and lying down.
const GRAZES: f64 = 95.0;
const LIES: f64 = 62.0;
/// The furthest one goes at once, at its ease and running: then it's looked
/// again what's before it.
const STROLL: f64 = 190.0;
const DASH: f64 = 230.0;

fn covered(s: &Spot) -> bool {
    s.roof - s.ground < 700.0
}

fn lies(act: Act) -> bool {
    matches!(act, Act::Sit | Act::Sleep | Act::Huddle | Act::Wash)
}

impl Fauna {
    /// A place at or by `p` for member `k` to stand, with room to turn round
    /// and nobody on it, no higher or lower than one gets to from `from`.
    pub(super) fn stands(
        &mut self,
        f: &Following,
        k: usize,
        p: DVec3,
        from: DVec3,
    ) -> Option<DVec3> {
        let m = Self::medium_of(f);
        let body = f.band.species.body(Act::Idle, false)?;
        let apart = 0.5 * if is_young(&f.band, k) { 40.0 } else { LIES };
        (0..6).find_map(|n| {
            let p = p + self.rng.way() * 22.0 * n as f64;
            let look = Look::new(&self.map, from.y);
            let s = look.at(p).filter(|s| m.holds(s) && s.water.is_none())?;
            let level = (s.ground - from.y).abs() < 40.0 + 0.6 * p.distance(from);
            let p = p.with_y(s.ground);
            (level && roomy(&look, &body, p) && f.is_free(k, p, apart)).then_some(p)
        })
    }

    /// On towards where it's off to in the end, if it isn't there; what it
    /// does then for `long` is `act`.
    fn on(
        &mut self,
        f: &mut Following,
        k: usize,
        at: DVec3,
        (pace, dash): (f64, f64),
        (act, long): (Act, u64),
    ) -> Option<Next> {
        let aim = f.each[k].aim?;
        let far = (aim - at).with_y(0.0).length();
        if far < 6.0 {
            f.each[k].aim = None;
            return None;
        }
        let to = self.leg(&Self::medium_of(f), at, aim, dash);
        let there = |to: &DVec3| (*to - aim).with_y(0.0).length() < 6.0;
        match to {
            Some(to) if to.distance(at) > 7.0 => {
                let done = there(&to);
                if done {
                    f.each[k].aim = None;
                }
                Some(if done {
                    Next::go(to, pace, act, long)
                } else {
                    Next::go(to, pace, Act::Idle, 0)
                })
            }
            // (No way there: here will do.)
            _ => {
                f.each[k].aim = None;
                None
            }
        }
    }

    pub(super) fn grazes(
        &mut self,
        f: &mut Following,
        g: &Group,
        k: usize,
        at: DVec3,
        now: Now,
    ) -> Next {
        let t = Species::Deer.traits();
        let young = is_young(&f.band, k);
        let was = f.band.seat(k).map_or(Act::Idle, |s| s.act);
        if let Some(alarm) = g.alarm {
            return self.herd_runs(f, k, at, alarm, now);
        }
        if let Some((food, _)) = g.treat {
            let off = (at - food).with_y(0.0);
            let near = 95.0 + 26.0 * (k as f64).sqrt();
            if off.length() > near + 40.0 && off.length() < 1500.0 {
                let to = food + off.normalize_or(DVec3::X) * near;
                f.each[k].aim = self.stands(f, k, to, at);
                let then = (Act::Forage, self.rng.secs(1.0, 3.0));
                if let Some(n) = self.on(f, k, at, (t.walk, STROLL), then) {
                    return n;
                }
            }
            let what = if self.rng.chance(0.3) {
                Act::Alert
            } else {
                Act::Forage
            };
            return Next::stay(what, self.rng.secs(1.5, 4.0)).facing(towards(food - at));
        }
        if lies(was) && !g.mood.lies() {
            // Up, with a stretch or a shake.
            let what = if was == Act::Huddle {
                Act::Shake
            } else {
                Act::Bow
            };
            return Next::stay(what, self.rng.secs(1.0, 1.6));
        }
        // Whatever it is they do, they're about where the others are.
        let own = if young && k > 0 {
            f.bound(k - 1) + ahead(k as f64) * 38.0
        } else {
            g.goal + round(k + g.members.len(), GRAZES)
        };
        let off = (own - at).with_y(0.0).length();
        let pace = t.walk * (0.85 + 0.05 * (k % 6) as f64);
        let pace = pace * if off > 600.0 { 2.4 } else { 1.0 };
        match g.mood {
            Mood::Watch | Mood::Charge => {
                let long = self.rng.secs(1.0, 2.0);
                let near = self.who_is_near(at);
                let n = Next::stay(Act::Alert, long);
                match near {
                    Some((from, _)) => n.facing(towards(from - at)),
                    None => n,
                }
            }
            Mood::Rest | Mood::Sleep | Mood::Shelter => self.herd_lies(f, g, k, at, now),
            Mood::Drink if !young => self.herd_drinks(f, g, k, at),
            _ => {
                let then = (Act::Forage, self.rng.secs(2.0, 7.0));
                let astray = off > if young { 75.0 } else { 260.0 };
                if f.each[k].aim.is_none() && (astray || (g.mood == Mood::Travel && off > 45.0)) {
                    f.each[k].aim = self.stands(f, k, own, at);
                }
                if let Some(n) = self.on(f, k, at, (pace, STROLL), then) {
                    return n;
                }
                self.herd_feeds(f, g, k, at, now)
            }
        }
    }

    /// Pottering about, one with its head up by turns.
    fn herd_feeds(&mut self, f: &mut Following, g: &Group, k: usize, at: DVec3, now: Now) -> Next {
        let t = Species::Deer.traits();
        let young = is_young(&f.band, k);
        let turn = (now.tick / 180) as usize % f.each.len().max(1);
        if turn == k && !young {
            let yaw = self.rng.range(0.0, std::f64::consts::TAU);
            return Next::stay(Act::Alert, 70).facing(yaw);
        }
        // For no reason at all.
        if young && self.rng.chance(0.15) {
            return Next::stay(Act::Hop, 45);
        }
        if young && self.rng.chance(0.25) {
            return Next::stay(Act::Sit, self.rng.secs(5.0, 10.0));
        }
        let far = if young { 60.0 } else { 120.0 };
        if self.rng.chance(0.4) {
            let to = at + self.rng.way() * self.rng.range(20.0, far);
            f.each[k].aim = self.stands(f, k, to, at);
            // A fawn has a run now and then.
            let skips = young && (g.mood == Mood::Play || self.rng.chance(0.2));
            let pace = if skips { 0.5 * t.run } else { 0.7 * t.walk };
            let then = (Act::Forage, self.rng.secs(4.0, 11.0));
            if let Some(n) = self.on(f, k, at, (pace, STROLL), then) {
                return n;
            }
        }
        Next::stay(Act::Forage, self.rng.secs(4.0, 11.0))
    }

    /// Off, the way they all go, and round whoever it is.
    fn herd_runs(
        &mut self,
        f: &mut Following,
        k: usize,
        at: DVec3,
        (from, to, until): (DVec3, DVec3, u64),
        now: Now,
    ) -> Next {
        let t = Species::Deer.traits();
        let m = Self::medium_of(f);
        let own = to + round(k, 40.0);
        let holds = |p: DVec3| self.map.at(p).is_some_and(|s| m.holds(&s));
        let to = if holds(own) { own } else { to };
        let (foe, there) = ((from - at).with_y(0.0), (to - at).with_y(0.0));
        let (near, foe) = (foe.length(), foe.normalize_or_zero());
        let past = near < 300.0 && foe.dot(there.normalize_or_zero()) > 0.3;
        let to = if past {
            let side = foe.cross(DVec3::Y);
            at + (side * side.dot(there).signum() - foe) * 150.0
        } else {
            to
        };
        let left = until.saturating_sub(now.tick);
        if there.length() > 40.0 && near < 1900.0 {
            let slow = if is_young(&f.band, k) { 0.92 } else { 1.0 };
            let pace = slow * t.run * (0.94 + 0.02 * (k % 5) as f64);
            let leg = self.leg(&m, at, to, DASH);
            if let Some(p) = leg.filter(|p| p.distance(at) > 7.0) {
                return Next::go(p, pace, Act::Alert, 0);
            }
        }
        let long = left.min(40) + self.rng.secs(0.3, 1.5);
        Next::stay(Act::Alert, long).facing(towards(from - at))
    }

    /// Down among the others, or under a tree while it rains.
    fn herd_lies(&mut self, f: &mut Following, g: &Group, k: usize, at: DVec3, now: Now) -> Next {
        let t = Species::Deer.traits();
        let was = f.band.seat(k).map_or(Act::Idle, |s| s.act);
        let n = f.each.len();
        let near = (g.goal - at).with_y(0.0).length() < LIES * (n as f64).sqrt() + 180.0;
        let wet = g.mood == Mood::Shelter;
        let dry = |f: &Self, p: DVec3| f.map.at(p).is_some_and(|s| covered(&s));
        if !(lies(was) && near) || (wet && was != Act::Huddle) {
            if f.each[k].aim.is_none() {
                let own = g.goal + round(k + g.members.len(), LIES);
                let mut to = self.stands(f, k, own, at);
                if wet && !dry(self, at) {
                    // There's not room for all of them under one tree.
                    let under = (0..12).find_map(|_| {
                        let p = g.goal + self.rng.way() * self.rng.range(20.0, 420.0);
                        dry(self, p).then(|| self.stands(f, k, p, at)).flatten()
                    });
                    to = under.or(to.filter(|_| !near));
                } else if wet {
                    to = None;
                }
                f.each[k].aim = to;
            }
            let pace = t.walk * if wet { 1.8 } else { 0.8 };
            let then = if wet { Act::Huddle } else { Act::Sit };
            let then = (then, self.rng.secs(1.5, 7.0));
            if let Some(n) = self.on(f, k, at, (pace, STROLL), then) {
                return n;
            }
        }
        let (what, long) = match g.mood {
            Mood::Shelter => (Act::Huddle, (8.0, 16.0)),
            _ if !lies(was) => (Act::Sit, (1.5, 7.0)),
            // One by turns stays up.
            Mood::Sleep if (now.tick / 1200) as usize % n == k => (Act::Sit, (6.0, 12.0)),
            Mood::Sleep => (Act::Sleep, (20.0, 45.0)),
            _ if self.rng.chance(0.2) => (Act::Wash, (3.0, 6.0)),
            _ => (Act::Sit, (6.0, 16.0)),
        };
        Next::stay(what, self.rng.secs(long.0, long.1))
    }

    /// Side by side along the water, past those of the herd that are there;
    /// who finds no room grazes behind them meanwhile.
    fn herd_drinks(&mut self, f: &mut Following, g: &Group, k: usize, at: DVec3) -> Next {
        let t = Species::Deer.traits();
        let out = (g.water - g.goal).with_y(0.0).normalize_or(DVec3::X);
        let was = f.band.seat(k).map_or(Act::Idle, |s| s.act);
        if was != Act::Drink && f.each[k].aim.is_none() {
            let n = (g.members.len() + k) as f64;
            let side = if (g.members.len() + k).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            let own = g.goal + out.cross(DVec3::Y) * side * (0.5 * n).ceil() * (1.9 * t.long + 6.0);
            // Up to where it's wet, if that's anywhere near.
            let dry = |p: DVec3| self.map.at(p).map(|s| s.water.is_none());
            let edge = (-14..14)
                .map(|r| own + out * 10.0 * r as f64)
                .find(|&p| dry(p) == Some(true) && dry(p + out * 10.0) == Some(false));
            let edge = edge.map(|e| e - out * 0.45 * t.long);
            f.each[k].aim = edge.and_then(|e| {
                let look = Look::new(&self.map, at.y);
                let e = e.with_y(look.ground(e)?);
                ((e.y - g.goal.y).abs() < 60.0 && f.is_free(k, e, 24.0)).then_some(e)
            });
            if f.each[k].aim.is_none() {
                let behind = g.goal - out * 150.0 + round(k, GRAZES);
                let astray = (behind - at).with_y(0.0).length() > 260.0;
                f.each[k].aim = self.stands(f, k, behind, at).filter(|_| astray);
                let then = (Act::Forage, self.rng.secs(4.0, 9.0));
                let n = self.on(f, k, at, (t.walk, STROLL), then);
                return n.unwrap_or(Next::stay(then.0, then.1));
            }
        }
        let drinks = |n: Next| n.facing(towards(out));
        let then = (Act::Drink, self.rng.secs(4.0, 8.0));
        if let Some(n) = self.on(f, k, at, (t.walk, STROLL), then) {
            return if n.act == Act::Drink { drinks(n) } else { n };
        }
        if was == Act::Drink && self.rng.chance(0.3) {
            // (And on with it after.)
            return drinks(Next::stay(Act::Alert, self.rng.secs(1.0, 2.5)));
        }
        // (Only where there's water before it.)
        let wet = |r: f64| self.map.at(at + out * r).is_some_and(|s| s.water.is_some());
        if [10.0, 20.0, 30.0].into_iter().any(wet) {
            return drinks(Next::stay(Act::Drink, self.rng.secs(4.0, 8.0)));
        }
        Next::stay(Act::Forage, self.rng.secs(4.0, 9.0))
    }
}
