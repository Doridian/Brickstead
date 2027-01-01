//! Driving (§5.5): the wheels and propellers of driven bodies.

use brickstead_common::footing::Footing;
use brickstead_common::water::Fluid;
use brickstead_worldgen::swell::Sea;
use glam::{DVec3, Vec3};
use rapier3d::prelude::*;

use super::cushion::Cushion;
use super::rails::{ASTRAY, Railed};
use super::units::{UNITS_PER_METRE, gv, rv, to_r};
use super::yard::{Around, ICE_FRICTION, Yard, is_icy};
use super::{BodyId, GRAVITY};

/// How far (units) under the bottom of what has no wheels the ground may be
/// for it not to be on its wings.
const NEAR: f64 = 36.0;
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
/// Drag on a vehicle on a cushion of air or flying, per second, by how fast
/// it moves: what its propellers don't push against, it drifts on; and on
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
    /// What each wheel is on, as far as is known.
    pub on: Vec<Footing>,
}

/// A wheel's collider's `user_data`: it grips when parked, and slides
/// when driven (it doesn't really turn; its springs roll it, §5.5).
pub const WHEEL: u128 = 1;

/// How a vehicle is held up and driven (§5.5). On wheels, each wheel is
/// sprung on its own and pushes where it is, only while it's on the
/// ground: the body leans with the ground under it, and one with its sides
/// running at different speeds turns. Propellers push where they are:
/// standing up they hold it up level, or, over a hole in its floor, blow a
/// cushion of air under it (`cushion.rs`). With none of that it lies on the
/// ground, or floats.
#[derive(Clone, Debug, Default)]
pub struct Drive {
    /// Its bottom corners (its own frame, from its centre).
    pub corners: Vec<DVec3>,
    pub cushion: Option<Cushion>,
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
    /// How far its blades reach (units; none of a jet), and how fast it's run
    /// of what its motors can (-1 to 1).
    pub radius: f64,
    pub level: f32,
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
/// How hard soft ground holds a wheel back, for each m/s, of what it carries,
/// were it to sink in all the way; and water as deep as its axle.
const SOFT: f32 = 0.5;
const WADES: f32 = 0.6;
/// How deep water has to be for wheels to ride up on it at speed (units); from
/// what speed they start to, and over how much more they do altogether (m/s);
/// and how much of their grip that takes at most.
const FILM: f64 = 3.0;
const RIDES_UP: (f32, f32) = (4.0, 6.0);
const MOST_UP: f32 = 0.85;
/// How much harder one pushes under water: there's more of it to push
/// against. (Less than for real, which would be some 30 times.)
const IN_WATER: f32 = 3.0;

impl Drive {
    /// Have those of its propellers that are fans blow under it.
    pub fn sort_out(&mut self) {
        if let Some(c) = &mut self.cushion {
            c.take_fans(&mut self.propellers);
        }
    }

