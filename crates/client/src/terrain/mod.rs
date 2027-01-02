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

mod again;
mod beams;
mod builds;
mod buried;
mod circuits;
mod constructs;
mod doors;
mod edits;
mod far;
mod holds;
mod lamps;
mod look;
pub(crate) mod made;
mod steam;
mod totals;
mod turns;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use web_time::Instant;

use brickstead_common::cable::{Cable, Mooring};
use brickstead_common::connect;
use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, UnitBox, WorldBox};
use brickstead_common::layer::{GROUND_FROM, Layer, Mask, Slab, slab as column};
use brickstead_common::orientation::Dir;
use brickstead_common::protocol::{
    ClientMsg, EditOp, SectionData, ServerMsg, WaterColumn, WireBrick,
};
use brickstead_common::quick::{Map, Set};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::water::Fluid;
use brickstead_common::world::{Brick, World};
use brickstead_worldgen::GEN_VERSION;
use glam::{DVec3, I64Vec3, IVec2, IVec3, Vec3};

use crate::jobs::{self, Context, Done, Job, Jobs};
use crate::light::{self, Roof, Roofs};
use crate::lit_air::Levels;
use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::SectionMesh;
use crate::power::Power;
use crate::sight::{self, Sights};

use again::{Blinking, Why};
use constructs::Loose;
use edits::{Change, Prediction};
use holds::{HOLD_MAX, Hold};
use turns::Turns;

pub use beams::Thrown;
pub use holds::SETTLE_GLIDE;
pub use totals::Total;

pub enum TerrainEvent {
    Upload(SectionPos, SectionMesh),
    /// A section's turning parts, drawn on their own (§5.5); with every
    /// upload or removal of it.
    Turners(SectionPos, Vec<crate::mesh::Turner>),
    /// There's nothing to draw of a section (any more), and what can be seen
    /// through it.
    Remove(SectionPos, crate::hidden::Sight),
    /// A section only looks different: its mesh, to be lit as it is.
    Recolour(SectionPos, SectionMesh),
    /// Or it's only lit differently.
    Relight(SectionPos, Arc<crate::lit::Lights>),
    UploadLod(LodKey, LodMesh),
    RemoveLod(LodKey),
    /// A loose construct: the point it turns around and what it fills, its
    /// meshes per section in world coordinates, and its turning parts meshed
    /// alone (so its wheels can roll), and the dry room in it.
    Construct(
        u32,
        (DVec3, WorldBox),
        Vec<(SectionPos, SectionMesh)>,
        Vec<crate::mesh::Turner>,
        Option<crate::hulls::Hull>,
    ),
    /// Construct `id`'s offset and rotation (see `protocol::Moved`).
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
            | TerrainEvent::Recolour(pos, _)
            | TerrainEvent::Relight(pos, _)
            | TerrainEvent::Remove(pos, _) => Some(*pos),
            _ => None,
        }
    }
}

