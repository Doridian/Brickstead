//! How those swim that do: shoals that turn together, scatter from what
//! frightens them and close up again, and the large ones by themselves.
//!
//! Each group follows a point that goes from place to place in its part of
//! the water, along lines with nothing in the way. Each fish also looks how
//! much room there is about it, and can go that far before it has to look
//! again: in open water that's twice a second or less, and it never gets
//! into anything.

use std::f64::consts::TAU;

use glam::DVec3;

use super::kinds::{Kind, Traits};
use super::water::Water;
use crate::flocks::Random;

/// The longest step (seconds) they're moved by at once.
const STEP: f64 = 0.05;
/// Each looks at the others in one of so many steps: that's most of the work.
const TURNS: usize = 3;
/// How far (units) one looks about, and how long (seconds) that's good for.
const LOOKS: f64 = 44.0;
const GOOD_FOR: f64 = 0.8;

/// What they keep away from: where, and from how far.
#[derive(Clone, Copy, Debug)]
pub struct Fright {
    pub at: DVec3,
    pub reach: f64,
}

pub struct Swimmer {
    pub at: DVec3,
    pub vel: DVec3,
    /// How it leans into its turns.
    pub bank: f64,
    /// How far through its stroke it is (turns).
    pub beat: f64,
    /// What's its own, 0 to 1.
    pub own: f64,
    /// How far it can go before it has to look, how long that holds, and
    /// which way leads from what's nearest.
    room: f64,
    look: f64,
    away: DVec3,
    /// Which way the others push it.
    herd: DVec3,
    /// How long it's been out of the water: it's soon gone then.
    pub lost: f64,
}

pub struct Shoal {
    pub kind: Kind,
    pub all: Vec<Swimmer>,
    pub home: DVec3,
    /// The point they follow, and where that's going.
    lead: DVec3,
    way: DVec3,
    goal: DVec3,
    /// Seconds until it goes elsewhere anyway, and until it looks for where.
    stays: f64,
    seeks: f64,
    pub age: f64,
    /// How frightened they are, 0 to 1.
    pub alarm: f64,
    boats: Vec<DVec3>,
    boats_in: f64,
    /// Where each was and how it went, kept to save making it anew.
    was: Vec<(DVec3, DVec3)>,
    turn: usize,
}

/// Any way, but not steeply up or down.
fn anywhere(rng: &mut Random) -> DVec3 {
    let a = rng.chance() * TAU;
    DVec3::new(a.sin(), 0.5 * (rng.chance() - 0.5), a.cos())
}

impl Shoal {
    /// One about `home`, if there's water with room for it.
    pub fn new(kind: Kind, home: DVec3, water: &dyn Water, rng: &mut Random) -> Option<Self> {
        let t = kind.swims()?;
        let most = t.many.1 - t.many.0 + 1;
        let many = t.many.0 + (rng.chance() * most as f64) as u64;
        let wide = 1.2 * t.room * (many as f64).cbrt();
        let way = anywhere(rng).with_y(0.0).normalize_or(DVec3::X);
        let mut all = Vec::with_capacity(many as usize);
        for k in 0..many {
            // (The first where they live, so that it's one at the least.)
            let off = if k == 0 {
                0.0
            } else {
                wide * rng.chance().cbrt()
            };
            let at = home + anywhere(rng) * off;
            let Some((_, top)) = water.column(at.x, at.z, at.y) else {
                continue;
            };
            let at = at.with_y(at.y.min(top - t.body));
            if water.room(at, LOOKS).is_none_or(|r| r.0 < t.body) || !water.open(home, at) {
                continue;
            }
            all.push(Swimmer {
                at,
                vel: way * t.speed * 0.7,
                bank: 0.0,
                beat: rng.chance(),
                own: rng.chance(),
                room: 0.0,
                look: 0.0,
                away: DVec3::ZERO,
                herd: DVec3::ZERO,
                lost: 0.0,
            });
        }
        let was = Vec::with_capacity(all.len());
        (!all.is_empty()).then_some(Self {
            kind,
            all,
            home,
            lead: home,
            way,
            goal: home,
            stays: 0.0,
            seeks: 0.0,
            age: 0.0,
            alarm: 0.0,
            boats: Vec::new(),
            boats_in: 0.0,
            was,
            turn: 0,
        })
    }

