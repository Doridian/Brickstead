//! Making the bodies of constructs.

use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::Brick;
use glam::{DQuat, DVec3, I64Vec3, IVec3};
use rapier3d::prelude::*;

use super::cells::Part;
use super::couplings;
use super::drive::{WHEEL, WHEEL_GIVE};
use super::limbs;
use super::rails::Railed;
use super::solid::{boxes, merged, soft, world_boxes};
use super::units::{Origin, UNITS_PER_METRE, extents, rv, to_r};
use super::yard::{Loose, bounds_of};

/// How dense a propeller is, taken as a disc: it's mostly air.
pub const BLADES: f32 = 0.1;

/// Put a body for `bricks` into `rapier`, its middle at `origin`, whose pose is measured around
/// `centre`, set spinning at `spin` (rad/s, world axes) and moving at `push`
/// (units per second).
pub fn make(
    (rapier, origin): (&mut PhysicsWorld, Origin),
    reg: &ShapeRegistry,
    bricks: &[Brick],
    centre: I64Vec3,
    spin: DVec3,
    push: DVec3,
) -> Loose {
    let s = spin.as_vec3();
    let body = RigidBodyBuilder::dynamic()
        .translation(origin.to(centre.as_dvec3()))
        .angvel(rapier3d::math::Vector::new(s.x, s.y, s.z))
        .linvel(to_r(push))
        .angular_damping(0.8)
        .ccd_enabled(true);
    let mut colliders: Vec<Collider> = Vec::new();
    let mut solid = Vec::new();
    let all_soft = bricks.iter().all(|b| soft(reg, b));
    for b in bricks {
        // A wheel is round, so it rides up a step instead of stopping
        // at it; a propeller is a light disc of blades, mostly air.
        use brickstead_common::kinetic::KineticKind;
        if let Some(((r, density), (point, axis))) = reg
            .get(b.kind.shape)
            .and_then(|s| match s.kinetic?.kind {
                KineticKind::Wheel(r) => Some((r, 1.0)),
                KineticKind::Propeller(r) => Some((r, BLADES)),
                _ => None,
            })
            .zip(brickstead_common::kinetic::pivot(reg, b))
        {
            // Its middle: on the axis, half way across its width.
            let (half, mid) = boxes(reg, b).next().expect("a wheel has a box");
            let at = point + axis * (mid - point).dot(axis);
            let width = half.as_dvec3().dot(axis.abs());
            let (turn, angle) = DQuat::from_rotation_arc(DVec3::Y, axis).to_axis_angle();
            let round = if density == 1.0 {
                r as f64 - WHEEL_GIVE
            } else {
                r as f64
            };
            let collider =
                ColliderBuilder::cylinder(width as f32, (round / UNITS_PER_METRE) as f32)
                    .translation(to_r(at - centre.as_dvec3()))
                    .rotation(rv((turn * angle).as_vec3()))
                    .density(density)
                    .friction(1.0)
                    .user_data(if density == 1.0 { WHEEL } else { 0 });
            colliders.push(collider.build());
            continue;
        }
        // Plants on it give way to what it meets (one on its own still
        // needs something to land on).
        if soft(reg, b) && !all_soft {
            continue;
        }
        // (What gives only does hanging down as it's meant to.)
        let shape = reg
            .get(b.kind.shape)
            .filter(|_| b.orient.apply(IVec3::Y) == IVec3::Y);
        let gives = shape.map_or(0, |s| s.gives()) as i64;
        solid.extend(world_boxes(reg, b).map(|mut w| {
            w.min.y += gives;
            w
        }));
    }
    // What bricks fill together counts, not each.
    for (half, mid) in merged(solid).into_iter().map(extents) {
        let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .translation(to_r(mid - centre.as_dvec3()))
            .friction(1.0);
        colliders.push(collider.build());
    }

    let parts = colliders.iter().map(Part::new).collect();
    let limbs = limbs::of(&colliders);
    let handle = rapier.insert_body(body);
    for c in colliders {
        rapier.insert_collider(c, Some(handle));
    }
    let bounds = bounds_of(rapier, origin, handle);
    let middle = origin.from(rapier.bodies[handle].center_of_mass());
    let (lo, hi) = (bounds.min.as_dvec3(), bounds.max.as_dvec3());
    let reach = (hi - middle).max(middle - lo).length();
    Loose {
        handle,
        bounds,
        reach,
        room: None,
        limbs,
        rooms: Vec::new(),
        cover: None,
        parts,
        cells: Vec::new(),
        soaked: false,
        driver: None,
        held: false,
        wet: false,
        afloat: false,
        ties: Vec::new(),
        shoves: Vec::new(),
        felt: None,
        rails: Railed::of(reg, bricks, centre),
        hooks: couplings::hooks(reg, bricks, centre),
    }
}
