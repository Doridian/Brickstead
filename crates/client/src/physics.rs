//! Moving a box through bricks: swept, one axis at a time, against the
//! bricks' occupancy boxes. Used for walking.

use glam::{DVec3, I64Vec3};
use superbrick_common::lattice::WorldBox;
use superbrick_common::water::Fluid;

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
    fluid(terrain, b) == Some(Fluid::Water)
}

/// The fluid `b` is in, if it is in one.
pub fn fluid(terrain: &Terrain, b: Aabb) -> Option<Fluid> {
    let region = WorldBox {
        min: b.min.floor().as_i64vec3(),
        max: b.max.ceil().as_i64vec3(),
    };
    let mut found = None;
    terrain.fluid_boxes(region, |w, f| {
        if b.intersects(w) {
            found = Some(f);
        }
    });
    found
}

/// Move `b` by up to `delta`: vertically first, then along x and z, each
/// stopped by the first brick in the way, the world's or a loose
/// construct's. Returns how far it moved and on which axes it was stopped.
/// Boxes it already overlaps don't stop it, so it can always get out of a
/// brick placed on it.
pub fn sweep(terrain: &Terrain, b: Aabb, delta: DVec3) -> (DVec3, [bool; 3]) {
    let (moved, blocked, _) = sweep_by(terrain, b, delta);
    (moved, blocked)
}

/// As [`sweep`], and which construct stopped it across (along x or z), if
/// one did.
pub fn sweep_by(terrain: &Terrain, b: Aabb, delta: DVec3) -> (DVec3, [bool; 3], Option<u32>) {
    let mut b = b;
    let mut moved = DVec3::ZERO;
    let mut blocked = [false; 3];
    let mut by = None;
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
        // How far a box lets it go (as far as it wants, if it's not in
        // the way).
        let allows = |omin: DVec3, omax: DVec3| -> f64 {
            // Only boxes overlapping on the other two axes can stop us.
            let across = (0..3)
                .filter(|&a| a != axis)
                .all(|a| omin[a] < b.max[a] && b.min[a] < omax[a]);
            const EPS: f64 = 1e-6;
            if !across {
                want
            } else if want > 0.0 && omin[axis] >= b.max[axis] - EPS {
                want.min(omin[axis] - b.max[axis])
            } else if want < 0.0 && omax[axis] <= b.min[axis] + EPS {
                want.max(omax[axis] - b.min[axis])
            } else {
                want
            }
        };
        // Nearer along the way it's going.
        let nearer = |a: f64, b: f64| if want > 0.0 { a < b } else { a > b };
        terrain.solid_boxes(region, |o| {
            let a = allows(o.min.as_dvec3(), o.max.as_dvec3());
            if nearer(a, d) {
                d = a;
            }
        });
        let mut loose = (want, None);
        terrain.construct_boxes(
            region.min.as_dvec3(),
            region.max.as_dvec3(),
            |id, omin, omax| {
                let a = allows(omin, omax);
                if nearer(a, loose.0) {
                    loose = (a, Some(id));
                }
            },
        );
        // A construct stopping it across at least as soon as the world does
        // is what it walked into.
        if loose.1.is_some() && !nearer(d, loose.0) {
            d = loose.0;
            if axis != 1 {
                by = loose.1;
            }
        }
        if d != want {
            blocked[axis] = true;
        }
        b.min[axis] += d;
        b.max[axis] += d;
        moved[axis] = d;
    }
    (moved, blocked, by)
}

#[cfg(test)]
mod tests {
    use glam::I64Vec3;
    use superbrick_common::colour;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::protocol::{ServerMsg, WireBrick};
    use superbrick_common::shape::BrickKind;
    use superbrick_common::world::Brick;

    use super::*;

    /// A loose 2 × 2 brick stops a box walked into it, and says which
    /// construct it was; turned a quarter round, it still does, where it
    /// lies now.
    #[test]
    fn constructs_stop_what_walks_into_them() {
        let mut t = Terrain::new(1);
        let brick = Brick {
            kind: BrickKind {
                shape: t.registry().by_name("brick_2x2").unwrap(),
                colour: colour::RED,
            },
            pos: I64Vec3::new(0, 1000, 0),
            orient: Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        };
        t.handle(
            ServerMsg::ConstructSpawn {
                id: 7,
                bricks: vec![WireBrick::new(&brick)],
                centre: [10, 1006, 10],
                cables: Vec::new(),
            },
            &mut |_| {},
        );
        let body = Aabb {
            min: DVec3::new(-40.0, 1000.0, 5.0),
            max: DVec3::new(-30.0, 1010.0, 15.0),
        };
        let (moved, blocked, by) = sweep_by(&t, body, DVec3::new(100.0, 0.0, 0.0));
        assert!((moved.x - 30.0).abs() < 1e-6, "{moved}");
        assert!(blocked[0]);
        assert_eq!(by, Some(7));
        // Moved 50 along +x: it stops the box that much later.
        t.handle(
            ServerMsg::ConstructMove {
                id: 7,
                offset: DVec3::new(50.0, 0.0, 0.0),
                rot: glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array(),
            },
            &mut |_| {},
        );
        let (moved, _, by) = sweep_by(&t, body, DVec3::new(200.0, 0.0, 0.0));
        assert!((moved.x - 80.0).abs() < 1e-3, "{moved}");
        assert_eq!(by, Some(7));
        // Nothing else stops it.
        let (moved, _, by) = sweep_by(&t, body.translate(DVec3::Y * 100.0), DVec3::X * 200.0);
        assert_eq!((moved.x, by), (200.0, None));
    }
}
