//! Rapier's metres and vectors, and ours.

use glam::{DQuat, DVec3, Quat, Vec3};
use rapier3d::prelude::*;
use superbrick_common::lattice::WorldBox;

pub const UNITS_PER_METRE: f64 = 100.0;
pub const STUD: i64 = superbrick_common::lattice::UNITS_PER_STUD as i64;

pub fn to_r(v: DVec3) -> rapier3d::math::Vector {
    let v = (v / UNITS_PER_METRE).as_vec3();
    rapier3d::math::Vector::new(v.x, v.y, v.z)
}

/// A direction (not a length: unscaled) as Rapier's.
pub fn rv(v: Vec3) -> rapier3d::math::Vector {
    rapier3d::math::Vector::new(v.x, v.y, v.z)
}

/// Rapier's vector as ours, as is (metres, or a direction).
pub fn gv(v: rapier3d::math::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub fn from_r(v: rapier3d::math::Vector) -> DVec3 {
    Vec3::new(v.x, v.y, v.z).as_dvec3() * UNITS_PER_METRE
}

/// Where body `b`'s centre is (units) and its rotation.
pub fn pose_of(b: &RigidBody) -> (DVec3, DQuat) {
    let q = *b.rotation();
    (
        from_r(b.translation()),
        Quat::from_xyzw(q.x, q.y, q.z, q.w).as_dquat(),
    )
}

/// Half extents (metres) and centre (units) of a box.
pub fn extents(b: WorldBox) -> (Vec3, DVec3) {
    let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
    (
        ((max - min) / (2.0 * UNITS_PER_METRE)).as_vec3(),
        (min + max) / 2.0,
    )
}
