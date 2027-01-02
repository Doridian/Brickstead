//! What there is of the world to draw, as the game last had it: sections, far
//! terrain, constructs and turning parts, figures, the placement preview and
//! its gizmo, and bits of broken bricks.

use std::sync::Arc;

use brickstead_common::cable::Mooring;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::quick::{Map, Set};
use glam::{DQuat, DVec3, I64Vec3};

use super::Renderer;
use super::constructs::{Loose, RopeKey};
use super::meshes::GpuSection;
use crate::avatar::joint_of;
use crate::lit::Lights;
use crate::lod::{LodKey, LodMesh};
use crate::mesh::{By, SectionMesh};
use crate::sight;

/// Part of a figure as it's drawn: which mesh (`set_figure_parts`), where
/// the corner of that is (for its joint, `avatar::joint_of`), how big it is,
/// and how it's turned.
pub type Placed = (usize, DVec3, f32, DQuat);

/// Seconds a door takes to open or shut.
const DOOR_SWING: f64 = 0.4;
/// Seconds the ghost takes to turn when R or V turns it.
pub(super) const GHOST_TURN: f64 = 0.12;

/// A node of far terrain.
pub(super) struct Far {
    pub(super) origin: DVec3,
    /// Its cells' size.
    pub(super) scale: f32,
    pub(super) mesh: GpuSection,
    /// The mesh's size in units.
    pub(super) extent: DVec3,
}

/// A turning part (§5.5) standing in the world: its brick's position, the
/// pivot and axis it turns about, what it turns by, and its mesh
/// (relative to its section's origin).
pub(super) type Turner = (I64Vec3, DVec3, DVec3, By, GpuSection);

#[derive(Default)]
pub(super) struct World {
    pub(super) sections: Map<SectionPos, GpuSection>,
    /// Which of them others are before.
    pub(super) hiding: crate::hidden::Hiding,
    pub(super) lods: Map<LodKey, Far>,
    /// The layers drawn in full detail (`Terrain::detail`).
    pub(super) detail: crate::terrain::Detail,
    pub(super) whole: Set<brickstead_common::layer::Slab>,
    /// Falling constructs and vehicles.
    pub(super) constructs: Map<u32, Loose>,
    /// What the water's been told of the dry room in them.
    pub(super) hulls: crate::hulls::Near,
    /// The ropes they're tied up with, those near by as they hang this
    /// frame (relative to a point by the camera), and what's wound round
    /// the studs at their ends.
    pub(super) moorings: Map<u32, Vec<Mooring>>,
    pub(super) hanging: Option<(DVec3, GpuSection)>,
    pub(super) coil: Option<GpuSection>,
    /// What's in the way of each, by where it's tied up (`set_posts`).
    pub(super) posts: Map<RopeKey, Vec<WorldBox>>,
    /// Turning parts by section, and how far round each is turned, by brick
    /// position.
    pub(super) turners: Map<SectionPos, Vec<Turner>>,
    pub(super) turned: Map<I64Vec3, f64>,
    /// The doors that swing, by their hinge, and how far open each is (0
    /// to 1).
    pub(super) doors: Map<I64Vec3, f64>,
    /// The beams in the air, this frame (`beams.rs`).
    pub(super) beams: Vec<crate::terrain::Thrown>,
    /// Players' and animals' figures: the meshes of their parts, and which
    /// to draw where, sorted by mesh.
    pub(super) figure_parts: Vec<GpuSection>,
    pub(super) figures: Vec<Placed>,
    /// And which light each is in.
    pub(super) figures_lit: Vec<f32>,
    /// Parts of them that only cast shadows: what one can't see of oneself.
    pub(super) shades: Vec<Placed>,
    /// The lights that move about: in hands and on vehicles.
    pub(super) hand_lights: [sight::Shown; sight::MOST],
    /// Who's walking through the grass: feet, and how hard they push.
    pub(super) walkers: Vec<(DVec3, f32)>,
    /// Bits of broken bricks, at a place of their own.
    pub(super) particles: Vec<(DVec3, GpuSection, f32)>,
    pub(super) cracks: Vec<(DVec3, GpuSection, f32)>,
    /// Placement preview, drawn translucent over everything else.
    pub(super) ghost: Option<(SectionPos, GpuSection)>,
    /// The ghost just turned (R or V): the point it turns about, the turn
    /// it's drawn back by to begin with, and seconds since.
    pub(super) ghost_turn: Option<(DVec3, DQuat, f64)>,
    /// Whether the ghost's piece fits where it is.
    pub(super) ghost_fits: bool,
    /// The rotation gizmo round the placement preview: drawn like a
    /// construct, but casting no shadow.
    pub(super) gizmo: Option<(SectionPos, GpuSection)>,
}

