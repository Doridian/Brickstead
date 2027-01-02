//! Rigid bodies for falling constructs, simulated with Rapier.
//!
//! Each construct is one dynamic body, made of a cuboid per box its bricks
//! fill (`solid.rs`). Those that could meet are in one yard (`yard.rs`), a
//! Rapier world of its own; yards are stepped side by side on the crew's
//! threads. The world's bricks near any body are fixed colliders in its yard
//! (`ground.rs`), except water: that's kept as where each stud column is
//! wet (`pools.rs`), and pushes up on whatever is in it by how much of it is
//! under water (bricks are hollow, so they float), and drags on it
//! (`afloat.rs`). The open water's surface rises and falls with the swell
//! (`swell.rs`), so what floats rides it; and what floats doesn't sleep
//! while there's a swell. On top of that, round each player, wakes and
//! splashes (`waves.rs`): bodies moving in the water stir it, and ride
//! what they and others stirred. What's driven is in `drive.rs`. Rapier
//! works in metres; one metre is 100 lattice units (10 studs), which keeps
//! bricks at a size its default tolerances suit.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;

use brickstead_common::footing::Footing;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::protocol::{Moved, Push};
use brickstead_common::quick::{Map, Set};
use brickstead_common::rail::Rails;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::{Brick, World};
use brickstead_worldgen::SEA_LEVEL;
use brickstead_worldgen::swell;
use brickstead_worldgen::waves::{self, Patch};
use glam::{DQuat, DVec3, I64Vec3};
use rapier3d::prelude::*;

mod adrift;
mod afloat;
mod blows;
mod bodies;
mod cells;
mod couplings;
mod cushion;
mod drive;
mod flight;
mod ground;
mod gusts;
mod limbs;
mod pools;
mod rails;
mod rooms;
mod solid;
mod units;
mod yard;

use crate::crew::Crew;
pub use blows::{Blow, Motion};
pub use bodies::BLADES;
pub use cushion::Cushion;
use drive::Driver;
pub use drive::{Drive, PropDrive, THRUST, WheelDrive};
pub use flight::{JET_PUSH, JET_SPEED, JetDrive, takeoff};
pub use ground::Change;
use rooms::Rooms;
pub use solid::{merged, soft, world_boxes};
use units::Origin;
pub use units::UNITS_PER_METRE;
use yard::{Around, Loose, PUSH_SPEED, Yard, bounds_of};
pub use yard::{Tie, Weathered};

/// Physics steps per server tick. (With two, what hangs on ropes swings ever
/// wilder.)
const SUBSTEPS: usize = 4;
/// How many rounds Rapier takes to solve a step, and how many where more than
/// `CROWD` bodies are awake in a yard (`Yard::share_rounds`).
const ROUNDS: usize = 4;
const CROWDED: usize = 2;
const CROWD: usize = 50;
/// Metres per second²: the same as the player's (11 m/s²).
const GRAVITY: f32 = 11.0;

/// Players given a patch of waves in a tick: making one takes a good half
/// millisecond, and something that starts to move may be by everyone.
const NEW_WAVES: usize = 4;

/// A body, wherever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BodyId(u32);

pub struct Physics {
    pub reg: Arc<ShapeRegistry>,
    /// Those who help with a tick's work, this and other.
    pub crew: Crew,
    /// The parts of the world bodies may come to in a while (as of the last
    /// `arrange`), to have made ahead.
    pub coming: Vec<WorldBox>,
    /// Seconds a substep.
    dt: f32,
    yards: BTreeMap<u32, Yard>,
    /// Which yard each body is in.
    of: Map<BodyId, u32>,
    rooms: Rooms,
    /// The last yard and body made.
    last: u32,
    ticks: u32,
    around: Around,
    /// The disturbances of the water this tick, for clients' patches.
    pub pushes: Vec<Push>,
    /// Which shapes are track (`rails.rs`).
    rails: Rails,
    /// Whether blows are looked for (nobody else needs them), and those of
    /// the last tick.
    pub minds_blows: bool,
    pub blows: Vec<Blow>,
}

/// How far off a player's patch of waves (units) something that moves has
/// it run: it's surveyed by the time that's there.
const WAVES_BEYOND: i64 = 1000;

