//! What animals make up their minds to do.
//!
//! First come the groups (`groups_think`), each once a second or less: where
//! to go next, whether to feed or rest, and what to do about somebody
//! coming too near; what they feel like comes from their needs
//! (`needs.rs`). Then the animals (`think`), a few of them a tick: each
//! does its part in that, the way its kind does. A thought sets what an
//! animal does (`Act`), where it's going and how fast; between thoughts it
//! just gets on with it (`Animal::advance`).

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::manners::{Foe, avoids};
use super::way::{ahead, towards};
use super::{Animal, Fauna, Group, Mode, Mood, Now, Peek, Rng, Watcher, medium};

impl Mood {
    /// They've time to look at who's there.
    fn calm(self) -> bool {
        !matches!(self, Mood::Watch | Mood::Hunt | Mood::Charge) && !self.lies()
    }

    /// They're lying low, whatever for, or up in their trees.
    pub(super) fn lies(self) -> bool {
        matches!(self, Mood::Rest | Mood::Sleep | Mood::Shelter)
    }
}

/// Whatever it is, it's done where it is, though others be near.
trait Holds {
    fn holds(self) -> bool;
}

impl Holds for Act {
    fn holds(self) -> bool {
        use Act::*;
        matches!(
            self,
            Hide | Pounce | Eat | Sleep | Huddle | Bow | Roll | Swat | Shake | Stalk
        ) || matches!(self, Charge | Strike | Stamp | Spray | Curl | Warn)
    }
}

impl Group {
    pub(super) fn turn_to(&mut self, mood: Mood, goal: DVec3, until: u64) {
        (self.mood, self.goal, self.until) = (mood, goal, until);
    }
}

/// How near (as a share of how near they'd be let walking) a player may
/// come to one at `at`, by how they go about it: someone rushing up is
/// nearer than they look, someone standing still hardly there. Crouched or
/// crawling they're not seen so soon.
pub(super) fn manner(w: &Watcher, at: DVec3) -> f64 {
    let towards = w.going.dot((at - w.feet).normalize_or_zero());
    let way = match () {
        _ if w.speed > 220.0 && towards > 0.6 * w.speed => 1.6,
        _ if w.speed > 220.0 => 1.2,
        _ if w.still > 4.0 => 0.25,
        _ if w.still > 1.0 => 0.5,
        _ if w.speed < 70.0 => 0.65,
        _ => 1.0,
    };
    way * w.posture.noticed()
}

/// How far off a fox by itself barks at someone.
const BARKS: f64 = 2200.0;

/// Nobody's afraid of another animal further off than this (units): the
/// most `hunts` and `avoids` say.
const FEARS: f64 = 900.0;

/// Who hunts whom (nobody's ever caught), and how near `prey` lets one.
pub(super) fn hunts(hunter: Species, prey: Species) -> f64 {
    use Species::*;
    match (hunter, prey) {
        (Wolf, Deer) => 900.0,
        (Bear, Deer) => 420.0,
        (Cougar | SnowLeopard | Cheetah | Lion | Tiger | Panther, Deer) => 700.0,
        (Cougar | SnowLeopard | Panther, Raccoon | Squirrel | Duck | Gull) => 250.0,
        (Coyote, Fox | Cat | Raccoon) => 420.0,
        (Coyote, Songbird | Squirrel | Duck | Crow | Gull) => 220.0,
        (Fox | Cat, Songbird | Squirrel | Duck | Crow | Gull) => 170.0,
        (Wolf | Coyote | Fox | Cat, Rabbit) => 280.0,
        (s, Rabbit) if s.big_cat() => 280.0,
        // (They don't notice.)
        (Cat, Butterfly) => 40.0,
        (Bear, Fish) => 90.0,
        _ => 0.0,
    }
}

