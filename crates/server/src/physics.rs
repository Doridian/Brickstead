//! Rigid bodies for falling constructs, simulated with Rapier.
//!
//! Each construct is one dynamic body made of a cuboid per occupancy box
//! of its bricks. Bricks of the world near any body are mirrored as fixed
//! colliders, refreshed every tick, except water: that's kept as where
//! each stud column is wet, and pushes up on whatever is in it by how much
//! of it is under water (bricks are hollow, so they float), and drags on
//! it. The open water's surface rises and falls with the swell
//! (`swell.rs`), so what floats rides it; and what floats doesn't sleep
//! while there's a swell. On top of that, round each player, wakes and
//! splashes (`waves.rs`): bodies moving in the water stir it, and ride
//! what they and others stirred. Rapier works in metres; one metre is
//! [`UNITS_PER_METRE`] lattice units (10 studs), which keeps bricks at a
//! size its default tolerances suit.

use std::collections::{HashMap, HashSet};

use glam::{DQuat, DVec2, DVec3, I64Vec3, Quat, Vec3};
use rapier3d::prelude::*;
use superbrick_common::lattice::WorldBox;
use superbrick_common::protocol::Push;
use superbrick_common::protocol::ServerMsg;
use superbrick_common::quick::Map;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::water::Fluid;
use superbrick_common::weather::Weather;
use superbrick_common::world::{Brick, BrickKey, World};
use superbrick_worldgen::SEA_LEVEL;
use superbrick_worldgen::swell::{self, Sea};
use superbrick_worldgen::waves::{self, Patch};
use superbrick_worldgen::weather;

pub const UNITS_PER_METRE: f64 = 100.0;
/// Physics steps per server tick.
const SUBSTEPS: usize = 4;
/// Metres per second²: the same as the player's (11 m/s²).
const GRAVITY: f32 = 11.0;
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
const WHEEL_TRAVEL: f64 = 4.0;
/// How much smaller than a wheel its collider is (units): its suspension
/// meets the ground (and a step's edge) first and lifts it, which a hard
/// round collider would stop dead at; the collider only catches what the
/// suspension can't.
const WHEEL_GIVE: f64 = 2.0;
const BUMP_STOP: f32 = 12.0;
const SPRING_DAMPING: f32 = 0.4;
const BUMP_DAMPING: f32 = 0.3;

/// How hard a player can push a construct at most (newtons, as weights
/// here go: a 2 × 4 brick weighs about 0.1): enough to shove a small
/// hovercraft along the ground, not a buggy (each held by its friction on
/// the ground); and how quickly they bring where they push to their
/// walking speed, per second.
pub const PUSH: f32 = 3.0;
const PUSH_GRIP: f32 = 10.0;
/// Players push no faster than this (units a second).
pub const PUSH_SPEED: f32 = 600.0;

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
/// How much of a brick floats under water at rest: water pushes up this
/// much harder than a body's weight per volume.
const FLOAT_DEPTH: f32 = 0.5;
/// Drag in water, per second, on each part by how fast it moves.
const WATER_DRAG: f32 = 8.0;
/// Going down into the water faster than this (units a second), a body
/// throws it up (`stir`).
const PLUNGE: f64 = 120.0;
/// How deep (units) a hovercraft right down on the water presses it.
const CUSHION: f64 = 6.0;
const STUD: i64 = superbrick_common::lattice::UNITS_PER_STUD as i64;

/// A stretch of fluid in a stud column, `bottom` to `top` (units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pool {
    bottom: i64,
    top: i64,
    fluid: Fluid,
}

/// The fluid in each stud column near a body, from the bottom up.
type Fluids = Map<(i64, i64), Vec<Pool>>;

/// Per stud column by the sea, how high (units) what's there stands out of
/// it (`swell::standing`).
type Banks = Map<(i64, i64), i64>;

/// The fluid at `p`, or else the first under it.
fn pool_at(fluids: &Fluids, p: DVec3) -> Option<Pool> {
    let column = ((p.x as i64).div_euclid(STUD), (p.z as i64).div_euclid(STUD));
    let pools = fluids.get(&column)?;
    // (Swell and waves can raise its surface past where it's taken to be.)
    let reach = |q: &Pool| {
        let swell = if q.top == SEA_LEVEL {
            swell::HIGHEST
        } else {
            0.0
        };
        p.y - waves::MOST - swell
    };
    (pools
        .iter()
        .find(|q| q.top as f64 >= reach(q) && (q.bottom as f64) <= p.y))
    .or_else(|| pools.iter().rev().find(|q| (q.top as f64) < p.y))
    .copied()
}

/// Shares of the swell worked out: of cells, and of the corners between
/// them.
#[derive(Default)]
struct Shares {
    cells: Map<(i64, i64), f64>,
    corners: Map<(i64, i64), f64>,
}

/// How much of the swell the water of `pool` has at (x, z): all the sea
/// has some, as it's drawn, by how deep the water `fluids` near it are
/// (as kept in `shares`), and nothing but the sea.
fn swell_part(
    (fluids, banks, seed): (&Fluids, &Banks, Option<u64>),
    shares: &mut Shares,
    pool: Pool,
    sea: &Sea,
    x: f64,
    z: f64,
) -> f64 {
    if pool.fluid != Fluid::Water || pool.top != SEA_LEVEL || sea.most() <= 0.0 {
        return 0.0;
    }
    let per = swell::CELL / STUD;
    let Shares { cells, corners } = shares;
    let mut cell = |cx: i64, cz: i64| {
        *cells.entry((cx, cz)).or_insert_with(|| {
            let columns = (0..per * per).map(|i| {
                let column = (cx * per + i % per, cz * per + i / per);
                let sea = fluids.get(&column).and_then(|pools| {
                    pools
                        .iter()
                        .find(|p| p.fluid == Fluid::Water && p.top == SEA_LEVEL)
                });
                match sea {
                    Some(p) => swell::Column::Wet((p.top - p.bottom) as f64),
                    None => banks
                        .get(&column)
                        .map_or(swell::Column::Open, |&h| swell::Column::Dry(h as f64)),
                }
            });
            swell::cell_share(columns, || {
                let mid = |c: i64| (c * swell::CELL + swell::CELL / 2) as f64;
                seed.map_or_else(Default::default, |s| swell::shore(s, mid(cx), mid(cz)))
            })
        })
    };
    sea.part(swell::share_at(
        |gx, gz| *(corners.entry((gx, gz))).or_insert_with(|| swell::corner(&mut cell, gx, gz)),
        x,
        z,
    ))
}

