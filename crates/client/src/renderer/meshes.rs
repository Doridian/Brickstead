//! Meshes on the GPU: the faces, studs, other shapes and cables of a section
//! (or of a figure's part, a node of far terrain and so on) with the light
//! they're seen in, and how each kind of them is drawn.

use std::ops::Range;
use std::sync::{Arc, Weak};

use brickstead_worldgen::realms;
use glam::Vec3;
use wgpu::util::DeviceExt;

use super::pipelines::Bricks;
use crate::lit::{Light, Lights};
use crate::mesh::{FACE_ORDER, Faces, SectionMesh};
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

/// Draw `faces` of the bound section (its boxes' or its other shapes', as
/// the pipeline has it), with `Corners` bound.
pub(super) fn draw_faces(pass: &mut wgpu::RenderPass, faces: Range<u32>, instances: Range<u32>) {
    if !faces.is_empty() {
        let from = FAR_STUD.end;
        ASKED.drew();
        pass.draw_indexed(from + faces.start * 6..from + faces.end * 6, 0, instances);
    }
}

/// Draw `studs` of the bound section, in place `i`, each as `sides` has it
/// (`STUD`, or those closer or further), with `Corners` bound.
pub(super) fn draw_studs(
    pass: &mut wgpu::RenderPass,
    sides: Range<u32>,
    i: u32,
    studs: Range<u32>,
) {
    if !studs.is_empty() {
        let first = i << STUD_INDEX_BITS;
        ASKED.drew();
        pass.draw_indexed(sides, 0, first + studs.start..first + studs.end);
    }
}

/// A mesh's quads, studs, other faces and cables on the GPU: in one buffer,
/// if there are any, and where each starts in it and how long it is.
pub(super) struct Lists {
    buffer: Option<wgpu::Buffer>,
    places: [(u64, u64); 4],
}

/// Light that's kept: whose, its texture, and the mark for it
/// (`GpuSection::light`).
#[derive(Clone)]
struct Way(Weak<Lights>, wgpu::TextureView, f32);

/// A section's geometry on the GPU.
pub(super) struct GpuSection {
    pub(super) bind: wgpu::BindGroup,
    lists: Lists,
    light_texture: Option<wgpu::TextureView>,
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
        let size = self.light_texture.as_ref().map(|v| v.texture().size());
        size.map_or(0, |s| s.width * s.height * s.depth_or_array_layers * 4) as usize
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
        let faces = self.faces.unwrap_or([0, 0, 0, 0, 0, 0, self.quads]);
        // (Lava's walls swell.)
        const SLACK: f32 = 100.0;
        let seen = |i: usize| {
            let face = FACE_ORDER[i] as usize;
            let axis = face / 2;
            self.faces.is_none()
                || match face % 2 {
                    0 => min[axis] < SLACK,
                    _ => max[axis] > -SLACK,
                }
        };
        let mut runs = [(); 6].map(|_| 0..0);
        let mut n = 0;
        for i in (0..6).filter(|&i| seen(i) && faces[i] < faces[i + 1]) {
            if n > 0 && runs[n - 1].end == faces[i] {
                runs[n - 1].end = faces[i + 1];
            } else {
                runs[n] = faces[i]..faces[i + 1];
                n += 1;
            }
        }
        runs.into_iter().take(n)
    }

    /// All its faces of shapes that aren't boxes.
    pub(super) fn all_free(&self) -> u32 {
        self.free + self.grass_free + self.glass_free
    }
}

/// Draw all but the cables of `meshes`, see-through parts too, each in its
/// place: their faces, their other shapes and their studs, a pipeline at a
/// time (changing it costs the GPU more than such small meshes do).
pub(super) fn draw_whole(
    pass: &mut wgpu::RenderPass,
    meshes: &[(u32, &GpuSection)],
    with: &Bricks,
) {
    let draw = |pass: &mut wgpu::RenderPass, faces: fn(&GpuSection) -> u32| {
        for &(i, g) in meshes.iter().filter(|(_, g)| faces(g) > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(pass, 0..faces(g), i..i + 1);
        }
    };
    pass.set_pipeline(&with.faces);
    draw(pass, |g| g.quads + g.clear_quads + g.glass_quads);
    pass.set_pipeline(&with.free);
    draw(pass, GpuSection::all_free);
    pass.set_pipeline(&with.studs);
    for &(i, g) in meshes {
        pass.set_bind_group(1, &g.bind, &[]);
        draw_studs(pass, STUD, i, 0..g.studs + g.clear_studs + g.glass_studs);
    }
}

/// Puts meshes on the GPU, and has what they're all drawn with.
pub(super) struct Meshes {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    /// Samples sections' light textures.
    sampler: wgpu::Sampler,
    /// Bound in place of the light of what has none.
    no_light: wgpu::TextureView,
    /// Bound in place of an empty list: big enough for one of anything.
    empty: wgpu::Buffer,
    pub(super) corners: Corners,
    /// The most faces any mesh so far has had.
    most_faces: std::cell::Cell<u32>,
}