pub struct Terrain {
    /// How the sea's surface moves now (`Session::set_surface`); still if
    /// it's not known.
    pub surface: Option<crate::physics::Surface>,
    jobs: Jobs,
    /// The lights that move about, and what they see.
    sights: Sights,
    /// The beams lamps throw, near and far.
    beams: beams::Beams,
    news: circuits::News,
    /// Water that's drawn on its way, and the time that goes by: the one
    /// it's drawn at (seconds).
    glides: crate::glide::Glides,
    cooling: crate::cooling::Cooling,
    trickles: crate::trickle::Trickles,
    pub clock: f64,
    /// The middle of the player's body, if that's in the dry room of a boat.
    pub in_hold: Option<DVec3>,
    doors: doors::Doors,
    pub(crate) world: World,
    /// Top section of each column the server has announced.
    pub(crate) columns: Map<Slab, i32>,
    /// Those of the deep's sections it says it doesn't send, and the ones
    /// changed by players that it's sent since (`buried.rs`).
    buried: Map<Slab, Mask>,
    bared: Set<SectionPos>,
    /// Columns the server has let go of, to be forgotten.
    going: Set<Slab>,
    /// Sections received but not yet handed to a job.
    incoming: VecDeque<(SectionPos, SectionData)>,
    /// The same by where they are.
    coming: Set<SectionPos>,
    /// Generate or decode jobs in flight.
    loading: Set<SectionPos>,
    /// Sections whose bricks are in `world` (or which are empty).
    pub(crate) known: Set<SectionPos>,
    /// The cell columns each known section roofs over, for lighting the
    /// sections below.
    pub(crate) roofs: Map<SectionPos, Roof>,
    /// How light it is in the sections meshed (`lit_air.rs`).
    pub(crate) levels: Map<SectionPos, Arc<Levels>>,
    meshing: Set<SectionPos>,
    pub(crate) meshed: Set<SectionPos>,
    /// Known sections not meshed yet, and whether one may have become
    /// ready since the last check.
    unmeshed: Set<SectionPos>,
    dirty: bool,
    turns: Turns,
    /// Whether all there was to load has been, once.
    loaded: bool,
    /// How much of it has been till then, 0 to 1: it never goes back.
    along: f32,
    /// Sections edited while a mesh job for them was running.
    remesh: Set<SectionPos>,
    /// Those of `unmeshed` and `remesh` of which only some is to be drawn
    /// again, and why.
    partly: Map<SectionPos, Why>,
    blinking: Blinking,
    /// Where the meshes of the sections shown are, of those that have any.
    extents: Map<SectionPos, Arc<crate::lit::Extents>>,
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
    /// Whether more may have become so since they were last looked for.
    look_whole: bool,
    lod_wanted: Set<LodKey>,
    lod_shown: Set<LodKey>,
    /// Nodes of the wanted set built but held back until all of it is,
    /// so a node and the ones it gives way to never overlap (they'd
    /// z-fight).
    lod_ready: Map<LodKey, LodMesh>,
    /// Those of them that came this frame.
    lod_came: Vec<LodKey>,
    lod_meshing: Set<LodKey>,
    lod_queue: Vec<LodKey>,
    /// What's changed of them since it was generated.
    builds: builds::Builds,
    /// Messages for the server.
    outbox: Vec<ClientMsg>,
    /// Constructs: their bricks as spawned, and where they are now.
    constructs: Map<u32, Loose>,
    /// Those to be meshed (again), and how many have come so far.
    unmade: Set<u32>,
    came: u64,
    /// Those that came since the last update.
    fresh: Set<u32>,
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

/// How long a frame takes in finished jobs, once the world's there: a mesh
/// takes up to 2 ms to put on the GPU, and as many as there are cores can be
/// done at once.
const SHOW_BUDGET: Duration = Duration::from_millis(2);

/// Some of the layers, from the bottom up.
pub type Detail = Vec<Layer>;

impl Terrain {
    #[cfg(test)]
    pub fn new(seed: u64) -> Self {
        Self::with(seed, &[])
    }

    /// The world of `seed`, with `things` of packs.
    pub fn with(seed: u64, things: &[brickstead_common::pack::Held]) -> Self {
        crate::mesh::RIVER_SEED.store(seed, std::sync::atomic::Ordering::Relaxed);
        Self::with_context(jobs::context(seed, things))
    }

    /// The world's seed.
    pub fn seed(&self) -> u64 {
        self.ctx.wg.seed()
    }

    fn with_context(ctx: Arc<Context>) -> Self {
        Self {
            jobs: Jobs::new(ctx.clone()),
            sights: Sights::default(),
            beams: Default::default(),
            news: Default::default(),
            glides: Default::default(),
            cooling: Default::default(),
            trickles: Default::default(),
            clock: 0.0,
            in_hold: None,
            doors: Default::default(),
            power: Power::new(&ctx.reg, ctx.wg.seed()),
            spins: Map::default(),
            ctx,
            remesh: Set::default(),
            partly: Map::default(),
            blinking: Blinking::default(),
            extents: Map::default(),
            pending_edits: Map::default(),
            predictions: Vec::new(),
            unwound: Vec::new(),
            dropped: 0,
            surface: None,
            lod_centre: None,
            detail: Default::default(),
            whole: Set::default(),
            look_whole: false,
            lod_wanted: Set::default(),
            lod_shown: Set::default(),
            lod_ready: Map::default(),
            lod_came: Vec::new(),
            lod_meshing: Set::default(),
            lod_queue: Vec::new(),
            builds: Default::default(),
            outbox: Vec::new(),
            constructs: Map::default(),
            unmade: Set::default(),
            came: 0,
            fresh: Set::default(),
            world: World::new(),
            columns: Map::default(),
            buried: Map::default(),
            bared: Set::default(),
            going: Set::default(),
            incoming: VecDeque::new(),
            coming: Set::default(),
            loading: Set::default(),
            known: Set::default(),
            roofs: Map::default(),
            levels: Map::default(),
            meshing: Set::default(),
            meshed: Set::default(),
            unmeshed: Set::default(),
            holds: Vec::new(),
            hold_max: Duration::from_secs_f64(HOLD_MAX),
            dirty: false,
            turns: Turns::default(),
            loaded: false,
            along: 0.0,
        }
    }

