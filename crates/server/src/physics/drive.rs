//! Driving (§5.5): the springs, wheels and propellers of driven bodies.

use brickstead_common::water::Fluid;
use brickstead_worldgen::swell::Sea;
use glam::{DVec3, Vec3};
use rapier3d::prelude::*;

use super::units::{UNITS_PER_METRE, gv, rv, to_r};
use super::yard::{Around, ICE_FRICTION, Yard, is_icy};
use super::{BodyId, GRAVITY};

/// A driven vehicle floats on springs at its bottom corners, each pushing
/// up when the ground is within `HOVER` units below it.
const HOVER: f64 = 36.0;
/// How quickly a wheel or propeller brings what it drives to its speed
/// (per second), and how hard a vehicle rights itself (rad/s per radian
/// of tilt).
const DRIVE_GRIP: f32 = 3.0;
const UPRIGHT: f32 = 3.0;
/// How much less a wheel grips sideways than along: a vehicle steered by
/// running its sides at different speeds skids round.
const SIDE_GRIP: f32 = 0.5;
/// A wheel's suspension: how far it travels (units), its bottom half that
/// over the ground at rest carrying an even share; how much stiffer the
/// stop is that it meets when its bottom reaches the ground, so it
/// bounces off rather than sinking in; and how damped each is (of
/// critically), a little bouncy.
pub(super) const WHEEL_TRAVEL: f64 = 4.0;
/// How much smaller than a wheel its collider is (units): its suspension
/// meets the ground (and a step's edge) first and lifts it, which a hard
/// round collider would stop dead at; the collider only catches what the
/// suspension can't.
pub const WHEEL_GIVE: f64 = 2.0;
const BUMP_STOP: f32 = 12.0;
const SPRING_DAMPING: f32 = 0.4;
const BUMP_DAMPING: f32 = 0.3;

/// How hard a wheel can push along the ground at most, for how hard it's
/// pressed onto it (sideways, `SIDE_GRIP` of that); and how stiffly (its
/// natural frequency, rad/s) it's held to where it stuck until then.
const WHEEL_FRICTION: f32 = 1.0;
const STICK: f32 = 20.0;
/// Drag on a hovering or flying vehicle, per second, by how fast it
/// moves: what its propellers don't push against, it drifts on; and on
/// its turning.
const AIR_DRAG: f32 = 0.6;
const SPIN_DRAG: f32 = 3.0;

#[derive(Clone)]
pub struct Driver {
    pub drive: Drive,
    /// Which way it faces, its own frame: where it looks for steps ahead.
    pub forward: DVec3,
    /// Where each wheel on the ground stuck to it (metres, world): it's
    /// held there, as by friction, until it slips (`roll`).
    pub sticks: Vec<Option<Vec3>>,
}

/// A wheel's collider's `user_data`: it grips when parked, and slides
/// when driven (it doesn't really turn; its springs roll it, §5.5).
pub const WHEEL: u128 = 1;

/// How a vehicle is held up and driven (§5.5). On wheels, each wheel is
/// sprung on its own and pushes where it is, only while it's on the
/// ground: the body leans with the ground under it, and one with its sides
/// running at different speeds turns. Without, springs at its bottom
/// corners hold it up level, unless its propellers do; they push where
/// they are.
#[derive(Clone, Debug, Default)]
pub struct Drive {
    /// Where its springs are when it hovers (its own frame, from its
    /// centre): its bottom corners.
    pub corners: Vec<DVec3>,
    /// How far down they reach: half of it is the gap at rest.
    pub reach: f64,
    pub wheels: Vec<WheelDrive>,
    pub propellers: Vec<PropDrive>,
    pub jets: Vec<super::JetDrive>,
    /// How much wing it has (square metres), and whether its pilot pulls it
    /// up (1) or pushes it down (-1).
    pub wing: f32,
    pub stick: f32,
}

