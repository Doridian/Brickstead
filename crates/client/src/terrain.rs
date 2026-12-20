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

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use glam::{DVec3, I64Vec3, IVec2, IVec3};
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox};
use superbrick_common::orientation::Dir;
use superbrick_common::protocol::{ClientMsg, EditOp, SectionData, ServerMsg};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::{Brick, World};
use superbrick_common::worldgen::GEN_VERSION;

use crate::jobs::{self, Context, Done, Job, Jobs};
use crate::mesh::SectionMesh;

pub enum TerrainEvent {
    Upload(SectionPos, SectionMesh),
    Remove(SectionPos),
}

pub struct Terrain {
    jobs: Jobs,
    world: World,
    /// Top section of each column the server has announced.
    columns: HashMap<IVec2, i32>,
    /// Sections received but not yet handed to a job.
    incoming: VecDeque<(SectionPos, SectionData)>,
    /// Generate or decode jobs in flight.
    loading: HashSet<SectionPos>,
    /// Sections whose bricks are in `world` (or which are empty).
    known: HashSet<SectionPos>,
    meshing: HashSet<SectionPos>,
    meshed: HashSet<SectionPos>,
    /// Known sections not meshed yet, and whether one may have become
    /// ready since the last check.
    unmeshed: HashSet<SectionPos>,
    dirty: bool,
    /// Sections edited while a mesh job for them was running.
    remesh: HashSet<SectionPos>,
    /// Edits for sections still loading, in order.
    pending_edits: HashMap<SectionPos, Vec<(u64, EditOp)>>,
    /// Messages for the server.
    outbox: Vec<ClientMsg>,
    ctx: Arc<Context>,
}

fn column(pos: SectionPos) -> IVec2 {
    IVec2::new(pos.0.x, pos.0.z)
}

impl Terrain {
    pub fn new(seed: u64) -> Self {
        Self::with_context(jobs::context(seed))
    }

