//! Constructs: bricks out of the world, moving as one rigid body. How they
//! come loose, and their tick.

use std::collections::{HashMap, HashSet};

use brickstead_common::cable::{self, Cable, Mooring};
use brickstead_common::colour;
use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::plumb::{self, Fixture, Says};
use brickstead_common::power::{self, Role, Roles};
use brickstead_common::protocol::{EditOp, FAR_MOVES, Moved, ServerMsg, WireBrick};
use brickstead_common::quick::Set;
use brickstead_common::rules::Storms;
use brickstead_common::shape::{PartLook, ShapeRegistry};
use brickstead_common::world::{Brick, World};
use glam::{DVec3, I64Vec3};

use crate::berths;
use crate::driving::Driving;
use crate::physics::{BodyId, Physics, Weathered};
use crate::rotor;
use crate::saving::{SavedConstruct, Stored, put_by, taken_out};
use crate::sections::sections_round;
use crate::{FORGET_RADIUS, Server};

/// Bricks out of the world, moving as one rigid body: they fell, or are a
/// vehicle. They stay a body (asleep once at rest, and saved as one) until
/// a player sets them back into the world (`ClientMsg::Settle`).
pub(crate) struct Construct {
    pub id: u32,
    /// Where the bricks were when they came loose.
    pub bricks: Vec<Brick>,
    /// How they hold together, once that's been needed.
    pub joints: Option<crate::apart::Studs>,
    /// The point its pose turns around, in units.
    pub centre: I64Vec3,
    pub body: BodyId,
    /// Whether clients were last told where it is as it fell asleep.
    pub asleep: bool,
    /// How high the water at its middle stood as it did, if there was any, once
    /// that's been looked at (`lifted.rs`).
    pub water: Option<Option<i64>>,
    /// Who's driving it, if it's a vehicle being driven.
    pub ride: Option<Driving>,
    /// The turntable it turns on, if it's a turning structure (§5.5).
    pub rotor: Option<rotor::Rotor>,
    /// The cables strung between its bricks, where they were when it came
    /// loose.
    pub cables: Vec<Cable>,
    /// The ropes tying it to the world.
    pub ropes: Vec<Mooring>,
    /// The berth it lies at, if it's a boat nobody has taken
    /// (`berths.rs`): put away when nobody's near, and not saved.
    pub berth: Option<(i64, i64)>,
    /// A small bit broken off, that's cleared away at this tick (and not
    /// saved).
    pub crumb: Option<u64>,
    /// The tick a player last did something with it, or it came to be.
    pub tended: u64,
    /// Its machinery, once it's run: while it's driven, and after it if that
    /// goes on with nobody aboard (`parked.rs`); how that was when it was
    /// saved, till then; the tick it's been worked out to, and whether its
    /// logic is still at it. And what its pilot holds.
    pub machine: Option<brickstead_common::machine::Machine>,
    pub parked: Option<crate::saving::Parked>,
    pub rested: u64,
    pub stirs: bool,
    pub input: brickstead_common::power::Input,
    /// Its pipes and fibres lit, as players were last told.
    pub lit: Vec<([i64; 3], i8)>,
    /// How full its batteries are, 0 to 1, by brick position (as in
    /// `bricks`), when its machine last stopped; and their gauges as
    /// players were last told.
    pub fills: HashMap<I64Vec3, f32>,
    /// How its plumbing looks, which stays as it is while it's loose; and
    /// its tanks, whose `fills` are what's in them.
    pub still: Still,
    pub levels: Vec<([i64; 3], u8)>,
    /// How its logic parts look, its lamps that are lit, and whether it's
    /// driven, as players were last told.
    pub looks: Vec<([i64; 3], u32)>,
    pub lamps: Vec<[i64; 3]>,
    pub crewed: bool,
    /// How the ground is about it, while it's driven (`road.rs`).
    pub weathered: Option<crate::road::Weathered>,
}

