//! Client-side terrain: turns the server's section stream into meshes.
//!
//! The server decides what the client gets (§7.3). Pristine sections are
//! generated locally, saved ones decoded from their blobs, both as
//! [`jobs`](crate::jobs). A section is meshed once every neighbour is
//! known: received, or above the top of its column. So the ring of
//! sections at the edge of what the server sent is never meshed, which is
//! why the server streams one section further than the client shows.
//!
//! Edits arrive from the server with the section version they apply to.
//! They are applied in order (queued while their section is still being
//! generated), and every section whose faces they can change is meshed
//! again. If a version doesn't match, the client asks for the column anew.

use crate::power::Power;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use web_time::Instant;

use glam::{DVec3, I64Vec3, IVec2, IVec3, Vec3};
use superbrick_common::cable::{Cable, Mooring};
use superbrick_common::connect;
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox};
use superbrick_common::layer::{Layer, Slab, slab as column};
use superbrick_common::orientation::Dir;
use superbrick_common::protocol::{ClientMsg, EditOp, SectionData, ServerMsg, WaterColumn};
use superbrick_common::quick::{Map, Set};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::water::Fluid;
use superbrick_common::world::{Brick, World};
use superbrick_worldgen::GEN_VERSION;

use crate::jobs::{self, Context, Done, Job, Jobs};

/// A change the server sent to a section: an edit, or water that moved.
#[derive(Clone, Debug)]
enum Change {
    Op(EditOp),
    Water(Vec<WaterColumn>),
}
use crate::light::{self, Roof, Roofs};
use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::SectionMesh;

pub enum TerrainEvent {
    Upload(SectionPos, SectionMesh),
    /// A section's turning parts, drawn on their own (§5.5); with every
    /// upload or removal of it.
    Turners(SectionPos, Vec<crate::mesh::Turner>),
    Remove(SectionPos),
    UploadLod(LodKey, LodMesh),
    RemoveLod(LodKey),
    /// A falling body of bricks, meshed per section in world coordinates,
    /// and the point it turns around.
    /// A loose construct: its centre, its meshes, and its turning parts
    /// meshed alone (so its wheels can roll).
    Construct(
        u32,
        DVec3,
        Vec<(SectionPos, SectionMesh)>,
        Vec<crate::mesh::Turner>,
    ),
    /// Construct `id`'s offset and rotation (see `ServerMsg::ConstructMove`).
    ConstructMove(u32, DVec3, glam::DQuat),
    /// Construct `id` set down: glide it (over [`SETTLE_GLIDE`]) to the
    /// offset and rotation where its bricks went. Its `ConstructGone`
    /// follows once there.
    ConstructSettle(u32, DVec3, glam::DQuat),
    ConstructGone(u32),
    /// The ropes construct `id`'s tied up with, all of them.
    Moored(u32, Vec<Mooring>),
}

impl TerrainEvent {
    /// The construct it's about, if it is.
    fn construct(&self) -> Option<u32> {
        match self {
            TerrainEvent::Construct(id, ..)
            | TerrainEvent::ConstructMove(id, ..)
            | TerrainEvent::ConstructSettle(id, ..)
            | TerrainEvent::ConstructGone(id)
            | TerrainEvent::Moored(id, _) => Some(*id),
            _ => None,
        }
    }

    /// The section it's about, if it is.
    fn section(&self) -> Option<SectionPos> {
        match self {
            TerrainEvent::Upload(pos, _)
            | TerrainEvent::Turners(pos, _)
            | TerrainEvent::Remove(pos) => Some(*pos),
            _ => None,
        }
    }
}

/// How long a construct set down takes to glide into place (seconds).
pub const SETTLE_GLIDE: f64 = 0.25;
/// Longest a change is held back for the sections it touches (seconds).
const HOLD_MAX: f64 = 1.0;

/// Bricks moving between the world and a construct (§6.2): the
/// construct's events, held back with the meshes of the sections the move
/// touched until all of those are meshed, then shown in one frame, so its
/// bricks are never drawn twice or not at all.
struct Hold {
    /// Constructs whose events wait with it.
    ids: Set<u32>,
    /// Sections to be meshed before it's shown.
    waiting: Set<SectionPos>,
    /// Their meshes so far, and the construct's events, in order.
    stash: Vec<TerrainEvent>,
    after: Vec<TerrainEvent>,
    /// Not shown before (a glide into place), and shown by then whatever.
    until: Instant,
    deadline: Instant,
}

/// One of our own edits, applied before the server confirmed it.
struct Prediction {
    seq: u32,
    op: EditOp,
    /// The brick placed or removed (none for a cable).
    brick: Option<Brick>,
    /// The section that owns it, and its version before the edit.
    section: SectionPos,
    version: u64,
    /// Grass taken out to make room for it, and the version each tuft's
    /// section had before.
    cleared: Vec<(Brick, SectionPos, u64)>,
}

pub struct Terrain {
    /// How the sea's surface moves now (`Session::set_surface`); still if
    /// it's not known.
    pub surface: Option<crate::physics::Surface>,
    jobs: Jobs,
    world: World,
    /// Top section of each column the server has announced.
    columns: Map<Slab, i32>,
    /// Columns the server has let go of, to be forgotten.
    going: Set<Slab>,
    /// Sections received but not yet handed to a job.
    incoming: VecDeque<(SectionPos, SectionData)>,
    /// Generate or decode jobs in flight.
    loading: Set<SectionPos>,
    /// Sections whose bricks are in `world` (or which are empty).
    known: Set<SectionPos>,
    /// The cell columns each known section roofs over, for lighting the
    /// sections below.
    roofs: Map<SectionPos, Roof>,
    meshing: Set<SectionPos>,
    meshed: Set<SectionPos>,
    /// Known sections not meshed yet, and whether one may have become
    /// ready since the last check.
    unmeshed: Set<SectionPos>,
    dirty: bool,
    /// Sections edited while a mesh job for them was running.
    remesh: Set<SectionPos>,
    /// Edits for sections still loading, in order.
    pending_edits: Map<SectionPos, Vec<(u64, Change)>>,
    /// Our own edits, applied ahead of the server's answer, oldest first.
    predictions: Vec<Prediction>,
    /// Predictions taken off by `rewind`, newest first, for `replay`.
    unwound: Vec<Prediction>,
    /// Predictions dropped because the server's state contradicted them.
    dropped: usize,
    /// Far terrain: the column the selection was made for, the nodes it
    /// wants, those on screen, those being built, and those still to
    /// build (nearest last).
    lod_centre: Option<(IVec2, Detail, Detail)>,
    /// The layers drawn in full detail round the camera.
    detail: Detail,
    /// Columns all of whose bricks are here and shown: far terrain stands in
    /// for the others.
    whole: Set<Slab>,
    lod_wanted: Set<LodKey>,
    lod_shown: Set<LodKey>,
    /// Nodes of the wanted set built but held back until all of it is,
    /// so a node and the ones it gives way to never overlap (they'd
    /// z-fight).
    lod_ready: Map<LodKey, LodMesh>,

    lod_meshing: Set<LodKey>,
    lod_queue: Vec<LodKey>,
    /// Messages for the server.
    outbox: Vec<ClientMsg>,
    /// Constructs: their bricks as spawned, and where they are now.
    constructs: Map<u32, Loose>,
    /// Which lamps and light pipes are lit, as the server says.
    power: Power,
    /// Turning parts that turn, and how fast (§5.5).
    spins: Map<I64Vec3, f32>,
    /// Changes between bricks and constructs held back, oldest first.
    holds: Vec<Hold>,
    /// The longest they are (`HOLD_MAX`; tests on slow machines wait on).
    hold_max: Duration,

    ctx: Arc<Context>,
}

/// A construct as the client knows it, for aiming at.
struct Loose {
    world: World,
    /// Its light pipes and fibres lit (§5.3), and how many gauge segments
    /// its batteries show (§5.2), as the server says.
    lit: Map<I64Vec3, i8>,
    levels: Map<I64Vec3, u8>,
    /// How its logic parts look (those not here: at rest).
    looks: Map<I64Vec3, u32>,
    /// Its belts' ends: pulleys they join turn together.
    belts: Vec<(I64Vec3, I64Vec3)>,
    /// What it's tied up with.
    ropes: Vec<Mooring>,
    centre: glam::DVec3,
    offset: glam::DVec3,
    rot: glam::DQuat,
}

/// How far (in columns) the camera goes past its column before far
/// terrain is chosen for the next.
const LOD_SLACK: f64 = 0.25;
/// How much nearer (units) than the server starts sending a layer at it's
/// taken to be here.
const DETAIL_MARGIN: f64 = 300.0;

/// Something about each layer.
pub type Detail = [bool; Layer::ALL.len()];

impl Terrain {
    pub fn new(seed: u64) -> Self {
        crate::mesh::RIVER_SEED.store(seed, std::sync::atomic::Ordering::Relaxed);
        Self::with_context(jobs::context(seed))
    }

    /// The world's seed.
    pub fn seed(&self) -> u64 {
        self.ctx.wg.seed()
    }

    fn with_context(ctx: Arc<Context>) -> Self {
        Self {
            jobs: Jobs::new(ctx.clone()),
            power: Power::new(&ctx.reg),
            spins: Map::default(),
            ctx,
            remesh: Set::default(),
            pending_edits: Map::default(),
            predictions: Vec::new(),
            unwound: Vec::new(),
            dropped: 0,
            surface: None,
            lod_centre: None,
            detail: Default::default(),
            whole: Set::default(),
            lod_wanted: Set::default(),
            lod_shown: Set::default(),
            lod_ready: Map::default(),

            lod_meshing: Set::default(),
            lod_queue: Vec::new(),
            outbox: Vec::new(),
            constructs: Map::default(),
            world: World::new(),
            columns: Map::default(),
            going: Set::default(),
            incoming: VecDeque::new(),
            loading: Set::default(),
            known: Set::default(),
            roofs: Map::default(),
            meshing: Set::default(),
            meshed: Set::default(),
            unmeshed: Set::default(),
            holds: Vec::new(),
            hold_max: Duration::from_secs_f64(HOLD_MAX),
            dirty: false,
        }
    }

    /// Nothing received is waiting for work. (More may still be on its way
    /// from the server.)
    pub fn is_idle(&self) -> bool {
        !self.columns.is_empty()
            && self.incoming.is_empty()
            && self.loading.is_empty()
            && self.meshing.is_empty()
            && !self.dirty
            && self.lod_queue.is_empty()
            && self.lod_meshing.is_empty()
    }

