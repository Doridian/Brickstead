//! Big bodies a part at a time. The box round a tower that topples holds
//! mostly air, a hundred times what it goes through: asking for the world in
//! all of that took 70 ms of the tick a tower of 1000 bricks came loose in.
//! So what's long is cut into limbs, and each asks for what's round itself.

use brickstead_common::lattice::WorldBox;
use glam::{DMat3, DQuat, DVec3, I64Vec3};
use rapier3d::prelude::*;

use super::GRAVITY;
use super::rooms::{FURTHEST, at_rest};
use super::units::{Origin, UNITS_PER_METRE, from_r, gv};

/// A body longer than this (units) has limbs, no longer than this each.
const LONG: f64 = 400.0;
/// For how long each is given ground at the speed it's going (seconds).
const FOR: f64 = 0.1;
/// How far ahead (seconds) the world is made for them, looked at so many
/// times, and how far round (units).
const AHEAD: f64 = 1.5;
const LOOKS: usize = 6;
const ROUND: i64 = 160;

/// A box round part of a body: its middle, from the body's centre, and half
/// its size (units, the body's own frame).
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    mid: DVec3,
    half: DVec3,
}

/// The limbs of a body of these colliders, not yet put on it. None if it's
/// small enough to go as one.
pub fn of(colliders: &[Collider]) -> Vec<Limb> {
    let boxes: Vec<(DVec3, DVec3)> = (colliders.iter())
        .map(|c| c.compute_aabb())
        .map(|b| (from_r(b.mins), from_r(b.maxs)))
        .collect();
    let round = |a: (DVec3, DVec3), b: (DVec3, DVec3)| (a.0.min(b.0), a.1.max(b.1));
    let Some((lo, hi)) = boxes.iter().copied().reduce(round) else {
        return Vec::new();
    };
    let n = ((hi - lo) / LONG).ceil().max(DVec3::ONE);
    if n == DVec3::ONE {
        return Vec::new();
    }
    let size = (hi - lo) / n;
    let n = n.as_uvec3();
    // What's in each part, no more: a wall is no wider for being long.
    let mut parts = vec![None; n.element_product() as usize];
    for b in boxes {
        let from = ((b.0 - lo) / size).floor().as_uvec3().min(n - 1);
        let to = ((b.1 - lo) / size).floor().as_uvec3().min(n - 1);
        for z in from.z..=to.z {
            for y in from.y..=to.y {
                for x in from.x..=to.x {
                    let corner = lo + size * DVec3::new(x as f64, y as f64, z as f64);
                    let here = (b.0.max(corner), b.1.min(corner + size));
                    let part = &mut parts[((z * n.y + y) * n.x + x) as usize];
                    *part = Some(part.map_or(here, |p| round(p, here)));
                }
            }
        }
    }
    (parts.into_iter().flatten())
        .map(|(lo, hi)| Limb {
            mid: (lo + hi) / 2.0,
            half: (hi - lo) / 2.0,
        })
        .collect()
}

fn boxed(lo: DVec3, hi: DVec3) -> WorldBox {
    WorldBox {
        min: lo.floor().as_i64vec3(),
        max: hi.ceil().as_i64vec3(),
    }
}

impl Limb {
    /// How far it reaches from its middle along each axis, turned by `rot`.
    fn size(&self, rot: DQuat) -> DVec3 {
        let turned = DMat3::from_quat(rot);
        turned.x_axis.abs() * self.half.x
            + turned.y_axis.abs() * self.half.y
            + turned.z_axis.abs() * self.half.z
    }

    /// Where it may get to in `secs`, as `body` goes and turns.
    fn after(&self, body: &RigidBody, origin: Origin, secs: f64) -> WorldBox {
        let (at, rot) = origin.pose_of(body);
        let mid = at + rot * self.mid;
        let arm = mid - origin.from(body.center_of_mass());
        let spin = gv(body.angvel()).as_dvec3();
        let turn = spin.length() * secs;
        let furthest = DVec3::splat(FURTHEST);
        let go = ((from_r(body.linvel()) + spin.cross(arm)) * secs).clamp(-furthest, furthest);
        // It goes round in an arc, not straight on, and turns as it does.
        let bend = arm.length() * (turn * turn / 2.0).min(2.0);
        let round = self.half.length();
        let size = (self.size(rot) + round * turn).min(DVec3::splat(round)) + bend;
        boxed(
            mid - size + go.min(DVec3::ZERO),
            mid + size + go.max(DVec3::ZERO),
        )
    }

    /// Room for it for a few ticks.
    pub fn room(&self, body: &RigidBody, origin: Origin) -> WorldBox {
        at_rest(self.after(body, origin, FOR))
    }

    /// Whether `room` still does for the next tick, `secs` long. (Twice as
    /// far as it goes, as in `rooms::fits`.)
    pub fn fits(&self, room: WorldBox, body: &RigidBody, origin: Origin, secs: f64) -> bool {
        let need = self.after(body, origin, 2.0 * secs);
        room.min.cmple(need.min - 5).all() && room.max.cmpge(need.max + 5).all()
    }

