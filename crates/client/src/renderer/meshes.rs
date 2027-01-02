//! Meshes on the GPU: the faces, studs, other shapes and cables of a section
//! (or of a figure's part, a node of far terrain and so on) with the light
//! they're seen in, and how each kind of them is drawn.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::{Arc, Weak};

use brickstead_worldgen::realms;
use glam::Vec3;
use wgpu::util::DeviceExt;

use super::pipelines::Bricks;
use super::pool::{Lists, Lit, Pool};
use crate::cables::CableVertex;
use crate::lit::{Light, Lights};
use crate::mesh::{FACE_ORDER, Faces, FreeQuad, Quad, SectionMesh, Stud};
use crate::times::ASKED;

/// How many sides a stud has: twice as many nearer than `STUDS_CLOSE`, and
/// fewer further than `STUDS_FAR` (units), where that's a fraction of a pixel.
pub(super) const STUD_SIDES: u32 = 12;
pub(super) const CLOSE_SIDES: u32 = 24;
pub(super) const FAR_SIDES: u32 = 8;
pub(super) const STUDS_CLOSE: f32 = 500.0;
pub(super) const STUDS_FAR: f32 = 1000.0;
/// Stud indices take the low bits of `instance_index`; the draw slot the rest.
const STUD_INDEX_BITS: u32 = 20;
/// And a stud's corners the low bits of `vertex_index`; where its section's
/// studs start the rest.
const CORNER_BITS: u32 = 7;
const _: () = assert!(3 * CLOSE_SIDES <= 1 << CORNER_BITS);

/// Which corners make up a stud with `sides` sides, numbered as in
/// `studs.wgsl`: three rings of them (the wall's foot and rim, and the cap's
/// edge). The wall's far half isn't drawn: just over half its sides can face
/// the camera.
fn stud_corners(sides: u32) -> impl Iterator<Item = u32> {
    let wall = (0..sides / 2 + 1).flat_map(|k| {
        let [foot, rim] = [3 * k, 3 * k + 1];
        let next = 3;
        [foot, foot + next, rim + next, foot, rim + next, rim]
    });
    let cap = (1..sides - 1).flat_map(|k| [0, k, k + 1].map(|k| 3 * k + 2));
    wall.chain(cap)
}

/// How many of them that is.
const fn stud_length(sides: u32) -> u32 {
    (sides / 2 + 1) * 6 + (sides - 2) * 3
}

/// Which corners the triangles drawn have, for the vertex shaders to work
/// out each just once: a stud's, a close one's, a far one's, and those of ever so many
/// faces with four corners each.
pub(super) struct Corners {
    buffer: wgpu::Buffer,
    /// How many faces it has them of.
    faces: u32,
}

pub(super) const STUD: Range<u32> = 0..stud_length(STUD_SIDES);
pub(super) const CLOSE_STUD: Range<u32> = STUD.end..STUD.end + stud_length(CLOSE_SIDES);
pub(super) const FAR_STUD: Range<u32> = CLOSE_STUD.end..CLOSE_STUD.end + stud_length(FAR_SIDES);

impl Corners {
    fn new(device: &wgpu::Device, faces: u32) -> Self {
        let all: Vec<u32> = stud_corners(STUD_SIDES)
            .chain(stud_corners(CLOSE_SIDES))
            .chain(stud_corners(FAR_SIDES))
            .chain((0..faces).flat_map(|f| [0, 1, 2, 0, 2, 3].map(|c| 4 * f + c)))
            .collect();
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("corners"),
            contents: bytemuck::cast_slice(&all),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self { buffer, faces }
    }

    pub(super) fn bind(&self, pass: &mut wgpu::RenderPass) {
        pass.set_index_buffer(self.buffer.slice(..), wgpu::IndexFormat::Uint32);
    }
}

/// The light (`Place::light`) of what has none of its own: full daylight; and
/// for the far depths, under their roof, none. (`DAYLIGHT` and `GLOOM` in
/// parts/light.wgsl, above 18 bits.)
pub const DAYLIGHT: f32 = (4 << 18) as f32;
const GLOOM: f32 = (5 << 18) as f32;