/// Yards with less to step than this between them (`Yard::weight`) aren't
/// worth waking other threads for.
const WORTH_SHARING: usize = 400;
/// How long everything in a yard sleeps before the ground round it is let
/// go of (ticks).
const LET_GO: u32 = 300;
/// How often it's looked whether a yard's bodies have parted (ticks).
const PART: u32 = 30;
/// How far (units) what's in a yard goes from the yard's middle before that
/// goes after it: still near enough for Rapier's numbers to be fine to a
/// few thousandths of a unit.
const ASTRAY: f64 = 30_000.0;

impl Physics {
    pub fn new(tick_hz: u32) -> Self {
        let reg = ShapeRegistry::builtin();
        Self {
            rails: Rails::new(&reg),
            reg: Arc::new(reg),
            crew: Crew::default(),
            coming: Vec::new(),
            dt: 1.0 / (tick_hz as usize * SUBSTEPS) as f32,
            yards: BTreeMap::new(),
            of: Map::default(),
            rooms: Rooms::default(),
            last: 0,
            ticks: 0,
            around: Around::default(),
            pushes: Vec::new(),
            minds_blows: false,
            blows: Vec::new(),
        }
    }

    fn yard(&self, id: BodyId) -> &Yard {
        &self.yards[&self.of[&id]]
    }

    fn yard_mut(&mut self, id: BodyId) -> &mut Yard {
        self.yards
            .get_mut(&self.of[&id])
            .expect("a body has a yard")
    }

    fn loose(&self, id: BodyId) -> &Loose {
        &self.yard(id).bodies[&id]
    }

    fn loose_mut(&mut self, id: BodyId) -> &mut Loose {
        self.yard_mut(id)
            .bodies
            .get_mut(&id)
            .expect("it's in its yard")
    }

    fn body(&self, id: BodyId) -> &RigidBody {
        self.yard(id).body(id)
    }

    fn body_mut(&mut self, id: BodyId) -> &mut RigidBody {
        self.yard_mut(id).body_mut(id)
    }

    /// A new yard round `at` with nothing in it.
    fn new_yard(&mut self, at: DVec3) -> u32 {
        self.last += 1;
        let yard = Yard::new(self.dt, Origin::by(at));
        self.yards.insert(self.last, yard);
        self.last
    }

    /// What raises the swell for the next step.
    pub fn set_sea(&mut self, sea: Weathered) {
        self.around.sea = Some(sea);
    }

    /// Keep a patch of waves round each of `players` (client id and where
    /// they are), surveying the water of `world` for them; drop those of
    /// players gone.
    pub fn follow(&mut self, world: &World, players: &[(u32, DVec3)]) {
        // (Each patch costs, so there's one only where something could float
        // on it: not for what turns on turntables, which goes where it's put,
        // nor what sleeps on land beside that.)
        let moving: Vec<DVec3> = (self.yards.values())
            .filter(|y| y.is_awake(&self.around))
            .flat_map(|y| y.bodies.values().filter(|b| !b.held).map(move |b| (y, b)))
            .map(|(y, b)| (y, &y.rapier.bodies[b.handle], b.wet || b.afloat))
            .filter(|(_, b, wet)| b.is_dynamic() && (*wet || !b.is_sleeping()))
            .map(|(y, b, _)| y.origin.from(b.center_of_mass()))
            .collect();
        let far = (waves::SIDE as i64 * waves::CELL / 2 + WAVES_BEYOND) as f64;
        let near = |at: DVec3| {
            let by = |b: &DVec3| (b.x - at.x).abs() < far && (b.z - at.z).abs() < far;
            moving.iter().any(by)
        };
        let players = players.iter().filter(|p| near(p.1));
        let kept: Vec<u32> = players.clone().map(|p| p.0).collect();
        self.around.waves.retain(|(id, _)| kept.contains(id));
        let mut new = 0;
        for &(id, at) in players {
            let k = match self.around.waves.iter().position(|w| w.0 == id) {
                Some(k) => k,
                // The others next tick.
                None if new == NEW_WAVES => continue,
                None => {
                    new += 1;
                    self.around.waves.push((id, Patch::new(at.x, at.y, at.z)));
                    self.around.waves.len() - 1
                }
            };
            let patch = &mut self.around.waves[k].1;
            // (Whoever steps it looks.)
            patch.ask(world, at.x, at.y, at.z);
            if let Some(Weathered { seed, .. }) = self.around.sea {
                patch.strength = waves::strength(swell::roughness(seed, at.x, at.z));
            }
        }
    }

