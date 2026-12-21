//! Rigid bodies for falling constructs, simulated with Rapier.
//!
//! Each construct is one dynamic body made of a cuboid per occupancy box
//! of its bricks. Bricks of the world near any body are mirrored as fixed
//! colliders, refreshed every tick, except water: that's kept as where
//! each stud column is wet, and pushes up on whatever is in it by how much
//! of it is under water (bricks are hollow, so they float), and drags on
//! it. Rapier works in metres; one metre is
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
/// Metres per second²: the same as the player's (11 m/s²).
const GRAVITY: f32 = 11.0;
/// A driven vehicle floats on springs at its bottom corners, each pushing
/// up when the ground is within `HOVER` units below it.
const HOVER: f64 = 36.0;
/// Top speed (m/s), how quickly it gets there (per second), turning speed
/// (rad/s), and how hard it rights itself (rad/s per radian of tilt).
const DRIVE_SPEED: f32 = 8.0;
const DRIVE_GRIP: f32 = 3.0;
const TURN_SPEED: f32 = 1.6;
const UPRIGHT: f32 = 3.0;
/// How much of a brick floats under water at rest: water pushes up this
/// much harder than a body's weight per volume.
const FLOAT_DEPTH: f32 = 0.5;
/// Drag in water, per second, on each part by how fast it moves.
const WATER_DRAG: f32 = 8.0;
const STUD: i64 = superbrick_common::lattice::UNITS_PER_STUD as i64;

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
    /// Bodies being driven, and how.
    drivers: HashMap<RigidBodyHandle, Driver>,
    /// Water near the bodies: per stud column (corner / 10), the lowest
    /// and highest wet y, in units.
    water: HashMap<(i64, i64), (i64, i64)>,
}

#[derive(Clone)]
struct Driver {
    corners: Vec<DVec3>,
    forward: DVec3,
    throttle: f32,
    steer: f32,
    climb: f32,
    /// What its propellers can push, newtons: up, and along its facing.
    lift: f32,
    thrust: f32,
    /// How far below each corner its spring reaches (half squeezed at
    /// rest), units, and the top speed, m/s.
    reach: f64,
    speed: f32,
    wheel: f64,
}

/// A wheel's collider's `user_data`: it grips when parked, and slides
/// when driven (it doesn't really turn; its springs roll it, §5.5).
const WHEEL: u128 = 1;

/// How a vehicle is held up and driven.
pub struct Drive {
    /// Where its springs are (its own frame, from its centre): its bottom
    /// corners when hovering, its wheels' centres on wheels.
    pub corners: Vec<DVec3>,
    /// How far down they reach: half of it is the gap at rest.
    pub reach: f64,
    /// Top speed (m/s); 0 if nothing drives it.
    pub speed: f32,
    /// The radius of the wheels it rolls on (units), or 0 if it hovers.
    pub wheel: f64,
    /// What its propellers can push up and along its facing (newtons):
    /// with any lift it flies instead (§5.5).
    pub lift: f32,
    pub thrust: f32,
}

/// How hard a propeller pushes, in newtons, per radian a second, for a
/// radius of 30 units; it goes with the square of the radius (the disc it
/// sweeps). A motor's 1.5 turns a second on a rotor (radius 60) lifts
/// about three times the showroom's helicopter (a seat, a battery and the
/// motor on an 8 × 8 plate); on a propeller, a quarter as much.
pub const THRUST: f32 = 0.06;

/// How fast a flying vehicle climbs (and sinks, if its pilot asks) and
/// flies along, at most, m/s.
const CLIMB_SPEED: f32 = 3.0;
const FLY_SPEED: f32 = 12.0;

impl Drive {
    /// Hovering on springs at its bottom corners, at the usual speed.
    pub fn hover(corners: Vec<DVec3>) -> Self {
        Self {
            corners,
            reach: HOVER,
            speed: DRIVE_SPEED,
            wheel: 0.0,
            lift: 0.0,
            thrust: 0.0,
        }
    }
}

