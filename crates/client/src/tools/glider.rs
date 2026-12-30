//! A glider: spread in the air, it turns falling into going forward. Look
//! down and it goes faster, up and it climbs as long as its speed lasts.
//! It doesn't go where one looks at once: it banks and comes round after
//! that, wider the faster it is, and pays for it in speed. The view is held
//! near its nose, so there's no spinning on the spot.
//!
//! It goes with the air it's in (`worldgen::weather::lift`): up where that
//! rises, along with the wind, and about where it's rough.

use std::f64::consts::{PI, TAU};

use glam::{DQuat, DVec3};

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
/// How soon it goes where its nose points (times a second).
const FOLLOW: f64 = 4.0;
/// Banked as far as it goes (radians), what pulls it round (units a second,
/// each second), and how fast it comes round at most (radians a second).
const BANK: f64 = 0.85;
const PULL: f64 = 380.0;
const ROUND: f64 = 1.4;
/// How far it banks for being so far off, and how soon (times a second).
const BANKS: f64 = 1.8;
const ROLLS: f64 = 3.0;
/// How fast its nose goes up or down at most, and how soon.
const NOD: f64 = 1.1;
const NODS: f64 = 2.5;
/// What it loses of its speed by coming round or pulling up by a radian,
/// and how much faster it sinks banked over.
const BLEED: f64 = 0.4;
const SLIPS: f64 = 70.0;
/// How far the view may be ahead of its nose, to the side and up or down
/// (radians), how heavy the mouse is, and how soon the view's brought back
/// if it's further off than that (times a second).
const LEAD: [f64; 2] = [0.65, 0.5];
const HEAVY: f64 = 0.4;
const BACK: f64 = 3.0;
/// How much of the wind takes it along, and of what rises: enough to feel,
/// but it can still go against it. How soon it does (times a second).
const TAKES: f64 = 0.5;
const LIFTS: f64 = 1.0;
const FEELS: f64 = 1.6;
/// And how fast at most, whatever the storm (units a second).
const THROWN: f64 = 1300.0;
/// How much of its bank the view tips over by.
pub(super) const ROLL: f64 = 0.28;