impl World {
    /// How the ghost is turned now, back from where it's going.
    pub(super) fn ghost_rot(&self) -> Option<DQuat> {
        let (_, from, t) = self.ghost_turn?;
        let k = (t / GHOST_TURN).min(1.0);
        let k = k * k * (3.0 - 2.0 * k);
        Some(from.slerp(DQuat::IDENTITY, k))
    }

    /// Where what's in section `pos` and turns with the ghost is drawn.
    pub(super) fn by_ghost(&self, pos: SectionPos) -> (DVec3, DQuat) {
        let origin = pos.origin().as_dvec3();
        match (self.ghost_turn, self.ghost_rot()) {
            (Some((pivot, ..)), Some(r)) => (pivot + r * (origin - pivot), r),
            _ => (origin, DQuat::IDENTITY),
        }
    }

    /// Forget all of it, but for what's the same in any world.
    pub(super) fn clear(&mut self) {
        self.sections.clear();
        self.hiding.clear();
        self.lods.clear();
        self.turners.clear();
        self.turned.clear();
        self.doors.clear();
        self.beams.clear();
        self.constructs.clear();
        self.moorings.clear();
        self.posts.clear();
        self.ghost = None;
        self.gizmo = None;
        self.figures.clear();
        self.shades.clear();
        self.walkers.clear();
        self.particles.clear();
        self.cracks.clear();
    }
}

impl Renderer {
    pub fn upload_section(&mut self, pos: SectionPos, mesh: &SectionMesh) {
        self.shadow.far.touch();
        let section = self.meshes.take(mesh);
        self.world.hiding.show(pos, mesh.sight);
        self.world.sections.insert(pos, section);
    }

    /// The section at `pos` looks different, and is lit as it was.
    pub fn recolour_section(&mut self, pos: SectionPos, mesh: &SectionMesh) {
        if let Some(old) = self.world.sections.get_mut(&pos) {
            *old = self.meshes.recoloured(old, mesh);
        }
    }

    /// The section at `pos`, and its turning parts, are lit differently.
    pub fn relight_section(&mut self, pos: SectionPos, lights: &Arc<Lights>) {
        if let Some(section) = self.world.sections.get_mut(&pos) {
            self.meshes.relight(section, lights, &lights.mesh);
        }
        let turners = self.world.turners.get_mut(&pos).into_iter().flatten();
        for ((.., part), light) in turners.zip(&lights.turners) {
            self.meshes.relight(part, lights, light);
        }
    }

    /// Which sections needn't be drawn, seen from somewhere in `eye`
    /// (`Hiding::look`).
    pub fn hide(&mut self, eye: Option<SectionPos>, solid: impl Fn(SectionPos) -> bool) {
        let World {
            hiding, sections, ..
        } = &mut self.world;
        hiding.look(eye, sections.keys(), solid);
    }

    pub fn remove_section(&mut self, pos: SectionPos, sight: crate::hidden::Sight) {
        self.shadow.far.touch();
        self.world.hiding.show(pos, sight);
        self.world.sections.remove(&pos);
        self.world.turners.remove(&pos);
    }

    /// Whether the ghost's piece fits where it is: drawn green if so,
    /// red if not.
    pub fn set_ghost_fits(&mut self, fits: bool) {
        self.world.ghost_fits = fits;
    }

    /// Show a translucent placement preview, or none.
    pub fn set_ghost(&mut self, ghost: Option<(SectionPos, &SectionMesh)>) {
        self.world.ghost = ghost.map(|(pos, mesh)| (pos, self.meshes.take(mesh)));
        if self.world.ghost.is_none() {
            self.world.ghost_turn = None;
        }
    }

    /// The ghost was just turned by `turn` about `pivot`: draw it turning
    /// there from where it was.
    pub fn turn_ghost(&mut self, pivot: DVec3, turn: DQuat) {
        // From wherever it's drawn now, if it was still turning.
        let now = self.world.ghost_rot().unwrap_or(DQuat::IDENTITY);
        self.world.ghost_turn = Some((pivot, (turn.inverse() * now).normalize(), 0.0));
    }