/// Light that's kept: whose, where it is, and the mark for it
/// (`GpuSection::light`).
#[derive(Clone)]
struct Way(Weak<Lights>, Arc<Lit>, f32);

/// A section's geometry on the GPU.
pub(super) struct GpuSection {
    bind: wgpu::BindGroup,
    lists: Option<Lists>,
    /// Where in their page its quads, studs, other faces and cables start.
    first: [u32; 4],
    lit: Option<Arc<Lit>>,
    /// Its light in other ways it's been lit that are kept
    /// (`terrain/again.rs`), to go back to as the lamps near it blink.
    ways: Vec<Way>,
    /// For what moves: the ball it's in, its middle from the mesh's origin and
    /// how big it is. It's drawn wherever it is if that isn't known.
    pub(super) ball: Option<(Vec3, f32)>,
    /// Which light it's in (`Place::light`).
    pub(super) light: f32,
    /// Whether it's dark from under the depths' roof.
    pub(super) roofed: bool,
    /// Faces of shapes that aren't boxes, then see-through ones.
    /// (Those before the last `grass_free` are drawn however far off.)
    pub(super) free: u32,
    pub(super) grass_free: u32,
    pub(super) glass_free: u32,
    /// Corners of cable triangles (§5.4).
    /// Solid cable triangles' corners, then the fibres' glass.
    pub(super) cables: u32,
    pub(super) glass_cables: u32,
    /// Opaque quads and studs; the see-through ones follow them.
    pub(super) quads: u32,
    pub(super) studs: u32,
    /// Which of the opaque quads face each way, if that's known.
    pub(super) faces: Option<Faces>,
    /// Water quads and studs, then glass ones.
    pub(super) clear_quads: u32,
    pub(super) clear_studs: u32,
    pub(super) glass_quads: u32,
    pub(super) glass_studs: u32,
    pub(super) lava: bool,
}

impl GpuSection {
    /// Bytes its light takes, for the line a screenshot logs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn light_bytes(&self) -> usize {
        let size = self.lit.as_ref().map(|l| l.size);
        size.map_or(0, |s| s.width * s.height * s.depth_or_array_layers * 4) as usize
    }

    /// Where its light is, for the shaders (`Place::part`).
    pub(super) fn part(&self) -> [u32; 2] {
        self.lit.as_ref().map_or([0; 2], |l| l.packed())
    }

    /// Whether no daylight gets to any of it: then it's under what shades it,
    /// and can't shade anything the sun would reach.
    pub(super) fn buried(&self) -> bool {
        sunless(self.light)
    }

    /// Draw `faces` of its boxes, with `Corners` bound.
    pub(super) fn draw_quads(
        &self,
        pass: &mut wgpu::RenderPass,
        faces: Range<u32>,
        instances: Range<u32>,
    ) {
        self.draw_from(pass, self.first[0], faces, instances);
    }

    /// Draw `faces` of its other shapes, with `Corners` bound.
    pub(super) fn draw_free(
        &self,
        pass: &mut wgpu::RenderPass,
        faces: Range<u32>,
        instances: Range<u32>,
    ) {
        self.draw_from(pass, self.first[2], faces, instances);
    }

    fn draw_from(
        &self,
        pass: &mut wgpu::RenderPass,
        first: u32,
        faces: Range<u32>,
        instances: Range<u32>,
    ) {
        if !faces.is_empty() {
            let from = FAR_STUD.end;
            ASKED.drew();
            pass.set_bind_group(1, &self.bind, &[]);
            let corners = from + faces.start * 6..from + faces.end * 6;
            pass.draw_indexed(corners, 4 * first as i32, instances);
        }
    }

    /// Draw `studs` of it, in place `i`, each as `sides` has it (`STUD`, or
    /// those closer or further), with `Corners` bound.
    pub(super) fn draw_studs(
        &self,
        pass: &mut wgpu::RenderPass,
        sides: Range<u32>,
        i: u32,
        studs: Range<u32>,
    ) {
        if !studs.is_empty() {
            let slot = i << STUD_INDEX_BITS;
            ASKED.drew();
            pass.set_bind_group(1, &self.bind, &[]);
            let first = (self.first[1] << CORNER_BITS) as i32;
            pass.draw_indexed(sides, first, slot + studs.start..slot + studs.end);
        }
    }

    /// Draw `corners` of its cables, in place `i`.
    pub(super) fn draw_cables(&self, pass: &mut wgpu::RenderPass, corners: Range<u32>, i: u32) {
        if !corners.is_empty() {
            let first = self.first[3];
            pass.set_bind_group(1, &self.bind, &[]);
            pass.draw(first + corners.start..first + corners.end, i..i + 1);
        }
    }

    /// Which light it's in, seen from height `y`.
    pub(super) fn light_from(&self, y: f64) -> f32 {
        if self.roofed && y < realms::ROOF_TOP {
            GLOOM
        } else {
            self.light
        }
    }

    /// Those of its opaque quads that may face the camera, if it's all
    /// between `min` and `max` from it: in runs.
    pub(super) fn facing(&self, min: Vec3, max: Vec3) -> impl Iterator<Item = Range<u32>> {
        // (Lava's walls swell.)
        const SLACK: f32 = 100.0;
        runs(self.quads, self.faces, move |axis, back| {
            if back {
                max[axis] > -SLACK
            } else {
                min[axis] < SLACK
            }
        })
    }

    /// Those that face the sun, which is towards `sun`: what it sees first is
    /// always one of them.
    pub(super) fn sunny(&self, sun: Vec3) -> impl Iterator<Item = Range<u32>> {
        sunny(self.quads, self.faces, sun)
    }

    /// All its faces of shapes that aren't boxes.
    pub(super) fn all_free(&self) -> u32 {
        self.free + self.grass_free + self.glass_free
    }
}