    /// Nothing received is waiting for work. (More may still be on its way
    /// from the server.)
    /// Have these be there, as if they'd come.
    #[cfg(test)]
    pub fn have(&mut self, bricks: &[Brick]) {
        for b in bricks {
            self.world.place(&self.ctx.reg, *b).unwrap();
        }
    }

    /// Have water be there, from corner to corner (units, whole studs).
    /// For tests: section `pos` is here, with nothing in it.
    #[cfg(test)]
    pub fn seem_loaded(&mut self, pos: SectionPos) {
        self.known.insert(pos);
    }

    #[cfg(test)]
    pub fn have_water(&mut self, b: WorldBox) {
        use brickstead_common::water::{Fluid, Q};
        let stud = brickstead_common::lattice::UNITS_PER_STUD as i64;
        let (lo, hi) = (b.min.y * Q, b.max.y * Q);
        for x in b.min.x / stud..b.max.x / stud {
            for z in b.min.z / stud..b.max.z / stud {
                let all = [(lo, hi, false, Fluid::Water)];
                self.world.set_fluid(x, z, lo, hi, &all);
            }
        }
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        !self.columns.is_empty()
            && self.incoming.is_empty()
            && self.loading.is_empty()
            && self.meshing.is_empty()
            && self.all_made()
            && !self.dirty
            && self.lod_queue.is_empty()
            && self.lod_meshing.is_empty()
    }

    /// Whether all there was to load has been, once.
    pub fn is_loaded(&self) -> bool {
        self.loaded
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
            ServerMsg::Column {
                x,
                z,
                top,
                layer,
                buried,
            } => self.announced((layer, IVec2::new(x, z)), top, buried),
            ServerMsg::Section { pos, data } => {
                self.unearthed(pos, &data);
                self.coming.insert(pos);
                self.incoming.push_back((pos, data));
            }
            ServerMsg::Far { section, shown } => self.seen_afar(section, shown),
            ServerMsg::ForgetFar { x, z, layer } => self.builds.forget((layer, IVec2::new(x, z))),
            ServerMsg::Beams(news) => self.beams.told(news),
            ServerMsg::Circuits { dead, back, blown } => self.circuits(dead, back, blown),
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
                    self.lamp_changed(lamp);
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
                let looks = Why {
                    looks: true,
                    lamps: false,
                };
                for s in pipes {
                    self.again(s, Some(looks));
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
                self.spawn(id, bricks, centre, cables);
            }
            ServerMsg::ConstructLit {
                id,
                lamps,
                crewed,
                pipes,
                batteries,
                looks,
            } => {
                if let Some(c) = self.constructs.get_mut(&id) {
                    let at = I64Vec3::from_array;
                    c.said = Arc::new(made::Said {
                        shining: lamps.into_iter().map(at).collect(),
                        crewed,
                        lit: pipes.into_iter().map(|(p, l)| (at(p), l)).collect(),
                        levels: batteries.into_iter().map(|(p, l)| (at(p), l)).collect(),
                        looks: looks.into_iter().map(|(p, l)| (at(p), l)).collect(),
                    });
                    self.mesh_construct(id);
                }
            }
            ServerMsg::Moored { id, ropes } => {
                if let Some(c) = self.constructs.get_mut(&id) {
                    c.ropes = ropes.clone();
                    self.out(TerrainEvent::Moored(id, ropes), emit);
                }
            }
            ServerMsg::ConstructsMove(all) => {
                for m in all {
                    let (id, offset, rot) = (m.id, m.offset(), m.rot());
                    if !self.constructs.contains_key(&id) {
                        continue;
                    }
                    self.moved(id, offset, rot);
                    self.out(TerrainEvent::ConstructMove(id, offset, rot), emit)
                }
            }
            ServerMsg::ConstructGone { id, landed } => {
                self.gone(id, landed, emit);
            }
            // (Seen to above.)
            ServerMsg::ForgetColumn { .. }
            | ServerMsg::Welcome { .. }
            | ServerMsg::Players(_)
            | ServerMsg::Names(_)
            | ServerMsg::Kicked(_)
            | ServerMsg::Chat(_)
            | ServerMsg::Day(_)
            | ServerMsg::Rules(_)
            | ServerMsg::Bag(_)
            | ServerMsg::Health(..)
            | ServerMsg::Goals(_)
            | ServerMsg::Goal(..)
            | ServerMsg::Place(_)
            | ServerMsg::Dropped(_)
            | ServerMsg::Weather { .. }
            | ServerMsg::Waves(_)
            | ServerMsg::Shove(_)
            | ServerMsg::Crash(_)
            | ServerMsg::Bolt(_)
            | ServerMsg::Blows(_)
            | ServerMsg::EmptyRifle(_)
            | ServerMsg::Shot { .. }
            | ServerMsg::Packs(_)
            | ServerMsg::Piece { .. }
            | ServerMsg::Fired { .. }
            | ServerMsg::Spent(_)
            | ServerMsg::PackSounds(_)
            | ServerMsg::Sound { .. }
            | ServerMsg::Animals(..)
            | ServerMsg::Bands(_)
            | ServerMsg::Line(_)
            | ServerMsg::Standing(_)
            | ServerMsg::Dedicated(_)
            | ServerMsg::People(_)
            | ServerMsg::Done(_)
            | ServerMsg::Progress(_)
            | ServerMsg::Here { .. }
            | ServerMsg::Riding(_) => {}
            // (The session has each of them heard by itself.)
            ServerMsg::Edits { .. } => {}
        }
    }

