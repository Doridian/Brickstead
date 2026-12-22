//! How animals deal with each other, and with people: who keeps out of
//! whose way, who stands up to whom, and who comes at somebody.
//!
//! There's no harm in any of it: a blow (`Fauna::shoves`) only pushes a
//! player off, and other animals never get one at all. Someone who flies or
//! rides is let be.

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::mind::{act, face, go, halt};
use super::way::{ahead, towards};
use super::{Animal, Fauna, Group, Mood, Now, TICK_HZ, Watcher};

/// How far off (units) a polar bear sees somebody, and how near it lets
/// them without waiting to see what they'll do.
const SPOTS: f64 = 1500.0;
const SPOTS_NEAR: f64 = 420.0;
/// It goes back after going this far, or so many blows.
const FAR_ENOUGH: f64 = 1700.0;
const BLOWS: u8 = 3;
/// Nobody's hit twice within this long (ticks), whoever by.
const BETWEEN_BLOWS: u64 = 3 * TICK_HZ as u64;
/// One that only makes as if to pulls up this far off (units).
const BLUFF: f64 = 230.0;
/// How far (units) a skunk's reaches.
const STINKS: f64 = 480.0;

/// Whom somebody goes at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foe {
    /// A player's client.
    Player(u32),
    Animal(u16),
}

/// Someone in a group goes at somebody, the others stand by.
#[derive(Clone, Copy, Debug)]
pub struct Charge {
    pub foe: Foe,
    /// Who goes.
    who: u16,
    from: DVec3,
    until: u64,
    /// It means it; else it pulls up short.
    pub hits: bool,
    blows: u8,
    /// It stands there till then, having pulled up or hit.
    wait: u64,
}

/// How near (units) `one` lets `other` be, that isn't after it.
pub(super) fn avoids(one: Species, other: Species) -> f64 {
    use Species::*;
    match (one, other) {
        // Everyone's been sprayed once.
        (Wolf | Coyote | Fox | Cat | Raccoon | Bear, Skunk) => 170.0,
        (s, Skunk) if s.big_cat() => 170.0,
        (Skunk, Wolf | Coyote | Fox | Cat | Bear) => 190.0,
        (Skunk, s) if s.big_cat() => 190.0,
        (Lion | Tiger, _) => 0.0,
        (Wolf | Coyote | Fox | Cat | Raccoon, Lion | Tiger) => 480.0,
        (s, Lion | Tiger) if s.big_cat() => 480.0,
        (Fox | Cat | Coyote, Wolf) => 420.0,
        (Coyote | Fox, Cougar | SnowLeopard | Panther) => 420.0,
        (Rabbit, Bear) => 200.0,
        // Packs and bears make way for each other, or don't.
        (Bear, Wolf) => 280.0,
        // Anything that isn't small.
        (Hedgehog, s) if s.traits().tall > 10.0 => 90.0,
        _ => 0.0,
    }
}

/// How they take it when somebody comes too near.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nerve {
    /// They go.
    None,
    /// They come at them, and stop short.
    Bluff,
    Hits,
}

/// `a`'s nerve, with `w` too near: with its `young`, by `night`, and in a
/// company of `many`.
fn nerve(a: &Animal, w: &Watcher, young: bool, night: bool, many: usize) -> Nerve {
    use Species::*;
    let near = w.feet.distance(a.at);
    match a.species {
        // Never to be trusted with a cub about.
        Bear if young && near < 150.0 => Nerve::Hits,
        Bear if young => Nerve::Bluff,
        Lion | Tiger if night => Nerve::Hits,
        Lion | Tiger if young || near < 160.0 => Nerve::Bluff,
        s if s.big_cat() && young => Nerve::Bluff,
        Wolf if night && many > 3 => Nerve::Bluff,
        // A stag that's crowded puts his head down. (Not at someone he's
        // walked up to himself.)
        Deer if a.variant % 2 == 1 && near < 200.0 && w.still < 1.0 => Nerve::Hits,
        _ => Nerve::None,
    }
}