    pub fn handle(&mut self, msg: ServerMsg, emit: &mut impl FnMut(TerrainEvent)) {
        // Columns are forgotten many at a time, moving about: together,
        // before anything else is heard.
        if let ServerMsg::ForgetColumn { x, z, layer } = msg {
            self.going.insert((layer, IVec2::new(x, z)));
            return;
        }
        self.forget_going(emit);
        match msg {
            ServerMsg::Column { x, z, top, layer } => {
                self.columns.insert((layer, IVec2::new(x, z)), top);
                self.dirty = true;
            }
            ServerMsg::Section { pos, data } => self.incoming.push_back((pos, data)),
            ServerMsg::Lit {
                reset,
                lamps_on,
                lamps_off,
                pipes,
                spins,
                batteries,
                looks,
            } => {
                if reset {
                    self.spins.clear();
                }
                for (p, w) in spins {
                    let p = I64Vec3::from_array(p);
                    if w == 0.0 {
                        self.spins.remove(&p);
                    } else {
                        self.spins.insert(p, w);
                    }
                }
                let toggled = self.power.lit(reset, (lamps_on, lamps_off), pipes);
                // Lamps that went on or off light differently, and look it.
                for lamp in toggled.lamps {
                    self.relight_near(lamp, lamp + 1);
                }
                // Light pipes only look different: their sections are
                // meshed again.
                // So do batteries whose gauges changed.
                let charged = self.power.charged(reset, batteries);
                // And logic parts whose insides moved.
                let looked = self.power.looked(reset, looks);
                let pipes: Set<SectionPos> = toggled
                    .pipes
                    .iter()
                    .chain(&charged)
                    .chain(&looked)
                    .map(|&p| SectionPos::containing(p))
                    .collect();
                for s in pipes {
                    self.relight(s);
                }
            }
            ServerMsg::Edit {
                section,
                from_version,
                op,
                seq,
            } => {
                // The server's edits apply beneath our predictions.
                self.rewind();
                self.edit(section, from_version, Change::Op(op), emit);
                if let Some(seq) = seq {
                    self.unwound.retain(|p| p.seq != seq);
                }
                self.replay();
            }
            ServerMsg::Water {
                section,
                from_version,
                columns,
            } => {
                self.rewind();
                self.edit(section, from_version, Change::Water(columns), emit);
                self.replay();
            }
            ServerMsg::Rejected { seq } => {
                self.rewind();
                self.unwound.retain(|p| p.seq != seq);
                self.replay();
                log::info!("edit {seq} was refused");
            }
            ServerMsg::ConstructSpawn {
                id,
                bricks,
                centre,
                cables,
            } => {
                let reg = &self.ctx.reg;
                let mut world = World::new();
                let all: Vec<_> = bricks.iter().filter_map(|w| w.brick(reg)).collect();
                for &b in &all {
                    let _ = world.place(reg, b);
                }
                // Its cables, drawn with it.
                for c in &cables {
                    world.add_cable(c);
                }
                let centre = glam::I64Vec3::from_array(centre).as_dvec3();
                self.constructs.insert(
                    id,
                    Loose {
                        world,
                        lit: Map::default(),
                        levels: Map::default(),
                        looks: Map::default(),
                        belts: cables
                            .iter()
                            .filter(|c| c.kind() == superbrick_common::cable::CableKind::Belt)
                            .map(|c| (c.a(), c.b()))
                            .collect(),
                        ropes: Vec::new(),
                        centre,
                        offset: glam::DVec3::ZERO,
                        rot: glam::DQuat::IDENTITY,
                    },
                );
                // Shown once the sections it came out of are meshed without
                // it.
                let around = all.iter().fold(None, |b: Option<WorldBox>, x| {
                    let p = WorldBox {
                        min: x.pos,
                        max: x.pos + 1,
                    };
                    Some(b.map_or(p, |b| WorldBox {
                        min: b.min.min(p.min),
                        max: b.max.max(p.max),
                    }))
                });
                self.hold(id, around, 0.0);
                self.mesh_construct(id, emit);
            }
            ServerMsg::ConstructLit {
                id,
                pipes,
                batteries,
                looks,
            } => {
                if let Some(c) = self.constructs.get_mut(&id) {
                    c.lit = pipes
                        .into_iter()
                        .map(|(p, l)| (I64Vec3::from_array(p), l))
                        .collect();
                    c.looks = looks
                        .into_iter()
                        .map(|(p, l)| (I64Vec3::from_array(p), l))
                        .collect();
                    c.levels = batteries
                        .into_iter()
                        .map(|(p, l)| (I64Vec3::from_array(p), l))
                        .collect();
                    self.mesh_construct(id, emit);
                }
            }
            ServerMsg::Moored { id, ropes } => {
                if let Some(c) = self.constructs.get_mut(&id) {
                    c.ropes = ropes.clone();
                    self.out(TerrainEvent::Moored(id, ropes), emit);
                }
            }
            ServerMsg::ConstructMove { id, offset, rot } => {
                let rot = glam::Quat::from_array(rot).normalize().as_dquat();
                if let Some(c) = self.constructs.get_mut(&id) {
                    (c.offset, c.rot) = (offset, rot);
                }
                self.out(TerrainEvent::ConstructMove(id, offset, rot), emit)
            }
            ServerMsg::ConstructGone { id, landed } => {
                // Where its bricks went: glide there, and go once their
                // sections are meshed with them in.
                let landed =
                    landed.map(|(o, r)| (o, glam::Quat::from_array(r).normalize().as_dquat()));
                let around = self.constructs.get(&id).and_then(|c| {
                    let (offset, rot) = landed.unwrap_or((c.offset, c.rot));
                    let mut b: Option<WorldBox> = None;
                    for (pos, section) in c.world.sections() {
                        for (_, brick) in section.iter() {
                            let p = pos.origin() + brick.pos.get().as_i64vec3();
                            let at = c.centre + offset + rot * (p.as_dvec3() - c.centre);
                            let at = at.round().as_i64vec3();
                            let me = WorldBox {
                                min: at,
                                max: at + 1,
                            };
                            b = Some(b.map_or(me, |b| WorldBox {
                                min: b.min.min(me.min),
                                max: b.max.max(me.max),
                            }));
                        }
                    }
                    b
                });
                self.constructs.remove(&id);
                if let Some((offset, rot)) = landed {
                    self.out(TerrainEvent::ConstructSettle(id, offset, rot), emit);
                }
                self.hold(
                    id,
                    around,
                    if landed.is_some() { SETTLE_GLIDE } else { 0.0 },
                );
                self.out(TerrainEvent::ConstructGone(id), emit);
            }
            // (Seen to above.)
            ServerMsg::ForgetColumn { .. }
            | ServerMsg::Welcome { .. }
            | ServerMsg::Players(_)
            | ServerMsg::Names(_)
            | ServerMsg::Kicked(_)
            | ServerMsg::Chat(_)
            | ServerMsg::Day(_)
            | ServerMsg::Weather { .. }
            | ServerMsg::Waves(_)
            | ServerMsg::Shove(_)
            | ServerMsg::Animals { .. }
            | ServerMsg::Riding(_) => {}
        }
    }

    /// Mesh construct `id` as it's drawn now (its pipes and fibres lit and
    /// its batteries as full as the server says; full, new, if it hasn't)
    /// and hand it over.
    fn mesh_construct(&mut self, id: u32, emit: &mut impl FnMut(TerrainEvent)) {
        let Some(c) = self.constructs.get(&id) else {
            return;
        };
        let reg = &self.ctx.reg;
        let mut drawn = World::new();
        for (pos, _) in c.world.sections() {
            let section = c.world.section_arc(pos).expect("listed");
            let section = crate::power::recolour(
                self.power.roles(),
                reg,
                pos,
                section,
                &|_| true,
                &c.lit,
                &|p| {
                    Some(
                        c.levels
                            .get(&p)
                            .copied()
                            .unwrap_or(superbrick_common::power::GAUGE),
                    )
                },
                &|p| c.looks.get(&p).copied(),
            );
            drawn.insert_section(pos, section);
        }
        let sections: Vec<SectionPos> = drawn.sections().map(|(pos, _)| pos).collect();
        let meshes = sections
            .iter()
            .map(|&pos| (pos, crate::mesh::mesh_section_with(reg, &drawn, pos, true)))
            .collect();
        // Its propellers, and how fast its motors would turn them
        // (as the server reckons a vehicle's).
        let all: Vec<_> = sections
            .iter()
            .filter_map(|&pos| c.world.section(pos).map(|s| (pos, s)))
            .flat_map(|(pos, s)| {
                s.iter().map(move |(_, b)| superbrick_common::world::Brick {
                    kind: b.kind,
                    pos: pos.origin() + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                })
            })
            .collect();
        let props = superbrick_common::kinetic::propellers(reg, &all);
        // Which train each turning part turns in, and how fast against
        // its first part: gears and axles turn with the wheels they're
        // geared to.
        let parts: Vec<(I64Vec3, superbrick_common::kinetic::Turning)> = all
            .iter()
            .filter_map(|b| superbrick_common::kinetic::turning(reg, b).map(|t| (b.pos, t)))
            .collect();
        let only: Vec<_> = parts.iter().map(|p| p.1).collect();
        let trains: Map<I64Vec3, (I64Vec3, f32)> =
            superbrick_common::kinetic::train_ratios(&only, &c.belts)
                .into_iter()
                .zip(&parts)
                .map(|((root, ratio), (at, _))| (*at, (parts[root].0, ratio)))
                .collect();
        let turners = sections
            .iter()
            .flat_map(|&pos| crate::mesh::turning(reg, &drawn, pos))
            .map(|mut t| {
                // Its ratio about its own (drawn) axis, not the world's.
                let sign = (t.axis.x + t.axis.y + t.axis.z).signum() as f32;
                t.train = trains.get(&t.at).map(|&(root, r)| (root, r * sign));
                t.spin = props
                    .iter()
                    .find(|p| {
                        let d = p.centre - t.pivot;
                        d.cross(t.axis).length() < 0.5 && d.length() <= 20.0
                    })
                    .filter(|p| p.speed != 0.0)
                    .map(|p| p.speed);
                t
            })
            .collect();
        let event = TerrainEvent::Construct(id, c.centre, meshes, turners);
        match self.holds.iter().rposition(|h| h.ids.contains(&id)) {
            Some(i) => self.holds[i].after.push(event),
            None => emit(event),
        }
    }

    /// Hand on a construct's event, or hold it back with the rest of its
    /// held ones.
    fn out(&mut self, event: TerrainEvent, emit: &mut impl FnMut(TerrainEvent)) {
        let held = event
            .construct()
            .and_then(|id| self.holds.iter().rposition(|h| h.ids.contains(&id)));
        match held {
            Some(i) => self.holds[i].after.push(event),
            None => emit(event),
        }
    }

    /// Hold construct `id`'s events back until the sections around
    /// `around` waiting to be meshed are, and at least `glide` seconds.
    fn hold(&mut self, id: u32, around: Option<WorldBox>, glide: f64) {
        let reach = light::REACH as i64 + MAX_BRICK_EXTENT as i64;
        let waiting: Set<SectionPos> = around
            .map(|b| {
                let (lo, hi) = (
                    SectionPos::containing(b.min - reach).0,
                    SectionPos::containing(b.max + reach).0,
                );
                self.unmeshed
                    .iter()
                    .chain(&self.meshing)
                    .copied()
                    .filter(|p| p.0.cmpge(lo).all() && p.0.cmple(hi).all())
                    .collect()
            })
            .unwrap_or_default();
        let now = Instant::now();
        let held = self.holds.iter().any(|h| h.ids.contains(&id));
        if waiting.is_empty() && glide == 0.0 && !held {
            return;
        }
        self.holds.push(Hold {
            ids: Set::from_iter([id]),
            waiting,
            stash: Vec::new(),
            after: Vec::new(),
            until: now + Duration::from_secs_f64(glide),
            deadline: now + Duration::from_secs_f64(glide) + self.hold_max,
        });
    }

    /// Changes waiting for the same section `pos` are shown together: its
    /// mesh has them all in it. (And those between them of the same
    /// constructs, whose events keep their order.)
    fn join_holds(&mut self, pos: SectionPos) {
        let waits = |h: &Hold| h.waiting.contains(&pos);
        let Some(first) = self.holds.iter().position(waits) else {
            return;
        };
        let last = self.holds.iter().rposition(waits).expect("the first");
        let mut ids: Set<u32> = (self.holds.iter().filter(|h| waits(h)))
            .flat_map(|h| h.ids.iter().copied())
            .collect();
        // (One taken in may have others with it.)
        loop {
            let before = ids.len();
            for h in &self.holds[first..=last] {
                if !h.ids.is_disjoint(&ids) {
                    ids.extend(h.ids.iter().copied());
                }
            }
            if ids.len() == before {
                break;
            }
        }
        for i in (first + 1..=last).rev() {
            if self.holds[i].ids.is_disjoint(&ids) {
                continue;
            }
            // (The next one down that's joined has it added to its end.)
            let to = (first..i)
                .rfind(|&k| !self.holds[k].ids.is_disjoint(&ids))
                .expect("the first");
            let h = self.holds.remove(i);
            let into = &mut self.holds[to];
            into.ids.extend(h.ids);
            into.waiting.extend(h.waiting);
            into.stash.extend(h.stash);
            into.after.extend(h.after);
            into.until = into.until.max(h.until);
            into.deadline = into.deadline.max(h.deadline);
        }
    }

    /// Show what's been held long enough, in order.
    fn release(&mut self, emit: &mut impl FnMut(TerrainEvent)) {
        let now = Instant::now();
        // Oldest first, and none past one still held for the same
        // construct.
        let mut blocked: Set<u32> = Set::default();
        let mut keep = Vec::new();
        for h in std::mem::take(&mut self.holds) {
            let ready = (h.waiting.is_empty() && now >= h.until) || now >= h.deadline;
            if ready && h.ids.is_disjoint(&blocked) {
                h.stash.into_iter().chain(h.after).for_each(&mut *emit);
            } else {
                blocked.extend(h.ids.iter().copied());
                keep.push(h);
            }
        }
        self.holds = keep;
    }

    /// The sections the client has.
    /// Turning parts that turn, and how fast (radians per second about
    /// their world axis).
    pub fn spins(&self) -> &Map<I64Vec3, f32> {
        &self.spins
    }

    /// How high the sea stands at (x, z), if it's breaking there now.
    pub fn breaking_at(&self, x: f64, z: f64) -> Option<f64> {
        use superbrick_worldgen::{SEA_LEVEL, biome};
        let s = self.surface.as_ref()?;
        let height = s.sea.height(x, z, s.secs);
        // (Out where it has all of the swell.)
        (s.sea.breaking(height) > 0.5 && biome::natural_height(self.seed(), x, z) < -900.0)
            .then_some(SEA_LEVEL as f64 + height)
    }

    /// How high the lava at `at`'s x and z stands, if it lies open within
    /// 500 units over or under it.
    pub fn lava_top(&self, at: glam::DVec3) -> Option<f64> {
        use superbrick_common::water::{Fluid, Q};
        let stud = superbrick_common::lattice::UNITS_PER_STUD as i64;
        let p = at.floor().as_i64vec3();
        let (x, z) = (p.x.div_euclid(stud), p.z.div_euclid(stud));
        let spans = self
            .world
            .fluid_spans(x, z, (p.y - 500) * Q, (p.y + 500) * Q);
        let top = spans
            .iter()
            .rev()
            .find(|s| s.3 == Fluid::Lava)?
            .1
            .div_euclid(Q);
        let over = WorldBox {
            min: I64Vec3::new(p.x, top, p.z),
            max: I64Vec3::new(p.x + 1, top + 12, p.z + 1),
        };
        let mut open = top < p.y + 499;
        self.world.query(&self.ctx.reg, over, |_, _| open = false);
        open.then_some(top as f64)
    }

