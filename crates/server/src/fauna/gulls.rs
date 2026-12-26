//! Seagulls: they live by the sea, about its beaches and harbours.
//!
//! A flock is at one of five things (`Mood`): standing about on the beach
//! (`Rest`) or up on posts, jetties and roofs (`Travel`, for the way
//! there), looking for food along the water (`Feed`), sitting on it
//! (`Drink`), or wheeling over it on the wind (`Play`), whence now and then
//! one dives. Each finds its own place near where the flock's going
//! (`gull_place`), and flies there if it's any distance.

use brickstead_common::fauna::Act;
use brickstead_worldgen::weather::WIND;
use glam::DVec3;

use super::mind::{act, face, go, halt};
use super::way::{ahead, towards};
use super::{Animal, Fauna, Group, Mode, Mood, Now, Spot};

/// They stay within this (units) of where they live.
const RANGE: f64 = 1500.0;
/// And see somebody from this far, who may have something for them.
const SCRAPS: f64 = 3500.0;
/// How fast one walks; `Traits::walk` is how fast it flies.
const WALK: f64 = 26.0;
/// How far one sees another with something to eat.
const ENVY: f64 = 190.0;
/// How long (ticks) they go after someone who's fed one.
pub(super) const BEGS: u64 = 45 * 30;

/// Water to swim on, with nothing built over it.
fn open_water(s: &Spot) -> bool {
    s.depth() > 7.0 && s.top <= s.footing(true) + 2.0
}

/// Land with nothing on it.
fn bare(s: &Spot) -> bool {
    s.water.is_none() && s.top - s.ground < 5.0
}

/// The way to face for the wind not to ruffle one's feathers.
fn upwind() -> f64 {
    towards(-DVec3::new(WIND.0, 0.0, WIND.1))
}

/// Up into the air.
fn take_off(a: &mut Animal, what: Act) {
    (a.mode, a.act, a.perched) = (Mode::Air, what, false);
    a.way.clear();
    a.speed = a.speed.max(50.0);
}

impl Fauna {
    /// The water within `far` of `p`, if there is any: how high it is.
    pub(super) fn water_by(&self, p: DVec3, far: f64) -> Option<f64> {
        (0..16).find_map(|k| {
            let d = ahead(k as f64 * std::f64::consts::FRAC_PI_4);
            let r = if k < 8 { 0.5 * far } else { far };
            let s = self.map.at(p + d * r)?;
            s.water.filter(|_| s.depth() > 7.0)
        })
    }

    /// Somewhere `far` from `from` that `suits`, as they'd stand or swim.
    fn gulls_find(
        &mut self,
        from: DVec3,
        far: (f64, f64),
        suits: impl Fn(&Self, DVec3, &Spot) -> bool,
    ) -> Option<DVec3> {
        (0..14).find_map(|_| {
            let p = from + self.rng.way() * self.rng.range(far.0, far.1);
            let s = self.map.at(p)?;
            let p = p.with_y(s.footing(true));
            let level = (p.y - from.y).abs() < 60.0 + 0.4 * far.1;
            (level && suits(self, p, &s)).then_some(p)
        })
    }

    /// The open shore: low down by the water, or on a quay.
    fn beach(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let low = |f: &Self, p: DVec3, s: &Spot, up: f64| {
            bare(s) && f.water_by(p, 170.0).is_some_and(|w| p.y < w + up)
        };
        self.gulls_find(from, far, |f, p, s| low(f, p, s, 30.0))
            .or_else(|| self.gulls_find(from, far, |f, p, s| low(f, p, s, 200.0)))
    }

    pub(super) fn sea(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        self.gulls_find(from, far, |_, _, s| open_water(s))
    }

    /// A post, a jetty or a roof, near the water if there's one.
    fn ledge(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let near = |p: &DVec3| {
            (far.0..far.1).contains(&(*p - from).with_y(0.0).length())
                && (p.y - from.y).abs() < 700.0
        };
        let all: Vec<DVec3> = (self.map.near(from, 2))
            .flat_map(|t| t.lookouts.iter().map(|p| p.as_dvec3()))
            .filter(near)
            .collect();
        if all.is_empty() {
            return None;
        }
        // (Jetties and their bollards sooner than roofs.)
        [70.0, 240.0].into_iter().find_map(|far| {
            (0..8).find_map(|_| {
                let p = all[self.rng.below(all.len())];
                self.water_by(p, far).map(|_| p)
            })
        })
    }

