//! A yard: bodies near enough to one another to meet, in a Rapier world of
//! their own with the ground round them. Nothing in one can touch anything
//! in another, so each tick they're stepped side by side on many threads,
//! and one where everything's asleep costs nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use brickstead_common::lattice::WorldBox;
use brickstead_common::quick::{Map, Set};
use brickstead_common::runoff;
use brickstead_common::water::{Fluid, RUN};
use brickstead_common::weather::Forced;
use brickstead_worldgen::SEA_LEVEL;
use brickstead_worldgen::swell::Sea;
use brickstead_worldgen::waves::{self, Patch};
use brickstead_worldgen::weather;
use glam::{DQuat, DVec2, DVec3, IVec3, Vec3};
use rapier3d::prelude::*;

use super::afloat::Soaked;
use super::blows::Blow;
use super::cells::Part;
use super::couplings::Hook;
use super::drive::Driver;
use super::ground::{self, Blocks, Ground, Missing, Solid, Wet};
use super::limbs::Limb;
use super::pools::{Pool, Pools};
use super::rails::Railed;
use super::solid::{ICY, face};
use super::units::{Origin, UNITS_PER_METRE, extents, gv, rv};
use super::{BodyId, CROWD, CROWDED, GRAVITY, ROUNDS, SUBSTEPS};

/// How hard a player can push a construct at most (newtons, as weights
/// here go: a 2 × 4 brick weighs about 0.1): enough to shove a small
/// hovercraft along the ground, not a buggy (each held by its friction on
/// the ground); and how quickly they bring where they push to their
/// walking speed, per second.
pub const PUSH: f32 = 3.0;
const PUSH_GRIP: f32 = 10.0;
/// Players push no faster than this (units a second).
pub const PUSH_SPEED: f32 = 600.0;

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

/// A player pushing: where (units), along which way, how fast they'd go
/// (units a second).
pub type Shove = (DVec3, DVec3, f32);

/// What raises the swell for a tick.
#[derive(Clone, Copy)]
pub struct Weathered {
    /// The world's.
    pub seed: u64,
    /// The weather clock (seconds).
    pub now: f64,
    pub forced: Option<Forced>,
    /// Whether storms do damage, and so raise waves as high as real ones.
    pub wild: bool,
}

/// Water off the rivers that runs slower than this (units a second) is still.
const STILL: f64 = 14.0;

/// What's the same for every yard for a tick.
#[derive(Default)]
pub struct Around {
    pub ground: Ground,
    /// What raises the swell.
    pub sea: Option<Weathered>,
    /// Wakes and splashes: a patch of waves round each player (by client
    /// id).
    pub waves: Vec<(u32, Patch)>,
}

impl Around {
    /// The patch of waves (x, z) is on.
    pub fn patch_at(&self, x: f64, z: f64) -> Option<&Patch> {
        nearest(self.waves.iter().map(|w| &w.1), x, z)
    }

    /// Those that reach any of `b`: with 40 players it's too many to go
    /// through for every stud of a boat.
    pub fn patches_by(&self, b: WorldBox) -> Vec<&Patch> {
        let side = (waves::SIDE as i64 * waves::CELL) as f64;
        // (And where it may be by the end of the tick.)
        let by = |lo: i64, hi: i64, c: f64| (lo as f64) < c + side + 200.0 && hi as f64 + 200.0 > c;
        (self.waves.iter())
            .map(|w| &w.1)
            .filter(|p| {
                let (cx, cz) = p.corner();
                by(b.min.x, b.max.x, cx) && by(b.min.z, b.max.z, cz)
            })
            .collect()
    }

    /// How far (units) wakes and splashes raise the water at (x, z).
    pub fn wave_height(&self, x: f64, z: f64) -> f64 {
        self.patch_at(x, z).map_or(0.0, |p| p.height(x, z))
    }

    /// The swell where (x, z) is, with no swell if none was set.
    pub fn sea_at(&self, x: f64, z: f64) -> Sea {
        match self.sea {
            Some(w) => {
                let look = weather::at(w.seed, x, z, w.now, w.forced);
                Sea::felt(w.seed, x, z, look, w.wild)
            }
            None => Sea::new(0.0),
        }
    }