/// How much of that's left when the hunter's doing `act`: one creeping up
/// isn't noticed so soon, and one asleep is no danger.
fn noticed(act: Act) -> f64 {
    match act {
        Act::Stalk => 0.4,
        Act::Sleep | Act::Sit | Act::Huddle => 0.35,
        _ => 1.0,
    }
}

/// Behind `lead`, `gap` units.
fn behind(lead: &Peek, gap: f64) -> DVec3 {
    lead.at - ahead(lead.yaw) * gap
}

/// How far apart a family walks in line, by its kind.
fn gap(s: Species, young: bool) -> f64 {
    match (s, young) {
        (Species::Duck, true) => 9.0,
        (Species::Duck, false) => 17.0,
        (Species::Raccoon | Species::Skunk, _) => 17.0,
        (Species::Bear | Species::Lion, _) => 38.0,
        (Species::Wolf, _) => 38.0,
        (Species::Coyote, false) => 34.0,
        _ => 26.0,
    }
}

/// Set off for `to`, at `pace`.
pub(super) fn go(a: &mut Animal, to: DVec3, pace: f64) {
    if a.aim.is_none_or(|was| was.distance_squared(to) > 400.0) {
        a.way.clear();
    }
    a.aim = Some(to);
    a.pace = pace;
}

pub(super) fn halt(a: &mut Animal) {
    a.aim = None;
    a.way.clear();
}

/// Stop, and turn to `to`.
pub(super) fn face(a: &mut Animal, to: DVec3) {
    halt(a);
    a.course = towards(to - a.at);
}

/// Do `act` for `ticks`.
pub(super) fn act(a: &mut Animal, what: Act, now: Now, ticks: u64) {
    a.act = what;
    a.until = now.tick + ticks;
}

impl Fauna {
    pub(super) fn groups_think(&mut self, now: Now) {
        let due: Vec<u16> = (self.groups.iter())
            .filter(|(_, g)| g.think_at <= now.tick)
            .map(|(&id, _)| id)
            .collect();
        for id in due {
            let Some(mut g) = self.groups.remove(&id) else {
                continue;
            };
            let lead = g.members.first().and_then(|m| self.slots.get(m)).copied();
            if let Some(lead) = lead {
                // Far off they needn't be quick about it.
                g.think_at = now.tick
                    + if self.animals[lead].far { 60 } else { 15 }
                    + self.rng.below(5) as u64;
                self.plan(id, &mut g, lead, now);
            }
            self.groups.insert(id, g);
        }
        self.pair_up(now);
    }