    /// `dt` seconds on, keeping away from `frights`.
    pub fn step(
        &mut self,
        dt: f64,
        water: &dyn Water,
        frights: &[Fright],
        night: bool,
        rng: &mut Random,
    ) {
        let Some(t) = self.kind.swims() else {
            return;
        };
        self.boats_in -= dt;
        if self.boats_in < 0.0 && t.shy > 0.0 {
            self.boats_in = 0.4 + 0.2 * rng.chance();
            self.boats.clear();
            let wide = t.room * (self.all.len() as f64).cbrt();
            water.boats(self.lead, wide + 0.6 * t.shy, &mut self.boats);
        }
        let mut left = dt.min(0.25);
        while left > 0.0 {
            let dt = left.min(STEP);
            left -= dt;
            self.age += dt;
            self.lead(dt, &t, water, night, rng);
            self.swim(dt, &t, water, frights);
        }
        self.all.retain(|f| f.lost < 1.0);
    }

    /// The point they follow, `dt` on.
    fn lead(&mut self, dt: f64, t: &Traits, water: &dyn Water, night: bool, rng: &mut Random) {
        self.stays -= dt;
        self.seeks -= dt;
        let there = self.goal.distance(self.lead) < 0.5 * t.speed + 10.0;
        if (there || self.stays < 0.0) && self.seeks < 0.0 {
            // Somewhere else, if the way there's clear. (If not, another's
            // tried in a while.)
            self.seeks = 0.7;
            let near = self.lead.distance(self.home) < t.roams;
            let from = if near { self.lead } else { self.home };
            let far = t.roams * rng.chance().sqrt();
            let to = self.home + anywhere(rng).with_y(0.0) * far;
            let to = water.column(to.x, to.z, from.y).and_then(|(bottom, top)| {
                let top = top - t.body;
                let (lo, hi) = (bottom + t.high.0, (bottom + t.high.1).min(top));
                let (lo, hi) = if night && self.kind.rises() {
                    ((top - 260.0).max(lo), top)
                } else {
                    (lo, hi)
                };
                let to = to.with_y(lo.min(top) + (hi - lo).max(0.0) * rng.chance());
                let fits = top > bottom + 2.0 * t.body
                    && water.room(to, LOOKS).is_some_and(|r| r.0 > 1.5 * t.body)
                    && water.open(from, to);
                fits.then_some(to)
            });
            if let Some(to) = to {
                self.goal = to;
                self.stays = 3.0 + 1.6 * self.lead.distance(to) / t.speed;
            }
        }
        // (Turning slowly, however sudden the thought.)
        let to = (self.goal - self.lead).normalize_or(self.way);
        self.way = (self.way + to * (1.2 * dt).min(1.0)).normalize_or(to);
        let left = self.goal.distance(self.lead);
        let pace = 0.85 * t.speed * (left / (0.6 * t.speed)).min(1.0);
        self.lead += self.way * pace * dt;
    }

    fn swim(&mut self, dt: f64, t: &Traits, water: &dyn Water, frights: &[Fright]) {
        self.was.clear();
        self.was.extend(self.all.iter().map(|f| (f.at, f.vel)));
        let boats = self.boats.iter().map(|&at| Fright {
            at,
            reach: 0.6 * t.shy,
        });
        self.turn = (self.turn + 1) % TURNS;
        let mut worst: f64 = 0.0;
        let (age, alarm) = (self.age, self.alarm);
        let drifts = self.kind == Kind::Jelly;
        for (i, f) in self.all.iter_mut().enumerate() {
            // (Each for itself while they're frightened.)
            let calm = 1.0 - 0.8 * alarm;
            if (i + self.turn).is_multiple_of(TURNS) {
                f.herd = among(&self.was, i, t, if drifts { 0.0 } else { calm });
            }
            let mut push = f.herd;
            // After their point, that swirls about for each a bit
            // differently, so the shoal bulges and stretches.
            let a = 0.45 * age + 2.6 * f.own;
            let swirl = DVec3::new(a.sin(), 0.4 * (1.3 * a).cos(), (0.8 * a).cos());
            let wide = 0.55 * t.room * (self.was.len() as f64).cbrt();
            let to = self.lead + swirl * wide - f.at;
            push += to.clamp_length_max(2.0 * t.speed) * 1.1 * calm;
            let mut fear: f64 = 0.0;
            if t.shy > 0.0 {
                for w in frights.iter().copied().chain(boats.clone()) {
                    let off = f.at - w.at;
                    let d = off.length();
                    let reach = w.reach.min(t.shy);
                    if d < reach {
                        let hard = 1.0 - d / reach;
                        fear = fear.max(hard);
                        push += off / d.max(1.0) * (2.0 + 9.0 * hard) * t.speed.max(50.0);
                    }
                }
            }
            worst = worst.max(fear);
            f.go(dt, t, push, alarm.max(fear), water);
        }
        // Over it in some three seconds.
        self.alarm = (self.alarm - 0.35 * dt).max((2.5 * worst).min(1.0));
    }
}