    /// How high the land and what's built about (x, z) reach, as generated.
    pub fn tops(&self, x: f64, z: f64) -> f64 {
        let at = I64Vec3::new(x as i64, 0, z as i64);
        let origin = SectionPos::containing(at).origin();
        let built = self.ctx.wg.built_top(origin).map_or(f64::MIN, |y| y as f64);
        self.ground(x, z).max(built)
    }

    /// The world as it's generated.
    pub fn generated(&self) -> &superbrick_worldgen::WorldGen {
        &self.ctx.wg
    }

    /// How high the land is at (x, z), as generated, near or far.
    pub fn ground(&self, x: f64, z: f64) -> f64 {
        self.ctx.wg.surface_height(x as i64, z as i64) as f64
    }

    /// How high the sea stands at (x, z), and how far that is over its
    /// level, if a wave is running up against rocks there now.
    pub fn slaps_at(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        use superbrick_worldgen::{SEA_LEVEL, biome};
        let s = self.surface.as_ref()?;
        let (now, soon) = (s.sea.height(x, z, s.secs), s.sea.height(x, z, s.secs + 0.1));
        if now < 10.0 || soon < now {
            return None;
        }
        let ground = |x: f64, z: f64| biome::natural_height(self.seed(), x, z);
        let level = SEA_LEVEL as f64;
        let beside = [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)];
        if ground(x, z) > level - 12.0
            || !beside
                .into_iter()
                .any(|(dx, dz)| ground(x + dx, z + dz) > level + 24.0)
        {
            return None;
        }
        let rise = s.part(self, x, z) * now;
        (rise > 8.0).then_some((level + rise, rise))
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn job_times(&self) -> &crate::times::Jobs {
        &self.ctx.times
    }

    pub fn registry(&self) -> &ShapeRegistry {
        &self.ctx.reg
    }

    /// Messages to send to the server.
    pub fn take_outbox(&mut self) -> Vec<ClientMsg> {
        std::mem::take(&mut self.outbox)
    }

    /// The nearest construct brick along a ray, within `max`: the
    /// construct's id, the brick (where it was as spawned) and the
    /// distance.
    pub fn raycast_constructs(
        &self,
        origin: glam::DVec3,
        dir: glam::DVec3,
        max: f64,
    ) -> Option<(u32, Brick, f64)> {
        let mut best: Option<(u32, Brick, f64)> = None;
        for (&id, c) in &self.constructs {
            let back = c.rot.inverse();
            let o = c.centre + back * (origin - c.centre - c.offset);
            let reach = best.map_or(max, |b| b.2);
            if let Some(hit) = c.world.raycast(&self.ctx.reg, o, back * dir, reach)
                && let Some(brick) = c.world.get(hit.brick)
            {
                best = Some((id, brick, hit.t));
            }
        }
        best
    }

    /// The nearest rope a construct's tied up with along a ray, within
    /// `max`: the construct's id, the rope and the distance.
    pub fn raycast_moorings(&self, eye: DVec3, dir: DVec3, max: f64) -> Option<(u32, Cable, f64)> {
        let mut best: Option<(u32, Cable, f64)> = None;
        for (&id, c) in &self.constructs {
            for m in &c.ropes {
                let a = m.rope.a().as_dvec3();
                let b = c.centre + c.offset + c.rot * (m.rope.b().as_dvec3() - c.centre);
                let pts = m.hangs(Vec3::ZERO, (b - a).as_vec3());
                let reach = m.rope.kind().radius() as f64 + 2.0;
                let max = best.map_or(max, |b| b.2);
                if let Some(t) = crate::cables::along(&pts, eye - a, dir, reach, max) {
                    best = Some((id, m.rope, t));
                }
            }
        }
        best
    }

    /// The first brick along a ray, with the face hit and the distance.
    /// (Water isn't bricks: aiming goes through it.)
    pub fn raycast(&self, origin: DVec3, dir: DVec3, max: f64) -> Option<(Brick, Dir, f64)> {
        let hit = self
            .world
            .raycast_by(&self.ctx.reg, origin, dir, max, |_| true)?;
        Some((self.world.get(hit.brick)?, hit.face, hit.t))
    }

    /// [`Self::raycast`] through grass and other soft plants.
    pub fn raycast_firm(&self, origin: DVec3, dir: DVec3, max: f64) -> Option<(Brick, Dir, f64)> {
        let reg = &self.ctx.reg;
        let hit = self.world.raycast_by(reg, origin, dir, max, |b| {
            !reg.get(b.kind.shape).is_some_and(|s| s.is_soft())
        })?;
        Some((self.world.get(hit.brick)?, hit.face, hit.t))
    }

    /// Every occupancy box of the bricks whose bounds meet `region`: what
    /// walking collides with. (Plants don't: they give way.)
    pub fn solid_boxes(&self, region: WorldBox, mut f: impl FnMut(WorldBox)) {
        self.solid_bricks(region, |_, b| f(b));
    }