    /// Turning parts that turn, and how fast (radians per second about
    /// their world axis).
    pub fn spins(&self) -> &Map<I64Vec3, f32> {
        &self.spins
    }

    /// How the server says the part at `p` looks.
    pub fn look(&self, p: I64Vec3) -> brickstead_common::shape::PartLook {
        self.power.look(p)
    }

    /// The pumps that are pumping.
    pub fn pumps(&self) -> impl Iterator<Item = DVec3> {
        self.power.pumping().map(|p| p.as_dvec3())
    }

    /// The world as it's generated.
    pub fn generated(&self) -> &brickstead_worldgen::WorldGen {
        &self.ctx.wg
    }

    /// The sections the client has.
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

    /// Forget the columns that are `going`.
    fn forget_going(&mut self, emit: &mut impl FnMut(TerrainEvent)) {
        if self.going.is_empty() {
            return;
        }
        let going = std::mem::take(&mut self.going);
        self.look_whole = true;
        self.columns.retain(|col, _| !going.contains(col));
        self.buried.retain(|col, _| !going.contains(col));
        // (What waited for some of it needn't any more.)
        self.dirty = true;
        self.whole.retain(|col| !going.contains(col));
        let here = |p: &SectionPos| going.contains(&column(*p));
        self.incoming.retain(|(p, _)| !here(p));
        self.coming.retain(|p| !here(p));
        self.bared.retain(|p| !here(p));
        // In-flight jobs for it are discarded when they finish.
        self.loading.retain(|p| !here(p));
        self.meshing.retain(|p| !here(p));
        self.unmeshed.retain(|p| !here(p));
        self.remesh.retain(|p| !here(p));
        self.partly.retain(|p, _| !here(p));
        self.extents.retain(|p, _| !here(p));
        self.blinking.forget(|p| here(&p));
        self.glides.forget(|p| here(&p));
        self.cooling.forget(|p| here(&p));
        self.trickles.forget(|p| here(&p));
        self.turns.forget(here);
        self.pending_edits.retain(|p, _| !here(p));
        // (What's held back of it would be left standing there.)
        for h in &mut self.holds {
            h.waiting.retain(|p| !here(p));
            h.stash.retain(|e| !e.section().is_some_and(|p| here(&p)));
        }
        self.roofs.retain(|p, _| !here(p));
        self.levels.retain(|p, _| !here(p));
        self.power.forget(|p| here(&p));
        let mut waste = Vec::new();
        let world = &mut self.world;
        self.known.retain(|p| {
            if here(p) {
                waste.extend(world.remove_section(*p));
            }
            !here(p)
        });
        if !waste.is_empty() {
            self.jobs.free(waste);
        }
        self.meshed.retain(|&p| {
            if here(&p) {
                emit(TerrainEvent::Remove(p, Default::default()));
            }
            !here(&p)
        });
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
        // What's under it was lit as open to the sky, or in the deep as
        // covered.
        let as_was = if layer.is_under() || pos.0.y == GROUND_FROM {
            [u64::MAX; 16]
        } else {
            [0; 16]
        };
        if roof == as_was {
            return;
        }
        // (Most often there's no layer just under it here.)
        let below = layer.below();
        let at = IVec2::new(pos.0.x, pos.0.z);
        let mut around = (-1..=1).flat_map(|z| (-1..=1).map(move |x| at + IVec2::new(x, z)));
        if !around.any(|c| self.columns.contains_key(&(below, c))) {
            return;
        }
        let shaded: Vec<SectionPos> = self
            .meshed
            .iter()
            .chain(&self.meshing)
            .copied()
            .filter(|n| Layer::of(n.0.y) == below)
            .filter(|n| (n.0.x - pos.0.x).abs() <= 1 && (n.0.z - pos.0.z).abs() <= 1)
            .collect();
        for n in shaded {
            self.relight(n);
        }
    }