fn to_r(v: DVec3) -> rapier3d::math::Vector {
    let v = (v / UNITS_PER_METRE).as_vec3();
    rapier3d::math::Vector::new(v.x, v.y, v.z)
}

/// A direction (not a length: unscaled) as Rapier's.
fn rv(v: Vec3) -> rapier3d::math::Vector {
    rapier3d::math::Vector::new(v.x, v.y, v.z)
}

/// Rapier's vector as ours, as is (metres, or a direction).
fn gv(v: rapier3d::math::Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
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
    water: Fluids,
    /// And what stands out of the sea there.
    banks: Banks,
    /// Shares of the swell worked out from those, for as long as they're
    /// the same.
    shares: std::cell::RefCell<Shares>,
    /// The swell: the world's seed, the weather clock (seconds) at this
    /// tick and the weather forced, if any; and the clock at this substep.
    sea: Option<(u64, f64, Option<Weather>)>,
    now: f64,
    /// Bodies in the water at the last substep: they're kept awake.
    afloat: HashSet<RigidBodyHandle>,
    /// Bodies held still while nobody's near to see them (`hold`).
    held: HashSet<RigidBodyHandle>,
    /// The ropes tying bodies to the world.
    ties: HashMap<RigidBodyHandle, Vec<Tie>>,
    /// Players pushing bodies this tick: where (units), along which way,
    /// how fast they'd go (units a second).
    shoves: Vec<(RigidBodyHandle, DVec3, DVec3, f32)>,
    /// Wakes and splashes: a patch of waves round each player (by client
    /// id).
    waves: Vec<(u32, Patch)>,
    /// The disturbances of the water this tick, for clients' patches.
    pub pushes: Vec<Push>,
}

/// A rope from a point in the world to one on a body (its own frame, from
/// its centre), and how long it is (all units).
#[derive(Clone, Copy, Debug)]
pub struct Tie {
    pub to: DVec3,
    pub at: DVec3,
    pub length: f64,
}

/// How stiff a taut rope is (its natural frequency with what it holds,
/// rad/s) and how damped (of critically): it gives a little, so a boat is
/// brought up softly.
const ROPE_STIFF: f32 = 14.0;
const ROPE_DAMPING: f32 = 0.7;

#[derive(Clone)]
struct Driver {
    drive: Drive,
    /// Which way it faces, its own frame: where it looks for steps ahead.
    forward: DVec3,
    /// Where each wheel on the ground stuck to it (metres, world): it's
    /// held there, as by friction, until it slips (`roll`).
    sticks: Vec<Option<Vec3>>,
}

