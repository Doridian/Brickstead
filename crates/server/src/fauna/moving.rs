//! How animals get on, tick by tick, with where they're going: on foot, in
//! the water, in the air and up trunks.

use brickstead_common::fauna::{Act, Body, Species, grown};
use glam::DVec3;

use super::body::{self, Fit};
use super::way::{self, Look, Map, Medium};
use super::{Animal, Mode, TICK_HZ, medium};

impl Animal {
    /// Get on with where it's going. Those far off do that every third
    /// tick, three ticks' way. (Nobody's told of anyone more often.)
    pub(super) fn advance(&mut self, map: &Map, tick: u64) {
        let every = if self.rough { 3 } else { 1 };
        if !(tick + self.id as u64).is_multiple_of(every) {
            return;
        }
        let ticks = tick.saturating_sub(self.went_at).clamp(1, 3) as u32;
        self.went_at = tick;
        let dt = ticks as f64 / TICK_HZ as f64;
        match self.mode {
            // (In a tank, or on what was the bottom of one.)
            Mode::Under
                if let Some(s) = &self.stray
                    && (s.dry || s.pool.is_some()) =>
            {
                if let Some(pool) = s.pool {
                    self.swim_in(pool, dt);
                }
            }
            Mode::Foot | Mode::Under => self.walk(map, ticks, tick),
            Mode::Air if self.fight.is_some() => self.hover(map, dt),
            Mode::Air => self.fly(map, dt),
            Mode::Trunk => self.climb(dt),
        }
    }

