//! What animals make up their minds to do.
//!
//! First come the groups (`groups_think`), each once a second or less: where
//! to go next, whether to feed or rest, and what to do about somebody
//! coming too near. Then the animals (`think`), a few of them a tick: each
//! does its part in that, the way its kind does. A thought sets what an
//! animal does (`Act`), where it's going and how fast; between thoughts it
//! just gets on with it (`Animal::advance`).

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::way::{ahead, towards, wrapped};
use super::{Animal, Fauna, Group, Mode, Mood, Now, Peek, Rng, TOTAL, Watcher, medium};

/// How long (ticks) after being paired a duck has a brood, and how long
/// until that's grown.
const BROOD_AFTER: u64 = 90 * 30;
const GROWN_AFTER: u64 = 12 * 60 * 30;

impl Mood {
    fn calm(self) -> bool {
        self != Mood::Watch
    }
}

/// How near (as a share of how near they'd be let walking) a player may
/// come, by how they go about it: someone rushing up is further than they
/// look, someone standing still hardly there.
fn manner(w: &Watcher) -> f64 {
    match () {
        _ if w.speed > 220.0 => 1.35,
        _ if w.still > 4.0 => 0.25,
        _ if w.still > 1.0 => 0.5,
        _ if w.speed < 70.0 => 0.65,
        _ => 1.0,
    }
}

/// How far off a fox by itself barks at someone.
const BARKS: f64 = 2200.0;

/// Who hunts whom (nobody's ever caught).
fn hunts(hunter: Species, prey: Species) -> f64 {
    use Species::*;
    match (hunter, prey) {
        (Wolf, Deer) => 900.0,
        (Bear, Deer) => 420.0,
        (Fox | Cat, Songbird | Squirrel | Duck) => 150.0,
        (Bear, Fish) => 90.0,
        _ => 0.0,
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
        (Species::Raccoon, _) => 17.0,
        (Species::Bear, _) => 38.0,
        (Species::Wolf, _) => 38.0,
        _ => 26.0,
    }
}

/// Set off for `to`, at `pace`.
fn go(a: &mut Animal, to: DVec3, pace: f64) {
    if a.aim.is_none_or(|was| was.distance_squared(to) > 400.0) {
        a.way.clear();
    }
    a.aim = Some(to);
    a.pace = pace;
}

fn halt(a: &mut Animal) {
    a.aim = None;
    a.way.clear();
}

/// Stop, and turn to `to`.
fn face(a: &mut Animal, to: DVec3) {
    halt(a);
    a.course = towards(to - a.at);
}

/// Do `act` for `ticks`.
fn act(a: &mut Animal, what: Act, now: Now, ticks: u64) {
    a.act = what;
    a.until = now.tick + ticks;
}

impl Fauna {
    /// Somewhere about `far` units from `from`, roughly along `dir` if
    /// that's given, where `species` can be.
    fn somewhere(
        &mut self,
        species: Species,
        from: DVec3,
        dir: Option<DVec3>,
        far: (f64, f64),
        suits: impl Fn(&super::Spot) -> bool,
    ) -> Option<DVec3> {
        let m = medium(species);
        (0..9).find_map(|k| {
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
            (!steep || species == Species::Duck).then(|| p.with_y(super::surface(species, &s)))
        })
    }

