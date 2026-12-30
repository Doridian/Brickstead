//! What each of the songbirds, bees, butterflies and moths with a flock or a
//! swarm does: from tree to tree and down to the ground after the others,
//! from flower to flower, and home to the hive.

use brickstead_common::fauna::Act;
use glam::DVec3;

use super::following::{Following, Next};
use crate::fauna::way::Spot;
use crate::fauna::{Fauna, Group, Mood, Now};

/// The furthest (units) a flower may be from the last, and from home.
const NEXT: f64 = 420.0;
const HOME: f64 = 900.0;

impl Fauna {
    /// How high one has to rise on its way from `at` to `to` to be over what's
    /// between; those `small` go under trees.
    fn rises(&self, at: DVec3, to: DVec3, small: bool) -> f64 {
        let least = 6.0 + 0.09 * at.distance(to);
        let over = (1..10).map(|n| {
            let k = n as f64 / 10.0;
            let p = at.lerp(to, k);
            // (Next to where it sits there may be more of the same tree.)
            let over = |s: Spot| if small { s.ground + 5.0 } else { s.top + 6.0 };
            let top = self.map.at(p).map_or(f64::MIN, over);
            (top - p.y) / (4.0 * k * (1.0 - k))
        });
        over.fold(least, f64::max).min(255.0)
    }

    /// Where member `k` comes down near `goal`: up in the trees if it's `high`,
    /// or on the ground.
    pub(super) fn lands(
        &mut self,
        f: &Following,
        k: usize,
        goal: DVec3,
        high: bool,
    ) -> Option<DVec3> {
        let wide = 40.0 + 24.0 * (f.each.len() as f64).sqrt();
        for _ in 0..8 {
            let p = goal + self.rng.way() * self.rng.range(12.0, wide);
            let Some(s) = self.map.at(p) else { continue };
            let up = s.top > s.ground + 20.0;
            let p = p.with_y(if high { s.top } else { s.ground });
            let fits = high == up && s.depth() <= 0.0 && (p.y - goal.y).abs() < 60.0;
            if fits && f.is_free(k, p, 11.0) {
                return Some(p);
            }
        }
        // Another tree, then, or wherever there's ground.
        let near = |p: &DVec3| f.is_free(k, *p, 11.0);
        if high {
            return self.perch(goal, (0.0, 700.0)).filter(near);
        }
        let p = goal + self.rng.way() * 0.5 * wide;
        let s = self.map.at(p).filter(|s| s.depth() <= 0.0)?;
        let p = p.with_y(s.ground);
        (s.roof - s.ground > 12.0 && near(&p)).then_some(p)
    }

    pub(super) fn flits(
        &mut self,
        f: &mut Following,
        g: &Group,
        k: usize,
        at: DVec3,
        now: Now,
    ) -> Next {
        let t = f.band.species.traits();
        let up = |f: &Self, p: DVec3| f.map.at(p).is_some_and(|s| p.y > s.ground + 20.0);
        // Where there's food, or where the others are.
        let goal = g.treat.map_or(g.goal, |(to, _)| {
            let ground = self.map.at(to).map_or(to.y, |s| s.ground);
            to.with_y(ground)
        });
        let off = (goal - at).with_y(0.0).length();
        let new = f.each[k].after.distance_squared(goal) > 1.0;
        let far = off > 130.0 || (goal.y - at.y).abs() > 30.0;
        if (new && far) || off > 700.0 {
            f.each[k].after = goal;
            if let Some(to) = self.lands(f, k, goal, up(self, goal)) {
                let pace = if g.alarm.is_some() { t.run } else { t.walk };
                return Next {
                    to: Some((to, pace, self.rises(at, to, false))),
                    ..Next::stay(Act::Idle, self.rng.secs(0.5, 2.0))
                };
            }
        }
        let high = up(self, at);
        let course = Some(self.rng.range(0.0, std::f64::consts::TAU));
        if now.night() || g.mood == Mood::Sleep {
            return Next::stay(Act::Sleep, self.rng.secs(10.0, 25.0));
        }
        if g.mood == Mood::Shelter {
            let shakes = self.rng.chance(0.15);
            let what = if shakes { Act::Shake } else { Act::Huddle };
            let long = if shakes { (0.8, 1.2) } else { (6.0, 14.0) };
            return Next::stay(what, self.rng.secs(long.0, long.1));
        }
        if high {
            let what = [Act::Idle, Act::Wash, Act::Alert, Act::Sit][self.rng.below(4)];
            let long = self.rng.secs(1.5, 5.0);
            return Next {
                face: course.filter(|_| self.rng.chance(0.4)),
                ..Next::stay(what, long)
            };
        }
        if self.rng.chance(0.5) {
            // A hop or two, back to the others if that's far.
            let way = if off > 150.0 {
                (goal - at).with_y(0.0).normalize_or(DVec3::X)
            } else {
                self.rng.way()
            };
            let p = at + way * self.rng.range(8.0, 26.0);
            if let Some(s) = self.map.at(p)
                && (s.ground - at.y).abs() < 9.0
                && s.depth() <= 0.0
                && s.top - s.ground < 5.0
                && f.is_free(k, p, 8.0)
            {
                let long = self.rng.secs(0.8, 2.5);
                return Next::go(p.with_y(s.ground), 26.0, Act::Forage, long);
            }
        }
        Next::stay(Act::Forage, self.rng.secs(1.0, 3.0))
    }