    /// Collect finished jobs and queue more, nearest the camera first.
    pub fn update(&mut self, cam: DVec3, mut emit: impl FnMut(TerrainEvent)) {
        self.forget_going(&mut emit);
        self.doors_rest();
        for (pos, columns) in self.trickles.stopped(self.clock) {
            self.draw_water(pos, columns);
        }
        for p in self.glides.rested(self.clock) {
            self.relight(p);
        }
        for p in self.cooling.cooled(self.clock) {
            self.relight(p);
        }
        let start = Instant::now();
        while !self.loaded || start.elapsed() < SHOW_BUDGET {
            let Some(done) = self.jobs.poll() else {
                break;
            };
            self.look_whole = true;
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
                    self.turns.arrived();
                    self.laid_bare(pos);
                    self.arrived(pos, roof);
                    for (from_version, op) in self.pending_edits.remove(&pos).unwrap_or_default() {
                        self.apply(pos, from_version, op, &mut emit);
                    }
                }

                Done::Lod(key, mesh) => {
                    if self.builds.remade(key) {
                        self.show_remade(key, mesh, &mut emit);
                        continue;
                    }
                    self.lod_meshing.remove(&key);
                    if self.lod_wanted.contains(&key) && !self.lod_shown.contains(&key) {
                        self.lod_ready.insert(key, mesh);
                        self.lod_came.push(key);
                    }
                }
                Done::Meshed(pos, mesh, turners, extents, levels) => {
                    if self.meshing.contains(&pos) {
                        match levels {
                            Some(l) => self.levels.insert(pos, l),
                            None => self.levels.remove(&pos),
                        };
                        match mesh.is_empty() {
                            false => self.extents.insert(pos, extents),
                            true => self.extents.remove(&pos),
                        };
                    }
                    self.show(pos, mesh, turners, &mut emit);
                }
                Done::Again(pos, mesh, light) => self.shown_again(pos, mesh, light, &mut emit),
                Done::Construct(id, nth, made) => self.construct_made(id, nth, *made, &mut emit),
                Done::Sight(traced) => self.sights.traced(traced),
                Done::Lights(at, all) => self.beams.seeded(at, all),
            }
        }

        self.join_broken();
        self.make_constructs();
        self.release(&mut emit);

        // (No use looking for what's ready while there's no room for it.)
        let room = self.room_to_mesh();
        if self.dirty && room > 0 {
            self.dirty = false;
            self.queue_meshes(cam, room, &mut emit);
        }

        while self.jobs.in_flight() < self.jobs.capacity() {
            let Some((pos, data)) = self.incoming.pop_front() else {
                break;
            };
            self.coming.remove(&pos);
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

        if std::mem::take(&mut self.look_whole) {
            self.update_whole();
        }
        self.update_lod(cam, &mut emit);
        if let Some(at) = self.beams.want(cam) {
            self.jobs.submit(Job::Lights(at));
        }
        if !self.loaded {
            self.loaded = self.is_shown(0);
            self.along = self.along.max(self.so_far());
        }
    }

    /// Hand `room` of the sections that are ready to be meshed to jobs, those
    /// whose turn it is (`turns.rs`), and show those with nothing in them.
    fn queue_meshes(&mut self, cam: DVec3, room: usize, emit: &mut impl FnMut(TerrainEvent)) {
        let cam_section = SectionPos::containing(cam.floor().as_i64vec3()).0;
        // Nothing in it to draw: what reaches in from its neighbours is drawn
        // with them.
        let bare = |t: &Self, p| t.world.section(p).is_none_or(|s| s.is_empty());
        let (empty, mut ready): (Vec<_>, Vec<_>) = (self.unmeshed.iter().copied())
            .filter(|&p| self.ready(p))
            .partition(|&p| bare(self, p));
        self.turns.next_round();
        // Those a change is held back for first, then the nearest.
        let turn = |p: &SectionPos| {
            let held = self.holds.iter().any(|h| h.waiting.contains(p));
            let far = (p.0 - cam_section).as_i64vec3().length_squared();
            (!held, self.turns.rank(*p), far)
        };
        let mut left = Vec::new();
        if ready.len() > room {
            ready.select_nth_unstable_by_key(room, turn);
            left = ready.split_off(room);
            // The rest are looked at again next frame.
            self.dirty = true;
        }
        ready.sort_by_key(turn);
        self.turns.left_waiting(&left);
        for pos in empty {
            self.unmeshed.remove(&pos);
            self.levels.remove(&pos);
            self.wholly(pos);
            self.extents.remove(&pos);
            self.meshing.insert(pos);
            self.look_whole = true;
            self.show(pos, Default::default(), Vec::new(), emit);
        }
        for pos in ready {
            // (Water that moves is drawn anew with it.)
            if let Some(why) = self.partly.remove(&pos)
                && !self.glides.has(pos)
            {
                self.draw_again(pos, why, emit);
                continue;
            }
            let snapshot = self.snapshot(pos);
            self.unmeshed.remove(&pos);
            self.meshing.insert(pos);
            let roofs = Box::new(self.roofs_over(pos));
            let mut glide = self.glides.by(pos, self.clock);
            glide.cooled = self.cooling.by(pos);
            self.jobs.submit(Job::Mesh(pos, snapshot, roofs, glide));
        }
    }

    /// Section `pos` has been meshed: show it.
    fn show(
        &mut self,
        pos: SectionPos,
        mesh: SectionMesh,
        turners: Vec<crate::mesh::Turner>,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        if self.meshing.remove(&pos) {
            self.done_with(pos);
            // Even an outdated mesh beats the one shown.
            let events = [
                if mesh.is_empty() {
                    TerrainEvent::Remove(pos, mesh.sight)
                } else {
                    TerrainEvent::Upload(pos, mesh)
                },
                TerrainEvent::Turners(pos, turners),
            ];
            self.emit_or_hold(pos, events.into(), emit);
        }
    }

    /// Whether every neighbour of a known section is known: bricks reach at
    /// most one section past their owner, so these are all that can touch it.
    /// So must everything above them be, which can shade it.
    fn ready(&self, pos: SectionPos) -> bool {
        let known = |n: SectionPos| {
            // (What isn't here of another layer may never come: it's too far
            // off to matter, or too deep in it. If it does, it has this
            // meshed again: `arrived`. In the deep those on their way are
            // waited for.)
            self.known.contains(&n)
                || self.is_buried(n)
                || Layer::of(n.0.y) != Layer::of(pos.0.y) && !self.is_coming(n)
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
        let layer = Layer::of(pos.0.y);
        std::array::from_fn(|k| {
            let (x, z) = (pos.0.x + k as i32 % 3 - 1, pos.0.z + k as i32 / 3 - 1);
            self.covered(x, z, pos.0.y + 2, layer)
        })
    }
}

fn neighbourhood(pos: SectionPos) -> impl Iterator<Item = SectionPos> {
    (-1..=1).flat_map(move |z| {
        (-1..=1).flat_map(move |y| (-1..=1).map(move |x| SectionPos(pos.0 + IVec3::new(x, y, z))))
    })
}

#[cfg(test)]
mod crossed;
#[cfg(test)]
mod tests;