    /// A place on top of a tree about `far` from `from`.
    fn perch(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let all: Vec<DVec3> = (self.map.near(from, 3))
            .flat_map(|t| t.perches.iter().map(|p| p.as_dvec3()))
            .filter(|p| (far.0..far.1).contains(&(*p - from).with_y(0.0).length()))
            .collect();
        (!all.is_empty()).then(|| all[self.rng.below(all.len())])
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
    fn bank(&mut self, p: DVec3, far: f64) -> Option<(DVec3, DVec3)> {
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
        self.beware(g, at, now);
        if g.alarm.is_some_and(|a| a.2 <= now.tick) {
            g.alarm = None;
            g.home = at;
            (g.goal, g.until) = (at, now.tick);
        }
        if g.treat.is_some_and(|t| t.1 <= now.tick) {
            g.treat = None;
        }
        if g.alarm.is_some() || now.tick < g.until {
            return;
        }
        let (night, wet) = (now.night(), self.wet(at));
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
            Parrot | Songbird => {
                let big = g.species == Parrot;
                if night || wet {
                    if g.mood != Mood::Rest
                        && let Some(p) = self.perch(at, (0.0, 1500.0))
                    {
                        (g.goal, g.mood) = (p, Mood::Rest);
                    }
                    g.until = secs(&mut self.rng, 15.0, 30.0);
                } else if !big && g.mood != Mood::Feed {
                    // Down from the trees to look for seeds.
                    let open = |s: &super::Spot| s.top - s.ground < 5.0;
                    let down = self.map.at(at).map_or(at, |s| at.with_y(s.ground));
                    if let Some(p) = self.somewhere(Songbird, down, None, (100.0, 700.0), open) {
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
            Butterfly | Squirrel | Crab => {
                g.mood = if asleep { Mood::Rest } else { Mood::Feed };
                g.until = secs(&mut self.rng, 10.0, 20.0);
            }
            _ => {
                if g.species == Wolf && night && self.rng.chance(0.3) && g.mood != Mood::Howl {
                    (g.mood, g.goal) = (Mood::Howl, at);
                    g.until = secs(&mut self.rng, 7.0, 10.0);
                    return;
                }
                if asleep {
                    if g.mood != Mood::Rest {
                        g.goal = at;
                    }
                    g.mood = Mood::Rest;
                    g.until = secs(&mut self.rng, 25.0, 60.0);
                    return;
                }
                if g.species == Raccoon
                    && self.rng.chance(0.4)
                    && let Some((dry, _)) = self.bank(at, 700.0)
                {
                    // To the water, to wash what they've found.
                    (g.goal, g.mood) = (dry, Mood::Travel);
                    g.until = secs(&mut self.rng, 16.0, 24.0);
                    return;
                }
                let (travel, far, stay) = match g.species {
                    Wolf => (0.65, (500.0, 1200.0), (14.0, 30.0)),
                    Bear => (0.45, (200.0, 700.0), (12.0, 26.0)),
                    Deer => (0.35, (180.0, 520.0), (18.0, 36.0)),
                    Cat => (0.5, (150.0, 600.0), (10.0, 22.0)),
                    _ => (0.5, (150.0, 600.0), (10.0, 24.0)),
                };
                let from = if at.distance(g.home) > 1700.0 {
                    g.home
                } else {
                    at
                };
                if g.mood != Mood::Travel && self.rng.chance(travel) {
                    let open = |s: &super::Spot| s.water.is_none();
                    if let Some(p) = self.somewhere(g.species, from, None, far, open) {
                        (g.goal, g.mood) = (p, Mood::Travel);
                        let pace = g.species.traits().walk;
                        let long = 1.5 * p.distance(at) / pace;
                        g.until = secs(&mut self.rng, long, long + 3.0);
                        return;
                    }
                }
                g.goal = at;
                g.mood = if g.species != Deer && self.rng.chance(0.25) {
                    Mood::Rest
                } else {
                    Mood::Feed
                };
                g.until = secs(&mut self.rng, stay.0, stay.1);
            }
        }
    }

    /// Whether somebody's too near for the group's liking, and what they do
    /// about it: look, or go. They all do as one.
    fn beware(&mut self, g: &mut Group, at: DVec3, now: Now) {
        use Species::*;
        if g.alarm.is_some_and(|a| a.2 > now.tick + 30) || g.treat.is_some() {
            return;
        }
        let t = g.species.traits();
        let shy = t.shy
            * if g.members.len() > 1 && g.species == Bear {
                1.35
            } else {
                1.0
            };
        // One by itself isn't so quick to look away.
        let lone = g.species == Fox && g.members.len() == 1;
        let (mut threat, mut watched): (Option<(DVec3, f64)>, Option<f64>) = (None, None);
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
                if d < shy * manner(w) * known * eaten {
                    if threat.is_none_or(|t| d < t.1) {
                        threat = Some((w.feet, d));
                    }
                } else if d < if lone { BARKS } else { 1.7 * shy } * known {
                    watched = Some(watched.map_or(d, |v: f64| v.min(d)));
                }
            }
            for p in &self.peeks {
                let far = hunts(p.species, g.species);
                if far > 0.0 && !p.pet && p.at.distance_squared(a.at) < far * far {
                    let d = p.at.distance(a.at);
                    if threat.is_none_or(|t| d < t.1) {
                        threat = Some((p.at, d));
                    }
                }
            }
        }
        let Some((from, d)) = threat else {
            // Big ones stop and look at who's there.
            let looks = matches!(g.species, Wolf | Bear | Deer | Fox | Raccoon);
            if watched.is_some() && looks {
                if g.mood.calm() && now.tick >= g.since {
                    (g.mood, g.until) = (Mood::Watch, now.tick + self.rng.secs(3.0, 5.0));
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
        let away = (at - from).with_y(0.0).normalize_or(DVec3::X);
        let (near, far) = match g.species {
            Deer | Wolf => (900.0, 1500.0),
            Bear | Fox | Cat | Raccoon => (500.0, 900.0),
            Parrot => (600.0, 1500.0),
            Songbird => (200.0, 900.0),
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
        let _ = d;
        let to = to.unwrap_or(at + away * 0.5 * near);
        let long = self.rng.secs(4.0, 7.0);
        g.alarm = Some((from, to, now.tick + long));
        g.goal = to;
        // Now, not when they next get round to it.
        for m in &g.members {
            if let Some(&i) = self.slots.get(m) {
                let a = &mut self.animals[i];
                a.fright = (from, now.tick + long);
                a.think_at = a.think_at.min(now.tick + self.rng.below(4) as u64);
                a.until = 0;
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
            } else if let Some(g) = self.groups.remove(&a.group) {
                self.think_one(i, &g, now);
                self.make_room(i, &g);
                let id = self.animals[i].group;
                self.groups.insert(id, g);
            }
            // Got nowhere for a while: look for a way, or give it up.
            let a = &mut self.animals[i];
            if a.stuck > 36
                && let Some(aim) = a.aim
                && a.mode == Mode::Foot
                && a.way.is_empty()
            {
                let (id, at, m) = (a.id, a.at, medium(a.species));
                a.stuck = 0;
                if (a.pet.is_none() && a.rank > 0) || at.distance(aim) > 1600.0 {
                    a.aim = None;
                } else if !self.finder.ask(id, m, at, aim) {
                    self.animals[i].stuck = 20;
                }
            }
        }
    }

    /// Not standing in each other: the later in rank steps aside.
    fn make_room(&mut self, i: usize, g: &Group) {
        let a = &self.animals[i];
        if a.mode != Mode::Foot || matches!(a.act, Act::Hide | Act::Pounce | Act::Eat) {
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
            Parrot | Songbird => self.bird(i, g, now),
            Bee => self.bee(i, g, now),
            Butterfly => self.butterfly(i, g, now),
            Hive => {}
            Bear | Wolf | Fox | Raccoon | Cat | Deer => self.beast(i, g, now),
        }
    }

    /// Follow the one before in line, as fast as it takes.
    fn trail(&mut self, i: usize, g: &Group) -> Option<f64> {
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
            .map(|w| (w.feet, w.feet.distance(self.animals[i].at) / manner(w)))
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
            } else if g.mood == Mood::Rest {
                let up = foot + (bare - 9.0).clamp(14.0, 90.0);
                a.aim = Some(DVec3::new(a.trunk.1, up, 0.0));
                (a.pace, a.act) = (t.walk, Act::Climb);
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
        let resting = g.mood == Mood::Rest;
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
            return;
        }
        let up = |f: &Self, p: DVec3| f.map.at(p).is_some_and(|s| p.y > s.ground + 20.0);
        let away = (g.goal - at).with_y(0.0).length() > 130.0 || (g.goal.y - at.y).abs() > 30.0;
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
            let mut to = g.goal;
            for _ in 0..8 {
                let p = g.goal + self.rng.way() * self.rng.range(8.0, 90.0);
                if let Some(s) = self.map.at(p) {
                    let y = if high { s.top } else { s.ground };
                    let room = !self.peeks.iter().any(|o| {
                        o.species == self.animals[i].species && o.at.distance(p.with_y(y)) < 11.0
                    });
                    if (y - g.goal.y).abs() < 28.0 && s.depth() <= 0.0 && room {
                        to = p.with_y(y);
                        break;
                    }
                }
            }
            let a = &mut self.animals[i];
            (a.mode, a.act, a.count) = (Mode::Air, Act::Fly, 0);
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
        if high {
            halt(a);
            a.at = a.spot;
        }
        if now.tick < a.until || a.aim.is_some() {
            return;
        }
        if now.night() || (g.mood == Mood::Rest && self.rng.chance(0.7)) {
            act(a, Act::Sleep, now, self.rng.secs(5.0, 12.0));
        } else if high {
            let what = [Act::Idle, Act::Wash, Act::Alert, Act::Sit][self.rng.below(4)];
            a.course += self.rng.range(-0.8, 0.8);
            act(a, what, now, self.rng.secs(1.0, 4.0));
        } else if self.rng.chance(0.55) {
            // A hop or two.
            let hop = self.rng.way() * self.rng.range(8.0, 26.0);
            let to = if at.distance(g.goal) > 80.0 {
                at + (g.goal - at).normalize() * 20.0
            } else {
                at + hop
            };
            a.act = Act::Idle;
            go(a, to, 26.0);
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
        // Danger: off, together.
        if let Some((from, to, _)) = g.alarm {
            let near = from.distance(at);
            // Each its own place in the group, so they don't all run to one.
            let own = to + ahead(id as f64 * 2.4) * (12.0 + 14.0 * rank as f64).min(70.0);
            let to = if self.map.at(own).is_some_and(|s| medium(species).holds(&s)) {
                own
            } else {
                to
            };
            let a = &mut self.animals[i];
            // Big ones go, but don't run unless they must.
            let pace = match species {
                Bear if near > 160.0 => 1.7 * t.walk,
                Wolf if near > 380.0 => 1.7 * t.walk,
                _ => t.run * if young { 0.92 } else { 1.0 },
            };
            if to.distance(at) > 30.0 && near < 1900.0 {
                a.act = Act::Idle;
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
                Wolf if rank < 2 && d < 1.25 * t.shy => {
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
            Mood::Rest => {
                // Down close to each other.
                let own = g.goal + ahead(id as f64 * 2.4) * (t.long * 1.1 + 5.0 * rank as f64);
                let own = if rank == 0 { g.goal } else { own };
                let a = &mut self.animals[i];
                if (own - at).with_y(0.0).length() > 14.0 + 0.3 * t.long && a.stuck < 20 {
                    a.act = Act::Idle;
                    go(a, own, 0.8 * t.walk);
                } else if now.tick >= a.until {
                    halt(a);
                    let deep = species.nocturnal() != now.night();
                    let what = match species {
                        _ if deep => Act::Sleep,
                        Cat => [Act::Sit, Act::Wash, Act::Sleep][self.rng.below(3)],
                        _ => [Act::Sit, Act::Sleep, Act::Sit][self.rng.below(3)],
                    };
                    act(a, what, now, self.rng.secs(6.0, 15.0));
                }
            }
            Mood::Feed | Mood::Watch => self.feed(i, g, now),
        }
    }

    /// What each does when they've got to where they were going.
    fn arrived(&mut self, i: usize, now: Now) {
        let at = self.animals[i].at;
        if self.animals[i].species == Species::Raccoon {
            let by = (0..8).find_map(|k| {
                let p = at + ahead(k as f64 * 0.785) * 22.0;
                self.map.at(p).filter(|s| s.water.is_some()).map(|_| p)
            });
            if let Some(water) = by {
                let a = &mut self.animals[i];
                face(a, water);
                a.act = Act::Wash;
                return;
            }
        }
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
        let (at, rank, species, young, id) = (a.at, a.rank, a.species, a.young, a.id);
        let t = species.traits();
        // Cubs and kits play: one after another, over and over.
        if young && species != Deer {
            let first = self.peeks.iter().find(|p| p.group == a.group && !p.young);
            let far = first.map_or(0.0, |p| p.at.distance(at));
            if far > 150.0 {
                self.trail(i, g);
                return;
            }
            if now.tick < self.animals[i].until {
                return;
            }
            let other = (g.members.iter())
                .filter_map(|m| self.peeks.get(*self.slots.get(m)?).copied())
                .filter(|p| p.young && p.id != id)
                .min_by_key(|p| p.at.distance(at) as i64);
            let a = &mut self.animals[i];
            match other {
                Some(o) if o.at.distance(at) > 24.0 => {
                    a.act = Act::Idle;
                    go(a, o.at, 0.5 * t.run);
                }
                Some(o) if self.rng.chance(0.4) => {
                    face(a, o.at);
                    act(a, Act::Pounce, now, 20);
                }
                _ => {
                    let from = first.map_or(at, |p| p.at);
                    a.act = Act::Idle;
                    let to = from + self.rng.way() * self.rng.range(30.0, 100.0);
                    go(a, to, 0.6 * t.run);
                    a.until = now.tick + 25;
                }
            }
            return;
        }
        // A cat's idea of food: slowly up to it, then a jump.
        if species == Cat && now.tick >= a.until {
            let prey = (self.peeks.iter())
                .filter(|p| matches!(p.species, Songbird | Butterfly | Squirrel))
                .filter(|p| p.at.distance(at) < 420.0 && (p.at.y - at.y).abs() < 30.0)
                .min_by_key(|p| p.at.distance(at) as i64)
                .copied();
            if let Some(p) = prey {
                let a = &mut self.animals[i];
                if p.at.distance(at) < 60.0 {
                    a.fright = (at, 0);
                    face(a, p.at);
                    a.aim = Some(at + (p.at - at).with_y(0.0).normalize_or_zero() * 45.0);
                    a.pace = t.run;
                    act(a, Act::Pounce, now, 18);
                } else {
                    a.act = Act::Warn; // Low to the ground.
                    go(a, p.at, 0.5 * t.walk);
                }
                return;
            }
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
            Raccoon => [Act::Forage, Act::Forage, Act::Sit][self.rng.below(3)],
            _ => Act::Forage,
        };
        act(a, what, now, self.rng.secs(2.0, 6.0));
    }

    /// Somebody's: by their side, or where it was told to stay.
    fn pet(&mut self, i: usize, now: Now) {
        let a = &self.animals[i];
        let (at, id, species) = (a.at, a.id, a.species);
        let t = species.traits();
        let flies = species == Species::Parrot;
        if a.act == Act::Eat && now.tick < a.until {
            return;
        }
        let Some(p) = a.pet.clone() else { return };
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