/// A wheel on a driven vehicle: its middle (its own frame, from its
/// centre), axis, radius and tread width (units), and how fast it's
/// turned (radians a second about its axis; None if no motor is joined to
/// it, so it rolls freely), and the torque its motors turn it with at
/// most (newton metres): it pushes along at most that over its radius.
#[derive(Clone, Copy, Debug)]
pub struct WheelDrive {
    pub at: DVec3,
    pub axis: DVec3,
    pub radius: f64,
    pub width: f64,
    pub speed: Option<f32>,
    pub torque: f32,
}

/// A propeller on a driven vehicle: its middle and axis (its own frame),
/// how hard it can push (newtons) and which way it's asked to: 1 along
/// its axis, -1 against, 0 holding still along it (its blades' pitch
/// follows its motor; it keeps turning).
#[derive(Clone, Copy, Debug)]
pub struct PropDrive {
    pub at: DVec3,
    pub axis: DVec3,
    pub push: f32,
    pub dir: f32,
}

/// How hard a propeller pushes, in newtons, per radian a second, for a
/// radius of 30 units; it goes with the square of the radius (the disc it
/// sweeps). A motor's 1.5 turns a second on a rotor (radius 60) lifts
/// about three times the showroom's helicopter (a seat, a battery and the
/// motor on an 8 × 8 plate); on a propeller, a quarter as much.
pub const THRUST: f32 = 0.06;

/// How fast propellers move a vehicle along their axes, m/s: standing up
/// they climb or sink at most this fast, lying down they push it along.
const CLIMB_SPEED: f32 = 3.0;
const FLY_SPEED: f32 = 12.0;

impl Drive {
    /// Hovering on springs at its bottom corners.
    pub fn hover(corners: Vec<DVec3>) -> Self {
        Self {
            corners,
            reach: HOVER,
            ..Self::default()
        }
    }

    /// Whether its propellers hold it up, weighing `weight` (newtons): any
    /// standing up that push, or if it has wheels, only as hard as that (it
    /// stands on those otherwise, whatever turns on its roof).
    pub fn flies(&self, weight: f32) -> bool {
        let lift: f32 = (self.propellers.iter())
            .filter(|p| p.axis.y.abs() > 0.7)
            .map(|p| p.push)
            .sum();
        lift > 0.0 && (self.wheels.is_empty() || lift >= weight)
    }
}

impl Yard {
    /// Set the friction of body `id`'s wheels.
    pub fn grip(&mut self, id: BodyId, friction: f32) {
        for &c in self.rapier.bodies[self.bodies[&id].handle].colliders() {
            if let Some(c) = self.rapier.colliders.get_mut(c)
                && c.user_data == WHEEL
            {
                c.set_friction(friction);
            }
        }
    }

    /// The propellers' pushes on a driven body for the next physics step.
    /// Each servos its speed along its axis to what it's asked (up to
    /// [`CLIMB_SPEED`] standing up, [`FLY_SPEED`] lying down), as hard as
    /// it can at most; those standing up share holding up its weight.
    fn propel(&mut self, h: RigidBodyHandle, d: &Driver) {
        let b = &mut self.rapier.bodies[h];
        let (_, rot) = self.origin.pose_of(b);
        let mass = b.mass();
        let weight = mass * GRAVITY;
        let props: Vec<(rapier3d::math::Vector, rapier3d::math::Vector, f32, f32)> = d
            .drive
            .propellers
            .iter()
            .filter(|p| p.push > 0.0)
            .map(|p| {
                let at = b.translation() + to_r(rot * p.at);
                (at, rv((rot * p.axis).as_vec3()), p.push, p.dir)
            })
            .collect();
        let lifting: f32 = props
            .iter()
            .filter(|p| p.1.y.abs() > 0.7)
            .map(|p| p.2 * p.1.y.abs())
            .sum();
        for &(at, axis, push, dir) in &props {
            let along: f32 = props
                .iter()
                .filter(|q| q.1.dot(axis).abs() > 0.7)
                .map(|q| q.2)
                .sum();
            let share = mass * push / along;
            let up = axis.y;
            let (hold, top) = if up.abs() > 0.7 {
                (weight * push * up.abs() / lifting / up, CLIMB_SPEED)
            } else {
                (0.0, FLY_SPEED)
            };
            let v = b.velocity_at_point(at).dot(axis);
            let f = (hold + (dir * top - v) * DRIVE_GRIP * share).clamp(-push, push);
            b.add_force_at_point(axis * f, at, true);
        }
    }