    /// The current at `at` (units a second, x and z): a river's, where the
    /// water there stands at its level (`rivers.rs`), else by how it slopes.
    fn current_at(&self, pools: &Pools, at: DVec3) -> DVec2 {
        let Some(Weathered { seed, .. }) = self.sea else {
            return DVec2::ZERO;
        };
        let Some(pool) = pools.pool_at(at).filter(|p| p.fluid == Fluid::Water) else {
            return DVec2::ZERO;
        };
        match brickstead_worldgen::rivers::at(seed, at.x, at.z) {
            Some(r) if r.stands_at(pool.top) => r.dir * r.speed,
            _ if pool.top == SEA_LEVEL => DVec2::ZERO,
            _ => {
                let top = |(x, z): (i64, i64), y: f64, down: i64, up: i64| {
                    let all = pools.at(x, z).iter().filter(|p| p.fluid == Fluid::Water);
                    (all.map(|p| p.top as f64))
                        .filter(|t| (y - down as f64..=y + up as f64).contains(t))
                        .min_by(|a, b| (a - y).abs().total_cmp(&(b - y).abs()))
                };
                let column = runoff::column(at);
                let told = runoff::told(column, |(x, z)| {
                    let near = |p: &&Pool| p.fluid == Fluid::Water && (p.top - pool.top).abs() < 14;
                    let p = pools.at(x, z).iter().rfind(near)?;
                    (p.runs != [0; 2]).then(|| p.runs.map(|v| v as f32 * RUN))
                });
                let [x, z] = told.unwrap_or_else(|| {
                    let [x, z, _] = runoff::sloping(column, pool.top as f64, top);
                    [x, z]
                });
                // (Tops are whole units here: what lies level may differ by
                // one, and mustn't keep what floats there awake.)
                let v = DVec2::new(x as f64, z as f64);
                if v.length() < STILL { DVec2::ZERO } else { v }
            }
        }
    }
}

/// Of `patches` that (x, z) is on, the one whose middle is nearest.
pub fn nearest<'a>(
    patches: impl IntoIterator<Item = &'a Patch>,
    x: f64,
    z: f64,
) -> Option<&'a Patch> {
    let half = (waves::SIDE as i64 * waves::CELL / 2) as f64;
    (patches.into_iter())
        .map(|p| {
            let (cx, cz) = p.corner();
            ((x - cx - half).abs().max((z - cz - half).abs()), p)
        })
        .filter(|(d, _)| *d < half)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p)| p)
}

/// The water by a body, for a tick: the swell, the current, and whether
/// wakes or splashes are rocking it.
#[derive(Clone, Copy)]
pub struct Felt {
    pub sea: Sea,
    pub current: DVec2,
    pub stirred: bool,
}

impl Felt {
    /// Whether what floats there can't rest.
    pub fn moves(&self) -> bool {
        self.sea.most() > 0.0 || self.current != DVec2::ZERO || self.stirred
    }
}

/// A body in a yard.
pub struct Loose {
    pub handle: RigidBodyHandle,
    /// The bounds of its colliders as of the last step (units).
    pub bounds: WorldBox,
    /// How far it reaches from the middle it turns about (units).
    pub reach: f64,
    /// Where it can go without meeting what's in other yards.
    pub room: Option<WorldBox>,
    /// The limbs it has, if it's big, and the room each has for a few ticks.
    pub limbs: Vec<Limb>,
    pub rooms: Vec<WorldBox>,
    /// The ground and the water it needs there, or each limb does; none
    /// while nothing's asked for it (it's held, or its yard's asleep).
    pub cover: Option<Vec<(Blocks, Blocks)>>,
    /// What it's made of, for floating.
    pub parts: Vec<Part>,
    /// The water by it as last looked, and whether that will do for the
    /// rest of the tick.
    pub cells: Vec<Soaked>,
    pub soaked: bool,
    /// How it's driven, if it is.
    pub driver: Option<Driver>,
    /// Held still while nobody's near to see it (`Physics::hold`).
    pub held: bool,
    /// Whether any of it was in the water when last looked, and whether
    /// that kept it awake.
    pub wet: bool,
    pub afloat: bool,
    /// The ropes tying it to the world.
    pub ties: Vec<Tie>,
    /// Players pushing it this tick.
    pub shoves: Vec<Shove>,
    /// The water by it, this tick.
    pub felt: Option<Felt>,
    /// Its wheels for rails, if it has any.
    pub rails: Option<Railed>,
    /// Its couplers.
    pub hooks: Vec<Hook>,
}

