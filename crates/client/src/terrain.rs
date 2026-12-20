//! Client-side terrain streaming: generates sections around the camera,
//! meshes them and tells the renderer what to upload or drop.
//!
//! Stand-in until there is a server: the client generates everything
//! itself. Work runs on the main thread under a per-frame time budget;
//! worker threads come later (§12).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use glam::{DVec3, IVec3};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos, UNITS_PER_BRICK};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;
use superbrick_common::worldgen::WorldGen;
use web_time::Instant;

use crate::mesh::{SectionMesh, mesh_section};

/// Full-detail radius, in sections (horizontal).
const RADIUS: i32 = 5;
/// Meshes are dropped this many sections beyond `RADIUS`, generated data
/// one further, so small camera moves don't thrash.
const KEEP_MARGIN: i32 = 1;
/// Spacing of surface height samples when bounding a column, in units.
const SAMPLE_STEP: i64 = 40;
/// Extra depth below the lowest sampled surface that may still show.
const DEPTH_MARGIN: i64 = 4 * UNITS_PER_BRICK as i64;

pub enum TerrainEvent {
    Upload(SectionPos, SectionMesh),
    Remove(SectionPos),
}

pub struct Terrain {
    reg: ShapeRegistry,
    wg: WorldGen,
    world: World,
    /// Sections generated so far, empty ones included (`world` only holds
    /// sections with bricks).
    generated: HashSet<SectionPos>,
    meshed: HashSet<SectionPos>,
    /// Section y range (inclusive) that can show terrain, per column.
    columns: HashMap<(i32, i32), (i32, i32)>,
    /// Sections to show, nearest first, for the camera section `centre`.
    wanted: Vec<SectionPos>,
    centre: Option<SectionPos>,
}

impl Terrain {
    pub fn new(seed: u64) -> Self {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(seed, &reg);
        Self {
            reg,
            wg,
            world: World::new(),
            generated: HashSet::new(),
            meshed: HashSet::new(),
            columns: HashMap::new(),
            wanted: Vec::new(),
            centre: None,
        }
    }

    pub fn surface_height(&self, x: i64, z: i64) -> i64 {
        self.wg.surface_height(x, z)
    }

    /// Whether every wanted section has been meshed.
    pub fn is_idle(&self) -> bool {
        self.wanted.iter().all(|p| self.meshed.contains(p))
    }

    /// Do up to `budget` of streaming work for a camera at `cam`.
    pub fn update(&mut self, cam: DVec3, budget: Duration, mut emit: impl FnMut(TerrainEvent)) {
        let start = Instant::now();
        let centre = SectionPos::containing(cam.floor().as_i64vec3());
        if self.centre != Some(centre) {
            self.centre = Some(centre);
            self.retarget(centre, &mut emit);
        }

        for i in 0..self.wanted.len() {
            if start.elapsed() >= budget {
                break;
            }
            let pos = self.wanted[i];
            if self.meshed.contains(&pos) {
                continue;
            }
            // Bricks reach at most one section past their owner, so the
            // 3³ block around a section holds everything that can touch it.
            for n in neighbourhood(pos) {
                self.generate(n);
            }
            let mesh = mesh_section(&self.reg, &self.world, pos);
            self.meshed.insert(pos);
            if !mesh.is_empty() {
                emit(TerrainEvent::Upload(pos, mesh));
            }
        }
    }

    fn retarget(&mut self, centre: SectionPos, emit: &mut impl FnMut(TerrainEvent)) {
        let c = centre.0;
        let mut wanted = Vec::new();
        for dz in -RADIUS..=RADIUS {
            for dx in -RADIUS..=RADIUS {
                if dx * dx + dz * dz > RADIUS * RADIUS {
                    continue;
                }
                let (x, z) = (c.x + dx, c.z + dz);
                let (lo, hi) = self.column(x, z);
                wanted.extend((lo..=hi).map(|y| SectionPos(IVec3::new(x, y, z))));
            }
        }
        let dist = |p: &SectionPos| (p.0 - c).as_vec3().length_squared() as i64;
        wanted.sort_by_key(dist);
        self.wanted = wanted;

        let within = |p: SectionPos, r: i32| {
            let d = p.0 - c;
            d.x * d.x + d.z * d.z <= r * r
        };
        let keep_mesh = RADIUS + KEEP_MARGIN;
        self.meshed.retain(|&p| {
            let keep = within(p, keep_mesh);
            if !keep {
                emit(TerrainEvent::Remove(p));
            }
            keep
        });
        let keep_data = keep_mesh + 1;
        let world = &mut self.world;
        self.generated.retain(|&p| {
            let keep = within(p, keep_data);
            if !keep {
                world.remove_section(p);
            }
            keep
        });
        self.columns
            .retain(|&(x, z), _| within(SectionPos(IVec3::new(x, 0, z)), keep_data));
    }

    /// Section y range that can show terrain in column (x, z), from surface
    /// heights sampled over the column and the margin bricks can reach.
    fn column(&mut self, x: i32, z: i32) -> (i32, i32) {
        if let Some(&r) = self.columns.get(&(x, z)) {
            return r;
        }
        let s = SECTION_SIZE as i64;
        let origin = SectionPos(IVec3::new(x, 0, z)).origin();
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        let steps = s / SAMPLE_STEP;
        for j in -1..=steps + 1 {
            for i in -1..=steps + 1 {
                let h = self
                    .wg
                    .surface_height(origin.x + i * SAMPLE_STEP, origin.z + j * SAMPLE_STEP);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        let r = (
            (lo - DEPTH_MARGIN).div_euclid(s) as i32,
            (hi + UNITS_PER_BRICK as i64).div_euclid(s) as i32,
        );
        self.columns.insert((x, z), r);
        r
    }

    fn generate(&mut self, pos: SectionPos) {
        if !self.generated.insert(pos) {
            return;
        }
        let section = self.wg.generate(&self.reg, pos);
        if !section.is_empty() {
            self.world.insert_section(pos, section);
        }
    }
}

fn neighbourhood(pos: SectionPos) -> impl Iterator<Item = SectionPos> {
    (-1..=1).flat_map(move |z| {
        (-1..=1).flat_map(move |y| (-1..=1).map(move |x| SectionPos(pos.0 + IVec3::new(x, y, z))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Meshing cost and output size on real worldgen terrain. Run with
    /// `cargo test --release -p superbrick-client -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mesh_stats() {
        let mut t = Terrain::new(1);
        let (lo, hi) = t.column(0, 0);
        for y in lo..=hi {
            let pos = SectionPos(IVec3::new(0, y, 0));
            for n in neighbourhood(pos) {
                t.generate(n);
            }
            let bricks = t.world.section(pos).map_or(0, |s| s.len());
            let start = Instant::now();
            let mesh = mesh_section(&t.reg, &t.world, pos);
            println!(
                "section y={y}: {bricks} bricks -> {} quads, {} studs in {:?}",
                mesh.quads.len(),
                mesh.studs.len(),
                start.elapsed()
            );
        }
    }
}