    /// Set the forces on driven body `id` for the next physics step: its
    /// propellers and jets push it; on its wings it glides (`glide`); on
    /// wheels it rolls (`roll`); otherwise, unless
    /// its propellers hold it up, springs at its corners do, and it's kept
    /// level.
    pub fn push(&mut self, id: BodyId, around: &Around) {
        let loose = self.bodies.get_mut(&id).expect("it's in this yard");
        let h = loose.handle;
        let Some(mut d) = loose.driver.take() else {
            return;
        };
        self.propel(h, &d);
        self.jet(h, &d);
        let flying = d.drive.flies(self.rapier.bodies[h].mass() * GRAVITY);
        let winged = (!flying).then(|| self.on_wings(h, &d)).flatten();
        if let Some(carried) = winged {
            d.sticks.clear();
            self.glide(h, &d, carried);
        } else if !flying && !d.drive.wheels.is_empty() {
            d.sticks = self.roll(h, &d);
            if d.sticks.iter().any(Option::is_some) {
                self.brake(h, &d);
            }
        } else {
            self.hover(id, h, &d, (flying, around));
        }
        self.bodies.get_mut(&id).expect("just seen").driver = Some(d);
    }

    /// A body that hovers, or is `flying`.
    fn hover(
        &mut self,
        id: BodyId,
        h: RigidBodyHandle,
        d: &Driver,
        (flying, around): (bool, &Around),
    ) {
        let (pos, rot) = self.origin.pose_of(&self.rapier.bodies[h]);
        if !flying {
            let sea = (self.bodies[&id].felt).map_or(Sea::new(0.0), |f| f.sea);
            let b = &self.rapier.bodies[h];
            let mass = b.mass();
            let corners = &d.drive.corners;
            let n = corners.len().max(1) as f32;
            // At rest every spring is half squeezed and they carry the
            // weight; damped critically.
            let k = 2.0 * mass * GRAVITY / n;
            let stiffness = k / (d.drive.reach / UNITS_PER_METRE) as f32;
            let damping = 2.0 * (stiffness * n * mass).sqrt() / n;
            let filter = QueryFilter::default().exclude_rigid_body(h);
            let mut pushes: Vec<f32> = Vec::new();
            // From a little inside, so ground it's touching still counts.
            let start = 2.0;
            for &c in corners {
                let p = pos + rot * c;
                let ray = Ray::new(
                    self.origin.to(p + DVec3::Y * start),
                    rapier3d::math::Vector::new(0.0, -1.0, 0.0),
                );
                let reach = ((d.drive.reach + start) / UNITS_PER_METRE) as f32;
                let ground = self
                    .rapier
                    .cast_ray(&ray, reach, true, filter)
                    .map(|(_, toi)| toi as f64 * UNITS_PER_METRE - start);
                // It skims over water as over ground.
                let water = self
                    .pools
                    .pool_at(p)
                    .map(|pool| {
                        let still = p.y - pool.top as f64;
                        if pool.fluid != Fluid::Water {
                            return still;
                        }
                        still
                            - self.pools.swell_part(pool, &sea, p.x, p.z)
                                * sea.height(p.x, p.z, self.now)
                            - around.wave_height(p.x, p.z)
                    })
                    .filter(|&gap| gap > -start && gap < d.drive.reach);
                let Some(gap) = [ground, water].into_iter().flatten().reduce(f64::min) else {
                    continue;
                };
                let squeeze = ((d.drive.reach - gap) / d.drive.reach).clamp(0.0, 1.0) as f32;
                let rise = b.linvel().y;
                pushes.push((k * squeeze - damping * rise).max(0.0));
            }
            // All at the centre of mass: pushing at the corners would
            // twist a small lopsided body about every axis, and levelling
            // is done directly below anyway.
            let up: f32 = pushes.iter().sum();
            self.rapier.bodies[h].add_force(rapier3d::math::Vector::new(0.0, up, 0.0), true);
        }
        let b = &mut self.rapier.bodies[h];
        let mass = b.mass();
        let dt = self.rapier.integration_parameters.dt;
        // Hovering or flying: it drifts and turns on, slowing.
        let v = b.linvel();
        let drag = rapier3d::math::Vector::new(v.x, 0.0, v.z) * -AIR_DRAG * mass;
        b.add_force(drag, true);
        let wy = b.angvel().y * (1.0 - (SPIN_DRAG * dt).min(1.0));
        // Stay level: turn the body's up straight towards the sky; its
        // turning about the vertical is its own.
        let tilt = (rot * DVec3::Y).as_vec3().cross(Vec3::Y) * UPRIGHT;
        b.set_angvel(rapier3d::math::Vector::new(tilt.x, wy, tilt.z), true);
    }