/// What a construct's plumbing is and looks like.
#[derive(Clone, Debug, Default)]
pub(crate) struct Still {
    pub looks: Vec<([i64; 3], u32)>,
    tanks: HashSet<I64Vec3>,
    /// Whether it has a battery or panel, and a lamp or panel: something goes
    /// on by itself.
    pub wired: bool,
}

impl Still {
    fn of(
        reg: &ShapeRegistry,
        bricks: &[Brick],
        cables: &[Cable],
        fills: &HashMap<I64Vec3, f32>,
    ) -> Self {
        let roles = Roles::new(reg);
        let panel = |b: &Brick| roles.is_panel(b.kind.shape);
        let mut from = bricks
            .iter()
            .filter(|b| panel(b) || roles.is_battery(b.kind.shape));
        let wired = from.next().is_some()
            && (bricks.iter()).any(|b| panel(b) || b.kind.colour == colour::LAMP);
        let mut out = Self {
            wired,
            ..Self::default()
        };
        if !bricks.iter().any(|b| roles.fixture(b.kind.shape).is_some()) {
            return out;
        }
        let mut world = World::new();
        for &b in bricks {
            let _ = world.place(reg, b);
        }
        let mut parts: Vec<_> = (world.sections())
            .flat_map(|(pos, s)| power::parts(reg, &roles, pos.origin(), s.iter().map(|(_, b)| b)))
            .collect();
        parts.extend(power::cable_parts(cables.iter().copied()));
        for (i, arms) in plumb::plumbing(&parts, |_| false).arms {
            out.looks.push((parts[i].pos.to_array(), arms));
        }
        for p in &parts {
            let look = match p.role {
                Role::Plumb(f @ Fixture::Tank(_), _) => {
                    out.tanks.insert(p.pos);
                    plumb::tank_look(f, fills.get(&p.pos).map_or(0, |f| f.round() as i64))
                }
                Role::Plumb(Fixture::Pump { .. }, _) => Says::Aboard.on(PartLook::default()),
                _ => continue,
            };
            if look != PartLook::default() {
                out.looks.push((p.pos.to_array(), look.0));
            }
        }
        out.looks.sort_unstable();
        out
    }
}

impl Construct {
    /// How full its batteries are now, by brick position.
    pub(crate) fn fills_now(&self) -> HashMap<I64Vec3, f32> {
        match &self.machine {
            // (What's in its tanks the machine doesn't know.)
            Some(m) => {
                let mut fills = self.fills.clone();
                fills.extend(m.fills());
                fills
            }
            None => self.fills.clone(),
        }
    }

    /// Its batteries' gauges now, by brick position, sorted.
    pub(crate) fn levels_now(&self) -> Vec<([i64; 3], u8)> {
        let mut out: Vec<([i64; 3], u8)> = match &self.machine {
            Some(m) => m
                .levels()
                .into_iter()
                .map(|(p, l)| (p.to_array(), l))
                .collect(),
            None => self
                .fills
                .iter()
                .filter(|(p, _)| !self.still.tanks.contains(p))
                .map(|(p, &f)| {
                    let g = brickstead_common::power::GAUGE as f32;
                    (p.to_array(), (f * g).round().clamp(0.0, g) as u8)
                })
                .collect(),
        };
        out.sort_unstable();
        out
    }

    /// As it's put by.
    pub(crate) fn stored(&self, physics: &Physics, reg: &ShapeRegistry) -> Stored {
        let (at, rot) = physics.pose(self.body);
        let it = SavedConstruct {
            id: self.id,
            bricks: self.bricks.iter().map(put_by).collect(),
            centre: self.centre.to_array(),
            at: at.to_array(),
            rot: rot.to_array(),
            rotor: self.rotor.map(|r| {
                (
                    r.hub.to_array(),
                    r.pivot.to_array(),
                    r.axis,
                    r.angle,
                    r.last,
                )
            }),
            cables: self.cables.clone(),
            fills: (self.fills_now().into_iter())
                .map(|(p, f)| (p.to_array(), f))
                .collect(),
            ropes: self.ropes.clone(),
            parked: self.parked_now(),
        };
        Stored::new(it, self.tended, reg)
    }

