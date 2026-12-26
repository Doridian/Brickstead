//! Rapier's metres and vectors, and ours.

use brickstead_common::lattice::WorldBox;
use glam::{DQuat, DVec3, Quat, Vec3};
use rapier3d::prelude::*;

pub const UNITS_PER_METRE: f64 = 100.0;
pub const STUD: i64 = brickstead_common::lattice::UNITS_PER_STUD as i64;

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

/// Where a Rapier world has its middle (units). Its numbers are too coarse
/// far out (100 km off, a stud's tenth part; 1000 km off, nothing slow moves
/// at all), so each has its own, by what's in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Origin(DVec3);

impl Origin {
    /// Near `p`, at a whole ten metres: those are the same to Rapier as to us.
    pub fn by(p: DVec3) -> Self {
        const STEP: f64 = 10.0 * UNITS_PER_METRE;
        Self((p / STEP).round() * STEP)
    }

    /// Point `p` of the world as Rapier has it, and back.
    pub fn to(self, p: DVec3) -> rapier3d::math::Vector {
        to_r(p - self.0)
    }

    pub fn from(self, p: rapier3d::math::Vector) -> DVec3 {
        from_r(p) + self.0
    }

    /// Where body `b`'s centre is (units) and its rotation.
    pub fn pose_of(self, b: &RigidBody) -> (DVec3, DQuat) {
        let q = *b.rotation();
        (
            self.from(b.translation()),
            Quat::from_xyzw(q.x, q.y, q.z, q.w).as_dquat(),
        )
    }

    /// How far `p` is from it.
    pub fn far(self, p: DVec3) -> f64 {
        p.distance(self.0)
    }

    /// What has to be added to a point as it is from here, to have it as it
    /// is from `other`.
    pub fn shift(self, other: Self) -> DVec3 {
        self.0 - other.0
    }
}

/// Half extents (metres) and centre (units) of a box.
pub fn extents(b: WorldBox) -> (Vec3, DVec3) {
    let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
    (
        ((max - min) / (2.0 * UNITS_PER_METRE)).as_vec3(),
        (min + max) / 2.0,
    )
}