pub struct Yard {
    pub rapier: PhysicsWorld,
    /// Where that is.
    pub origin: Origin,
    pub bodies: BTreeMap<BodyId, Loose>,
    /// The ground's colliders, a block at a time.
    solids: Map<IVec3, (Arc<Vec<Solid>>, Vec<ColliderHandle>)>,
    pub pools: Pools,
    /// The blocks its bodies need round them.
    wanted: Set<IVec3>,
    wanted_wet: Set<IVec3>,
    /// Whether that, or something in those, has changed.
    pub stale: bool,
    /// Whether what its bodies touch changed, so they have to be looked at
    /// though they're asleep.
    pub disturbed: bool,
    /// Whether bodies came from another yard since the last tick.
    fresh: bool,
    /// How many ticks everything has been asleep.
    pub idle: u32,
    /// Which couplers hold on to each other (`couplings.rs`).
    pub coupled: Vec<((BodyId, usize), (BodyId, usize))>,
    /// The weather clock at this substep.
    pub now: f64,
    /// Whether blows are looked for, and those of this tick.
    pub minds_blows: bool,
    pub blows: Vec<Blow>,
}

/// (x, z) of a wave cell and how much the water there is raised.
pub type Stirred = Vec<((i64, i64), f64)>;

impl Yard {
    pub fn new(dt: f32, origin: Origin) -> Self {
        let mut rapier = PhysicsWorld::new();
        rapier.gravity = rapier3d::math::Vector::new(0.0, -GRAVITY, 0.0);
        rapier.integration_parameters.dt = dt;
        Self {
            rapier,
            origin,
            bodies: BTreeMap::new(),
            solids: Map::default(),
            pools: Pools::default(),
            wanted: Set::default(),
            wanted_wet: Set::default(),
            stale: false,
            disturbed: false,
            fresh: false,
            idle: 0,
            coupled: Vec::new(),
            now: 0.0,
            minds_blows: false,
            blows: Vec::new(),
        }
    }

    pub fn body(&self, id: BodyId) -> &RigidBody {
        &self.rapier.bodies[self.bodies[&id].handle]
    }

    pub fn body_mut(&mut self, id: BodyId) -> &mut RigidBody {
        &mut self.rapier.bodies[self.bodies[&id].handle]
    }

    /// Where the first of its bodies is.
    pub fn first_at(&self) -> Option<DVec3> {
        let b = self.bodies.values().next()?;
        Some(self.origin.pose_of(&self.rapier.bodies[b.handle]).0)
    }

    /// How long it takes to step, very roughly in half microseconds, for
    /// sharing yards out.
    pub fn weight(&self) -> usize {
        (self.bodies.values())
            .map(|b| {
                let driven = if b.driver.is_some() { 400 } else { 0 };
                let wet = if b.wet { b.cells.len() } else { 0 };
                driven + 10 * b.parts.len() + wet
            })
            .sum()
    }

    /// Whether anything in it moves, or may start to: nothing that's held.
    pub fn is_awake(&self, around: &Around) -> bool {
        self.bodies.values().filter(|b| !b.held).any(|b| {
            self.disturbed
                || !self.rapier.bodies[b.handle].is_sleeping()
                || b.afloat
                || b.driver.is_some()
                || b.wet && self.feel(b, around).moves()
        })
    }