/// Which way the others push number `i`: apart, the way they go, and together,
/// those last two as much as `calm`.
fn among(all: &[(DVec3, DVec3)], i: usize, t: &Traits, calm: f64) -> DVec3 {
    let near = 3.0 * t.room;
    let (own, way) = all[i];
    let (mut apart, mut flow, mut middle, mut n) = (DVec3::ZERO, DVec3::ZERO, DVec3::ZERO, 0.0);
    for (j, &(at, vel)) in all.iter().enumerate() {
        let off = own - at;
        let d2 = off.length_squared();
        if i == j || d2 > near * near {
            continue;
        }
        let d = d2.sqrt();
        if d < t.room {
            apart += off / d.max(0.5) * (1.0 - d / t.room);
        }
        flow += vel;
        middle += at;
        n += 1.0;
    }
    let mut push = apart * 2.4 * t.speed;
    if n > 0.0 {
        push += ((flow / n - way) * 1.6 + (middle / n - own) * 0.45) * calm;
    }
    push
}

impl Swimmer {
    fn go(&mut self, dt: f64, t: &Traits, push: DVec3, alarm: f64, water: &dyn Water) {
        let quick = 1.0 + 1.8 * alarm;
        let mut push = push;
        // Off what's close by.
        if self.room < 2.0 * t.body {
            push += self.away * 3.0 * t.speed;
        }
        let push = push.clamp_length_max((2.2 + 4.0 * alarm) * t.speed);
        let across = DVec3::new(-self.vel.z, 0.0, self.vel.x).normalize_or_zero();
        self.vel += push * dt;
        let (least, most) = (0.45 * t.speed, 1.35 * quick * t.speed);
        // They climb and dive less than they turn.
        self.vel.y = self.vel.y.clamp(-0.45 * most, 0.45 * most);
        let speed = self.vel.length().max(0.1);
        self.vel *= speed.clamp(least, most) / speed;
        let lean = (-push.dot(across) / (2.4 * t.speed)).clamp(-0.6, 0.6);
        self.bank += (lean - self.bank) * (3.0 * dt).min(1.0);
        let pace = 0.55 + 0.45 * self.vel.length() / t.speed;
        self.beat = (self.beat + t.beat * pace * (0.9 + 0.2 * self.own) * dt).fract();

        self.look -= dt;
        let mut step = self.vel * dt;
        if self.look > 0.0 && step.length() < self.room {
            self.at += step;
            self.room -= step.length();
            return;
        }
        let Some((here, away)) = water.room(self.at, LOOKS) else {
            self.lost += dt.max(0.02) * 2.0;
            return;
        };
        self.lost = 0.0;
        self.look = GOOD_FOR * (0.8 + 0.4 * self.own);
        self.away = away;
        self.room = here - t.body;
        if self.room <= step.length() {
            // Along what's in the way, not into it; and only if that brings
            // it no nearer.
            self.room = 0.0;
            let into = self.vel.dot(away).min(0.0);
            self.vel -= away * into;
            self.vel += away * 0.5 * t.speed;
            step = self.vel * dt;
            let there = water.room(self.at + step, LOOKS);
            if there.is_none_or(|r| r.0 < t.body.min(here)) {
                return;
            }
        } else {
            self.room -= step.length();
        }
        self.at += step;
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A pool with a floor at 0 and its top at `top`, walls at ±`half`, and
    /// a pillar `PILLAR` wide in its middle.
    pub struct Pool {
        pub top: f64,
        pub half: f64,
    }

    const PILLAR: f64 = 40.0;

    impl Water for Pool {
        fn room(&self, at: DVec3, reach: f64) -> Option<(f64, DVec3)> {
            let out = at.x.abs().max(at.z.abs()) > self.half || !(0.0..=self.top).contains(&at.y);
            if out {
                return None;
            }
            let flat = at.with_y(0.0);
            [
                (at.y, DVec3::Y),
                (self.top - at.y, DVec3::NEG_Y),
                (self.half - at.x, DVec3::NEG_X),
                (self.half + at.x, DVec3::X),
                (self.half - at.z, DVec3::NEG_Z),
                (self.half + at.z, DVec3::Z),
                (flat.length() - PILLAR, flat.normalize_or(DVec3::X)),
                (reach, DVec3::Y),
            ]
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))
        }
        fn column(&self, _: f64, _: f64, _: f64) -> Option<(f64, f64)> {
            Some((0.0, self.top))
        }
        fn open(&self, from: DVec3, to: DVec3) -> bool {
            (0..=40).all(|k| {
                let p = from.lerp(to, k as f64 / 40.0);
                p.with_y(0.0).length() > PILLAR
            })
        }
        fn under(&self, at: DVec3, far: f64) -> Option<f64> {
            (at.y < far).then_some(0.0)
        }
        fn boats(&self, _: DVec3, _: f64, _: &mut Vec<DVec3>) {}
    }

    pub const POOL: Pool = Pool {
        top: 420.0,
        half: 700.0,
    };
    const HOME: DVec3 = DVec3::new(300.0, 160.0, 100.0);

    fn swimming() -> impl Iterator<Item = Shoal> {
        (Kind::ALL.into_iter().filter(|k| k.swims().is_some())).map(|k| {
            let mut rng = Random::new(k as u64 + 3);
            Shoal::new(k, HOME, &POOL, &mut rng).expect("room for it")
        })
    }

    fn run(s: &mut Shoal, secs: f64, frights: &[Fright], mut each: impl FnMut(&Shoal)) {
        let mut rng = Random::new(11);
        for _ in 0..(secs * 60.0) as usize {
            s.step(1.0 / 60.0, &POOL, frights, false, &mut rng);
            each(s);
        }
    }

    fn wide(s: &Shoal) -> f64 {
        let n = s.all.len() as f64;
        let middle = s.all.iter().map(|f| f.at).sum::<DVec3>() / n;
        s.all.iter().map(|f| f.at.distance(middle)).sum::<f64>() / n
    }

    #[test]
    fn they_stay_in_the_water_and_out_of_the_walls() {
        // (With somebody about, too, that drives them into corners.)
        let near = |at| Fright { at, reach: 400.0 };
        let frights = [near(HOME), near(DVec3::new(100.0, 200.0, 0.0))];
        for mut s in swimming() {
            let (kind, many) = (s.kind, s.all.len());
            let body = kind.swims().unwrap().body;
            for frights in [&[][..], &frights] {
                run(&mut s, 40.0, frights, |s| {
                    for f in &s.all {
                        let room = POOL.room(f.at, 100.0).map_or(-1.0, |r| r.0);
                        assert!(room > 0.9 * body.min(5.0), "{kind:?} at {}: {room}", f.at);
                    }
                });
            }
            assert_eq!(s.all.len(), many, "{kind:?} lost some");
        }
    }

    #[test]
    fn a_shoal_scatters_from_a_swimmer_and_closes_up_again() {
        for mut s in swimming().filter(|s| s.all.len() > 12 && s.kind != Kind::Jelly) {
            let kind = s.kind;
            run(&mut s, 12.0, &[], |_| ());
            let before = wide(&s);
            let n = s.all.len() as f64;
            let at = s.all.iter().map(|f| f.at).sum::<DVec3>() / n;
            let fright = [Fright { at, reach: 300.0 }];
            run(&mut s, 2.0, &fright, |_| ());
            let (nearest, scattered) = (
                s.all
                    .iter()
                    .map(|f| f.at.distance(at))
                    .fold(f64::MAX, f64::min),
                wide(&s),
            );
            assert!(nearest > 35.0, "{kind:?}: one's {nearest} off");
            assert!(
                scattered > 1.25 * before,
                "{kind:?}: {before} to {scattered}"
            );
            run(&mut s, 25.0, &[], |_| ());
            let after = wide(&s);
            assert!(after < 1.6 * before, "{kind:?}: {before} to {after}");
        }
    }

    #[test]
    fn a_shoal_turns_together_and_gets_about() {
        for mut s in swimming().filter(|s| s.kind == Kind::Herring) {
            let from = s.lead;
            let (mut far, mut along, mut n): (f64, f64, f64) = (0.0, 0.0, 0.0);
            run(&mut s, 30.0, &[], |s| {
                far = far.max(s.lead.distance(from));
                let ways = s.all.iter().map(|f| f.vel.normalize_or_zero());
                along += ways.sum::<DVec3>().length() / s.all.len() as f64;
                n += 1.0;
            });
            assert!(far > 150.0, "{far}");
            assert!(along / n > 0.6, "{}", along / n);
        }
    }

    #[test]
    fn those_whose_water_is_gone_are_gone_too() {
        let mut s = swimming().next().unwrap();
        let mut rng = Random::new(1);
        let dry = Pool {
            top: -1.0,
            half: 700.0,
        };
        for _ in 0..180 {
            s.step(1.0 / 60.0, &dry, &[], false, &mut rng);
        }
        assert!(s.all.is_empty(), "{} left", s.all.len());
    }
}