    /// Show the rotation gizmo, or none.
    pub fn set_gizmo(&mut self, gizmo: Option<(SectionPos, &SectionMesh)>) {
        self.world.gizmo = gizmo.map(|(pos, mesh)| (pos, self.meshes.take(mesh)));
    }

    /// Section `pos`'s turning parts, drawn on their own.
    pub fn set_turners(&mut self, pos: SectionPos, turners: Vec<crate::mesh::Turner>) {
        let gpu: Vec<_> = turners
            .into_iter()
            .filter(|t| !t.mesh.is_empty())
            .map(|t| {
                (
                    t.at,
                    t.pivot,
                    t.axis,
                    t.by,
                    self.meshes.take_moving(&t.mesh),
                )
            })
            .collect();
        let world = &mut self.world;
        let doors = &mut world.doors;
        for t in &gpu {
            if let By::Hand { open } = t.3 {
                // (From how it was before.)
                doors.entry(t.0).or_insert(if open { 0.0 } else { 1.0 });
            }
        }
        let old = if gpu.is_empty() {
            world.turners.remove(&pos)
        } else {
            world.turners.insert(pos, gpu)
        };
        let now = world.turners.get(&pos);
        for (at, ..) in old.iter().flatten() {
            if !now.is_some_and(|all| all.iter().any(|t| t.0 == *at)) {
                doors.remove(at);
                world.turned.remove(at);
            }
        }
    }

    /// Turn the turning parts on by `dt` seconds at `spins` (radians per
    /// second, by brick position), and lamps' hoods to where they are at
    /// `secs` on the weather's clock.
    pub fn turn(&mut self, dt: f64, secs: f64, spins: &Map<I64Vec3, f32>) {
        for (&p, &w) in spins {
            let a = self.world.turned.entry(p).or_default();
            *a = (*a + w as f64 * dt).rem_euclid(std::f64::consts::TAU);
        }
        for &(at, pivot, axis, by, _) in self.world.turners.values().flatten() {
            let angle = match by {
                By::Power => continue,
                By::Clock => {
                    let speed = spins.get(&at).copied().unwrap_or(0.0);
                    let about = axis.abs().max_position() as u8;
                    brickstead_common::beam::turned(pivot, about, speed, secs)
                }
                By::Hand { open } => {
                    let to = if open { 1.0 } else { 0.0 };
                    let now = self.world.doors.entry(at).or_insert(to);
                    let step = dt / DOOR_SWING;
                    *now += (to - *now).clamp(-step, step);
                    let eased = *now * *now * (3.0 - 2.0 * *now);
                    (to - eased) * std::f64::consts::FRAC_PI_2
                }
            };
            self.world.turned.insert(at, angle);
        }
        // Those stopped stay where they stopped, while they're near.
        if self.world.turned.len() > spins.len() + 4096 {
            self.world.turned.retain(|p, _| spins.contains_key(p));
        }
    }

    /// The columns whose bricks are all here: far terrain stands in for the
    /// others.
    pub fn set_whole(&mut self, whole: &Set<brickstead_common::layer::Slab>) {
        self.world.whole.clone_from(whole);
    }

    /// The layers drawn in full detail round the camera.
    pub fn set_detail(&mut self, detail: &[brickstead_common::layer::Layer]) {
        if self.world.detail != detail {
            self.world.detail = detail.to_vec();
        }
    }

    /// The meshes figures are put together from (`avatar::parts`).
    pub fn set_figure_parts(&mut self, parts: &[SectionMesh]) {
        self.world.figure_parts = parts.iter().map(|m| self.meshes.take(m)).collect();
    }

    /// Another mesh for part `i` of them.
    pub fn set_figure_part(&mut self, i: usize, part: &SectionMesh) {
        if let Some(at) = self.world.figure_parts.get_mut(i) {
            *at = self.meshes.take(part);
        }
    }

    /// The parts to draw this frame: which, where, and turned how; and which
    /// light each part's joint is in (`LitAir::packed`). Of `shades` only the
    /// shadows are drawn.
    pub fn set_figures(
        &mut self,
        parts: impl IntoIterator<Item = Placed>,
        shades: impl IntoIterator<Item = Placed>,
        lit: impl Fn(DVec3) -> f32,
    ) {
        let world = &mut self.world;
        world.figures.clear();
        world.figures.extend(parts);
        world.figures.sort_by_key(|f| f.0);
        world.figures_lit.clear();
        world
            .figures_lit
            .extend(world.figures.iter().map(|f| lit(joint_of(f))));
        world.shades.clear();
        world.shades.extend(shades);
        world.shades.sort_by_key(|f| f.0);
    }