    /// One that was put by, last seen to at `tended`: asleep where it was,
    /// and held there. None if nothing of it is left.
    pub(crate) fn saved(
        s: SavedConstruct,
        tended: u64,
        reg: &ShapeRegistry,
        physics: &mut Physics,
    ) -> Option<Self> {
        let bricks: Vec<Brick> = s.bricks.iter().filter_map(|w| taken_out(w, reg)).collect();
        if bricks.is_empty() {
            return None;
        }
        let centre = I64Vec3::from_array(s.centre);
        let body = physics.add_body(reg, &bricks, centre, DVec3::ZERO, DVec3::ZERO);
        let rot = glam::DQuat::from_array(s.rot).normalize();
        physics.place_asleep(body, DVec3::from_array(s.at), rot);
        let rotor = s.rotor.map(|(hub, pivot, axis, angle, last)| rotor::Rotor {
            hub: I64Vec3::from_array(hub),
            pivot: I64Vec3::from_array(pivot),
            axis,
            angle,
            last,
        });
        if rotor.is_some() {
            physics.set_kinematic(body);
        } else {
            // (It may have been held on its way down, or afloat.)
            physics.hold_saved(body);
        }
        if !s.ropes.is_empty() {
            physics.tie(body, crate::berths::ties(&s.ropes, centre));
        }
        let mut c = Self {
            id: s.id,
            bricks,
            joints: None,
            centre,
            body,
            asleep: true,
            water: None,
            ride: None,
            rotor,
            cables: s.cables,
            ropes: s.ropes,
            berth: None,
            crumb: None,
            tended,
            machine: None,
            parked: s.parked,
            rested: 0,
            stirs: false,
            input: Default::default(),
            lit: Vec::new(),
            lamps: Vec::new(),
            crewed: false,
            weathered: None,
            fills: (s.fills.into_iter())
                .map(|(p, f)| (I64Vec3::from_array(p), f))
                .collect(),
            levels: Vec::new(),
            looks: Vec::new(),
            still: Still::default(),
        };
        c.still = Still::of(reg, &c.bricks, &c.cables, &c.fills);
        c.looks = c.still.looks.clone();
        c.levels = c.levels_now();
        Some(c)
    }

    /// All there is to tell a player who hasn't heard of it.
    pub(crate) fn spawned_msgs(&self, physics: &Physics) -> Vec<ServerMsg> {
        let mut out = vec![ServerMsg::ConstructSpawn {
            id: self.id,
            bricks: self.bricks.iter().map(WireBrick::new).collect(),
            centre: self.centre.to_array(),
            cables: self.cables.clone(),
        }];
        if !self.ropes.is_empty() {
            out.push(self.moored_msg());
        }
        if !self.lit.is_empty() || !self.levels.is_empty() || !self.looks.is_empty() {
            out.push(self.lit_msg());
        }
        let at = physics.motion(self.id, self.body, self.centre);
        out.push(ServerMsg::ConstructsMove(vec![at]));
        out
    }

    /// What to tell players of the ropes tying it to the world.
    pub(crate) fn moored_msg(&self) -> ServerMsg {
        ServerMsg::Moored {
            id: self.id,
            ropes: self.ropes.clone(),
        }
    }

    /// What to tell players of what's lit on it and its batteries.
    pub(crate) fn lit_msg(&self) -> ServerMsg {
        ServerMsg::ConstructLit {
            id: self.id,
            lamps: self.lamps.clone(),
            crewed: self.crewed,
            pipes: self.lit.clone(),
            batteries: self.levels.clone(),
            looks: self.looks.clone(),
        }
    }
}

/// Constructs further than this from every player (units, horizontally)
/// are held still: as far as anyone's sent the world.
pub(crate) const WATCHED: f64 = (FORGET_RADIUS * SECTION_SIZE) as f64;

/// How many held ones are let go in a tick at most, and of how many it's
/// looked whether they can be.
const LET_GO: usize = 8;
const LOOKED_AT: usize = 64;