    /// Whether it stands where its middle is at `pos` and it's turned by `rot`:
    /// how far down that is, from each place it could with.
    pub fn feet(&self) -> impl Iterator<Item = (DVec3, f64)> + '_ {
        let wheels = (self.wheels.iter()).map(|w| (w.at, w.radius + WHEEL_TRAVEL));
        let bare = self.wheels.is_empty();
        wheels.chain(
            self.corners
                .iter()
                .filter(move |_| bare)
                .map(|&c| (c, NEAR)),
        )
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
    /// it can at most; those standing up share holding up its weight. One lying
    /// down that isn't run does nothing.
    fn propel(&mut self, h: RigidBodyHandle, d: &Driver, (sea, around): (&Sea, &Around)) {
        let light = self.weighs(h);
        let (pos, rot) = self.origin.pose_of(&self.rapier.bodies[h]);
        let under = |p: DVec3| self.over_water(p, sea, around).is_some_and(|up| up < 0.0);
        let runs = |p: &&PropDrive| p.push > 0.0 && (p.dir != 0.0 || p.axis.y.abs() > 0.7);
        let props: Vec<(PropDrive, f32)> = (d.drive.propellers.iter())
            .filter(runs)
            .map(|p| {
                let wet = p.radius > 0.0 && under(pos + rot * p.at);
                (*p, p.push * if wet { IN_WATER } else { 1.0 })
            })
            .collect();
        let b = &mut self.rapier.bodies[h];
        let mass = b.mass();
        let weight = mass * GRAVITY * light;
        let props: Vec<(rapier3d::math::Vector, rapier3d::math::Vector, f32, f32)> = props
            .iter()
            .map(|(p, push)| {
                let at = b.translation() + to_r(rot * p.at);
                (at, rv((rot * p.axis).as_vec3()), *push, p.dir)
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
    /// propellers and jets push it, and its fans blow under it; on its wings
    /// it glides (`glide`); on wheels it rolls (`roll`); held up by its
    /// propellers it's kept level.
    pub fn push(&mut self, id: BodyId, around: &Around) {
        let loose = self.bodies.get_mut(&id).expect("it's in this yard");
        let h = loose.handle;
        let sea = loose.felt.map_or(Sea::new(0.0), |f| f.sea);
        let Some(mut d) = loose.driver.take() else {
            return;
        };
        let rails = self.bodies.get_mut(&id).and_then(|b| b.rails.take());
        self.propel(h, &d, (&sea, around));
        self.jet(h, &d);
        let rides = (d.drive.cushion.as_mut()).is_some_and(|c| self.cushion(h, c, (&sea, around)));
        let flying = d
            .drive
            .flies(self.weighs(h) * self.rapier.bodies[h].mass() * GRAVITY);
        let winged = (!flying).then(|| self.on_wings(h, &d)).flatten();
        if let Some(carried) = winged {
            d.sticks.clear();
            self.glide(h, &d, carried);
        } else if flying {
            self.drift(h);
            self.level(h);
        } else {
            if rides {
                self.drift(h);
            }
            if !d.drive.wheels.is_empty() {
                d.sticks = self.roll(h, &d, (&sea, around), rails.as_ref());
                if d.sticks.iter().any(Option::is_some) {
                    self.brake(h, &d);
                }
            }
        }
        self.coast(h, &d);
        let loose = self.bodies.get_mut(&id).expect("just seen");
        (loose.driver, loose.rails) = (Some(d), rails);
    }

    /// How far (units) over the water at it `p` is, if there's any there or
    /// under it: less than 0 in it.
    pub(super) fn over_water(&self, p: DVec3, sea: &Sea, around: &Around) -> Option<f64> {
        let pool = self.pools.pool_at(p)?;
        let still = p.y - pool.top as f64;
        if pool.fluid != Fluid::Water {
            return Some(still);
        }
        let swell = self.pools.swell_part(pool, sea, p.x, p.z);
        let swell = if swell > 0.0 {
            swell * sea.height(p.x, p.z, self.now)
        } else {
            0.0
        };
        Some(still - swell - around.wave_height(p.x, p.z))
    }

    /// With nothing under a body but air, it goes and turns on, slowing: the
    /// less, the less air there is (`coast` has what's left in space).
    fn drift(&mut self, h: RigidBodyHandle) {
        let air = self.weighs(h);
        let b = &mut self.rapier.bodies[h];
        let dt = self.rapier.integration_parameters.dt;
        let v = b.linvel();
        let drag = rapier3d::math::Vector::new(v.x, 0.0, v.z) * -AIR_DRAG * air * b.mass();
        b.add_force(drag, true);
        let mut spin = b.angvel();
        spin.y *= 1.0 - (SPIN_DRAG * air * dt).min(1.0);
        b.set_angvel(spin, true);
    }

    /// Turn a body's up straight towards the sky, as what flies by its
    /// propellers is kept; its turning about the vertical is its own. As its
    /// weight goes so does that: in space no way is up.
    fn level(&mut self, h: RigidBodyHandle) {
        let light = self.weighs(h);
        let b = &mut self.rapier.bodies[h];
        let (_, rot) = self.origin.pose_of(b);
        let tilt = (rot * DVec3::Y).as_vec3().cross(Vec3::Y) * UPRIGHT * light;
        let spin = gv(b.angvel());
        let to = Vec3::new(tilt.x, spin.y, tilt.z);
        // (Slower than its weight: a rotor off its middle pulls it over till
        // there's none of that to hold up.)
        b.set_angvel(rv(spin.lerp(to, light.sqrt())), true);
    }

    /// A body on wheels: each wheel is a spring under its axle, along the
    /// body's up, pushing there as far as the ground squeezes it (so the
    /// body leans as the ground does); and a wheel on the ground, and only
    /// that, grips it where it is, as hard as it's pressed down (sideways
    /// less, so it can skid round). It sticks where it touched, sideways
    /// and, turned by a motor, along too, where it rolls to at its speed,
    /// held there by a stiff damped spring, until that would take more
    /// than its grip: then it slips, and sticks again where it's got to.
    /// A wheel no motor turns rolls freely, and one on rails is left to those
    /// (`rails.rs`). Nothing keeps the body upright but its wheels. Returns where each wheel sticks now.
    fn roll(
        &mut self,
        h: RigidBodyHandle,
        d: &Driver,
        (sea, around): (&Sea, &Around),
        rails: Option<&Railed>,
    ) -> Vec<Option<Vec3>> {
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
        let k = 2.0 * mass * GRAVITY * self.weighs(h) / n;
        let stiffness = k / (WHEEL_TRAVEL / UNITS_PER_METRE) as f32;
        let damping = SPRING_DAMPING * 2.0 * (stiffness * mass / n).sqrt();
        let bump = stiffness * BUMP_STOP;
        let bump_damping = BUMP_DAMPING * 2.0 * (bump * mass / n).sqrt();
        let mut contacts = Vec::new();
        for (i, w) in wheels.iter().enumerate() {
            let r = w.radius;
            if rails.is_some_and(|r| r.holds(w.at)) {
                continue;
            }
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
                let mut foot = d.on.get(i).copied().unwrap_or_default();
                if icy {
                    foot = Footing {
                        grip: ICE_FRICTION / WHEEL_FRICTION,
                        sinks: 0.0,
                    };
                }
                // Through water it goes slower the deeper that is, and fast
                // enough it rides up on it and hardly touches the ground.
                let bottom = p - up * r;
                let deep = -self.over_water(bottom, sea, around).unwrap_or(0.0);
                let wades = (deep / r).clamp(0.0, 1.0) as f32;
                let speed = gv(b.velocity_at_point(at)).with_y(0.0).length();
                let film = (deep / FILM).clamp(0.0, 1.0) as f32;
                let rides = film * ((speed - RIDES_UP.0) / RIDES_UP.1).clamp(0.0, MOST_UP);
                foot.grip *= WHEEL_FRICTION * (1.0 - rides);
                if r == brickstead_common::rail::WHEEL as f64 {
                    foot.grip *= ASTRAY;
                }
                contacts.push((i, w, at, load, (foot, wades)));
            }
        }
        let dt = self.rapier.integration_parameters.dt;
        let b = &mut self.rapier.bodies[h];
        let body_up = up.as_vec3();
        let share = mass / n;
        let (kp, kd) = (share * STICK * STICK, share * 2.0 * STICK);
        let mut sticks = vec![None; wheels.len()];
        for (i, w, at, load, (foot, wades)) in contacts {
            let axis = (rot * w.axis).as_vec3();
            // Rolling at ω about its axis, its bottom stands still on the
            // ground when it moves along axis × up at ω r.
            let along = axis.cross(body_up).normalize_or_zero();
            let here = gv(at);
            let v = gv(b.velocity_at_point(at));
            let gets = (1.0 - foot.sinks) * (1.0 - 0.5 * wades);
            let want = (w.speed).map(|s| s * gets * (w.radius / UNITS_PER_METRE) as f32);
            // Where it stuck, moved on as far as it rolls this step.
            let mut stuck = d.sticks.get(i).copied().flatten().unwrap_or(here)
                + along * want.unwrap_or(0.0) * dt;
            let off = here - stuck;
            let grip = foot.grip * load;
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
            // What it sinks into and pushes aside holds it back, the more the
            // faster it goes (no more than stops it).
            let held = (SOFT * foot.sinks + WADES * wades) * load;
            let slows = -v.dot(along) * held.min(0.5 * share / dt);
            let drive = drive + slows;
            b.add_force_at_point(rv(body_up * load + along * drive + axis * side), at, true);
        }
        sticks
    }
}
