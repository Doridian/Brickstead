//! Where a band goes: from place to place in its part of the water, away from
//! what frightens it, to where there's food, or, if it's a shark, after
//! somebody. All of that is only the knots its middle goes along
//! (`common::fauna::band`), each laid a moment before it's needed.

use brickstead_common::fauna::band::{Change, Lead};
use glam::DVec3;

use super::{AHEAD, Lot, room};
use crate::TICK_HZ;
use crate::fauna::way::Look;
use crate::fauna::{Now, Rng};

/// How long (ticks) from one knot to the next: at ease, and with something
/// going on.
const EASY: u64 = 40;
const QUICK: u64 = 14;
/// How much of a fright is over in a second.
const CALMS: f64 = 0.3;

impl Lot {
    /// The first knots of a band that's just come to be at its home. False if
    /// there's no room for it.
    pub fn start(&mut self, look: &Look, rng: &mut Rng, now: Now) -> bool {
        let Some(t) = self.kind.swims() else {
            return false;
        };
        let at = self.band.home();
        let Some(r) = room::round(look, at, t.body, self.sees()) else {
            return false;
        };
        let lead = Lead {
            at,
            vel: rng.way() * 0.6 * t.speed,
            clear: r.clear,
            down: r.down,
            up: r.up,
            alarm: 0.0,
        };
        self.goal = at;
        // (As if they'd been there for a while.)
        let knot = self.band.knot((now.tick as u32).saturating_sub(1), &lead);
        self.say(now.tick, Change::Knot(knot));
        self.lay(look, rng, now);
        true
    }

    /// How far off (units) it matters what's in their way.
    fn sees(&self) -> f64 {
        (self.band.reach()).clamp(40.0, 400.0)
    }

    /// Lay knots as far ahead as they're needed.
    pub fn lay(&mut self, look: &Look, rng: &mut Rng, now: Now) {
        while let Some(last) = self.band.last_knot().copied() {
            if last.tick as u64 > now.tick + AHEAD {
                return;
            }
            let was = self.band.lead_of(&last);
            let next = self.next(look, rng, now, &was);
            let long = if next.alarm > 0.1 || self.hunt.is_some() || self.treat.is_some() {
                QUICK
            } else {
                EASY
            };
            let lead = self.step(look, &was, &next, long);
            if lead.vel == DVec3::ZERO {
                // Something's in the way: somewhere else, then, and who's
                // hunted got away.
                if self.hunt.is_some() {
                    self.calms(now, 120);
                }
                self.stays = 0;
            }
            // (Late, after a long tick: from now on, then.)
            let tick = (last.tick as u64 + long).max(now.tick + 1);
            let knot = self.band.knot(tick as u32, &lead);
            self.say(now.tick, Change::Knot(knot));
        }
    }

    /// Where they're off to, and how fast: in a `Lead`, with the rest of it
    /// still to be found.
    fn next(&mut self, look: &Look, rng: &mut Rng, now: Now, was: &Lead) -> Lead {
        let t = self.kind.swims().expect("it swims");
        let since = (now.tick - self.laid_at.min(now.tick)) as f64 / TICK_HZ as f64;
        self.laid_at = now.tick;
        // What frightens them most.
        let mut alarm = (was.alarm - CALMS * since).max(0.0);
        let mut from = None;
        if t.shy > 0.0 {
            for (at, hard) in self.band.feared((now.tick + AHEAD) as f64) {
                let far = at.distance(was.at) / (t.shy + self.band.wide());
                let fear = (1.5 * hard * (1.0 - far)).clamp(0.0, 1.0);
                if fear > alarm {
                    (alarm, from) = (fear, Some(at));
                }
            }
        }
        let mut pace = 0.85 * t.speed * (1.0 + 1.2 * alarm);
        let left = self.goal.distance(was.at);
        if let Some((at, _)) = self.treat {
            // Round about whoever feeds them.
            let round = rng.way() * (18.0 + 0.4 * self.band.wide());
            (self.goal, alarm) = (at + round, 0.0);
            pace = t.speed.min(1.2 * left).max(0.2 * t.speed);
        } else if let Some(h) = &self.hunt {
            (self.goal, pace) = (h.at, h.pace);
        } else if let Some(out) = self.way_out(look, rng, was) {
            self.goal = out;
        } else if let Some(from) = from {
            let off = (was.at - from).with_y(0.0).normalize_or(DVec3::X);
            let far = 0.8 * t.shy + self.band.wide();
            let to = was.at + (off + 0.5 * rng.way()) * far;
            if to.distance(self.band.home()) < 1.6 * t.roams + 200.0 {
                self.goal = self.fits(look, was.at, to).unwrap_or(self.goal);
            }
        } else if left < 0.6 * t.speed + 10.0 || now.tick > self.stays {
            // Somewhere else, if the way there's clear. (If not, another's
            // tried next time.)
            let near = was.at.distance(self.band.home()) < t.roams;
            for _ in 0..4 {
                let to = match self.under(look, was.at) {
                    // Straight up, nearly, before whoever holds on drowns.
                    Some(deep) if !self.held.is_empty() => was.at + rng.way() * 0.4 * deep,
                    _ => self.band.home() + rng.way() * t.roams * rng.unit().sqrt(),
                };
                if let Some(to) = self.wander(look, rng, now, was.at, to) {
                    self.goal = to;
                    break;
                }
                if !near {
                    self.goal = self.band.home();
                }
            }
            let long = 3.0 + 1.6 * self.goal.distance(was.at) / t.speed;
            self.stays = now.tick + (long * TICK_HZ as f64) as u64;
        }
        if !self.held.is_empty() && self.under(look, was.at).is_some_and(|deep| deep > 60.0) {
            // (A turtle at its ease takes longer than a breath lasts.)
            pace *= 2.0;
        }
        if self.hunt.is_none() && self.treat.is_none() {
            pace *= (self.goal.distance(was.at) / (0.6 * t.speed)).clamp(0.15, 1.0);
        }
        Lead {
            vel: (self.goal - was.at).normalize_or(was.vel) * pace,
            alarm,
            ..*was
        }
    }

