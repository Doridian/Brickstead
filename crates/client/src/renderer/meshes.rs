//! Meshes on the GPU: the faces, studs, other shapes and cables of a section
//! (or of a figure's part, a node of far terrain and so on) with the light
//! they're seen in, and how each kind of them is drawn.

use std::ops::Range;

use glam::Vec3;
use superbrick_worldgen::realms;
use wgpu::util::DeviceExt;

use super::pipelines::Bricks;
use crate::mesh::{FACE_ORDER, Faces, SectionMesh};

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

/// Draw `faces` of the bound section (its boxes' or its other shapes', as
/// the pipeline has it), with `Corners` bound.
pub(super) fn draw_faces(pass: &mut wgpu::RenderPass, faces: Range<u32>, instances: Range<u32>) {
    if !faces.is_empty() {
        let from = FAR_STUD.end;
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
        pass.draw_indexed(sides, 0, first + studs.start..first + studs.end);
    }
}

/// A section's geometry on the GPU.
pub(super) struct GpuSection {
    pub(super) bind: wgpu::BindGroup,
    /// To draw it with as it is from under the depths' roof.
    pub(super) roofed: Option<wgpu::BindGroup>,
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
    /// Bytes its light takes, for the line a screenshot logs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) light: usize,
}

impl GpuSection {
    /// What to draw it with, seen from height `y`.
    pub(super) fn bind_from(&self, y: f64) -> &wgpu::BindGroup {
        let roofed = self.roofed.as_ref().filter(|_| y < realms::ROOF_TOP);
        roofed.unwrap_or(&self.bind)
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
    /// Light for draws that have none of their own: full daylight.
    daylight: wgpu::TextureView,
    /// And for the far depths, under their roof: none.
    gloom: wgpu::TextureView,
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
        // As big as a section's, whose size the shaders go by.
        let dim = crate::light::DIM;
        let texels = crate::gi::daylight().map(|t| t.repeat(dim * dim * dim));
        let daylight = light_texture(device, queue, dim, &texels.concat());
        // (Nothing of the sky, nor of what comes off bricks in its light.)
        let none = [[0; 4], [0, 0, 0, 128], [128, 128, 128, 0]];
        let texels = none.map(|t: [u8; 4]| t.repeat(dim * dim * dim));
        let gloom = light_texture(device, queue, dim, &texels.concat());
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
            daylight,
            gloom,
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
        self.take_in(mesh, false)
    }

    /// The same, and if it's `roofed`, a way to draw it as under a roof.
    pub(super) fn take_in(&self, mesh: &SectionMesh, roofed: bool) -> GpuSection {
        assert!(mesh.studs.len() < 1 << STUD_INDEX_BITS, "too many studs");
        let faces = mesh.quads.len().max(mesh.free.len()) as u32;
        self.most_faces.set(self.most_faces.get().max(faces));
        let quads = self.storage("section quads", bytemuck::cast_slice(&mesh.quads));
        let studs = self.storage("section studs", bytemuck::cast_slice(&mesh.studs));
        let free = self.storage("section free faces", bytemuck::cast_slice(&mesh.free));
        let cables = self.storage("section cables", bytemuck::cast_slice(&mesh.cables));
        let light = (!mesh.light.is_empty())
            .then(|| light_texture(&self.device, &self.queue, crate::light::DIM, &mesh.light));
        // Bindings can't be empty, so empty lists share a dummy buffer.
        fn or_empty<'a>(
            b: &'a Option<wgpu::Buffer>,
            empty: &'a wgpu::Buffer,
        ) -> wgpu::BindingResource<'a> {
            b.as_ref().unwrap_or(empty).as_entire_binding()
        }
        let bind_in = |light: &wgpu::TextureView| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("section"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: or_empty(&quads, &self.empty),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: or_empty(&studs, &self.empty),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: or_empty(&free, &self.empty),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: or_empty(&cables, &self.empty),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(light),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        GpuSection {
            bind: bind_in(light.as_ref().unwrap_or(&self.daylight)),
            roofed: roofed.then(|| bind_in(&self.gloom)),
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
            #[cfg(not(target_arch = "wasm32"))]
            light: mesh.light.len(),
        }
    }

    /// A storage buffer holding `data`, or none for no data.
    fn storage(&self, label: &str, data: &[u8]) -> Option<wgpu::Buffer> {
        (!data.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: data,
                    usage: wgpu::BufferUsages::STORAGE,
                })
        })
    }
}

/// The light of a section (see [`crate::light`]), cubes of texels `side` to
/// an edge.
fn light_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    side: usize,
    texels: &[u8],
) -> wgpu::TextureView {
    // One cube of them, or more along z (`crate::gi`).
    let deep = texels.len() / (4 * side * side);
    let size = wgpu::Extent3d {
        width: side as u32,
        height: side as u32,
        depth_or_array_layers: deep as u32,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("light"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side as u32 * 4),
            rows_per_image: Some(side as u32),
        },
        size,
    );
    texture.create_view(&Default::default())
}