    /// What group `g`, led by animal `lead`, does next.
    fn plan(&mut self, _id: u16, g: &mut Group, lead: usize, now: Now) {
        use Species::*;
        if g.species == Bee {
            return; // Each for itself.
        }
        let at = self.animals[lead].at;
        let (night, wet) = (now.late(g.species), self.wet(at));
        (g.needs).grow(
            g.species,
            g.mood,
            night,
            wet && !g.hardy && g.species != Gull,
            now.tick,
        );
        if self.charge_on(g, now) {
            return;
        }
        if g.alarm.is_none() && self.goes_for(g, at, now) {
            return;
        }
        self.beware(g, at, now);
        if g.charge.is_some() {
            return;
        }
        if g.alarm.is_some_and(|a| a.2 <= now.tick) {
            g.alarm = None;
            if g.species != Gull {
                g.home = at;
            }
            (g.goal, g.until) = (at, now.tick);
        }
        if g.treat.is_some_and(|t| t.1 <= now.tick) {
            g.treat = None;
        }
        if g.alarm.is_some() {
            return;
        }
        self.chase(g, at, now);
        // Rain and sleep don't wait till they're done, and they're done
        // when it's over.
        let pressing = g.needs.pressing(g.mood);
        let turns = pressing.is_some_and(|m| m != g.mood);
        let over = matches!(g.mood, Mood::Sleep | Mood::Shelter) && pressing.is_none();
        let minds = match g.species {
            Duck | Fish | Crab | Butterfly => false,
            _ => turns || over,
        };
        if now.tick < g.until && !minds {
            return;
        }
        let asleep = if g.species.nocturnal() {
            // Some are up and about in the day, too.
            !night && self.rng.chance(0.55)
        } else {
            night
        };
        let secs = |rng: &mut Rng, a: f64, b: f64| now.tick + rng.secs(a, b);
        match g.species {
            Duck => {
                let swims = |s: &super::Spot| s.depth() > 7.0;
                let ashore = self.map.at(at).is_some_and(|s| s.depth() <= 5.0);
                if (asleep || (!wet && self.rng.chance(0.12)))
                    && !ashore
                    && let Some((dry, _)) = self.bank(at, 420.0)
                {
                    (g.goal, g.mood) = (dry, Mood::Rest);
                    g.until = secs(&mut self.rng, 25.0, 50.0);
                    return;
                }
                if asleep && ashore {
                    (g.goal, g.mood) = (at, Mood::Rest);
                    g.until = secs(&mut self.rng, 20.0, 40.0);
                } else if !ashore && self.rng.chance(0.4) {
                    (g.goal, g.mood) = (at, Mood::Feed);
                    g.until = secs(&mut self.rng, 7.0, 14.0);
                } else {
                    let from = if at.distance(g.home) > 700.0 {
                        g.home
                    } else {
                        at
                    };
                    if let Some(p) = self.somewhere(Duck, from, None, (90.0, 420.0), swims) {
                        (g.goal, g.mood) = (p, Mood::Travel);
                        g.until = secs(&mut self.rng, 9.0, 18.0);
                    }
                }
            }
            Fish => {
                let deep = |s: &super::Spot| s.depth() > 24.0;
                let from = if at.distance(g.home) > 600.0 {
                    g.home
                } else {
                    at
                };
                if let Some(p) = self.somewhere(Fish, from, None, (100.0, 420.0), deep)
                    && let Some(s) = self.map.at(p)
                {
                    let up = self.rng.range(0.35, 0.85);
                    g.goal = p.with_y(s.ground + up * s.depth());
                    g.mood = Mood::Travel;
                }
                g.until = secs(&mut self.rng, 6.0, 12.0);
            }
            Parrot | Songbird | Crow => {
                let big = g.species == Parrot;
                if let Some(mood) = pressing {
                    // Up a tree for the night; under one, from the rain.
                    let to = if g.mood == mood {
                        None
                    } else if mood == Mood::Shelter {
                        self.cover(g.species, at, 1200.0)
                    } else {
                        self.perch(at, (0.0, 1500.0))
                    };
                    g.goal = to.unwrap_or(g.goal);
                    g.mood = mood;
                    g.until = secs(&mut self.rng, 15.0, 30.0);
                } else if g.species == Crow && g.mood == Mood::Feed {
                    // Up, to see what else there is.
                    if let Some(p) = self.lookout(at, (60.0, 1100.0)) {
                        g.goal = p;
                    }
                    g.mood = Mood::Travel;
                    g.until = secs(&mut self.rng, 12.0, 28.0);
                } else if !big && g.mood != Mood::Feed {
                    // Down from the trees to look for seeds.
                    let open = |s: &super::Spot| s.top - s.ground < 5.0;
                    let down = self.map.at(at).map_or(at, |s| at.with_y(s.ground));
                    if let Some(p) = self.somewhere(g.species, down, None, (100.0, 700.0), open) {
                        (g.goal, g.mood) = (p, Mood::Feed);
                    }
                    g.until = secs(&mut self.rng, 18.0, 35.0);
                } else {
                    let far = if big { (350.0, 1500.0) } else { (60.0, 900.0) };
                    if let Some(p) = self.perch(at, far) {
                        (g.goal, g.mood) = (p, Mood::Travel);
                    }
                    g.until = if big {
                        secs(&mut self.rng, 18.0, 40.0)
                    } else {
                        secs(&mut self.rng, 8.0, 16.0)
                    };
                }
            }
            Gull => self.plan_gulls(g, at, pressing, now),
            Squirrel => {
                g.mood = pressing.unwrap_or(Mood::Feed);
                g.until = secs(&mut self.rng, 10.0, 20.0);
            }
            Butterfly | Crab => {
                g.mood = if asleep { Mood::Rest } else { Mood::Feed };
                g.until = secs(&mut self.rng, 10.0, 20.0);
            }
            _ => self.plan_beast(g, lead, at, pressing, now),
        }
    }