    /// Where flock `g`, led by one at `at`, is off to next, and what for.
    pub(super) fn plan_gulls(
        &mut self,
        g: &mut Group,
        at: DVec3,
        pressing: Option<Mood>,
        now: Now,
    ) {
        // (The lead may be up in the air.)
        let from = if at.distance(g.home) > RANGE {
            g.home
        } else {
            self.map.at(at).map_or(at, |s| at.with_y(s.footing(true)))
        };
        // Where there's people there's scraps: they like to be near somebody
        // who's keeping still by the water, and stay about there.
        let quiet = (self.watchers.iter())
            .filter(|w| w.still > 2.0 && w.feet.distance(at) < SCRAPS)
            .find_map(|w| {
                let p = w.feet.with_y(self.map.at(w.feet)?.footing(true));
                self.water_by(p, 400.0).map(|_| p)
            });
        let near = quiet.filter(|_| pressing.is_none() && self.rng.chance(0.5));
        g.home = near.unwrap_or(g.home);
        let from = near.unwrap_or(from);
        // (And not all over the place, then.)
        let far = if near.is_some() { 0.5 } else { 1.0 };
        let mood = match pressing {
            Some(m) if g.mood == m => {
                g.until = now.tick + self.rng.secs(15.0, 30.0);
                return;
            }
            Some(m) => m,
            // (Mostly gulls just stand there, down on the beach or up.)
            None if !matches!(g.mood, Mood::Rest | Mood::Travel) && self.rng.chance(0.45) => {
                [Mood::Rest, Mood::Travel][self.rng.below(2)]
            }
            None => g.needs.next(g.mood, true),
        };
        let (to, long) = match mood {
            Mood::Feed => (self.beach(from, (110.0, 700.0 * far)), (22.0, 45.0)),
            Mood::Drink => (self.sea(from, (110.0, 600.0 * far)), (20.0, 45.0)),
            Mood::Play => {
                let over = self.sea(from, (0.0, 700.0 * far));
                let up = self.rng.range(110.0, 210.0);
                (over.map(|p| p + DVec3::Y * up), (25.0, 50.0))
            }
            Mood::Rest => (self.beach(from, (110.0, 800.0 * far)), (25.0, 50.0)),
            // Up somewhere, as well as for the night.
            _ => (self.ledge(from, (90.0, 1200.0 * far)), (25.0, 50.0)),
        };
        let to = to.map(|p| (p, mood)).or_else(|| {
            // There's no such place here: there'll be another.
            let sleeps = mood == Mood::Sleep;
            let as_it_is = |m: Mood| if sleeps { mood } else { m };
            (self
                .beach(from, (0.0, 900.0))
                .map(|p| (p, as_it_is(Mood::Rest))))
            .or_else(|| (self.sea(from, (0.0, 900.0))).map(|p| (p, as_it_is(Mood::Drink))))
        });
        (g.goal, g.mood) = to.unwrap_or((g.home, mood));
        g.until = now.tick + self.rng.secs(long.0, long.1);
    }

    /// A place of its own for `i` near `goal`, out of the others' way.
    fn gull_place(&mut self, i: usize, g: &Group, goal: DVec3) -> DVec3 {
        let me = self.animals[i].id;
        let others: Vec<DVec3> = (g.members.iter())
            .filter(|m| **m != me)
            .filter_map(|m| self.slots.get(m).map(|&k| &self.animals[k]))
            .map(|a| a.aim.unwrap_or(a.at))
            .collect();
        let free = |p: DVec3| others.iter().all(|o| o.distance_squared(p) > 15.0 * 15.0);
        let s = self.map.at(goal);
        if s.is_some_and(|s| goal.y > s.footing(true) + 20.0) || self.on_post(goal) {
            let all: Vec<DVec3> = (self.map.near(goal, 1))
                .flat_map(|t| t.lookouts.iter().map(|p| p.as_dvec3()))
                .filter(|p| p.distance(goal) < 330.0 && free(*p))
                .collect();
            if !all.is_empty() {
                return all[self.rng.below(all.len())];
            }
            if free(goal) {
                return goal;
            }
        }
        // As the goal is, land or water.
        let swims = s.is_some_and(|s| open_water(&s));
        let far = 40.0 + 14.0 * others.len() as f64;
        let near = |f: &mut Self, far: f64| {
            f.gulls_find(
                goal.with_y(s.map_or(goal.y, |s| s.footing(true))),
                (8.0, far),
                |_, p, s| free(p) && if swims { open_water(s) } else { bare(s) },
            )
        };
        near(self, far)
            .or_else(|| near(self, 3.0 * far))
            .unwrap_or(goal)
    }