    /// A body on wheels: each wheel is a spring under its axle, along the
    /// body's up, pushing there as far as the ground squeezes it (so the
    /// body leans as the ground does); and a wheel on the ground, and only
    /// that, grips it where it is, as hard as it's pressed down (sideways
    /// less, so it can skid round). It sticks where it touched, sideways
    /// and, turned by a motor, along too, where it rolls to at its speed,
    /// held there by a stiff damped spring, until that would take more
    /// than its grip: then it slips, and sticks again where it's got to.
    /// A wheel no motor turns rolls freely. Nothing keeps the body upright
    /// but its wheels. Returns where each wheel sticks now.
    fn roll(&mut self, h: RigidBodyHandle, d: &Driver) -> Vec<Option<Vec3>> {
        let (pos, rot) = self.origin.pose_of(&self.rapier.bodies[h]);
        let b = &self.rapier.bodies[h];
        let mass = b.mass();
        let wheels = &d.drive.wheels;
        let n = wheels.len() as f32;
        let up = rot * DVec3::Y;
        let ahead = rot * d.forward;
        let filter = QueryFilter::default().exclude_rigid_body(h);
        // A wheel meets a step with its round front before its axle is
        // over it: the ground is looked at ahead and behind too. Its rim
        // there is higher than its bottom, so ground there counts as that
        // much further below (it touches only ground that much higher).
        const LOOKS: [f64; 7] = [0.0, -0.5, 0.5, -0.8, 0.8, -0.95, 0.95];
        // And across its tread, to just inside each edge: a step under one
        // edge of it holds it up as much as under its middle. (Looking
        // only down its middle, a wheel straddling a step rests its tyre
        // on it, its spring unsqueezed: on its frictionless tyre, it
        // can't drive.)
        const ACROSS: [f64; 3] = [0.0, -0.45, 0.45];
        // From a little inside, so a step it's touching still counts.
        let start = 2.0;
        // Each sprung so that at rest, carrying an even share, it's half
        // squeezed, its bottom half its travel off the ground; past the
        // whole of it, the bump stop.
        let k = 2.0 * mass * GRAVITY / n;
        let stiffness = k / (WHEEL_TRAVEL / UNITS_PER_METRE) as f32;
        let damping = SPRING_DAMPING * 2.0 * (stiffness * mass / n).sqrt();
        let bump = stiffness * BUMP_STOP;
        let bump_damping = BUMP_DAMPING * 2.0 * (bump * mass / n).sqrt();
        let mut contacts = Vec::new();
        for (i, w) in wheels.iter().enumerate() {
            let r = w.radius;
            // From the axle: the gap at which the spring starts to push.
            let reach = r + WHEEL_TRAVEL;
            let p = pos + rot * w.at;
            let across = rot * w.axis * w.width;
            let ground = LOOKS
                .iter()
                .flat_map(|&f| ACROSS.map(|s| (f, s)))
                .filter_map(|(f, s)| {
                    let q = p + ahead * (f * r) + across * s + up * start;
                    let ray = Ray::new(self.origin.to(q), rv(-up.as_vec3()));
                    let rim = r * (1.0 - (1.0 - f * f).sqrt());
                    self.rapier
                        .cast_ray(
                            &ray,
                            ((reach + start) / UNITS_PER_METRE) as f32,
                            true,
                            filter,
                        )
                        .map(|(c, toi)| (toi as f64 * UNITS_PER_METRE - start + rim, c))
                })
                .reduce(|a, b| if b.0 < a.0 { b } else { a });
            let Some((gap, on)) = ground else {
                continue;
            };
            let squeeze = ((reach - gap) / UNITS_PER_METRE).max(0.0) as f32;
            let into = ((r - gap) / UNITS_PER_METRE).max(0.0) as f32;
            let at = self.origin.to(p);
            let rise = b.velocity_at_point(at).dot(rv(up.as_vec3()));
            let mut load = stiffness * squeeze - damping * rise;
            if into > 0.0 {
                // Its bottom's in the ground: the stop.
                load += bump * into - bump_damping * rise;
            }
            let load = load.max(0.0);
            if load > 0.0 {
                let icy = is_icy(self.rapier.colliders[on].user_data);
                let grip = if icy { ICE_FRICTION } else { WHEEL_FRICTION };
                contacts.push((i, w, at, load, grip));
            }
        }
        let dt = self.rapier.integration_parameters.dt;
        let b = &mut self.rapier.bodies[h];
        let body_up = up.as_vec3();
        let share = mass / n;
        let (kp, kd) = (share * STICK * STICK, share * 2.0 * STICK);
        let mut sticks = vec![None; wheels.len()];
        for (i, w, at, load, grip) in contacts {
            let axis = (rot * w.axis).as_vec3();
            // Rolling at ω about its axis, its bottom stands still on the
            // ground when it moves along axis × up at ω r.
            let along = axis.cross(body_up).normalize_or_zero();
            let here = gv(at);
            let v = gv(b.velocity_at_point(at));
            let want = w.speed.map(|s| s * (w.radius / UNITS_PER_METRE) as f32);
            // Where it stuck, moved on as far as it rolls this step.
            let mut stuck = d.sticks.get(i).copied().flatten().unwrap_or(here)
                + along * want.unwrap_or(0.0) * dt;
            let off = here - stuck;
            let grip = grip * load;
            let mut hold = |dir: Vec3, speed: f32, limit: f32| {
                let f = -kp * off.dot(dir) - kd * (v.dot(dir) - speed);
                if f.abs() > limit {
                    // Slipping: it sticks again where it's got to.
                    stuck += dir * off.dot(dir);
                    f.clamp(-limit, limit)
                } else {
                    f
                }
            };
            let strength = w.torque / (w.radius / UNITS_PER_METRE) as f32;
            let drive = match want {
                Some(want) => hold(along, want, grip.min(strength)),
                None => 0.0,
            };
            let side = hold(axis, 0.0, SIDE_GRIP * grip);
            if want.is_none() {
                // Rolling freely: it sticks only sideways.
                stuck += along * off.dot(along);
            }
            sticks[i] = Some(stuck);
            b.add_force_at_point(rv(body_up * load + along * drive + axis * side), at, true);
        }
        sticks
    }
}