/// Whether `light` (`Lit::packed`) is a section's own and has no day in it.
/// (Until it's known it's in daylight.)
fn sunless(light: f32) -> bool {
    let kind = light as u32 >> 18;
    kind < 4 && kind & 1 == 0
}

/// Of `quads`, those that face the sun (`GpuSection::sunny`).
fn sunny(quads: u32, faces: Option<Faces>, sun: Vec3) -> impl Iterator<Item = Range<u32>> {
    runs(quads, faces, move |axis, back| {
        if back {
            sun[axis] < 0.0
        } else {
            sun[axis] > 0.0
        }
    })
}

/// Of `quads`, those that face the ways `seen` wants: given an axis, and
/// whether it's the way back along it. All, if `faces` doesn't say which do.
fn runs(
    quads: u32,
    faces: Option<Faces>,
    seen: impl Fn(usize, bool) -> bool,
) -> impl Iterator<Item = Range<u32>> {
    let all = faces.is_none();
    let faces = faces.unwrap_or([0, 0, 0, 0, 0, 0, quads]);
    let mut runs = [(); 6].map(|_| 0..0);
    let mut n = 0;
    for i in 0..6 {
        let face = FACE_ORDER[i] as usize;
        if faces[i] == faces[i + 1] || !(all || seen(face / 2, face % 2 == 1)) {
            continue;
        }
        if n > 0 && runs[n - 1].end == faces[i] {
            runs[n - 1].end = faces[i + 1];
        } else {
            runs[n] = faces[i]..faces[i + 1];
            n += 1;
        }
    }
    runs.into_iter().take(n)
}

/// Draw all but the cables of `meshes`, see-through parts too, each in its
/// place: their faces, their other shapes and their studs, a pipeline at a
/// time (changing it costs the GPU more than such small meshes do).
pub(super) fn draw_whole(
    pass: &mut wgpu::RenderPass,
    meshes: &[(u32, &GpuSection)],
    with: &Bricks,
) {
    pass.set_pipeline(&with.faces);
    for &(i, g) in meshes {
        g.draw_quads(pass, 0..g.quads + g.clear_quads + g.glass_quads, i..i + 1);
    }
    pass.set_pipeline(&with.free);
    for &(i, g) in meshes {
        g.draw_free(pass, 0..g.all_free(), i..i + 1);
    }
    pass.set_pipeline(&with.studs);
    for &(i, g) in meshes {
        g.draw_studs(pass, STUD, i, 0..g.studs + g.clear_studs + g.glass_studs);
    }
}

