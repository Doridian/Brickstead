//! Rigid bodies for falling constructs, simulated with Rapier.
//!
//! Each construct is one dynamic body made of a cuboid per occupancy box
//! of its bricks. Bricks of the world near any body are mirrored as fixed
//! colliders, refreshed every tick. Rapier works in metres; one metre is
//! [`UNITS_PER_METRE`] lattice units (10 studs), which keeps bricks at a
//! size its default tolerances suit.

use std::collections::{HashMap, HashSet};

use glam::{DQuat, DVec3, I64Vec3, Quat, Vec3};
use rapier3d::prelude::*;
use superbrick_common::lattice::WorldBox;
use superbrick_common::protocol::ServerMsg;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::{Brick, BrickKey, World};

pub const UNITS_PER_METRE: f64 = 100.0;
/// Physics steps per server tick.
const SUBSTEPS: usize = 4;
/// Metres per second².
const GRAVITY: f32 = 20.0;
/// A body counts as still below these speeds (m/s, rad/s).
const STILL_SPEED: f32 = 0.05;
const STILL_SPIN: f32 = 0.1;

fn to_r(v: DVec3) -> rapier3d::math::Vector {
    let v = (v / UNITS_PER_METRE).as_vec3();
    rapier3d::math::Vector::new(v.x, v.y, v.z)
}

fn from_r(v: rapier3d::math::Vector) -> DVec3 {
    Vec3::new(v.x, v.y, v.z).as_dvec3() * UNITS_PER_METRE
}

pub struct Physics {
    world: PhysicsWorld,
    /// Fixed colliders mirroring world bricks.
    statics: HashMap<BrickKey, Vec<ColliderHandle>>,
}

impl Physics {
    pub fn new(tick_hz: u32) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = rapier3d::math::Vector::new(0.0, -GRAVITY, 0.0);
        world.integration_parameters.dt = 1.0 / (tick_hz as usize * SUBSTEPS) as f32;
        Self {
            world,
            statics: HashMap::new(),
        }
    }

    /// A body for `bricks`, whose pose is measured around `centre`, set
    /// spinning at `spin` (rad/s, world axes) and moving at `push` (units
    /// per second).
    pub fn add_body(
        &mut self,
        reg: &ShapeRegistry,
        bricks: &[Brick],
        centre: I64Vec3,
        spin: DVec3,
        push: DVec3,
    ) -> RigidBodyHandle {
        let s = spin.as_vec3();
        let body = RigidBodyBuilder::dynamic()
            .translation(to_r(centre.as_dvec3()))
            .angvel(rapier3d::math::Vector::new(s.x, s.y, s.z))
            .linvel(to_r(push))
            .angular_damping(0.8)
            .ccd_enabled(true);
        let handle = self.world.insert_body(body);
        for b in bricks {
            for (half, mid) in boxes(reg, b) {
                let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                    .translation(to_r(mid - centre.as_dvec3()))
                    .friction(1.0);
                self.world.insert_collider(collider, Some(handle));
            }
        }
        handle
    }

    pub fn remove_body(&mut self, h: RigidBodyHandle) {
        self.world.remove_body_with_colliders(h, true);
    }

    /// The body's pose: where `centre` has moved to, in units, and its
    /// rotation.
    pub fn pose(&self, h: RigidBodyHandle) -> (DVec3, DQuat) {
        let b = &self.world.bodies[h];
        let q = *b.rotation();
        (
            from_r(b.translation()),
            Quat::from_xyzw(q.x, q.y, q.z, q.w).as_dquat(),
        )
    }

    /// The message telling clients where construct `id` is now.
    pub fn motion(&self, id: u32, h: RigidBodyHandle, centre: I64Vec3) -> ServerMsg {
        let (moved, rot) = self.pose(h);
        ServerMsg::ConstructMove {
            id,
            offset: moved - centre.as_dvec3(),
            rot: rot.as_quat().to_array(),
        }
    }

    pub fn still(&self, h: RigidBodyHandle) -> bool {
        let b = &self.world.bodies[h];
        b.is_sleeping() || (b.linvel().length() < STILL_SPEED && b.angvel().length() < STILL_SPIN)
    }

    /// The body's bounds, in units.
    pub fn bounds(&self, h: RigidBodyHandle) -> WorldBox {
        let mut min = DVec3::INFINITY;
        let mut max = DVec3::NEG_INFINITY;
        for &c in self.world.bodies[h].colliders() {
            let aabb = self.world.colliders[c].compute_aabb();
            min = min.min(from_r(aabb.mins));
            max = max.max(from_r(aabb.maxs));
        }
        WorldBox {
            min: min.floor().as_i64vec3(),
            max: max.ceil().as_i64vec3(),
        }
    }

    /// Mirror the bricks of `world` that meet any of `regions` as fixed
    /// colliders, and drop the ones no region needs any more.
    pub fn sync_statics(&mut self, reg: &ShapeRegistry, world: &World, regions: &[WorldBox]) {
        if regions.is_empty() && self.statics.is_empty() {
            return;
        }
        let mut wanted = HashSet::new();
        for &region in regions {
            world.query(reg, region, |_, b| {
                let key = b.key();
                wanted.insert(key);
                if self.statics.contains_key(&key) {
                    return;
                }
                let handles = boxes(reg, &b)
                    .map(|(half, mid)| {
                        let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                            .translation(to_r(mid))
                            .friction(1.0);
                        self.world.insert_collider(collider, None)
                    })
                    .collect();
                self.statics.insert(key, handles);
            });
        }
        let stale: Vec<BrickKey> = self
            .statics
            .keys()
            .filter(|k| !wanted.contains(*k))
            .copied()
            .collect();
        for k in stale {
            for h in self.statics.remove(&k).unwrap_or_default() {
                self.world.remove_collider(h);
            }
        }
    }

    /// Advance one server tick.
    pub fn step(&mut self) {
        for _ in 0..SUBSTEPS {
            self.world.step();
        }
    }
}

/// Half extents (metres) and centre (units) of each occupancy box of `b`.
fn boxes<'a>(reg: &'a ShapeRegistry, b: &Brick) -> impl Iterator<Item = (Vec3, DVec3)> + 'a {
    let (pos, orient) = (b.pos, b.orient);
    reg.get(b.kind.shape)
        .into_iter()
        .flat_map(move |s| s.placed_boxes(orient))
        .map(move |bx| {
            let w = bx.to_world(pos);
            let (min, max) = (w.min.as_dvec3(), w.max.as_dvec3());
            (
                ((max - min) / (2.0 * UNITS_PER_METRE)).as_vec3(),
                (min + max) / 2.0,
            )
        })
}

#[cfg(test)]
mod tests {
    use superbrick_common::shape::{BrickKind, Colour};

    use super::*;

    #[test]
    fn a_spun_body_turns_the_right_way() {
        let reg = ShapeRegistry::builtin();
        let mut p = Physics::new(30);
        let b = Brick {
            kind: BrickKind {
                shape: reg.by_name("brick_2x2").unwrap(),
                colour: Colour(1),
            },
            pos: I64Vec3::new(0, 1000, 0),
            orient: Default::default(),
            flags: Default::default(),
        };
        let centre = I64Vec3::new(10, 1006, 10);
        // Spinning about -z: +y turns towards +x.
        let h = p.add_body(&reg, &[b], centre, DVec3::new(0.0, 0.0, -1.0), DVec3::ZERO);
        for _ in 0..10 {
            p.step();
        }
        let (_, rot) = p.pose(h);
        let up = rot * DVec3::Y;
        assert!(up.x > 0.2, "{up}");
    }
}