/// Whether `w` can be got at: on their feet, on the ground.
fn at_hand(f: &Fauna, w: &Watcher) -> bool {
    let low = |s: super::Spot| (w.feet.y - s.footing(true)).abs() < 45.0;
    w.afoot && f.map.at(w.feet).is_some_and(low)
}

impl Fauna {
    /// The blows since last asked: whose client, and how they're pushed
    /// (units a second).
    pub fn take_shoves(&mut self) -> Vec<(u32, DVec3)> {
        std::mem::take(&mut self.shoves)
    }

    /// Whether group `g` has young, and the grown one who'd stand up for
    /// it: the stag in a herd, else the first.
    fn guard(&self, g: &Group) -> (bool, Option<usize>) {
        let all = || g.members.iter().filter_map(|m| self.slots.get(m)).copied();
        let grown = |i: &usize| !self.animals[*i].young;
        let stag = all().find(|&i| {
            let a = &self.animals[i];
            a.species == Species::Deer && !a.young && a.variant % 2 == 1
        });
        let young = all().any(|i| self.animals[i].young);
        (young, stag.or_else(|| all().find(grown)))
    }

    /// A polar bear that sees somebody: up on its hind legs, and then at
    /// them. Whether that's what it's about.
    pub(super) fn goes_for(&mut self, g: &mut Group, at: DVec3, now: Now) -> bool {
        let Some(who) = self.guard(g).1 else {
            return false;
        };
        let a = &self.animals[who];
        // (Food in the hand is something else.)
        let polar = (a.species, a.variant) == (Species::Bear, 2);
        if !polar || g.treat.is_some() || g.calm_until > now.tick {
            return false;
        }
        let seen = (self.watchers.iter())
            .filter(|w| at_hand(self, w))
            .map(|w| (w.client, w.feet.distance(at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let sees = if g.mood == Mood::Sleep {
            SPOTS_NEAR
        } else {
            SPOTS
        };
        let Some((client, d)) = seen.filter(|s| s.1 < sees) else {
            g.stared = 0;
            return false;
        };
        if g.stared == 0 && d > SPOTS_NEAR {
            // First it lets them know.
            g.stared = now.tick + self.rng.secs(2.5, 4.0);
            g.turn_to(Mood::Watch, at, g.stared + 30);
        } else if now.tick >= g.stared {
            g.stared = 0;
            self.charge(g, who, Foe::Player(client), true, now);
        }
        true
    }

    fn charge(&mut self, g: &mut Group, who: usize, foe: Foe, hits: bool, now: Now) {
        let a = &self.animals[who];
        let until = now.tick + self.rng.secs(9.0, 13.0);
        (g.hunt, g.alarm) = (None, None);
        g.charge = Some(Charge {
            foe,
            who: a.id,
            from: a.at,
            until,
            hits,
            blows: 0,
            wait: 0,
        });
        g.turn_to(Mood::Charge, a.at, until);
        for m in &g.members {
            if let Some(&i) = self.slots.get(m) {
                let a = &mut self.animals[i];
                (a.think_at, a.until) = (now.tick, 0);
            }
        }
    }

    /// Whether group `g` stands up to `foe`, who's come `near`, rather than
    /// going; and if so has it do that.
    pub(super) fn stands_up(&mut self, g: &mut Group, foe: Foe, near: f64, now: Now) -> bool {
        use Species::*;
        if g.calm_until > now.tick {
            return false;
        }
        let (young, Some(who)) = self.guard(g) else {
            return false;
        };
        let a = &self.animals[who];
        match foe {
            Foe::Player(client) => {
                let w = self.watchers.iter().find(|w| w.client == client);
                let Some(w) = w.filter(|w| at_hand(self, w)) else {
                    return false;
                };
                let nerve = nerve(a, w, young, now.night(), g.members.len());
                if nerve == Nerve::None {
                    return false;
                }
                self.charge(g, who, foe, nerve == Nerve::Hits, now);
                true
            }
            Foe::Animal(id) => {
                let Some(p) = (self.slots.get(&id))
                    .and_then(|&i| self.peeks.get(i))
                    .copied()
                else {
                    return false;
                };
                // One hunter by itself is something a herd with a stag, or
                // a bear, can see off; a pack, or a lion, isn't.
                let alone = (self.groups.get(&p.group)).is_some_and(|h| h.members.len() < 3);
                let stands = match a.species {
                    // Only once there's no getting away.
                    _ if near > 280.0 => return false,
                    Deer => a.variant % 2 == 1 && g.members.len() > 2,
                    Bear => true,
                    _ => false,
                };
                if !stands || !alone || matches!(p.species, Lion | Tiger) || self.rng.chance(0.4) {
                    // (They think no better of it a moment later.)
                    g.calm_until = now.tick + self.rng.secs(8.0, 15.0);
                    return false;
                }
                let at = a.at;
                self.charge(g, who, foe, false, now);
                self.scare(p.group, at, now);
                true
            }
        }
    }

    /// Give another group a fright from `from`.
    pub(super) fn scare(&mut self, group: u16, from: DVec3, now: Now) {
        let Some(mut g) = self.groups.remove(&group) else {
            return;
        };
        let lead = g.members.first().and_then(|m| self.slots.get(m));
        if let Some(&lead) = lead {
            let at = self.animals[lead].at;
            g.charge = None;
            self.take_fright(&mut g, at, from, now);
        }
        self.groups.insert(group, g);
    }

    /// Those round about who'd run from the same thing see `g` run, and do.
    pub(super) fn others_too(&mut self, species: Species, at: DVec3, from: DVec3, now: Now) {
        use Species::*;
        let grazes = |s: Species| matches!(s, Deer | Rabbit);
        if !grazes(species) {
            return;
        }
        let near: Vec<u16> = (self.groups.iter())
            .filter(|(_, g)| grazes(g.species) && g.alarm.is_none() && g.charge.is_none())
            .filter(|(_, g)| {
                let lead = g.members.first().and_then(|m| self.slots.get(m));
                lead.is_some_and(|&i| self.animals[i].at.distance(at) < 700.0)
            })
            .map(|(&id, _)| id)
            .collect();
        for id in near {
            self.scare(id, from, now);
        }
    }

    /// A hunt's over at `at`, and there may be something in it for others:
    /// crows come down there, and the smaller hunters wait near by.
    pub(super) fn leavings(&mut self, at: DVec3, now: Now) {
        use Species::*;
        let near: Vec<(u16, Species)> = (self.groups.iter())
            .filter(|(_, g)| match g.species {
                Crow => !now.night(),
                Fox | Coyote | Raccoon => true,
                _ => false,
            })
            .filter(|(_, g)| g.alarm.is_none() && g.charge.is_none() && !g.mood.lies())
            .filter(|(_, g)| {
                let lead = g.members.first().and_then(|m| self.slots.get(m));
                let far = if g.species == Crow { 2600.0 } else { 1500.0 };
                lead.is_some_and(|&i| self.animals[i].at.distance(at) < far)
            })
            .map(|(&id, g)| (id, g.species))
            .collect();
        for (id, species) in near {
            let (far, mood) = match species {
                Crow => ((40.0, 110.0), Mood::Feed),
                _ => ((520.0, 640.0), Mood::Travel),
            };
            let open = |s: &super::Spot| s.top - s.ground < 5.0 && s.water.is_none();
            let to = self.somewhere(species, at, None, far, open);
            let until = now.tick + self.rng.secs(22.0, 35.0);
            if let (Some(to), Some(g)) = (to, self.groups.get_mut(&id)) {
                g.hunt = None;
                g.turn_to(mood, to, until);
            }
        }
    }

    /// Where `foe` is, if it can be got at.
    fn foe_at(&self, foe: Foe) -> Option<DVec3> {
        match foe {
            Foe::Player(client) => {
                let w = self.watchers.iter().find(|w| w.client == client)?;
                at_hand(self, w).then_some(w.feet)
            }
            Foe::Animal(id) => self.peeks.get(*self.slots.get(&id)?).map(|p| p.at),
        }
    }

    /// How a charge goes on, while there is one: whether it does.
    pub(super) fn charge_on(&mut self, g: &mut Group, now: Now) -> bool {
        let Some(c) = g.charge else { return false };
        let who = self.slots.get(&c.who).map(|&i| self.animals[i].at);
        let foe = self.foe_at(c.foe);
        let done = match (who, foe) {
            (Some(at), Some(foe)) => {
                let off = at.distance(c.from) > FAR_ENOUGH || foe.distance(at) > SPOTS + 200.0;
                // (Pulled up, or hit often enough.)
                let enough = c.blows >= if c.hits { BLOWS } else { 1 };
                off || (enough && now.tick >= c.wait)
            }
            _ => true,
        };
        if !done && now.tick < c.until.max(c.wait) {
            return true;
        }
        // That's that, for a while. They go their way, without hurry.
        g.charge = None;
        g.calm_until = now.tick + self.rng.secs(14.0, 24.0);
        g.hunts_at = g.hunts_at.max(g.calm_until);
        // (They've seen them now, and needn't stop to look.)
        g.since = g.since.max(g.calm_until);
        let at = who.unwrap_or(g.goal);
        let off = foe.map(|f| (at - f).with_y(0.0).normalize_or(DVec3::X));
        // (Quicker, if whoever it was thinks nothing of it.)
        let near = |f: DVec3| f.distance(at) < 0.5 * g.species.traits().shy;
        if let (Foe::Player(_), Some(f)) = (c.foe, foe.filter(|&f| near(f))) {
            self.take_fright(g, at, f, now);
            return true;
        }
        let to = self.somewhere(g.species, at, off, (400.0, 900.0), |_| true);
        g.home = at;
        g.turn_to(
            Mood::Travel,
            to.unwrap_or(at),
            now.tick + self.rng.secs(9.0, 14.0),
        );
        true
    }

    /// Whether nothing higher than a step is between `a` and `b`.
    fn open(&self, a: DVec3, b: DVec3) -> bool {
        let n = (a.distance(b) / 8.0).ceil().max(1.0);
        (0..n as usize).all(|k| {
            let p = a.lerp(b, k as f64 / n);
            self.map
                .at(p)
                .is_some_and(|s| s.ground < a.y.max(b.y) + 20.0)
        })
    }

    /// Animal `i`'s part in its group's charge.
    pub(super) fn charging(&mut self, i: usize, g: &mut Group, now: Now) {
        let Some(c) = &mut g.charge else { return };
        let Some(foe) = self.foe_at(c.foe) else {
            halt(&mut self.animals[i]);
            return;
        };
        let a = &self.animals[i];
        let (at, t) = (a.at, a.species.traits());
        if a.id != c.who {
            // The others stand by, the young behind.
            let guard = self.slots.get(&c.who).map_or(at, |&i| self.animals[i].at);
            let away = (guard - foe).with_y(0.0).normalize_or(DVec3::X);
            let a = &mut self.animals[i];
            if a.young && at.distance(foe) < guard.distance(foe) + 40.0 {
                a.act = Act::Idle;
                go(a, guard + away * 90.0, 2.0 * t.walk);
            } else {
                face(a, foe);
                a.act = Act::Alert;
            }
            if !c.hits && at.distance(foe) < 0.75 * BLUFF {
                // Whoever it is walks right up to them all the same.
                (c.until, c.wait) = (now.tick, now.tick);
                g.think_at = now.tick;
            }
            return;
        }
        // (It has its eyes on them.)
        self.animals[i].think_at = now.tick + 3;
        let d = (foe - at).with_y(0.0);
        let (far, way) = (d.length(), d.normalize_or(DVec3::X));
        if now.tick < c.wait {
            if !c.hits && far < 0.75 * BLUFF {
                // It hasn't worked: they come on.
                c.wait = now.tick;
                g.think_at = now.tick;
            }
            let a = &mut self.animals[i];
            if now.tick >= a.until {
                face(a, foe);
                a.act = Act::Warn;
            }
            return;
        }
        // (Its front half, and theirs.)
        let reach = t.long + 26.0;
        let stops = if c.hits { reach } else { BLUFF };
        if far > stops {
            let a = &mut self.animals[i];
            a.act = Act::Charge;
            let to = foe - way * 0.7 * stops;
            go(a, to, t.run);
            return;
        }
        let level = (foe.y - at.y).abs() < 40.0;
        let clear = self.open(at, foe);
        let a = &mut self.animals[i];
        face(a, foe);
        if !c.hits {
            // That was all, but they weren't to know.
            (c.blows, c.wait) = (1, now.tick + 60);
            a.act = Act::Warn;
            return;
        }
        if !level || !clear {
            // Behind a wall, or up on something. It waits a bit.
            (c.blows, c.wait) = (c.blows + 1, now.tick + 60);
            a.act = Act::Warn;
            return;
        }
        let Foe::Player(client) = c.foe else { return };
        let w = self.watchers.iter_mut().find(|w| w.client == client);
        let Some(w) = w.filter(|w| now.tick >= w.hit_at + BETWEEN_BLOWS) else {
            // Somebody else has just had them.
            a.act = Act::Warn;
            return;
        };
        w.hit_at = now.tick;
        a.yaw = towards(d);
        act(a, Act::Strike, now, 18);
        (c.blows, c.wait) = (c.blows + 1, now.tick + 2 * BETWEEN_BLOWS / 3 + 20);
        let hard = match a.species {
            Species::Bear if a.variant == 2 => 460.0,
            Species::Bear | Species::Lion | Species::Tiger => 400.0,
            _ => 310.0,
        };
        self.shoves
            .push((client, way * hard + DVec3::Y * 0.45 * hard));
    }

    /// A skunk with somebody too near: it stamps its feet, and if that's no
    /// help turns its back on them.
    pub(super) fn skunk(&mut self, i: usize, from: DVec3, now: Now) {
        let a = &mut self.animals[i];
        if matches!(a.act, Act::Spray | Act::Stamp) && now.tick < a.until {
            return;
        }
        let d = from.distance(a.at);
        let t = a.species.traits();
        if d < 150.0 && now.tick >= a.spent {
            face(a, a.at + (a.at - from));
            act(a, Act::Spray, now, 45);
            // (It has only so much of it.)
            a.spent = now.tick + self.rng.secs(8.0, 12.0);
            let at = a.at;
            let near: Vec<u16> = (self.groups.iter())
                .filter(|(_, g)| avoids(g.species, Species::Skunk) > 0.0)
                .filter(|(_, g)| {
                    let mut all = g.members.iter().filter_map(|m| self.slots.get(m));
                    all.any(|&i| self.animals[i].at.distance(at) < STINKS)
                })
                .map(|(&id, _)| id)
                .collect();
            for id in near {
                self.scare(id, at, now);
            }
        } else if d < 330.0 && now.tick >= a.spent {
            face(a, from);
            act(a, Act::Stamp, now, 30);
        } else {
            let away = (a.at - from).with_y(0.0).normalize_or(DVec3::X);
            a.act = Act::Idle;
            go(a, a.at + away * 150.0, 0.7 * t.run);
        }
    }

    /// A rabbit with somebody too near: still for a moment, then to and fro
    /// to its hole.
    pub(super) fn bolt(&mut self, i: usize, to: DVec3, until: u64, now: Now) {
        let a = &mut self.animals[i];
        let t = a.species.traits();
        let d = to - a.at;
        let far = d.with_y(0.0).length();
        if far < 45.0 {
            // Down it goes, till a while after.
            halt(a);
            let long = until.saturating_sub(now.tick) + self.rng.secs(2.0, 7.0);
            act(a, Act::Hide, now, long);
            return;
        }
        // (Each jinks in its own time.)
        let jink = (now.tick / 11 + a.id as u64).is_multiple_of(2);
        let off = if far < 120.0 {
            0.0
        } else if jink {
            0.65
        } else {
            -0.65
        };
        a.act = Act::Flee;
        a.way.clear();
        a.aim = Some(a.at + ahead(towards(d) + off) * far.min(130.0));
        a.pace = t.run;
    }
}