/// Puts meshes on the GPU, and has what they're all drawn with.
pub(super) struct Meshes {
    device: wgpu::Device,
    pool: RefCell<Pool>,
    pub(super) corners: Corners,
    /// The most faces any mesh so far has had.
    most_faces: Cell<u32>,
}

impl Meshes {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        Self {
            device: device.clone(),
            pool: RefCell::new(Pool::new(device, queue, layout)),
            corners: Corners::new(device, 1 << 14),
            most_faces: Default::default(),
        }
    }

    /// Have corners for the biggest mesh there's been.
    pub(super) fn fit_corners(&mut self) {
        let most = self.most_faces.get();
        if most > self.corners.faces {
            self.corners = Corners::new(&self.device, most.next_power_of_two());
        }
    }

    /// `mesh` on the GPU.
    pub(super) fn take(&self, mesh: &SectionMesh) -> GpuSection {
        let light = &mesh.light;
        ASKED.uploaded(light.texels.len());
        let lit = self.light(light);
        let mark = lit.as_ref().map_or(DAYLIGHT, |_| light.part.packed());
        self.take_lit(mesh, (lit, mark))
    }

    /// The same, for what moves on its own.
    pub(super) fn take_moving(&self, mesh: &SectionMesh) -> GpuSection {
        let (lo, hi) = crate::lit::bounds(mesh);
        GpuSection {
            ball: Some(((lo + hi) / 2.0, (hi - lo).length() / 2.0)),
            ..self.take(mesh)
        }
    }

    /// `mesh`, which is `old` with other colours, lit as that is.
    pub(super) fn recoloured(&self, old: &GpuSection, mesh: &SectionMesh) -> GpuSection {
        GpuSection {
            ways: old.ways.clone(),
            ..self.take_lit(mesh, (old.lit.clone(), old.light))
        }
    }

    /// `section` is lit by `light` now, which is of `lights`.
    pub(super) fn relight(&self, section: &mut GpuSection, lights: &Arc<Lights>, light: &Light) {
        if light.texels.is_empty() {
            return;
        }
        section.ways.retain(|w| w.0.strong_count() > 0);
        let whose = |w: &&Way| std::ptr::eq(w.0.as_ptr(), Arc::as_ptr(lights));
        let known = section.ways.iter().find(whose);
        let (lit, mark) = match known {
            Some(Way(_, lit, mark)) => (lit.clone(), *mark),
            None => {
                ASKED.uploaded(light.texels.len());
                let mark = light.part.packed();
                // Over what's there, if that isn't kept and is as big.
                if let Some(lit) = &section.lit
                    && section.light == mark
                    && lit.size == light_size(light)
                    && section.ways.iter().all(|w| !Arc::ptr_eq(&w.1, lit))
                {
                    self.pool.borrow().light_over(lit, &light.texels);
                    (lit.clone(), mark)
                } else {
                    let Some(lit) = self.light(light) else { return };
                    (lit, mark)
                }
            }
        };
        // (Somebody else has it too, then.)
        if known.is_none() && Arc::strong_count(lights) > 1 {
            let way = Way(Arc::downgrade(lights), lit.clone(), mark);
            section.ways.push(way);
        }
        let mut pool = self.pool.borrow_mut();
        section.bind = pool.bind(section.lists.as_ref(), Some(&lit));
        section.lit = Some(lit);
        section.light = mark;
    }

    /// `mesh` in that light: where it is, and the mark for it.
    fn take_lit(&self, mesh: &SectionMesh, (lit, light): (Option<Arc<Lit>>, f32)) -> GpuSection {
        assert!(mesh.studs.len() < 1 << STUD_INDEX_BITS, "too many studs");
        let faces = mesh.quads.len().max(mesh.free.len()) as u32;
        self.most_faces.set(self.most_faces.get().max(faces));
        fn bytes<T: bytemuck::Pod>(list: &[T]) -> (&[u8], u64) {
            (bytemuck::cast_slice(list), size_of::<T>() as u64)
        }
        let lists = [
            bytes::<Quad>(&mesh.quads),
            bytes::<Stud>(&mesh.studs),
            bytes::<FreeQuad>(&mesh.free),
            bytes::<CableVertex>(&mesh.cables),
        ];
        ASKED.uploaded(lists.iter().map(|l| l.0.len()).sum());
        let mut pool = self.pool.borrow_mut();
        let of = lists.map(|l| l.1);
        let (lists, places) = pool.put(lists);
        let from = lists.as_ref().map_or(0, |l| l.at());
        GpuSection {
            bind: pool.bind(lists.as_ref(), lit.as_deref()),
            lists,
            first: std::array::from_fn(|k| ((from + places[k]) / of[k]) as u32),
            light,
            lit,
            ways: Vec::new(),
            ball: None,
            roofed: false,
            free: mesh.free.len() as u32 - mesh.glass_free - mesh.grass_free,
            grass_free: mesh.grass_free,
            glass_free: mesh.glass_free,
            cables: mesh.cables.len() as u32 - mesh.glass_cables,
            glass_cables: mesh.glass_cables,
            quads: mesh.quads.len() as u32 - mesh.clear_quads,
            studs: mesh.studs.len() as u32 - mesh.clear_studs,
            faces: mesh.faces,
            clear_quads: mesh.clear_quads - mesh.glass_quads,
            clear_studs: mesh.clear_studs - mesh.glass_studs,
            glass_quads: mesh.glass_quads,
            glass_studs: mesh.glass_studs,
            lava: mesh.lava,
        }
    }

    /// A mesh's light, slab after slab, if it has any.
    fn light(&self, light: &Light) -> Option<Arc<Lit>> {
        if light.texels.is_empty() {
            return None;
        }
        let lit = (self.pool.borrow_mut()).light(&light.texels, light_size(light));
        lit.map(Arc::new)
    }

    /// How many pages of lists and of light there are, for the line a
    /// screenshot logs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn pages(&self) -> [usize; 2] {
        self.pool.borrow().pages()
    }
}