/// A wheel's collider's `user_data`: it grips when parked, and slides
/// when driven (it doesn't really turn; its springs roll it, §5.5).
const WHEEL: u128 = 1;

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

    /// Whether its propellers hold it up: any standing up that push.
    pub fn flies(&self) -> bool {
        self.propellers
            .iter()
            .any(|p| p.push > 0.0 && p.axis.y.abs() > 0.7)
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
            water: Fluids::default(),
            banks: Banks::default(),
            shares: Default::default(),
            sea: None,
            now: 0.0,
            afloat: HashSet::new(),
            held: HashSet::new(),
            ties: HashMap::new(),
            shoves: Vec::new(),
            waves: Vec::new(),
            pushes: Vec::new(),
        }
    }

    /// The swell for the next step: the world's `seed`, the weather clock
    /// (`secs`) and the weather `forced`, if any.
    pub fn set_sea(&mut self, seed: u64, secs: f64, forced: Option<Weather>) {
        self.sea = Some((seed, secs, forced));
    }

    /// Keep a patch of waves round each of `players` (client id and where
    /// they are), surveying the water of `world` for them; drop those of
    /// players gone.
    pub fn follow(&mut self, world: &World, players: &[(u32, DVec3)]) {
        self.waves
            .retain(|(id, _)| players.iter().any(|p| p.0 == *id));
        for &(id, at) in players {
            let k = match self.waves.iter().position(|w| w.0 == id) {
                Some(k) => k,
                None => {
                    self.waves.push((id, Patch::new(at.x, at.y, at.z)));
                    self.waves.len() - 1
                }
            };
            let patch = &mut self.waves[k].1;
            patch.follow(world, at.x, at.y, at.z);
            if let Some((seed, _, _)) = self.sea {
                patch.strength = waves::strength(swell::roughness(seed, at.x, at.z));
            }
        }
    }

    /// The patch of waves (x, z) is on: of those it's in, the one whose
    /// middle is nearest.
    fn patch_at(&self, x: f64, z: f64) -> Option<&Patch> {
        let half = (waves::SIDE as i64 * waves::CELL / 2) as f64;
        self.waves
            .iter()
            .map(|(_, p)| {
                let (cx, cz) = p.corner();
                ((x - cx - half).abs().max((z - cz - half).abs()), p)
            })
            .filter(|(d, _)| *d < half)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, p)| p)
    }

    /// How far (units) wakes and splashes raise the water at (x, z).
    fn wave_height(&self, x: f64, z: f64) -> f64 {
        self.patch_at(x, z).map_or(0.0, |p| p.height(x, z))
    }

    /// Whether `region` is within reach of a great ocean's waves.
    pub fn rough_at(&self, region: WorldBox) -> bool {
        let near = swell::HIGHEST as i64 + 200;
        region.min.y < SEA_LEVEL + near
            && region.max.y > SEA_LEVEL - near
            && self.sea.is_some_and(|(seed, ..)| {
                swell::roughness(seed, region.min.x as f64, region.min.z as f64) > 1.0
            })
    }

    /// The swell where (x, z) is, with no swell if none was set.
    fn sea_at(&self, x: f64, z: f64) -> Sea {
        match self.sea {
            Some((seed, _, forced)) => {
                Sea::felt(seed, x, z, weather::at(seed, x, z, self.now, forced))
            }
            None => Sea::new(0.0),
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
        let mut solid = Vec::new();
        let all_soft = bricks.iter().all(|b| soft(reg, b));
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
                self.world.insert_collider(collider, Some(handle));
                continue;
            }
            // Plants on it give way to what it meets (one on its own still
            // needs something to land on).
            if soft(reg, b) && !all_soft {
                continue;
            }
            solid.extend(world_boxes(reg, b));
        }
        // What bricks fill together counts, not each: most of a step's time
        // goes on how many colliders there are.
        for (half, mid) in joined(solid).into_iter().map(extents) {
            let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                .translation(to_r(mid - centre.as_dvec3()))
                .friction(1.0);
            self.world.insert_collider(collider, Some(handle));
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

    /// Hold body `h` still, whatever it's doing, till it's let go: for
    /// when nobody's near.
    pub fn hold(&mut self, h: RigidBodyHandle) {
        if self.held.contains(&h) || self.asleep(h) {
            return;
        }
        self.held.insert(h);
        self.afloat.remove(&h);
        self.world.bodies[h].sleep();
    }

    /// The same for one from a save, which may have been afloat: it's
    /// looked at when someone comes near.
    pub fn hold_saved(&mut self, h: RigidBodyHandle) {
        self.held.insert(h);
    }

    /// Let a held body go on.
    pub fn let_go(&mut self, h: RigidBodyHandle) {
        if self.held.remove(&h) {
            self.world.bodies[h].wake_up(true);
        }
    }

    pub fn is_held(&self, h: RigidBodyHandle) -> bool {
        self.held.contains(&h)
    }

    /// Tie body `h` to the world by `ties` and no others.
    pub fn tie(&mut self, h: RigidBodyHandle, ties: Vec<Tie>) {
        if ties.is_empty() {
            self.ties.remove(&h);
        } else {
            self.ties.insert(h, ties);
        }
        if !self.held.contains(&h) {
            self.world.bodies[h].wake_up(true);
        }
    }

    /// The pull of each taut rope on what it holds: along it, and only
    /// ever inwards.
    fn pull(&mut self) {
        for (&h, ties) in &self.ties {
            let b = &mut self.world.bodies[h];
            if b.is_sleeping() {
                continue;
            }
            let q = *b.rotation();
            let rot = Quat::from_xyzw(q.x, q.y, q.z, q.w).as_dquat();
            for t in ties {
                let at = from_r(b.translation()) + rot * t.at;
                let line = t.to - at;
                let over = line.length() - t.length;
                if over <= 0.0 {
                    continue;
                }
                let way = line.normalize().as_vec3();
                let out = -gv(b.velocity_at_point(to_r(at))).dot(way);
                let pull = ROPE_STIFF * ROPE_STIFF * (over / UNITS_PER_METRE) as f32
                    + 2.0 * ROPE_DAMPING * ROPE_STIFF * out;
                let pull = pull.max(0.0) * b.mass();
                b.add_force_at_point(rv(way * pull), to_r(at), false);
            }
        }
    }

    /// Whether the body is asleep: at rest, not simulated until something
    /// wakes it.
    pub fn asleep(&self, h: RigidBodyHandle) -> bool {
        self.world.bodies[h].is_sleeping() && !self.afloat.contains(&h)
    }

    /// Wake a body: something near it changed.
    pub fn wake(&mut self, h: RigidBodyHandle) {
        self.world.bodies[h].wake_up(true);
    }

    /// Set body `h` moving at `v` (units a second) along x and z, as it
    /// is up and down.
    #[cfg(test)]
    pub fn set_course(&mut self, h: RigidBodyHandle, v: DVec3) {
        let b = &mut self.world.bodies[h];
        let up = b.linvel().y;
        let mut v = to_r(v);
        v.y = up;
        b.set_linvel(v, true);
    }

    /// Body `h`'s turning (rad/s, world axes).
    #[cfg(test)]
    pub fn spin(&self, h: RigidBodyHandle) -> DVec3 {
        gv(self.world.bodies[h].angvel()).as_dvec3()
    }

    pub fn remove_body(&mut self, h: RigidBodyHandle) {
        self.drivers.remove(&h);
        self.held.remove(&h);
        self.ties.remove(&h);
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
        self.banks.clear();
        self.shares.take();
        let q = superbrick_common::water::Q;
        for &region in regions {
            // On a great ocean, all the water its waves could reach from
            // there, and how deep it is.
            let (mut low, mut high) = (region.min.y, region.max.y);
            if self.rough_at(region) {
                low = low.min(SEA_LEVEL - swell::FULL_DEPTH as i64);
                high = high.max(SEA_LEVEL + 1);
            }
            for z in region.min.z.div_euclid(STUD)..=(region.max.z - 1).div_euclid(STUD) {
                for x in region.min.x.div_euclid(STUD)..=(region.max.x - 1).div_euclid(STUD) {
                    let spans = world.fluid_spans(x, z, low * q, high * q);
                    if spans.is_empty() {
                        continue;
                    }
                    let pools = self.water.entry((x, z)).or_default();
                    pools.extend(spans.iter().map(|s| Pool {
                        bottom: s.0.div_euclid(q),
                        top: s.1.div_euclid(q),
                        fluid: s.3,
                    }));
                    // As one, what touches: spans of natural and loose
                    // fluid, and those of two regions.
                    pools.sort_by_key(|p| p.bottom);
                    pools.dedup_by(|b, a| {
                        let one = b.fluid == a.fluid && b.bottom <= a.top;
                        if one {
                            a.top = a.top.max(b.top);
                        }
                        one
                    });
                }
            }
            if region.min.y <= SEA_LEVEL + swell::BANK && region.max.y >= SEA_LEVEL - swell::BANK {
                let studs = |lo: i64, hi: i64| lo.div_euclid(STUD)..(hi - 1).div_euclid(STUD) + 1;
                self.banks.extend(swell::standing(
                    reg,
                    world,
                    studs(region.min.x, region.max.x),
                    studs(region.min.z, region.max.z),
                ));
            }
            world.query(reg, region, |_, b| {
                if soft(reg, &b) {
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

    /// Start driving body `h` as `drive` says, facing `forward` (its own
    /// frame).
    pub fn drive(&mut self, h: RigidBodyHandle, drive: Drive, forward: DVec3) {
        self.grip(h, 0.0);
        self.drivers.insert(
            h,
            Driver {
                drive,
                forward,
                sticks: Vec::new(),
            },
        );
    }

    /// How fast body `h` moves (units a second).
    pub fn speed(&self, h: RigidBodyHandle) -> f64 {
        from_r(self.world.bodies[h].linvel()).length()
    }

    /// Which way a driven body faces, its own frame.
    pub fn forward(&self, h: RigidBodyHandle) -> Option<DVec3> {
        self.drivers.get(&h).map(|d| d.forward)
    }

    /// Change how a driven body's wheels and propellers are driven: its
    /// motors changed.
    pub fn redrive(
        &mut self,
        h: RigidBodyHandle,
        wheels: Vec<WheelDrive>,
        propellers: Vec<PropDrive>,
    ) {
        if let Some(d) = self.drivers.get_mut(&h) {
            d.drive.wheels = wheels;
            d.drive.propellers = propellers;
            self.world.bodies[h].wake_up(true);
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

    /// The propellers' pushes on a driven body for the next physics step.
    /// Each servos its speed along its axis to what it's asked (up to
    /// [`CLIMB_SPEED`] standing up, [`FLY_SPEED`] lying down), as hard as
    /// it can at most; those standing up share holding up its weight.
    fn propel(&mut self, h: RigidBodyHandle, d: &Driver) {
        let (_, rot) = self.pose(h);
        let b = &mut self.world.bodies[h];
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

    /// Set the forces on a driven body for the next physics step: its
    /// propellers push it; on wheels it rolls (`roll`); otherwise, unless
    /// its propellers hold it up, springs at its corners do, and it's kept
    /// level.
    fn push(&mut self, h: RigidBodyHandle, d: &Driver) -> Option<Vec<Option<Vec3>>> {
        self.propel(h, d);
        let flying = d.drive.flies();
        if !flying && !d.drive.wheels.is_empty() {
            return Some(self.roll(h, d));
        }
        let (pos, rot) = self.pose(h);
        if !flying {
            let sea = self.sea_at(pos.x, pos.z);
            let b = &self.world.bodies[h];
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
                    to_r(p + DVec3::Y * start),
                    rapier3d::math::Vector::new(0.0, -1.0, 0.0),
                );
                let reach = ((d.drive.reach + start) / UNITS_PER_METRE) as f32;
                let ground = self
                    .world
                    .cast_ray(&ray, reach, true, filter)
                    .map(|(_, toi)| toi as f64 * UNITS_PER_METRE - start);
                // It skims over water as over ground.
                let water = pool_at(&self.water, p)
                    .map(|pool| {
                        let still = p.y - pool.top as f64;
                        if pool.fluid != Fluid::Water {
                            return still;
                        }
                        still
                            - swell_part(
                                (&self.water, &self.banks, self.sea.map(|s| s.0)),
                                &mut self.shares.borrow_mut(),
                                pool,
                                &sea,
                                p.x,
                                p.z,
                            ) * sea.height(p.x, p.z, self.now)
                            - self.wave_height(p.x, p.z)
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
            self.world.bodies[h].add_force(rapier3d::math::Vector::new(0.0, up, 0.0), true);
        }
        let b = &mut self.world.bodies[h];
        let mass = b.mass();
        let dt = self.world.integration_parameters.dt;
        // Hovering or flying: it drifts and turns on, slowing.
        let v = b.linvel();
        let drag = rapier3d::math::Vector::new(v.x, 0.0, v.z) * -AIR_DRAG * mass;
        b.add_force(drag, true);
        let wy = b.angvel().y * (1.0 - (SPIN_DRAG * dt).min(1.0));
        // Stay level: turn the body's up straight towards the sky; its
        // turning about the vertical is its own.
        let tilt = (rot * DVec3::Y).as_vec3().cross(Vec3::Y) * UPRIGHT;
        b.set_angvel(rapier3d::math::Vector::new(tilt.x, wy, tilt.z), true);
        None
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
        let (pos, rot) = self.pose(h);
        let b = &self.world.bodies[h];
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
                    let ray = Ray::new(to_r(q), rv(-up.as_vec3()));
                    let rim = r * (1.0 - (1.0 - f * f).sqrt());
                    self.world
                        .cast_ray(
                            &ray,
                            ((reach + start) / UNITS_PER_METRE) as f32,
                            true,
                            filter,
                        )
                        .map(|(_, toi)| toi as f64 * UNITS_PER_METRE - start + rim)
                })
                .reduce(f64::min);
            let Some(gap) = ground else {
                continue;
            };
            let squeeze = ((reach - gap) / UNITS_PER_METRE).max(0.0) as f32;
            let into = ((r - gap) / UNITS_PER_METRE).max(0.0) as f32;
            let at = to_r(p);
            let rise = b.velocity_at_point(at).dot(rv(up.as_vec3()));
            let mut load = stiffness * squeeze - damping * rise;
            if into > 0.0 {
                // Its bottom's in the ground: the stop.
                load += bump * into - bump_damping * rise;
            }
            let load = load.max(0.0);
            if load > 0.0 {
                contacts.push((i, w, at, load));
            }
        }
        let dt = self.world.integration_parameters.dt;
        let b = &mut self.world.bodies[h];
        let body_up = up.as_vec3();
        let share = mass / n;
        let (kp, kd) = (share * STICK * STICK, share * 2.0 * STICK);
        let mut sticks = vec![None; wheels.len()];
        for (i, w, at, load) in contacts {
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
            let grip = WHEEL_FRICTION * load;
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

    /// The current at `at` (units a second, x and z): a river's, where the
    /// water there stands at its level (`rivers.rs`), else none.
    fn current_at(&self, at: DVec3) -> DVec2 {
        let Some((seed, _, _)) = self.sea else {
            return DVec2::ZERO;
        };
        let Some(pool) = pool_at(&self.water, at).filter(|p| p.fluid == Fluid::Water) else {
            return DVec2::ZERO;
        };
        match superbrick_worldgen::rivers::at(seed, at.x, at.z) {
            Some(r) if r.stands_at(pool.top) => r.dir * r.speed,
            _ => DVec2::ZERO,
        }
    }

    /// Push up on (and drag) each part of each awake body by how much of
    /// it is under water, and towards the water's current.
    fn float(&mut self) {
        self.afloat.clear();
        if self.water.is_empty() {
            return;
        }
        let density_ratio = 1.0 / FLOAT_DEPTH;
        let g = GRAVITY;
        let handles: Vec<RigidBodyHandle> = self
            .world
            .bodies
            .iter()
            .filter(|(h, b)| b.is_dynamic() && !self.held.contains(h))
            .map(|(h, _)| h)
            .collect();
        for h in handles {
            let (centre, _) = self.pose(h);
            let sea = self.sea_at(centre.x, centre.z);
            let current = self.current_at(centre);
            let stirred = self
                .patch_at(centre.x, centre.z)
                .is_some_and(|p| p.moving(centre.x, centre.z));
            let swell = sea.most() > 0.0 || current != DVec2::ZERO || stirred;
            if self.world.bodies[h].is_sleeping() && !swell {
                continue;
            }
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
                    let Some(pools) = self.water.get(&column) else {
                        continue;
                    };
                    let (lo, hi) = (mid.y - half_y, mid.y + half_y);
                    for pool in pools {
                        let mut top = pool.top as f64;
                        if lo > top + sea.most() + waves::MOST {
                            continue;
                        }
                        let swell = swell_part(
                            (&self.water, &self.banks, self.sea.map(|s| s.0)),
                            &mut self.shares.borrow_mut(),
                            *pool,
                            &sea,
                            mid.x,
                            mid.z,
                        );
                        let there = (swell > 0.0).then(|| sea.there(mid.x, mid.z, self.now));
                        // Only water has swell and waves.
                        if pool.fluid == Fluid::Water {
                            top += swell * there.map_or(0.0, |s| s.height)
                                + self.wave_height(mid.x, mid.z);
                        }
                        let (wet_lo, wet_hi) = (lo.max(pool.bottom as f64), hi.min(top));
                        if wet_hi <= wet_lo {
                            continue;
                        }
                        let share = ((wet_hi - wet_lo) / (hi - lo).max(1e-6)) as f32;
                        let at = DVec3::new(mid.x, (wet_lo + wet_hi) / 2.0, mid.z);
                        // The sea's own motion under its waves.
                        let deep = top - at.y;
                        let v = there.map_or(DVec3::ZERO, |s| {
                            swell * (s.motion(deep).with_y(0.0) + s.roller(deep))
                        });
                        pushes.push((at, mass * part * share, v));
                    }
                }
            }
            if pushes.is_empty() {
                continue;
            }
            let b = &mut self.world.bodies[h];
            if swell {
                self.afloat.insert(h);
                b.wake_up(true);
            }
            let flow = to_r(DVec3::new(current.x, 0.0, current.y));
            for (at, wet_mass, waves) in pushes {
                let point = to_r(at);
                // Dragged towards the water's own speed.
                let v = b.velocity_at_point(point) - flow - to_r(waves);
                let lift = rapier3d::math::Vector::new(0.0, wet_mass * density_ratio * g, 0.0);
                let drag = -v * (wet_mass * density_ratio * WATER_DRAG);
                b.add_force_at_point(lift + drag, point, false);
            }
        }
    }

    /// Advance one server tick: every substep, driven bodies drive and
    /// water holds things up.
    pub fn step(&mut self) {
        let dt = self.world.integration_parameters.dt as f64;
        for &h in &self.held {
            // (The world going from round it wakes it.)
            self.world.bodies[h].sleep();
        }
        for n in 0..SUBSTEPS {
            self.now = self.sea.map_or(0.0, |s| s.1) + n as f64 * dt;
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
                if let Some(sticks) = self.push(*h, d)
                    && let Some(d) = self.drivers.get_mut(h)
                {
                    d.sticks = sticks;
                }
            }
            self.float();
            self.pull();
            self.shove();
            self.world.step();
        }
        self.shoves.clear();
        self.stir(dt * SUBSTEPS as f64);
    }

    /// Wakes and splashes: each part of each awake body in the water
    /// raises the water where it is now by as much of it as is under, and
    /// lets it down where it was a tick ago by as much as was there (over
    /// a wave cell, shared between the four cells round it); then the
    /// waves run on `dt` seconds. So a boat moving along pushes the water
    /// up ahead and lets it down behind, and something plunging in throws
    /// it up. Only plunging counts, not bobbing: up and down, a part is
    /// taken to have been where it was only if it's going down faster than
    /// `PLUNGE` (a body riding the swell or the waves would stir them up
    /// more and more). How deep a part is, is taken against the swell's
    /// surface alone.
    fn stir(&mut self, dt: f64) {
        self.pushes.clear();
        if self.waves.is_empty() {
            return;
        }
        let mut stirs: Map<(i64, i64), f64> = Map::default();
        let handles: Vec<RigidBodyHandle> = self
            .world
            .bodies
            .iter()
            .filter(|(_, b)| b.is_dynamic() && !b.is_sleeping())
            .map(|(h, _)| h)
            .collect();
        let c = waves::CELL as f64;
        // Into the four cells round (x, z), by how near their middles.
        let mut spread = |x: f64, z: f64, amount: f64| {
            let (fx, fz) = (x / c - 0.5, z / c - 0.5);
            let (i, j) = (fx.floor(), fz.floor());
            let (tx, tz) = (fx - i, fz - j);
            let (i, j) = (i as i64, j as i64);
            for (di, dj, w) in [
                (0, 0, (1.0 - tx) * (1.0 - tz)),
                (1, 0, tx * (1.0 - tz)),
                (0, 1, (1.0 - tx) * tz),
                (1, 1, tx * tz),
            ] {
                *stirs.entry((i + di, j + dj)).or_default() += amount * w;
            }
        };
        for h in handles {
            let (centre, _) = self.pose(h);
            let Some(patch) = self.patch_at(centre.x, centre.z) else {
                continue;
            };
            let gain = waves::GAIN * patch.strength / (c * c);
            let sea = self.sea_at(centre.x, centre.z);
            // Moving along with a river's current stirs nothing.
            let flow = self.current_at(centre);
            let flow = DVec3::new(flow.x, 0.0, flow.y);
            // Nor does what's in the sea, with its waves.
            let mut waves = flow;
            if let Some(q) = pool_at(&self.water, centre) {
                let share = swell_part(
                    (&self.water, &self.banks, self.sea.map(|s| s.0)),
                    &mut self.shares.borrow_mut(),
                    q,
                    &sea,
                    centre.x,
                    centre.z,
                );
                let sea = sea.there(centre.x, centre.z, self.now);
                waves += share * (sea.motion(0.0) + sea.roller(0.0)).with_y(0.0);
            }
            let b = &self.world.bodies[h];
            for &k in b.colliders() {
                let collider = &self.world.colliders[k];
                // Units³.
                let volume = (collider.mass() / collider.density().max(1e-9)) as f64
                    * UNITS_PER_METRE.powi(3);
                for (mid, half_y, part) in cells(collider) {
                    // How much of it would be under water at `p`.
                    let wet = |p: DVec3| {
                        let pool = pool_at(&self.water, p).filter(|q| q.fluid == Fluid::Water)?;
                        let (bottom, top) = (pool.bottom, pool.top);
                        let top = top as f64
                            + swell_part(
                                (&self.water, &self.banks, self.sea.map(|s| s.0)),
                                &mut self.shares.borrow_mut(),
                                pool,
                                &sea,
                                p.x,
                                p.z,
                            ) * sea.height(p.x, p.z, self.now);
                        let (lo, hi) = (p.y - half_y, p.y + half_y);
                        let (wet_lo, wet_hi) = (lo.max(bottom as f64), hi.min(top));
                        (wet_hi > wet_lo)
                            .then(|| volume * part as f64 * (wet_hi - wet_lo) / (hi - lo).max(1e-6))
                    };
                    let mut v = from_r(b.velocity_at_point(to_r(mid))) - waves;
                    if v.y > -PLUNGE {
                        v.y = 0.0;
                    }
                    let was = mid - v * dt;
                    let (now, then) = (wet(mid), wet(was));
                    if now.is_none() && then.is_none() {
                        continue;
                    }
                    spread(mid.x, mid.z, now.unwrap_or(0.0) * gain);
                    spread(was.x, was.z, -then.unwrap_or(0.0) * gain);
                }
            }
            // A hovercraft over water presses it down under itself, as
            // deep as `CUSHION` where it's right down on it, none at the
            // springs' reach: over its bottom's footprint, in a grid of
            // points, each lowering the water where it is now and letting
            // it up where it was a tick ago.
            let Some(d) = self.drivers.get(&h) else {
                continue;
            };
            if d.drive.flies() || !d.drive.wheels.is_empty() || d.drive.corners.is_empty() {
                continue;
            }
            let (pos, rot) = self.pose(h);
            let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for &k in &d.drive.corners {
                (lo, hi) = (lo.min(k), hi.max(k));
            }
            const N: usize = 4;
            let area = (hi.x - lo.x) * (hi.z - lo.z) / (N * N) as f64;
            let v = from_r(b.linvel()).with_y(0.0) - flow;
            for i in 0..N {
                for j in 0..N {
                    let (fx, fz) = ((i as f64 + 0.5) / N as f64, (j as f64 + 0.5) / N as f64);
                    let p = pos
                        + rot
                            * DVec3::new(
                                lo.x + (hi.x - lo.x) * fx,
                                lo.y,
                                lo.z + (hi.z - lo.z) * fz,
                            );
                    let Some(pool) = pool_at(&self.water, p).filter(|q| q.fluid == Fluid::Water)
                    else {
                        continue;
                    };
                    let top = pool.top as f64
                        + swell_part(
                            (&self.water, &self.banks, self.sea.map(|s| s.0)),
                            &mut self.shares.borrow_mut(),
                            pool,
                            &sea,
                            p.x,
                            p.z,
                        ) * sea.height(p.x, p.z, self.now);
                    let squeeze = (1.0 - (p.y - top) / d.drive.reach).clamp(0.0, 1.0);
                    let pressed = CUSHION * squeeze * area * gain;
                    let was = p - v * dt;
                    spread(p.x, p.z, -pressed);
                    spread(was.x, was.z, pressed);
                }
            }
        }
        let mut stirs: Vec<((i64, i64), f64)> = stirs.into_iter().collect();
        stirs.sort_by_key(|s| s.0);
        for ((x, z), dh) in stirs {
            // Too little to be worth a wave (or sending).
            if dh.abs() < 0.02 {
                continue;
            }
            let push = Push::new(x, z, dh.clamp(-waves::MOST, waves::MOST));
            for (_, p) in &mut self.waves {
                p.push(x, z, push.height());
            }
            self.pushes.push(push);
        }
        for (_, p) in &mut self.waves {
            p.step(dt);
        }
    }

    /// A player pushes body `h` at `at` (units) along `dir` (horizontal),
    /// walking at `speed` (units a second), for the next step.
    pub fn shove_body(&mut self, h: RigidBodyHandle, at: DVec3, dir: DVec3, speed: f32) {
        if self.world.bodies.get(h).is_none_or(|b| !b.is_dynamic()) {
            return;
        }
        self.world.bodies[h].wake_up(true);
        let dir = dir.with_y(0.0).normalize_or_zero();
        self.shoves.push((h, at, dir, speed.clamp(0.0, PUSH_SPEED)));
    }

    /// Each push this tick: towards the player's walking speed where
    /// they push, no harder than a player can; whether that moves it is up
    /// to its weight and what holds it.
    fn shove(&mut self) {
        for &(h, at, dir, speed) in &self.shoves {
            let b = &mut self.world.bodies[h];
            let point = to_r(at);
            let dir = dir.as_vec3();
            let v = gv(b.velocity_at_point(point)).dot(dir);
            let want = speed / UNITS_PER_METRE as f32;
            let f = ((want - v) * b.mass() * PUSH_GRIP).clamp(0.0, PUSH);
            b.add_force_at_point(rv(dir * f), point, true);
        }
    }
}

/// The cells a collider is split into for floating: each one's middle
/// (units, world), how far it reaches up and down from there, and its
/// share of the collider. A box is cut into cells about a stud across
/// (at most 16 along a side); anything else is its bounding box.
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
        .clamp(DVec3::ONE, DVec3::splat(16.0))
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

/// Whether `b` is a plant that gives way.
fn soft(reg: &ShapeRegistry, b: &Brick) -> bool {
    reg.get(b.kind.shape).is_some_and(|s| s.is_soft())
}

/// Each occupancy box of `b`.
fn world_boxes<'a>(reg: &'a ShapeRegistry, b: &Brick) -> impl Iterator<Item = WorldBox> + 'a {
    let (pos, orient) = (b.pos, b.orient);
    reg.get(b.kind.shape)
        .into_iter()
        .flat_map(move |s| s.placed_boxes(orient))
        .map(move |bx| bx.to_world(pos))
}

/// Half extents (metres) and centre (units) of a box.
fn extents(b: WorldBox) -> (Vec3, DVec3) {
    let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
    (
        ((max - min) / (2.0 * UNITS_PER_METRE)).as_vec3(),
        (min + max) / 2.0,
    )
}

/// The same of each occupancy box of `b`.
fn boxes<'a>(reg: &'a ShapeRegistry, b: &Brick) -> impl Iterator<Item = (Vec3, DVec3)> + 'a {
    world_boxes(reg, b).map(extents)
}

/// `boxes` with those that make up a bigger one together made one, along
/// each way in turn until none are: they fill just the same.
fn joined(mut boxes: Vec<WorldBox>) -> Vec<WorldBox> {
    loop {
        let before = boxes.len();
        // (Layers first, as walls and floors are laid, then up.)
        for along in [0, 2, 1] {
            let (u, v) = ((along + 1) % 3, (along + 2) % 3);
            let face = |b: &WorldBox| (b.min[u], b.max[u], b.min[v], b.max[v]);
            boxes.sort_unstable_by_key(|b| (face(b), b.min[along]));
            boxes.dedup_by(|b, a| {
                let one = face(a) == face(b) && a.max[along] == b.min[along];
                if one {
                    a.max[along] = b.max[along];
                }
                one
            });
        }
        if boxes.len() == before {
            return boxes;
        }
    }
}

#[cfg(test)]
mod tests {
    use superbrick_common::shape::{BrickKind, Colour};

    use super::*;

    /// A cave's water under the ground isn't one with a pond over it, and
    /// only the pond's is found from in it.
    #[test]
    fn pools_over_one_another_are_apart() {
        let pool = |bottom, top, fluid| Pool { bottom, top, fluid };
        let (cave, pond) = (pool(-500, -400, Fluid::Water), pool(-20, 0, Fluid::Water));
        let lava = pool(-900, -800, Fluid::Lava);
        let fluids = Fluids::from_iter([((0, 0), vec![lava, cave, pond])]);
        let at = |y: f64| pool_at(&fluids, DVec3::new(5.0, y, 5.0));
        assert_eq!(at(50.0), Some(pond));
        assert_eq!(at(-10.0), Some(pond));
        assert_eq!(at(-200.0), Some(cave));
        assert_eq!(at(-450.0), Some(cave));
        assert_eq!(at(-700.0), Some(lava));
        assert_eq!(at(-1000.0), None);
        assert_eq!(pool_at(&fluids, DVec3::new(15.0, 0.0, 5.0)), None);
    }

    /// A wall of bricks in a bond is one box, one with a window a few, and
    /// what they fill stays the same.
    #[test]
    fn boxes_that_make_up_a_bigger_one_are_one() {
        let bx = |x: i64, y: i64, w: i64| WorldBox {
            min: I64Vec3::new(x, y, 0),
            max: I64Vec3::new(x + w, y + 12, 20),
        };
        let volume =
            |b: &[WorldBox]| -> i64 { (b.iter().map(|b| (b.max - b.min).element_product())).sum() };
        let mut wall = Vec::new();
        for y in 0..6 {
            let shift = y % 2 * 20;
            wall.extend((0..5).map(|x| bx(x * 40 + shift, y * 12, 40)));
            wall.push(bx(if shift > 0 { 0 } else { 200 }, y * 12, 20));
        }
        let whole = joined(wall.clone());
        assert_eq!(whole.len(), 1, "{whole:?}");
        assert_eq!(volume(&whole), volume(&wall));
        wall.retain(|b| b.min.y != 24 || b.min.x != 80);
        let holed = joined(wall.clone());
        assert!((4..=5).contains(&holed.len()), "{holed:?}");
        assert_eq!(volume(&holed), volume(&wall));
        for (i, a) in holed.iter().enumerate() {
            let on = |b: &WorldBox| a.min.cmplt(b.max).all() && b.min.cmplt(a.max).all();
            assert!(!holed[i + 1..].iter().any(on));
        }
    }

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
            state: 0,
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

    fn plate(reg: &ShapeRegistry, at: [i64; 3]) -> Brick {
        Brick {
            kind: BrickKind {
                shape: reg.by_name("plate_6x6").unwrap(),
                colour: Colour(1),
            },
            pos: I64Vec3::from_array(at),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        }
    }

    /// A 6 × 6 plate on four wheels at its corners (none of them turning
    /// it: their motors stand), dropped onto ground a step higher on its
    /// left than its right.
    fn on_a_step(speed: Option<f32>) -> (Physics, RigidBodyHandle) {
        dropped_on_a_step(speed, 70)
    }

    /// As `on_a_step`, the plate dropped from `height`.The ground runs on
    /// a long way ahead and behind, for it to drive along.
    fn dropped_on_a_step(speed: Option<f32>, height: i64) -> (Physics, RigidBodyHandle) {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        for i in -3..3 {
            for j in -9..9 {
                world.place(&reg, plate(&reg, [i * 60, 0, j * 60])).unwrap();
                if i < 0 {
                    for k in 1..4 {
                        world
                            .place(&reg, plate(&reg, [i * 60, k * 4, j * 60]))
                            .unwrap();
                    }
                }
            }
        }
        let mut p = Physics::new(30);
        let region = WorldBox {
            min: I64Vec3::new(-200, -10, -560),
            max: I64Vec3::new(200, 200, 560),
        };
        p.sync_statics(&reg, &world, &[region]);
        let centre = I64Vec3::new(0, height + 2, 0);
        let h = p.add_body(
            &reg,
            &[plate(&reg, [-30, height, -30])],
            centre,
            DVec3::ZERO,
            DVec3::ZERO,
        );
        let wheels = [(-25.0, -25.0), (25.0, -25.0), (-25.0, 25.0), (25.0, 25.0)]
            .map(|(x, z)| WheelDrive {
                at: DVec3::new(x, -2.0, z),
                axis: DVec3::X,
                radius: 15.0,
                width: 8.0,
                speed,
                torque: 1.0,
            })
            .to_vec();
        p.drive(
            h,
            Drive {
                wheels,
                ..Default::default()
            },
            DVec3::NEG_Z,
        );
        (p, h)
    }

    /// A wheel pushes no harder than its motors' torque over its radius:
    /// with weak motors a car pulls away slower, getting up to the same
    /// speed in the end.
    #[test]
    fn weak_motors_pull_away_slower() {
        let run = |torque: f32| {
            let (mut p, h) = on_a_step(Some(0.0));
            for _ in 0..90 {
                p.step();
            }
            let (start, _) = p.pose(h);
            let mut drive = p.drivers[&h].drive.clone();
            for w in &mut drive.wheels {
                w.speed = Some(4.0);
                w.torque = torque;
            }
            p.drive(h, drive, DVec3::NEG_Z);
            let mut gone = Vec::new();
            for _ in 0..8 {
                for _ in 0..15 {
                    p.step();
                }
                gone.push((p.pose(h).0 - start).with_y(0.0).length());
            }
            gone
        };
        // A light plate: its grip is a few hundredths of a newton.
        let (strong, weak) = (run(1.0), run(0.0005));
        assert!(
            weak[0] < strong[0] * 0.5,
            "pulls away slower: {weak:?} {strong:?}"
        );
        // Then rolls on: 4 rad/s at 15 units, 60 a second.
        let speed = |g: &[f64]| (g[7] - g[6]) * 2.0;

        assert!((speed(&strong) - 60.0).abs() < 10.0, "{strong:?}");
        assert!(speed(&weak) > 20.0, "{weak:?}");
    }

    /// Each wheel holds up its own corner: a car leans as the ground
    /// under it does, and isn't stood level.
    #[test]
    fn a_car_leans_with_the_ground() {
        let (mut p, h) = on_a_step(Some(0.0));
        for _ in 0..90 {
            p.step();
        }
        let (was, _) = p.pose(h);
        for _ in 0..30 {
            p.step();
        }
        let (at, rot) = p.pose(h);
        let up = rot * DVec3::Y;
        // 12 units higher on its left, 50 between its wheels.
        assert!(up.x > 0.15, "leans to its lower right: {up}");
        // Its wheels touch the ground: each axle a radius (and half its
        // travel) over the ground under it, give or take how far its
        // springs are squeezed by its lean, and never into it.
        for (x, ground) in [(-25.0, 16.0), (25.0, 4.0)] {
            let axle = at + rot * DVec3::new(x, -2.0, 0.0);
            let over = axle.y - ground - 15.0;
            assert!(
                (-0.5..4.0).contains(&over),
                "wheel at {x} {over} over the ground"
            );
        }
        // Settled where it landed, astride the step, not sliding off it.
        assert!(at.distance(was) < 1.0, "at rest: {was} -> {at}");
        assert!(at.x.abs() < 25.0, "astride: {at}");
    }

    /// A wheel's collider is round about its axle, standing as tall as the
    /// wheel: a car rests on its wheels' rims.
    #[test]
    fn wheels_are_round_about_their_axles() {
        let reg = ShapeRegistry::builtin();
        let mut p = Physics::new(30);
        let wheel = Brick {
            kind: BrickKind {
                shape: reg.by_name("wheel").unwrap(),
                colour: Colour(1),
            },
            pos: I64Vec3::new(0, 1000, 0),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        let h = p.add_body(&reg, &[wheel], wheel.pos, DVec3::ZERO, DVec3::ZERO);
        let b = p.bounds(h);
        let r = match reg.get(wheel.kind.shape).unwrap().kinetic.unwrap().kind {
            superbrick_common::kinetic::KineticKind::Wheel(r) => r as i64,
            _ => unreachable!(),
        };
        let (_, axis) = superbrick_common::kinetic::pivot(&reg, &wheel).unwrap();
        // Across its axle it's its diameter (short of its give) both ways.
        let want = 2 * (r - WHEEL_GIVE as i64);
        for a in 0..3 {
            if axis[a] == 0.0 {
                let size = b.max[a] - b.min[a];
                assert!((size - want).abs() <= 2, "{size} across axis {a}");
            }
        }
    }

    /// Dropped from high up, its wheels bounce on the ground instead of
    /// sinking into it, and it bounces a little and settles.
    #[test]
    fn wheels_bounce_off_the_ground() {
        let (mut p, h) = dropped_on_a_step(Some(0.0), 300);
        let mut lowest = f64::MAX;
        let mut heights = Vec::new();
        for _ in 0..150 {
            p.step();
            let (at, rot) = p.pose(h);
            let axle = at + rot * DVec3::new(25.0, -2.0, 25.0);
            let over = axle.y - 4.0 - 15.0;
            lowest = lowest.min(over);
            heights.push(over);
        }
        assert!(lowest > -4.0, "a wheel sank {lowest} into the ground");
        let last = heights[heights.len() - 1];
        assert!((0.0..4.0).contains(&last), "settled {last} over it");
    }

    /// Only a wheel on the ground drives: off it, it turns in the air.
    #[test]
    fn wheels_drive_only_on_the_ground() {
        let (mut p, h) = on_a_step(Some(10.0));
        // Falling to the ground, they don't push it along...
        for _ in 0..3 {
            p.step();
        }
        let (at, _) = p.pose(h);
        assert!(at.z.abs() < 1.0, "{at}");
        // ...and on it, they do (rolling along axis × up, +z).
        for _ in 0..40 {
            p.step();
        }
        let (at, _) = p.pose(h);
        assert!(at.z > 50.0, "{at}");
    }
}
