//! Flying on wings (§5.5): jets push a driven body along, and what's thin
//! and flat about it holds it up once it's fast enough.

use glam::{DVec3, Vec3};
use rapier3d::prelude::*;

use super::GRAVITY;
use super::drive::{Driver, WHEEL_TRAVEL};
use super::units::{UNITS_PER_METRE, gv, rv, to_r};
use super::yard::Yard;

/// A jet engine on a driven vehicle: its middle and the way it pushes (its
/// own frame), and how hard it's run (1 full on, less than 0 backwards).
#[derive(Clone, Copy, Debug)]
pub struct JetDrive {
    pub at: DVec3,
    pub front: DVec3,
    pub level: f32,
}

/// How hard a jet pushes standing still (newtons), how much of that
/// backwards, and how fast it goes when it can't push any faster (m/s).
pub const JET_PUSH: f32 = 4.0;
const JET_BACK: f32 = 0.4;
pub const JET_SPEED: f32 = 24.0;
/// What a square metre of wing lifts at a metre a second (newtons); it goes
/// with the square of the speed. The showroom's jet comes off the ground at
/// about 7 m/s, half way down an airstrip.
pub const LIFT: f32 = 0.03;
/// How fast it climbs or dives at most, and sinks with no lift at all (m/s).
const CLIMB: f32 = 4.0;
const SINK: f32 = 6.0;
/// Under this share of its weight its wings don't hold it at all: it falls.
const STALL: f32 = 0.3;
/// Its drag along the way it faces and across (per second), so it goes where
/// it's turned to; how fast it turns at most (rad/s) and how soon it stops
/// that by itself; and how soon it climbs as it's asked.
const DRAG: f32 = 0.12;
const SLIP: f32 = 2.5;
const TURN: f32 = 1.2;
const STEADY: f32 = 1.2;
const SOON: f32 = 3.0;
/// How hard it brakes on its wheels, pushed down (m/s²).
const BRAKE: f32 = 5.0;
/// How far it leans into a turn and puts its nose up to climb.
const BANK: f32 = 0.45;
const NOSE: f32 = 0.7;

/// How many times over `wing` square metres carry `weight` (newtons) at
/// `speed` (m/s).
pub fn carries(wing: f32, weight: f32, speed: f32) -> f32 {
    LIFT * wing * speed.max(0.0).powi(2) / weight.max(1e-6)
}

/// The speed (m/s) at which they just do.
pub fn takeoff(wing: f32, weight: f32) -> f32 {
    (weight / (LIFT * wing).max(1e-6)).sqrt()
}

impl Yard {
    /// Its jets push driven body `h` where they are, less the faster it
    /// already goes that way.
    pub(super) fn jet(&mut self, h: RigidBodyHandle, d: &Driver) {
        let b = &mut self.rapier.bodies[h];
        let (_, rot) = self.origin.pose_of(b);
        for j in d.drive.jets.iter().filter(|j| j.level != 0.0) {
            let way = rv((rot * j.front).as_vec3()) * j.level.signum();
            let at = b.translation() + to_r(rot * j.at);
            let gone = (b.velocity_at_point(at).dot(way) / JET_SPEED).clamp(0.0, 1.0);
            let most = JET_PUSH * if j.level < 0.0 { JET_BACK } else { 1.0 };
            b.add_force_at_point(way * most * j.level.abs() * (1.0 - gone), at, true);
        }
    }

    /// A driven body with jets that's on the ground is braked by pushing its
    /// stick down: its wheels roll freely, and a landing strip is short.
    pub(super) fn brake(&mut self, h: RigidBodyHandle, d: &Driver) {
        if d.drive.jets.is_empty() || d.drive.stick >= 0.0 {
            return;
        }
        let b = &mut self.rapier.bodies[h];
        let v = gv(b.linvel()).with_y(0.0);
        // (No more than stops it.)
        let slows = -v.normalize_or_zero() * BRAKE.min(v.length() * 10.0);
        b.add_force(rv(slows * b.mass()), true);
    }

    /// How many times over its wings carry a driven body now, if they're
    /// what holds it up: it's off the ground, or fast enough and pulled up.
    pub(super) fn on_wings(&self, h: RigidBodyHandle, d: &Driver) -> Option<f32> {
        if d.drive.wing <= 0.0 {
            return None;
        }
        let b = &self.rapier.bodies[h];
        let (pos, rot) = self.origin.pose_of(b);
        let ahead = (rot * d.forward).as_vec3();
        let speed = gv(b.linvel()).dot(ahead);
        let carried = carries(d.drive.wing, b.mass() * GRAVITY, speed);
        if carried < STALL {
            return None;
        }
        if carried >= 1.0 && d.drive.stick > 0.0 {
            return Some(carried);
        }
        // What it stands on, and how far below that is when it does.
        let feet = (d.drive.wheels.iter()).map(|w| (w.at, w.radius + WHEEL_TRAVEL));
        let corners = d.drive.corners.iter().map(|&c| (c, d.drive.reach));
        let filter = QueryFilter::default().exclude_rigid_body(h);
        let down = rapier3d::math::Vector::new(0.0, -1.0, 0.0);
        let stands = feet.chain(corners).any(|(at, reach)| {
            let at = pos + rot * at;
            let ray = Ray::new(self.origin.to(at), down);
            let far = (reach / UNITS_PER_METRE) as f32;
            self.rapier.cast_ray(&ray, far, true, filter).is_some()
                || (self.pools.pool_at(at)).is_some_and(|p| at.y - (p.top as f64) < reach)
        });
        (!stands).then_some(carried)
    }

    /// The forces on a driven body its wings hold up, `carried` times over:
    /// level by itself, up and down as its stick says, and sinking as they
    /// carry less than all of it.
    pub(super) fn glide(&mut self, h: RigidBodyHandle, d: &Driver, carried: f32) {
        let b = &mut self.rapier.bodies[h];
        let (_, rot) = self.origin.pose_of(b);
        let mass = b.mass();
        let v = gv(b.linvel());
        let ahead = (rot * d.forward).as_vec3();
        let ahead = ahead.with_y(0.0).normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y);
        let spare = carried - 1.0;
        let want = if spare < 0.0 {
            SINK * spare + CLIMB * d.drive.stick.min(0.0)
        } else if d.drive.stick > 0.0 {
            CLIMB * d.drive.stick * (0.4 + spare).min(1.0)
        } else {
            CLIMB * d.drive.stick
        };
        let up = (GRAVITY + (want - v.y) * SOON).clamp(0.0, 2.5 * GRAVITY);
        let drag = -ahead * v.dot(ahead) * DRAG - right * v.dot(right) * SLIP;
        b.add_force(rv((drag + Vec3::Y * up) * mass), true);
        // Its engines turn it; it leans into that, nose up as it climbs.
        let dt = self.rapier.integration_parameters.dt;
        let turn = b.angvel().y * (1.0 - (STEADY * dt).min(1.0));
        let turn = turn.clamp(-TURN, TURN);
        let nose = NOSE * v.y / v.length().max(CLIMB);
        let level = (Vec3::Y - right * turn * BANK - ahead * nose).normalize();
        let tilt = (rot * DVec3::Y).as_vec3().cross(level) * SOON;
        b.set_angvel(rapier3d::math::Vector::new(tilt.x, turn, tilt.z), true);
    }
}