    /// As high or low at (x, z) of `to` as they'd like to be, if they can go
    /// there from `from`.
    fn wander(
        &self,
        look: &Look,
        rng: &mut Rng,
        now: Now,
        from: DVec3,
        to: DVec3,
    ) -> Option<DVec3> {
        let t = self.kind.swims()?;
        let (bottom, top) = room::column(look, to)?;
        let (lo, hi) = (bottom + t.high.0, (bottom + t.high.1).min(top));
        let (lo, hi) = if !self.held.is_empty() {
            // (Whoever holds on, over its back, has to breathe.)
            (top - 8.0, top)
        } else if now.night() && self.kind.rises() {
            ((top - 260.0).max(lo), top)
        } else {
            (lo, hi)
        };
        let y = lo.min(top) + (hi - lo).max(0.0) * rng.unit();
        let to = to.with_y(y.max(bottom + t.body));
        (top > bottom + 2.0 * t.body && room::open(look, from, to, t.body)).then_some(to)
    }

    /// Stopped by what's in the way, they're a little way off first, any way
    /// that's clear: all that's further may be behind that.
    fn way_out(&self, look: &Look, rng: &mut Rng, was: &Lead) -> Option<DVec3> {
        let tries = if was.vel == DVec3::ZERO { 8 } else { 0 };
        (0..tries).find_map(|_| {
            let up = DVec3::Y * rng.range(-60.0, 60.0);
            let to = was.at + rng.way() * rng.range(30.0, 160.0) + up;
            self.fits(look, was.at, to)
        })
    }

    /// How far `at` is under where those that are held on to swim, if it is.
    fn under(&self, look: &Look, at: DVec3) -> Option<f64> {
        let (_, top) = room::column(look, at)?;
        Some(top - 8.0 - at.y).filter(|deep| *deep > 4.0)
    }

    /// `to`, no deeper or higher than the water there is, if they can go there.
    fn fits(&self, look: &Look, from: DVec3, to: DVec3) -> Option<DVec3> {
        let body = self.kind.swims()?.body;
        let (lo, hi) = room::column(look, to)?;
        let to = to.with_y(to.y.min(hi).max(lo + body));
        (to.y <= hi && room::open(look, from, to, body)).then_some(to)
    }

    /// From `was` on for `long` ticks, turning to go as `next` says: where
    /// they are then, and what room there is.
    fn step(&self, look: &Look, was: &Lead, next: &Lead, long: u64) -> Lead {
        let t = self.kind.swims().expect("it swims");
        let secs = long as f64 / TICK_HZ as f64;
        let pace = next.vel.length();
        let to = next.vel.normalize_or(DVec3::X);
        let way = was.vel.normalize_or(to);
        // Turning slowly, however sudden the thought; or, where that leads
        // into something, more sharply, slower, or not at all.
        let turn = (if next.alarm > 0.1 || self.hunt.is_some() {
            4.0
        } else {
            1.3
        } * secs)
            .min(3.0);
        let smooth = (way + to * turn).normalize_or(to);
        for (way, pace) in [(smooth, pace), (to, 0.7 * pace), (to, 0.3 * pace)] {
            let vel = way * pace;
            let at = was.at + 0.5 * (was.vel + vel) * secs;
            let Some((lo, hi)) = room::column(look, at) else {
                continue;
            };
            let at = at.with_y(at.y.min(hi).max(lo + t.body));
            if !room::open(look, was.at, at, 0.5 * t.body) {
                continue;
            }
            if let Some(r) = room::round(look, at, t.body, self.sees()) {
                return Lead {
                    at,
                    vel,
                    clear: r.clear,
                    // (Held, none hangs far below the others: it may be the
                    // one that somebody wants to breathe on.)
                    down: if self.held.is_empty() {
                        r.down
                    } else {
                        r.down.min(16.0)
                    },
                    up: r.up,
                    alarm: next.alarm,
                };
            }
        }
        Lead {
            vel: DVec3::ZERO,
            alarm: next.alarm,
            ..*was
        }
    }
}
