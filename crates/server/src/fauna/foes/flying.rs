//! How those that hover get about. Birds go over whatever's in their way,
//! which won't do under a roof of rock: these float along between it and the
//! ground, slide round what they meet, and hang there without landing.

use glam::DVec3;

use super::super::way::{self, Look, Map};
use super::super::{Animal, medium};
use super::in_the_way;

/// How far off the ground they keep, and from what's over them (units).
const CLEAR: f64 = 14.0;
/// And from what's beside them.
const FLANK: f64 = 10.0;

impl Animal {
    pub(in super::super) fn hover(&mut self, map: &Map, dt: f64) {
        let Some(f) = &mut self.fight else { return };
        let tall = self.species.traits().tall;
        let look = Look::new(map, self.at.y);
        let mut want = DVec3::ZERO;
        if let Some(aim) = self.aim {
            let d = aim - self.at;
            if d.length() < 12.0 {
                self.aim = None;
            } else {
                // (Slower as it gets there.)
                want = d.clamp_length_max(self.pace * dt.max(0.6)) / dt.max(0.6);
                self.course = way::towards(d);
            }
        }
        f.going += (want - f.going) * (dt * 3.5).min(1.0);
        let step = f.going * dt;
        let blocked = |p: DVec3| {
            let p = p - DVec3::Y * 0.5 * CLEAR;
            in_the_way(&look, p, tall + CLEAR)
        };
        // On how many sides it's up against something.
        let sides = |p: DVec3| {
            let all = [DVec3::X, -DVec3::X, DVec3::Z, -DVec3::Z];
            all.iter().filter(|&&d| blocked(p + d * FLANK)).count()
        };
        let tries = [step, step.with_x(0.0), step.with_z(0.0)];
        // (In something already, or up against it, it may get out of it.)
        let (inside, touches) = (blocked(self.at), sides(self.at));
        let goes = |p: DVec3| inside || (!blocked(p) && sides(p) <= touches);
        if let Some(step) = tries.into_iter().find(|&s| goes(self.at + s)) {
            self.at += step;
            self.stuck = 0;
        } else {
            // Up and over, or down and under.
            f.going = DVec3::Y * f.going.length().max(30.0) * self.side;
            if blocked(self.at + f.going * dt) {
                self.side = -self.side;
            } else {
                self.at += f.going * dt;
            }
            self.stuck += 1;
            if self.stuck > 60 {
                (self.aim, self.stuck) = (None, 0);
            }
        }
        // (Over a ledge or a building its underside isn't what's overhead:
        // kept under that, they'd be pulled down through it.)
        let over = |s: &way::Spot| s.roof < f64::MAX && self.at.y >= s.top.max(s.roof);
        if let Some(s) = look.at(self.at).filter(|s| !over(s)) {
            // (Low where there's no room to be higher.)
            let most = (s.roof - tall - CLEAR).max(s.ground + 2.0);
            let least = (s.footing(true) + CLEAR).min(most);
            let y = self.at.y.clamp(least, most);
            let quick = 160.0 * dt;
            self.at.y += (y - self.at.y).clamp(-quick, quick);
        }
        self.speed = f.going.with_y(0.0).length();
        let off = way::wrapped(self.course - self.yaw);
        self.yaw += off.clamp(-4.0 * dt, 4.0 * dt);
    }
}

impl super::Fauna {
    /// Where one of those that hover could be round `p`, `up` over the
    /// ground, if there's ground.
    pub(super) fn aloft(&self, a: &Animal, p: DVec3, up: f64) -> Option<DVec3> {
        let s = self.map.at(p)?;
        let tall = a.species.traits().tall;
        let room = s.roof - s.footing(true) - tall - 2.0 * CLEAR;
        let fits = medium(a.species).holds(&s) && room > 0.0;
        fits.then(|| p.with_y(s.footing(true) + CLEAR + (up - CLEAR).clamp(0.0, room)))
    }
}