    fn feel(&self, b: &Loose, around: &Around) -> Felt {
        let (at, _) = self.origin.pose_of(&self.rapier.bodies[b.handle]);
        Felt {
            sea: around.sea_at(at.x, at.z),
            current: around.current_at(&self.pools, at),
            stirred: (around.patch_at(at.x, at.z)).is_some_and(|p| p.moving(at.x, at.z)),
        }
    }

    /// Take body `id` out, with its colliders, to put into another yard.
    pub fn take_out(&mut self, id: BodyId) -> (Loose, RigidBody, Vec<Collider>) {
        let loose = self.bodies.remove(&id).expect("it's in this yard");
        let body = &self.rapier.bodies[loose.handle];
        let colliders = (body.colliders().iter())
            .map(|&c| self.rapier.colliders[c].clone())
            .collect();
        let body = (self.rapier)
            .remove_body_with_colliders(loose.handle, true)
            .expect("it's there");
        self.stale = true;
        (loose, body, colliders)
    }

    /// Put in a body taken out of another with its middle at `origin`, just
    /// as it was.
    pub fn put_in(
        &mut self,
        id: BodyId,
        (mut loose, mut body, colliders): (Loose, RigidBody, Vec<Collider>),
        origin: Origin,
    ) {
        let shift = origin.shift(self.origin);
        if shift != DVec3::ZERO {
            // (Where it's going to, if it's moved by hand.)
            let mut next = *body.next_position();
            next.translation = self.origin.to(origin.from(next.translation));
            let at = self.origin.to(origin.from(body.translation()));
            body.set_translation(at, false);
            if body.is_kinematic() {
                body.set_next_kinematic_position(next);
            }
            let by = (shift / UNITS_PER_METRE).as_vec3();
            let sticks = loose.driver.iter_mut().flat_map(|d| &mut d.sticks);
            sticks.flatten().for_each(|s| *s += by);
        }
        loose.handle = self.rapier.insert_body(body);
        for c in colliders {
            self.rapier.insert_collider(c, Some(loose.handle));
        }
        // (It came with its mass, and was given that of each collider again.)
        let world = &mut self.rapier;
        world.bodies[loose.handle].recompute_mass_properties_from_colliders(&world.colliders);
        self.bodies.insert(id, loose);
        (self.stale, self.fresh) = (true, true);
    }

    /// Whether any ground is kept round its bodies.
    pub fn has_ground(&self) -> bool {
        !self.solids.is_empty() || !self.pools.is_empty()
    }

    /// Look which blocks it needs, and which of them `ground` doesn't have.
    pub fn survey(&mut self, ground: &Ground, missing: &mut Set<Missing>) {
        self.wanted.clear();
        self.wanted_wet.clear();
        for (solid, wet) in self.bodies.values().flat_map(|b| b.cover.iter().flatten()) {
            self.wanted.extend(solid.iter());
            self.wanted_wet.extend(wet.iter());
        }
        let solid = self
            .wanted
            .iter()
            .filter(|a| !ground.solids.contains_key(*a));
        missing.extend(solid.map(|&a| Missing::Solid(a)));
        let wet = (self.wanted_wet.iter()).filter(|a| !ground.wets.contains_key(*a));
        missing.extend(wet.map(|&a| Missing::Wet(a)));
    }

    pub fn wants_any(&self, of: &Set<IVec3>) -> bool {
        of.iter()
            .any(|a| self.wanted.contains(a) || self.wanted_wet.contains(a))
    }

    /// Add the blocks it wants to `all`.
    pub fn all_wanted(&self, all: &mut Set<IVec3>) {
        all.extend(self.wanted.iter().chain(&self.wanted_wet));
    }

