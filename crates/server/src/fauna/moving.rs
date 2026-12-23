//! How animals get on, tick by tick, with where they're going: on foot, in
//! the water, in the air and up trunks.

use glam::DVec3;
use superbrick_common::fauna::{Act, Body, Species};

use super::body::{self, Fit};
use super::way::{self, Look, Map, Medium};
use super::{Animal, Mode, medium};

impl Animal {
    /// Get on with where it's going, `dt` seconds.
    pub(super) fn advance(&mut self, map: &Map, dt: f64, tick: u64) {
        match self.mode {
            Mode::Foot | Mode::Under => self.walk(map, dt, tick),
            Mode::Air => self.fly(map, dt),
            Mode::Trunk => self.climb(dt),
        }
    }

    fn walk(&mut self, map: &Map, dt: f64, tick: u64) {
        if self.perched {
            // (The ground under it is no matter.)
            (self.at, self.speed, self.afloat) = (self.spot, 0.0, false);
            let off = way::wrapped(self.course - self.yaw);
            self.yaw += off.clamp(-5.0 * dt, 5.0 * dt);
            return;
        }
        let m = medium(self.species);
        let look = Look::new(map, self.at.y);
        let Some(here) = look.at(self.at) else {
            return;
        };
        let under = self.mode == Mode::Under;
        // (From far off it doesn't show, and once it's nearer it gets itself
        // out of whatever it's in.)
        let body = self.body().filter(|_| !under && !self.far);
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
            if left < near + self.speed * dt {
                if self.way.is_empty() {
                    self.aim = None;
                } else {
                    self.way.remove(0);
                }
            } else {
                // Where to put its feet, a few times a second: its nose
                // gets there first, if it's going that far.
                if self.far || (tick + self.id as u64).is_multiple_of(3) {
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
        let off = way::wrapped(facing - self.yaw);
        let faced = self.yaw;
        if want > 0.0 || self.aim.is_none() {
            // Small ones turn on the spot; big ones take their time.
            let long = self.species.traits().long * if self.young { 0.5 } else { 1.0 };
            let turn = (60.0 / (long + 4.0)).clamp(2.2, 7.0) * (1.0 + self.speed / 200.0);
            self.yaw += off.clamp(-turn * dt, turn * dt);
        }
        want *= off.cos().max(0.12);
        self.speed += (want - self.speed) * (dt * 7.0).min(1.0);
        if self.speed > 0.5 {
            let way = if sideways {
                way::ahead(self.course)
            } else {
                way::ahead(self.yaw)
            };
            let mut step = way * self.speed * dt;
            let fits = |p: DVec3| {
                look.at(p)
                    .is_some_and(|s| m.goes(&here, &s) || !m.holds(&here))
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
                    Some(b) => self.fit_in(&look, b, &m, (step, faced, off), left, dt),
                    None => {
                        self.at += step;
                        true
                    }
                };
            if goes {
                self.stuck = self.stuck.saturating_sub(1);
            } else {
                self.speed *= 0.5;
                self.stuck += 1;
            }
        } else if let Some(b) = &body {
            // Turned, or in another pose; or what's round it has changed,
            // which is looked at now and then.
            let new = self.fit.1 != self.act || self.fit.0.jam > 0 || self.yaw != faced;
            if new || (tick + self.id as u64).is_multiple_of(45) {
                self.fit_in(&look, b, &m, (DVec3::ZERO, faced, off), left, dt);
            }
        }
        let here = look.at(self.at).unwrap_or(here);
        self.afloat = here.depth() > 5.0 && (under || self.species.swims());
        if under {
            let (lo, hi) = (here.ground + 6.0, here.water.unwrap_or(here.ground) - 5.0);
            let y = self.aim.map_or(self.at.y, |a| a.y).clamp(lo.min(hi), hi);
            self.at.y += (y - self.at.y).clamp(-30.0 * dt, 30.0 * dt);
            self.at.y = self.at.y.clamp(lo.min(hi), hi);
        } else {
            let mut y = here.footing(self.species.swims());
            let mut lean = 0.0;
            if let Some(legs) = self.species.legs(self.young) {
                // Those whose bodies don't matter now do lie along a slope.
                let looks = self.speed > 0.5 || self.yaw != faced || self.fit.0.y == f64::MIN;
                if body.is_none() && (looks || (tick + self.id as u64).is_multiple_of(45)) {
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
        }
    }

    /// The room it takes, if that matters.
    pub(super) fn body(&self) -> Option<Body> {
        self.species.body(self.act, self.young)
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
        dt: f64,
    ) -> bool {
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
                && let Some(b) = self.species.body(Act::Idle, self.young)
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
        self.squeeze = self.squeeze.saturating_sub(1);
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
        self.wedged.0 += 1;
        // It steps out of the way of what it'd turn into, for a stride: else
        // it'd be back the next moment.
        if !dodging {
            let away = if new.jam > 0 { new.away } else { was.away };
            // (Held on both sides, it's back the way it came.)
            self.dodge = (away.normalize_or(-way::ahead(faced)), 12);
        }
        let aside = self.dodge.0 * 45.0 * dt;
        self.dodge.1 -= 1;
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
            return;
        };
        let d = aim - self.at;
        let level = d.with_y(0.0).length();
        if d.length() < 3.0 + self.pace * dt {
            (self.at, self.aim) = (aim, None);
            return;
        }
        let small = matches!(self.species, Species::Bee | Species::Butterfly);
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