    /// Whether somebody's too near for the group's liking, and what they do
    /// about it: look, or go. They all do as one.
    fn beware(&mut self, g: &mut Group, at: DVec3, now: Now) {
        use Species::*;
        // (Those that don't run keep an eye on whoever it is.)
        let stays = matches!(g.species, Skunk | Hedgehog);
        if g.treat.is_some() || (!stays && g.alarm.is_some_and(|a| a.2 > now.tick + 30)) {
            return;
        }
        let t = g.species.traits();
        // (Asleep they're slower to notice.)
        let dozing = g.mood == Mood::Sleep;
        let shy = t.shy
            * if dozing { 0.6 } else { 1.0 }
            * if g.members.len() > 1 && g.species == Bear {
                1.35
            } else {
                1.0
            };
        // One by itself isn't so quick to look away.
        let lone = g.species == Fox && g.members.len() == 1;
        let (mut threat, mut watched): (Option<(DVec3, f64, Foe)>, Option<f64>) = (None, None);
        for m in &g.members {
            let Some(&i) = self.slots.get(m) else {
                continue;
            };
            let a = &self.animals[i];
            for w in &self.watchers {
                // Those that have had food from them mind them less.
                let known = match a.trust {
                    Some((p, n)) if p == w.player => 0.5f64.powi(n as i32),
                    _ => 1.0,
                };
                let eaten = if a.fed_within(now, 240) { 0.3 } else { 1.0 };
                let d = a.at.distance(w.feet);
                if d < shy * manner(w, a.at) * known * eaten {
                    if threat.is_none_or(|t| d < t.1) {
                        threat = Some((w.feet, d, Foe::Player(w.client)));
                    }
                } else if d < if lone { BARKS } else { 1.7 * shy } * known * w.posture.noticed() {
                    watched = Some(watched.map_or(d, |v: f64| v.min(d)));
                }
            }
            for p in &self.peeks {
                // (Most are nowhere near.)
                if p.at.distance_squared(a.at) > FEARS * FEARS {
                    continue;
                }
                let far = (hunts(p.species, g.species) * noticed(p.act))
                    .max(avoids(g.species, p.species));
                if far > 0.0 && !p.pet && p.at.distance_squared(a.at) < far * far {
                    let d = p.at.distance(a.at);
                    if threat.is_none_or(|t| d < t.1) {
                        threat = Some((p.at, d, Foe::Animal(p.id)));
                    }
                }
            }
        }
        let Some((from, d, who)) = threat else {
            // Big ones stop and look at who's there.
            let looks = matches!(
                g.species,
                Wolf | Coyote | Bear | Deer | Fox | Raccoon | Rabbit
            ) || g.species.big_cat();
            if watched.is_some() && looks {
                if g.mood.calm() && now.tick >= g.since {
                    let long = self.rng.secs(3.0, 5.0);
                    g.turn_to(Mood::Watch, at, now.tick + long);
                    // Then they've seen them, for a while.
                    g.since = now.tick + self.rng.secs(14.0, 22.0);
                    if lone {
                        // (Time for a few barks, and longer without.)
                        g.until = now.tick + self.rng.secs(6.0, 10.0);
                        g.since = now.tick + self.rng.secs(28.0, 50.0);
                    }
                }
            } else if g.mood == Mood::Watch {
                (g.mood, g.until) = (Mood::Feed, now.tick);
            }
            return;
        };
        if self.stands_up(g, who, d, now) {
            return;
        }
        self.take_fright(g, at, from, now);
        self.others_too(g.species, at, from, now);
    }