    /// The bodies of a construct: a body for `bricks`, whose pose is measured
    /// around `centre`, set spinning at `spin` (rad/s, world axes) and moving
    /// at `push` (units per second).
    pub fn add_body(
        &mut self,
        reg: &ShapeRegistry,
        bricks: &[Brick],
        centre: I64Vec3,
        spin: DVec3,
        push: DVec3,
    ) -> BodyId {
        let k = self.new_yard(centre.as_dvec3());
        let id = BodyId(k);
        let yard = self.yards.get_mut(&k).expect("just made");
        let loose = bodies::make(
            (&mut yard.rapier, yard.origin),
            reg,
            bricks,
            centre,
            spin,
            push,
        );
        yard.bodies.insert(id, loose);
        self.of.insert(id, k);
        id
    }

    /// Put a body at `at` (where its centre is, in units) turned by `rot`,
    /// asleep: a construct coming back from a save.
    pub fn place_asleep(&mut self, h: BodyId, at: DVec3, rot: DQuat) {
        let y = self.yard_mut(h);
        if y.bodies.len() == 1 && !y.has_ground() {
            // (It may be far from where it was built.)
            y.origin = Origin::by(at);
        }
        let to = y.origin.to(at);
        let b = y.body_mut(h);
        let q = rot.as_quat();
        b.set_translation(to, false);
        b.set_rotation(
            rapier3d::math::Rotation::from_xyzw(q.x, q.y, q.z, q.w),
            false,
        );
        b.set_linvel(rapier3d::math::Vector::ZERO, false);
        b.set_angvel(rapier3d::math::Vector::ZERO, false);
        b.sleep();
        let y = self.yard_mut(h);
        y.rapier
            .bodies
            .propagate_modified_body_positions_to_colliders(&mut y.rapier.colliders);
        let bounds = bounds_of(&y.rapier, y.origin, y.bodies[&h].handle);
        self.loose_mut(h).bounds = bounds;
    }

    /// Put body `h`, just made of part of another, where that part was, at
    /// `at` turned by `rot`, going on as it did by `motion`.
    pub fn go_on(&mut self, h: BodyId, at: DVec3, rot: DQuat, motion: Motion) {
        self.place_asleep(h, at, rot);
        let origin = self.yard(h).origin;
        let b = self.body_mut(h);
        let speed = motion.speed_at(origin.from(b.center_of_mass()));
        b.set_linvel(units::rv(speed), true);
        b.set_angvel(units::rv(motion.spin), true);
        // (Setting a speed it has already doesn't.)
        b.wake_up(true);
    }

    /// How body `h` moves.
    pub fn motion_of(&self, h: BodyId) -> Motion {
        Motion::of(self.body(h), self.yard(h).origin)
    }

    /// How heavy body `h` is (kg, as weights here go).
    pub fn mass(&self, h: BodyId) -> f32 {
        self.body(h).mass()
    }

    /// Whether body `h` comes within `near` (units) of `p`.
    pub fn is_by(&self, h: BodyId, p: DVec3, near: f64) -> bool {
        let y = self.yard(h);
        let far = (near / units::UNITS_PER_METRE) as f32;
        y.body(h).colliders().iter().any(|&c| {
            let c = &y.rapier.colliders[c];
            c.shape()
                .distance_to_point(c.position(), y.origin.to(p), true)
                < far
        })
    }