    /// Have the ground and the water it needs, and no more. Colliders that
    /// stay as they were are left alone, so what rests on them does too.
    fn lay_ground(&mut self, around: &Around) {
        let old: Vec<IVec3> = (self.solids.keys())
            .filter(|a| !self.wanted.contains(*a))
            .copied()
            .collect();
        for at in old {
            for h in self.solids.remove(&at).into_iter().flat_map(|s| s.1) {
                self.rapier.remove_collider(h);
            }
        }
        for at in &self.wanted {
            let Some(want) = around.ground.solids.get(at) else {
                continue;
            };
            let have = self.solids.get(at);
            if have.is_some_and(|h| Arc::ptr_eq(&h.0, want) || h.0 == *want) {
                continue;
            }
            // Both are in order, so what's in both is found going along them.
            let (was, handles) = self.solids.remove(at).unwrap_or_default();
            let mut was = was.iter().zip(handles).peekable();
            let mut now = Vec::with_capacity(want.len());
            for b in want.iter() {
                while let Some((_, h)) = was.next_if(|o| ground::key(o.0) < ground::key(b)) {
                    self.rapier.remove_collider(h);
                }
                if let Some((_, h)) = was.next_if(|o| o.0 == b) {
                    now.push(h);
                    continue;
                }
                let (half, mid) = extents(b.0);
                let mut collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                    .translation(self.origin.to(mid))
                    .friction(1.0);
                if b.1 != 0 {
                    collider = collider
                        .user_data(COVERED + b.1 as u128)
                        .active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS);
                }
                if b.1 & ICY != 0 {
                    collider = collider
                        .friction(ICE_FRICTION)
                        .friction_combine_rule(CoefficientCombineRule::Min);
                }
                now.push(self.rapier.insert_collider(collider, None));
            }
            for (_, h) in was {
                self.rapier.remove_collider(h);
            }
            self.solids.insert(*at, (want.clone(), now));
        }
        // From the bottom up.
        let mut wet: Vec<(&IVec3, &Arc<Wet>)> = (self.wanted_wet.iter())
            .filter_map(|at| Some((at, around.ground.wets.get(at)?.as_ref()?)))
            .collect();
        wet.sort_unstable_by_key(|(at, _)| (at.x, at.z, at.y));
        let tiles = (wet.chunk_by(|a, b| (a.0.x, a.0.z) == (b.0.x, b.0.z)))
            .map(|column| {
                let parts: Vec<Arc<Wet>> = column.iter().map(|c| c.1.clone()).collect();
                ((column[0].0.x, column[0].0.z), Wet::stacked(&parts))
            })
            .collect();
        self.pools = Pools::new(tiles, around.sea.map(|s| s.seed));
    }

    /// Held bodies stay asleep, whatever would wake them: something
    /// touching them, or the world going from round them.
    fn keep_held(&mut self) {
        for b in self.bodies.values().filter(|b| b.held) {
            let body = &mut self.rapier.bodies[b.handle];
            if !body.is_sleeping() {
                body.sleep();
            }
        }
    }

    /// Whether all in it goes where it's put, whatever's there: what turns on
    /// turntables, with nothing loose by it.
    pub fn is_led(&self) -> bool {
        (self.bodies.values())
            .all(|b| b.driver.is_none() && !b.held && self.rapier.bodies[b.handle].is_kinematic())
    }

    /// A tick of one where that's so: all go where they're to be, as Rapier
    /// would have them, without four steps of it for each to find that
    /// they touch nothing.
    pub fn lead(&mut self, around: &Around) {
        if std::mem::take(&mut self.stale) {
            self.lay_ground(around);
        }
        self.disturbed = false;
        let world = &mut self.rapier;
        for b in self.bodies.values_mut() {
            let body = &mut world.bodies[b.handle];
            let to = *body.next_position();
            body.set_position(to, false);
            b.shoves.clear();
        }
        (world.bodies).propagate_modified_body_positions_to_colliders(&mut world.colliders);
        for b in self.bodies.values_mut() {
            b.bounds = bounds_of(&self.rapier, self.origin, b.handle);
        }
    }

    /// A tick: every substep, driven bodies drive and water holds things up.
    /// Returns how its bodies stirred the water.
    pub fn tick(&mut self, around: &Around) -> Stirred {
        if std::mem::take(&mut self.stale) {
            self.lay_ground(around);
        }
        if std::mem::take(&mut self.fresh) {
            // (Or its wheels would find no ground to stand on at first:
            // Rapier only looks for what's new when it steps.)
            let world = &mut self.rapier;
            for (h, c) in world.colliders.iter() {
                let params = &world.integration_parameters;
                world.broad_phase.set_aabb(params, h, c.compute_aabb());
            }
        }
        self.disturbed = false;
        for id in self.ids(|_| true) {
            let b = &self.bodies[&id];
            let felt = (!b.held && !self.pools.is_empty()).then(|| self.feel(b, around));
            let b = self.bodies.get_mut(&id).expect("just seen");
            (b.felt, b.soaked) = (felt, false);
        }
        self.keep_held();
        self.weigh();
        self.couple();
        self.share_rounds();
        let led = self.led();
        let dt = self.rapier.integration_parameters.dt as f64;
        for n in 0..SUBSTEPS {
            self.now = around.sea.map_or(0.0, |s| s.now) + n as f64 * dt;
            for (_, b) in self.rapier.bodies.iter_mut() {
                if b.is_dynamic() && !b.is_sleeping() {
                    // Both: torques are kept apart from forces, and would
                    // otherwise pile up substep after substep.
                    b.reset_forces(false);
                    b.reset_torques(false);
                }
            }
            self.run_on_rails();
            for id in self.ids(|b| b.driver.is_some()) {
                self.push(id, around);
            }
            self.float(around, SUBSTEPS - 1 - n);
            self.pull();
            self.shove();
            self.hold_together();
            for l in &led {
                let to = l.at((n + 1) as f32 / SUBSTEPS as f32);
                self.rapier.bodies[l.body].set_next_kinematic_position(to);
            }
            let before = self.minds_blows.then(|| self.courses());
            self.rapier.step_with_events(&Seams, &());
            if let Some(before) = before {
                self.feel_blows(before);
            }
            self.keep_held();
        }
        for b in self.bodies.values_mut() {
            b.shoves.clear();
            b.bounds = bounds_of(&self.rapier, self.origin, b.handle);
        }
        self.stir(around, dt * SUBSTEPS as f64)
    }

    /// Take fewer rounds to solve a crowd: that's most of what one costs. What's
    /// few is cheap, and with fewer a heavy thing on a light one may take long
    /// to rest (tech-design.md §7.6 has the numbers).
    fn share_rounds(&mut self) {
        let moves = |b: &&Loose| {
            let body = &self.rapier.bodies[b.handle];
            body.is_dynamic() && !body.is_sleeping()
        };
        let crowded = self.bodies.values().filter(moves).count() > CROWD;
        let rounds = if crowded { CROWDED } else { ROUNDS };
        self.rapier.integration_parameters.num_solver_iterations = rounds;
        // (What's driven gets on a little worse with fewer: uphill a buggy is
        // 7% slower.)
        for b in self.bodies.values().filter(|b| b.driver.is_some()) {
            let body = &mut self.rapier.bodies[b.handle];
            if body.additional_solver_iterations() != ROUNDS - rounds {
                body.set_additional_solver_iterations(ROUNDS - rounds);
            }
        }
    }

    /// What goes where it's put, and where to this tick.
    fn led(&self) -> Vec<Led> {
        (self.rapier.bodies.iter())
            .filter(|(_, b)| b.is_kinematic() && !b.is_sleeping())
            .map(|(body, b)| Led {
                body,
                from: *b.position(),
                to: *b.next_position(),
            })
            .collect()
    }

    /// The bodies `which` says.
    pub fn ids(&self, which: impl Fn(&Loose) -> bool) -> Vec<BodyId> {
        let of = self.bodies.iter().filter(|(_, b)| which(b));
        of.map(|(&id, _)| id).collect()
    }

    /// The pull of each taut rope on what it holds: along it, and only
    /// ever inwards.
    fn pull(&mut self) {
        for loose in self.bodies.values() {
            let b = &mut self.rapier.bodies[loose.handle];
            if loose.ties.is_empty() || b.is_sleeping() {
                continue;
            }
            let (middle, rot): (DVec3, DQuat) = self.origin.pose_of(b);
            for t in &loose.ties {
                let at = middle + rot * t.at;
                let line = t.to - at;
                let over = line.length() - t.length;
                if over <= 0.0 {
                    continue;
                }
                let way = line.normalize().as_vec3();
                let out = -gv(b.velocity_at_point(self.origin.to(at))).dot(way);
                let pull = ROPE_STIFF * ROPE_STIFF * (over / UNITS_PER_METRE) as f32
                    + 2.0 * ROPE_DAMPING * ROPE_STIFF * out;
                let pull = pull.max(0.0) * b.mass();
                b.add_force_at_point(rv(way * pull), self.origin.to(at), false);
            }
        }
    }

    /// Each push this tick: towards the player's walking speed where
    /// they push, no harder than a player can; whether that moves it is up
    /// to its weight and what holds it.
    fn shove(&mut self) {
        for loose in self.bodies.values() {
            for &(at, dir, speed) in &loose.shoves {
                let b = &mut self.rapier.bodies[loose.handle];
                let point = self.origin.to(at);
                let dir: Vec3 = dir.as_vec3();
                let v = gv(b.velocity_at_point(point)).dot(dir);
                let want = speed / UNITS_PER_METRE as f32;
                let f = ((want - v) * b.mass() * PUSH_GRIP).clamp(0.0, PUSH);
                b.add_force_at_point(rv(dir * f), point, true);
            }
        }
    }
}