    fn walk(&mut self, map: &Map, ticks: u32, tick: u64) {
        let dt = ticks as f64 / TICK_HZ as f64;
        if self.perched {
            // (The ground under it is no matter.)
            (self.at, self.speed, self.afloat) = (self.spot, 0.0, false);
            let off = way::wrapped(self.course - self.yaw);
            self.yaw += off.clamp(-5.0 * dt, 5.0 * dt);
            return;
        }
        let looks = (tick + self.id as u64).is_multiple_of(45);
        if self.rests == Some((self.act, self.course)) && self.aim.is_none() && !looks {
            return;
        }
        self.rests = None;
        let m = medium(self.species);
        let look = Look::new(map, self.at.y);
        let Some(here) = look.at(self.at) else {
            return;
        };
        let under = self.mode == Mode::Under;
        // (From far off it doesn't show, and once it's nearer it gets itself
        // out of whatever it's in.)
        let body = self.body().filter(|_| !under && !self.rough);
        let mut want = 0.0;
        // How far it is to where it's going.
        let mut left = f64::MAX;
        if let Some(aim) = self.aim {
            let to = self.way.first().copied().unwrap_or(aim);
            let d = (to - self.at).with_y(0.0);
            left = d.length();
            // (A large one needn't tread on every turn of its way.)
            let near = match &body {
                Some(b) if !self.way.is_empty() => b.half + 5.0,
                _ => 5.0,
            };
            // (Right under it or over it, one of the sea has yet to get there.)
            let high = (self.sea().and(here.water)).is_some_and(|w| {
                let y = aim
                    .y
                    .clamp(here.ground + 6.0, w.max(here.ground + 11.0) - 5.0);
                (y - self.at.y).abs() > 5.0
            });
            if left < near + self.speed * dt {
                if high {
                    want = 0.0;
                } else if self.way.is_empty() {
                    self.aim = None;
                } else {
                    self.way.remove(0);
                }
            } else {
                // Where to put its feet, a few times a second: its nose
                // gets there first, if it's going that far.
                if ticks > 1 || (tick + self.id as u64).is_multiple_of(3) {
                    let far = (self.pace * 0.22).clamp(16.0, 40.0).min(left.max(10.0));
                    let yaw = way::towards(d);
                    let roomy = body.filter(|_| self.squeeze == 0).and_then(|b| {
                        let far = (far + b.nose).min(left.max(10.0));
                        way::steer(&look, &m, self.at, yaw, far, self.side, body::width(&b))
                    });
                    match roomy.or_else(|| way::steer(&look, &m, self.at, yaw, far, self.side, 0.0))
                    {
                        Some((y, side)) => (self.course, self.side) = (y, side),
                        None => self.stuck += 9,
                    }
                }
                want = self.pace;
            }
        }
        // Crabs go sideways, everyone else the way they face.
        let sideways = self.species == Species::Crab;
        let facing = if sideways {
            // Whichever side's nearer.
            let q = std::f64::consts::FRAC_PI_2;
            let (a, b) = (self.course + q, self.course - q);
            if way::wrapped(a - self.yaw).abs() < way::wrapped(b - self.yaw).abs() {
                a
            } else {
                b
            }
        } else {
            self.course
        };
        // (To the last bit of a turn it never would get.)
        let off = way::wrapped(facing - self.yaw);
        let off = if off.abs() < 1e-6 { 0.0 } else { off };
        let faced = self.yaw;
        if want > 0.0 || self.aim.is_none() {
            // Small ones turn on the spot; big ones take their time.
            let long = self.species.traits().long * if self.young { 0.5 } else { 1.0 };
            let turn = (60.0 / (long + 4.0)).clamp(2.2, 7.0) * (1.0 + self.speed / 200.0);
            self.yaw += off.clamp(-turn * dt, turn * dt);
        }
        want *= off.cos().max(0.12);
        self.speed += (want - self.speed) * (dt * 7.0).min(1.0);
        if want == 0.0 && self.speed < 0.5 {
            self.speed = 0.0;
        }
        if self.speed > 0.5 {
            let way = if sideways {
                way::ahead(self.course)
            } else {
                way::ahead(self.yaw)
            };
            let mut step = way * self.speed * dt;
            let fits = |p: DVec3| {
                // (Not past a fence, however long the step.)
                let n = ((p - self.at).length() / 9.0).ceil().max(1.0);
                let mut was = here;
                (1..=n as u32).all(|k| {
                    let s = look.at(self.at.lerp(p, k as f64 / n));
                    s.is_some_and(|s| {
                        let goes = m.goes(&was, &s) || !m.holds(&was);
                        was = s;
                        goes
                    })
                })
            };
            let mut goes = fits(self.at + step);
            if !goes {
                // Along it, then.
                for along in [step.with_x(0.0), step.with_z(0.0)] {
                    if along.length_squared() > 0.01 && fits(self.at + along) {
                        (step, goes) = (along, true);
                        break;
                    }
                }
            }
            let goes = goes
                && match &body {
                    Some(b) => self.fit_in(&look, b, &m, (step, faced, off), left, ticks),
                    None => {
                        self.at += step;
                        true
                    }
                };
            if goes {
                self.stuck = self.stuck.saturating_sub(ticks);
            } else {
                self.speed *= 0.5;
                self.stuck += ticks;
            }
        } else if let Some(b) = &body {
            // Turned, or in another pose; or what's round it has changed,
            // which is looked at now and then.
            let new = self.fit.1 != self.act || self.fit.0.jam > 0 || self.yaw != faced;
            if new || looks {
                self.fit_in(&look, b, &m, (DVec3::ZERO, faced, off), left, ticks);
            }
        }
        let here = look.at(self.at).unwrap_or(here);
        self.afloat = here.depth() > 5.0 && (under || self.species.swims());
        if under {
            // (A starfish sits; the others swim over it, and as steeply as
            // they need to.)
            let sits = self.sea().is_some_and(|k| k.swims().is_none());
            let low = here.ground + if sits { 0.0 } else { 6.0 };
            let top = here.water.unwrap_or(here.ground).min(here.roof);
            let (lo, hi) = (low, top - 5.0);
            let steep = match self.aim.and(self.sea()) {
                Some(_) => 30.0_f64.max(0.6 * self.speed).max(0.7 * self.pace),
                None => 30.0,
            };
            let y = self.aim.map_or(self.at.y, |a| a.y).clamp(lo.min(hi), hi);
            self.at.y += (y - self.at.y).clamp(-steep * dt, steep * dt);
            self.at.y = self.at.y.clamp(lo.min(hi), hi);
        } else {
            let mut y = here.footing(self.species.swims());
            let mut lean = 0.0;
            if let Some(legs) = self.species.legs(self.young) {
                // Those whose bodies don't matter now do lie along a slope.
                let turns = self.speed > 0.5 || self.yaw != faced || self.fit.0.y == f64::MIN;
                if body.is_none() && (turns || looks) {
                    self.fit.0 = body::slope(&look, legs, &m, self.at, self.yaw).unwrap_or(Fit {
                        y,
                        ..Fit::default()
                    });
                    // (All of it is to be looked at once it does.)
                    self.fit.1 = Act::Fly;
                }
                if self.fit.0.y > f64::MIN {
                    (y, lean) = (self.fit.0.y, self.fit.0.lean);
                }
            }
            self.lean += (lean - self.lean) * (dt * 7.0).min(1.0);
            // Up and down steps in a stride, not at once.
            let quick = 60.0 + self.speed;
            self.at.y += (y - self.at.y).clamp(-2.0 * quick * dt, quick * dt);
            if (self.at.y - y).abs() > 60.0 {
                self.at.y = y;
            }
            let settled = (self.at.y - y).abs() < 0.05 && (self.lean - lean).abs() < 0.002;
            if settled && self.speed == 0.0 && off == 0.0 && self.fit.0.jam == 0 {
                self.rests = Some((self.act, self.course));
            }
        }
    }

