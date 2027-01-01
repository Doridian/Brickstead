//! What every pass is given (bind group 0): the frame's globals, the palette,
//! where each draw's mesh goes and the water's grids. The bricks drawn over
//! the frame have globals of their own, and share the rest.

use brickstead_common::colour::COLOURS;
use wgpu::util::DeviceExt;

use super::globals::Globals;
use crate::sight;

/// Texels of the wave patch, at the start of `wave_cells`.
const WAVE_TEXELS: usize = brickstead_worldgen::waves::SIDE * brickstead_worldgen::waves::SIDE;
/// Where in `wave_cells` what moving lights see begins (bytes): after the
/// currents.
const SIGHTS_AT: u64 =
    16 * (WAVE_TEXELS + 2 * crate::water::CURRENT_SIDE * crate::water::CURRENT_SIDE) as u64;

/// And where the hulls begin (`hulls::Near`): after those.
const HULLS_AT: u64 = SIGHTS_AT + (sight::MOST * sight::SIDE * sight::SIDE * 4) as u64;

/// Where a draw's mesh is, camera-relative, its scale, and how it's turned
/// (`Draw` in parts/globals.wgsl).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Place {
    pub(super) origin: [f32; 3],
    pub(super) scale: f32,
    /// A quaternion, but for what's not turned: then `w` may be a mark
    /// (see `drawn::SECTION_MARK`).
    pub(super) rot: [f32; 4],
    /// Which light it's in: `origin_of` in parts/light.wgsl.
    pub(super) light: f32,
    /// And where that is, if it has some of its own (`Lit::packed`).
    pub(super) part: [u32; 2],
    pub(super) unused: u32,
}

impl Place {
    /// In daylight.
    pub(super) fn new(origin: glam::Vec3, scale: f32, rot: glam::Quat) -> Self {
        Self {
            origin: origin.to_array(),
            scale,
            rot: rot.to_array(),
            light: super::meshes::DAYLIGHT,
            part: [0; 2],
            unused: 0,
        }
    }
}

pub(super) struct Shared {
    layout: wgpu::BindGroupLayout,
    globals: wgpu::Buffer,
    /// The hotbar's (a screen-space camera and a fixed light).
    hud_globals: wgpu::Buffer,
    colours: wgpu::Buffer,
    /// One per draw, rewritten every frame.
    places: wgpu::Buffer,
    /// How many it holds.
    room: usize,
    /// Wakes and splashes, then the rivers' currents, then what moving
    /// lights see, then the dry room in boats.
    wave_cells: wgpu::Buffer,
    pub(super) bind: wgpu::BindGroup,
    pub(super) hud_bind: wgpu::BindGroup,
}

impl Shared {
    pub(super) fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let globals = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<Globals>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let (globals, hud_globals) = (globals("globals"), globals("hotbar globals"));
        let colours = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("colours"),
            contents: bytemuck::cast_slice(&palette()),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let wave_cells = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wave cells"),
            size: HULLS_AT + 16 * crate::hulls::TEXELS as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let room = 256;
        let places = places_buffer(device, room);
        let bind = |globals| bind(device, layout, globals, &colours, &places, &wave_cells);
        Self {
            bind: bind(&globals),
            hud_bind: bind(&hud_globals),
            layout: layout.clone(),
            globals,
            hud_globals,
            colours,
            places,
            room,
            wave_cells,
        }
    }

    /// Take the frame's globals, and the hotbar's.
    pub(super) fn set_globals(&self, queue: &wgpu::Queue, globals: &Globals, hud: &Globals) {
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(globals));
        queue.write_buffer(&self.hud_globals, 0, bytemuck::bytes_of(hud));
    }

    /// Take where the frame's draws go.
    pub(super) fn set_places(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        places: &[Place],
    ) {
        if places.len() > self.room {
            self.room = places.len().next_power_of_two();
            self.places = places_buffer(device, self.room);
            let bind = |globals| {
                bind(
                    device,
                    &self.layout,
                    globals,
                    &self.colours,
                    &self.places,
                    &self.wave_cells,
                )
            };
            (self.bind, self.hud_bind) = (bind(&self.globals), bind(&self.hud_globals));
        }
        if !places.is_empty() {
            queue.write_buffer(&self.places, 0, bytemuck::cast_slice(places));
        }
    }

    /// Take the wave patch's cells (`Patch::texels`).
    pub(super) fn set_waves(&self, queue: &wgpu::Queue, cells: &[[f32; 4]]) {
        queue.write_buffer(&self.wave_cells, 0, bytemuck::cast_slice(cells));
    }

    /// Take what the moving light at `place` sees (`sight/`).
    pub(super) fn set_sight(&self, queue: &wgpu::Queue, place: usize, map: &sight::Map) {
        let bytes = bytemuck::cast_slice(&**map);
        let at = SIGHTS_AT + (place * bytes.len()) as u64;
        queue.write_buffer(&self.wave_cells, at, bytes);
    }

    /// Take the hulls near the eye: how many and where, and their columns if
    /// those are others (`hulls::Near`).
    pub(super) fn set_hulls(
        &self,
        queue: &wgpu::Queue,
        heads: &[[f32; 4]],
        columns: Option<&[[f32; 4]]>,
    ) {
        queue.write_buffer(&self.wave_cells, HULLS_AT, bytemuck::cast_slice(heads));
        if let Some(c) = columns.filter(|c| !c.is_empty()) {
            let at = HULLS_AT + 16 * (1 + 3 * crate::hulls::MOST) as u64;
            queue.write_buffer(&self.wave_cells, at, bytemuck::cast_slice(c));
        }
    }

    /// Take the rivers' currents (`water::Currents`).
    pub(super) fn set_currents(&self, queue: &wgpu::Queue, texels: &[[f32; 4]]) {
        let at = WAVE_TEXELS as u64 * 16;
        queue.write_buffer(&self.wave_cells, at, bytemuck::cast_slice(texels));
    }
}

/// The palette in linear light, and in its alpha what each colour's like.
fn palette() -> Vec<[f32; 4]> {
    COLOURS
        .iter()
        .map(|c| {
            let [r, g, b] = c.rgb.map(srgb_to_linear);
            [r, g, b, 1.0]
        })
        .zip(0..)
        .map(|([r, g, b, _], i)| {
            // Alpha 2 marks a glowing colour, 3 crystal.
            // One below nothing, the finish it's moulded with.
            let c = brickstead_common::shape::Colour(i);
            let glow = brickstead_common::colour::glows(c);
            let finish = match brickstead_common::colour::finish(c) {
                brickstead_common::colour::Finish::Gloss => 1.0,
                f => -(f as u8 as f32),
            };
            let mark = if brickstead_common::colour::is_crystal(c) {
                3.0
            } else if glow {
                2.0
            } else {
                finish
            };
            [r, g, b, mark]
        })
        .collect()
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn places_buffer(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("places"),
        size: (cap * size_of::<Place>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    globals: &wgpu::Buffer,
    colours: &wgpu::Buffer,
    places: &wgpu::Buffer,
    wave_cells: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("globals"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: colours.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: places.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wave_cells.as_entire_binding(),
            },
        ],
    })
}