    /// Whether `p` is up on something narrow, with a drop beside it.
    fn on_post(&self, p: DVec3) -> bool {
        let ways = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z];
        let drop = |d: DVec3| {
            let s = self.map.at(p + 25.0 * d);
            s.is_some_and(|s| p.y > s.footing(true) + 30.0)
        };
        ways.into_iter().any(drop)
    }

    /// `i` goes round `mid` on the wind, about `round` off.
    fn wheel(&mut self, i: usize, mid: DVec3, round: f64, pace: f64, now: Now) {
        let a = &mut self.animals[i];
        let k = (a.id % 5) as f64;
        let r = round * (0.7 + 0.15 * k);
        // (Most go round the same way.)
        let side = if a.id.is_multiple_of(4) { -1.0 } else { 1.0 };
        let on = towards((a.at - mid).with_y(0.0)) + side * (130.0 / r).min(1.1);
        let up = 16.0 * k + 18.0 * (0.012 * now.tick as f64 + k).sin();
        a.aim = Some(mid + ahead(on) * r + DVec3::Y * up);
        a.pace = pace;
        if a.act != Act::Flee || now.tick >= a.until {
            a.act = Act::Fly;
        }
    }

    pub(super) fn gull(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (t, id, at, rank) = (a.species.traits(), a.id as u64, a.at, a.rank);
        let flies = a.mode == Mode::Air;
        if let Some((_, to, _)) = g.alarm {
            // All up together, screaming, and round out there till it's over.
            let a = &mut self.animals[i];
            if !flies {
                if a.count == 0 {
                    a.count = 1;
                    act(a, Act::Alert, now, id * 5 % 13);
                    a.think_at = a.until.max(now.tick + 1);
                    return;
                }
                if now.tick < a.until {
                    return;
                }
                take_off(a, Act::Flee);
                a.until = now.tick + 40;
            }
            (a.count, a.after) = (0, DVec3::NAN);
            self.wheel(i, to + DVec3::Y * 110.0, 190.0, t.run, now);
            return;
        }
        if let Some((to, _)) = g.treat {
            // After whoever had the food: some over their head, some at
            // their feet.
            let who = (self.watchers.iter().map(|w| w.feet))
                .min_by(|a, b| a.distance(to).total_cmp(&b.distance(to)))
                .filter(|p| p.distance(to) < 2500.0)
                .unwrap_or(to);
            let off = (who - at).with_y(0.0).length();
            if rank % 3 != 0 || off > 330.0 {
                let a = &mut self.animals[i];
                if !flies {
                    take_off(a, Act::Flee);
                    a.until = now.tick + 20;
                }
                a.after = DVec3::NAN;
                self.wheel(i, who + DVec3::Y * 95.0, 95.0, t.walk, now);
                return;
            }
            if flies {
                let down = self.animals[i].after.distance_squared(to) < 1.0;
                if !down {
                    let p = self.gulls_find(who, (55.0, 130.0), |_, _, s| bare(s) || open_water(s));
                    let a = &mut self.animals[i];
                    (a.aim, a.pace, a.after) = (Some(p.unwrap_or(who)), t.walk, to);
                    a.act = Act::Fly;
                } else if self.animals[i].aim.is_none() {
                    self.gull_lands(i, now);
                }
                return;
            }
            if self.squabbles(i, g, now) {
                return;
            }
            let a = &mut self.animals[i];
            if off > 120.0 {
                a.act = Act::Idle;
                go(a, who, 2.0 * WALK);
            } else if now.tick >= a.until {
                face(a, who);
                let what = [Act::Bark, Act::Alert, Act::Forage][self.rng.below(3)];
                let long = self.rng.secs(1.5, 3.0);
                act(&mut self.animals[i], what, now, long);
            }
            return;
        }
        let sea = self.map.at(at).filter(open_water).and_then(|s| s.water);
        if flies && self.animals[i].act == Act::Pounce {
            // Into the water, and up with something, or not.
            if self.animals[i].aim.is_none() {
                self.gull_lands(i, now);
                let caught = self.rng.chance(0.5);
                let long = self.rng.secs(1.5, 3.0);
                let what = if caught { Act::Eat } else { Act::Shake };
                act(&mut self.animals[i], what, now, long);
            }
            return;
        }
        if g.mood == Mood::Play {
            if !flies {
                self.gull_leaves(i, now);
                return;
            }
            let high = sea.is_some_and(|w| at.y > w + 70.0);
            if high && self.rng.chance(0.02) {
                let a = &mut self.animals[i];
                let down = (at + ahead(a.yaw) * 80.0).with_y(sea.unwrap_or(at.y));
                if self.map.at(down).is_some_and(|s| open_water(&s)) {
                    (a.aim, a.pace, a.act) = (Some(down), 330.0, Act::Pounce);
                    return;
                }
            }
            self.wheel(i, g.goal, 170.0, t.walk, now);
            return;
        }
        let there = self.animals[i].after.distance_squared(g.goal) < 1.0;
        if flies {
            if !there {
                let to = self.gull_place(i, g, g.goal);
                let a = &mut self.animals[i];
                (a.aim, a.pace, a.after, a.act) = (Some(to), t.walk, g.goal, Act::Fly);
            } else if self.animals[i].aim.is_none() {
                self.gull_lands(i, now);
            }
            return;
        }
        let off = (g.goal - at).with_y(0.0).length();
        if !there && (off > 110.0 || (g.goal.y - at.y).abs() > 25.0) {
            self.gull_leaves(i, now);
            return;
        }
        let a = &mut self.animals[i];
        (a.after, a.count) = (g.goal, 0);
        if a.perched {
            halt(a);
        }
        if g.mood == Mood::Feed && self.squabbles(i, g, now) {
            return;
        }
        let a = &mut self.animals[i];
        if now.tick < a.until || a.aim.is_some() {
            return;
        }
        let (afloat, perched) = (a.afloat, a.perched);
        // Beak to the wind, all of them.
        a.course = upwind() + self.rng.range(-0.22, 0.22);
        let long = self.rng.secs(2.0, 6.0);
        let what = match g.mood {
            Mood::Sleep => Act::Sleep,
            Mood::Feed if !perched => match self.rng.below(10) {
                0..4 => {
                    // Along the water's edge, or in it.
                    let near = |_: &Self, p: DVec3, s: &Spot| {
                        p.distance(g.goal) < 170.0
                            && s.top - s.ground < 5.0
                            && (afloat || s.depth() < 5.0)
                    };
                    let to = self.gulls_find(at, (18.0, 90.0), near);
                    let a = &mut self.animals[i];
                    a.act = Act::Idle;
                    go(a, to.unwrap_or(g.goal), WALK * self.rng.range(0.8, 1.5));
                    return;
                }
                // Treading the sand, for worms to come up.
                4 | 5 if !afloat => Act::Stamp,
                6 => Act::Eat,
                _ => Act::Forage,
            },
            _ if self.rng.chance(if perched { 0.16 } else { 0.07 }) => Act::Bark,
            _ if afloat => [Act::Idle, Act::Idle, Act::Wash][self.rng.below(3)],
            _ => [Act::Idle, Act::Idle, Act::Sit, Act::Wash][self.rng.below(4)],
        };
        act(&mut self.animals[i], what, now, long);
    }

    /// `i` goes where the others are off to, in its own moment.
    fn gull_leaves(&mut self, i: usize, now: Now) {
        let a = &mut self.animals[i];
        if a.count == 0 {
            a.count = 1;
            act(a, Act::Alert, now, a.id as u64 * 7 % 50);
            a.think_at = a.until.max(now.tick + 1);
            return;
        }
        if now.tick < a.until {
            return;
        }
        a.count = 0;
        take_off(a, Act::Fly);
        a.after = DVec3::NAN;
        // (Where to it sees when it next thinks: up, first.)
        let up = a.at + ahead(a.yaw) * 120.0 + DVec3::Y * 50.0;
        (a.aim, a.pace) = (Some(up), a.species.traits().walk);
    }

    fn gull_lands(&mut self, i: usize, now: Now) {
        let at = self.animals[i].at;
        let up = |s: Spot| at.y > s.footing(true) + 8.0;
        let perched = self.map.at(at).is_some_and(up);
        let long = self.rng.secs(0.5, 2.0);
        let a = &mut self.animals[i];
        (a.mode, a.spot, a.perched) = (Mode::Foot, at, perched);
        a.course = a.yaw;
        act(a, Act::Idle, now, long);
    }

    /// Whether `i` is after what another has found: it runs up, wings out,
    /// and may get it.
    fn squabbles(&mut self, i: usize, g: &Group, now: Now) -> bool {
        let a = &self.animals[i];
        if matches!(a.act, Act::Eat) || a.perched {
            return false;
        }
        let (at, id) = (a.at, a.id);
        let eats = |m: &&u16| {
            let Some(&k) = self.slots.get(m) else {
                return false;
            };
            let o = &self.animals[k];
            **m != id && o.act == Act::Eat && o.mode == Mode::Foot && o.at.distance(at) < ENVY
        };
        let Some(who) = g.members.iter().find(eats).map(|m| self.slots[m]) else {
            if a.act == Act::Warn {
                // It's gone, or had.
                let a = &mut self.animals[i];
                halt(a);
                act(a, Act::Idle, now, 20);
            }
            return false;
        };
        // (Not all of them, every time.)
        if a.act != Act::Warn && !(id as u64 + now.tick / 150).is_multiple_of(2) {
            return false;
        }
        let to = self.animals[who].at;
        if to.distance(at) > 17.0 {
            let a = &mut self.animals[i];
            a.act = Act::Warn;
            go(a, to, 3.0 * WALK);
            return true;
        }
        let gets = self.rng.chance(0.5);
        let (mine, theirs) = if gets {
            (Act::Eat, Act::Warn)
        } else {
            (Act::Alert, Act::Bark)
        };
        for (k, what, other) in [(i, mine, to), (who, theirs, at)] {
            let a = &mut self.animals[k];
            face(a, other);
            act(a, what, now, 50);
        }
        true
    }

    /// How flock `g` takes a fright at `at`, from what's `away` from there:
    /// where it goes.
    pub(super) fn gulls_flee(&mut self, at: DVec3, away: DVec3) -> DVec3 {
        let low = self.map.at(at).map_or(at.y, |s| s.footing(true));
        let there = (at + away * 500.0).with_y(low);
        self.sea(there, (0.0, 350.0))
            .or_else(|| self.sea(at.with_y(low), (250.0, 900.0)))
            .unwrap_or(there)
    }

    /// Whether they'd live at `p`: by the sea, where it isn't frozen, or a
    /// few of them by a large lake.
    pub(super) fn gulls_like(&mut self, p: DVec3, sea: f64) -> bool {
        let mut waters = [120.0, 260.0, 480.0].into_iter().flat_map(|r| {
            let ways = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z];
            ways.map(|d| p + d * r)
        });
        let salt = |s: Spot| s.water == Some(sea) && s.depth() > 14.0;
        if waters.any(|q| self.map.at(q).is_some_and(salt)) {
            return self.rng.chance(0.3);
        }
        // (So far from the shore either way there's a good deal of it.)
        let wet = |d: DVec3| self.map.at(p + d).is_some_and(|s| s.depth() > 14.0);
        let wide = |d: DVec3| wet(d * 330.0) && wet(d * -330.0);
        wide(DVec3::X) && wide(DVec3::Z) && self.rng.chance(0.08)
    }
}