    /// The room it takes, if that matters.
    pub(super) fn body(&self) -> Option<Body> {
        self.body_as(self.act)
    }

    /// The same, doing `act`.
    fn body_as(&self, act: Act) -> Option<Body> {
        let body = self.species.body(act, self.young)?;
        Some(body.scaled(grown(self.grade())))
    }

    /// Take `step`, having turned from `faced` with `off` still to turn, as
    /// far as its body has room: or stay as it was, or step aside, or back.
    /// Whether it got on.
    fn fit_in(
        &mut self,
        look: &Look,
        body: &Body,
        m: &Medium,
        (step, faced, off): (DVec3, f64, f64),
        left: f64,
        ticks: u32,
    ) -> bool {
        let dt = ticks as f64 / TICK_HZ as f64;
        let to = |at: DVec3, yaw: f64| body::fit(look, body, m, at, yaw);
        let here = look.at(self.at);
        let stands = |p: DVec3| {
            let there = look.at(p);
            here.zip(there)
                .is_some_and(|(a, b)| m.goes(&a, &b) || !m.holds(&a))
        };
        // In another pose, or with something built where it is, it's as it
        // is.
        let mut was = self.fit.0;
        if self.fit.1 != self.act || step == DVec3::ZERO {
            was = to(self.at, faced).unwrap_or(was);
            // With no room to swing its head about it only stands there.
            // (Where it's to lie down, it looks for room instead.)
            let lies = matches!(self.act, Act::Sit | Act::Sleep | Act::Huddle);
            if was.jam > 0
                && !lies
                && let Some(b) = self.body_as(Act::Idle)
                && b != *body
                && let Some(f) = body::fit(look, &b, m, self.at, faced)
                && f.jam < was.jam
            {
                (self.act, self.yaw) = (Act::Idle, faced);
                self.fit = (f, Act::Idle);
                return false;
            }
        }
        let yaw = self.yaw;
        self.fit.1 = self.act;
        // Backwards or sideways, where it hasn't room to turn; and in a
        // narrow place it doesn't try to, or it'd be stuck across it.
        let moves = step != DVec3::ZERO;
        let back = way::ahead(self.course) * (0.6 * self.species.traits().walk).min(self.pace) * dt;
        let sidles = moves && off.cos() < 0.5;
        if sidles
            && body::hemmed(look, body, self.at, faced)
            && stands(self.at + back)
            && let Some(f) = to(self.at + back, faced)
            && f.jam <= was.jam
        {
            self.at += back;
            (self.yaw, self.fit.0) = (faced, f);
            return true;
        }
        let Some(new) = to(self.at + step, yaw) else {
            self.yaw = faced;
            return false;
        };
        if self.wedged.1.distance_squared(self.at) > 40.0 * 40.0 {
            self.wedged = (0, self.at);
        }
        if self.wedged.0 > 100 && self.aim.is_some() {
            (self.wedged.0, self.squeeze) = (0, 40);
        }
        // Never further into anything than it is; or, squeezing, no more than
        // a brush with it.
        let most = if self.squeeze > 0 { 3 } else { 0 };
        self.squeeze = self.squeeze.saturating_sub(ticks);
        let dodging = moves && self.dodge.1 > 0;
        // (What it's in already, it gets out of first.)
        let free = new.jam == 0 || moves && (new.jam < was.jam || new.jam <= most);
        if free && !dodging {
            self.at += step;
            self.fit.0 = new;
            return true;
        }
        // As near a wall as its nose lets it is there.
        if moves && left < body.nose + 12.0 && new.jam > was.jam && self.way.is_empty() {
            self.aim = None;
            (self.yaw, self.fit.0, self.dodge.1) = (faced, was, 0);
            return true;
        }
        // Nor need it come to every turn of its way, if it can go on past.
        if let Some(&next) = self.way.get(1)
            && way::straight(look, m, self.at, next, body::width(body))
        {
            self.way.remove(0);
        }
        self.wedged.0 += ticks;
        // It steps out of the way of what it'd turn into, for a stride: else
        // it'd be back the next moment.
        if !dodging {
            let away = if new.jam > 0 { new.away } else { was.away };
            // (Held on both sides, it's back the way it came.)
            self.dodge = (away.normalize_or(-way::ahead(faced)), 12);
        }
        let aside = self.dodge.0 * 45.0 * dt;
        self.dodge.1 = self.dodge.1.saturating_sub(ticks);
        let tries = [
            Some((aside, yaw)),
            Some((aside, faced)),
            sidles.then_some((back, faced)),
            (moves && !sidles).then_some((step, faced)),
            moves.then_some((step, yaw)),
        ];
        // (Getting out may bring another corner of it in for a moment.)
        let most = if was.jam > 0 { was.jam + 1 } else { most };
        let better = |f: &Fit| f.jam <= most;
        for (d, yaw) in tries.into_iter().flatten() {
            if d.length_squared() > 1e-6
                && stands(self.at + d)
                && let Some(f) = to(self.at + d, yaw)
                && better(&f)
            {
                self.at += d;
                (self.yaw, self.fit.0) = (yaw, f);
                // (Shuffling about isn't getting on.)
                return d == back || d == step;
            }
        }
        (self.yaw, self.fit.0, self.dodge.1) = (faced, was, 0);
        // No room to be like that here: somewhere close by, then.
        if !moves && was.jam > 0 && self.wedged.0 > 20 {
            self.wedged.0 = 0;
            let near = (0..16).find_map(|k| {
                let far = if k < 8 { 25.0 } else { 45.0 };
                let d = way::ahead(faced + k as f64 * 0.785) * far;
                let room = |yaw: f64| to(self.at + d, yaw).is_some_and(|f| f.jam < was.jam);
                // (Not out from under a tree, either.)
                let covered = |p: DVec3| look.at(p).is_some_and(|s| s.roof < f64::MAX);
                let same = covered(self.at) == covered(self.at + d);
                (same && stands(self.at + d) && room(way::towards(d))).then_some(self.at + d)
            });
            if near.is_some() {
                (self.aim, self.act) = (near, Act::Idle);
                self.pace = self.species.traits().walk;
            }
        }
        false
    }