    /// Group `g`, at `at`, is off, away from `from`.
    pub(super) fn take_fright(&mut self, g: &mut Group, at: DVec3, from: DVec3, now: Now) {
        use Species::*;
        let away = (at - from).with_y(0.0).normalize_or(DVec3::X);
        let (near, far) = match g.species {
            Deer | Wolf | Coyote => (900.0, 1500.0),
            Bear | Fox | Cat | Raccoon | Lion => (500.0, 900.0),
            Cougar | SnowLeopard | Cheetah | Tiger | Panther => (700.0, 1200.0),
            Rabbit => (320.0, 620.0),
            Parrot => (600.0, 1500.0),
            Songbird | Crow => (200.0, 900.0),
            Duck => (260.0, 460.0),
            Crab => (60.0, 160.0),
            Butterfly => (60.0, 140.0),
            _ => (150.0, 350.0),
        };
        let to = match g.species {
            Parrot | Songbird => {
                let there = at + away * 0.5 * (near + far);
                self.perch(there, (0.0, 0.8 * far))
                    .or_else(|| self.perch(at, (150.0, 2000.0)))
            }
            Crow => {
                let there = at + away * 0.5 * (near + far);
                self.lookout(there, (0.0, 0.8 * far))
                    .or_else(|| self.lookout(at, (150.0, 2000.0)))
            }
            Gull => Some(self.gulls_flee(at, away)),
            Duck => {
                let swims = |s: &super::Spot| s.depth() > 7.0;
                let short = (near * 0.4, far * 0.5);
                self.somewhere(Duck, at, Some(away), (near, far), swims)
                    .or_else(|| self.somewhere(Duck, at, Some(away), short, swims))
                    .or_else(|| self.somewhere(Duck, at, None, (near, 2.0 * far), swims))
            }
            s => {
                let open = |_: &super::Spot| true;
                self.somewhere(s, at, Some(away), (near, far), open)
                    .or_else(|| self.somewhere(s, at, Some(away), (near * 0.3, near), open))
            }
        };
        let to = to.unwrap_or(at + away * 0.5 * near);
        let long = if g.species == Gull {
            self.rng.secs(9.0, 15.0)
        } else {
            self.rng.secs(4.0, 7.0)
        };
        g.alarm = Some((from, to, now.tick + long));
        g.goal = to;
        // They've other things to do now than nap or hunt.
        (g.mood, g.hunt) = (Mood::Travel, None);
        g.needs.tired *= 0.5;
        // Now, not when they next get round to it.
        for m in &g.members {
            if let Some(&i) = self.slots.get(m) {
                let a = &mut self.animals[i];
                a.fright = (from, now.tick + long);
                a.think_at = a.think_at.min(now.tick + self.rng.below(4) as u64);
                if !matches!(a.act, Act::Stamp | Act::Spray | Act::Hide) {
                    a.until = 0;
                }
            }
        }
    }

    pub(super) fn think(&mut self, now: Now) {
        for i in 0..self.animals.len() {
            if self.animals[i].think_at > now.tick {
                continue;
            }
            let near = match self.animals[i].species {
                Species::Fish | Species::Duck | Species::Butterfly => 5,
                Species::Hive => 900,
                _ => 7,
            };
            let a = &mut self.animals[i];
            a.think_at = now.tick + if a.far { 24 } else { near };
            if a.pet.is_some() {
                self.pet(i, now);
            } else if let Some(mut g) = self.groups.remove(&a.group) {
                if g.charge.is_some() {
                    self.charging(i, &mut g, now);
                } else {
                    self.think_one(i, &g, now);
                }
                self.make_room(i, &g);
                let id = self.animals[i].group;
                self.groups.insert(id, g);
            }
            // Got nowhere for a while: look for a way, or give it up.
            let a = &mut self.animals[i];
            if a.stuck > 90 {
                // (The way it had is no good, either.)
                a.way.clear();
            }
            if a.stuck > 36
                && let Some(aim) = a.aim
                && a.mode == Mode::Foot
                && a.way.is_empty()
            {
                let (id, at, m) = (a.id, a.at, medium(a.species));
                let wide = a.body().map_or(0.0, |b| super::body::width(&b));
                a.stuck = 0;
                if (a.pet.is_none() && a.rank > 0) || at.distance(aim) > 1600.0 {
                    a.aim = None;
                } else if !self.finder.ask(id, m, wide, at, aim) {
                    self.animals[i].stuck = 20;
                }
            }
        }
    }

