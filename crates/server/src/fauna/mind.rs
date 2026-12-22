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
use super::way::{ahead, towards, wrapped};
use super::{Animal, Fauna, Group, Mode, Mood, Now, Peek, Rng, TOTAL, Watcher, medium};

/// How long (ticks) after being paired a duck has a brood, and how long
/// until that's grown.
const BROOD_AFTER: u64 = 90 * 30;
const GROWN_AFTER: u64 = 12 * 60 * 30;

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
    /// Somewhere about `far` units from `from`, roughly along `dir` if
    /// that's given, where `species` can be.
    pub(super) fn somewhere(
        &mut self,
        species: Species,
        from: DVec3,
        dir: Option<DVec3>,
        far: (f64, f64),
        suits: impl Fn(&super::Spot) -> bool,
    ) -> Option<DVec3> {
        let m = medium(species);
        let body = species.body(Act::Idle, false);
        // (The first there is, if there's none with room to turn round.)
        let mut tight = None;
        let found = (0..9).find_map(|k| {
            let d = match dir {
                // Wider off it each time.
                Some(d) => {
                    let off = 0.3 * k as f64 * self.rng.range(-1.0, 1.0);
                    ahead(towards(d) + off)
                }
                None => self.rng.way(),
            };
            let p = from + d * self.rng.range(far.0, far.1) * (1.0 - 0.06 * k as f64);
            let s = self.map.at(p).filter(|s| m.holds(s) && suits(s))?;
            // (Not up on somebody's house, nor down a hole.)
            let steep = (s.ground - from.y).abs() > 40.0 + 0.6 * far.1;
            if steep && species != Species::Duck {
                return None;
            }
            let p = p.with_y(super::surface(species, &s));
            let look = super::Look::new(&self.map, p.y);
            if (body.as_ref()).is_none_or(|b| super::body::roomy(&look, b, p)) {
                return Some(p);
            }
            tight = tight.or(Some(p));
            None
        });
        found.or(tight)
    }

    /// A place on top of a tree about `far` from `from`.
    fn perch(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let all: Vec<DVec3> = (self.map.near(from, 3))
            .flat_map(|t| t.perches.iter().map(|p| p.as_dvec3()))
            .filter(|p| (far.0..far.1).contains(&(*p - from).with_y(0.0).length()))
            .collect();
        (!all.is_empty()).then(|| all[self.rng.below(all.len())])
    }

    /// As `perch`, or on a post or the edge of a roof: crows aren't choosy.
    fn lookout(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let near = |p: &DVec3| {
            (far.0..far.1).contains(&(*p - from).with_y(0.0).length())
                && (p.y - from.y).abs() < 700.0
        };
        let all: Vec<DVec3> = (self.map.near(from, 2))
            .flat_map(|t| t.lookouts.iter().map(|p| p.as_dvec3()))
            .filter(near)
            .collect();
        if all.is_empty() || self.rng.chance(0.4) {
            return self
                .perch(from, far)
                .or_else(|| all.get(self.rng.below(all.len())).copied());
        }
        Some(all[self.rng.below(all.len())])
    }

    fn flower(&mut self, from: DVec3, far: f64) -> Option<DVec3> {
        let all: Vec<DVec3> = (self.map.near(from, 1))
            .flat_map(|t| t.flowers.iter().map(|p| p.as_dvec3()))
            .filter(|p| p.distance(from) < far && p.distance(from) > 8.0)
            .collect();
        (!all.is_empty()).then(|| all[self.rng.below(all.len())])
    }

    /// The nearest trunk to `p`: its middle, how thick it is (half), its
    /// foot's height, and how high it's bare.
    fn trunk(&self, p: DVec3) -> Option<(DVec3, f64)> {
        let all = self.map.near(p, 1).flat_map(|t| t.trunks.iter());
        let (foot, bare) =
            all.min_by_key(|t| (t.0.as_dvec3() - p).with_y(0.0).length_squared() as i64)?;
        Some((foot.as_dvec3(), *bare as f64))
    }

    /// Dry land by the water near `p`, facing it: where, and the water.
    pub(super) fn bank(&mut self, p: DVec3, far: f64) -> Option<(DVec3, DVec3)> {
        for _ in 0..10 {
            let d = self.rng.way();
            // Out from here, to where it changes.
            let wet = self.map.at(p)?.water.is_some();
            let mut last = p;
            let mut r = 12.0;
            while r < far {
                let q = p + d * r;
                let Some(s) = self.map.at(q) else { break };
                if s.water.is_some() != wet {
                    let (dry, water) = if wet { (q + d * 9.0, last) } else { (last, q) };
                    let Some(land) = self.map.at(dry) else { break };
                    if land.water.is_none() && (land.ground - p.y).abs() < 40.0 {
                        return Some((dry.with_y(land.ground), water));
                    }
                    break;
                }
                (last, r) = (q, r + 12.0);
            }
        }
        None
    }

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

    /// Single ducks find each other, pairs have ducklings, and those grow
    /// up and go their own way.
    fn pair_up(&mut self, now: Now) {
        if !now.tick.is_multiple_of(30) {
            return;
        }
        let ducks: Vec<u16> = (self.groups.iter())
            .filter(|(_, g)| g.species == Species::Duck)
            .map(|(&id, _)| id)
            .collect();
        // Ones on their own: their group, whether a drake, where.
        let single: Vec<(u16, u8, DVec3)> = (ducks.iter())
            .filter_map(|id| {
                let g = &self.groups[id];
                let [m] = g.members[..] else { return None };
                let a = &self.animals[*self.slots.get(&m)?];
                (!a.young && g.alarm.is_none()).then_some((*id, a.variant, a.at))
            })
            .collect();
        for (k, &(id, sex, at)) in single.iter().enumerate() {
            let other = (single[k + 1..].iter())
                .filter(|o| o.1 != sex && o.2.distance(at) < 2500.0)
                .min_by_key(|o| o.2.distance(at) as i64);
            let Some(&(other, _, there)) = other else {
                continue;
            };
            if there.distance(at) > 45.0 {
                // Towards each other.
                for (g, to) in [(id, there), (other, at)] {
                    let g = self.groups.get_mut(&g).expect("listed");
                    (g.goal, g.mood, g.until) = (to, Mood::Travel, now.tick + 90);
                }
                continue;
            }
            let (hen, drake) = if sex == 0 { (id, other) } else { (other, id) };
            let him = self.groups.remove(&drake).expect("listed").members;
            let g = self.groups.get_mut(&hen).expect("listed");
            g.members.extend(him);
            (g.since, g.until) = (now.tick, 0);
            self.rank();
            // (The rest next time: the list's out of date.)
            return;
        }
        for id in ducks {
            let Some(g) = self.groups.get(&id) else {
                continue;
            };
            let of = |m: &u16| self.slots.get(m).map(|&i| &self.animals[i]);
            let grown = (g.members.iter())
                .filter_map(of)
                .find(|a| a.young && now.tick > a.born + GROWN_AFTER)
                .map(|a| (a.id, a.at));
            if let Some((who, at)) = grown {
                let i = self.slots[&who];
                let sex = self.rng.below(2) as u8;
                let a = &mut self.animals[i];
                (a.young, a.variant, a.rev) = (false, sex, a.rev.wrapping_add(1));
                let own = self.new_group(now, Species::Duck, at);
                let g = self.groups.get_mut(&id).expect("listed");
                g.members.retain(|&m| m != who);
                // The next brood can come in its time.
                g.since = now.tick;
                let own = self.groups.get_mut(&own).expect("new");
                own.members.push(who);
                self.rank();
                return;
            }
            let pair = g.members.len() == 2 && g.members.iter().filter_map(of).all(|a| !a.young);
            if pair
                && now.tick > g.since + BROOD_AFTER
                && !now.night()
                && g.alarm.is_none()
                && let Some(hen) = of(&g.members[0]).map(|a| a.at)
                && self.animals.len() < TOTAL * 3 / 4
                && self.room(hen, 5)
            {
                let g = self.groups.get_mut(&id).expect("listed");
                g.since = now.tick;
                for k in 0..3 + self.rng.below(3) {
                    let at = hen + self.rng.way() * 0.1 * k as f64;
                    self.add(now, Species::Duck, 0, true, at, id);
                }
                return;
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
    fn before(&self, g: &Group, rank: u8) -> Option<Peek> {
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

    fn duck(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Duck.traits();
        let a = &self.animals[i];
        let (at, rank, young, id) = (a.at, a.rank, a.young, a.id);
        if a.mode == Mode::Air {
            // In the air it stays till it's down.
            if a.aim.is_none() {
                let a = &mut self.animals[i];
                a.mode = Mode::Foot;
                a.act = Act::Idle;
            }
            return;
        }
        let family = (g.members.iter())
            .filter_map(|m| self.slots.get(m))
            .any(|&k| self.animals[k].young);
        if let Some((from, to, _)) = g.alarm {
            let near = from.distance(at) < 170.0;
            let far = to.distance(at);
            let a = &mut self.animals[i];
            if !family && near && far > 200.0 {
                // Off over the water. (Not from little ones.)
                (a.mode, a.act) = (Mode::Air, Act::Fly);
                a.way.clear();
                a.aim = Some(to + self.rng.way() * 25.0);
                if self
                    .map
                    .at(a.aim.expect("set"))
                    .is_none_or(|s| s.depth() < 7.0)
                {
                    a.aim = Some(to);
                }
                a.pace = 300.0;
                return;
            }
            if rank == 0 {
                a.act = Act::Idle;
                go(a, to, if family { 0.8 } else { 1.0 } * t.run);
            } else {
                self.trail(i, g);
                let a = &mut self.animals[i];
                a.pace = a.pace.max(0.7 * t.run);
            }
            return;
        }
        if let Some((to, _)) = g.treat {
            let a = &mut self.animals[i];
            if (to - at).with_y(0.0).length() > 30.0 + 7.0 * rank as f64 {
                (a.act, a.until) = (Act::Idle, 0);
                go(a, to, 1.6 * t.walk);
            } else if now.tick >= a.until {
                face(a, to);
                act(a, Act::Forage, now, self.rng.secs(1.0, 3.0));
            }
            return;
        }
        let far = (g.goal - at).with_y(0.0).length();
        // The brood goes wherever its mother does; he keeps by her side.
        let mother = self
            .before(g, if rank > 1 { rank } else { 1 })
            .filter(|_| rank > 0);
        if let Some(m) = mother {
            let to = (m.at - at).with_y(0.0).length();
            let still = m.speed < 5.0;
            if young || !family {
                let near = if young { 14.0 } else { 26.0 };
                if !(still && to < near) {
                    if young {
                        self.trail(i, g);
                    } else {
                        let side = m.at + ahead(m.yaw - 2.2) * 15.0;
                        let pace = m.speed + 1.2 * (to - 12.0).max(0.0);
                        go(&mut self.animals[i], side, pace.clamp(12.0, t.run));
                    }
                    self.animals[i].act = Act::Idle;
                    return;
                }
            } else if to > 45.0 || !still {
                // A father brings up the side.
                let hen = self.before(g, 1).unwrap_or(m);
                let side = hen.at + ahead(hen.yaw - 1.9) * 20.0;
                let pace = hen.speed + 1.2 * (side - at).length();
                go(&mut self.animals[i], side, pace.clamp(12.0, t.run));
                self.animals[i].act = Act::Idle;
                return;
            }
            halt(&mut self.animals[i]);
        } else if g.mood == Mood::Travel || (g.mood == Mood::Rest && far > 14.0) {
            let a = &mut self.animals[i];
            if far > 10.0 {
                // Not so fast that the little ones can't keep up.
                go(a, g.goal, t.walk);
                a.act = Act::Idle;
                return;
            }
            halt(a);
        }
        let a = &mut self.animals[i];
        if now.tick < a.until {
            return;
        }
        let what = match g.mood {
            Mood::Rest if now.night() => Act::Sleep,
            Mood::Rest => [Act::Sit, Act::Wash, Act::Sit][self.rng.below(3)],
            _ if !a.afloat => [Act::Forage, Act::Idle, Act::Wash][self.rng.below(3)],
            _ if g.mood == Mood::Feed && self.rng.chance(0.6) => Act::Dabble,
            _ => [Act::Idle, Act::Wash][self.rng.below(2)],
        };
        // Not all at once.
        let long = self.rng.secs(1.5, 4.0) + id as u64 % 9;
        act(a, what, now, long);
    }

    fn fish(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Fish.traits();
        let a = &self.animals[i];
        // The usual three: keep apart, go the same way, keep together.
        let (mut apart, mut along, mut mid, mut n) = (DVec3::ZERO, DVec3::ZERO, DVec3::ZERO, 0.0);
        for m in &g.members {
            let Some(p) = self.slots.get(m).and_then(|&k| self.peeks.get(k)) else {
                continue;
            };
            if p.id == a.id {
                continue;
            }
            let d = a.at - p.at;
            let l = d.length().max(0.5);
            if l < 14.0 {
                apart += d / l * (14.0 - l) / 14.0;
            }
            along += ahead(p.yaw);
            mid += p.at;
            n += 1.0;
        }
        let mut to = (g.goal - a.at).normalize_or_zero() * 0.9 + ahead(a.yaw) * 0.6;
        let mut pace = t.walk;
        if n > 0.0 {
            let off = mid / n - a.at;
            to += 1.6 * apart + 0.8 * along / n + off / 30.0;
            // Catching up with the others, or waiting for them.
            pace *= (1.0 + 0.02 * off.dot(ahead(a.yaw))).clamp(0.5, 2.0);
        }
        if now.tick < a.fright.1 && g.treat.is_none() {
            // Every one its own way, then all together again.
            let away = (a.at - a.fright.0).with_y(0.0).normalize_or(DVec3::X);
            let out = ahead(a.id as f64 * 2.4);
            let first = a.fright.1.saturating_sub(now.tick) > 90;
            to = away + if first { 0.9 } else { 0.1 } * out + if first { 0.0 } else { 0.5 } * to;
            pace = t.run;
        }
        if let Some((treat, _)) = g.treat {
            to = (treat - a.at).with_y(4.0) / 60.0 + 1.5 * apart;
            pace = 1.5 * t.walk;
        }
        let goal = g.goal.y + 6.0 * ((a.id % 5) as f64 - 2.0);
        let a = &mut self.animals[i];
        let flat = to.with_y(0.0).normalize_or(ahead(a.yaw));
        a.aim = Some((a.at + flat * 60.0).with_y(goal));
        a.pace = pace;
        a.stuck = 0;
        a.act = Act::Idle;
    }

    fn crab(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Crab.traits();
        let nearest = (self.watchers.iter())
            .map(|w| {
                (w.feet, {
                    let at = self.animals[i].at;
                    w.feet.distance(at) / manner(w, at)
                })
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let a = &mut self.animals[i];
        if a.act == Act::Hide {
            // Out again once it's been quiet.
            if nearest.is_some_and(|n| n.1 < 1.3 * t.shy) {
                a.until = now.tick + self.rng.secs(2.0, 4.0);
            }
            if now.tick >= a.until {
                act(a, Act::Alert, now, 30);
            }
            return;
        }
        if let Some((to, _)) = g.treat {
            if a.at.distance(to) > 30.0 {
                go(a, to, t.walk);
                a.act = Act::Idle;
            } else {
                halt(a);
                act(a, Act::Eat, now, 30);
            }
            return;
        }
        if now.tick < a.fright.1 || nearest.is_some_and(|n| n.1 < 0.8 * t.shy) {
            let close = nearest.is_some_and(|n| n.1 < 0.6 * t.shy);
            if close && !a.afloat && a.count.is_multiple_of(2) {
                halt(a);
                act(a, Act::Hide, now, self.rng.secs(4.0, 8.0));
            } else if a.aim.is_none() {
                let away = (a.at - a.fright.0).normalize_or(DVec3::X);
                let side = away.cross(DVec3::Y) * if a.side > 0.0 { 1.0 } else { -1.0 };
                a.act = Act::Idle;
                let to = a.at + (away + 0.8 * side) * 80.0;
                go(a, to, t.run);
                a.count = a.count.wrapping_add(1);
            }
            return;
        }
        if let Some((from, d)) = nearest
            && d < 1.5 * t.shy
        {
            // Claws up at whoever's looking.
            face(a, from);
            act(a, Act::Warn, now, 20);
            return;
        }
        if a.aim.is_some() || now.tick < a.until {
            return;
        }
        if g.mood == Mood::Rest {
            act(a, Act::Hide, now, self.rng.secs(8.0, 20.0));
            return;
        }
        if self.rng.chance(0.5) {
            let (home, at) = (g.home, a.at);
            let shallow = |s: &super::Spot| s.depth() < 25.0;
            let to = self.somewhere(Species::Crab, home, None, (10.0, 160.0), shallow);
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            if let Some(p) = to.filter(|p| (p.y - at.y).abs() < 40.0) {
                go(a, p, t.walk * self.rng.range(0.7, 1.5));
            }
        } else {
            act(a, Act::Forage, now, self.rng.secs(1.0, 4.0));
        }
    }

    fn squirrel(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Squirrel.traits();
        let at = self.animals[i].at;
        let scared = now.tick < self.animals[i].fright.1 && g.treat.is_none();
        let watcher = (self.watchers.iter())
            .map(|w| (w.feet, w.feet.distance(at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if self.animals[i].mode == Mode::Trunk {
            let bare = self.trunk(at).map_or(30.0, |t| t.1);
            let a = &mut self.animals[i];
            let foot = a.spot.y;
            // Round the far side from whoever's there.
            let hidden = watcher.filter(|w| w.1 < 900.0).map(|w| {
                let from = towards(a.trunk.0.with_y(0.0) - w.0.with_y(0.0));
                a.trunk.1 + wrapped(from - a.trunk.1)
            });
            if scared || watcher.is_some_and(|w| w.1 < 1.2 * t.shy) {
                let up = foot + (bare - 9.0).clamp(14.0, 90.0);
                a.aim = Some(DVec3::new(hidden.unwrap_or(a.trunk.1), up, 0.0));
                (a.pace, a.act) = (0.8 * t.run, Act::Climb);
                a.until = now.tick + self.rng.secs(2.0, 6.0);
            } else if g.mood.lies() {
                // Under the leaves; to sleep, in among them, in its nest.
                let nests = g.mood == Mood::Sleep;
                let under = foot + (bare - 9.0).clamp(14.0, 90.0);
                let up = if nests { under + 22.0 } else { under };
                if a.aim.is_none() && a.at.y > up - 2.0 && nests {
                    a.act = Act::Hide;
                } else {
                    a.aim = Some(DVec3::new(a.trunk.1, up, 0.0));
                    (a.pace, a.act) = (t.walk, Act::Climb);
                }
                // Not all out again at once.
                a.until = now.tick + self.rng.secs(0.0, 5.0);
            } else if now.tick >= a.until {
                if a.at.y <= foot + 2.0 {
                    // Down.
                    (a.mode, a.act) = (Mode::Foot, Act::Idle);
                    a.at = a.at.with_y(foot) - ahead(a.yaw) * 4.0;
                    a.aim = None;
                } else {
                    let round = a.trunk.1 + self.rng.range(-1.5, 1.5);
                    a.aim = Some(DVec3::new(round, foot, 0.0));
                    (a.pace, a.act) = (t.walk, Act::Climb);
                }
            }
            return;
        }
        let climb = |a: &mut Animal, foot: DVec3, map: &super::Map| {
            // At the trunk already?
            let out = (a.at - foot).with_y(0.0);
            let turn = towards(out);
            // How thick it is there.
            let way = ahead(turn);
            let thick = (4..30)
                .map(|r| r as f64)
                .find(|r| {
                    let s = map.at(foot + way * *r);
                    s.is_some_and(|s| s.ground < foot.y + 20.0)
                })
                .unwrap_or(10.0);
            if out.length() < thick + 16.0 {
                a.mode = Mode::Trunk;
                a.trunk = (foot.with_y(thick + 0.5), turn);
                a.spot = foot;
                a.act = Act::Climb;
                a.at.y = a.at.y.max(foot.y + 3.0);
                a.aim = Some(DVec3::new(turn, foot.y + 20.0, 0.0));
                a.on_trunk();
                return true;
            }
            false
        };
        let resting = g.mood.lies();
        if scared || resting || (self.animals[i].count >= 5 && g.treat.is_none()) {
            let Some((foot, _)) = self.trunk(at) else {
                let a = &mut self.animals[i];
                let away = (at - a.fright.0).with_y(0.0).normalize_or(DVec3::X);
                go(a, at + away * 200.0, t.run);
                return;
            };
            let a = &mut self.animals[i];
            if climb(a, foot, &self.map) {
                a.pace = if scared { t.run } else { t.walk };
                a.count = 0;
                a.until = now.tick + self.rng.secs(4.0, 9.0);
            } else {
                a.act = Act::Idle;
                go(a, foot, if scared { t.run } else { 1.2 * t.walk });
                // (Its foot's no place to stand: near is near enough.)
                a.stuck = 0;
            }
            return;
        }
        if let Some((to, _)) = g.treat
            && at.distance(to) > 45.0
        {
            go(&mut self.animals[i], to, t.walk);
            return;
        }
        // One runs after another now and then.
        if self.animals[i].rank > 0
            && let Some(o) = self.before(g, self.animals[i].rank)
            && o.mode == Mode::Foot
            && o.speed > 40.0
            && o.at.distance(at) < 120.0
        {
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            go(a, o.at, 0.8 * t.run);
            return;
        }
        let a = &mut self.animals[i];
        if a.aim.is_some() || now.tick < a.until {
            return;
        }
        a.count += 1;
        match self.rng.below(5) {
            0 | 1 => {
                // In spurts, never far from a tree.
                let near = (25.0, 170.0);
                let from = if at.distance(g.home) > 300.0 {
                    g.home
                } else {
                    at
                };
                let to = self.somewhere(Species::Squirrel, from, None, near, |_| true);
                let a = &mut self.animals[i];
                a.act = Act::Idle;
                if let Some(p) = to {
                    let pace = t.walk * self.rng.range(0.9, 1.8);
                    go(a, p, pace);
                }
            }
            2 => act(a, Act::Forage, now, self.rng.secs(1.0, 2.5)),
            3 => act(a, Act::Sit, now, self.rng.secs(1.5, 4.0)),
            _ => act(a, Act::Alert, now, self.rng.secs(0.8, 2.0)),
        }
    }

    /// Parrots and songbirds: from tree to tree, or down on the ground.
    fn bird(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (t, id, at) = (a.species.traits(), a.id, a.at);
        if a.mode == Mode::Air && a.aim.is_some() {
            return;
        }
        if a.mode == Mode::Air {
            let a = &mut self.animals[i];
            (a.mode, a.act) = (Mode::Foot, Act::Idle);
            // It sits where it's come down, which may be a treetop.
            a.spot = a.at;
            a.until = now.tick + self.rng.secs(0.5, 2.0);
            a.perched = self.map.at(at).is_some_and(|s| at.y > s.ground + 8.0);
            return;
        }
        let crow = a.species == Species::Crow;
        let up = |f: &Self, p: DVec3| {
            let over = |p: DVec3| f.map.at(p).is_some_and(|s| p.y > s.ground + 20.0);
            // (A post or a wall is ground of its own, with a drop beside it.)
            let round = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z];
            over(p) || (crow && round.iter().any(|d| over(p.with_y(p.y - 10.0) + 25.0 * d)))
        };
        let off = (g.goal - at).with_y(0.0).length();
        // (Whoever's come after the others sits where there was room.)
        let away = if a.after.distance_squared(g.goal) < 1.0 {
            off > 450.0
        } else {
            off > 130.0 || (g.goal.y - at.y).abs() > 30.0
        };
        if away && g.treat.is_none() {
            // Off after the others, each in its own moment.
            let wait = if g.alarm.is_some() { 6 } else { 45 };
            if self.animals[i].count == 0 {
                let a = &mut self.animals[i];
                a.count = 1;
                a.until = now.tick + (id as u64 * 7) % wait;
                a.act = Act::Alert;
                a.think_at = a.until.max(now.tick + 1);
                return;
            }
            if now.tick < self.animals[i].until {
                return;
            }
            let high = up(self, g.goal);
            let mut to = None;
            for _ in 0..8 {
                let p = g.goal + self.rng.way() * self.rng.range(8.0, 90.0);
                if let Some(s) = self.map.at(p) {
                    let y = if high { s.top } else { s.ground };
                    let room = !self.peeks.iter().any(|o| {
                        o.species == self.animals[i].species && o.at.distance(p.with_y(y)) < 11.0
                    });
                    if (y - g.goal.y).abs() < 28.0 && s.depth() <= 0.0 && room {
                        to = Some(p.with_y(y));
                        break;
                    }
                }
            }
            // One's a crowd on a lamp post: there's another near by.
            let taken = |p: DVec3| self.peeks.iter().any(|o| o.at.distance(p) < 11.0);
            if to.is_none() && self.animals[i].species == Species::Crow && taken(g.goal) {
                to = self.lookout(g.goal, (15.0, 420.0));
            }
            let to = to.unwrap_or(g.goal);
            let a = &mut self.animals[i];
            a.after = g.goal;
            (a.mode, a.act, a.count) = (Mode::Air, Act::Fly, 0);
            a.perched = false;
            a.way.clear();
            a.aim = Some(to);
            a.pace = if g.alarm.is_some() { t.run } else { t.walk };
            // Off with a jump.
            a.speed = 0.4 * a.pace;
            return;
        }
        self.animals[i].count = 0;
        let high = up(self, at);
        let a = &mut self.animals[i];
        // (Up in a tree the ground's no matter.)
        a.perched = high;
        if high {
            halt(a);
        }
        if now.tick < a.until || a.aim.is_some() {
            return;
        }
        if now.night() || g.mood == Mood::Sleep {
            act(a, Act::Sleep, now, self.rng.secs(5.0, 12.0));
        } else if g.mood == Mood::Shelter {
            let what = [Act::Huddle, Act::Huddle, Act::Shake][self.rng.below(3)];
            let long = if what == Act::Shake {
                (0.8, 1.2)
            } else {
                (4.0, 10.0)
            };
            act(a, what, now, self.rng.secs(long.0, long.1));
        } else if crow && self.rng.chance(if high { 0.25 } else { 0.06 }) {
            // Three caws.
            act(a, Act::Bark, now, 45);
        } else if high {
            let what = [Act::Idle, Act::Wash, Act::Alert, Act::Sit][self.rng.below(4)];
            a.course += self.rng.range(-0.8, 0.8);
            act(a, what, now, self.rng.secs(1.0, 4.0));
        } else if self.rng.chance(0.55) {
            // A hop or two.
            let far = if crow { (15.0, 55.0) } else { (8.0, 26.0) };
            let hop = self.rng.way() * self.rng.range(far.0, far.1);
            let to = if at.distance(g.goal) > 80.0 {
                at + (g.goal - at).normalize() * 20.0
            } else {
                at + hop
            };
            a.act = Act::Idle;
            go(a, to, if crow { 36.0 } else { 26.0 });
        } else {
            act(a, Act::Forage, now, self.rng.secs(0.6, 1.8));
        }
    }

    fn bee(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        if a.aim.is_some() || now.tick < a.until {
            return;
        }
        let (at, home) = (a.at, g.home);
        let hidden = a.act == Act::Hide;
        let bad = now.night() || self.wet(home);
        let lands = a.at.distance(home) < 6.0;
        if hidden && bad {
            let a = &mut self.animals[i];
            a.until = now.tick + self.rng.secs(4.0, 9.0);
            return;
        }
        if lands && !hidden {
            // In, to leave what it's brought.
            let a = &mut self.animals[i];
            act(a, Act::Hide, now, self.rng.secs(3.0, 7.0));
            a.count = 0;
            return;
        }
        let laden = a.count >= 4;
        let next = if laden || bad {
            None
        } else {
            let from = if hidden { home } else { at };
            self.flower(from, if hidden { 900.0 } else { 260.0 })
                .or_else(|| self.flower(home, 900.0))
        };
        let t = Species::Bee.traits();
        let a = &mut self.animals[i];
        if !hidden && at.distance(a.spot) < 8.0 && a.act != Act::Forage && a.count > 0 {
            act(a, Act::Forage, now, self.rng.secs(1.5, 4.0));
            return;
        }
        a.act = Act::Fly;
        a.count += 1;
        match next {
            Some(f) => {
                a.spot = f + DVec3::Y * 2.5;
                a.aim = Some(a.spot);
            }
            None => (a.aim, a.count) = (Some(home), 0),
        }
        a.pace = t.walk * self.rng.range(0.8, 1.2);
    }

    fn butterfly(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Butterfly.traits();
        let a = &self.animals[i];
        let at = a.at;
        let bad = now.night() || self.wet(at);
        let scared = now.tick < a.fright.1;
        if a.act == Act::Sit && !scared && (now.tick < a.until || bad) {
            return;
        }
        // Two that meet dance up and up round each other.
        let other = (g.members.iter())
            .filter_map(|m| self.peeks.get(*self.slots.get(m)?))
            .find(|p| p.id != a.id && p.at.distance(at) < 45.0 && p.speed > 5.0);
        if a.count >= 100 || (other.is_some() && !bad && a.act == Act::Fly && self.rng.chance(0.05))
        {
            let a = &mut self.animals[i];
            a.count = if a.count < 100 { 100 } else { a.count + 1 };
            if let Some(o) = other.filter(|_| a.count < 124) {
                let turn = now.tick as f64 * 0.16 + (a.id % 2) as f64 * std::f64::consts::PI;
                a.aim = Some(o.at + ahead(turn) * 13.0 + DVec3::Y * 9.0);
                a.pace = 1.5 * t.walk;
                return;
            }
            a.count = 0;
        }
        if self.animals[i].aim.is_some() && !scared {
            // Never straight.
            let a = &mut self.animals[i];
            a.yaw += self.rng.range(-0.9, 0.9);
            if at.distance(a.spot) > 30.0 {
                a.aim = Some(a.spot + self.rng.way() * 14.0 + DVec3::Y * self.rng.range(0.0, 22.0));
            } else {
                a.aim = Some(a.spot);
            }
            return;
        }
        if !scared && self.animals[i].act == Act::Fly && at.distance(self.animals[i].spot) < 6.0 {
            let a = &mut self.animals[i];
            act(a, Act::Sit, now, self.rng.secs(2.5, 8.0));
            a.aim = None;
            return;
        }
        let from = if at.distance(g.home) > 600.0 {
            g.home
        } else {
            at
        };
        let to = self.flower(from, 420.0);
        let a = &mut self.animals[i];
        a.act = Act::Fly;
        a.pace = if scared { t.run } else { t.walk };
        a.spot = match to {
            Some(f) => f + DVec3::Y,
            None => a.at + self.rng.way() * 60.0,
        };
        a.aim = Some(a.spot + DVec3::Y * 12.0);
    }

    /// Those on four legs.
    fn beast(&mut self, i: usize, g: &Group, now: Now) {
        use Species::*;
        let a = &self.animals[i];
        let (at, rank, species, young, id) = (a.at, a.rank, a.species, a.young, a.id);
        let t = species.traits();
        let lead = self.before(g, 1);
        if species == Rabbit && a.act == Act::Hide {
            // Out again once it's been quiet.
            let near = |w: &Watcher| w.feet.distance(at) < 0.8 * t.shy;
            let bad = g.alarm.is_some() || self.watchers.iter().any(near);
            let long = self.rng.secs(1.0, 4.0);
            let a = &mut self.animals[i];
            if now.tick >= a.until {
                let what = if bad { Act::Hide } else { Act::Alert };
                act(a, what, now, long);
            }
            return;
        }
        // Danger: off, together.
        if let Some((from, to, until)) = g.alarm {
            match species {
                // Not it. It's got its spines.
                Hedgehog => {
                    let a = &mut self.animals[i];
                    halt(a);
                    a.act = Act::Curl;
                    return;
                }
                Skunk if young => {
                    self.trail(i, g);
                    return;
                }
                Skunk => return self.skunk(i, from, now),
                Rabbit => return self.bolt(i, to, until, now),
                _ => {}
            }
            let near = from.distance(at);
            // Each its own place in the group, so they don't all run to one.
            let own = to + ahead(id as f64 * 2.4) * (12.0 + 14.0 * rank as f64).min(70.0);
            let to = if self.map.at(own).is_some_and(|s| medium(species).holds(&s)) {
                own
            } else {
                to
            };
            // Not right past whoever it is, though, where they've come in
            // among them.
            let (foe, there) = ((from - at).with_y(0.0), (to - at).with_y(0.0));
            let past = near < 300.0 && foe.normalize_or_zero().dot(there.normalize_or_zero()) > 0.3;
            let to = if past {
                let side = foe.normalize_or_zero().cross(DVec3::Y);
                let side = side * side.dot(there).signum();
                at + (side - foe.normalize_or_zero()) * 120.0
            } else {
                to
            };
            let a = &mut self.animals[i];
            // Big ones go, but don't run unless they must.
            let pace = match species {
                Bear if near > 160.0 => 1.7 * t.walk,
                // (Lions don't run from anyone.)
                Lion | Tiger if near > 220.0 => 1.7 * t.walk,
                Wolf | Coyote if near > 380.0 => 1.7 * t.walk,
                _ => t.run * if young { 0.92 } else { 1.0 },
            };
            if to.distance(at) > 30.0 && near < 1900.0 {
                a.act = if pace > 2.0 * t.walk {
                    Act::Flee
                } else {
                    Act::Idle
                };
                go(a, to, pace);
            } else {
                face(a, from);
                a.act = Act::Alert;
            }
            return;
        }
        if let Some((to, _)) = g.treat {
            let a = &mut self.animals[i];
            if at.distance(to) > 45.0 + 12.0 * rank as f64 {
                go(a, to, t.walk);
                a.act = Act::Idle;
            } else {
                face(a, to);
                a.act = Act::Forage;
            }
            return;
        }
        if matches!(self.animals[i].act, Act::Sleep | Act::Huddle) && !g.mood.lies() {
            // Up one after another, with a stretch, or shaken dry.
            if self.rng.chance(0.2) {
                let long = self.rng.secs(1.0, 1.6);
                let a = &mut self.animals[i];
                let what = if a.act == Act::Sleep {
                    Act::Bow
                } else {
                    Act::Shake
                };
                act(a, what, now, long);
            }
            return;
        }
        // What's begun is done.
        let a = &self.animals[i];
        let short = matches!(
            a.act,
            Act::Bow | Act::Shake | Act::Roll | Act::Swat | Act::Pounce
        );
        if short && now.tick < a.until {
            return;
        }
        let nearest = (self.watchers.iter())
            .map(|w| (w.feet, w.feet.distance(at), w.still))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if g.mood == Mood::Watch
            && let Some((from, d, _)) = nearest
        {
            let a = &mut self.animals[i];
            match species {
                Bear if young => {
                    // Behind its mother.
                    if let Some(m) = lead {
                        let to = m.at + (m.at - from).with_y(0.0).normalize_or(DVec3::X) * 40.0;
                        go(a, to, 1.5 * t.walk);
                        a.act = Act::Idle;
                    }
                }
                Bear => {
                    face(a, from);
                    // Up for a better look; then, if they're no further
                    // off, a warning.
                    a.act = if d > 1.35 * t.shy {
                        Act::Rear
                    } else {
                        Act::Warn
                    };
                }
                Rabbit => {
                    // Not a hair moves, but for the first of them, who
                    // thumps a foot for the others to hear.
                    face(a, from);
                    if now.tick >= a.until {
                        let thump = rank == 0 && a.act != Act::Stamp;
                        let what = if thump { Act::Stamp } else { Act::Alert };
                        act(a, what, now, if thump { 20 } else { 50 });
                    }
                }
                Wolf | Coyote | Lion | Tiger if rank < 2 && !young && d < 1.25 * t.shy => {
                    face(a, from);
                    a.act = Act::Warn;
                }
                Fox if g.members.len() == 1 && d > t.shy => {
                    face(a, from);
                    // Down, and a bark every couple of seconds.
                    a.act = match g.until.saturating_sub(now.tick) % 66 {
                        20..42 => Act::Bark,
                        _ => Act::Sit,
                    };
                }
                _ => {
                    face(a, from);
                    a.act = Act::Alert;
                }
            }
            return;
        }
        // Someone who's stood still a good while is worth a closer look.
        if let Some((there, d, still)) = nearest
            && t.trusts_after.is_some()
            && !young
            && rank == 0
            && !g.mood.lies()
            && still > 6.0
            && (d < 1300.0 || self.animals[i].count >= 200)
            && now.tick > self.animals[i].fright.1 + 150
        {
            let off = (at - there).with_y(0.0).normalize_or(DVec3::X);
            let a = &mut self.animals[i];
            if d > 270.0 {
                go(a, there + off * 215.0, 0.8 * t.walk);
                a.act = Act::Idle;
            } else {
                face(a, there);
                a.act = Act::Sit;
            }
            return;
        }
        match g.mood {
            Mood::Travel => {
                if rank == 0 {
                    let far = (g.goal - at).with_y(0.0).length();
                    let a = &mut self.animals[i];
                    if far > 16.0 {
                        // Wait for stragglers.
                        let last = g.members.last().and_then(|m| self.slots.get(m));
                        let late = (last.and_then(|&k| self.peeks.get(k)))
                            .is_some_and(|p| p.at.distance(at) > 330.0);
                        go(a, g.goal, if late { 0.45 } else { 1.0 } * t.walk);
                        a.act = Act::Idle;
                    } else {
                        halt(a);
                        self.arrived(i, now);
                    }
                    return;
                }
                if species == Deer && !young {
                    // A herd goes loosely, all roughly the same way.
                    let own = g.goal + ahead(id as f64 * 2.4) * (30.0 + 16.0 * rank as f64);
                    let a = &mut self.animals[i];
                    a.act = Act::Idle;
                    if (own - at).with_y(0.0).length() > 18.0 {
                        go(a, own, t.walk * (0.85 + 0.05 * (id % 6) as f64));
                    } else {
                        halt(a);
                        a.act = Act::Forage;
                    }
                    return;
                }
                let far = self.trail(i, g);
                if self.animals[i].aim.is_none() && far.is_some() {
                    self.arrived(i, now);
                }
            }
            Mood::Howl => {
                let a = &mut self.animals[i];
                halt(a);
                // The leader first, then one after another.
                let start = g.until.saturating_sub(200) + rank as u64 * 24;
                a.act = if now.tick >= start && now.tick < start + 130 {
                    Act::Howl
                } else {
                    Act::Sit
                };
            }
            Mood::Rest | Mood::Sleep | Mood::Shelter => self.lie_down(i, g, now),
            Mood::Drink => self.drink(i, g, now),
            Mood::Hunt => self.hunt(i, g, now),
            // (A hind, or a bear, has better things to do.)
            Mood::Play if young || !matches!(species, Deer | Bear) => self.play(i, g, now),
            Mood::Play | Mood::Feed | Mood::Watch | Mood::Charge => self.feed(i, g, now),
        }
    }

    /// What each does when they've got to where they were going.
    fn arrived(&mut self, i: usize, now: Now) {
        let a = &mut self.animals[i];
        if now.tick >= a.until {
            let what = if self.rng.chance(0.5) {
                Act::Alert
            } else {
                Act::Forage
            };
            act(a, what, now, self.rng.secs(1.0, 3.0));
        }
    }

    /// Pottering about for food, each its own way.
    fn feed(&mut self, i: usize, g: &Group, now: Now) {
        use Species::*;
        let a = &self.animals[i];
        let (at, rank, species, young) = (a.at, a.rank, a.species, a.young);
        let t = species.traits();
        // Cubs and kits play whenever they can, and are hungry in between.
        if young && species != Deer && (now.tick / 500 + a.group as u64).is_multiple_of(2) {
            let first = self.peeks.iter().find(|p| p.group == a.group && !p.young);
            if first.is_some_and(|p| p.at.distance(at) > 150.0) {
                self.trail(i, g);
            } else {
                self.play(i, g, now);
            }
            return;
        }
        let a = &self.animals[i];
        if a.act == Act::Pounce && now.tick >= a.until {
            // Got it? Hard to say.
            let a = &mut self.animals[i];
            halt(a);
            act(a, Act::Forage, now, self.rng.secs(1.5, 3.0));
            return;
        }
        if now.tick < a.until || (a.aim.is_some() && a.act != Act::Pounce) {
            // The one whose turn it is keeps its head up.
            return;
        }
        if species == Deer {
            let turn = (now.tick / 180) as usize % g.members.len().max(1);
            if turn == rank as usize && !young {
                let a = &mut self.animals[i];
                halt(a);
                a.course += self.rng.range(-0.9, 0.9);
                act(a, Act::Alert, now, 60);
                return;
            }
            if young && self.rng.chance(0.3) {
                act(&mut self.animals[i], Act::Sit, now, self.rng.secs(4.0, 9.0));
                return;
            }
        }
        if species == Fox && !young {
            let a = &mut self.animals[i];
            match a.count {
                // Listens, jumps, digs.
                1 => {
                    act(a, Act::Alert, now, self.rng.secs(1.0, 2.0));
                    a.count = 2;
                    return;
                }
                2 => {
                    let on = at + ahead(a.yaw) * 45.0;
                    if self
                        .map
                        .at(on)
                        .is_some_and(|s| (s.ground - at.y).abs() < 8.0)
                    {
                        a.aim = Some(on);
                        a.pace = 95.0;
                        act(a, Act::Pounce, now, 17);
                    }
                    a.count = 0;
                    return;
                }
                _ => a.count = self.rng.chance(0.45) as u8,
            }
        }
        if self.rng.chance(if species == Deer { 0.35 } else { 0.5 }) {
            let r = if species == Deer { 130.0 } else { 90.0 };
            let from = if at.distance(g.goal) > 2.0 * r {
                g.goal
            } else {
                at
            };
            let to = self.somewhere(species, from, None, (20.0, r), |_| true);
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            if let Some(p) = to {
                go(a, p, 0.7 * t.walk);
            }
            return;
        }
        let a = &mut self.animals[i];
        halt(a);
        let what = match species {
            Cat => [Act::Sit, Act::Wash, Act::Alert, Act::Forage][self.rng.below(4)],
            // (They don't graze.)
            s if s.big_cat() => {
                [Act::Sit, Act::Wash, Act::Alert, Act::Alert, Act::Forage][self.rng.below(5)]
            }
            Raccoon => [Act::Forage, Act::Forage, Act::Sit][self.rng.below(3)],
            Rabbit => {
                [Act::Forage, Act::Forage, Act::Forage, Act::Wash, Act::Alert][self.rng.below(5)]
            }
            _ => Act::Forage,
        };
        act(a, what, now, self.rng.secs(2.0, 6.0));
    }

    /// Somebody's: by their side, or where it was told to stay.
    fn pet(&mut self, i: usize, now: Now) {
        // (Down from wherever it sat when it was wild.)
        self.animals[i].perched = false;
        let a = &self.animals[i];
        let (at, id, species) = (a.at, a.id, a.species);
        let t = species.traits();
        let flies = species == Species::Parrot;
        if a.act == Act::Eat && now.tick < a.until {
            return;
        }
        let Some(p) = a.pet.clone() else { return };
        // Whatever it's been told, not next to a skunk.
        let skunk = (self.peeks.iter())
            .find(|o| o.species == Species::Skunk && !o.pet && o.at.distance(at) < 170.0);
        if let Some(from) = skunk.map(|o| o.at).filter(|_| !flies) {
            let away = (at - from).with_y(0.0).normalize_or(DVec3::X);
            let a = &mut self.animals[i];
            a.act = Act::Flee;
            go(a, at + away * 120.0, 0.7 * t.run);
            return;
        }
        let owner = (self.watchers.iter().find(|w| w.player == p.owner)).cloned();
        if a.mode == Mode::Air && a.aim.is_none() {
            let a = &mut self.animals[i];
            (a.mode, a.act) = (Mode::Foot, Act::Idle);
        }
        if let Some(w) = owner.filter(|_| !p.stay) {
            // By turns round them, not all in one place.
            let own = w.feet + ahead(w.yaw + 2.2 + 0.7 * (id % 4) as f64) * 75.0;
            let far = (w.feet - at).with_y(0.0).length();
            let high = (w.feet.y - at.y).abs() > 45.0;
            let on_way = self.animals[i].aim.is_some();
            if far > if on_way { 95.0 } else { 170.0 } || (flies && high && far > 60.0) {
                let ground = self.map.at(own).filter(|s| s.depth() <= 0.0);
                let a = &mut self.animals[i];
                if flies {
                    // To them, wherever that is; down once they stop.
                    let y = match ground {
                        Some(s) if (s.ground - w.feet.y).abs() < 60.0 => s.ground,
                        _ => w.feet.y + 60.0,
                    };
                    (a.mode, a.act) = (Mode::Air, Act::Fly);
                    a.way.clear();
                    a.aim = Some(own.with_y(y));
                    a.pace = (1.1 * w.speed).clamp(t.walk, 700.0);
                } else if high && far < 95.0 {
                    face(a, w.feet);
                    a.act = Act::Sit;
                } else {
                    a.act = Act::Idle;
                    let pace = (0.9 * far).max(1.05 * w.speed).clamp(t.walk, 1.25 * t.run);
                    go(a, if ground.is_some() { own } else { w.feet }, pace);
                }
                return;
            }
            if w.speed > 40.0 {
                return;
            }
        }
        let a = &mut self.animals[i];
        if a.mode == Mode::Air {
            return;
        }
        if a.aim.is_some() {
            halt(a);
        }
        if now.tick < a.until {
            return;
        }
        let what = if now.night() {
            Act::Sleep
        } else {
            [Act::Sit, Act::Sit, Act::Wash, Act::Alert, Act::Sleep][self.rng.below(5)]
        };
        a.course += self.rng.range(-0.6, 0.6);
        act(a, what, now, self.rng.secs(4.0, 12.0));
    }
}