    /// Butterflies, and moths.
    pub(super) fn flutters(
        &mut self,
        f: &mut Following,
        g: &Group,
        k: usize,
        at: DVec3,
        now: Now,
    ) -> Next {
        let species = f.band.species;
        let t = species.traits();
        let scared = g.alarm.is_some_and(|a| a.0.distance(at) < 2.5 * t.shy);
        let bad = now.night() != species.nocturnal() || self.wet(at);
        if !scared && (bad || g.mood.lies()) && self.on_flower(at) {
            return Next::stay(Act::Sit, self.rng.secs(4.0, 9.0));
        }
        let from = if at.distance(g.home) > 600.0 {
            g.home
        } else {
            at
        };
        let free = |p: &DVec3| f.is_free(k, *p, 5.0);
        let to = (0..4).find_map(|_| self.flower(from, NEXT).filter(free));
        let to = to.map(|p| p + DVec3::Y).or_else(|| {
            // Anywhere, for a moment.
            let p = at + self.rng.way() * self.rng.range(40.0, 120.0);
            self.map
                .at(p)
                .map(|s| p.with_y(s.ground.max(s.water.unwrap_or(s.ground)) + 18.0))
        });
        let long = self.rng.secs(3.0, 9.0);
        match to {
            Some(to) => {
                let pace = if scared { t.run } else { t.walk };
                let rises = self.rises(at, to, true).max(12.0);
                let on = self.on_flower(to);
                Next {
                    to: Some((to, pace, rises)),
                    ..Next::stay(
                        if on { Act::Sit } else { Act::Fly },
                        if on { long } else { 0 },
                    )
                }
            }
            None => Next::stay(Act::Sit, long),
        }
    }

    fn on_flower(&self, p: DVec3) -> bool {
        let all = self.map.near(p, 1).flat_map(|t| t.flowers.iter());
        all.into_iter()
            .any(|f| f.as_dvec3().distance_squared(p) < 40.0)
    }

    /// Bees: flower to flower, and home with it; and in, at night and in the
    /// rain.
    pub(super) fn gathers(
        &mut self,
        f: &mut Following,
        g: &Group,
        k: usize,
        at: DVec3,
        now: Now,
    ) -> Next {
        let t = f.band.species.traits();
        let home = g.home;
        let bad = now.night() || self.wet(home);
        let is_in = at.distance(home) < 6.0;
        if is_in && bad {
            return Next::stay(Act::Hide, self.rng.secs(4.0, 9.0));
        }
        let one = &mut f.each[k];
        let next = if one.count >= 4 || bad {
            None
        } else if is_in {
            self.flower(home, HOME)
        } else {
            self.flower(at, 260.0).or_else(|| self.flower(home, HOME))
        };
        let pace = t.walk * self.rng.range(0.8, 1.2);
        let (to, act, long) = match next {
            Some(p) => {
                one.count += 1;
                let long = self.rng.secs(1.5, 4.0);
                (p + DVec3::Y * 2.5, Act::Forage, long)
            }
            None => {
                one.count = 0;
                (home, Act::Hide, self.rng.secs(3.0, 7.0))
            }
        };
        if is_in && next.is_none() {
            return Next::stay(Act::Hide, long);
        }
        Next {
            to: Some((to, pace, self.rises(at, to, true))),
            ..Next::stay(act, long)
        }
    }
}