    /// Not standing in each other: the later in rank steps aside.
    fn make_room(&mut self, i: usize, g: &Group) {
        let a = &self.animals[i];
        if a.mode != Mode::Foot || a.act.holds() {
            return;
        }
        let wide = |s: Species, young: bool| s.traits().long * if young { 0.45 } else { 0.9 };
        let own = wide(a.species, a.young);
        let close = (g.members.iter().take(a.rank as usize))
            .filter_map(|m| self.peeks.get(*self.slots.get(m)?))
            .find(|p| {
                let room = own + wide(p.species, p.young);
                p.mode == Mode::Foot && (p.at - a.at).length_squared() < room * room
            })
            .copied();
        if let Some(p) = close {
            let apart = a.at - p.at;
            // (Right on it, any way will do: each its own.)
            let way = if apart.length() < 1.0 {
                ahead(a.id as f64 * 2.4)
            } else {
                apart.with_y(0.0).normalize_or(DVec3::X)
            };
            let a = &mut self.animals[i];
            let pace = a.pace.max(0.5 * a.species.traits().walk);
            go(a, a.at + way * (own + 10.0), pace);
            if a.act != Act::Fly {
                a.act = Act::Idle;
            }
        }
    }

    /// The animal before animal `i` in its group (the leader for the
    /// first).
    pub(super) fn before(&self, g: &Group, rank: u8) -> Option<Peek> {
        let m = g.members.get((rank as usize).checked_sub(1)?)?;
        self.peeks.get(*self.slots.get(m)?).copied()
    }

    fn think_one(&mut self, i: usize, g: &Group, now: Now) {
        use Species::*;
        // Eating out of somebody's hand.
        if self.animals[i].act == Act::Eat && now.tick < self.animals[i].until {
            return;
        }
        match self.animals[i].species {
            Duck => self.duck(i, g, now),
            Fish => self.fish(i, g, now),
            Crab => self.crab(i, g, now),
            Squirrel => self.squirrel(i, g, now),
            Parrot | Songbird | Crow => self.bird(i, g, now),
            Gull => self.gull(i, g, now),
            Bee => self.bee(i, g, now),
            Butterfly => self.butterfly(i, g, now),
            Hive => {}
            _ => self.beast(i, g, now),
        }
    }

    /// Follow the one before in line, as fast as it takes.
    pub(super) fn trail(&mut self, i: usize, g: &Group) -> Option<f64> {
        let lead = self.before(g, self.animals[i].rank)?;
        let a = &mut self.animals[i];
        let t = a.species.traits();
        let gap = gap(a.species, a.young);
        let to = behind(&lead, gap);
        let far = (lead.at - a.at).with_y(0.0).length();
        if far > 1.35 * gap || lead.speed > 0.4 * t.walk {
            // Straight to the one before, until near enough to fall in.
            let to = if far > 3.0 * gap { lead.at } else { to };
            let pace = lead.speed.max(0.5 * t.walk) + 1.6 * (far - gap).max(-20.0);
            go(a, to, pace.clamp(0.25 * t.walk, t.run));
            a.act = Act::Idle;
        } else {
            halt(a);
        }
        Some(far)
    }
}