    fn fly(&mut self, map: &Map, dt: f64) {
        let Some(aim) = self.aim else {
            self.speed = 0.0;
            if self.species == Species::Fairy {
                // It hangs there, and turns to what it looks at.
                let off = way::wrapped(self.course - self.yaw);
                self.yaw += off.clamp(-5.0 * dt, 5.0 * dt);
            }
            return;
        };
        let d = aim - self.at;
        let level = d.with_y(0.0).length();
        if d.length() < 3.0 + self.pace * dt {
            (self.at, self.aim) = (aim, None);
            return;
        }
        let small = matches!(
            self.species,
            Species::Bee | Species::Butterfly | Species::Moth | Species::Fairy
        );
        // Over what's in the way: whatever's highest here and just ahead.
        let mut y = aim.y;
        if level > 45.0 {
            let on = self.at + way::ahead(self.yaw) * if small { 14.0 } else { 45.0 };
            let clear = if small { 9.0 } else { 26.0 };
            for p in [self.at, on] {
                if let Some(s) = map.at(p) {
                    let floor = s.water.unwrap_or(s.ground).max(s.ground);
                    // (Small ones go under trees.)
                    let over = if small && s.roof - s.ground > 30.0 {
                        floor
                    } else {
                        s.top.max(floor)
                    };
                    y = y.max(over + clear);
                }
            }
        }
        let turn = if small { 9.0 } else { 4.5 };
        self.course = way::towards(d);
        let off = way::wrapped(self.course - self.yaw);
        self.yaw += off.clamp(-turn * dt, turn * dt);
        // Slower to land and to turn.
        let slow = (level / 70.0).clamp(0.3, 1.0) * off.cos().max(0.35);
        self.speed += (self.pace * slow - self.speed) * (dt * 5.0).min(1.0);
        let go = if level < 25.0 {
            d.with_y(0.0) / level.max(1.0) * self.speed.min(level / dt)
        } else {
            way::ahead(self.yaw) * self.speed
        };
        self.at += go * dt;
        let climb = 0.75 * self.pace + 20.0;
        self.at.y += (y - self.at.y).clamp(-climb * dt, climb * dt);
    }

    /// Up, down or round the trunk.
    fn climb(&mut self, dt: f64) {
        let Some(aim) = self.aim else {
            self.speed = 0.0;
            return;
        };
        let dy = aim.y - self.at.y;
        let round = way::wrapped(aim.x - self.trunk.1);
        if dy.abs() < 1.5 && round.abs() < 0.1 {
            self.aim = None;
            return;
        }
        let r = self.trunk.0.y;
        self.at.y += dy.clamp(-self.pace * dt, self.pace * dt);
        self.trunk.1 += round.clamp(-self.pace * dt / r, self.pace * dt / r);
        self.speed = self.pace;
        self.on_trunk();
    }

    /// Sit it against its trunk, facing it. (`trunk` is the trunk's middle,
    /// with how thick it is for a height; aims on one are how far round and
    /// how high.)
    pub(super) fn on_trunk(&mut self) {
        let (mid, a) = self.trunk;
        let out = way::ahead(a);
        self.at = DVec3::new(mid.x, self.at.y, mid.z) + out * mid.y;
        self.yaw = a + std::f64::consts::PI;
        self.course = self.yaw;
    }
}