impl Meshes {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("light"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let one = wgpu::Extent3d::default();
        let no_light = light_texture(device, one).create_view(&Default::default());
        let empty = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("empty list"),
            contents: &[0; 64],
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layout: layout.clone(),
            sampler,
            no_light,
            empty,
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
        let view = (!light.texels.is_empty()).then(|| self.light(light));
        let mark = view.as_ref().map_or(DAYLIGHT, |_| light.part.packed());
        self.take_lit(mesh, (view, mark))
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
            ..self.take_lit(mesh, (old.light_texture.clone(), old.light))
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
        let (view, mark) = match known {
            Some(Way(_, view, mark)) => (view.clone(), *mark),
            None => {
                ASKED.uploaded(light.texels.len());
                let mark = light.part.packed();
                // Over what's there, if that isn't kept and is as big.
                if let Some(view) = &section.light_texture
                    && section.light == mark
                    && view.texture().size() == light_size(light)
                    && section.ways.iter().all(|w| w.1 != *view)
                {
                    self.write_light(view.texture(), light);
                    (view.clone(), mark)
                } else {
                    (self.light(light), mark)
                }
            }
        };
        // (Somebody else has it too, then.)
        if known.is_none() && Arc::strong_count(lights) > 1 {
            let way = Way(Arc::downgrade(lights), view.clone(), mark);
            section.ways.push(way);
        }
        if section.light_texture.as_ref() != Some(&view) {
            section.bind = self.bind(&section.lists, Some(&view));
            section.light_texture = Some(view);
        }
        section.light = mark;
    }

    /// `mesh` in that light: its texture, and the mark for it.
    fn take_lit(
        &self,
        mesh: &SectionMesh,
        (light_texture, light): (Option<wgpu::TextureView>, f32),
    ) -> GpuSection {
        assert!(mesh.studs.len() < 1 << STUD_INDEX_BITS, "too many studs");
        let faces = mesh.quads.len().max(mesh.free.len()) as u32;
        self.most_faces.set(self.most_faces.get().max(faces));
        let lists: [&[u8]; 4] = [
            bytemuck::cast_slice(&mesh.quads),
            bytemuck::cast_slice(&mesh.studs),
            bytemuck::cast_slice(&mesh.free),
            bytemuck::cast_slice(&mesh.cables),
        ];
        ASKED.uploaded(lists.iter().map(|l| l.len()).sum());
        let lists = self.lists(&lists);
        GpuSection {
            bind: self.bind(&lists, light_texture.as_ref()),
            lists,
            light,
            light_texture,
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

    /// A mesh's lists and light, for the shaders.
    fn bind(&self, lists: &Lists, light: Option<&wgpu::TextureView>) -> wgpu::BindGroup {
        // Bindings can't be empty, so for empty lists there's a dummy buffer.
        let list = |k: usize| {
            let (at, len) = lists.places[k];
            match (&lists.buffer, std::num::NonZero::new(len)) {
                (Some(buffer), Some(size)) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: at,
                    size: Some(size),
                }),
                _ => self.empty.as_entire_binding(),
            }
        };
        let light = wgpu::BindingResource::TextureView(light.unwrap_or(&self.no_light));
        let sampler = wgpu::BindingResource::Sampler(&self.sampler);
        let entries = [
            (0, list(0)),
            (1, list(1)),
            (2, list(2)),
            (5, list(3)),
            (3, light),
            (4, sampler),
        ];
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("section"),
            layout: &self.layout,
            entries: &entries.map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource }),
        })
    }

    /// A mesh's light, slab after slab.
    fn light(&self, light: &Light) -> wgpu::TextureView {
        let texture = light_texture(&self.device, light_size(light));
        self.write_light(&texture, light);
        texture.create_view(&Default::default())
    }

    fn write_light(&self, texture: &wgpu::Texture, light: &Light) {
        let size = light_size(light);
        self.queue.write_texture(
            texture.as_image_copy(),
            &light.texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: Some(size.height),
            },
            size,
        );
    }

    /// A storage buffer with all of `lists`, and where in it each starts; none
    /// if they're empty. (One for each would do, but what wgpu does for a pass
    /// goes with how many buffers there are, drawn or not.)
    fn lists(&self, lists: &[&[u8]; 4]) -> Lists {
        let align = self.device.limits().min_storage_buffer_offset_alignment as u64;
        let mut end = 0;
        let places = lists.map(|list| {
            let at = end;
            end = (at + list.len() as u64).next_multiple_of(align);
            (at, list.len() as u64)
        });
        if end == 0 {
            return Lists {
                buffer: None,
                places,
            };
        }
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("section"),
            size: end,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: true,
        });
        let mut all = (buffer.get_mapped_range_mut(..)).expect("mapped as it's made");
        for (list, (at, _)) in lists.iter().zip(places).filter(|(l, _)| !l.is_empty()) {
            let at = at as usize;
            all.slice(at..at + list.len()).copy_from_slice(list);
        }
        drop(all);
        buffer.unmap();
        Lists {
            buffer: Some(buffer),
            places,
        }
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

/// Room for the light of a section (see [`crate::light`]).
fn light_texture(device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("light"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}