    /// As [`Self::solid_boxes`], each with its brick.
    pub fn solid_bricks(&self, region: WorldBox, mut f: impl FnMut(&Brick, WorldBox)) {
        let reg = &self.ctx.reg;
        self.world.query(reg, region, |_, b| {
            let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                return;
            };
            for bx in shape.placed_boxes(b.orient) {
                f(&b, bx.to_world(b.pos));
            }
        });
    }

    /// Construct `id` is drawn at `offset`, turned by `rot`: on its way to
    /// where the server last had it, and that's where it's to be walked into
    /// and aimed at.
    pub fn drawn_at(&mut self, id: u32, offset: DVec3, rot: glam::DQuat) {
        if let Some(c) = self.constructs.get_mut(&id) {
            (c.offset, c.rot) = (offset, rot);
        }
    }

    /// Where a point of construct `id` is now, given as it was built, and
    /// how the construct's turned.
    pub fn on_construct(&self, id: u32, p: DVec3) -> Option<(DVec3, glam::DQuat)> {
        let c = self.constructs.get(&id)?;
        Some((c.centre + c.offset + c.rot * (p - c.centre), c.rot))
    }

    /// What point of construct `id`, as it was built, is at `at` now.
    pub fn of_construct(&self, id: u32, at: DVec3) -> Option<DVec3> {
        let c = self.constructs.get(&id)?;
        Some(c.centre + c.rot.inverse() * (at - c.centre - c.offset))
    }

    /// The bricks of loose constructs meeting `min..max`, each box as the
    /// world box around it as the construct lies now (a turned brick's
    /// box is a little bigger than it), with its construct.
    pub fn construct_boxes(&self, min: DVec3, max: DVec3, mut f: impl FnMut(u32, DVec3, DVec3)) {
        let reg = &self.ctx.reg;
        let around = |points: &mut dyn Iterator<Item = DVec3>| {
            points.fold((DVec3::MAX, DVec3::MIN), |(lo, hi), p| {
                (lo.min(p), hi.max(p))
            })
        };
        let corners = |lo: DVec3, hi: DVec3| {
            (0..8).map(move |k| {
                DVec3::new(
                    if k & 1 == 0 { lo.x } else { hi.x },
                    if k & 2 == 0 { lo.y } else { hi.y },
                    if k & 4 == 0 { lo.z } else { hi.z },
                )
            })
        };
        for (&id, c) in &self.constructs {
            let back = c.rot.inverse();
            let (lo, hi) =
                around(&mut corners(min, max).map(|p| c.centre + back * (p - c.centre - c.offset)));
            let region = WorldBox {
                min: lo.floor().as_i64vec3() - I64Vec3::ONE,
                max: hi.ceil().as_i64vec3() + I64Vec3::ONE,
            };
            c.world.query(reg, region, |_, b| {
                if superbrick_common::colour::is_water(b.kind.colour) {
                    return;
                }
                let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                    return;
                };
                for bx in shape.placed_boxes(b.orient) {
                    let w = bx.to_world(b.pos);
                    let (wlo, whi) = around(
                        &mut corners(w.min.as_dvec3(), w.max.as_dvec3())
                            .map(|p| c.centre + c.offset + c.rot * (p - c.centre)),
                    );
                    if wlo.cmplt(max).all() && min.cmplt(whi).all() {
                        f(id, wlo, whi);
                    }
                }
            });
        }
    }

    /// The fluids meeting `region`, as a box per stud column's span (its
    /// level rounded up to a unit).
    pub fn fluid_boxes(&self, region: WorldBox, mut f: impl FnMut(WorldBox, Fluid)) {
        let q = superbrick_common::water::Q;
        let stud = superbrick_common::lattice::UNITS_PER_STUD as i64;
        for z in region.min.z.div_euclid(stud)..=(region.max.z - 1).div_euclid(stud) {
            for x in region.min.x.div_euclid(stud)..=(region.max.x - 1).div_euclid(stud) {
                for (lo, hi, _, fluid) in
                    self.world
                        .fluid_spans(x, z, region.min.y * q, region.max.y * q)
                {
                    let b = WorldBox {
                        min: I64Vec3::new(x * stud, lo.div_euclid(q), z * stud),
                        max: I64Vec3::new(
                            (x + 1) * stud,
                            (hi + q - 1).div_euclid(q),
                            (z + 1) * stud,
                        ),
                    };
                    f(b, fluid);
                }
            }
        }
    }

    /// Whether we have the section at `p` (or know it's empty sky), so
    /// what's solid there is known.
    pub fn has_section(&self, p: DVec3) -> bool {
        let pos = SectionPos::containing(p.floor().as_i64vec3());
        self.known.contains(&pos)
            || self
                .columns
                .get(&column(pos))
                .is_some_and(|&top| pos.0.y > top)
    }

    /// Put a brick of `shape` at `pos`, as if the server had sent it.
    #[cfg(test)]
    pub fn put(&mut self, shape: &str, colour: superbrick_common::shape::Colour, pos: I64Vec3) {
        let ctx = self.ctx.clone();
        let brick = Brick {
            kind: superbrick_common::shape::BrickKind {
                shape: ctx.reg.by_name(shape).expect("a shape there is"),
                colour,
            },
            pos,
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        self.world.place(&ctx.reg, brick).expect("room for it");
        self.know(pos);
    }

    /// Take the brick at `pos` away again.
    #[cfg(test)]
    pub fn take(&mut self, pos: I64Vec3) {
        let ctx = self.ctx.clone();
        let near = WorldBox {
            min: pos,
            max: pos + 1,
        };
        let mut found = Vec::new();
        self.world.query(&ctx.reg, near, |r, _| found.push(r));
        for r in found {
            self.world.remove(&ctx.reg, r);
        }
    }

    /// Everything round `pos` has arrived.
    #[cfg(test)]
    pub fn know(&mut self, pos: I64Vec3) {
        let at = SectionPos::containing(pos).0;
        for d in 0..27 {
            let d = glam::IVec3::new(d % 3 - 1, d / 3 % 3 - 1, d / 9 - 1);
            self.known.insert(SectionPos(at + d));
        }
    }

    /// The land as it's generated, `round` sections round `pos`.
    #[cfg(test)]
    pub fn lay_land(&mut self, pos: I64Vec3, round: i32) {
        let ctx = self.ctx.clone();
        let at = SectionPos::containing(pos).0;
        for x in -round..=round {
            for y in -round..=round {
                for z in -round..=round {
                    let p = SectionPos(at + glam::IVec3::new(x, y, z));
                    self.world.insert_section(p, ctx.wg.generate(&ctx.reg, p));
                    self.known.insert(p);
                }
            }
        }
    }

    /// Whether the server would take `brick` as far as we can tell: it fits
    /// without overlapping anything but water and connects to something
    /// (§6).
    pub fn can_place(&self, brick: &Brick) -> bool {
        connect::placeable(&self.ctx.reg, &self.world, brick)
    }

    /// Apply our own edit `seq` straight away, ahead of the server's answer
    /// (§7.3). Returns false if it can't apply to what we have, in which
    /// case the server would refuse it too.
    pub fn predict(&mut self, seq: u32, op: EditOp) -> bool {
        let section = op.section();
        if !self.known.contains(&section) {
            return false;
        }
        let Some(p) = self.apply_prediction(seq, op) else {
            return false;
        };
        self.predictions.push(p);
        true
    }

    /// Apply `op` without checking versions, remembering how to undo it.
    fn apply_prediction(&mut self, seq: u32, op: EditOp) -> Option<Prediction> {
        let reg = &self.ctx.reg;
        let section = op.section();
        let version = self.world.section(section).map_or(0, |s| s.version());
        let mut cleared = Vec::new();
        let brick = match op {
            EditOp::Place(w) => {
                let brick = w.brick(reg)?;
                if !connect::placeable(reg, &self.world, &brick) {
                    return None;
                }
                // (All that can be in its way is grass.)
                for b in self.world.overlapping(reg, &brick) {
                    let r = self.world.find(reg, b.key())?;
                    let v = self.world.section(r.section).map_or(0, |s| s.version());
                    self.world.remove(reg, r)?;
                    cleared.push((b, r.section, v));
                }
                self.world.place(reg, brick).ok()?;
                Some(brick)
            }
            EditOp::Remove(w) => {
                let r = self.world.find(reg, w.key(reg)?)?;
                Some(self.world.remove(reg, r)?)
            }
            EditOp::Cable(c) => {
                self.world.add_cable(&c)?;
                None
            }
            EditOp::Uncable(c) => {
                self.world.remove_cable(&c)?;
                None
            }
            EditOp::Configure { brick: w, .. } => {
                let brick = w.brick(reg)?;
                self.world.set_state(reg, &brick, brick.state)?;
                Some(brick)
            }
        };
        for (b, ..) in &cleared {
            self.remesh_brick(b);
        }
        self.remeshed(&brick, section);
        Some(Prediction {
            seq,
            op,
            brick,
            section,
            version,
            cleared,
        })
    }

    /// Undo every prediction, newest first, back to the server's state.
    fn rewind(&mut self) {
        for p in std::mem::take(&mut self.predictions).into_iter().rev() {
            let reg = &self.ctx.reg;
            match (p.op, p.brick) {
                (EditOp::Place(_), Some(brick)) => {
                    if let Some(r) = self.world.find(reg, brick.key()) {
                        self.world.remove(reg, r);
                    }
                }
                (EditOp::Remove(_), Some(brick)) => {
                    let _ = self.world.place(reg, brick);
                }
                (EditOp::Cable(c), _) => {
                    self.world.remove_cable(&c);
                }
                (EditOp::Uncable(c), _) => {
                    self.world.add_cable(&c);
                }
                (EditOp::Configure { from, .. }, Some(brick)) => {
                    self.world.set_state(reg, &brick, from);
                }
                _ => {}
            }
            self.world.set_version(p.section, p.version);
            for (b, section, version) in p.cleared.iter().rev() {
                // (It was there, and what took its place is gone.)
                let _ = self.world.place(&self.ctx.reg, *b);
                self.world.set_version(*section, *version);
                self.remesh_brick(b);
            }
            self.remeshed(&p.brick, p.section);
            self.unwound.push(p);
        }
    }

    /// Apply the rewound predictions again, oldest first, dropping any that
    /// no longer fit the server's state.
    fn replay(&mut self) {
        for p in std::mem::take(&mut self.unwound).into_iter().rev() {
            match self.apply_prediction(p.seq, p.op) {
                Some(again) => self.predictions.push(again),
                None => {
                    self.dropped += 1;
                    log::info!("edit {} no longer applies; dropped", p.seq);
                }
            }
        }
    }

    /// Show a change: a brick's, or else a cable's in `section`.
    fn remeshed(&mut self, brick: &Option<Brick>, section: SectionPos) {
        match brick {
            Some(b) => self.remesh_brick(b),
            None => self.relight(section),
        }
    }

    fn remesh_brick(&mut self, brick: &Brick) {
        let shape = self
            .ctx
            .reg
            .get(brick.kind.shape)
            .expect("checked when applied");
        let size = shape.placed_bounds(brick.orient).max.as_i64vec3();
        self.remesh_around(WorldBox {
            min: brick.pos,
            max: brick.pos + size,
        });
        self.reroof(SectionPos::containing(brick.pos));
        self.relight_near(brick.pos, brick.pos + size);
        // Cables kept nearby drape over it, or fall where it was.
        let here = SectionPos::containing(brick.pos);
        let near: Vec<SectionPos> = (-1..=1)
            .flat_map(|z| {
                (-1..=1).flat_map(move |y| (-1..=1).map(move |x| glam::IVec3::new(x, y, z)))
            })
            .map(|d| SectionPos(here.0 + d))
            .filter(|&p| {
                self.world
                    .section(p)
                    .is_some_and(|s| !s.cables().is_empty())
            })
            .collect();
        for p in near {
            self.relight(p);
        }
    }

    /// Relight the sections that light from or around the box `lo..hi`
    /// reaches: further than its bricks touch.
    fn relight_near(&mut self, lo: I64Vec3, hi: I64Vec3) {
        let reach = light::REACH as i64;
        let s = I64Vec3::splat(SECTION_SIZE as i64);
        let lo = (lo - reach).div_euclid(s);
        let hi = (hi + reach).div_euclid(s);
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    self.relight(SectionPos(IVec3::new(x as i32, y as i32, z as i32)));
                }
            }
        }
    }

    /// Mesh (and so light) `p` again if it has been.
    fn relight(&mut self, p: SectionPos) {
        if self.meshing.contains(&p) {
            self.remesh.insert(p);
        } else if self.meshed.remove(&p) {
            self.unmeshed.insert(p);
            self.dirty = true;
        }
    }

    fn edit(
        &mut self,
        section: SectionPos,
        from_version: u64,
        op: Change,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let col = column(section);
        let Some(&top) = self.columns.get(&col) else {
            return; // a column we don't have
        };
        if section.0.y > top {
            // Building upwards: everything up to here was empty.
            for y in top + 1..=section.0.y {
                self.known
                    .insert(SectionPos(IVec3::new(section.0.x, y, section.0.z)));
            }
            self.columns.insert(col, section.0.y);
        }
        if self.known.contains(&section) {
            self.apply(section, from_version, op, emit);
        } else if self.loading.contains(&section)
            || self.incoming.iter().any(|(p, _)| *p == section)
        {
            self.pending_edits
                .entry(section)
                .or_default()
                .push((from_version, op));
        }
        // Otherwise it's below what we were sent: nothing to show.
    }

    fn apply(
        &mut self,
        section: SectionPos,
        from_version: u64,
        change: Change,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let reg = &self.ctx.reg;
        let version = self.world.section(section).map_or(0, |s| s.version());
        let op = match change {
            Change::Op(op) => op,
            Change::Water(columns) => {
                if version == from_version && self.set_water(section, &columns) {
                    return;
                }
                log::warn!(
                    "water in section {:?} (v{from_version}) doesn't fit our v{version}; resyncing",
                    section.0
                );
                self.resync(column(section), emit);
                return;
            }
        };
        let changed = (version == from_version)
            .then(|| match op {
                EditOp::Place(w) => {
                    let brick = w.brick(reg)?;
                    self.world.place(reg, brick).ok()?;
                    Some(Some(brick))
                }
                EditOp::Remove(w) => {
                    let key = w.key(reg)?;
                    let r = self.world.find(reg, key)?;
                    self.world.remove(reg, r).map(Some)
                }
                EditOp::Cable(c) => self.world.add_cable(&c).map(|_| None),
                EditOp::Uncable(c) => self.world.remove_cable(&c).map(|_| None),
                EditOp::Configure { brick: w, .. } => {
                    let brick = w.brick(reg)?;
                    self.world.set_state(reg, &brick, brick.state)?;
                    Some(Some(brick))
                }
            })
            .flatten();
        let Some(brick) = changed else {
            log::warn!(
                "edit to section {:?} (v{from_version}) doesn't fit our v{version}; resyncing",
                section.0
            );
            self.resync(column(section), emit);
            return;
        };
        self.remeshed(&brick, section);
    }

    /// Set the water `columns` of `section` (from the server), one version
    /// on, and draw it. Returns whether they made sense.
    fn set_water(&mut self, section: SectionPos, columns: &[WaterColumn]) -> bool {
        let Some(cols) = columns
            .iter()
            .map(|c| c.spans())
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        if self.world.section(section).is_none() {
            self.world
                .insert_section(section, superbrick_common::section::Section::new());
        }
        let origin = section.origin();
        let (mut lo, mut hi) = (I64Vec3::MAX, I64Vec3::MIN);
        let q = superbrick_common::water::Q as i32;
        let stud = superbrick_common::lattice::UNITS_PER_STUD as i64;
        let base = section.origin().y * q as i64;
        for (x, z, spans) in cols {
            // Held steady against what we have (`water::steady`): if it's
            // the same, there's nothing to do.
            let old = self
                .world
                .section(section)
                .map(|s| s.water().column(x, z).to_vec())
                .unwrap_or_default();
            let spans = superbrick_common::water::steady(&old, &spans);
            if spans == old {
                continue;
            }
            // Spread the water's new spans over whole sections: what this
            // section holds of each.
            let world_spans: Vec<superbrick_common::world::FluidSpan> = spans
                .iter()
                .map(|s| (base + s.lo as i64, base + s.hi as i64, s.natural, s.fluid))
                .collect();
            let (wx, wz) = (origin.x / stud + x as i64, origin.z / stud + z as i64);
            let top = base + superbrick_common::water::HEIGHT as i64;
            self.world.set_fluid(wx, wz, base, top, &world_spans);
            let at = I64Vec3::new(
                origin.x + x as i64 * stud,
                origin.y,
                origin.z + z as i64 * stud,
            );
            lo = lo.min(at);
            hi = hi.max(at + I64Vec3::new(stud, SECTION_SIZE as i64, stud));
        }
        let version = self.world.section(section).map_or(0, |s| s.version());
        self.world.set_version(section, version + 1);
        if lo.x <= hi.x {
            self.relight_near(lo, hi);
        }
        true
    }

    /// Mesh again every section owning bricks that touch `b`.
    fn remesh_around(&mut self, b: WorldBox) {
        let s = SECTION_SIZE as i64;
        let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
        let lo = (b.min - 1 - reach).div_euclid(I64Vec3::splat(s)) + 1;
        let hi = b.max.div_euclid(I64Vec3::splat(s));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let p = SectionPos(IVec3::new(x as i32, y as i32, z as i32));
                    if self.meshing.contains(&p) {
                        self.remesh.insert(p);
                    } else if self.meshed.remove(&p) || self.known.contains(&p) {
                        // The old mesh stays up until the new one replaces it.
                        self.unmeshed.insert(p);
                    }
                }
            }
        }
        self.dirty = true;
    }

    fn resync(&mut self, col: Slab, emit: &mut impl FnMut(TerrainEvent)) {
        self.going.insert(col);
        self.forget_going(emit);
        self.outbox.push(ClientMsg::Resend {
            x: col.1.x,
            z: col.1.y,
            layer: col.0,
        });
    }

    /// Forget the columns that are `going`.
    fn forget_going(&mut self, emit: &mut impl FnMut(TerrainEvent)) {
        if self.going.is_empty() {
            return;
        }
        let going = std::mem::take(&mut self.going);
        self.columns.retain(|col, _| !going.contains(col));
        self.whole.retain(|col| !going.contains(col));
        let here = |p: &SectionPos| going.contains(&column(*p));
        self.incoming.retain(|(p, _)| !here(p));
        // In-flight jobs for it are discarded when they finish.
        self.loading.retain(|p| !here(p));
        self.meshing.retain(|p| !here(p));
        self.unmeshed.retain(|p| !here(p));
        self.remesh.retain(|p| !here(p));
        self.pending_edits.retain(|p, _| !here(p));
        // (What's held back of it would be left standing there.)
        for h in &mut self.holds {
            h.waiting.retain(|p| !here(p));
            h.stash.retain(|e| !e.section().is_some_and(|p| here(&p)));
        }
        self.roofs.retain(|p, _| !here(p));
        self.power.forget(|p| here(&p));
        let world = &mut self.world;
        self.known.retain(|p| {
            if here(p) {
                world.remove_section(*p);
            }
            !here(p)
        });
        self.meshed.retain(|&p| {
            if here(&p) {
                emit(TerrainEvent::Remove(p));
            }
            !here(&p)
        });
    }

    /// The layers drawn in full detail round the camera, rather than all
    /// as far terrain.
    pub fn detail(&self) -> Detail {
        self.detail
    }

    /// The columns all of whose bricks are here and shown.
    pub fn whole(&self) -> &Set<Slab> {
        &self.whole
    }

    /// See which columns have become `whole` since last time. They stay it,
    /// whatever's meshed again later.
    fn update_whole(&mut self) {
        let new: Vec<Slab> = (self.columns.keys())
            .filter(|c| !self.whole.contains(c))
            .copied()
            .collect();
        if new.is_empty() {
            return;
        }
        // Columns with some still on the way, and with some to be meshed.
        // (Not those that can't be: the lowest have nothing under them.)
        let on_the_way: Set<Slab> = (self.incoming.iter().map(|(p, _)| p))
            .chain(&self.loading)
            .map(|p| column(*p))
            .collect();
        let here = |&(layer, at): &Slab| {
            let around = (-1..=1).flat_map(|z| (-1..=1).map(move |x| IVec2::new(x, z)));
            // (All of a column is sent at once, its top last.)
            around.map(|d| (layer, at + d)).all(|c| {
                let top = self.columns.get(&c);
                !on_the_way.contains(&c)
                    && top.is_some_and(|&y| {
                        y < layer.span().0
                            || self
                                .known
                                .contains(&SectionPos(IVec3::new(c.1.x, y, c.1.y)))
                    })
            })
        };
        let mut new: Set<Slab> = new.into_iter().filter(here).collect();
        if new.is_empty() {
            return;
        }
        let shown = |p: &SectionPos| self.meshed.contains(p);
        let held = (self.holds.iter()).flat_map(|h| h.stash.iter().filter_map(|e| e.section()));
        for p in (self.meshing.iter().copied().filter(|p| !shown(p))).chain(held) {
            new.remove(&column(p));
        }
        for p in self.unmeshed.iter().filter(|p| !shown(p)) {
            if new.contains(&column(*p)) && self.ready(*p) {
                new.remove(&column(*p));
            }
        }
        self.whole.extend(new);
    }

    /// Section `pos` came. What it touches or shades in the layers beside
    /// its own didn't wait for it, so that's meshed again.
    fn arrived(&mut self, pos: SectionPos, roof: [u64; 16]) {
        if self.world.section(pos).is_none() {
            return;
        }
        let layer = Layer::of(pos.0.y);
        let beside: Vec<SectionPos> = neighbourhood(pos)
            .filter(|n| Layer::of(n.0.y) != layer)
            .collect();
        for n in beside {
            self.relight(n);
        }
        if roof == [0; 16] {
            return;
        }
        let shaded: Vec<SectionPos> = self
            .meshed
            .iter()
            .chain(&self.meshing)
            .copied()
            .filter(|n| Layer::of(n.0.y).above() == Some(layer))
            .filter(|n| (n.0.x - pos.0.x).abs() <= 1 && (n.0.z - pos.0.z).abs() <= 1)
            .collect();
        for n in shaded {
            self.relight(n);
        }
    }

    /// Collect finished jobs and queue more, nearest the camera first.
    pub fn update(&mut self, cam: DVec3, mut emit: impl FnMut(TerrainEvent)) {
        self.forget_going(&mut emit);
        for done in self.jobs.poll() {
            match done {
                Done::Generated(pos, section, roof) => {
                    if !self.loading.remove(&pos) {
                        continue; // forgotten meanwhile
                    }
                    self.known.insert(pos);
                    if roof != [0; 16] {
                        self.roofs.insert(pos, roof);
                    }
                    if !section.is_empty() {
                        self.world.insert_section(pos, *section);
                    }
                    self.unmeshed.insert(pos);
                    self.dirty = true;
                    self.arrived(pos, roof);
                    for (from_version, op) in self.pending_edits.remove(&pos).unwrap_or_default() {
                        self.apply(pos, from_version, op, &mut emit);
                    }
                }

                Done::Lod(key, mesh) => {
                    self.lod_meshing.remove(&key);
                    if self.lod_wanted.contains(&key) && !self.lod_shown.contains(&key) {
                        self.lod_ready.insert(key, mesh);
                    }
                }
                Done::Meshed(pos, mesh) => self.show(pos, mesh, &mut emit),
            }
        }

        self.release(&mut emit);

        let cap = self.jobs.capacity();
        if self.dirty {
            self.dirty = false;
            let cam_section = SectionPos::containing(cam.floor().as_i64vec3()).0;
            let mut ready: Vec<_> = self
                .unmeshed
                .iter()
                .copied()
                .filter(|&p| self.ready(p))
                .collect();
            // Those a change is held back for first, then the nearest.
            ready.sort_by_key(|p| {
                let held = self.holds.iter().any(|h| h.waiting.contains(p));
                (!held, (p.0 - cam_section).length_squared())
            });
            for pos in ready {
                // Nothing in it to draw: what reaches in from its
                // neighbours is drawn with them.
                if self.world.section(pos).is_none_or(|s| s.is_empty()) {
                    self.unmeshed.remove(&pos);
                    self.meshing.insert(pos);
                    self.show(pos, Default::default(), &mut emit);
                    continue;
                }
                if self.jobs.in_flight() >= cap {
                    // Check again next frame.
                    self.dirty = true;
                    break;
                }
                let mut snapshot = World::new();
                for n in neighbourhood(pos) {
                    if let Some(s) = self.world.section_arc(n) {
                        snapshot.insert_section(n, self.power.as_drawn(n, s, &self.ctx.reg));
                    }
                }
                self.unmeshed.remove(&pos);
                self.meshing.insert(pos);
                let roofs = Box::new(self.roofs_over(pos));
                self.jobs.submit(Job::Mesh(pos, snapshot, roofs));
            }
        }

        while self.jobs.in_flight() < cap {
            let Some((pos, data)) = self.incoming.pop_front() else {
                break;
            };
            let job = match data {
                SectionData::Pristine { gen_version } if gen_version == GEN_VERSION => {
                    Job::Generate(pos)
                }
                SectionData::Pristine { gen_version } => {
                    log::error!(
                        "section {:?} needs generator v{gen_version}, have v{GEN_VERSION}",
                        pos.0
                    );
                    continue;
                }
                SectionData::Full(blob) => Job::Decode(pos, blob),
            };
            self.loading.insert(pos);
            self.jobs.submit(job);
        }

        self.update_whole();
        self.update_lod(cam, &mut emit);
    }

    /// Section `pos` has been meshed: show it.
    fn show(&mut self, pos: SectionPos, mesh: SectionMesh, emit: &mut impl FnMut(TerrainEvent)) {
        if self.meshing.remove(&pos) {
            if self.remesh.remove(&pos) {
                self.unmeshed.insert(pos);
                self.dirty = true;
            } else {
                self.meshed.insert(pos);
            }
            // Even an outdated mesh beats the one shown.
            let mut turners = crate::mesh::turning(&self.ctx.reg, &self.world, pos);
            for t in &mut turners {
                t.mesh.light = mesh.light.clone();
            }
            let events = [
                if mesh.is_empty() {
                    TerrainEvent::Remove(pos)
                } else {
                    TerrainEvent::Upload(pos, mesh)
                },
                TerrainEvent::Turners(pos, turners),
            ];
            // Held back with a change to bricks it shows.
            let again = self.remesh.contains(&pos) || self.unmeshed.contains(&pos);
            self.join_holds(pos);
            match self.holds.iter_mut().find(|h| h.waiting.contains(&pos)) {
                Some(h) => {
                    if !again {
                        h.waiting.remove(&pos);
                    }
                    h.stash.extend(events);
                }
                None => events.into_iter().for_each(emit),
            }
        }
    }

    /// Choose far-terrain nodes for the camera's column, build missing ones
    /// with whatever job capacity sections left, and once the new set is
    /// complete swap it in for the old all at once (so nothing flickers
    /// out meanwhile, and old and new never overlap).
    fn update_lod(&mut self, cam: DVec3, emit: &mut impl FnMut(TerrainEvent)) {
        let s = SectionPos::containing(cam.floor().as_i64vec3()).0;
        let mut centre = IVec2::new(s.x, s.z);
        // Kept until the camera is a little way past its column, so one
        // going back and forth over the edge doesn't swap sets each time.
        if let Some((c, ..)) = self.lod_centre {
            let p = glam::DVec2::new(cam.x, cam.z) / SECTION_SIZE as f64;
            let lo = c.as_dvec2() - LOD_SLACK;
            let hi = c.as_dvec2() + 1.0 + LOD_SLACK;
            if p.cmpge(lo).all() && p.cmplt(hi).all() {
                centre = c;
            }
        }
        // A layer has full detail (in the middle) as long as it's surely
        // been sent, a little nearer than the server starts at.
        // (Either changes a bit further on the way out than on the way in,
        // so hovering there doesn't swap sets over and over.)
        let was = self.lod_centre.map(|(_, detail, shown)| (detail, shown));
        let detail = Layer::ALL.map(|l| {
            let slack = if was.is_some_and(|w| w.0[l as usize]) {
                DETAIL_MARGIN / 2.0
            } else {
                0.0
            };
            l.distance(cam.y) < superbrick_server::STREAM_HEIGHT - DETAIL_MARGIN + slack
        });
        let shown = Layer::ALL.map(|l| {
            l.seen_from(cam.y)
                || was.is_some_and(|w| w.1[l as usize])
                    && [-DETAIL_MARGIN, DETAIL_MARGIN]
                        .iter()
                        .any(|d| l.seen_from(cam.y + d))
        });
        if self.lod_centre != Some((centre, detail, shown)) {
            self.lod_centre = Some((centre, detail, shown));
            self.detail = detail;
            self.lod_wanted = Layer::ALL
                .into_iter()
                .filter(|&l| shown[l as usize])
                .flat_map(|l| lod::select(l, cam))
                .collect();
            let mut queue: Vec<LodKey> = self
                .lod_wanted
                .iter()
                .copied()
                .filter(|k| !self.lod_shown.contains(k) && !self.lod_meshing.contains(k))
                .collect();
            let p = glam::DVec2::new(cam.x, cam.z) / SECTION_SIZE as f64;
            queue.sort_by(|a, b| b.distance_to(p).total_cmp(&a.distance_to(p)));
            self.lod_queue = queue;
            let wanted = &self.lod_wanted;
            self.lod_ready.retain(|k, _| wanted.contains(k));
        }
        let cap = self.jobs.capacity();
        while self.jobs.in_flight() < cap {
            let Some(key) = self.lod_queue.pop() else {
                break;
            };
            self.lod_meshing.insert(key);
            self.jobs.submit(Job::Lod(key));
        }
        let complete = self.lod_queue.is_empty()
            && !self.lod_meshing.iter().any(|k| self.lod_wanted.contains(k));
        // Where nothing's shown yet (come from far off, say) they needn't
        // wait for one another: the nearest come first.
        if !complete && !self.lod_ready.is_empty() {
            let shown = &mut self.lod_shown;
            let free: Vec<LodKey> = (self.lod_ready.keys().copied())
                .filter(|k| !shown.iter().any(|s| s.overlaps(*k)))
                .collect();
            for key in free {
                let mesh = self.lod_ready.remove(&key).expect("just seen");
                shown.insert(key);
                emit(TerrainEvent::UploadLod(key, mesh));
            }
        }
        if complete {
            for (key, mesh) in self.lod_ready.drain() {
                self.lod_shown.insert(key);
                emit(TerrainEvent::UploadLod(key, mesh));
            }
        }
        if complete && self.lod_shown.len() > self.lod_wanted.len() {
            let wanted = &self.lod_wanted;
            self.lod_shown.retain(|k| {
                let keep = wanted.contains(k);
                if !keep {
                    emit(TerrainEvent::RemoveLod(*k));
                }
                keep
            });
        }
    }

    /// Whether every neighbour of a known section is known: bricks reach at
    /// most one section past their owner, so these are all that can touch it.
    /// So must everything above them be, which can shade it.
    fn ready(&self, pos: SectionPos) -> bool {
        let known = |n: SectionPos| {
            // (What isn't here of another layer may never come: it's too far
            // off to matter, or too deep in it. If it does, it has this
            // meshed again: `arrived`.)
            self.known.contains(&n)
                || Layer::of(n.0.y) != Layer::of(pos.0.y)
                || self.columns.get(&column(n)).is_some_and(|&top| n.0.y > top)
        };
        neighbourhood(pos).all(known)
            && neighbourhood(pos)
                .filter(|n| n.0.y == pos.0.y + 1)
                .all(|n| {
                    let top = self.columns.get(&column(n)).copied().unwrap_or(n.0.y);
                    (n.0.y + 1..=top).all(|y| known(SectionPos(IVec3::new(n.0.x, y, n.0.z))))
                })
    }

    /// What's covered above `pos`'s neighbourhood, per column around it.
    fn roofs_over(&self, pos: SectionPos) -> Roofs {
        let mut out = [[0; 16]; 9];
        let layer = Layer::of(pos.0.y);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let roof = &mut out[((dz + 1) * 3 + dx + 1) as usize];
                let (x, z) = (pos.0.x + dx, pos.0.z + dz);
                let top = self
                    .columns
                    .get(&(layer, IVec2::new(x, z)))
                    .copied()
                    .unwrap_or(pos.0.y);
                // And what's in the layer above, if it's here.
                let over = layer.above().and_then(|l| {
                    let top = *self.columns.get(&(l, IVec2::new(x, z)))?;
                    Some(l.span().0.max(pos.0.y + 2)..=top)
                });
                for y in (pos.0.y + 2..=top).chain(over.into_iter().flatten()) {
                    if let Some(r) = self.roofs.get(&SectionPos(IVec3::new(x, y, z))) {
                        for (o, w) in roof.iter_mut().zip(r) {
                            *o |= w;
                        }
                    }
                }
            }
        }
        out
    }

    /// After an edit in `pos`, work out its roof again; where that changed
    /// what's covered, light the sections below again, down to where
    /// something else covers it anyway.
    fn reroof(&mut self, pos: SectionPos) {
        let Some(section) = self.world.section(pos) else {
            return;
        };
        let new = light::roof(&self.ctx.reg, section);
        let old = self.roofs.get(&pos).copied().unwrap_or([0; 16]);
        if new == old {
            return;
        }
        if new == [0; 16] {
            self.roofs.remove(&pos);
        } else {
            self.roofs.insert(pos, new);
        }
        let mut changed: Roof = std::array::from_fn(|i| old[i] ^ new[i]);
        // Where something higher up covers it, nothing changes below. (It
        // shades the layer under its own as well: `roofs_over`.)
        let layer = Layer::of(pos.0.y);
        for (p, r) in &self.roofs {
            if (p.0.x, p.0.z) == (pos.0.x, pos.0.z)
                && p.0.y > pos.0.y
                && (Layer::of(p.0.y) == layer || Some(Layer::of(p.0.y)) == layer.above())
            {
                for (c, w) in changed.iter_mut().zip(r) {
                    *c &= !w;
                }
            }
        }
        // Below the neighbourhood of `pos` (which meshes again anyway).
        let mut y = pos.0.y - 2;
        let lowest = self
            .known
            .iter()
            .filter(|p| (p.0.x, p.0.z) == (pos.0.x, pos.0.z))
            .filter(|p| {
                let l = Layer::of(p.0.y);
                l == layer || l.above() == Some(layer)
            })
            .map(|p| p.0.y)
            .min();
        while lowest.is_some_and(|l| y >= l) && changed != [0; 16] {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let p = SectionPos(pos.0 + IVec3::new(dx, 0, dz));
                    let p = SectionPos(IVec3::new(p.0.x, y, p.0.z));
                    self.relight(p);
                }
            }
            // Sections further down are covered by this one too.
            if let Some(r) = self
                .roofs
                .get(&SectionPos(IVec3::new(pos.0.x, y + 1, pos.0.z)))
            {
                for (c, w) in changed.iter_mut().zip(r) {
                    *c &= !w;
                }
            }
            y -= 1;
        }
        self.dirty = true;
    }
}