/// Every how many ticks a client is told where a moving construct is that's
/// `far` (units) from it: each while it's over ground the client has, and
/// less often past that.
fn told_every(far: f64) -> u64 {
    if far < WATCHED {
        1
    } else if far < 4.0 * WATCHED {
        FAR_MOVES
    } else {
        8 * FAR_MOVES
    }
}
/// How fast a cut construct starts tipping over, away from whoever cut
/// it, in rad/s. It pivots about its base.
pub(crate) const TOPPLE_SPIN: f64 = 4.0;

impl Server {
    /// Take `bricks` out of the world and make them a construct, pushed
    /// over away from `cutter` if given; what lay on them falls too.
    /// Returns its index.
    pub(crate) fn lift_out(&mut self, bricks: Vec<Brick>, cutter: Option<DVec3>) -> usize {
        // Cables strung between its bricks go with it; those to anything
        // else come down. Each its own edit, before the bricks'.
        // (Nearly always there are none about, and every stud is a place
        // for a rope.)
        let round: Set<SectionPos> = bricks
            .iter()
            .map(|b| SectionPos::containing(b.pos))
            .collect();
        let strung = self.constructs.iter().any(|c| !c.ropes.is_empty())
            || (round.into_iter()).any(|s| !self.world.cables_near(s, 2).is_empty());
        let exits: HashSet<I64Vec3> = bricks
            .iter()
            .filter(|_| strung)
            .flat_map(|b| cable::all_exits(&self.reg, b))
            .map(|(p, _)| p)
            .collect();
        let near = self.cables_at(&exits);
        self.untie_from(|p| exits.contains(&p));
        let mut cables = Vec::new();
        for c in near {
            let whole = exits.contains(&c.a()) && exits.contains(&c.b());
            if let Some(section) = self.world.remove_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Uncable(c), None);
                if whole {
                    cables.push(c);
                }
            }
        }
        self.take_out_all(&bricks);
        // Its batteries take their charge with them.
        let fills: HashMap<I64Vec3, f32> = bricks
            .iter()
            .filter_map(|b| Some((b.pos, self.grid.take_fill(b.pos)?)))
            .collect();
        log::debug!("{} bricks fall", bricks.len());
        let mut freed = Vec::new();
        for b in &bricks {
            self.unrest_above(b, &mut freed);
        }
        let k = self.add_construct(bricks, cables, fills, cutter);
        self.detach_unsupported(freed, None);
        k
    }

    /// The bounds of all of `bricks`, of which there are some.
    pub(crate) fn around(&self, bricks: &[Brick]) -> WorldBox {
        (bricks.iter().map(|b| self.reach(b)))
            .reduce(|a, b| WorldBox {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            })
            .expect("components are not empty")
    }

    /// Make a construct of `bricks`, with the `cables` between them and
    /// their batteries as full as `fills` says, pushed over away from
    /// `cutter` if given. Returns its index.
    pub(crate) fn add_construct(
        &mut self,
        bricks: Vec<Brick>,
        cables: Vec<Cable>,
        fills: HashMap<I64Vec3, f32>,
        cutter: Option<DVec3>,
    ) -> usize {
        self.next_construct += 1;
        let id = self.next_construct;
        let wire: Vec<WireBrick> = bricks.iter().map(WireBrick::new).collect();
        let bounds = self.around(&bricks);
        let centre = (bounds.min + bounds.max) / 2;
        // Topple away from whoever cut it.
        let away = cutter
            .map(|p| centre.as_dvec3() - p)
            .map(|d| DVec3::new(d.x, 0.0, d.z).normalize_or_zero())
            .unwrap_or_default();
        let spin = DVec3::Y.cross(away) * TOPPLE_SPIN;
        // Turning about the base, not the centre: the centre moves.
        let push = away * TOPPLE_SPIN * (centre.y - bounds.min.y) as f64;
        let body = self
            .physics
            .add_body(&self.reg, &bricks, centre, spin, push);
        for c in &mut self.clients {
            c.send(ServerMsg::ConstructSpawn {
                id,
                bricks: wire.clone(),
                centre: centre.to_array(),
                cables: cables.clone(),
            });
        }
        self.constructs_unsaved = true;
        let still = Still::of(&self.reg, &bricks, &cables, &fills);
        self.constructs.push(Construct {
            id,
            bricks,
            joints: None,
            centre,
            body,
            asleep: false,
            water: None,
            ride: None,
            rotor: None,
            cables,
            ropes: Vec::new(),
            berth: None,
            crumb: None,
            tended: self.ticks,
            machine: None,
            parked: None,
            rested: self.ticks,
            stirs: false,
            input: Default::default(),
            lit: Vec::new(),
            lamps: Vec::new(),
            crewed: false,
            weathered: None,
            still,
            fills,
            levels: Vec::new(),
            looks: Vec::new(),
        });
        let k = self.constructs.len() - 1;
        self.light_up(k);
        k
    }

    /// Client `i`, walking into construct `id`, pushes it (if it's near
    /// enough to and isn't driving it), for the next tick.
    pub(crate) fn push(&mut self, i: usize, id: u32, at: DVec3, dir: DVec3, speed: f32) {
        const NEAR: f64 = 150.0;
        let client = &self.clients[i];
        let Some(eye) = client.pos else {
            return;
        };
        let Some(k) = self.constructs.iter().position(|c| c.id == id) else {
            return;
        };
        let c = &mut self.constructs[k];
        let bounds = self.physics.bounds(c.body);
        let near = |p: DVec3| {
            p.cmpge(bounds.min.as_dvec3() - NEAR).all()
                && p.cmple(bounds.max.as_dvec3() + NEAR).all()
        };
        if c.ride.as_ref().is_some_and(|r| r.client == client.id)
            || c.rotor.is_some()
            || !dir.is_finite()
            || !speed.is_finite()
            || eye.distance(at) > NEAR
            || !near(at)
        {
            return;
        }
        c.asleep = false;
        c.tended = self.ticks;
        // (Somebody cares for it.)
        c.crumb = c.crumb.map(|_| self.ticks + crate::apart::CLEARED);
        self.physics.shove_body(c.body, at, dir, speed);
        // (A boat stays where it's tied. What isn't goes where it's pushed.)
        if self.constructs[k].ropes.is_empty() {
            self.take_berth(k);
        }
    }

    /// Simulate the constructs for a tick. Those at rest sleep, and are
    /// left out until something wakes them.
    pub(crate) fn step_constructs(&mut self) {
        // Nobody near to see it, a construct waits: one afloat would never
        // rest otherwise.
        let mut waiting = Vec::new();
        for c in &self.constructs {
            let (at, _) = self.physics.pose(c.body);
            // (Someone who hasn't said where they are may be near.)
            let off = |p: Option<DVec3>| p.map_or(0.0, |p| (p - at).with_y(0.0).length());
            if c.ride.is_some() || c.rotor.is_some() {
                self.physics.let_go(c.body);
            } else if !self.clients.iter().any(|c| off(c.pos) < WATCHED)
                || c.berth.is_some()
                    && !self.clients.iter().any(|c| off(c.pos) < berths::ROCKS)
                    && self.lies_calm(at)
            {
                self.physics.hold(c.body);
            } else if self.physics.is_held(c.body) {
                let nearest = self.clients.iter().map(|c| off(c.pos));
                waiting.push((nearest.fold(f64::INFINITY, f64::min), c.body));
            }
        }
        self.let_go_near(waiting);
        self.blow();
        self.sluice();
        self.times.done("wind");
        self.physics.set_sea(Weathered {
            seed: self.seed,
            now: self.weather_secs(),
            forced: self.forced.map(|f| f.0),
            wild: self.rules.storms == Storms::Damage,
        });
        let Some(near) = self.physics.arrange() else {
            // All asleep, some maybe only just.
            return self.tell_motions();
        };
        self.load_all(&near);
        for part in std::mem::take(&mut self.physics.coming) {
            self.make_ahead(part);
        }
        let players: Vec<(u32, DVec3)> = self
            .clients
            .iter()
            .filter_map(|c| c.pos.map(|p| (c.id, p)))
            .collect();
        self.times.done("rooms");
        self.physics.follow(&self.world, &players);
        self.physics.minds_blows = self.rules.survival() || self.rules.breaking;
        self.times.done("waves");
        self.physics.step(&self.world);
        self.times.done("physics");
        self.take_blows();
        if !self.physics.pushes.is_empty() {
            // To each client whose own patch they could be in.
            let reach =
                (brickstead_worldgen::waves::SIDE as i64 * brickstead_worldgen::waves::CELL) as f64;
            let cell = brickstead_worldgen::waves::CELL as f64;
            for client in &mut self.clients {
                let Some(at) = client.pos else {
                    continue;
                };
                let near: Vec<_> = self
                    .physics
                    .pushes
                    .iter()
                    .filter(|p| {
                        (p.x as f64 * cell - at.x).abs() < reach
                            && (p.z as f64 * cell - at.z).abs() < reach
                    })
                    .copied()
                    .collect();
                if !near.is_empty() {
                    client.send(ServerMsg::Waves(near));
                }
            }
        }

        self.tell_motions();
    }

    /// Let go of held bodies someone's come near, each given how far off they
    /// are: the nearest first and a few a tick, once the land round them is
    /// made. Each needs the ground under it, and is awake till it's found to
    /// be at rest: 400 at once made a tick of 150 to 300 ms.
    fn let_go_near(&mut self, mut waiting: Vec<(f64, BodyId)>) {
        // (What one lies on may not be there yet.)
        if self.away.coming {
            return;
        }
        waiting.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut most = LET_GO;
        for (_, body) in waiting.into_iter().take(LOOKED_AT) {
            let mut ready = true;
            for part in self.physics.surroundings(self.physics.bounds(body)) {
                for pos in sections_round(part) {
                    ready &= self.is_ready(pos);
                }
            }
            if ready {
                self.physics.let_go(body);
                most -= 1;
            }
            if most == 0 {
                break;
            }
        }
    }

    /// Tell clients where the constructs that move are now: those near
    /// every tick, those further off now and then. (Where one comes to
    /// rest, everyone's told: it's not told again.)
    fn tell_motions(&mut self) {
        let mut told: Vec<Vec<Moved>> = vec![Vec::new(); self.clients.len()];
        for c in &mut self.constructs {
            let asleep = self.physics.asleep(c.body);
            if asleep && c.asleep {
                continue;
            }
            c.asleep = asleep;
            self.constructs_unsaved |= c.berth.is_none() && c.crumb.is_none();
            let moved = self.physics.motion(c.id, c.body, c.centre);
            let (at, _) = self.physics.pose(c.body);
            if asleep {
                c.water = Some(crate::lifted::water_at(&self.world, at));
            }
            let driver = c.ride.as_ref().map(|r| r.client);
            // (Not all in the same tick.)
            let turn = self.ticks.wrapping_add(c.id as u64);
            for (client, told) in self.clients.iter().zip(&mut told) {
                let every = match client.pos {
                    Some(p) if !asleep && driver != Some(client.id) => {
                        told_every((p - at).with_y(0.0).length())
                    }
                    _ => 1,
                };
                if turn.is_multiple_of(every) {
                    told.push(moved);
                }
            }
        }
        for (client, moved) in self.clients.iter_mut().zip(told) {
            if !moved.is_empty() {
                client.send(ServerMsg::ConstructsMove(moved));
            }
        }
    }

    /// Wake every construct near `region`: the world it rests on changed.
    pub(crate) fn wake_near(&mut self, region: WorldBox) {
        let margin = I64Vec3::splat(UNITS_PER_STUD as i64);
        for c in &mut self.constructs {
            let b = self.physics.bounds(c.body);
            let near =
                b.min.cmple(region.max + margin).all() && b.max.cmpge(region.min - margin).all();
            if near && self.physics.asleep(c.body) {
                self.physics.wake(c.body);
            }
        }
    }
}