    /// Make body `h` kinematic: it goes where it's put (`move_to`),
    /// pushing loose things aside, and isn't pushed itself.
    pub fn set_kinematic(&mut self, h: BodyId) {
        let b = self.body_mut(h);
        b.set_body_type(RigidBodyType::KinematicPositionBased, true);
        b.set_linvel(rapier3d::math::Vector::ZERO, true);
        b.set_angvel(rapier3d::math::Vector::ZERO, true);
        // (Rapier keeps contacts as they were while two things stay as they are
        // to each other, though both turn: what's on a turntable would be
        // pushed the way it was up to 11 degrees ago, and slide off. It
        // doesn't where there's a hook.)
        let y = self.yard_mut(h);
        for &c in y.rapier.bodies[y.bodies[&h].handle].colliders() {
            y.rapier.colliders[c].set_active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS);
        }
    }

    /// Move kinematic body `h` to `at` (where its centre is, in units),
    /// turned by `rot`, over the next tick.
    pub fn move_to(&mut self, h: BodyId, at: DVec3, rot: DQuat) {
        let q = rot.as_quat();
        let to = self.yard(h).origin.to(at);
        let b = self.body_mut(h);
        b.set_next_kinematic_position(rapier3d::math::Pose::from_parts(
            to,
            rapier3d::math::Rotation::from_xyzw(q.x, q.y, q.z, q.w),
        ));
        b.wake_up(true);
    }

    /// What body `h` weighs on the ground, in newtons.
    pub fn weight(&self, h: BodyId) -> f32 {
        self.body(h).mass() * GRAVITY
    }

    /// What it weighs where it is.
    pub fn weighs(&self, h: BodyId) -> f32 {
        self.weight(h) * adrift::weight(self.pose(h).0.y)
    }

    /// Hold body `h` still, whatever it's doing, till it's let go: for
    /// when nobody's near.
    pub fn hold(&mut self, h: BodyId) {
        if self.is_held(h) || self.asleep(h) {
            return;
        }
        self.hold_saved(h);
        self.loose_mut(h).afloat = false;
        self.body_mut(h).sleep();
    }

    /// The same for one from a save, which may not have been at rest: it
    /// goes on when someone comes near.
    pub fn hold_saved(&mut self, h: BodyId) {
        let b = self.loose_mut(h);
        b.held = true;
        // (It needs no ground.)
        b.cover = None;
        self.yard_mut(h).stale = true;
    }

    /// Let a held body go on.
    pub fn let_go(&mut self, h: BodyId) {
        if std::mem::take(&mut self.loose_mut(h).held) {
            self.wake(h);
        }
    }

    pub fn is_held(&self, h: BodyId) -> bool {
        self.loose(h).held
    }

    /// Tie body `h` to the world by `ties` and no others.
    pub fn tie(&mut self, h: BodyId, ties: Vec<Tie>) {
        let b = self.loose_mut(h);
        b.ties = ties;
        if !b.held {
            self.wake(h);
        }
    }

    /// Whether the body is asleep: at rest, not simulated until something
    /// wakes it.
    pub fn asleep(&self, h: BodyId) -> bool {
        self.body(h).is_sleeping() && !self.loose(h).afloat
    }

    /// Wake a body: something near it changed.
    pub fn wake(&mut self, h: BodyId) {
        self.body_mut(h).wake_up(true);
    }

    /// How fast body `h` goes (units a second).
    pub fn speed(&self, h: BodyId) -> f64 {
        units::from_r(self.body(h).linvel()).length()
    }

    /// Have body `h` go at `v` (units a second), whatever it did.
    pub fn send_off(&mut self, h: BodyId, v: DVec3) {
        self.body_mut(h).set_linvel(units::to_r(v), true);
    }

    /// Set body `h` moving at `v` (units a second) along x and z, as it
    /// is up and down.
    #[cfg(test)]
    pub fn set_course(&mut self, h: BodyId, v: DVec3) {
        let b = self.body_mut(h);
        let up = b.linvel().y;
        let mut v = units::to_r(v);
        v.y = up;
        b.set_linvel(v, true);
    }

    /// Body `h`'s turning (rad/s, world axes).
    #[cfg(test)]
    pub fn spin(&self, h: BodyId) -> DVec3 {
        units::gv(self.body(h).angvel()).as_dvec3()
    }

    /// The yard body `h` is in: it touches nothing in any other.
    pub fn yard_of(&self, h: BodyId) -> u32 {
        self.of[&h]
    }

    pub fn remove_body(&mut self, h: BodyId) {
        let k = self.of[&h];
        let yard = self.yard_mut(h);
        let (b, ..) = yard.take_out(h);
        // (What rested on it falls.)
        yard.disturbed = true;
        if yard.bodies.is_empty() {
            self.yards.remove(&k);
        }
        self.of.remove(&h);
        self.rooms.leave(h, b.room);
    }

    /// The body's pose: where `centre` has moved to, in units, and its
    /// rotation.
    pub fn pose(&self, h: BodyId) -> (DVec3, DQuat) {
        self.yard(h).origin.pose_of(self.body(h))
    }

    /// Where construct `id` is now, to tell clients.
    pub fn motion(&self, id: u32, h: BodyId, centre: I64Vec3) -> Moved {
        let (moved, rot) = self.pose(h);
        Moved::new(id, moved - centre.as_dvec3(), rot)
    }

    /// The body's bounds, in units.
    pub fn bounds(&self, h: BodyId) -> WorldBox {
        self.loose(h).bounds
    }

    /// How far it reaches from the middle it turns about (units).
    pub fn reach(&self, h: BodyId) -> f64 {
        self.loose(h).reach
    }

    /// The bounds (units) of each part of what's in `region`, but for body
    /// `but`.
    pub fn boxes_in(&self, region: WorldBox, but: Option<BodyId>) -> Vec<(DVec3, DVec3)> {
        let mut out = Vec::new();
        for y in self.yards.values() {
            let near =
                |(id, b): &(&BodyId, &Loose)| Some(**id) != but && b.bounds.intersects(region);
            for (_, b) in y.bodies.iter().filter(near) {
                out.extend(y.rapier.bodies[b.handle].colliders().iter().map(|&c| {
                    let b = y.rapier.colliders[c].compute_aabb();
                    (y.origin.from(b.mins), y.origin.from(b.maxs))
                }));
            }
        }
        out
    }

    /// Start driving body `h` as `drive` says, facing `forward` (its own
    /// frame).
    pub fn drive(&mut self, h: BodyId, mut drive: Drive, forward: DVec3) {
        drive.sort_out();
        self.yard_mut(h).grip(h, 0.0);
        self.loose_mut(h).driver = Some(Driver {
            drive,
            forward,
            sticks: Vec::new(),
            on: Vec::new(),
        });
    }

    /// Which way a driven body faces, its own frame.
    pub fn forward(&self, h: BodyId) -> Option<DVec3> {
        self.loose(h).driver.as_ref().map(|d| d.forward)
    }

    /// Change how a driven body's wheels, propellers and jets are driven, to
    /// `now`'s: its motors changed.
    pub fn redrive(&mut self, h: BodyId, now: Drive) {
        if let Some(d) = &mut self.loose_mut(h).driver {
            d.drive.wheels = now.wheels;
            d.drive.propellers = now.propellers;
            d.drive.sort_out();
            d.drive.jets = now.jets;
            self.wake(h);
        }
    }

    /// Where the bottoms of driven body `h`'s wheels are (units).
    pub fn wheels(&self, h: BodyId) -> Vec<DVec3> {
        let (pos, rot) = self.pose(h);
        let wheels = self.loose(h).driver.iter().flat_map(|d| &d.drive.wheels);
        wheels
            .map(|w| pos + rot * w.at - rot * DVec3::Y * w.radius)
            .collect()
    }

    /// What each of those is on.
    pub fn stand_on(&mut self, h: BodyId, on: Vec<Footing>) {
        if let Some(d) = &mut self.loose_mut(h).driver {
            d.on = on;
        }
    }

    /// Its pilot pulls a driven body up (1) or pushes it down (-1), if it's
    /// on its wings.
    pub fn steer(&mut self, h: BodyId, stick: f32) {
        if let Some(d) = &mut self.loose_mut(h).driver {
            let was = std::mem::replace(&mut d.drive.stick, stick);
            if was != stick {
                // (Its brakes may have been all that held it.)
                self.wake(h);
            }
        }
    }

    /// Stop driving body `h`: no more engine.
    pub fn release(&mut self, h: BodyId) {
        if self.loose_mut(h).driver.take().is_some() {
            self.yard_mut(h).grip(h, 1.0);
            self.body_mut(h).reset_forces(true);
        }
    }

    /// Distance to the first solid part of this body, in world units.
    pub fn ray_body(&self, h: BodyId, from: DVec3, dir: DVec3, far: f64) -> Option<f64> {
        let y = self.yard(h);
        let ray = Ray::new(y.origin.to(from), units::rv(dir.as_vec3()));
        self.body(h)
            .colliders()
            .iter()
            .filter_map(|&id| {
                let c = &y.rapier.colliders[id];
                c.shape()
                    .cast_ray(c.position(), &ray, (far / UNITS_PER_METRE) as f32, true)
            })
            .min_by(f32::total_cmp)
            .map(|t| t as f64 * UNITS_PER_METRE)
    }

    pub fn strike(&mut self, h: BodyId, at: DVec3, dir: DVec3) {
        let point = self.yard(h).origin.to(at);
        self.wake(h);
        self.body_mut(h)
            .apply_impulse_at_point(units::rv(dir.as_vec3() * 0.04), point, true);
    }

    /// A player pushes body `h` at `at` (units) along `dir` (horizontal),
    /// walking at `speed` (units a second), for the next step.
    pub fn shove_body(&mut self, h: BodyId, at: DVec3, dir: DVec3, speed: f32) {
        if !self.of.contains_key(&h) || !self.body(h).is_dynamic() {
            return;
        }
        self.wake(h);
        let dir = dir.with_y(0.0).normalize_or_zero();
        let shove = (at, dir, speed.clamp(0.0, PUSH_SPEED));
        self.loose_mut(h).shoves.push(shove);
    }

    /// Get ready for a tick: put bodies that could meet in it into one yard,
    /// and those that no longer could into yards of their own. Returns the
    /// parts of the world that some have come near, to have loaded; none
    /// if everything's asleep.
    pub fn arrange(&mut self) -> Option<Vec<WorldBox>> {
        self.ticks = self.ticks.wrapping_add(1);
        self.coming.clear();
        let tick = (self.dt * SUBSTEPS as f32) as f64;
        let mut moved = Vec::new();
        for y in self.yards.values() {
            for (&id, b) in &y.bodies {
                let body = &y.rapier.bodies[b.handle];
                if b.room.is_none() || !body.is_sleeping() && !rooms::fits(b, body, y.origin, tick)
                {
                    moved.push(id);
                }
            }
        }
        for id in moved {
            let (b, body, origin) = (self.loose(id), self.body(id), self.yard(id).origin);
            let room = rooms::room_for(b, body, origin);
            let soon: Vec<WorldBox> = if body.is_kinematic() {
                Vec::new() // No ground stops it.
            } else if b.limbs.is_empty() {
                vec![rooms::soon(room, body)]
            } else {
                let falls = b.driver.is_none() && !b.wet;
                (b.limbs.iter().flat_map(|l| l.soon(body, origin, falls))).collect()
            };
            for part in soon {
                self.coming.extend(self.covered(part));
            }
            let was = self.loose_mut(id).room.replace(room);
            self.rooms.leave(id, was);
            for other in self.rooms.enter(id, room) {
                self.join(self.of[&id], self.of[&other]);
            }
        }
        for k in self.yards.keys().copied().collect::<Vec<_>>() {
            if (self.ticks + k).is_multiple_of(PART) {
                self.part(k);
            }
        }
        let astray: Vec<(u32, DVec3)> = (self.yards.iter())
            .filter_map(|(&k, y)| Some((k, y.first_at().filter(|&at| y.origin.far(at) > ASTRAY)?)))
            .collect();
        for (k, at) in astray {
            self.move_house(k, at);
        }
        let awake: Set<u32> = (self.yards.iter())
            .filter(|(_, y)| y.is_awake(&self.around))
            .map(|(&k, _)| k)
            .collect();
        let mut near = Vec::new();
        let mut done = Vec::new();
        for (&k, y) in &mut self.yards {
            if !awake.contains(&k) {
                y.idle = y.idle.saturating_add(1);
                if y.idle == LET_GO && y.has_ground() {
                    done.push(k);
                }
                continue;
            }
            y.idle = 0;
            for b in y.bodies.values_mut().filter(|b| !b.held) {
                let room = b.room.expect("given one above");
                let body = &y.rapier.bodies[b.handle];
                if body.is_kinematic() {
                    continue; // It needs no ground.
                }
                let mut rooms = b.limbs.iter().zip(&b.rooms);
                if b.limbs.is_empty() {
                    b.rooms.clear();
                    b.rooms.push(room);
                } else if b.rooms.is_empty()
                    || !rooms.all(|(l, &r)| l.fits(r, body, y.origin, tick))
                {
                    b.rooms = b.limbs.iter().map(|l| l.room(body, y.origin)).collect();
                }
                let around = &self.around;
                let cover = |&r: &WorldBox| ground::cover(r, rough_at(around, r));
                let have = b.cover.as_deref().unwrap_or_default();
                if !have.iter().copied().eq(b.rooms.iter().map(cover)) {
                    let cover: Vec<_> = b.rooms.iter().map(cover).collect();
                    near.extend((cover.iter()).flat_map(|c| [c.0.bounds(), c.1.bounds()]));
                    b.cover = Some(cover);
                    y.stale = true;
                }
            }
        }
        for k in done {
            self.clear(k);
        }
        (!awake.is_empty()).then_some(near)
    }

    /// Put what's in yards `a` and `b` together.
    fn join(&mut self, a: u32, b: u32) {
        if a == b {
            return;
        }
        // The fewest things change yards.
        let size = |k: u32| self.yards[&k].bodies.len();
        let (from, to) = if size(a) < size(b) { (a, b) } else { (b, a) };
        let mut from = self.yards.remove(&from).expect("a yard");
        for id in from.ids(|_| true) {
            self.move_to_yard(&mut from, id, to);
        }
    }

    fn move_to_yard(&mut self, from: &mut Yard, id: BodyId, to: u32) {
        let body = from.take_out(id);
        let yard = self.yards.get_mut(&to).expect("a yard");
        yard.put_in(id, body, from.origin);
        self.of.insert(id, to);
    }

    /// Put the bodies of yard `k` that could no longer meet the others into
    /// yards of their own.
    fn part(&mut self, k: u32) {
        let yard = &self.yards[&k];
        if yard.bodies.len() < 2 {
            return;
        }
        let mut groups = rooms::groups(&yard.bodies);
        // The biggest stays.
        groups.sort_by_key(|g| std::cmp::Reverse(g.len()));
        for group in groups.into_iter().skip(1) {
            let to = self.new_yard(self.pose(group[0]).0);
            let mut from = self.yards.remove(&k).expect("a yard");
            for id in group {
                self.move_to_yard(&mut from, id, to);
            }
            self.yards.insert(k, from);
        }
    }

    /// Put all that's in yard `k`, just as it is, into a new one with its
    /// middle by `at`. Returns that.
    fn move_house(&mut self, k: u32, at: DVec3) -> u32 {
        let ids = self.yards[&k].ids(|_| true);
        let to = self.new_yard(at);
        let mut from = self.yards.remove(&k).expect("a yard");
        for id in ids {
            self.move_to_yard(&mut from, id, to);
        }
        self.yards.get_mut(&to).expect("just made").disturbed = from.disturbed;
        to
    }

    /// Let go of the ground round yard `k`, all asleep: its bodies go to a
    /// new one. (Taking the ground from under them would wake them.)
    fn clear(&mut self, k: u32) {
        let at = self.yards[&k].first_at().unwrap_or_default();
        let k = self.move_house(k, at);
        let y = self.yards.get_mut(&k).expect("just made");
        y.bodies.values_mut().for_each(|b| b.cover = None);
        y.idle = LET_GO;
    }

    /// The sections of the world the ground round bodies is made of.
    pub fn sections(&self) -> impl Iterator<Item = SectionPos> {
        self.around.ground.sections()
    }

    /// This was changed in section `pos` of the world, whose version was
    /// `from` before. (What isn't told is noticed, but then all round there
    /// is looked at again.)
    pub fn note_change(&mut self, pos: SectionPos, from: u64, what: Change) {
        self.around.ground.note(pos, from, what);
    }

    /// The parts of the world a body with these bounds needs round it,
    /// wherever it drifts to in a while.
    pub fn surroundings(&self, bounds: WorldBox) -> [WorldBox; 2] {
        self.covered(rooms::drifting(bounds))
    }

    /// The parts of the world a body somewhere in `room` needs: how deep the
    /// sea is under it, too.
    fn covered(&self, room: WorldBox) -> [WorldBox; 2] {
        let (solid, wet) = ground::cover(room, rough_at(&self.around, room));
        [solid.bounds(), wet.bounds()]
    }

    /// Advance one server tick, in `world` as it is now.
    pub fn step(&mut self, world: &World) {
        self.lay_tracks(world);
        let changed = self.around.ground.catch_up(world);
        let mut awake = Vec::new();
        let mut missing = Set::default();
        for (&k, y) in &mut self.yards {
            if !y.is_awake(&self.around) {
                // (It hears of the change when it wakes.)
                y.stale |= !changed.is_empty() && y.wants_any(&changed);
                continue;
            }
            if y.stale || !changed.is_empty() && y.wants_any(&changed) {
                y.stale = true;
                y.survey(&self.around.ground, &mut missing);
            }
            if y.is_led() {
                y.lead(&self.around);
                continue;
            }
            awake.push(k);
        }
        (self.around.ground).make(&self.reg, world, missing, &mut self.crew);

        let mut yards: Vec<(u32, Yard)> = (awake.into_iter())
            .map(|k| (k, self.yards.remove(&k).expect("just seen")))
            .collect();
        for (_, y) in &mut yards {
            y.minds_blows = self.minds_blows;
        }
        yards.sort_by_cached_key(|(_, y)| std::cmp::Reverse(y.weight()));
        let work: usize = yards.iter().map(|(_, y)| y.weight()).sum();
        let around = Arc::new(std::mem::take(&mut self.around));
        let with = around.clone();
        // (If one panics it comes back all the same, and it goes on once all
        // are where they were: the world's saved on the way out.)
        let tick = move |(k, mut y): (u32, Yard)| {
            let stirred = catch_unwind(AssertUnwindSafe(|| y.tick(&with)));
            (k, y, stirred)
        };
        let done: Vec<_> = if work < WORTH_SHARING {
            yards.into_iter().map(tick).collect()
        } else {
            self.crew.map(yards, tick)
        };
        self.around = Arc::into_inner(around).expect("the crew's done with it");
        let mut stirred = Vec::new();
        let mut panicked = None;
        self.blows.clear();
        for (k, mut yard, how) in done {
            self.blows.append(&mut yard.blows);
            self.yards.insert(k, yard);
            match how {
                Ok(how) => stirred.push(how),
                Err(panic) => panicked = Some(panic),
            }
        }
        if let Some(panic) = panicked {
            resume_unwind(panic);
        }
        self.ripple(stirred);
        self.tidy();
    }

    /// Now and then, forget the ground no yard wants.
    fn tidy(&mut self) {
        if self.ticks.is_multiple_of(LET_GO) {
            // (Asked of every yard about every block, with 120 things flying
            // about a town this took 140 ms.)
            let mut wanted = Set::default();
            for y in self.yards.values() {
                y.all_wanted(&mut wanted);
            }
            self.around.ground.retain(|at| wanted.contains(&at));
        }
    }

    /// Put into the patches of waves what bodies stirred up, and run them on.
    fn ripple(&mut self, stirred: Vec<Vec<((i64, i64), f64)>>) {
        self.pushes.clear();
        if self.around.waves.is_empty() {
            return;
        }
        let mut sum: BTreeMap<(i64, i64), f64> = BTreeMap::new();
        for (at, dh) in stirred.into_iter().flatten() {
            *sum.entry(at).or_default() += dh;
        }
        for ((x, z), dh) in sum {
            // Too little to be worth a wave (or sending).
            if dh.abs() >= 0.02 {
                self.pushes
                    .push(Push::new(x, z, dh.clamp(-waves::MOST, waves::MOST)));
            }
        }
        let dt = (self.dt * SUBSTEPS as f32) as f64;
        let pushes = self.pushes.clone();
        let run = move |(id, mut p): (u32, Patch)| {
            p.look();
            for push in &pushes {
                p.push(push.x as i64, push.z as i64, push.height());
            }
            p.step(dt);
            (id, p)
        };
        let waves = std::mem::take(&mut self.around.waves);
        self.around.waves = self.crew.map(waves, run);
    }
}

/// Whether some of `region` is within reach of waves so high that it matters
/// how deep the sea is: a great ocean's, and where storms do damage any open
/// sea's.
fn rough_at(around: &Around, region: WorldBox) -> bool {
    let near = swell::HIGHEST as i64 + 200;
    region.min.y < SEA_LEVEL + near
        && region.max.y > SEA_LEVEL - near
        && around.sea.is_some_and(|Weathered { seed, wild, .. }| {
            [region.min, region.max]
                .iter()
                .map(|p| (p.x as f64, p.z as f64))
                .any(|(x, z)| {
                    swell::roughness(seed, x, z) > 1.0 || wild && swell::openness(seed, x, z) > 0.0
                })
        })
}

#[cfg(test)]
mod tests;