/// `a` as an angle from -π to π.
fn wrapped(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

pub struct Glide {
    /// Through the air, not over the ground.
    velocity: DVec3,
    /// How the air it's in moves, as it has come to feel that.
    air: DVec3,
    /// Which way its nose points: about +Y, 0 along -Z, and up.
    pub(super) yaw: f64,
    pitch: f64,
    /// How far it's tipped over to the left (radians).
    pub(super) bank: f64,
}

impl Glide {
    /// How loud the air is going by, 0 to 1.
    pub fn rush(&self) -> f32 {
        (self.velocity.length() / MOST).powf(1.5).min(1.0) as f32
    }

    /// How loud it is where it's going up with the air, 0 to 1.
    pub fn lifted(&self) -> f32 {
        ((self.air.y - 25.0) / 300.0).clamp(0.0, 1.0).sqrt() as f32
    }

    /// Spread by someone going at `velocity` and looking along `look`.
    fn new(velocity: DVec3, look: DVec3) -> Self {
        // It starts off the way they're going already, if they are.
        let level = velocity.with_y(0.0);
        let way = if level.length() > 60.0 { level } else { look };
        Self {
            velocity,
            air: DVec3::ZERO,
            yaw: (-way.x).atan2(-way.z),
            pitch: look.y.clamp(-0.9, 0.7).asin(),
            bank: 0.0,
        }
    }

    /// How it's turned, flying along -Z.
    pub(super) fn turned(&self) -> DQuat {
        DQuat::from_rotation_y(self.yaw)
            * DQuat::from_rotation_x(self.pitch)
            * DQuat::from_rotation_z(self.bank)
    }

    /// How far a view along `yaw` and `pitch` is from its nose.
    fn off(&self, yaw: f32, pitch: f32) -> [f64; 2] {
        [wrapped(yaw as f64 - self.yaw), pitch as f64 - self.pitch]
    }

    pub(super) fn dampened(&self, yaw: f32, pitch: f32, left: f32, up: f32) -> (f32, f32) {
        let off = self.off(yaw, pitch);
        let turn = |k: usize, by: f32| {
            let by = by as f64 * HEAVY;
            // Away from the nose it gets heavier still, till it stops.
            let most = LEAD[k].max(off[k].abs());
            let away = if by * off[k] > 0.0 {
                by * (1.0 - off[k].abs() / LEAD[k]).max(0.0)
            } else {
                by
            };
            ((off[k] + away).clamp(-most, most) - off[k]) as f32
        };
        (turn(0, left), turn(1, up))
    }

    /// How far such a view is drawn back before the nose in `dt`, if it's
    /// too far off.
    pub(super) fn draws(&self, yaw: f32, pitch: f32, dt: f64) -> (f64, f64) {
        let off = self.off(yaw, pitch);
        let back = |k: usize| {
            let over = (off[k].abs() - LEAD[k]).max(0.0) * off[k].signum();
            -over * (1.0 - (-dt * BACK).exp())
        };
        (back(0), back(1))
    }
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
        // (Where things weigh less there's less air, too: with none, it only
        // goes on as it went.)
        let air = crate::camera::weight(body.at.min.y);
        let wet = physics::fluid(t, body.at).is_some();
        let Some(g) = &mut self.glide else {
            if pressed && !body.on_ground && !wet && air > 0.05 {
                let v = went.with_y(0.0) + DVec3::Y * body.fall;
                self.glide = Some(Glide::new(v, wants.look));
                self.momentum = DVec3::ZERO;
                self.sounds.push((Sound::Wing, 1.0));
                return true;
            }
            return false;
        };
        let mut v = g.velocity;
        let done = |gear: &mut Self, body: &mut Body, v: DVec3| {
            gear.glide = None;
            gear.momentum = v.with_y(0.0).clamp_length_max(MOST);
            body.fall = v.y;
            gear.sounds.push((Sound::Fold, 0.6));
        };
        if pressed || wants.jump || wet {
            done(self, body, v);
            return false;
        }
        let mut speed = v.length();
        // Over to the side they look, and round as far as that takes it:
        // slower the faster it goes, and hardly with no air under it.
        let level = wants.level();
        let off = wrapped((-level.x).atan2(-level.z) - g.yaw);
        ease(&mut g.bank, (off * BANKS).clamp(-BANK, BANK), ROLLS, dt);
        let most = (PULL / speed.max(1.0)).min(ROUND) * (speed / STALL).min(1.0);
        let round = air * most * g.bank.sin() / BANK.sin();
        g.yaw = wrapped(g.yaw + round * dt);
        // Up and down likewise: never straight up or down.
        let to = wants.look.y.clamp(-0.9, 0.7).asin();
        let nod = ((to - g.pitch) * NODS).clamp(-NOD, NOD) * (speed / STALL).clamp(0.3, 1.0);
        let nod = nod * air;
        g.pitch += nod * dt;
        let pitch = g.pitch.sin();
        let nose = DVec3::new(-g.yaw.sin(), 0.0, -g.yaw.cos()) * g.pitch.cos() + DVec3::Y * pitch;
        // Falling on the wing gives it speed, whichever way it fell; being
        // pulled round takes some.
        speed += (-pitch * DIVE + (LEVEL - speed) * DRAG) * air * dt;
        speed *= (-(round.abs() + nod.max(0.0)) * BLEED * dt).exp();
        speed = speed.clamp(0.0, MOST);
        let slow = ((STALL - speed) / STALL).max(0.0);
        let sink = SINK + (MUSH - SINK) * slow + SLIPS * (1.0 - g.bank.cos());
        let want = nose * speed - DVec3::Y * sink;
        ease(&mut v, want, FOLLOW * air, dt);
        let air = self.air * DVec3::new(TAKES, LIFTS, TAKES);
        ease(&mut g.air, air.clamp_length_max(THROWN), FEELS, dt);
        // Rough air throws it over to one side and the other.
        let rough = (g.air.length() - 350.0).max(0.0) / 900.0;
        g.bank += rough * 2.2 * dt * (g.air.x * 0.011 + g.yaw * 3.0 + g.pitch * 7.0).sin();
        let (moved, blocked) = physics::sweep(t, body.at, (v + g.air) * dt);
        body.at = body.at.translate(moved);
        for a in 0..3 {
            if blocked[a] {
                v[a] = 0.0;
                g.air[a] = 0.0;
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
