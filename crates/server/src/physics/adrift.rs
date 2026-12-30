//! Out in space, where nothing weighs anything (`realms::space`): bodies
//! drift there, and what's got jets or wings turns the way it's steered. All
//! of it comes on little by little, as they weigh less.

use brickstead_worldgen::realms::space;
use glam::{DVec3, Vec3};
use rapier3d::prelude::*;

use super::drive::Driver;
use super::units::{gv, rv};
use super::yard::Yard;

/// How fast it turns its nose up or down (rad/s), how soon it's level again
/// across, and how soon it stops turning by itself.
const NOSE: f32 = 0.8;
const LEVEL: f32 = 1.5;
const STEADY: f32 = 1.2;
/// How much of its speed it loses a second: with nothing at all to slow it,
/// nobody would ever get it to stop beside a rock.
const DRAG: f32 = 0.1;

/// How much things weigh at height `y`, of what they do on the ground.
pub fn weight(y: f64) -> f32 {
    space::weight(y) as f32
}

impl Yard {
    /// Have each body weigh what it does where it is.
    pub(super) fn weigh(&mut self) {
        for loose in self.bodies.values() {
            let b = &mut self.rapier.bodies[loose.handle];
            if b.is_sleeping() {
                continue;
            }
            let w = weight(self.origin.pose_of(b).0.y);
            if w != b.gravity_scale() {
                b.set_gravity_scale(w, false);
            }
        }
    }

    /// How much driven body `h` weighs, of what it does on the ground.
    pub(super) fn weighs(&self, h: RigidBodyHandle) -> f32 {
        weight(self.origin.pose_of(&self.rapier.bodies[h]).0.y)
    }

    /// Slow driven body `h` as in space, as far as its weight's gone, and if it
    /// has jets or wings steer it so: the stick turns its nose all the way up
    /// or down. The rest is as it's steered in the air already.
    pub(super) fn coast(&mut self, h: RigidBodyHandle, d: &Driver) {
        let light = 1.0 - self.weighs(h);
        if light <= 0.0 {
            return;
        }
        let steers = !d.drive.jets.is_empty() || d.drive.wing > 0.0;
        let b = &mut self.rapier.bodies[h];
        let (_, rot) = self.origin.pose_of(b);
        let ahead = (rot * d.forward).as_vec3();
        let up = (rot * DVec3::Y).as_vec3();
        let right = ahead.cross(up).normalize_or(Vec3::X);
        let dt = self.rapier.integration_parameters.dt;
        let still = 1.0 - (STEADY * dt).min(1.0);
        let turn = gv(b.angvel()).dot(up) * still;
        // (Not over its back, where left would be right.)
        let steep = ahead.y * d.drive.stick.signum() > 0.94;
        let nose = if steep { 0.0 } else { NOSE * d.drive.stick };
        let spin = match steers {
            true => up * turn + right * nose + ahead * (right.y * LEVEL),
            false => gv(b.angvel()) * still,
        };
        b.set_angvel(rv(gv(b.angvel()).lerp(spin, light)), true);
        // (Rotors keep the speed they're asked for: having to push against this,
        // any that's off its middle would slowly turn it over.)
        let rotors = (d.drive.propellers.iter()).any(|p| p.push > 0.0 && p.axis.y.abs() > 0.7);
        let v = gv(b.linvel());
        let slows = if rotors { v - up * v.dot(up) } else { v };
        b.add_force(rv(slows * (-DRAG * light * b.mass())), true);
    }
}