/// A body that goes where it's put, and its way there over a tick. All of it
/// in the first substep, it'd be four times as fast and then stand, and throw
/// off what's on it.
struct Led {
    body: RigidBodyHandle,
    from: rapier3d::math::Pose,
    to: rapier3d::math::Pose,
}

impl Led {
    /// Where it is `t` of the way (0 to 1).
    fn at(&self, t: f32) -> rapier3d::math::Pose {
        let (a, b) = (&self.from, &self.to);
        rapier3d::math::Pose::from_parts(
            a.translation.lerp(b.translation, t),
            a.rotation.slerp(b.rotation, t),
        )
    }
}

/// The `user_data` of ground some of whose faces are covered, or that's icy:
/// which, added to this.
const COVERED: u128 = 0x100;

/// How well anything holds on ice, of how it does elsewhere. (Real ice is
/// about as slippery; wheels still get a car going, slowly.)
pub const ICE_FRICTION: f32 = 0.08;

/// Whether a collider with this `user_data` is icy ground.
pub fn is_icy(user_data: u128) -> bool {
    user_data >= COVERED && user_data as u8 & ICY != 0
}

/// Keeps what slides over the ground from catching on its seams: where a
/// body's edge has sunk in a hair, the side of the next box looks as good a
/// way out as up. But no one can touch a side with something against it.
struct Seams;

impl PhysicsHooks for Seams {
    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        let ModifiableContacts::Rigid(m) = &mut context.contacts else {
            return;
        };
        let sides = [(context.collider1, 1.0), (context.collider2, -1.0)];
        for (collider, out) in sides {
            let covered = context.colliders[collider].user_data;
            if covered < COVERED {
                continue;
            }
            let normal = gv(*m.normal) * out;
            let axis = normal.abs().max_position();
            if normal[axis].abs() > 0.99 && covered as u8 & face(axis, normal[axis] > 0.0) != 0 {
                m.solver_contacts.clear();
            }
        }
    }
}

/// The bounds of body `h`'s colliders (units).
pub fn bounds_of(rapier: &PhysicsWorld, origin: Origin, h: RigidBodyHandle) -> WorldBox {
    let mut min = DVec3::INFINITY;
    let mut max = DVec3::NEG_INFINITY;
    for &c in rapier.bodies[h].colliders() {
        let aabb = rapier.colliders[c].compute_aabb();
        min = min.min(origin.from(aabb.mins));
        max = max.max(origin.from(aabb.maxs));
    }
    WorldBox {
        min: min.floor().as_i64vec3(),
        max: max.ceil().as_i64vec3(),
    }
}
