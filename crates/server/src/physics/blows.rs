//! Blows: what bodies hit, and how hard, noticed by how suddenly they
//! change course. Gravity, motors and water never do that within a step.

use glam::{DQuat, DVec3, Vec3};
use rapier3d::prelude::*;

use super::BodyId;
use super::units::{Origin, gv};
use super::yard::Yard;

/// A change of course of less than this within a substep (metres a second)
/// isn't a blow: landing from a hop, or driving up a kerb.
const GENTLE: f32 = 3.0;

/// How something moved: its middle of mass at `at` (units), `speed` (metres
/// a second) and turning (radians a second).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub at: DVec3,
    pub speed: Vec3,
    pub spin: Vec3,
}

impl Motion {
    pub fn of(b: &RigidBody, origin: Origin) -> Self {
        Self {
            at: origin.from(b.center_of_mass()),
            speed: gv(b.linvel()),
            spin: gv(b.angvel()),
        }
    }

    /// How fast (metres a second) a point of it at `p` (units) went.
    pub fn speed_at(&self, p: DVec3) -> Vec3 {
        let arm = ((p - self.at) / super::units::UNITS_PER_METRE).as_vec3();
        self.speed + self.spin.cross(arm)
    }
}

/// A body hit something, or was hit.
#[derive(Clone, Debug)]
pub struct Blow {
    pub body: BodyId,
    /// How much the part that was hit changed course (metres a second).
    pub force: f32,
    pub before: Motion,
    pub after: Motion,
    /// How it was turned then, and where its centre was.
    pub pose: (DVec3, DQuat),
    /// Where it was hit, as it was built: from its centre (units).
    pub points: Vec<DVec3>,
    /// Where it hit the world (units, just inside of what it hit).
    pub ground: Vec<DVec3>,
    pub mass: f32,
}

impl Blow {
    /// How much the part of it `p` (units) from its centre, as it was built,
    /// changed course (metres a second).
    pub fn change_at(&self, p: DVec3) -> f32 {
        let at = self.pose.0 + self.pose.1 * p;
        (self.after.speed_at(at) - self.before.speed_at(at)).length()
    }

    /// How much of it went into breaking things (joules).
    pub fn lost(&self) -> f32 {
        self.force * self.force * self.mass / 2.0
    }
}

impl Yard {
    /// How everything that could be hit moves, before a substep.
    pub fn courses(&self) -> Vec<(BodyId, Motion)> {
        (self.bodies.iter())
            .filter(|(_, b)| !b.held)
            .map(|(&id, b)| (id, &self.rapier.bodies[b.handle]))
            .filter(|(_, b)| b.is_dynamic() && !b.is_sleeping())
            .map(|(id, b)| (id, Motion::of(b, self.origin)))
            .collect()
    }

    /// The blows of the substep since `before`: of each body, the hardest
    /// of a tick is kept.
    pub fn feel_blows(&mut self, before: Vec<(BodyId, Motion)>) {
        for (id, before) in before {
            let loose = &self.bodies[&id];
            let body = &self.rapier.bodies[loose.handle];
            let after = Motion::of(body, self.origin);
            let turned = (after.spin - before.spin).length();
            let reach = (loose.reach / super::units::UNITS_PER_METRE) as f32;
            if (after.speed - before.speed).length() + turned * reach < GENTLE {
                continue;
            }
            let Some(blow) = self.look_at_blow(id, before, after) else {
                continue;
            };
            match self.blows.iter_mut().find(|b| b.body == id) {
                Some(b) if b.force >= blow.force => {}
                Some(b) => *b = blow,
                None => self.blows.push(blow),
            }
        }
    }

    fn look_at_blow(&self, id: BodyId, before: Motion, after: Motion) -> Option<Blow> {
        let world = &self.rapier;
        let handle = self.bodies[&id].handle;
        let body = &world.bodies[handle];
        let (centre, rot) = self.origin.pose_of(body);
        let mut blow = Blow {
            body: id,
            force: 0.0,
            before,
            after,
            pose: (centre, rot),
            points: Vec::new(),
            ground: Vec::new(),
            mass: body.mass(),
        };
        for &c in body.colliders() {
            for pair in world.narrow_phase.contact_pairs_with(c) {
                let first = pair.collider1 == c;
                let other = if first {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let into_world = world.colliders[other].parent().is_none();
                let pose = world.colliders[pair.collider1].position();
                for m in pair.manifolds() {
                    // From the body, into what it hit.
                    let out = gv(m.data.normal) * if first { 1.0 } else { -1.0 };
                    for p in m.points.iter().filter(|p| p.data.impulse > 0.0) {
                        let at = self.origin.from(pose.transform_point(p.local_p1));
                        let change = after.speed_at(at) - before.speed_at(at);
                        blow.force = blow.force.max(change.length());
                        blow.points.push(rot.inverse() * (at - centre));
                        if into_world {
                            blow.ground.push(at + out.as_dvec3() * 2.0);
                        }
                    }
                }
            }
        }
        (blow.force >= GENTLE).then_some(blow)
    }
}