fn light_size(light: &Light) -> wgpu::Extent3d {
    let [width, height, deep] = light.part.size.map(|v| v as u32);
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: deep * light.part.slabs().count() as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many quads face each way, by face: +x, -x, +y, -y, +z, -z.
    const MANY: [u32; 6] = [1, 2, 4, 8, 16, 32];

    fn faces() -> Faces {
        let mut at = 0;
        let mut faces = [0; 7];
        for (i, face) in FACE_ORDER.into_iter().enumerate() {
            at += MANY[face as usize];
            faces[i + 1] = at;
        }
        faces
    }

    #[test]
    fn only_what_is_known_to_have_no_daylight_casts_no_shadow() {
        let lit = |day, glow| {
            let part = crate::lit::Part {
                day,
                glow,
                ..Default::default()
            };
            sunless(part.packed())
        };
        assert!(lit(false, false) && lit(false, true));
        assert!(!lit(true, false) && !lit(true, true));
        assert!(!sunless(DAYLIGHT) && !sunless(GLOOM));
    }

    #[test]
    fn a_shadow_is_cast_by_all_the_faces_the_sun_sees_and_no_others() {
        let [px, nx, py, ny, pz, nz] = MANY;
        let lit = |faces, sun| sunny(63, faces, sun).map(|r| r.len() as u32).sum::<u32>();
        let drawn = |x, y, z| lit(Some(faces()), Vec3::new(x, y, z));
        assert_eq!(drawn(0.5, 0.7, 0.5), px + py + pz);
        assert_eq!(drawn(-0.5, 0.7, 0.5), nx + py + pz);
        assert_eq!(drawn(0.5, 0.7, -0.5), px + py + nz);
        assert_eq!(drawn(-0.5, -0.1, -0.5), nx + ny + nz);
        // Edge on, they'd cover nothing.
        assert_eq!(drawn(0.0, 1.0, 0.0), py);
        // Not known which face where: all of them.
        assert_eq!(lit(None, Vec3::Y), 63);
    }
}