    fn with_context(ctx: Arc<Context>) -> Self {
        Self {
            jobs: Jobs::new(ctx.clone()),
            ctx,
            remesh: HashSet::new(),
            pending_edits: HashMap::new(),
            outbox: Vec::new(),
            world: World::new(),
            columns: HashMap::new(),
            incoming: VecDeque::new(),
            loading: HashSet::new(),
            known: HashSet::new(),
            meshing: HashSet::new(),
            meshed: HashSet::new(),
            unmeshed: HashSet::new(),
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
    }

    pub fn handle(&mut self, msg: ServerMsg, emit: &mut impl FnMut(TerrainEvent)) {
        match msg {
            ServerMsg::Column { x, z, top } => {
                self.columns.insert(IVec2::new(x, z), top);
                self.dirty = true;
            }
            ServerMsg::Section { pos, data } => self.incoming.push_back((pos, data)),
            ServerMsg::ForgetColumn { x, z } => self.forget(IVec2::new(x, z), emit),
            ServerMsg::Edit {
                section,
                from_version,
                op,
            } => self.edit(section, from_version, op, emit),
            ServerMsg::Welcome { .. } | ServerMsg::Players(_) => {}
        }
    }

    pub fn registry(&self) -> &ShapeRegistry {
        &self.ctx.reg
    }

    /// Messages to send to the server.
    pub fn take_outbox(&mut self) -> Vec<ClientMsg> {
        std::mem::take(&mut self.outbox)
    }

    /// The first brick along a ray, with the face hit and the distance.
    pub fn raycast(&self, origin: DVec3, dir: DVec3, max: f64) -> Option<(Brick, Dir, f64)> {
        let hit = self.world.raycast(&self.ctx.reg, origin, dir, max)?;
        Some((self.world.get(hit.brick)?, hit.face, hit.t))
    }

    /// Whether a brick would fit without overlapping what we know of.
    pub fn fits(&self, brick: &Brick) -> bool {
        matches!(self.world.find_overlap(&self.ctx.reg, brick), Ok(None))
    }

    fn edit(
        &mut self,
        section: SectionPos,
        from_version: u64,
        op: EditOp,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let col = column(section);
        let Some(&top) = self.columns.get(&col) else {
            return; // a column we don't have
        };
        if section.0.y > top {
            // Building upwards: everything up to here was empty.
            for y in top + 1..=section.0.y {
                self.known.insert(SectionPos(IVec3::new(col.x, y, col.y)));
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
        op: EditOp,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let reg = &self.ctx.reg;
        let version = self.world.section(section).map_or(0, |s| s.version());
        let changed = (version == from_version)
            .then(|| match op {
                EditOp::Place(w) => {
                    let brick = w.brick(reg)?;
                    self.world.place(reg, brick).ok()?;
                    Some(brick)
                }
                EditOp::Remove(w) => {
                    let key = w.key(reg)?;
                    let r = self.world.find(reg, key)?;
                    self.world.remove(reg, r)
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
        let shape = reg.get(brick.kind.shape).expect("checked when applied");
        let size = shape.placed_bounds(brick.orient).max.as_i64vec3();
        self.remesh_around(WorldBox {
            min: brick.pos,
            max: brick.pos + size,
        });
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

    fn resync(&mut self, col: IVec2, emit: &mut impl FnMut(TerrainEvent)) {
        self.forget(col, emit);
        self.outbox.push(ClientMsg::Resend { x: col.x, z: col.y });
    }

    fn forget(&mut self, col: IVec2, emit: &mut impl FnMut(TerrainEvent)) {
        self.columns.remove(&col);
        let here = |p: &SectionPos| column(*p) == col;
        self.incoming.retain(|(p, _)| !here(p));
        // In-flight jobs for it are discarded when they finish.
        self.loading.retain(|p| !here(p));
        self.meshing.retain(|p| !here(p));
        self.unmeshed.retain(|p| !here(p));
        self.remesh.retain(|p| !here(p));
        self.pending_edits.retain(|p, _| !here(p));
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

    /// Collect finished jobs and queue more, nearest the camera first.
    /// Inline job runners (the browser, for now) spend up to `budget`.
    pub fn update(&mut self, cam: DVec3, budget: Duration, mut emit: impl FnMut(TerrainEvent)) {
        for done in self.jobs.poll(budget) {
            match done {
                Done::Generated(pos, section) => {
                    if !self.loading.remove(&pos) {
                        continue; // forgotten meanwhile
                    }
                    self.known.insert(pos);
                    if !section.is_empty() {
                        self.world.insert_section(pos, *section);
                    }
                    self.unmeshed.insert(pos);
                    self.dirty = true;
                    for (from_version, op) in self.pending_edits.remove(&pos).unwrap_or_default() {
                        self.apply(pos, from_version, op, &mut emit);
                    }
                }
                Done::Meshed(pos, mesh) => {
                    if self.meshing.remove(&pos) {
                        if self.remesh.remove(&pos) {
                            self.unmeshed.insert(pos);
                            self.dirty = true;
                        } else {
                            self.meshed.insert(pos);
                        }
                        // Even an outdated mesh beats the one shown.
                        if mesh.is_empty() {
                            emit(TerrainEvent::Remove(pos));
                        } else {
                            emit(TerrainEvent::Upload(pos, mesh));
                        }
                    }
                }
            }
        }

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
            ready.sort_by_key(|p| (p.0 - cam_section).length_squared());
            for pos in ready {
                if self.jobs.in_flight() >= cap {
                    // Check again next frame.
                    self.dirty = true;
                    break;
                }
                let mut snapshot = World::new();
                for n in neighbourhood(pos) {
                    if let Some(s) = self.world.section_arc(n) {
                        snapshot.insert_section(n, s.clone());
                    }
                }
                self.unmeshed.remove(&pos);
                self.meshing.insert(pos);
                self.jobs.submit(Job::Mesh(pos, snapshot));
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
    }

    /// Whether every neighbour of a known section is known: bricks reach at
    /// most one section past their owner, so these are all that can touch it.
    fn ready(&self, pos: SectionPos) -> bool {
        neighbourhood(pos).all(|n| {
            self.known.contains(&n) || self.columns.get(&column(n)).is_some_and(|&top| n.0.y > top)
        })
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
    use crate::mesh::mesh_section;

    /// Meshing cost and output size on real worldgen terrain. Run with
    /// `cargo test --release -p superbrick-client -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mesh_stats() {
        let ctx = jobs::context(1);
        let (lo, hi) = ctx.wg.column_bounds(0, 0);
        let mut world = World::new();
        for y in lo..=hi {
            for n in neighbourhood(SectionPos(IVec3::new(0, y, 0))) {
                if world.section(n).is_none() {
                    world.insert_section(n, ctx.wg.generate(&ctx.reg, n));
                }
            }
        }
        for y in lo..=hi {
            let pos = SectionPos(IVec3::new(0, y, 0));
            let bricks = world.section(pos).map_or(0, |s| s.len());
            let start = Instant::now();
            let mesh = mesh_section(&ctx.reg, &world, pos);
            println!(
                "section y={y}: {bricks} bricks -> {} quads, {} studs in {:?}",
                mesh.quads.len(),
                mesh.studs.len(),
                start.elapsed()
            );
        }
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
        })
        .unwrap();
        end.send(ClientMsg::Position(cam)).unwrap();

        let shown = std::cell::RefCell::new(HashSet::new());
        let mut on_event = |e| match e {
            TerrainEvent::Upload(p, _) => assert!(shown.borrow_mut().insert(p)),
            // Empty meshes were never uploaded but are removed too.
            TerrainEvent::Remove(p) => {
                shown.borrow_mut().remove(&p);
            }
        };
        let start = Instant::now();
        let mut idle_ticks = 0;
        while idle_ticks < 5 {
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on_event);
            }
            t.update(cam, Duration::from_millis(50), &mut on_event);
            idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
            assert!(start.elapsed() < Duration::from_secs(120), "stuck");
            std::thread::sleep(Duration::from_millis(2));
        }
        // Every column whose whole neighbourhood was streamed is meshed.
        let r = superbrick_server::STREAM_RADIUS;
        let streamed = |x: i32, z: i32| x * x + z * z <= r * r;
        let shown_cols: HashSet<_> = shown.borrow().iter().map(|&p| column(p)).collect();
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
    /// or duplicate meshes, and settles on exactly the right set.
    #[test]
    fn flying_keeps_meshes_consistent() {
        let mut server = Server::new(1, None);
        let end = server.connect();
        let mut t = Terrain::new(1);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
        })
        .unwrap();

        let shown = std::cell::RefCell::new(HashSet::new());
        let mut on_event = |e| match e {
            TerrainEvent::Upload(p, _) => assert!(shown.borrow_mut().insert(p), "duplicate {p:?}"),
            TerrainEvent::Remove(p) => {
                shown.borrow_mut().remove(&p);
            }
        };
        let mut step = |t: &mut Terrain, cam: DVec3| {
            end.send(ClientMsg::Position(cam)).unwrap();
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on_event);
            }
            t.update(cam, Duration::from_millis(5), &mut on_event);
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
            assert!(start.elapsed() < Duration::from_secs(120), "stuck");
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
        let shown_cols: HashSet<_> = shown.borrow().iter().map(|&p| column(p)).collect();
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
        assert!(t.known.iter().all(|&p| kept(column(p))));
        assert!(t.columns.keys().all(|&col| kept(col)));
    }

    /// Edits from the server land in the client's world and the sections
    /// they touch are meshed again, including above the generated surface.
    #[test]
    fn edits_apply_and_remesh() {
        use superbrick_common::protocol::{EditOp, WireBrick};
        use superbrick_common::shape::{BrickKind, Colour};

        let mut server = Server::new(1, None);
        let end = server.connect();
        let mut t = Terrain::new(1);
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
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
                t.update(cam, Duration::from_millis(50), &mut on_event);
                for msg in t.take_outbox() {
                    end.send(msg).unwrap();
                }
                idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
                assert!(start.elapsed() < Duration::from_secs(120), "stuck");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        settle(&mut t);

        let reg = ShapeRegistry::builtin();
        let ground = jobs::context(1).wg.surface_height(0, 0);
        let brick = |y: i64| {
            WireBrick::new(&Brick {
                kind: BrickKind {
                    shape: reg.by_name("brick_2x2").unwrap(),
                    colour: Colour(2),
                },
                pos: I64Vec3::new(0, y, 0),
                orient: superbrick_common::orientation::Orientation::IDENTITY,
                flags: Default::default(),
            })
        };
        // One just above the ground, one two sections up in the sky.
        let low = brick(ground + 30);
        let high = brick(ground + 2 * SECTION_SIZE as i64);
        for b in [low, high] {
            end.send(ClientMsg::Edit(EditOp::Place(b))).unwrap();
        }
        uploads.borrow_mut().clear();
        settle(&mut t);

        // Both are in the client's world and visible to a raycast.
        let down = DVec3::NEG_Y;
        let hit = |t: &Terrain, y: i64| {
            t.raycast(DVec3::new(10.0, y as f64, 10.0), down, 100.0)
                .map(|(b, face, _)| (WireBrick::new(&b), face))
        };
        assert_eq!(hit(&t, ground + 80), Some((low, Dir::PosY)));
        assert_eq!(hit(&t, ground + 2 * 640 + 50), Some((high, Dir::PosY)));
        let high_section = SectionPos::containing(I64Vec3::from_array(high.pos));
        assert!(uploads.borrow().contains(&high_section));
        assert!(
            uploads
                .borrow()
                .contains(&SectionPos::containing(I64Vec3::from_array(low.pos)))
        );

        // Removing the high one takes it away again.
        end.send(ClientMsg::Edit(EditOp::Remove(high))).unwrap();
        settle(&mut t);
        assert_eq!(hit(&t, ground + 2 * 640 + 50), None);
        assert!(t.known.contains(&high_section));
    }
}
