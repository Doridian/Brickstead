//! What vehicles drive on (§5.5): each tick it's looked what's under every
//! wheel of those being driven, and every so often whether it rains there, for
//! how well they hold (`physics::Drive`, `common::footing`).

use brickstead_common::footing::{self, Footing, Ground};
use brickstead_worldgen::{realms, weather};
use glam::DVec3;

use crate::{Server, TICK_HZ};

/// How often it's looked at the sky (ticks).
const EVERY: u64 = TICK_HZ as u64;
/// How far up a roof keeps the rain off (units), and how far under a wheel the
/// ground may be.
const ROOF: f64 = 2000.0;
const UNDER: f64 = 12.0;

/// How the ground is about something driven.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Weathered {
    /// How wet it is, and how much fresh snow lies there, 0 to 1.
    pub wet: f64,
    pub snow: f64,
    /// The tick that was worked out.
    at: u64,
}

impl Server {
    pub(crate) fn feel_the_road(&mut self) {
        for k in 0..self.constructs.len() {
            let c = &self.constructs[k];
            if c.ride.is_none() {
                self.constructs[k].weathered = None;
                continue;
            }
            let wheels = self.physics.wheels(c.body);
            if wheels.is_empty() || self.physics.asleep(c.body) {
                continue;
            }
            let then = c.weathered;
            let here = match then {
                Some(w) if self.ticks < w.at + EVERY => w,
                _ => self.weathered(self.physics.pose(c.body).0, then),
            };
            let on: Vec<Footing> = wheels.iter().map(|&p| self.footing(p, &here)).collect();
            let c = &mut self.constructs[k];
            c.weathered = Some(here);
            self.physics.stand_on(c.body, on);
        }
    }

    /// How the ground at `at` is by the weather, if it was as `then`.
    pub(crate) fn weathered(&self, at: DVec3, then: Option<Weathered>) -> Weathered {
        let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
        let rain = weather::at(self.seed, at.x, at.z, secs, forced).rain * realms::weather(at.y);
        let roof = || {
            // (From over its own height, as it isn't in the world.)
            let up = self.world.raycast(&self.reg, at, DVec3::Y, ROOF);
            up.is_some()
        };
        let rain = if rain > 0.0 && roof() { 0.0 } else { rain };
        let snow = match rain > 0.0 {
            true => weather::snow(self.seed, at, &self.year(), forced),
            false => 0.0,
        };
        let dt = then.map_or(0.0, |w| (self.ticks - w.at) as f64 / TICK_HZ as f64);
        let soak = |was: Option<f64>, falls: f32| footing::soaked(was, falls as f64, dt);
        Weathered {
            wet: soak(then.map(|w| w.wet), rain * (1.0 - snow)),
            snow: soak(then.map(|w| w.snow), rain * snow),
            at: self.ticks,
        }
    }

    /// What a wheel whose bottom is at `p` has under it.
    fn footing(&self, p: DVec3, here: &Weathered) -> Footing {
        let from = p + DVec3::Y * 2.0;
        let firm = |b: &brickstead_common::world::Brick| !self.is_soft(b);
        let hit = (self.world).raycast_by(&self.reg, from, DVec3::NEG_Y, UNDER, firm);
        let ground =
            (hit.and_then(|h| self.world.get(h.brick))).map_or(Ground::Firm, |b| Ground::of(&b));
        ground.footing(here.wet as f32).snowed_on(here.snow as f32)
    }
}
