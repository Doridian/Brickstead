//! Moving a box through bricks: swept, one axis at a time, against the
//! bricks' occupancy boxes. Used for walking.

use glam::{DVec3, I64Vec3};
use superbrick_common::lattice::WorldBox;

use crate::terrain::Terrain;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: DVec3,
    pub max: DVec3,
}

impl Aabb {
    pub fn intersects(self, b: WorldBox) -> bool {
        let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
        self.min.cmplt(max).all() && min.cmplt(self.max).all()
    }

    pub fn translate(self, d: DVec3) -> Self {
        Self {
            min: self.min + d,
            max: self.max + d,
        }
    }
}

/// Whether `b` is in water.
pub fn wet(terrain: &Terrain, b: Aabb) -> bool {
    let region = WorldBox {
        min: b.min.floor().as_i64vec3(),
        max: b.max.ceil().as_i64vec3(),
    };
    let mut wet = false;
    terrain.water_boxes(region, |w| wet |= b.intersects(w));
    wet
}

/// Move `b` by up to `delta`: vertically first, then along x and z, each
/// stopped by the first brick in the way. Returns how far it moved and on
/// which axes it was stopped. Boxes it already overlaps don't stop it, so
/// it can always get out of a brick placed on it.
pub fn sweep(terrain: &Terrain, b: Aabb, delta: DVec3) -> (DVec3, [bool; 3]) {
    let mut b = b;
    let mut moved = DVec3::ZERO;
    let mut blocked = [false; 3];
    for axis in [1, 0, 2] {
        let want = delta[axis];
        if want == 0.0 {
            continue;
        }
        let mut step = DVec3::ZERO;
        step[axis] = want;
        let reach = b.translate(step);
        let region = WorldBox {
            min: b.min.min(reach.min).floor().as_i64vec3() - I64Vec3::ONE,
            max: b.max.max(reach.max).ceil().as_i64vec3() + I64Vec3::ONE,
        };
        let mut d = want;
        terrain.solid_boxes(region, |o| {
            let (omin, omax) = (o.min.as_dvec3(), o.max.as_dvec3());
            // Only boxes overlapping on the other two axes can stop us.
            let across = (0..3)
                .filter(|&a| a != axis)
                .all(|a| omin[a] < b.max[a] && b.min[a] < omax[a]);
            if !across {
                return;
            }
            const EPS: f64 = 1e-6;
            if want > 0.0 && omin[axis] >= b.max[axis] - EPS {
                d = d.min(omin[axis] - b.max[axis]);
            } else if want < 0.0 && omax[axis] <= b.min[axis] + EPS {
                d = d.max(omax[axis] - b.min[axis]);
            }
        });
        if d != want {
            blocked[axis] = true;
        }
        b.min[axis] += d;
        b.max[axis] += d;
        moved[axis] = d;
    }
    (moved, blocked)
}