impl Physics {
    pub fn new(tick_hz: u32) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = rapier3d::math::Vector::new(0.0, -GRAVITY, 0.0);
        world.integration_parameters.dt = 1.0 / (tick_hz as usize * SUBSTEPS) as f32;
        Self {
            world,
            statics: HashMap::new(),
            drivers: HashMap::new(),
            water: HashMap::new(),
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
            // A wheel is round, so it rides up a step instead of stopping
            // at it; a propeller is a light disc of blades, mostly air.
            use superbrick_common::kinetic::KineticKind;
            if let Some(((r, density), (point, axis))) = reg
                .get(b.kind.shape)
                .and_then(|s| match s.kinetic?.kind {
                    KineticKind::Wheel(r) => Some((r, 1.0)),
                    KineticKind::Propeller(r) => Some((r, 0.1)),
                    _ => None,
                })
                .zip(superbrick_common::kinetic::pivot(reg, b))
            {
                // Its middle: on the axis, half way across its width.
                let (half, mid) = boxes(reg, b).next().expect("a wheel has a box");
                let at = point + axis * (mid - point).dot(axis);
                let width = half.as_dvec3().dot(axis.abs());
                let (turn, angle) = DQuat::from_rotation_arc(DVec3::Y, axis).to_axis_angle();
                let collider =
                    ColliderBuilder::cylinder(width as f32, (r as f64 / UNITS_PER_METRE) as f32)
                        .translation(to_r(at - centre.as_dvec3()))
                        .rotation(to_r(turn * angle))
                        .density(density)
                        .friction(1.0)
                        .user_data(if density == 1.0 { WHEEL } else { 0 });
                self.world.insert_collider(collider, Some(handle));
                continue;
            }
            for (half, mid) in boxes(reg, b) {
                let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                    .translation(to_r(mid - centre.as_dvec3()))
                    .friction(1.0);
                self.world.insert_collider(collider, Some(handle));
            }
        }
        handle
    }

    /// Put a body at `at` (where its centre is, in units) turned by `rot`,
    /// asleep: a construct coming back from a save.
    pub fn place_asleep(&mut self, h: RigidBodyHandle, at: DVec3, rot: DQuat) {
        let b = &mut self.world.bodies[h];
        let q = rot.as_quat();
        b.set_translation(to_r(at), false);
        b.set_rotation(
            rapier3d::math::Rotation::from_xyzw(q.x, q.y, q.z, q.w),
            false,
        );
        b.set_linvel(rapier3d::math::Vector::ZERO, false);
        b.set_angvel(rapier3d::math::Vector::ZERO, false);
        b.sleep();
    }

    /// Make body `h` kinematic: it goes where it's put (`move_to`),
    /// pushing loose things aside, and isn't pushed itself.
    pub fn set_kinematic(&mut self, h: RigidBodyHandle) {
        let b = &mut self.world.bodies[h];
        b.set_body_type(RigidBodyType::KinematicPositionBased, true);
        b.set_linvel(rapier3d::math::Vector::ZERO, true);
        b.set_angvel(rapier3d::math::Vector::ZERO, true);
    }

    /// Move kinematic body `h` to `at` (where its centre is, in units),
    /// turned by `rot`, over the next step.
    pub fn move_to(&mut self, h: RigidBodyHandle, at: DVec3, rot: DQuat) {
        let q = rot.as_quat();
        let b = &mut self.world.bodies[h];
        b.set_next_kinematic_position(rapier3d::math::Pose::from_parts(
            to_r(at),
            rapier3d::math::Rotation::from_xyzw(q.x, q.y, q.z, q.w),
        ));
        b.wake_up(true);
    }

    /// What body `h` weighs, in newtons.
    pub fn weight(&self, h: RigidBodyHandle) -> f32 {
        self.world.bodies[h].mass() * GRAVITY
    }

    /// Whether the body is asleep: at rest, not simulated until something
    /// wakes it.
    pub fn asleep(&self, h: RigidBodyHandle) -> bool {
        self.world.bodies[h].is_sleeping()
    }

    /// Wake a body: something near it changed.
    pub fn wake(&mut self, h: RigidBodyHandle) {
        self.world.bodies[h].wake_up(true);
    }

    pub fn remove_body(&mut self, h: RigidBodyHandle) {
        self.drivers.remove(&h);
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
        self.water.clear();
        for &region in regions {
            world.query(reg, region, |_, b| {
                if superbrick_common::colour::is_water(b.kind.colour) {
                    for bx in reg
                        .get(b.kind.shape)
                        .into_iter()
                        .flat_map(|s| s.placed_boxes(b.orient))
                    {
                        let w = bx.to_world(b.pos);
                        for z in
                            (w.min.z.div_euclid(STUD)..).take(((w.max.z - w.min.z) / STUD) as usize)
                        {
                            for x in (w.min.x.div_euclid(STUD)..)
                                .take(((w.max.x - w.min.x) / STUD) as usize)
                            {
                                let e = self.water.entry((x, z)).or_insert((w.min.y, w.max.y));
                                *e = (e.0.min(w.min.y), e.1.max(w.max.y));
                            }
                        }
                    }
                    return;
                }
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

    /// Start driving body `h`: it hovers on springs at `corners` (its
    /// bottom corners, units from its centre in its own frame) and heads
    /// along `forward` (its own frame) as `steer` says.
    pub fn drive(&mut self, h: RigidBodyHandle, drive: Drive, forward: DVec3) {
        self.grip(h, 0.0);
        self.drivers.insert(
            h,
            Driver {
                corners: drive.corners,
                forward,
                throttle: 0.0,
                steer: 0.0,
                climb: 0.0,
                reach: drive.reach,
                speed: drive.speed,
                wheel: drive.wheel,
                lift: drive.lift,
                thrust: drive.thrust,
            },
        );
    }

    /// Set a driven body's `throttle` (-1 to 1, forwards), `steer` (-1
    /// to 1, left) and `climb` (-1 to 1, up; flying).
    pub fn steer(&mut self, h: RigidBodyHandle, throttle: f32, steer: f32, climb: f32) {
        if let Some(d) = self.drivers.get_mut(&h) {
            d.throttle = throttle;
            d.steer = steer;
            d.climb = climb;
        }
    }

    /// Stop driving body `h`: no more springs or engine.
    pub fn release(&mut self, h: RigidBodyHandle) {
        if self.drivers.remove(&h).is_some() {
            self.grip(h, 1.0);
            self.world.bodies[h].reset_forces(true);
        }
    }

    /// Set the friction of body `h`'s wheels.
    fn grip(&mut self, h: RigidBodyHandle, friction: f32) {
        let Some(b) = self.world.bodies.get(h) else {
            return;
        };
        for &c in b.colliders() {
            if let Some(c) = self.world.colliders.get_mut(c)
                && c.user_data == WHEEL
            {
                c.set_friction(friction);
            }
        }
    }

    /// Set the forces on a flying body for the next physics step: its
    /// propellers hold its height (or climb or sink as asked) and push it
    /// along, each as hard as it can at most; lift to spare tilts into
    /// pushing along too, as a helicopter's does. It's held level and
    /// turned at a set rate, as a hovering body is.
    fn fly(&mut self, h: RigidBodyHandle, d: &Driver) {
        let dt = self.world.integration_parameters.dt;
        let (_, rot) = self.pose(h);
        let b = &mut self.world.bodies[h];
        let mass = b.mass();
        let v = b.linvel();
        let weight = mass * GRAVITY;
        // Up: hold the climb asked for, as firmly as a hover's springs.
        let want_up = d.climb * CLIMB_SPEED;
        let up = (weight + (want_up - v.y) * 4.0 * mass).clamp(0.0, d.lift);
        // Along: towards the speed asked for, the way it faces; sideways
        // drift is pushed out too.
        let mut ahead = (rot * d.forward).as_vec3();
        ahead.y = 0.0;
        let ahead = ahead.normalize_or_zero();
        let want = ahead * d.throttle * FLY_SPEED;
        let spare = (d.lift - up).max(0.0) * 0.5;
        let along = ((want - Vec3::new(v.x, 0.0, v.z)) * DRIVE_GRIP * mass)
            .clamp_length_max(d.thrust + spare);
        b.add_force(rapier3d::math::Vector::new(along.x, up, along.z), true);
        let w = b.angvel();
        let tilt = (rot * DVec3::Y).as_vec3().cross(Vec3::Y) * UPRIGHT;
        let wy = w.y + (d.steer * TURN_SPEED - w.y) * (30.0 * dt).min(1.0);
        b.set_angvel(rapier3d::math::Vector::new(tilt.x, wy, tilt.z), true);
    }

    /// Set the forces on a driven body for the next physics step.
    fn push(&mut self, h: RigidBodyHandle, d: &Driver) {
        if d.lift > 0.0 {
            return self.fly(h, d);
        }
        let dt = self.world.integration_parameters.dt;
        let (pos, rot) = self.pose(h);
        let b = &self.world.bodies[h];
        let mass = b.mass();
        let n = d.corners.len().max(1) as f32;
        // At rest every spring is half squeezed and they carry the weight;
        // damped critically.
        let k = 2.0 * mass * GRAVITY / n;
        let stiffness = k / (d.reach / UNITS_PER_METRE) as f32;
        let damping = 2.0 * (stiffness * n * mass).sqrt() / n;
        let filter = QueryFilter::default().exclude_rigid_body(h);
        let mut pushes: Vec<f32> = Vec::new();
        let mut level = (rot * d.forward).with_y(0.0).normalize_or_zero();
        if level == DVec3::ZERO {
            level = DVec3::X;
        }
        // A wheel meets a step with its round front before its axle is
        // over it: the ground is looked at ahead and behind too, each as
        // far below as the wheel's rim is there.
        let looks: &[f64] = if d.wheel > 0.0 {
            &[0.0, -0.5, 0.5, -0.8, 0.8, -0.95, 0.95]
        } else {
            &[0.0]
        };
        // From a little inside, so a step it's touching still counts.
        let start = 2.0;
        for &c in &d.corners {
            let p = pos + rot * c;
            let ground = looks
                .iter()
                .filter_map(|&f| {
                    let q = p + level * (f * d.wheel);
                    let ray = Ray::new(
                        to_r(q + DVec3::Y * start),
                        rapier3d::math::Vector::new(0.0, -1.0, 0.0),
                    );
                    let reach = ((d.reach + start) / UNITS_PER_METRE) as f32;
                    let rim = d.wheel * (1.0 - (1.0 - f * f).sqrt());
                    self.world
                        .cast_ray(&ray, reach, true, filter)
                        .map(|(_, toi)| toi as f64 * UNITS_PER_METRE - start - rim)
                })
                .reduce(f64::min);
            // A hovering body skims over water as over ground.
            let column = ((p.x as i64).div_euclid(STUD), (p.z as i64).div_euclid(STUD));
            let water = self
                .water
                .get(&column)
                .map(|&(_, top)| p.y - top as f64)
                .filter(|&gap| d.wheel == 0.0 && gap > -start && gap < d.reach);
            let Some(gap) = [ground, water].into_iter().flatten().reduce(f64::min) else {
                continue;
            };
            let squeeze = ((d.reach - gap) / d.reach).clamp(0.0, 1.0) as f32;
            let rise = b.linvel().y;
            pushes.push((k * squeeze - damping * rise).max(0.0));
        }
        let grounded = !pushes.is_empty();
        let b = &mut self.world.bodies[h];
        // All at the centre of mass: pushing at the corners would twist a
        // small lopsided body about every axis, and levelling is done
        // directly below anyway.
        let up: f32 = pushes.iter().sum();
        b.add_force(rapier3d::math::Vector::new(0.0, up, 0.0), true);
        let v = b.linvel();
        let w = b.angvel();
        let mut ahead = (rot * d.forward).as_vec3();
        ahead.y = 0.0;
        let ahead = ahead.normalize_or_zero();
        let up = (rot * DVec3::Y).as_vec3();
        // Stay level: turn the body's up straight towards the sky.
        let tilt = up.cross(Vec3::Y) * UPRIGHT;
        let mut wy = w.y;
        if grounded && d.speed > 0.0 {
            let want = ahead * d.throttle * d.speed;
            let push = (want - Vec3::new(v.x, 0.0, v.z)) * DRIVE_GRIP * mass;
            b.add_force(rapier3d::math::Vector::new(push.x, 0.0, push.z), true);
            // Held firmly: a lopsided body's tilt corrections leak into
            // its spin.
            wy += (d.steer * TURN_SPEED - wy) * (30.0 * dt).min(1.0);
        }
        b.set_angvel(rapier3d::math::Vector::new(tilt.x, wy, tilt.z), true);
    }

    /// Push up on (and drag) each part of each awake body by how much of
    /// it is under water.
    fn float(&mut self) {
        if self.water.is_empty() {
            return;
        }
        let density_ratio = 1.0 / FLOAT_DEPTH;
        let g = GRAVITY;
        let handles: Vec<RigidBodyHandle> = self
            .world
            .bodies
            .iter()
            .filter(|(_, b)| b.is_dynamic() && !b.is_sleeping())
            .map(|(h, _)| h)
            .collect();
        for h in handles {
            let mut pushes = Vec::new();
            for &c in self.world.bodies[h].colliders() {
                let collider = &self.world.colliders[c];
                let mass = collider.mass();
                // Each cell of it, about a stud across, held up by as much
                // of it as is under water there: so a hull is pushed up
                // where it dips and is righted. (A wheel counts as its
                // bounding box.)
                for (mid, half_y, part) in cells(collider) {
                    let column = (
                        (mid.x as i64).div_euclid(STUD),
                        (mid.z as i64).div_euclid(STUD),
                    );
                    let Some(&(bottom, top)) = self.water.get(&column) else {
                        continue;
                    };
                    let (lo, hi) = (mid.y - half_y, mid.y + half_y);
                    let (wet_lo, wet_hi) = (lo.max(bottom as f64), hi.min(top as f64));
                    if wet_hi <= wet_lo {
                        continue;
                    }
                    let share = ((wet_hi - wet_lo) / (hi - lo).max(1e-6)) as f32;
                    let at = DVec3::new(mid.x, (wet_lo + wet_hi) / 2.0, mid.z);
                    pushes.push((at, mass * part * share));
                }
            }
            if pushes.is_empty() {
                continue;
            }
            let b = &mut self.world.bodies[h];
            for (at, wet_mass) in pushes {
                let point = to_r(at);
                let v = b.velocity_at_point(point);
                let lift = rapier3d::math::Vector::new(0.0, wet_mass * density_ratio * g, 0.0);
                let drag = -v * (wet_mass * density_ratio * WATER_DRAG);
                b.add_force_at_point(lift + drag, point, false);
            }
        }
    }

    /// Advance one server tick: every substep, driven bodies drive and
    /// water holds things up.
    pub fn step(&mut self) {
        for _ in 0..SUBSTEPS {
            for (_, b) in self.world.bodies.iter_mut() {
                if b.is_dynamic() && !b.is_sleeping() {
                    // Both: torques are kept apart from forces, and would
                    // otherwise pile up substep after substep.
                    b.reset_forces(false);
                    b.reset_torques(false);
                }
            }
            let drivers: Vec<(RigidBodyHandle, Driver)> =
                self.drivers.iter().map(|(&h, d)| (h, d.clone())).collect();
            for (h, d) in &drivers {
                self.push(*h, d);
            }
            self.float();
            self.world.step();
        }
    }
}

/// The cells a collider is split into for floating: each one's middle
/// (units, world), how far it reaches up and down from there, and its
/// share of the collider. A box is cut into cells about a stud across
/// (at most 6 along a side); anything else is its bounding box.
fn cells(collider: &rapier3d::geometry::Collider) -> Vec<(DVec3, f64, f32)> {
    let Some(cuboid) = collider.shape().as_cuboid() else {
        let aabb = collider.compute_aabb();
        let (lo, hi) = (from_r(aabb.mins), from_r(aabb.maxs));
        return vec![((lo + hi) / 2.0, (hi.y - lo.y) / 2.0, 1.0)];
    };
    let pos = collider.position();
    let centre = from_r(pos.translation);
    let r = pos.rotation;
    let rot = DQuat::from_xyzw(r.x as f64, r.y as f64, r.z as f64, r.w as f64);
    let half = from_r(cuboid.half_extents);
    let n = (half * 2.0 / STUD as f64)
        .round()
        .clamp(DVec3::ONE, DVec3::splat(6.0))
        .as_uvec3();
    let cell = half * 2.0 / n.as_dvec3();
    // How far a cell reaches up and down, turned as it is.
    let axes = [rot * DVec3::X, rot * DVec3::Y, rot * DVec3::Z];
    let half_y = (0..3).map(|k| axes[k].y.abs() * cell[k] / 2.0).sum::<f64>();
    let part = 1.0 / (n.x * n.y * n.z) as f32;
    let mut out = Vec::with_capacity((n.x * n.y * n.z) as usize);
    for i in 0..n.x {
        for j in 0..n.y {
            for k in 0..n.z {
                let local = -half + cell * (DVec3::new(i as f64, j as f64, k as f64) + 0.5);
                out.push((centre + rot * local, half_y, part));
            }
        }
    }
    out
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