fn neighbourhood(pos: SectionPos) -> impl Iterator<Item = SectionPos> {
    (-1..=1).flat_map(move |z| {
        (-1..=1).flat_map(move |y| (-1..=1).map(move |x| SectionPos(pos.0 + IVec3::new(x, y, z))))
    })
}

#[cfg(test)]
mod tests {
    use superbrick_common::protocol::ClientMsg;
    use superbrick_server::Server;
    use web_time::Instant;

    use super::*;

    /// What each kind of job costs, on one thread, round the start of a few
    /// worlds. Run with `cargo test --release -p superbrick-client --
    /// --ignored --nocapture job_costs`.
    #[test]
    #[ignore]
    fn job_costs() {
        const ROUND: i32 = 2;
        for seed in [1, 55] {
            let ctx = jobs::context(seed);
            let mut t = Terrain::with_context(ctx.clone());
            let round = |r: i32| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (x, z)));
            let took = |start: Instant, n: usize| {
                let all = start.elapsed().as_secs_f64() * 1000.0;
                format!("{n} in {all:.0} ms, {:.3} each", all / n.max(1) as f64)
            };
            let start = Instant::now();
            for (x, z) in round(ROUND + 1) {
                let (lo, hi) = ctx.wg.column_bounds(x, z);
                t.columns
                    .insert(column(SectionPos(IVec3::new(x, hi, z))), hi);
                for y in lo..=hi {
                    let pos = SectionPos(IVec3::new(x, y, z));
                    let section = ctx.wg.generate(&ctx.reg, pos);
                    let roof = light::roof(&ctx.reg, &section);
                    t.roofs.insert(pos, roof);
                    t.world.insert_section(pos, section);
                }
            }
            println!("seed {seed}\n  generate {}", took(start, t.roofs.len()));
            let near = |p: &SectionPos| p.0.x.abs().max(p.0.z.abs()) <= ROUND;
            let all: Vec<_> = (t.world.sections().map(|(p, _)| p)).filter(near).collect();
            // (The best of a few goes: others may be busy too.)
            let best = |what: &str, go: &mut dyn FnMut()| {
                let took = (0..7).map(|_| {
                    let start = Instant::now();
                    go();
                    start.elapsed().as_secs_f64() * 1000.0
                });
                let ms = took.fold(f64::MAX, f64::min) / all.len() as f64;
                println!("  {what} {} in {ms:.2} ms each", all.len());
            };
            let mut size = [0; 2];
            best("mesh", &mut || {
                size = [0; 2];
                for &p in &all {
                    let m = crate::mesh::mesh_section_with(&ctx.reg, &t.world, p, true);
                    size[0] += m.quads.len();
                    size[1] += m.studs.len();
                }
            });
            println!("    {} quads, {} studs", size[0], size[1]);
            best("light", &mut || {
                for &p in &all {
                    let roofs = t.roofs_over(p);
                    std::hint::black_box(light::light(&ctx.reg, &t.world, p, &roofs));
                }
            });
            for level in 1..=lod::MAX_LEVEL {
                let start = Instant::now();
                for (x, z) in round(2) {
                    let layer = Layer::Ground;
                    std::hint::black_box(lod::mesh(&ctx.wg, LodKey { layer, level, x, z }));
                }
                println!("  lod {level}: {}", took(start, 25));
            }
        }
    }

    /// Tests waiting longer than this on the world give up. (A busy CI
    /// machine can take minutes over what takes seconds here.)
    const STUCK: Duration = Duration::from_secs(600);

    /// Each frame: when, and what it showed.
    type Frames = Vec<(Instant, Vec<Shown>)>;

    /// What a frame showed, for `bricks_are_never_drawn_twice_or_not_at_all`.
    #[derive(Debug, PartialEq)]
    enum Shown {
        Section(SectionPos),
        Construct(u32),
        Settle(u32),
        Gone(u32),
    }

    /// A tower cut through falls as a construct and lands on its stump:
    /// the construct shows in the frame its section is shown without its
    /// bricks, and on landing it glides into place, then goes in the frame
    /// its section shows them back in. So its bricks never flicker.
    #[test]
    fn bricks_are_never_drawn_twice_or_not_at_all() {
        use superbrick_common::protocol::WireBrick;
        let mut server = Server::new(1, None);
        let end = server.connect();
        let mut t = Terrain::new(1);
        // However slowly this meshes, wait for it: what's shown together is
        // the point, not how soon.
        t.hold_max = Duration::from_secs(60);
        let ground = t.ctx.wg.surface_height(5, 5);
        let cam = DVec3::new(5.0, ground as f64 + 200.0, 5.0);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        })
        .unwrap();
        end.send(ClientMsg::Position(cam)).unwrap();
        let mut frames: Frames = Vec::new();
        // Run until idle (and while `more`), keeping what's shown.
        let run = |server: &mut Server,
                   t: &mut Terrain,
                   frames: &mut Frames,
                   more: &dyn Fn(&Frames) -> bool| {
            let start = Instant::now();
            let mut idle = 0;
            while idle < 5 || more(frames) {
                let mut shown = Vec::new();
                let mut on = |e: TerrainEvent| match e {
                    TerrainEvent::Upload(p, _) | TerrainEvent::Remove(p) => {
                        shown.push(Shown::Section(p))
                    }
                    TerrainEvent::Construct(id, ..) => shown.push(Shown::Construct(id)),
                    TerrainEvent::ConstructSettle(id, ..) => shown.push(Shown::Settle(id)),
                    TerrainEvent::ConstructGone(id) => shown.push(Shown::Gone(id)),
                    _ => {}
                };
                server.tick();
                while let Some(msg) = end.try_recv().unwrap() {
                    t.handle(msg, &mut on);
                }
                t.update(cam, &mut on);
                frames.push((Instant::now(), shown));
                idle = if t.is_idle() && t.holds.is_empty() {
                    idle + 1
                } else {
                    0
                };
                assert!(start.elapsed() < STUCK, "stuck");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        run(&mut server, &mut t, &mut frames, &|_: &Frames| false);
        let (_, _, dist) = t.raycast(cam, DVec3::NEG_Y, 1000.0).expect("ground");
        let top = (cam.y - dist).round() as i64;
        let reg = &t.ctx.reg;
        let brick = |k: i64| {
            WireBrick::new(&Brick {
                kind: superbrick_common::shape::BrickKind {
                    shape: reg.by_name("brick_1x1").unwrap(),
                    colour: superbrick_common::colour::RED,
                },
                pos: I64Vec3::new(0, top + 12 * k, 0),
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            })
        };
        let tower: Vec<_> = (0..5).map(brick).collect();
        for (i, b) in tower.iter().enumerate() {
            end.send(ClientMsg::Edit(i as u32, EditOp::Place(*b)))
                .unwrap();
        }
        run(&mut server, &mut t, &mut frames, &|_: &Frames| false);
        // Cut from straight above: the three above fall onto the stump.
        let from = frames.len();
        end.send(ClientMsg::Edit(9, EditOp::Remove(tower[1])))
            .unwrap();
        // Fallen onto its stump and come to rest, it's set down (G).
        let falling = |f: &Frames| f.len() < from + 150;
        run(&mut server, &mut t, &mut frames, &falling);
        let id = frames[from..]
            .iter()
            .flat_map(|(_, s)| s)
            .find_map(|e| match e {
                Shown::Construct(id) => Some(*id),
                _ => None,
            })
            .expect("it fell");
        end.send(ClientMsg::Position(DVec3::new(
            5.0,
            top as f64 + 100.0,
            60.0,
        )))
        .unwrap();
        end.send(ClientMsg::Settle { id }).unwrap();
        let landing = |f: &Frames| !f[from..].iter().any(|(_, s)| s.contains(&Shown::Gone(id)));
        run(&mut server, &mut t, &mut frames, &landing);
        let after = &frames[from..];
        let at = |want: &dyn Fn(&Shown) -> bool| after.iter().position(|(_, s)| s.iter().any(want));
        let section = SectionPos::containing(tower[2].pos.into());
        let spawned = at(&|e| *e == Shown::Construct(id)).unwrap();
        let first_mesh = at(&|e| *e == Shown::Section(section)).unwrap();
        assert_eq!(
            spawned, first_mesh,
            "shown with its section meshed without it"
        );
        let settle = at(&|e| *e == Shown::Settle(id)).unwrap_or_else(|| {
            panic!(
                "glides into place: {:?}",
                after
                    .iter()
                    .map(|f| &f.1)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            )
        });
        let gone = at(&|e| *e == Shown::Gone(id)).unwrap();
        assert!(after[gone].0 - after[settle].0 >= Duration::from_secs_f64(SETTLE_GLIDE * 0.9));
        let landed = SectionPos::containing(tower[1].pos.into());
        let meshed = after[settle..]
            .iter()
            .position(|(_, s)| s.contains(&Shown::Section(landed)))
            .map(|i| i + settle);
        assert_eq!(
            meshed,
            Some(gone),
            "gone with its section meshed with it in"
        );
    }

    /// Streaming from an in-process server meshes everything inside the
    /// streamed radius and goes idle; moving away forgets it all again.
    #[test]
    fn streams_from_server_to_idle() {
        let mut server = Server::new(1, None);
        let end = server.connect();
        let mut t = Terrain::new(1);
        let cam = DVec3::ZERO;
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        })
        .unwrap();
        end.send(ClientMsg::Position(cam)).unwrap();

        let shown = std::cell::RefCell::new(Set::default());
        let mut on_event = |e| match e {
            // (Again for a section something changed around since, which
            // depends on what came first; it replaces the old one.)
            TerrainEvent::Upload(p, _) => {
                shown.borrow_mut().insert(p);
            }
            // Empty meshes were never uploaded but are removed too.
            TerrainEvent::Remove(p) => {
                shown.borrow_mut().remove(&p);
            }
            _ => {}
        };
        let start = Instant::now();
        let mut idle_ticks = 0;
        while idle_ticks < 5 {
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on_event);
            }
            t.update(cam, &mut on_event);
            idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
            assert!(start.elapsed() < STUCK, "stuck");
            std::thread::sleep(Duration::from_millis(2));
        }
        // Every column whose whole neighbourhood was streamed is meshed.
        let r = superbrick_server::STREAM_RADIUS;
        let streamed = |x: i32, z: i32| x * x + z * z <= r * r;
        let shown_cols: Set<_> = shown.borrow().iter().map(|&p| column(p).1).collect();
        let mut expected = 0;
        for z in -r..=r {
            for x in -r..=r {
                if (-1..=1).all(|dz| (-1..=1).all(|dx| streamed(x + dx, z + dz))) {
                    expected += 1;
                    assert!(shown_cols.contains(&IVec2::new(x, z)), "column {x},{z}");
                }
            }
        }
        assert!(expected > 50);
        assert!(t.unmeshed.iter().all(|&p| !t.ready(p)));
        // Far terrain is complete, and the shown columns reach past where
        // it fades in, with nothing standing in for them any more.
        assert!(!t.lod_wanted.is_empty());
        assert_eq!(t.lod_shown, t.lod_wanted);
        let centre = column(SectionPos::containing(cam.floor().as_i64vec3())).1;
        for z in -r..=r {
            for x in -r..=r {
                let near = (IVec2::new(x, z) - centre).abs().as_dvec2() * SECTION_SIZE as f64;
                if (near - SECTION_SIZE as f64).max(glam::DVec2::ZERO).length() < lod::fade().1 {
                    assert!(
                        shown_cols.contains(&IVec2::new(x, z)),
                        "column {x},{z} inside the fade"
                    );
                    let slab = (Layer::Ground, IVec2::new(x, z));
                    assert!(t.whole().contains(&slab), "column {x},{z} isn't whole");
                }
            }
        }

        end.send(ClientMsg::Position(DVec3::new(1e7, 0.0, 0.0)))
            .unwrap();
        server.tick();
        while let Some(msg) = end.try_recv().unwrap() {
            t.handle(msg, &mut on_event);
        }
        assert!(shown.borrow().is_empty());
        assert!(t.world.sections().next().is_none());
    }

    /// Flying across sections while jobs are in flight never leaves stale
    /// meshes, and settles on exactly the right set.
    #[test]
    fn flying_keeps_meshes_consistent() {
        let mut server = Server::new(1, None);
        let end = server.connect();
        let mut t = Terrain::new(1);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        })
        .unwrap();

        let shown = std::cell::RefCell::new(Set::default());
        let mut on_event = |e| match e {
            // (Again when something changed round it: that replaces it.)
            TerrainEvent::Upload(p, _) => {
                shown.borrow_mut().insert(p);
            }
            TerrainEvent::Remove(p) => {
                shown.borrow_mut().remove(&p);
            }
            _ => {}
        };
        let mut step = |t: &mut Terrain, cam: DVec3| {
            end.send(ClientMsg::Position(cam)).unwrap();
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on_event);
            }
            t.update(cam, &mut on_event);
        };

        // Fly diagonally, a third of a section per tick, without waiting.
        let mut cam = DVec3::ZERO;
        for _ in 0..60 {
            cam += DVec3::new(213.0, 0.0, 150.0);
            step(&mut t, cam);
        }
        let start = Instant::now();
        let mut idle_ticks = 0;
        while idle_ticks < 5 {
            step(&mut t, cam);
            idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
            assert!(start.elapsed() < STUCK, "stuck");
            std::thread::sleep(Duration::from_millis(2));
        }

        let c = SectionPos::containing(cam.as_i64vec3()).0;
        let centre = IVec2::new(c.x, c.z);
        let r = superbrick_server::STREAM_RADIUS;
        let streamed = |p: IVec2| (p - centre).length_squared() <= r * r;
        // The server only forgets columns past a larger radius.
        let f = superbrick_server::FORGET_RADIUS;
        let kept = |p: IVec2| (p - centre).length_squared() <= f * f;
        let meshable =
            |p: IVec2| (-1..=1).all(|dz| (-1..=1).all(|dx| streamed(p + IVec2::new(dx, dz))));
        let shown_cols: Set<_> = shown.borrow().iter().map(|&p| column(p).1).collect();
        for col in &shown_cols {
            assert!(kept(*col), "stale column {col}");
        }
        for z in -r..=r {
            for x in -r..=r {
                let col = centre + IVec2::new(x, z);
                if meshable(col) {
                    assert!(shown_cols.contains(&col), "missing column {col}");
                }
            }
        }
        // Nothing left over from the flight.
        assert!(t.known.iter().all(|&p| kept(column(p).1)));
        assert!(t.columns.keys().all(|&(_, col)| kept(col)));
    }

    /// Two constructs come at once wait for the same meshes, and neither
    /// longer than it takes to make them.
    #[test]
    fn changes_waiting_for_one_section_are_shown_together() {
        let mut t = Terrain::new(1);
        let pos = SectionPos(IVec3::ZERO);
        t.meshing.insert(pos);
        let around = WorldBox {
            min: pos.origin(),
            max: pos.origin() + 10,
        };
        let mut shown = Vec::new();
        let mut emit = |e: TerrainEvent| {
            shown.push(match e {
                TerrainEvent::ConstructGone(id) => id,
                TerrainEvent::Upload(..) | TerrainEvent::Remove(_) => 0,
                _ => return,
            })
        };
        for id in [7, 8, 9] {
            t.hold(id, Some(around), 0.0);
            t.out(TerrainEvent::ConstructGone(id), &mut emit);
        }
        t.release(&mut emit);
        t.show(pos, SectionMesh::default(), &mut emit);
        t.release(&mut emit);
        assert!(t.holds.is_empty());
        assert_eq!(shown, [0, 7, 8, 9]);
    }

    /// Meshes held back for a construct go with the land they're of.
    #[test]
    fn nothing_held_back_is_shown_of_land_left_behind() {
        let mut t = Terrain::new(1);
        let [left, stays] = [0, 1].map(|x| SectionPos(IVec3::new(x, 0, 0)));
        t.unmeshed.extend([left, stays]);
        let around = WorldBox {
            min: left.origin(),
            max: stays.origin() + SECTION_SIZE as i64,
        };
        t.hold(7, Some(around), 0.0);
        let mut shown = Vec::new();
        let mut emit = |e: TerrainEvent| shown.extend(e.section());
        for p in [left, stays] {
            t.unmeshed.remove(&p);
            t.meshing.insert(p);
        }
        t.show(left, SectionMesh::default(), &mut emit);
        t.going.insert(column(left));
        t.forget_going(&mut emit);
        t.show(stays, SectionMesh::default(), &mut emit);
        t.release(&mut emit);
        // (It may be taken away, though it was never shown.)
        assert_eq!(shown.iter().filter(|&&p| p == left).count(), 1);
        assert!(shown.contains(&stays));
    }

    /// An edit lights again the sections its light can reach, and where it
    /// changes what a section roofs over, the sections below that.
    #[test]
    fn edits_relight_what_their_light_reaches() {
        use superbrick_common::shape::{BrickKind, Colour};
        let mut t = Terrain::new(1);
        let ctx = t.ctx.clone();
        let reg = &ctx.reg;
        // A column of five known, meshed sections, and its neighbours.
        for z in -1..=1 {
            for x in -1..=1 {
                t.columns.insert((Layer::Ground, IVec2::new(x, z)), 0);
                for y in -4..=0 {
                    let p = SectionPos(IVec3::new(x, y, z));
                    t.known.insert(p);
                    t.meshed.insert(p);
                }
            }
        }
        // A plate in the top section, near its +x side, roofing a column.
        let brick = Brick {
            kind: BrickKind {
                shape: reg.by_name("plate_2x2").unwrap(),
                colour: Colour(0),
            },
            pos: I64Vec3::new(600, 300, 300),
            orient: superbrick_common::orientation::Orientation::yaw(0),
            flags: superbrick_common::section::BrickFlags::default(),
            state: 0,
        };
        t.world.place(reg, brick).unwrap();
        t.remesh_brick(&brick);
        let again = |t: &Terrain, x, y, z| t.unmeshed.contains(&SectionPos(IVec3::new(x, y, z)));
        assert!(again(&t, 1, 0, 0), "the neighbour its light reaches");
        assert!(!again(&t, -1, 0, 0), "beyond its light");
        assert!(
            again(&t, 0, -3, 0) && again(&t, 1, -4, 0),
            "the sections it roofs over"
        );
        assert!(t.roofs.contains_key(&SectionPos(IVec3::ZERO)));

        // Once something higher covers the same cells, nothing below changes.
        for y in -4..=0 {
            for x in -1..=1 {
                let p = SectionPos(IVec3::new(x, y, 0));
                if t.unmeshed.remove(&p) {
                    t.meshed.insert(p);
                }
            }
        }
        t.columns.insert((Layer::Ground, IVec2::ZERO), 1);
        t.roofs.insert(SectionPos(IVec3::Y), [u64::MAX; 16]);
        t.world.remove(reg, t.world.find(reg, brick.key()).unwrap());
        t.remesh_brick(&brick);
        assert!(!again(&t, 0, -3, 0), "already covered from above");
    }

    /// A layer's edge doesn't wait for sections of the next that were never
    /// sent, and what's empty has nothing to be meshed for.
    #[test]
    fn a_layers_edge_meshes_without_the_next() {
        let mut t = Terrain::new(1);
        let first = Layer::Ground.span().0;
        for z in -1..=1 {
            for x in -1..=1 {
                let at = IVec2::new(x, z);
                // The ground's here, but only from its third section up.
                t.columns.insert((Layer::Ground, at), 0);
                t.columns.insert((Layer::Void, at), first - 1);
                t.known.insert(SectionPos(IVec3::new(x, first + 2, z)));
                for y in first - 3..first {
                    t.known.insert(SectionPos(IVec3::new(x, y, z)));
                }
            }
        }
        let edge = SectionPos(IVec3::new(0, first - 1, 0));
        assert!(t.ready(edge));
        // But within a layer, it waits.
        assert!(!t.ready(SectionPos(IVec3::new(0, first + 2, 0))));
        t.unmeshed.insert(edge);
        t.dirty = true;
        t.update(DVec3::ZERO, |_| {});
        assert!(t.meshed.contains(&edge), "empty: meshed at once");
    }

    /// Something built at the bottom of one layer shades the top of the
    /// next one down.
    #[test]
    fn roofs_shade_across_a_layers_edge() {
        use superbrick_common::shape::{BrickKind, Colour};
        let mut t = Terrain::new(1);
        let ctx = t.ctx.clone();
        let first = Layer::Air.span().0;
        for (layer, top) in [(Layer::Ground, first - 1), (Layer::Air, first)] {
            t.columns.insert((layer, IVec2::ZERO), top);
        }
        for y in first - 4..=first {
            let p = SectionPos(IVec3::new(0, y, 0));
            t.known.insert(p);
            t.meshed.insert(p);
        }
        let brick = Brick {
            kind: BrickKind {
                shape: ctx.reg.by_name("plate_2x2").unwrap(),
                colour: Colour(0),
            },
            pos: I64Vec3::new(300, first as i64 * SECTION_SIZE as i64 + 300, 300),
            orient: superbrick_common::orientation::Orientation::yaw(0),
            flags: superbrick_common::section::BrickFlags::default(),
            state: 0,
        };
        t.world.place(&ctx.reg, brick).unwrap();
        t.remesh_brick(&brick);
        for y in first - 4..first {
            assert!(t.unmeshed.contains(&SectionPos(IVec3::new(0, y, 0))), "{y}");
        }
    }

    /// Edits from the server land in the client's world and the sections
    /// they touch are meshed again, including above the generated surface.
    #[test]
    fn edits_apply_and_remesh() {
        use superbrick_common::protocol::{EditOp, WireBrick};

        let mut server = Server::new(1, None);
        let end = server.connect();
        let mut t = Terrain::new(1);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        })
        .unwrap();
        let cam = DVec3::ZERO;
        end.send(ClientMsg::Position(cam)).unwrap();

        let uploads = std::cell::RefCell::new(Vec::new());
        let mut on_event = |e| {
            if let TerrainEvent::Upload(p, _) = e {
                uploads.borrow_mut().push(p);
            }
        };
        let mut settle = |t: &mut Terrain| {
            let start = Instant::now();
            let mut idle_ticks = 0;
            while idle_ticks < 5 {
                server.tick();
                while let Some(msg) = end.try_recv().unwrap() {
                    t.handle(msg, &mut on_event);
                }
                t.update(cam, &mut on_event);
                for msg in t.take_outbox() {
                    end.send(msg).unwrap();
                }
                idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
                assert!(start.elapsed() < STUCK, "stuck");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        settle(&mut t);

        // A tower of 1×1 bricks from the ground to two sections up.
        let top = ground_top(&t, 0, 0);
        let n = 2 * SECTION_SIZE as i64 / 12 + 1;
        let tower: Vec<_> = (0..=n).map(|k| one_by_one([0, top + 12 * k, 0])).collect();
        let (low, high) = (tower[0], tower[n as usize]);
        for b in &tower {
            end.send(ClientMsg::Edit(0, EditOp::Place(*b))).unwrap();
        }
        uploads.borrow_mut().clear();
        settle(&mut t);

        // All in the client's world; the top is what a raycast finds.
        let reg = ShapeRegistry::builtin();
        assert!(t.world.find(&reg, low.key(&reg).unwrap()).is_some());
        let down = DVec3::NEG_Y;
        let hit = |t: &Terrain, y: i64| {
            t.raycast(DVec3::new(5.0, y as f64, 5.0), down, 100.0)
                .map(|(b, face, _)| (WireBrick::new(&b), face))
        };
        let above = high.pos[1] + 50;
        assert_eq!(hit(&t, above), Some((high, Dir::PosY)));
        let high_section = SectionPos::containing(high.position());
        assert!(uploads.borrow().contains(&high_section));
        assert!(
            uploads
                .borrow()
                .contains(&SectionPos::containing(low.position()))
        );

        // Removing the top one takes it away again.
        end.send(ClientMsg::Edit(0, EditOp::Remove(high))).unwrap();
        settle(&mut t);
        assert_eq!(hit(&t, above), Some((tower[n as usize - 1], Dir::PosY)));
        assert!(t.known.contains(&high_section));
    }

    #[test]
    fn predicted_edits_show_at_once_and_settle() {
        use superbrick_common::protocol::{EditOp, WireBrick};

        let mut server = Server::new(1, None);
        let end = server.connect();
        // A second player, who only edits.
        let other = server.connect();
        let mut t = Terrain::new(1);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        })
        .unwrap();
        let cam = DVec3::ZERO;
        end.send(ClientMsg::Position(cam)).unwrap();
        let mut pump = |t: &mut Terrain, ticks: usize| {
            for _ in 0..ticks {
                server.tick();
                while let Some(msg) = end.try_recv().unwrap() {
                    t.handle(msg, &mut |_| {});
                }
                t.update(cam, &mut |_| {});
                for msg in t.take_outbox() {
                    end.send(msg).unwrap();
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let start = Instant::now();
        while !t.is_idle() || start.elapsed() < Duration::from_millis(200) {
            pump(&mut t, 1);
            assert!(start.elapsed() < STUCK, "stuck");
        }

        let ground = ground_top(&t, 0, 0);
        let brick = one_by_one([0, ground, 0]);
        let section = SectionPos::containing(brick.position());
        let version = |t: &Terrain| t.world.section(section).unwrap().version();
        let hit = |t: &Terrain| {
            t.raycast(
                DVec3::new(5.0, (ground + 80) as f64, 5.0),
                DVec3::NEG_Y,
                100.0,
            )
            .map(|(b, _, _)| WireBrick::new(&b))
        };
        let v0 = version(&t);

        // Shown before the server has heard of it.
        assert!(t.predict(1, EditOp::Place(brick)));
        assert_eq!(hit(&t), Some(brick));
        // A second copy can't be predicted: it overlaps the first.
        assert!(!t.predict(2, EditOp::Place(brick)));

        // Confirmed: one brick, one version step, nothing left pending.
        end.send(ClientMsg::Edit(1, EditOp::Place(brick))).unwrap();
        pump(&mut t, 3);
        assert_eq!(hit(&t), Some(brick));
        assert_eq!(version(&t), v0 + 1);
        assert!(t.predictions.is_empty());
        assert_eq!(t.dropped, 0, "a confirmed edit isn't a conflict");

        // Another player gets a brick into the same spot first: ours is
        // refused, and theirs replaces our prediction.
        let ours = one_by_one([40, ground_top(&t, 40, 0), 0]);
        let ours_section = SectionPos::containing(ours.position());
        let ours_v0 = t.world.section(ours_section).unwrap().version();
        let theirs = WireBrick { colour: 4, ..ours };
        assert!(t.predict(3, EditOp::Place(ours)));
        other
            .send(ClientMsg::Edit(1, EditOp::Place(theirs)))
            .unwrap();
        pump(&mut t, 1);
        end.send(ClientMsg::Edit(3, EditOp::Place(ours))).unwrap();
        pump(&mut t, 3);
        let at = |t: &Terrain, x: f64| {
            t.raycast(
                DVec3::new(x, (ours.pos[1] + 80) as f64, 5.0),
                DVec3::NEG_Y,
                100.0,
            )
            .map(|(b, _, _)| WireBrick::new(&b))
        };
        assert_eq!(at(&t, 45.0), Some(theirs));
        assert!(t.predictions.is_empty());
        assert_eq!(t.dropped, 1);
        // Only theirs changed its section.
        let ours_v = t.world.section(ours_section).unwrap().version();
        assert_eq!(ours_v, ours_v0 + 1);

        // Built over grass: that's gone at once too, and the server's edits
        // (the grass's, then the brick's) come out at the same.
        let y = ground_top(&t, 0, 20);
        let grass = WireBrick {
            shape: t.ctx.reg.by_name("grass_tall").unwrap().0,
            ..one_by_one([0, y, 20])
        };
        let over = one_by_one([0, y, 20]);
        end.send(ClientMsg::Edit(4, EditOp::Place(grass))).unwrap();
        pump(&mut t, 3);
        let find = |t: &Terrain, w: WireBrick| {
            let b = w.brick(&t.ctx.reg).unwrap();
            t.world
                .find(&t.ctx.reg, b.key())
                .and_then(|r| t.world.get(r))
        };
        assert!(find(&t, grass).is_some());
        let v = version(&t);
        assert!(t.predict(5, EditOp::Place(over)));
        assert_eq!(find(&t, over).map(|b| WireBrick::new(&b)), Some(over));
        t.rewind();
        assert_eq!(find(&t, grass).map(|b| WireBrick::new(&b)), Some(grass));
        assert_eq!(version(&t), v);
        t.replay();
        end.send(ClientMsg::Edit(5, EditOp::Place(over))).unwrap();
        pump(&mut t, 3);
        assert_eq!(find(&t, over).map(|b| WireBrick::new(&b)), Some(over));
        assert_eq!(version(&t), v + 2);
        assert!(t.predictions.is_empty());
        assert_eq!(t.dropped, 1);
        drop(other);
    }

    /// The top of the natural terrain in the stud column at x..x+10,
    /// z..z+10, as the client has it.
    fn ground_top(t: &Terrain, x: i64, z: i64) -> i64 {
        let reg = &t.ctx.reg;
        let probe = WorldBox {
            min: I64Vec3::new(x + 5, -100_000, z + 5),
            max: I64Vec3::new(x + 6, 100_000, z + 6),
        };
        let mut top = i64::MIN;
        t.world.query(reg, probe, |_, b| {
            if b.flags
                .contains(superbrick_common::section::BrickFlags::NATURAL)
            {
                let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max;
                top = top.max(b.pos.y + size.y as i64);
            }
        });
        assert!(top > i64::MIN, "no ground at {x}, {z}");
        top
    }

    /// A red 1×1 brick with its minimum corner at `pos`.
    fn one_by_one(pos: [i64; 3]) -> superbrick_common::protocol::WireBrick {
        let reg = ShapeRegistry::builtin();
        superbrick_common::protocol::WireBrick::new(&Brick {
            kind: superbrick_common::shape::BrickKind {
                shape: reg.by_name("brick_1x1").unwrap(),
                colour: superbrick_common::shape::Colour(2),
            },
            pos: I64Vec3::from_array(pos),
            orient: superbrick_common::orientation::Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        })
    }

    #[test]
    fn walking_lands_steps_up_ledges_and_stops_at_walls() {
        use winit::event::ElementState;
        use winit::keyboard::KeyCode;

        use crate::camera::{Camera, FlyController};

        let mut t = Terrain::new(1);
        let reg = ShapeRegistry::builtin();
        let place = |t: &mut Terrain, name: &str, pos: [i64; 3]| {
            let b = Brick {
                kind: superbrick_common::shape::BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour: superbrick_common::shape::Colour(5),
                },
                pos: I64Vec3::from_array(pos),
                orient: Default::default(),
                flags: superbrick_common::section::BrickFlags::NATURAL,
                state: 0,
            };
            t.world.place(&reg, b).unwrap();
        };
        // A floor at y = 100, from z = 0 to 400, then a one-brick ledge,
        // then a two-brick wall further on.
        for z in (0..400).step_by(80) {
            for x in (0..80).step_by(80) {
                place(&mut t, "brick_8x8", [x, 88, z]);
            }
        }
        for x in (0..80).step_by(80) {
            place(&mut t, "brick_8x8", [x, 100, 160]);
            place(&mut t, "brick_8x8", [x, 100, 320]);
            place(&mut t, "brick_8x8", [x, 112, 320]);
        }
        for y in -1..=1 {
            t.known.insert(SectionPos(IVec3::new(0, y, 0)));
            t.known.insert(SectionPos(IVec3::new(0, y, -1)));
        }

        let mut cam = Camera::new(DVec3::new(40.0, 300.0, 40.0));
        // Facing +z.
        cam.yaw = std::f32::consts::PI;
        let mut fly = FlyController::default();
        fly.key(KeyCode::KeyF, ElementState::Pressed);
        let dt = 1.0 / 60.0;
        let run = |fly: &mut FlyController, cam: &mut Camera, secs: f64| {
            for _ in 0..(secs / dt as f64) as usize {
                fly.update(cam, dt, Some(&t));
            }
        };
        // Falls to the floor: eye 50 above its top.
        run(&mut fly, &mut cam, 2.0);
        assert!((cam.pos.y - 150.0).abs() < 1e-6, "{}", cam.pos.y);

        // Walks forward onto the ledge without jumping, off it again, and
        // stops at the wall, which is two bricks high.
        fly.key(KeyCode::KeyW, ElementState::Pressed);
        // The view glides up after: never more than a little a frame.
        let (mut seen, mut most) = (cam.pos.y, 0.0f64);
        for _ in 0..72 {
            run(&mut fly, &mut cam, 1.5 * dt as f64);
            let now = cam.pos.y + fly.lag();
            most = most.max((now - seen).abs());
            seen = now;
        }
        assert!((0.5..3.0).contains(&most), "{most} in a frame");
        assert!((seen - cam.pos.y).abs() < 0.5, "and gets there");
        assert!(
            (cam.pos.y - 162.0).abs() < 1e-6,
            "on the ledge: {}",
            cam.pos
        );
        run(&mut fly, &mut cam, 2.0);
        assert!((cam.pos.y - 150.0).abs() < 1e-6, "{}", cam.pos);
        assert!(
            (cam.pos.z - (320.0 - 4.0)).abs() < 1e-6,
            "at the wall: {}",
            cam.pos.z
        );

        // Jumping gets over it.
        fly.key(KeyCode::Space, ElementState::Pressed);
        run(&mut fly, &mut cam, 0.4);
        fly.key(KeyCode::Space, ElementState::Released);
        fly.key(KeyCode::KeyW, ElementState::Released);
        run(&mut fly, &mut cam, 1.0);
        assert!(cam.pos.z > 330.0, "{}", cam.pos.z);
        assert!((cam.pos.y - 174.0).abs() < 1e-6, "on the wall: {}", cam.pos);
    }

    /// The sea wets what its waves reach as they stand, and carries it.
    #[test]
    fn the_sea_is_as_high_as_its_waves() {
        use superbrick_worldgen::SEA_LEVEL;
        use superbrick_worldgen::swell::{Sea, strength};

        use crate::physics::{Surface, carried};
        use crate::water::under;

        let mut t = Terrain::new(1);
        t.world.flood(WorldBox {
            min: I64Vec3::new(-160, SEA_LEVEL - 100, -160),
            max: I64Vec3::new(240, SEA_LEVEL, 240),
        });
        let level = SEA_LEVEL as f64;
        let over = DVec3::new(40.0, level + 6.0, 40.0);
        let below = DVec3::new(40.0, level - 6.0, 40.0);
        assert_eq!(under(&t, over), None);
        assert_eq!(under(&t, below), Some(Fluid::Water));
        let sea = Sea::new(strength(
            superbrick_worldgen::weather::Look::forced(superbrick_common::weather::Weather::Storm),
            1.0,
        ));
        let (mut crests, mut troughs) = (0, 0);
        for k in 0..400 {
            let secs = k as f64 * 0.1;
            t.surface = Some(Surface {
                sea,
                secs,
                wake: 0.0,
            });
            let h = sea.height(40.0, 40.0, secs);
            if h > 8.0 {
                crests += 1;
                assert_eq!(under(&t, over), Some(Fluid::Water), "{h}");
                assert!(carried(&t, over).length() > 5.0);
            } else if h < -8.0 {
                troughs += 1;
                assert_eq!(under(&t, below), None, "{h}");
            }
        }
        assert!(crests > 20 && troughs > 20, "{crests} {troughs}");
        // Far down it's calm, and beside the sea nothing's carried.
        assert_eq!(under(&t, below - DVec3::Y * 60.0), Some(Fluid::Water));
        assert_eq!(carried(&t, over + DVec3::X * 300.0), DVec3::ZERO);
        // By the shore there's less of it, and it wets no higher.
        let edge = DVec3::new(239.0, level + 9.0, 40.0);
        for k in 0..400 {
            t.surface = Some(Surface {
                sea,
                secs: k as f64 * 0.1,
                wake: 0.0,
            });
            assert_eq!(under(&t, edge), None);
        }
    }

    #[test]
    fn walkers_sink_slowly_in_water_and_swim_up() {
        use winit::event::ElementState;
        use winit::keyboard::KeyCode;

        use crate::camera::{Camera, FlyController};

        let mut t = Terrain::new(1);
        let reg = ShapeRegistry::builtin();
        let place = |t: &mut Terrain, pos: [i64; 3], colour| {
            let b = Brick {
                kind: superbrick_common::shape::BrickKind {
                    shape: reg.by_name("brick_8x8").unwrap(),
                    colour,
                },
                pos: I64Vec3::from_array(pos),
                orient: Default::default(),
                flags: superbrick_common::section::BrickFlags::NATURAL,
                state: 0,
            };
            t.world.place(&reg, b).unwrap();
        };
        // A floor topped at y = 100 with 120 units of water on it.
        place(&mut t, [0, 88, 0], superbrick_common::colour::GREEN);
        t.world.flood(WorldBox {
            min: I64Vec3::new(0, 100, 0),
            max: I64Vec3::new(80, 220, 80),
        });
        for y in -1..=1 {
            t.known.insert(SectionPos(IVec3::new(0, y, 0)));
        }
        let mut cam = Camera::new(DVec3::new(40.0, 400.0, 40.0));
        let mut fly = FlyController::default();
        fly.key(KeyCode::KeyF, ElementState::Pressed);
        let dt = 1.0 / 60.0;
        let run = |fly: &mut FlyController, cam: &mut Camera, secs: f64| {
            let mut lowest = f64::MAX;
            for _ in 0..(secs / dt as f64) as usize {
                fly.update(cam, dt, Some(&t));
                lowest = lowest.min(cam.pos.y);
            }
            lowest
        };
        // Falls in, then sinks no faster than swimming pace.
        run(&mut fly, &mut cam, 0.7);
        let y = cam.pos.y;
        assert!(y < 270.0, "in the water: {y}");
        run(&mut fly, &mut cam, 0.5);
        assert!(y - cam.pos.y <= 0.5 * 60.0 + 1.0, "sank {}", y - cam.pos.y);
        // Comes to rest on the floor.
        run(&mut fly, &mut cam, 5.0);
        assert!((cam.pos.y - 150.0).abs() < 1e-6, "{}", cam.pos.y);
        // Space swims back up to the surface.
        fly.key(KeyCode::Space, ElementState::Pressed);
        run(&mut fly, &mut cam, 3.0);
        assert!(cam.pos.y > 220.0 + 50.0 - 56.0, "{}", cam.pos.y);
    }
}