    /// The parts of the world it comes to in a while, if nothing's in its way
    /// and, if it `falls`, nothing holds it up.
    pub fn soon(
        &self,
        body: &RigidBody,
        origin: Origin,
        falls: bool,
    ) -> impl Iterator<Item = WorldBox> {
        let (at, rot) = origin.pose_of(body);
        let middle = origin.from(body.center_of_mass());
        let (speed, spin) = (from_r(body.linvel()), gv(body.angvel()).as_dvec3());
        let weight = super::adrift::weight(at.y);
        let pull = if falls {
            (GRAVITY * weight) as f64
        } else {
            0.0
        };
        let down = DVec3::NEG_Y * pull * UNITS_PER_METRE;
        let there = move |k: usize| {
            let secs = AHEAD * k as f64 / LOOKS as f64;
            let turn = DQuat::from_scaled_axis(spin * secs);
            let go = (speed * secs + down * secs * secs / 2.0)
                .clamp(DVec3::splat(-FURTHEST), DVec3::splat(FURTHEST));
            let mid = middle + turn * (at + rot * self.mid - middle) + go;
            let size = self.size(turn * rot);
            (mid - size, mid + size)
        };
        (0..LOOKS).map(move |k| {
            let (a, b) = (there(k), there(k + 1));
            let round = boxed(a.0.min(b.0), a.1.max(b.1));
            WorldBox {
                min: round.min - I64Vec3::splat(ROUND),
                max: round.max + I64Vec3::splat(ROUND),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tower 2000 units high, thrown over and falling: what it's made of is
    /// always within the room its limbs were given at most a few ticks ago,
    /// which is much less than what's in the box round it all.
    #[test]
    fn a_toppling_tower_stays_within_the_room_its_limbs_have() {
        // (Far out: its yard's middle is there, and the rooms are the world's.)
        let far = DVec3::new(1e7, 0.0, -1e7);
        let origin = Origin::by(far);
        let mut world = PhysicsWorld::new();
        world.gravity = rapier3d::math::Vector::new(0.0, -GRAVITY, 0.0);
        let body = RigidBodyBuilder::dynamic()
            .angvel(rapier3d::math::Vector::new(1.0, 2.0, 3.5))
            .linvel(rapier3d::math::Vector::new(-30.0, 0.0, 5.0));
        let colliders: Vec<Collider> = (0..20)
            .map(|k| {
                ColliderBuilder::cuboid(0.4, 0.5, 0.4)
                    .translation(rapier3d::math::Vector::new(0.0, k as f32 - 9.5, 0.0))
                    .build()
            })
            .collect();
        let limbs = of(&colliders);
        assert_eq!(limbs.len(), 5);
        let whole = Limb {
            mid: DVec3::ZERO,
            half: DVec3::new(40.0, 1000.0, 40.0),
        };
        let handle = world.insert_body(body);
        for c in colliders {
            world.insert_collider(c, Some(handle));
        }
        let tick = 1.0 / 30.0;
        world.integration_parameters.dt = tick as f32 / 4.0;
        let mut rooms: Vec<WorldBox> = Vec::new();
        let (mut given, mut least) = (0, 1.0f64);
        for _ in 0..60 {
            let body = &world.bodies[handle];
            if rooms.is_empty()
                || !limbs
                    .iter()
                    .zip(&rooms)
                    .all(|(l, &r)| l.fits(r, body, origin, tick))
            {
                rooms = limbs.iter().map(|l| l.room(body, origin)).collect();
                given += 1;
            }
            for _ in 0..4 {
                world.step();
            }
            let size = |b: &WorldBox| (b.max - b.min).as_dvec3().element_product();
            let all = size(&whole.room(&world.bodies[handle], origin));
            least = least.min(rooms.iter().map(size).sum::<f64>() / all);
            for &c in world.bodies[handle].colliders() {
                let c = world.colliders[c].compute_aabb();
                let (lo, hi) = (origin.from(c.mins), origin.from(c.maxs));
                for corner in 0..8 {
                    let side = |k: usize| if corner >> k & 1 == 0 { lo[k] } else { hi[k] };
                    let p = DVec3::new(side(0), side(1), side(2));
                    let inside = |r: &WorldBox| {
                        p.cmpge(r.min.as_dvec3()).all() && p.cmple(r.max.as_dvec3()).all()
                    };
                    assert!(rooms.iter().any(inside), "{p} {rooms:?}");
                }
            }
        }
        assert!(given < 40, "for more than a tick: {given}");
        assert!(least < 0.3, "{least}");
    }

    #[test]
    fn what_is_small_goes_as_one() {
        let small = ColliderBuilder::cuboid(1.9, 0.1, 1.9).build();
        assert!(of(&[small]).is_empty());
        assert!(of(&[]).is_empty());
    }
}
