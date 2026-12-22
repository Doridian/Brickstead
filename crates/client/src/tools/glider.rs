//! A glider: spread in the air, it turns falling into going forward. Look
//! down and it goes faster, up and it climbs as long as its speed lasts;
//! where one looks is where it goes, a little later.

use glam::DVec3;

use super::{Body, Gear, Wants, ease};
use crate::physics;
use crate::sound::Sound;
use crate::terrain::Terrain;

/// Its speed flying level, how much of the difference from that the air
/// makes up a second, and how much looking down adds (units a second,
/// each second).
const LEVEL: f64 = 270.0;
const DRAG: f64 = 0.9;
const DIVE: f64 = 750.0;
const MOST: f64 = 1100.0;
/// How fast it sinks whatever it does; slower than `STALL` it sinks more,
/// up to `MUSH`.
const SINK: f64 = 45.0;
const STALL: f64 = 150.0;
const MUSH: f64 = 260.0;
/// How soon it goes where it's pointed, and what it takes to spread it
/// (times a second).
const TURN: f64 = 2.6;

pub struct Glide {
    velocity: DVec3,
}

impl Gear {
    /// One step with the glider.
    pub(super) fn glide_step(
        &mut self,
        t: &Terrain,
        body: &mut Body,
        wants: &Wants,
        went: DVec3,
        dt: f64,
    ) -> bool {
        let pressed = self.pressed[0];
        let wet = physics::fluid(t, body.at).is_some();
        let Some(g) = &mut self.glide else {
            if pressed && !body.on_ground && !wet {
                self.glide = Some(Glide {
                    velocity: went.with_y(0.0) + DVec3::Y * body.fall,
                });
                self.momentum = DVec3::ZERO;
                self.sounds.push((Sound::Wing, 1.0));
                return true;
            }
            return false;
        };
        let mut v = g.velocity;
        let done = |gear: &mut Self, body: &mut Body, v: DVec3| {
            gear.glide = None;
            gear.momentum = v.with_y(0.0);
            body.fall = v.y;
            gear.sounds.push((Sound::Wing, 0.6));
        };
        if pressed || wants.jump || wet {
            done(self, body, v);
            return false;
        }
        // Where it points: never straight up or down.
        let pitch = wants.look.y.clamp(-0.9, 0.7);
        let nose = wants.level() * (1.0 - pitch * pitch).sqrt() + DVec3::Y * pitch;
        // Falling on the wing gives it speed, whichever way it fell.
        let mut speed = v.length();
        speed += (-pitch * DIVE + (LEVEL - speed) * DRAG) * dt;
        speed = speed.clamp(0.0, MOST);
        let slow = ((STALL - speed) / STALL).max(0.0);
        let sink = SINK + (MUSH - SINK) * slow;
        let want = nose * speed - DVec3::Y * sink;
        ease(&mut v, want, TURN, dt);
        let (moved, blocked) = physics::sweep(t, body.at, v * dt);
        body.at = body.at.translate(moved);
        for a in 0..3 {
            if blocked[a] {
                v[a] = 0.0;
            }
        }
        g.velocity = v;
        body.fall = v.y;
        body.on_ground = blocked[1] && moved.y <= 0.0;
        ease(&mut self.sway, DVec3::ZERO, 8.0, dt);
        if body.on_ground {
            done(self, body, v);
        }
        true
    }

    /// How fast it glides, if it does.
    #[cfg(test)]
    pub(super) fn gliding(&self) -> Option<DVec3> {
        self.glide.as_ref().map(|g| g.velocity)
    }
}