    /// The lights in people's hands and on vehicles this frame, and what's new
    /// of what they see.
    pub fn set_hand_lights(&mut self, (lights, maps): sight::Drawn) {
        for (place, map) in &maps {
            let beam = lights[*place].is_some_and(|(l, _)| l.beam());
            (self.shared).set_sight(&self.queue, *place, &sight::gaps(map, beam));
        }
        self.world.hand_lights = lights;
    }

    /// Whose feet push plants aside this frame, and how hard (0 to 1). Those
    /// past the nearest `MAX_WALKERS` don't.
    pub fn set_walkers(&mut self, walkers: Vec<(DVec3, f32)>) {
        self.world.walkers = walkers;
    }

    pub fn upload_lod(&mut self, key: LodKey, lod: &LodMesh) {
        self.shadow.far.touch();
        self.far_lights.upload(&self.device, key, &lod.lights);
        let mut gpu = self.meshes.take(&lod.mesh);
        gpu.roofed = key.layer == brickstead_common::layer::Layer::Hell;
        // Its water (last, see `lod.rs`) is among the opaque quads, and
        // counted by itself to be drawn again.
        gpu.clear_quads = lod.water_quads();
        // Generous: each quad's corner plus its larger side, in every axis.
        let cells = lod.mesh.quads.iter().fold(0u32, |m, q| {
            let corner = (q.pos & 1023)
                .max(q.pos >> 10 & 1023)
                .max(q.pos >> 20 & 1023);
            m.max(corner + (q.size & 1023).max(q.size >> 10 & 1023))
        });
        let extent = DVec3::new(
            key.span() as f64 * SECTION_SIZE as f64,
            cells as f64 * lod.scale as f64,
            key.span() as f64 * SECTION_SIZE as f64,
        );
        self.world.lods.insert(
            key,
            Far {
                origin: lod.origin,
                scale: lod.scale,
                mesh: gpu,
                extent,
            },
        );
    }

    /// Draw bits of broken bricks and such, each mesh at its origin and with
    /// its units per mesh unit, in the light `lit`.
    pub fn set_particles(&mut self, particles: &[((DVec3, SectionMesh), f32)], lit: f32) {
        let taken = particles.iter().map(|((origin, mesh), scale)| {
            let mut bits = self.meshes.take(mesh);
            bits.light = lit;
            (*origin, bits, *scale)
        });
        self.world.particles = taken.collect();
    }

    /// The same for cracks in bricks, if they're others than before.
    pub fn set_cracks(&mut self, cracks: Option<[(DVec3, SectionMesh); 2]>, lit: f32) {
        if let Some(cracks) = cracks {
            let there = cracks.iter().filter(|c| !c.1.quads.is_empty());
            let taken = there.map(|(origin, mesh)| (*origin, self.meshes.take(mesh), 1.0));
            self.world.cracks = taken.collect();
        }
        self.world.cracks.iter_mut().for_each(|c| c.1.light = lit);
    }

    /// Which light each construct is in, by where it is (`LitAir::packed`).
    pub fn light_constructs(&mut self, lit: impl Fn(DVec3) -> f32) {
        for c in self.world.constructs.values_mut() {
            let light = lit(c.glide.middle());
            let parts = c.parts.iter_mut().map(|p| &mut p.mesh);
            for mesh in c.sections.iter_mut().map(|(_, m)| m).chain(parts) {
                mesh.light = light;
            }
        }
    }

    pub fn remove_lod(&mut self, key: LodKey) {
        self.world.lods.remove(&key);
        self.far_lights.remove(key);
    }

    /// Sections, quads and studs currently on the GPU.
    pub fn stats(&self) -> (usize, u64, u64) {
        let quads = self
            .world
            .sections
            .values()
            .chain(self.world.lods.values().map(|far| &far.mesh))
            .map(|s| s.quads as u64)
            .sum();
        let studs = self.world.sections.values().map(|s| s.studs as u64).sum();
        (self.world.sections.len(), quads, studs)
    }
}
