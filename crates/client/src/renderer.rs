use std::ops::Range;
use std::sync::Arc;

use anyhow::Context;
use glam::{DQuat, DVec3, I64Vec3, Vec2, Vec3};
use superbrick_common::cable::Mooring;
use superbrick_common::colour::COLOURS;
use superbrick_common::lattice::WorldBox;
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos};
use wgpu::util::DeviceExt;
use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use crate::camera::{Camera, Frustum};
use crate::lod::{LodKey, LodMesh};
use crate::mesh::{FACE_ORDER, Faces, SectionMesh};
use crate::post::{Post, SCENE};
use superbrick_common::quick::{Map, Set};
use superbrick_common::water::Fluid;
use superbrick_worldgen::realms;

/// Depth is reversed (near = 1, infinity = 0) for precision at distance.
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Linear sky colour, also the fog colour.
/// Studs shrink into the surface between these camera distances (units).
const STUD_FADE: [f32; 2] = [1200.0, 1800.0];
/// The same with light graphics.
const LIGHT_STUD_FADE: [f32; 2] = [600.0, 1000.0];
/// How many sides a stud has: a few, or up close (nearer than this many
/// units) twice as many.
const STUD_SIDES: u32 = 12;
const STUDS_CLOSE: f64 = 500.0;
/// Stud indices take the low bits of `instance_index`; the draw slot the rest.
const STUD_INDEX_BITS: u32 = 20;

/// Which corners make up a stud with `sides` sides, numbered as in
/// `studs.wgsl`: four rings of them (the wall's foot and rim, the cap's
/// edge and, one point over and over, its middle).
fn stud_corners(sides: u32) -> impl Iterator<Item = u32> {
    (0..sides).flat_map(|k| {
        let [foot, rim, cap, middle] = [0, 1, 2, 3].map(|ring| 4 * k + ring);
        let next = 4;
        [
            foot,
            foot + next,
            rim + next,
            foot,
            rim + next,
            rim,
            middle,
            cap,
            cap + next,
        ]
    })
}

/// Which corners the triangles drawn have, for the vertex shaders to work
/// out each just once: a stud's, a close one's, and those of ever so many
/// faces with four corners each.
struct Corners {
    buffer: wgpu::Buffer,
    /// How many faces it has them of.
    faces: u32,
}

const STUD: Range<u32> = 0..STUD_SIDES * 9;
const CLOSE_STUD: Range<u32> = STUD.end..STUD.end + 2 * STUD_SIDES * 9;

impl Corners {
    fn new(device: &wgpu::Device, faces: u32) -> Self {
        let all: Vec<u32> = stud_corners(STUD_SIDES)
            .chain(stud_corners(2 * STUD_SIDES))
            .chain((0..faces).flat_map(|f| [0, 1, 2, 0, 2, 3].map(|c| 4 * f + c)))
            .collect();
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("corners"),
            contents: bytemuck::cast_slice(&all),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self { buffer, faces }
    }

    fn bind(&self, pass: &mut wgpu::RenderPass) {
        pass.set_index_buffer(self.buffer.slice(..), wgpu::IndexFormat::Uint32);
    }
}

/// Draw `faces` of the bound section (its boxes' or its other shapes', as
/// the pipeline has it), with `Corners` bound.
fn draw_faces(pass: &mut wgpu::RenderPass, faces: Range<u32>, instances: Range<u32>) {
    if !faces.is_empty() {
        let from = CLOSE_STUD.end;
        pass.draw_indexed(from + faces.start * 6..from + faces.end * 6, 0, instances);
    }
}

/// The sun's shadow map: its size in texels, the half-width it covers
/// around the camera and the depth it spans (units).
const SHADOW_SIZE: u32 = 2048;
const SHADOW_RANGE: f64 = 1600.0;
const SHADOW_DEPTH: f64 = 6000.0;
/// How far the sun turns (radians) before the shadow map follows.
const SHADOW_SUN_STEP: f32 = 0.005;

/// Fog density per unit: about 50% at the 5-section full-detail radius.
const FOG_DENSITY: f32 = 0.00003;
/// And how thick the snow is in the worst of a snowstorm: ten metres off
/// there's little left to see.
const BLIZZARD: f32 = 1.0 / 420.0;
/// Under water: the fog's colour (at full daylight) and density per unit.
const WATER_FOG: Vec3 = Vec3::new(0.08, 0.28, 0.42);
const UNDERWATER_FOG: f32 = 0.0012;
/// Inside the other fluids.
/// How many times as bright as their colour lamps and the like are drawn.
const GLOW: f32 = 2.2;
const LAVA_FOG: Vec3 = Vec3::new(0.95, 0.24, 0.03);
const IN_LAVA_FOG: f32 = 0.03;
const AETHER_FOG: Vec3 = Vec3::new(0.42, 0.34, 0.78);
const IN_AETHER_FOG: f32 = 0.0035;

/// Per-frame values shared by all passes. Matches `Globals` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    /// For a camera at the origin: geometry is drawn camera-relative.
    view_proj: [[f32; 4]; 4],
    /// Camera-relative position to the shadow map's clip space.
    shadow_proj: [[f32; 4]; 4],
    sun: [f32; 4],
    sky: [f32; 4],
    stud_fade: [f32; 4],
    screen: [f32; 4],
    /// Hotbar: selected slot, colour index, slot count, selected yaw.
    hud: [f32; 4],
    /// Per hotbar slot: studs in x and z, 1 for a plate.
    slots: [[f32; 4]; crate::build::CELLS],
    /// Clip space to camera-relative position, for the sky.
    inv_view_proj: [[f32; 4]; 4],
    /// Towards the sun, unscaled; w: how far the sky has turned.
    sun_dir: [f32; 4],
    /// The overlay's pixel font (see `font::packed`).
    font: [[u32; 4]; crate::font::FONT_VECS],
    /// Text lines: glyph indices, four to a word. The chat's lines, bottom
    /// first, then name tags.
    text: [[u32; 4]; TEXT_VECS],
    /// Per text line: opacity, length, and past the chat's lines where its
    /// top left corner is on screen, in pixels.
    text_lines: [[f32; 4]; TEXT_ROWS],
    /// Seconds (wrapping), the camera's x and z wrapped to the wave period,
    /// and 1 under water.
    water: [f32; 4],
    /// x: 1 when the water can see the scene behind it (`scene_copy`).
    refract: [f32; 4],
    /// Ripples: camera-relative x and z, age in seconds, strength.
    ripples: [[f32; 4]; MAX_RIPPLES],
    /// Where full detail gives way to far terrain: distances (units) where
    /// the dithered blend starts and ends; z is 1 when blending at all. w: how
    /// warm the sea looks.
    lod_fade: [f32; 4],
    /// The weather (see common.wgsl and `weather::View`).
    weather: [f32; 4],
    over: [f32; 4],
    cloud_cam: [f32; 4],
    grid: [f32; 4],
    cells: [[f32; 4]; crate::weather::GRID * crate::weather::GRID],
    precip: [f32; 4],
    fall: [f32; 4],
    roofs: [f32; 4],
    /// The swell's waves (see `swell.rs`): wave vector (x, z), height,
    /// and phase at the camera.
    swell: [[f32; 4]; superbrick_worldgen::swell::COUNT],
    /// Wakes and splashes (`waves.rs`): the patch's corner (camera-
    /// relative x and z), units across a cell, and 1 if there's a patch.
    waves: [f32; 4],
    /// The rivers' current grid (`water::Currents`): its first point
    /// (camera-relative x and z), units between points, and 1 if there's
    /// a grid.
    currents: [f32; 4],
    /// x: the sea's level, camera-relative. y: the mist's density there
    /// (per unit).
    shore: [f32; 4],
    /// How far into the sky islands' realm and the depths the camera is.
    realm: [f32; 4],
    /// Who's walking through the grass (see `set_walkers`): feet, camera-
    /// relative, and how hard they push it aside.
    walkers: [[f32; 4]; MAX_WALKERS],
    /// The sun's light's colour, and how much of the low sun's colours the
    /// sky has.
    sunset: [f32; 4],
    /// Towards the moon, and how much of its face is lit.
    moon: [f32; 4],
    /// x: how wet the ground is. y: how thick (per unit) a snowstorm is.
    /// z: how hard it blows.
    wet: [f32; 4],
    /// The nearest volcano's crater, full of melt (its middle, camera-
    /// relative, and radius; 0 for none).
    crater: [f32; 4],
}

/// How many things can push plants aside at once.
pub const MAX_WALKERS: usize = 16;
/// Between these distances (units) plants on the ground thin out to none:
/// `GRASS_FADE` in free.wgsl.
const GRASS_FADE: [f32; 2] = [1400.0, 2000.0];
/// They cast shadows only nearer than this.
const GRASS_SHADOWS: f32 = 500.0;

/// How dense (per unit, at sea level) the mist lying in the low land is,
/// with the sun `sun` up (its height, -1 to 1), to an eye at `y`: thickest
/// about dawn and dusk, some of it all night, a breath of it by day; none
/// down in caves.
fn mist(sun: f32, y: f64) -> f32 {
    let ramp = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let low = (-(sun / 0.22) * (sun / 0.22)).exp();
    let night = ramp(0.1, -0.15, sun);
    let sea = superbrick_worldgen::SEA_LEVEL as f64;
    let out = ramp(-220.0, -30.0, (y - sea) as f32);
    0.00036 * low.max(0.6 * night).max(0.06) * out
}

/// Texels of the wave patch, at the start of `wave_cells`.
const WAVE_TEXELS: usize = superbrick_worldgen::waves::SIDE * superbrick_worldgen::waves::SIDE;

/// Marks in a draw's rotation (`w` of a quaternion with no xyz, which
/// leaves it the identity): a streamed section, which fades out with
/// distance, and far terrain, which fades in.
const SECTION_MARK: f32 = 2.0;
const LOD_MARK: f32 = -2.0;
/// Far terrain where the sections aren't here yet: it doesn't fade out near
/// by, but still gives way to those that are.
const STAND_IN_MARK: f32 = -4.0;

/// A cube of light texels (see [`crate::light`]), `side` to an edge.
fn present_mode(vsync: bool) -> wgpu::PresentMode {
    #[cfg(not(target_arch = "wasm32"))]
    let vsync = vsync && std::env::var("SUPERBRICK_VSYNC").map_or(true, |v| v != "0");
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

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

/// Ripples on the water drawn at once.
pub const MAX_RIPPLES: usize = 16;
/// Where the clouds start: matches `CLOUD_BASE` in clouds.wgsl.
const CLOUD_BASE: f64 = 5200.0;
/// Matches `WAVE_PERIOD` in common.wgsl.
const WAVE_PERIOD: f64 = 6400.0;

/// Name tags drawn at once (the nearest), and debug overlay lines.
const LABELS: usize = 8;
pub const DEBUG_LINES: usize = 6;
const TEXT_ROWS: usize = crate::chat::LINES + LABELS + DEBUG_LINES;
/// A text cell's size in pixels (as `CELL * FONT_PX` in overlay.wgsl).
const CELL_PX: Vec2 = Vec2::new(12.0, 20.0);
const TEXT_VECS: usize = TEXT_ROWS * crate::chat::LINE_CHARS / 16;
/// Name tags fade out over this range of distances, in units.
const LABEL_FADE: (f32, f32) = (3000.0, 4000.0);

type Text = ([[u32; 4]; TEXT_VECS], [[f32; 4]; TEXT_ROWS]);

/// Put `line` in text row `row`, with its opacity and screen position.
fn put_line(text: &mut Text, row: usize, line: &str, alpha: f32, at: [f32; 2]) {
    use crate::chat::LINE_CHARS;
    let mut len = 0;
    for (col, c) in line.chars().take(LINE_CHARS).enumerate() {
        let i = row * LINE_CHARS + col;
        text.0[i / 16][(i / 4) % 4] |= (crate::font::index(c) as u32) << ((i % 4) * 8);
        len = col + 1;
    }
    text.1[row] = [alpha, len as f32, at[0], at[1]];
}

/// A section's geometry on the GPU.
struct GpuSection {
    bind: wgpu::BindGroup,
    /// To draw it with as it is from under the depths' roof.
    roofed: Option<wgpu::BindGroup>,
    /// Faces of shapes that aren't boxes, then see-through ones.
    /// (Those before the last `grass_free` are drawn however far off.)
    free: u32,
    grass_free: u32,
    glass_free: u32,
    /// Corners of cable triangles (§5.4).
    /// Solid cable triangles' corners, then the fibres' glass.
    cables: u32,
    glass_cables: u32,
    /// Opaque quads and studs; the see-through ones follow them.
    quads: u32,
    studs: u32,
    /// Which of the opaque quads face each way, if that's known.
    faces: Option<Faces>,
    /// Water quads and studs, then glass ones.
    clear_quads: u32,
    clear_studs: u32,
    glass_quads: u32,
    glass_studs: u32,
    lava: bool,
    /// Bytes its light takes, for the line a screenshot logs.
    #[cfg(not(target_arch = "wasm32"))]
    light: usize,
}

impl GpuSection {
    /// What to draw it with, seen from height `y`.
    fn bind_from(&self, y: f64) -> &wgpu::BindGroup {
        let roofed = self.roofed.as_ref().filter(|_| y < realms::ROOF_TOP);
        roofed.unwrap_or(&self.bind)
    }

    /// Those of its opaque quads that may face the camera, if it's all
    /// between `min` and `max` from it: in runs.
    fn facing(&self, min: Vec3, max: Vec3) -> impl Iterator<Item = Range<u32>> {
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
}

impl GpuSection {
    /// All its faces of shapes that aren't boxes.
    fn all_free(&self) -> u32 {
        self.free + self.grass_free + self.glass_free
    }

    /// Draw all but its cables, see-through parts too, with offset `i`:
    /// its faces, its other shapes and its studs, each with its pipeline.
    fn draw_all(
        &self,
        pass: &mut wgpu::RenderPass,
        i: u32,
        [faces, free, studs]: [&wgpu::RenderPipeline; 3],
    ) {
        pass.set_pipeline(faces);
        let quads = self.quads + self.clear_quads + self.glass_quads;
        draw_faces(pass, 0..quads, i..i + 1);
        pass.set_pipeline(free);
        draw_faces(pass, 0..self.all_free(), i..i + 1);
        pass.set_pipeline(studs);
        let first = i << STUD_INDEX_BITS;
        let all = self.studs + self.clear_studs + self.glass_studs;
        if all > 0 {
            pass.draw_indexed(STUD, 0, first..first + all);
        }
    }

    /// How many of those (that aren't see-through) to draw of a section
    /// at `o` (camera-relative), if plants show as far off as `reach`.
    fn free_within(&self, o: &[f32; 8], reach: f32) -> u32 {
        let d = Vec3::new(o[0], o[1], o[2]);
        let nearest = (-d).clamp(Vec3::ZERO, Vec3::splat(SECTION_SIZE as f32));
        if (d + nearest).length() < reach {
            self.free + self.grass_free
        } else {
            self.free
        }
    }
}

/// Part of a figure as it's drawn: which mesh (`set_figure_parts`), where
/// its joint is, how big it is, and how it's turned.
pub type Placed = (usize, DVec3, f32, DQuat);

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth: wgpu::TextureView,
    /// A copy of it for water to hide the water behind it in: the water
    /// reads the scene's own.
    water_depth: wgpu::TextureView,
    globals: wgpu::Buffer,
    colours: wgpu::Buffer,
    /// Camera-relative section offsets, one per draw, rewritten every frame.
    offsets: wgpu::Buffer,
    offsets_cap: usize,
    globals_layout: wgpu::BindGroupLayout,
    globals_bind: wgpu::BindGroup,
    corners: Corners,
    /// The most faces any mesh so far has had.
    most_faces: std::cell::Cell<u32>,
    /// The hotbar's own globals (a screen-space camera and a fixed light)
    /// and bind group, for drawing its bricks.
    hud_globals: wgpu::Buffer,
    hud_bind: wgpu::BindGroup,
    /// Each hotbar slot's brick: its mesh, the middle of its bounds and
    /// their size (units), if the slot has one.
    hotbar: Vec<Option<(GpuSection, Vec3, Vec3)>>,
    /// Menus (the inventory) drawn flat over the frame, and the bricks
    /// shown in them like the hotbar's: a mesh with the middle and size of
    /// its bounds, and where (see `set_icon_places`).
    ui: crate::ui::UiPass,
    icons: Vec<Option<(GpuSection, Vec3, Vec3)>>,
    icon_places: Vec<(Vec2, f32, f32)>,
    /// See `set_water`.
    water: (f64, Vec<(DVec3, f32, f32)>, Option<Fluid>),
    /// The layers drawn in full detail (`Terrain::detail`).
    detail: crate::terrain::Detail,
    whole: Set<superbrick_common::layer::Slab>,
    /// The swell, as drawn (see `Globals::swell`).
    swell: [[f32; 4]; superbrick_worldgen::swell::COUNT],
    /// How warm the sea here looks, -1 to 1.
    warmth: f32,
    /// The wave patch's corner (world x and z), if there is one, and its
    /// cells on the GPU.
    waves: Option<(f64, f64)>,
    /// The current grid's first point (world x and z), if there is one;
    /// its texels follow the wave patch's in `wave_cells`.
    currents: Option<(f64, f64)>,
    wave_cells: wgpu::Buffer,
    /// Water's surface, drawn after the opaque scene with its depth to hand.
    water_pipeline: wgpu::RenderPipeline,
    /// Far terrain's water, with reflections, over itself.
    far_water_pipeline: wgpu::RenderPipeline,
    section_layout: wgpu::BindGroupLayout,
    /// Samples sections' light textures.
    light_sampler: wgpu::Sampler,
    /// Light for draws that have none of their own: full daylight.
    daylight: wgpu::TextureView,
    /// And for the far depths, under their roof: none.
    gloom: wgpu::TextureView,
    terrain: wgpu::RenderPipeline,
    studs: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    /// The sky, drawn first behind everything.
    sky: wgpu::RenderPipeline,
    /// Bound in place of an empty list: big enough for one of anything.
    empty: wgpu::Buffer,
    /// Faces of shapes that aren't boxes: drawn, as a preview, and into the
    /// shadow map.
    free: wgpu::RenderPipeline,
    free_ghost: wgpu::RenderPipeline,
    cable: wgpu::RenderPipeline,
    cable_ghost: wgpu::RenderPipeline,
    /// Fibres' clear glass, in the see-through pass.
    cable_glass: wgpu::RenderPipeline,
    cable_shadow: wgpu::RenderPipeline,
    free_shadow: wgpu::RenderPipeline,
    /// Ambient occlusion, from the depth buffer once the opaque scene is
    /// drawn.
    ao: wgpu::RenderPipeline,
    times: Option<crate::gpu_times::GpuTimes>,
    dof: wgpu::RenderPipeline,
    /// The air wavering over lava (`heat.wgsl`).
    heat: wgpu::RenderPipeline,
    ao_layout: wgpu::BindGroupLayout,
    ao_bind: wgpu::BindGroup,
    /// What it finds, before it's smoothed into the scene (`ao_blend`: the
    /// two drawings that takes).
    ao_found: wgpu::TextureView,
    ao_found_layout: wgpu::BindGroupLayout,
    ao_found_bind: wgpu::BindGroup,
    ao_blend: [wgpu::RenderPipeline; 2],
    /// What the water pass reads: the opaque depth, and a copy of the
    /// scene's colour behind the water (when the surface can be copied
    /// from) to bend it through the waves.
    water_layout: wgpu::BindGroupLayout,
    water_bind: wgpu::BindGroup,
    /// How far (units along the view ray) the nearest water surface is at
    /// each pixel and how much it lets show, written by the water pass, so
    /// glass behind it is seen through it (glass is drawn after water).
    water_near: wgpu::TextureView,
    near_layout: wgpu::BindGroupLayout,
    near_bind: wgpu::BindGroup,
    /// In the end, the scene as it's shown (`post`), menus and all.
    scene_copy: wgpu::Texture,
    scene: wgpu::Texture,
    post: Post,
    hud: Option<crate::build::Hud>,
    /// Whether the crosshair, hotbar and chat show (not behind a menu).
    overlay_shown: bool,
    far_blur: bool,
    /// Whether to do with less (`set_light`).
    light: bool,
    /// Whether the crosshair shows (with the rest of the overlay).
    crosshair: bool,

    /// Chat text drawn over the hotbar (see `Globals::text`).
    text: Text,
    /// Name tags: where they float and what they say.
    labels: Vec<(DVec3, String)>,
    /// The debug overlay's lines, top first.
    debug_lines: Vec<String>,
    font: [[u32; 4]; crate::font::FONT_VECS],
    ghost_terrain: wgpu::RenderPipeline,
    ghost_studs: wgpu::RenderPipeline,
    /// Glass (quads, studs, free): just how deep it is, that behind other
    /// glass, and the nearest.
    glass: [[wgpu::RenderPipeline; 3]; 3],
    /// How deep the nearest glass is.
    glass_depth: wgpu::TextureView,
    /// Crystal's quads, studs and free parts.
    crystals: [wgpu::RenderPipeline; 3],
    /// Studs up close.
    studs_close: wgpu::RenderPipeline,
    /// The sun's shadow map, the depth-only pipeline drawing it and the
    /// bind group the lit passes read it through.
    shadow_view: wgpu::TextureView,
    /// The sun direction the shadow map was last turned to.
    shadow_sun: Vec3,
    shadow: wgpu::RenderPipeline,
    shadow_bind: wgpu::BindGroup,
    /// Placement preview, drawn translucent over everything else.
    ghost: Option<(SectionPos, GpuSection)>,
    /// The ghost just turned (R or V): the point it turns about, the turn
    /// it's drawn back by to begin with, and seconds since.
    ghost_turn: Option<(DVec3, DQuat, f64)>,
    /// Whether the ghost's piece fits where it is.
    ghost_fits: bool,
    /// Players' figures: the meshes of their parts, and which to draw
    /// where, sorted by mesh.
    figure_parts: Vec<GpuSection>,
    figures: Vec<Placed>,
    /// Who's walking through the grass: feet, and how hard they push.
    walkers: Vec<(DVec3, f32)>,
    /// Falling constructs: how far each is drawn as having fallen, and
    /// its sections.
    constructs: Map<u32, Loose>,
    /// The ropes they're tied up with, those near by as they hang this
    /// frame (relative to a point by the camera), and what's wound round
    /// the studs at their ends.
    moorings: Map<u32, Vec<Mooring>>,
    /// What's in the way of each, by where it's tied up (`set_posts`).
    posts: Map<RopeKey, Vec<WorldBox>>,
    hanging: Option<(DVec3, GpuSection)>,
    coil: Option<GpuSection>,
    /// Turning parts (§5.5) by section: each one's brick position, pivot,
    /// axis and mesh (relative to the section's origin), and how far
    /// round each is turned, by brick position.
    turners: Map<SectionPos, Vec<(I64Vec3, DVec3, DVec3, GpuSection)>>,
    turned: Map<I64Vec3, f64>,
    /// The rotation gizmo round the placement preview: drawn like a
    /// construct, but casting no shadow.
    gizmo: Option<(SectionPos, GpuSection)>,
    /// The glow round the placement preview: the piece itself drawn into
    /// `glow_mask` (its faces, its other shapes and its studs), then a thin halo drawn round that, green
    /// where it fits and red where not, seen through what's in front of
    /// it.
    ghost_masks: [wgpu::RenderPipeline; 3],
    glow: wgpu::RenderPipeline,
    glow_layout: wgpu::BindGroupLayout,
    glow_mask: wgpu::TextureView,
    glow_bind: wgpu::BindGroup,
    /// Far terrain: origin, scale and mesh of each node.
    /// Far terrain: origin, cell size, mesh, and the mesh's size in units.
    lods: Map<LodKey, (glam::DVec3, f32, GpuSection, DVec3)>,
    far_lights: crate::far_lights::FarLights,
    /// Clouds, rain and snow, and the weather they show.
    clouds: crate::clouds::Clouds,
    sky_gpu: crate::sky_gpu::SkyGpu,
    weather: Option<crate::weather::View>,
    /// The roof heights' first corner, as last uploaded.
    roofs_origin: DVec3,
    /// How much the weather thickens the fog.
    fog_scale: f32,
    /// Bits of broken bricks, likewise.
    particles: Option<(DVec3, GpuSection)>,
    crater: Option<(DVec3, f32)>,
    sections: Map<SectionPos, GpuSection>,
    /// Dev aid: save the next frame to this PNG file.
    #[cfg(not(target_arch = "wasm32"))]
    capture: Option<std::path::PathBuf>,
}

/// Native builds use Vulkan (override with `WGPU_BACKEND`); the web build
/// uses WebGPU.
fn backends() -> wgpu::Backends {
    #[cfg(not(target_arch = "wasm32"))]
    let default = wgpu::Backends::VULKAN;
    #[cfg(target_arch = "wasm32")]
    let default = wgpu::Backends::BROWSER_WEBGPU;
    wgpu::Backends::from_env().unwrap_or(default)
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl Renderer {
    pub async fn new(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hdr: Option<f32>,
    ) -> anyhow::Result<Self> {
        let clouds = crate::clouds::Noises::start();
        let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display));
        desc.backends = backends();
        let instance = wgpu::Instance::new(desc);

        let size = window.inner_size();
        let surface = instance.create_surface(window)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .context("no compatible GPU adapter found")?;
        log::info!("using adapter: {:?}", adapter.get_info());

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("device"),
                required_features: if crate::gpu_times::GpuTimes::wanted() {
                    adapter.features() & crate::gpu_times::GpuTimes::FEATURE
                } else {
                    wgpu::Features::empty()
                },
                // Storage buffers in the vertex stage rule out WebGL2.
                // Sections pull five storage buffers into the vertex stage,
                // more than the downlevel four; WebGPU always has eight.
                required_limits: wgpu::Limits {
                    max_storage_buffers_per_shader_stage: adapter
                        .limits()
                        .max_storage_buffers_per_shader_stage
                        .min(8),
                    ..wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits())
                },
                ..Default::default()
            })
            .await?;

        // The browser compiles pipelines one after another as they're asked
        // for, holding up the whole page, or many at once if it's told about
        // them all first: so everything's built twice, and only the second
        // time with them.
        #[cfg(target_arch = "wasm32")]
        let surface = {
            let ahead = crate::webpipes::Ahead::new(&device);
            let blank = Default::default();
            let told = Self::build(
                surface,
                &adapter,
                device.clone(),
                queue.clone(),
                size,
                hdr,
                &blank,
            )?;
            ahead.ready().await;
            told.surface
        };
        let clouds = clouds.ready().await;
        Self::build(surface, &adapter, device, queue, size, hdr, &clouds)
    }

    /// All there is to draw with on `device`.
    fn build(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        size: PhysicalSize<u32>,
        hdr: Option<f32>,
        noises: &crate::clouds::Noises,
    ) -> anyhow::Result<Self> {
        let mut config = surface
            .get_default_config(adapter, size.width.max(1), size.height.max(1))
            .context("surface not supported by adapter")?;
        // Out through an sRGB format, unless it's to be HDR (post.rs): the
        // surface's own if it has one, else an sRGB view of it (WebGPU
        // canvases only come in plain formats).
        let caps = surface.get_capabilities(adapter);
        if let Some(format) = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.remove_srgb_suffix() != *f)
        {
            config.format = format;
        } else if config.format == SCENE {
            // (Half floats have no such view.)
            let eight = caps.formats.iter().find(|&&f| f != SCENE);
            config.format = *eight.context("no surface format to draw in")?;
        }
        let target_format = SCENE;
        let scene = create_scene(&device, &config);
        let scene_copy = create_scene(&device, &config);
        let info = surface.display_hdr_info(adapter);
        let post = Post::new(
            &device,
            &mut config,
            &caps,
            &info,
            (&scene, &scene_copy),
            hdr,
        );
        log::info!("surface {:?} {:?}", config.format, config.color_space);
        // Wait for the display (which with variable refresh follows the
        // frame rate up to its maximum) rather than drawing thousands of
        // frames nobody sees; SUPERBRICK_VSYNC=0 draws flat out.
        config.present_mode = present_mode(true);
        log::info!("present mode {:?}", config.present_mode);
        surface.configure(&device, &config);

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The palette.
        let colour_data: Vec<[f32; 4]> = COLOURS
            .iter()
            .map(|c| {
                let [r, g, b] = c.rgb.map(srgb_to_linear);
                [r, g, b, 1.0]
            })
            .zip(0..)
            .map(|([r, g, b, _], i)| {
                // Alpha 2 marks a glowing colour, 3 crystal.
                // One below nothing, the finish it's moulded with.
                let c = superbrick_common::shape::Colour(i);
                let glow = superbrick_common::colour::glows(c);
                let finish = match superbrick_common::colour::finish(c) {
                    superbrick_common::colour::Finish::Gloss => 1.0,
                    f => -(f as u8 as f32),
                };
                let mark = if superbrick_common::colour::is_crystal(c) {
                    3.0
                } else if glow {
                    2.0
                } else {
                    finish
                };
                [r, g, b, mark]
            })
            .collect();
        let colours = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("colours"),
            contents: bytemuck::cast_slice(&colour_data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let offsets_cap = 256;
        let offsets = create_offsets(&device, offsets_cap);

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1, wgpu::ShaderStages::FRAGMENT),
                storage_entry(2, wgpu::ShaderStages::VERTEX),
                storage_entry(3, wgpu::ShaderStages::VERTEX_FRAGMENT),
            ],
        });
        let wave_cells = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wave cells"),
            size: (WAVE_TEXELS + 2 * crate::water::CURRENT_SIDE * crate::water::CURRENT_SIDE)
                as u64
                * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let section_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("section"),
            entries: &[
                storage_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(1, wgpu::ShaderStages::VERTEX),
                storage_entry(2, wgpu::ShaderStages::VERTEX),
                storage_entry(5, wgpu::ShaderStages::VERTEX),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let light_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("light"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // As big as a section's, whose size the shaders go by.
        let dim = crate::light::DIM;
        let texels = crate::gi::daylight().map(|t| t.repeat(dim * dim * dim));
        let daylight = light_texture(&device, &queue, dim, &texels.concat());
        // (Nothing of the sky, nor of what comes off bricks in its light.)
        let none = [[0; 4], [0, 0, 0, 128], [128, 128, 128, 0]];
        let texels = none.map(|t: [u8; 4]| t.repeat(dim * dim * dim));
        let gloom = light_texture(&device, &queue, dim, &texels.concat());
        let globals_bind = create_globals_bind(
            &device,
            &globals_layout,
            &globals,
            &colours,
            &offsets,
            &wave_cells,
        );
        let hud_globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hotbar globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let hud_bind = create_globals_bind(
            &device,
            &globals_layout,
            &hud_globals,
            &colours,
            &offsets,
            &wave_cells,
        );
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow map"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow map"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow map"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow map"),
            layout: &shadow_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("terrain"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&section_layout),
                Some(&shadow_layout),
            ],
            immediate_size: 0,
        });
        // Glass also reads how far off the water in front of it is
        // (`water_near`), to be seen through it.
        let near_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water near"),
            // The scene before it, its depth, how far the water is, and how
            // deep the nearest glass.
            entries: &[0, 1, 2, 3].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: match binding {
                        0 | 3 => wgpu::TextureSampleType::Depth,
                        _ => wgpu::TextureSampleType::Float { filterable: false },
                    },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }),
        });
        let glass_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&section_layout),
                Some(&shadow_layout),
                Some(&near_layout),
            ],
            immediate_size: 0,
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("shadow"),
                bind_group_layouts: &[Some(&globals_layout), Some(&section_layout)],
                immediate_size: 0,
            });
        let free_src = concat!(
            include_str!("shaders/common.wgsl"),
            include_str!("shaders/free.wgsl")
        );
        let shadow = create_shadow_pipeline(
            &device,
            &shadow_pipeline_layout,
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/terrain.wgsl")
            ),
        );
        let free_shadow = create_shadow_pipeline(&device, &shadow_pipeline_layout, free_src);
        let free = create_pipeline(
            &device,
            &layout,
            target_format,
            "free",
            free_src,
            Pass::Scene,
        );
        let free_ghost = create_pipeline(
            &device,
            &layout,
            target_format,
            "ghost free",
            free_src,
            Pass::Ghost,
        );
        let glow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glow"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let glow = create_pipeline(
            &device,
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("glow"),
                bind_group_layouts: &[Some(&globals_layout), Some(&glow_layout)],
                immediate_size: 0,
            }),
            target_format,
            "glow",
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/glow.wgsl")
            ),
            Pass::Overlay,
        );
        let (glow_mask, glow_bind) = create_glow_mask(&device, &glow_layout, &config);
        let cable_src = concat!(
            include_str!("shaders/common.wgsl"),
            include_str!("shaders/cable.wgsl")
        );
        let cable_shadow = create_shadow_pipeline(&device, &shadow_pipeline_layout, cable_src);
        let cable = create_pipeline(
            &device,
            &layout,
            target_format,
            "cable",
            cable_src,
            Pass::Scene,
        );
        let cable_ghost = create_pipeline(
            &device,
            &layout,
            target_format,
            "ghost cable",
            cable_src,
            Pass::Ghost,
        );
        let cable_glass = create_pipeline(
            &device,
            &glass_layout,
            target_format,
            "glass cable",
            cable_src,
            Pass::Glass,
        );

        let terrain = create_pipeline(
            &device,
            &layout,
            target_format,
            "terrain",
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/terrain.wgsl")
            ),
            Pass::Scene,
        );
        let studs = create_pipeline(
            &device,
            &layout,
            target_format,
            "studs",
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/studs.wgsl")
            ),
            Pass::Scene,
        );
        let terrain_src = concat!(
            include_str!("shaders/common.wgsl"),
            include_str!("shaders/terrain.wgsl")
        );
        let studs_close = {
            let src = concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/studs.wgsl")
            );
            let sides = |n: u32| format!("const SEGMENTS = {n}u;");
            let src = src.replace(&sides(STUD_SIDES), &sides(2 * STUD_SIDES));
            create_pipeline(
                &device,
                &layout,
                target_format,
                "studs close",
                &src,
                Pass::Scene,
            )
        };
        let studs_src = concat!(
            include_str!("shaders/common.wgsl"),
            include_str!("shaders/studs.wgsl")
        );
        let ghost_terrain = create_pipeline(
            &device,
            &layout,
            target_format,
            "ghost terrain",
            terrain_src,
            Pass::Ghost,
        );
        let ghost_studs = create_pipeline(
            &device,
            &layout,
            target_format,
            "ghost studs",
            studs_src,
            Pass::Ghost,
        );
        let ghost_masks = [terrain_src, free_src, studs_src].map(|source| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("ghost mask"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ghost mask"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_mask"),
                    compilation_options: Default::default(),
                    targets: &[Some(GLOW_FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let kinds = [
            ("glass terrain", terrain_src),
            ("glass studs", studs_src),
            ("glass free", free_src),
        ];
        let glass = [Pass::GlassDepth, Pass::GlassBehind, Pass::Glass].map(|pass| {
            kinds.map(|(label, src)| {
                let layout = if pass == Pass::GlassDepth {
                    &layout
                } else {
                    &glass_layout
                };
                create_pipeline(&device, layout, target_format, label, src, pass)
            })
        });
        // Crystal, among the glass: each draws only its own.
        let crystals = [
            ("crystal terrain", terrain_src),
            ("crystal studs", studs_src),
            ("crystal free", free_src),
        ]
        .map(|(label, src)| {
            create_pipeline(
                &device,
                &glass_layout,
                target_format,
                label,
                src,
                Pass::Crystal,
            )
        });
        let overlay_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let overlay = create_pipeline(
            &device,
            &overlay_layout,
            target_format,
            "overlay",
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/overlay.wgsl")
            ),
            Pass::Overlay,
        );
        let sky = create_pipeline(
            &device,
            &overlay_layout,
            target_format,
            "sky",
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/space.wgsl"),
                include_str!("shaders/sky.wgsl")
            ),
            Pass::Overlay,
        );

        let empty = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("empty list"),
            contents: &[0; 64],
            usage: wgpu::BufferUsages::STORAGE,
        });
        let depth = create_depth(&device, &config);
        let water_depth = create_depth(&device, &config);
        let ao_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ao"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let ao_bind = create_ao_bind(&device, &ao_layout, &depth);
        let sky_gpu =
            crate::sky_gpu::SkyGpu::new(&device, &globals_layout, target_format, DEPTH_FORMAT);
        let ao_found_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ao found"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let (ao_found, ao_found_bind) = create_ao_found(&device, &ao_found_layout, &config);
        let (ao, ao_blend) = create_ao_pipelines(
            &device,
            [&globals_layout, &ao_layout, &ao_found_layout],
            target_format,
        );
        let water_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let glass_depth = create_depth(&device, &config);
        let (water_near, near_bind) = create_water_near(
            &device,
            &near_layout,
            &config,
            &scene_copy,
            [&water_depth, &glass_depth],
        );
        let clouds = crate::clouds::Clouds::new(
            (&device, &queue),
            &globals_layout,
            &ao_layout,
            target_format,
            (config.width, config.height),
            &water_near,
            noises,
        );
        let far_lights = crate::far_lights::FarLights::new(
            &device,
            &globals_layout,
            clouds.found_layout(),
            target_format,
            DEPTH_FORMAT,
        );
        let over_scene = |label, blend, shader| {
            create_over_scene_pipeline(
                &device,
                &globals_layout,
                (&water_layout, &near_layout),
                target_format,
                (label, blend, shader),
            )
        };
        let dof = over_scene(
            "dof",
            None,
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/dof.wgsl")
            ),
        );
        let heat = over_scene(
            "heat",
            Some(wgpu::BlendState::ALPHA_BLENDING),
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/heat.wgsl")
            ),
        );
        let water_bind = create_water_bind(&device, &water_layout, &depth, &scene_copy);
        let [water_pipeline, far_water_pipeline] = [false, true].map(|far| {
            create_water_pipeline(
                &device,
                &[
                    &globals_layout,
                    &section_layout,
                    &shadow_layout,
                    &water_layout,
                ],
                target_format,
                terrain_src,
                far,
            )
        });
        let ui = crate::ui::UiPass::new(&device, target_format);
        let times = crate::gpu_times::GpuTimes::new(&device, &queue);
        let corners = Corners::new(&device, 1 << 14);
        Ok(Self {
            ui,
            icons: Vec::new(),
            icon_places: Vec::new(),
            surface,
            device,
            queue,
            config,
            depth,
            globals,
            colours,
            offsets,
            offsets_cap,
            globals_layout,
            globals_bind,
            corners,
            most_faces: Default::default(),
            hud_globals,
            hud_bind,
            hotbar: Vec::new(),
            water: (0.0, Vec::new(), None),
            detail: Default::default(),
            whole: Default::default(),
            water_depth,
            swell: [[0.0; 4]; superbrick_worldgen::swell::COUNT],
            warmth: 0.0,
            waves: None,
            currents: None,
            wave_cells,
            water_pipeline,
            far_water_pipeline,
            section_layout,
            light_sampler,
            daylight,
            gloom,
            terrain,
            studs,
            overlay,
            sky,
            free,
            free_ghost,
            cable,
            cable_ghost,
            cable_glass,
            cable_shadow,
            free_shadow,
            empty,
            ao,
            dof,
            heat,
            times,
            ao_layout,
            ao_bind,
            ao_found,
            ao_found_layout,
            ao_found_bind,
            ao_blend,
            water_layout,
            water_bind,
            scene_copy,
            scene,
            post,
            water_near,
            near_layout,
            near_bind,
            hud: None,
            overlay_shown: true,
            far_blur: true,
            light: false,
            crosshair: true,
            text: bytemuck::Zeroable::zeroed(),
            labels: Vec::new(),
            debug_lines: Vec::new(),
            font: crate::font::packed(),
            ghost_terrain,
            ghost_studs,
            glass,
            glass_depth,
            crystals,
            studs_close,
            shadow_view,
            shadow_sun: Vec3::ZERO,
            shadow,
            shadow_bind,
            ghost: None,
            ghost_turn: None,
            ghost_fits: true,
            figure_parts: Vec::new(),
            figures: Vec::new(),
            walkers: Vec::new(),
            clouds,
            sky_gpu,
            weather: None,
            roofs_origin: DVec3::ZERO,
            fog_scale: 1.0,
            particles: None,
            crater: None,
            lods: Map::default(),
            far_lights,
            constructs: Map::default(),
            moorings: Map::default(),
            posts: Map::default(),
            hanging: None,
            coil: None,
            turners: Map::default(),
            turned: Map::default(),
            gizmo: None,
            ghost_masks,
            glow,
            glow_layout,
            glow_mask,
            glow_bind,
            sections: Map::default(),
            #[cfg(not(target_arch = "wasm32"))]
            capture: None,
        })
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        self.depth = create_depth(&self.device, &self.config);
        self.water_depth = create_depth(&self.device, &self.config);
        self.glass_depth = create_depth(&self.device, &self.config);
        self.ao_bind = create_ao_bind(&self.device, &self.ao_layout, &self.depth);
        (self.ao_found, self.ao_found_bind) =
            create_ao_found(&self.device, &self.ao_found_layout, &self.config);
        self.scene = create_scene(&self.device, &self.config);
        self.scene_copy = create_scene(&self.device, &self.config);
        let size = (self.config.width, self.config.height);
        self.post
            .resize(&self.device, &self.scene, &self.scene_copy);
        (self.water_near, self.near_bind) = create_water_near(
            &self.device,
            &self.near_layout,
            &self.config,
            &self.scene_copy,
            [&self.water_depth, &self.glass_depth],
        );
        self.clouds.resize(&self.device, size, &self.water_near);
        (self.glow_mask, self.glow_bind) =
            create_glow_mask(&self.device, &self.glow_layout, &self.config);
        self.water_bind = create_water_bind(
            &self.device,
            &self.water_layout,
            &self.depth,
            &self.scene_copy,
        );
    }

    pub fn upload_section(&mut self, pos: SectionPos, mesh: &SectionMesh) {
        let section = self.gpu_section(mesh);
        self.sections.insert(pos, section);
    }

    /// What the hotbar shows.
    pub fn set_hud(&mut self, hud: crate::build::Hud) {
        self.hud = Some(hud);
    }

    /// Show or hide the crosshair alone (the view looks back at the
    /// player, so it marks nothing).
    pub fn set_crosshair(&mut self, shown: bool) {
        self.crosshair = shown;
    }

    /// Show or hide the crosshair, hotbar and chat (hidden behind menus).
    /// How bright HDR goes, in times white (1: off); none without HDR.
    pub fn hdr(&self) -> Option<f32> {
        self.post.peak()
    }

    /// Wait for the display before each frame, or don't.
    pub fn set_vsync(&mut self, on: bool) {
        let mode = present_mode(on);
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Leave out what costs the most for what it adds: darker corners,
    /// studs far off, and hot air.
    pub fn set_light(&mut self, on: bool) {
        self.light = on;
    }

    /// Whether what's far off is a little soft.
    pub fn set_far_blur(&mut self, on: bool) {
        self.far_blur = on;
    }

    pub fn set_hdr(&mut self, peak: f32) {
        self.post.set_peak(&self.device, &mut self.config, peak);
        self.surface.configure(&self.device, &self.config);
    }

    pub fn set_overlay_shown(&mut self, shown: bool) {
        self.overlay_shown = shown;
        if !shown {
            self.hud = None;
        }
    }

    /// Forget everything of the world being left: its terrain, things in
    /// it and the preview, for another world (or none) to come.
    pub fn clear_world(&mut self) {
        self.sections.clear();
        self.lods.clear();
        self.far_lights.clear();
        self.turners.clear();
        self.turned.clear();
        self.constructs.clear();
        self.moorings.clear();
        self.posts.clear();
        self.ghost = None;
        self.gizmo = None;
        self.figures.clear();
        self.walkers.clear();
        self.labels.clear();
        self.particles = None;
        self.hud = None;
        self.debug_lines.clear();
    }

    /// Lines of text to show over the hotbar, bottom first, with their
    /// opacity.
    pub fn set_text(&mut self, lines: &[(String, f32)]) {
        self.text = bytemuck::Zeroable::zeroed();
        for (row, (line, alpha)) in lines.iter().take(crate::chat::LINES).enumerate() {
            put_line(&mut self.text, row, line, *alpha, [0.0; 2]);
        }
    }

    /// Name tags to float at world positions.
    pub fn set_labels(&mut self, labels: impl IntoIterator<Item = (DVec3, String)>) {
        self.labels.clear();
        self.labels.extend(labels);
    }

    /// Lines for the debug overlay in the top left corner; none hides it.
    pub fn set_debug_lines(&mut self, lines: Vec<String>) {
        self.debug_lines = lines;
    }

    /// The chat text with the nearest name tags in front of the camera
    /// added, placed on screen.
    fn text_with_labels(&self, camera: &Camera, view_proj: glam::Mat4) -> Text {
        let mut text = self.text;
        let size = Vec2::new(self.config.width as f32, self.config.height as f32);
        let mut shown: Vec<(f32, Vec2, &str)> = self
            .labels
            .iter()
            .filter_map(|(pos, line)| {
                let rel = (*pos - camera.pos).as_vec3();
                let clip = view_proj * rel.extend(1.0);
                let dist = rel.length();
                if clip.w <= 1.0 || dist >= LABEL_FADE.1 {
                    return None;
                }
                let ndc = clip.truncate().truncate() / clip.w;
                let px = (Vec2::new(ndc.x, -ndc.y) * 0.5 + 0.5) * size;
                Some((dist, px, line.as_str()))
            })
            .collect();
        shown.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (k, (dist, px, line)) in shown.into_iter().take(LABELS).enumerate() {
            let alpha =
                1.0 - ((dist - LABEL_FADE.0) / (LABEL_FADE.1 - LABEL_FADE.0)).clamp(0.0, 1.0);
            // Centred over the point.
            let len = line.chars().count().min(crate::chat::LINE_CHARS) as f32;
            let corner = px - Vec2::new(len * CELL_PX.x / 2.0, CELL_PX.y);
            put_line(
                &mut text,
                crate::chat::LINES + k,
                line,
                alpha,
                corner.to_array(),
            );
        }
        for (k, line) in self.debug_lines.iter().take(DEBUG_LINES).enumerate() {
            let corner = Vec2::new(10.0, 10.0 + k as f32 * CELL_PX.y);
            let row = crate::chat::LINES + LABELS + k;
            put_line(&mut text, row, line, 1.0, corner.to_array());
        }
        text
    }

    /// Show a translucent placement preview, or none.
    /// Whether the ghost's piece fits where it is: drawn green if so,
    /// red if not.
    pub fn set_ghost_fits(&mut self, fits: bool) {
        self.ghost_fits = fits;
    }

    pub fn set_ghost(&mut self, ghost: Option<(SectionPos, &SectionMesh)>) {
        self.ghost = ghost.map(|(pos, mesh)| (pos, self.gpu_section(mesh)));
        if self.ghost.is_none() {
            self.ghost_turn = None;
        }
    }

    /// The ghost was just turned by `turn` about `pivot`: draw it turning
    /// there from where it was.
    pub fn turn_ghost(&mut self, pivot: DVec3, turn: DQuat) {
        // From wherever it's drawn now, if it was still turning.
        let now = self.ghost_rot().unwrap_or(DQuat::IDENTITY);
        self.ghost_turn = Some((pivot, (turn.inverse() * now).normalize(), 0.0));
    }

    /// How the ghost is turned now, back from where it's going.
    fn ghost_rot(&self) -> Option<DQuat> {
        let (_, from, t) = self.ghost_turn?;
        let k = (t / GHOST_TURN).min(1.0);
        let k = k * k * (3.0 - 2.0 * k);
        Some(from.slerp(DQuat::IDENTITY, k))
    }

    /// The mesh drawn for each other player.
    /// Water: seconds since the start (for waves), ripples (where, age in
    /// seconds, strength) and whether the camera is under water.
    pub fn set_water(&mut self, time: f64, ripples: Vec<(DVec3, f32, f32)>, inside: Option<Fluid>) {
        self.water = (time, ripples, inside);
    }

    /// The columns whose bricks are all here: far terrain stands in for the
    /// others.
    pub fn set_whole(&mut self, whole: &Set<superbrick_common::layer::Slab>) {
        self.whole.clone_from(whole);
    }

    /// The layers drawn in full detail round the camera.
    pub fn set_detail(&mut self, detail: crate::terrain::Detail) {
        self.detail = detail;
    }

    /// The swell, its phases taken at the camera (x, z) at `secs` on the
    /// weather clock.
    /// (`warmth`: how warm the water looks, `biome::water_warmth`.)
    pub fn set_swell(
        &mut self,
        sea: &superbrick_worldgen::swell::Sea,
        (x, z): (f64, f64),
        secs: f64,
        warmth: f64,
    ) {
        self.warmth = warmth as f32;
        let ph = sea.phases(x, z, secs);
        self.swell = std::array::from_fn(|i| {
            [
                sea.k[i].0 as f32,
                sea.k[i].1 as f32,
                sea.amp[i] as f32,
                ph[i] as f32,
            ]
        });
    }

    /// Wakes and splashes: the patch's corner (world x and z) and, if
    /// they changed, its cells (`Patch::texels`); or no patch.
    pub fn set_waves(&mut self, waves: Option<crate::water::WaveDraw<'_>>) {
        self.waves = waves.map(|w| w.0);
        if let Some((_, Some(cells))) = waves {
            self.queue
                .write_buffer(&self.wave_cells, 0, bytemuck::cast_slice(cells));
        }
    }

    /// The rivers' current grid: its first point (world x and z) and, if
    /// they changed, its texels (`water::Currents`); or none.
    pub fn set_currents(&mut self, currents: Option<crate::water::WaveDraw<'_>>) {
        self.currents = currents.map(|c| c.0);
        if let Some((_, Some(texels))) = currents {
            self.queue.write_buffer(
                &self.wave_cells,
                WAVE_TEXELS as u64 * 16,
                bytemuck::cast_slice(texels),
            );
        }
    }

    /// The hotbar's bricks, one per slot: a mesh with the middle and size
    /// of its bounds.
    pub fn set_hotbar(&mut self, slots: &[Option<(SectionMesh, Vec3, Vec3)>]) {
        self.hotbar = slots
            .iter()
            .map(|s| {
                s.as_ref()
                    .map(|(mesh, mid, size)| (self.gpu_section(mesh), *mid, *size))
            })
            .collect();
    }

    /// Flat rectangles to draw over the frame (a menu), in pixels.
    pub fn set_ui(&mut self, rects: &[crate::ui::UiRect]) {
        self.ui.set(rects);
    }

    /// Bricks to show in a menu, like the hotbar's; placed by
    /// `set_icon_places`, one place each.
    pub fn set_icons(&mut self, icons: &[Option<(SectionMesh, Vec3, Vec3)>]) {
        self.icons = icons
            .iter()
            .map(|s| {
                s.as_ref()
                    .map(|(mesh, mid, size)| (self.gpu_section(mesh), *mid, *size))
            })
            .collect();
    }

    /// Where each icon goes: the middle of its cell in window pixels (y
    /// down), the cell's size, and a turn (radians) about the vertical.
    pub fn set_icon_places(&mut self, places: Vec<(Vec2, f32, f32)>) {
        self.icon_places = places;
    }

    /// The window's size in pixels.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.config.width as f32, self.config.height as f32)
    }

    /// The bricks drawn over the frame, in the order of `hud_view`'s
    /// offsets: the hotbar's, then the menu's icons.
    fn hud_meshes(&self) -> Vec<&GpuSection> {
        let hotbar = self
            .hotbar
            .iter()
            .flatten()
            .filter(|_| self.hud.is_some())
            .map(|(g, _, _)| g);
        let icons = self
            .icons
            .iter()
            .zip(&self.icon_places)
            .filter_map(|(icon, _)| Some(&icon.as_ref()?.0));
        hotbar.chain(icons).collect()
    }

    /// The meshes figures are put together from (`avatar::parts`).
    pub fn set_figure_parts(&mut self, parts: &[SectionMesh]) {
        self.figure_parts = parts.iter().map(|m| self.gpu_section(m)).collect();
    }

    /// The parts to draw this frame: which, where, and turned how.
    pub fn set_figures(&mut self, parts: impl IntoIterator<Item = Placed>) {
        self.figures.clear();
        self.figures.extend(parts);
        self.figures.sort_by_key(|f| f.0);
    }

    /// Whose feet push plants aside this frame, and how hard (0 to 1). Those
    /// past the nearest `MAX_WALKERS` don't.
    pub fn set_walkers(&mut self, walkers: Vec<(DVec3, f32)>) {
        self.walkers = walkers;
    }

    fn gpu_section(&self, mesh: &SectionMesh) -> GpuSection {
        self.gpu_section_in(mesh, false)
    }

    /// The same, and if it's `roofed`, a way to draw it as under a roof.
    fn gpu_section_in(&self, mesh: &SectionMesh, roofed: bool) -> GpuSection {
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
                layout: &self.section_layout,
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
                        resource: wgpu::BindingResource::Sampler(&self.light_sampler),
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

    /// Save the next rendered frame as a PNG (native only).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn capture_next_frame(&mut self, path: std::path::PathBuf) {
        self.capture = Some(path);
    }

    pub fn remove_section(&mut self, pos: SectionPos) {
        self.sections.remove(&pos);
        self.turners.remove(&pos);
    }

    /// Show the rotation gizmo, or none.
    pub fn set_gizmo(&mut self, gizmo: Option<(SectionPos, &SectionMesh)>) {
        self.gizmo = gizmo.map(|(pos, mesh)| (pos, self.gpu_section(mesh)));
    }

    /// Section `pos`'s turning parts, drawn on their own.
    pub fn set_turners(&mut self, pos: SectionPos, turners: Vec<crate::mesh::Turner>) {
        let gpu: Vec<_> = turners
            .into_iter()
            .filter(|t| !t.mesh.is_empty())
            .map(|t| (t.at, t.pivot, t.axis, self.gpu_section(&t.mesh)))
            .collect();
        if gpu.is_empty() {
            self.turners.remove(&pos);
        } else {
            self.turners.insert(pos, gpu);
        }
    }

    /// Turn the turning parts on by `dt` seconds at `spins` (radians per
    /// second, by brick position).
    pub fn turn(&mut self, dt: f64, spins: &Map<I64Vec3, f32>) {
        for (&p, &w) in spins {
            let a = self.turned.entry(p).or_default();
            *a = (*a + w as f64 * dt).rem_euclid(std::f64::consts::TAU);
        }
        // Those stopped stay where they stopped, while they're near.
        if self.turned.len() > spins.len() + 4096 {
            self.turned.retain(|p, _| spins.contains_key(p));
        }
    }

    pub fn add_construct(
        &mut self,
        id: u32,
        centre: DVec3,
        meshes: &[(SectionPos, SectionMesh)],
        turners: &[crate::mesh::Turner],
    ) {
        let gpu = meshes
            .iter()
            .filter(|(_, m)| !m.is_empty())
            .map(|(p, m)| (*p, self.gpu_section(m)))
            .collect();
        // Meshed again (its pipes lit or dark): it carries on from where
        // it's drawn, its turning parts from how far they've turned.
        let old = self.constructs.remove(&id);
        let parts: Vec<Part> = turners
            .iter()
            .filter(|t| !t.mesh.is_empty())
            .map(|t| Part {
                origin: SectionPos::containing(t.at).origin().as_dvec3(),
                pivot: t.pivot,
                axis: t.axis,
                wheel: t.wheel,
                spin: t.spin,
                still: f32::MAX,
                follows: None,
                angle: 0.0,
                mesh: self.gpu_section(&t.mesh),
            })
            .collect();
        let mut parts = parts;
        let lines: Vec<_> = parts
            .iter()
            .zip(turners.iter().filter(|t| !t.mesh.is_empty()))
            .map(|(p, t)| (t.train, p.wheel.is_some(), p.spin.is_some()))
            .collect();
        for (p, f) in parts.iter_mut().zip(followers(&lines)) {
            p.follows = f;
        }
        let (glide, parts) = match old {
            Some((glide, _, before)) => {
                let mut parts = parts;
                for p in &mut parts {
                    if let Some(b) = before
                        .iter()
                        .find(|b| b.pivot == p.pivot && b.axis == p.axis)
                    {
                        p.angle = b.angle;
                        p.still = b.still;
                    }
                }
                (glide, parts)
            }
            None => (Glide::new(centre), parts),
        };
        self.constructs.insert(id, (glide, gpu, parts));
    }

    /// Glide construct `id` into place where it's set down, over `span`
    /// seconds, easing in and out.
    pub fn settle_construct(&mut self, id: u32, offset: DVec3, rot: DQuat, span: f64) {
        if let Some(c) = self.constructs.get_mut(&id) {
            c.0.glide(offset, rot, span, true);
        }
    }

    pub fn move_construct(&mut self, id: u32, offset: DVec3, rot: DQuat) {
        if let Some(c) = self.constructs.get_mut(&id) {
            c.0.retarget(offset, rot);
        }
    }

    /// Every construct's id, and how far from where it was built and how
    /// turned it's drawn now.
    pub fn constructs_drawn(&self) -> impl Iterator<Item = (u32, DVec3, DQuat)> {
        self.constructs.iter().map(|(&id, (glide, ..))| {
            let (at, rot) = glide.place(glide.centre);
            (id, at - glide.centre, rot)
        })
    }

    /// Every construct's id and where its centre is drawn now.
    pub fn construct_centres(&self) -> Vec<(u32, DVec3)> {
        self.constructs
            .iter()
            .map(|(&id, (glide, ..))| (id, glide.place(glide.centre).0))
            .collect()
    }

    /// Where a point of construct `id` is drawn now, given relative to its
    /// centre in its own frame, and how the construct is turned.
    pub fn construct_point(&self, id: u32, local: DVec3) -> Option<(DVec3, DQuat)> {
        let (glide, ..) = self.constructs.get(&id)?;
        Some(glide.place(glide.centre + local))
    }

    /// Move falling constructs on toward their latest server offsets.
    pub fn advance(&mut self, dt: f32) {
        if let Some(turn) = &mut self.ghost_turn {
            turn.2 += dt as f64;
            if turn.2 >= GHOST_TURN {
                self.ghost_turn = None;
            }
        }
        for (glide, _, parts) in self.constructs.values_mut() {
            let before: Vec<DVec3> = parts.iter().map(|p| glide.place(p.pivot).0).collect();
            glide.advance(dt as f64);
            let rot = glide.now().1;
            // A wheel turns as far as it rolls: its rim's speed where it
            // meets the ground is the speed it moves along.
            for (p, from) in parts.iter_mut().zip(before) {
                let moved = glide.place(p.pivot).0 - from;
                if let Some(r) = p.wheel {
                    p.angle += roll(moved, rot * p.axis, r);
                }
                // A propeller turns while its construct is moving (or
                // hanging in the air, never quite still), and a moment
                // after.
                if let Some(w) = p.spin {
                    p.still = if moved.length() > 1e-3 {
                        0.0
                    } else {
                        p.still + dt
                    };
                    if p.still < 1.0 {
                        p.angle += (w * dt) as f64;
                    }
                }
            }
            // Axles, shafts and gears turn with the wheel they're geared to.
            for k in 0..parts.len() {
                if let Some((j, by)) = parts[k].follows {
                    parts[k].angle = (by * parts[j].angle).rem_euclid(std::f64::consts::TAU);
                }
            }
        }
    }

    pub fn remove_construct(&mut self, id: u32) {
        self.constructs.remove(&id);
        self.moorings.remove(&id);
    }

    /// Construct `id`'s tied up with `ropes`, and no others.
    pub fn moor_construct(&mut self, id: u32, ropes: Vec<Mooring>) {
        if ropes.is_empty() {
            self.moorings.remove(&id);
        } else {
            self.moorings.insert(id, ropes);
        }
    }

    /// The mooring ropes near `eye`, and where their two ends are drawn now
    /// (and how the construct's end is turned).
    fn moored_near(&self, eye: DVec3) -> impl Iterator<Item = (&Mooring, DVec3, (DVec3, DQuat))> {
        self.moorings
            .iter()
            .filter_map(|(id, ropes)| Some((&self.constructs.get(id)?.0, ropes)))
            .flat_map(|(glide, ropes)| {
                ropes.iter().map(|m| {
                    let b = glide.place(m.rope.b().as_dvec3());
                    (m, m.rope.a().as_dvec3(), b)
                })
            })
            .filter(move |(_, a, _)| a.distance(eye) < ROPES_SEEN)
    }

    /// Where each mooring rope near `eye` is tied up, and the space it's in
    /// (with room to swing).
    pub fn ropes_near(&self, eye: DVec3) -> Vec<(RopeKey, WorldBox)> {
        const SWING: f64 = 12.0;
        self.moored_near(eye)
            .map(|(m, a, (b, _))| {
                let space = WorldBox {
                    min: (a.min(b) - SWING).floor().as_i64vec3(),
                    max: (a.max(b) + SWING).ceil().as_i64vec3(),
                };
                ((m.rope.a(), m.rope.b()), space)
            })
            .collect()
    }

    /// The bricks that are in the way of the mooring ropes about.
    pub fn set_posts(&mut self, posts: Map<RopeKey, Vec<WorldBox>>) {
        self.posts = posts;
    }

    /// Mesh the mooring ropes near `eye` as they hang now.
    fn hang_ropes(&mut self, eye: DVec3) {
        let origin = eye.floor();
        let mut mesh = SectionMesh::default();
        for (m, a, (b, _)) in self.moored_near(eye) {
            let (a, b) = ((a - origin).as_vec3(), (b - origin).as_vec3());
            let posts: Vec<_> = (self
                .posts
                .get(&(m.rope.a(), m.rope.b()))
                .into_iter()
                .flatten())
            .map(|p| {
                let near = |v: glam::I64Vec3| (v.as_dvec3() - origin).as_vec3();
                (near(p.min), near(p.max))
            })
            .collect();
            crate::cables::mesh_mooring(&mut mesh.cables, m, a, b, &posts);
        }
        self.hanging = (!mesh.cables.is_empty()).then(|| (origin, self.gpu_section(&mesh)));
        if self.hanging.is_some() && self.coil.is_none() {
            let coil = SectionMesh {
                cables: crate::cables::mooring_coil(),
                ..Default::default()
            };
            self.coil = Some(self.gpu_section(&coil));
        }
    }

    pub fn upload_lod(&mut self, key: LodKey, lod: &LodMesh) {
        self.far_lights.upload(&self.device, key, &lod.lights);
        let mut gpu = self.gpu_section_in(
            &lod.mesh,
            key.layer == superbrick_common::layer::Layer::Hell,
        );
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
        self.lods.insert(key, (lod.origin, lod.scale, gpu, extent));
    }

    /// The weather to draw, and how much it thickens the fog.
    pub fn set_weather(&mut self, view: crate::weather::View, fog_scale: f32) {
        self.sky_gpu.upload(&self.queue, &view);
        if let Some((origin, _)) = &view.roofs {
            self.roofs_origin = *origin;
        }
        self.weather = Some(view);
        self.fog_scale = fog_scale;
    }

    /// The nearest crater full of melt, for the hot air over it.
    pub fn set_crater(&mut self, crater: Option<(DVec3, f32)>) {
        self.crater = crater;
    }

    /// Draw bits of broken bricks at `origin`, or none.
    pub fn set_particles(&mut self, particles: Option<(DVec3, &SectionMesh)>) {
        self.particles = particles.map(|(origin, mesh)| (origin, self.gpu_section(mesh)));
    }

    pub fn remove_lod(&mut self, key: LodKey) {
        self.lods.remove(&key);
        self.far_lights.remove(key);
    }

    /// Sections, quads and studs currently on the GPU.
    pub fn stats(&self) -> (usize, u64, u64) {
        let quads = self
            .sections
            .values()
            .chain(self.lods.values().map(|(_, _, g, _)| g))
            .map(|s| s.quads as u64)
            .sum();
        let studs = self.sections.values().map(|s| s.studs as u64).sum();
        (self.sections.len(), quads, studs)
    }

    pub fn render(&mut self, camera: &Camera, sky: crate::sky::Sky) {
        let fade = crate::lod::fade();
        let stud_fade = if self.light {
            LIGHT_STUD_FADE
        } else {
            STUD_FADE
        };
        self.hang_ropes(camera.pos);
        let aspect = self.config.width as f32 / self.config.height as f32;
        let (sun, mut colour) = (sky.sun, sky.colour);
        let above_water = sky.colour;
        let inside = self.water.2;
        let underwater = inside.is_some();
        let (above, below) = realms::depth(camera.pos.y);
        // Under water, the world fades into murky blue close by.
        let fog_density = match inside {
            Some(Fluid::Water) => {
                colour = WATER_FOG * (0.25 + 0.75 * sky.ambient);
                UNDERWATER_FOG
            }
            Some(Fluid::Lava) => {
                colour = LAVA_FOG;
                IN_LAVA_FOG
            }
            Some(Fluid::Aether) => {
                colour = AETHER_FOG;
                IN_AETHER_FOG
            }
            None => FOG_DENSITY * self.fog_scale,
        };
        let globals_view_proj = camera.view_proj(aspect);
        // The shadow map turns with the sun only in steps: every turn moves
        // the texel grid it's snapped to, and turning a little each frame
        // makes shadow edges jitter by a texel.
        let turned = self.shadow_sun.angle_between(sun);
        // The first frame's angle is NaN (from zero): take the sun then too.
        if turned.is_nan() || turned > SHADOW_SUN_STEP {
            self.shadow_sun = sun;
        }
        let shadow_proj = shadow_proj(camera.pos, self.shadow_sun);
        // More of it when it's wet.
        let rain_mist = 1.0 + self.weather.as_ref().map_or(0.0, |w| w.here[1]);
        let text = self.text_with_labels(camera, globals_view_proj);
        let globals = Globals {
            view_proj: globals_view_proj.to_cols_array_2d(),
            shadow_proj: shadow_proj.to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, sky.ambient],
            sky: [colour.x, colour.y, colour.z, fog_density],
            stud_fade: [stud_fade[0], stud_fade[1], 0.0, 0.0],
            screen: [
                self.config.width as f32,
                self.config.height as f32,
                if self.crosshair { 0.0 } else { 1.0 },
                if self.ghost_fits { 0.0 } else { 1.0 },
            ],
            hud: self.hud.map_or([0.0; 4], |h| {
                [
                    h.selected as f32,
                    h.colour as f32,
                    h.slots.len() as f32,
                    // 4: the bricks are drawn in 3D, not as footprints.
                    (0..4)
                        .find(|&y| superbrick_common::orientation::Orientation::yaw(y) == h.orient)
                        .unwrap_or(0) as f32
                        + if self.hotbar.is_empty() { 0.0 } else { 4.0 },
                ]
            }),
            inv_view_proj: globals_view_proj.inverse().to_cols_array_2d(),
            sun_dir: [sky.dir.x, sky.dir.y, sky.dir.z, sky.angle],
            font: self.font,
            text: text.0,
            text_lines: text.1,
            water: {
                let wrap = |v: f64| v.rem_euclid(WAVE_PERIOD) as f32;
                [
                    self.water.0.rem_euclid(1000.0) as f32,
                    wrap(camera.pos.x),
                    wrap(camera.pos.z),
                    underwater as u8 as f32,
                ]
            },
            refract: [1.0, camera.pos.y.rem_euclid(WAVE_PERIOD) as f32, GLOW, 0.0],
            lod_fade: [fade.0 as f32, fade.1 as f32, 1.0, self.warmth],
            weather: [0.0; 4],
            over: above_water.extend(0.0).to_array(),
            cloud_cam: [0.0; 4],
            grid: [0.0; 4],
            cells: [[0.0; 4]; crate::weather::GRID * crate::weather::GRID],
            precip: [0.0; 4],
            fall: [0.0; 4],
            roofs: [0.0; 4],
            swell: self.swell,
            waves: match self.waves {
                Some((x, z)) => [
                    (x - camera.pos.x) as f32,
                    (z - camera.pos.z) as f32,
                    superbrick_worldgen::waves::CELL as f32,
                    1.0,
                ],
                None => [0.0; 4],
            },
            shore: [
                (superbrick_worldgen::SEA_LEVEL as f64 - camera.pos.y) as f32,
                mist(sky.dir.y, camera.pos.y) * (1.0 - above - below) * rain_mist,
                (realms::lava_level(camera.pos.y) as f64 - camera.pos.y) as f32,
                0.0,
            ],
            realm: [above, below, 0.0, 0.0],
            walkers: std::array::from_fn(|i| match self.walkers.get(i) {
                Some(&(at, hard)) => {
                    let p = (at - camera.pos).as_vec3();
                    [p.x, p.y, p.z, hard]
                }
                None => [0.0; 4],
            }),
            sunset: sky.light.extend(sky.dusk).to_array(),
            moon: sky
                .moon
                .extend(0.5 - 0.5 * sky.dir.dot(sky.moon))
                .to_array(),
            wet: [0.0; 4],
            crater: self.crater.map_or([0.0; 4], |(at, radius)| {
                let p = (at - camera.pos).as_vec3();
                [p.x, p.y, p.z, radius]
            }),
            currents: match self.currents {
                Some((x, z)) => [
                    (x - camera.pos.x) as f32,
                    (z - camera.pos.z) as f32,
                    crate::water::CURRENT_CELL as f32,
                    1.0,
                ],
                None => [0.0; 4],
            },

            ripples: {
                let mut out = [[0.0; 4]; MAX_RIPPLES];
                for (o, (at, age, strength)) in out.iter_mut().zip(&self.water.1) {
                    let rel = *at - camera.pos;
                    *o = [rel.x as f32, rel.z as f32, *age, *strength];
                }
                out
            },
            slots: {
                let mut slots = [[0.0; 4]; crate::build::CELLS];
                if let Some(h) = &self.hud {
                    for (out, &(x, z, plate, slope)) in slots.iter_mut().zip(&h.slots) {
                        *out = [x as f32, z as f32, plate as u8 as f32, slope as u8 as f32];
                    }
                }
                slots
            },
        };
        let mut globals = globals;
        if let Some(w) = &self.weather {
            self.weather_globals(&mut globals, w, camera.pos);
            let suns = (sun, sky.dir);
            self.clouds
                .upload(&self.queue, w, camera.pos, globals_view_proj, suns);
        }
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let (hud_globals, hud_offsets) = self.hud_view(&globals);
        self.queue
            .write_buffer(&self.hud_globals, 0, bytemuck::bytes_of(&hud_globals));

        // Offsets are computed in f64 so they're exact before the cast.
        // Nearest first: what's behind them (all the caves over and under the
        // depths, say) needn't be shaded only to be drawn over.
        let mut draws: Vec<_> = self.sections.iter().collect();
        let far = |p: &SectionPos| {
            let mid = p.origin().as_dvec3() + SECTION_SIZE as f64 / 2.0;
            mid.distance_squared(camera.pos)
        };
        draws.sort_by_cached_key(|(p, _)| far(p) as i64);
        // After the sections come the ghost's offset, then the avatars'.
        let ghost_at = draws.len() as u32;
        let avatars_at = ghost_at + self.ghost.is_some() as u32;
        let avatars = &self.figures[..];
        // (Full detail hides it near by, once it's here.)
        let lod_mark = |key: &LodKey| match key.level {
            _ if !self.detail[key.layer as usize] => None,
            1 if !(self.whole).contains(&(key.layer, glam::IVec2::new(key.x, key.z))) => {
                Some(STAND_IN_MARK)
            }
            _ => Some(LOD_MARK),
        };
        let (lod_keys, lods): (Vec<_>, Vec<_>) = (self.lods.iter())
            .filter(|(k, _)| {
                k.level > 1
                    || lod_mark(k) != Some(LOD_MARK)
                    || !crate::lod::hidden(glam::IVec2::new(k.x, k.z), camera.pos)
            })
            .unzip();
        let lods_at = avatars_at + avatars.len() as u32;
        let turned = &self.turned;
        let moving: Vec<((DVec3, DQuat), &GpuSection)> = self
            .constructs
            .values()
            .flat_map(|(glide, sections, parts)| {
                sections
                    .iter()
                    .map(move |(p, g)| (glide.place(p.origin().as_dvec3()), g))
                    .chain(parts.iter().map(move |p| {
                        let (at, rot) = glide.place(p.pivot);
                        let rot = rot * DQuat::from_axis_angle(p.axis, p.angle);
                        ((at + rot * (p.origin - p.pivot), rot), &p.mesh)
                    }))
            })
            .chain(self.turners.iter().flat_map(|(pos, ts)| {
                let origin = pos.origin().as_dvec3();
                ts.iter().map(move |(at, pivot, axis, g)| {
                    let rot = DQuat::from_axis_angle(*axis, turned.get(at).copied().unwrap_or(0.0));
                    ((*pivot + rot * (origin - *pivot), rot), g)
                })
            }))
            .collect();
        let mut moving = moving;
        if let (Some((origin, g)), Some(coil)) = (&self.hanging, &self.coil) {
            moving.push(((*origin, DQuat::IDENTITY), g));
            for (_, a, b) in self.moored_near(camera.pos) {
                moving.push(((a, DQuat::IDENTITY), coil));
                moving.push((b, coil));
            }
        }
        // Those that cast shadows: all but the gizmo, last.
        let casting = moving.len();
        if let Some((pos, g)) = &self.gizmo {
            // Turning with the ghost it's round.
            let origin = pos.origin().as_dvec3();
            let at = match (self.ghost_turn, self.ghost_rot()) {
                (Some((pivot, ..)), Some(r)) => (pivot + r * (origin - pivot), r),
                _ => (origin, DQuat::IDENTITY),
            };
            moving.push((at, g));
        }
        let particles_at = lods_at + lods.len() as u32;
        let moving_at = particles_at + self.particles.is_some() as u32;
        let still = DQuat::IDENTITY;
        let mut offsets: Vec<[f32; 8]> = draws
            .iter()
            .map(|(pos, _)| (pos.origin().as_dvec3(), 1.0, still))
            .chain(self.ghost.as_ref().map(|(pos, _)| {
                let origin = pos.origin().as_dvec3();
                match (self.ghost_turn, self.ghost_rot()) {
                    (Some((pivot, ..)), Some(r)) => (pivot + r * (origin - pivot), 1.0, r),
                    _ => (origin, 1.0, still),
                }
            }))
            .chain(
                avatars
                    .iter()
                    .map(|&(_, a, size, rot)| (a, size * crate::avatar::SCALE, rot)),
            )
            .chain(
                lods.iter()
                    .map(|(origin, scale, _, _)| (*origin, *scale, still)),
            )
            .chain(
                self.particles
                    .as_ref()
                    .map(|(origin, _)| (*origin, crate::particles::SCALE, still)),
            )
            .chain(moving.iter().map(|((origin, rot), _)| (*origin, 1.0, *rot)))
            .map(|(origin, scale, rot)| {
                let o = origin - camera.pos;
                let q = rot.as_quat();
                [
                    o.x as f32, o.y as f32, o.z as f32, scale, q.x, q.y, q.z, q.w,
                ]
            })
            .chain(hud_offsets.iter().copied())
            .collect();
        let hotbar_at = (offsets.len() - hud_offsets.len()) as u32;
        for o in &mut offsets[..draws.len()] {
            o[7] = SECTION_MARK;
        }
        // (A layer too far up or down has no full detail to give way to.)
        for (o, key) in offsets[lods_at as usize..].iter_mut().zip(&lod_keys) {
            if let Some(mark) = lod_mark(key) {
                o[7] = mark;
            }
        }
        // Sections that may have studs within the fade distance: nearest
        // point of the section's box (studs may overhang by a brick).
        let stud_reach = stud_fade[1] as f64 + MAX_BRICK_EXTENT as f64;
        let distance = |o: &[f32; 8]| {
            let size = SECTION_SIZE as f64;
            let d = glam::DVec3::new(o[0] as f64, o[1] as f64, o[2] as f64);
            let nearest = (-d).clamp(glam::DVec3::ZERO, glam::DVec3::splat(size));
            (d + nearest).length()
        };
        let near_studs = |o: &[f32; 8]| distance(o) < stud_reach;
        // Bricks reach up to their largest size past their section.
        let frustum = Frustum::new(globals_view_proj);
        // And the sea's waves over it.
        let waves = Vec3::Y * self.swell.iter().map(|w| w[2]).sum::<f32>();
        let section_seen = |o: &[f32; 8]| {
            let min = Vec3::new(o[0], o[1], o[2]);
            let size = (SECTION_SIZE + MAX_BRICK_EXTENT) as f32;
            frustum.sees(min - waves, min + Vec3::splat(size) + waves)
        };
        if offsets.len() > self.offsets_cap {
            self.offsets_cap = offsets.len().next_power_of_two();
            self.offsets = create_offsets(&self.device, self.offsets_cap);
            self.globals_bind = create_globals_bind(
                &self.device,
                &self.globals_layout,
                &self.globals,
                &self.colours,
                &self.offsets,
                &self.wave_cells,
            );
            self.hud_bind = create_globals_bind(
                &self.device,
                &self.globals_layout,
                &self.hud_globals,
                &self.colours,
                &self.offsets,
                &self.wave_cells,
            );
        }
        if !offsets.is_empty() {
            self.queue
                .write_buffer(&self.offsets, 0, bytemuck::cast_slice(&offsets));
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            other => {
                log::warn!("skipping frame: {other:?}");
                return;
            }
        };
        let view = self.scene.create_view(&Default::default());

        let most = self.most_faces.get();
        if most > self.corners.faces {
            self.corners = Corners::new(&self.device, most.next_power_of_two());
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut times = self.times.take();
        {
            // The sun's shadow map: everything near enough to cast into it.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: times.as_mut().and_then(|t| t.pass("shadow")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            self.corners.bind(&mut pass);
            let shadow_frustum = Frustum::new(shadow_proj);
            // (In the depths there's no sun.)
            let sunlit = sun != Vec3::ZERO;
            let casts = |o: &[f32; 8], size: f32| {
                let min = Vec3::new(o[0], o[1], o[2]);
                shadow_frustum.sees(min, min + Vec3::splat(size))
            };
            let size = (SECTION_SIZE + MAX_BRICK_EXTENT) as f32;
            for (i, (_, section)) in draws.iter().enumerate() {
                if section.quads == 0 || !sunlit || !casts(&offsets[i], size) {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let i = i as u32;
                draw_faces(&mut pass, 0..section.quads, i..i + 1);
            }
            for (i, (_, g)) in moving[..casting].iter().enumerate() {
                pass.set_bind_group(1, &g.bind, &[]);
                let i = moving_at + i as u32;
                draw_faces(&mut pass, 0..g.quads, i..i + 1);
            }
            pass.set_pipeline(&self.free_shadow);
            for (i, (_, section)) in draws.iter().enumerate() {
                let n = section.free_within(&offsets[i], GRASS_SHADOWS);
                if n == 0 || !sunlit || !casts(&offsets[i], size) {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let i = i as u32;
                draw_faces(&mut pass, 0..n, i..i + 1);
            }
            // (Sorted, so all of a part are drawn in one go.)
            let mut i = avatars_at;
            for same in avatars.chunk_by(|a, b| a.0 == b.0) {
                let part = &self.figure_parts[same[0].0];
                pass.set_bind_group(1, &part.bind, &[]);
                draw_faces(&mut pass, 0..part.free, i..i + same.len() as u32);
                i += same.len() as u32;
            }
            for (i, (_, g)) in moving[..casting].iter().enumerate() {
                if g.free + g.grass_free > 0 {
                    pass.set_bind_group(1, &g.bind, &[]);
                    let i = moving_at + i as u32;
                    draw_faces(&mut pass, 0..g.free + g.grass_free, i..i + 1);
                }
            }
            pass.set_pipeline(&self.cable_shadow);
            for (i, (_, section)) in draws.iter().enumerate() {
                if section.cables == 0 || !casts(&offsets[i], size) {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let i = i as u32;
                pass.draw(0..section.cables, i..i + 1);
            }
            for (i, (_, g)) in moving[..casting].iter().enumerate() {
                if g.cables > 0 {
                    pass.set_bind_group(1, &g.bind, &[]);
                    let i = moving_at + i as u32;
                    pass.draw(0..g.cables, i..i + 1);
                }
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: colour.x as f64,
                            g: colour.y as f64,
                            b: colour.z as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: times.as_mut().and_then(|t| t.pass("main")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bind, &[]);
            self.corners.bind(&mut pass);
            if !underwater {
                pass.set_pipeline(&self.sky);
                pass.draw(0..3, 0..1);
            }
            pass.set_pipeline(&self.terrain);
            pass.set_bind_group(2, &self.shadow_bind, &[]);
            for (i, (_, section)) in draws.iter().enumerate() {
                if !section_seen(&offsets[i]) {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let min = Vec3::from_slice(&offsets[i][..3]);
                let size = (SECTION_SIZE + MAX_BRICK_EXTENT) as f32;
                let i = i as u32;
                for run in section.facing(min, min + size) {
                    draw_faces(&mut pass, run, i..i + 1);
                }
            }
            let mut near_first: Vec<usize> = (0..lods.len()).collect();
            near_first.sort_by_cached_key(|&i| {
                let (origin, _, _, extent) = lods[i];
                let off = (*origin + *extent / 2.0 - camera.pos) * DVec3::new(1.0, 0.0, 1.0);
                off.length() as i64
            });
            for i in near_first {
                let (_, _, lod, extent) = lods[i];
                let o = &offsets[lods_at as usize + i];
                let min = Vec3::new(o[0], o[1], o[2]);
                if !frustum.sees(min - waves, min + extent.as_vec3() + waves) {
                    continue;
                }
                pass.set_bind_group(1, lod.bind_from(camera.pos.y), &[]);
                let i = lods_at + i as u32;
                for run in lod.facing(min, min + extent.as_vec3()) {
                    draw_faces(&mut pass, run, i..i + 1);
                }
            }

            if let Some((_, bits)) = &self.particles {
                pass.set_bind_group(1, &bits.bind, &[]);
                draw_faces(&mut pass, 0..bits.quads, particles_at..particles_at + 1);
            }
            for (i, (_, g)) in moving.iter().enumerate() {
                pass.set_bind_group(1, &g.bind, &[]);
                let i = moving_at + i as u32;
                draw_faces(&mut pass, 0..g.quads, i..i + 1);
            }
            pass.set_pipeline(&self.free);
            for (i, (_, section)) in draws.iter().enumerate() {
                let n = section.free_within(&offsets[i], GRASS_FADE[1].min(fade.1 as f32));
                if n == 0 || !section_seen(&offsets[i]) {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let i = i as u32;
                draw_faces(&mut pass, 0..n, i..i + 1);
            }
            // (Sorted, so all of a part are drawn in one go.)
            let mut i = avatars_at;
            for same in avatars.chunk_by(|a, b| a.0 == b.0) {
                let part = &self.figure_parts[same[0].0];
                pass.set_bind_group(1, &part.bind, &[]);
                draw_faces(&mut pass, 0..part.free, i..i + same.len() as u32);
                i += same.len() as u32;
            }
            for (i, (_, g)) in moving.iter().enumerate() {
                if g.free + g.grass_free > 0 {
                    pass.set_bind_group(1, &g.bind, &[]);
                    let i = moving_at + i as u32;
                    draw_faces(&mut pass, 0..g.free + g.grass_free, i..i + 1);
                }
            }
            // Cables hang past their section's bounds, so aren't culled by
            // them.
            pass.set_pipeline(&self.cable);
            for (i, (_, section)) in draws.iter().enumerate() {
                if section.cables == 0 {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let i = i as u32;
                pass.draw(0..section.cables, i..i + 1);
            }
            // And those strung on constructs, moving with them.
            for (i, (_, g)) in moving.iter().enumerate() {
                if g.cables > 0 {
                    pass.set_bind_group(1, &g.bind, &[]);
                    let i = moving_at + i as u32;
                    pass.draw(0..g.cables, i..i + 1);
                }
            }
            for close in [true, false] {
                let stud = if close {
                    pass.set_pipeline(&self.studs_close);
                    CLOSE_STUD
                } else {
                    pass.set_pipeline(&self.studs);
                    STUD
                };
                for (i, (_, section)) in draws.iter().enumerate() {
                    if section.studs == 0
                        || (distance(&offsets[i]) < STUDS_CLOSE) != close
                        || !near_studs(&offsets[i])
                        || !section_seen(&offsets[i])
                    {
                        continue;
                    }
                    pass.set_bind_group(1, &section.bind, &[]);
                    let first = (i as u32) << STUD_INDEX_BITS;
                    pass.draw_indexed(stud.clone(), 0, first..first + section.studs);
                }
            }
            for (i, (_, g)) in moving.iter().enumerate() {
                let i = moving_at + i as u32;
                if g.studs == 0 || !near_studs(&offsets[i as usize]) {
                    continue;
                }
                pass.set_bind_group(1, &g.bind, &[]);
                let first = i << STUD_INDEX_BITS;
                pass.draw_indexed(STUD, 0, first..first + g.studs);
            }
        }
        if !self.light {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ao"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.ao_found,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: times.as_mut().and_then(|t| t.pass("ao")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.ao);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_bind_group(1, &self.ao_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        if !self.light {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ao blend"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: times.as_mut().and_then(|t| t.pass("ao blend")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_bind_group(1, &self.ao_bind, &[]);
            pass.set_bind_group(2, &self.ao_found_bind, &[]);
            for pipeline in &self.ao_blend {
                pass.set_pipeline(pipeline);
                pass.draw(0..3, 0..1);
            }
        }
        let clouds = self.weather.is_some() && !underwater && below < 0.5;
        if clouds {
            self.clouds.draw(
                &mut encoder,
                &view,
                &self.globals_bind,
                &self.ao_bind,
                times.as_mut(),
            );
        }
        // The scene so far, for the water to bend and tint.
        let any_water = draws
            .iter()
            .enumerate()
            .any(|(i, (_, s))| s.clear_quads > 0 && section_seen(&offsets[i]));
        // Far terrain's with reflections: not from over the clouds, which
        // are drawn by now.
        let far_water: Vec<u32> = if !underwater && camera.pos.y < CLOUD_BASE {
            (0..lods.len() as u32)
                .filter(|&i| {
                    let (_, _, lod, extent) = lods[i as usize];
                    let o = &offsets[(lods_at + i) as usize];
                    let min = Vec3::new(o[0], o[1], o[2]);
                    lod.clear_quads > 0 && frustum.sees(min - waves, min + extent.as_vec3() + waves)
                })
                .collect()
        } else {
            Vec::new()
        };
        let any_water = any_water || !far_water.is_empty();
        // (Glass looks at how deep the scene is too.)
        let glass = |g: &GpuSection| g.glass_quads + g.glass_studs + g.glass_free > 0;
        let any_glass = moving.iter().any(|(_, g)| glass(g))
            || (draws.iter().enumerate()).any(|(i, (_, g))| glass(g) && section_seen(&offsets[i]));
        if any_water || any_glass {
            encoder.copy_texture_to_texture(
                self.depth.texture().as_image_copy(),
                self.water_depth.texture().as_image_copy(),
                self.depth.texture().size(),
            );
        }
        if any_water {
            encoder.copy_texture_to_texture(
                self.scene.as_image_copy(),
                self.scene_copy.as_image_copy(),
                wgpu::Extent3d {
                    width: self.config.width,
                    height: self.config.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        {
            // Water's surface, reading the opaque scene's depth (so what
            // it writes its own to is a copy).
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.water_near,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: NO_WATER as f64,
                                g: 1.0,
                                b: 0.0,
                                a: 0.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.water_depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if any_water || any_glass {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(0.0)
                        },
                        store: if any_glass {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: times.as_mut().and_then(|t| t.pass("water")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bind, &[]);
            self.corners.bind(&mut pass);
            pass.set_bind_group(2, &self.shadow_bind, &[]);
            pass.set_bind_group(3, &self.water_bind, &[]);
            pass.set_pipeline(&self.far_water_pipeline);
            for i in far_water {
                let lod = &lods[i as usize].2;
                pass.set_bind_group(1, lod.bind_from(camera.pos.y), &[]);
                let (from, i) = (lod.quads - lod.clear_quads, lods_at + i);
                draw_faces(&mut pass, from..lod.quads, i..i + 1);
            }
            pass.set_pipeline(&self.water_pipeline);
            for (i, (_, section)) in draws.iter().enumerate() {
                let water = section.clear_quads;
                if water == 0 || !section_seen(&offsets[i]) {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let (from, i) = (section.quads, i as u32);
                draw_faces(&mut pass, from..from + water, i..i + 1);
            }
        }
        if clouds && any_water {
            self.clouds.draw_over_water(
                &mut encoder,
                &view,
                &self.globals_bind,
                &self.ao_bind,
                times.as_mut(),
            );
        }
        // As it is now, for that and for crystal to bend.
        encoder.copy_texture_to_texture(
            self.scene.as_image_copy(),
            self.scene_copy.as_image_copy(),
            wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
        );
        // What's far off a little soft.
        if !underwater && self.far_blur && !self.light {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dof"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: times.as_mut().and_then(|t| t.pass("dof")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.dof);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_bind_group(1, &self.water_bind, &[]);
            pass.set_bind_group(3, &self.near_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        // The air over lava.
        let lava = below > 0.5
            || self.crater.is_some()
            || (draws.iter().enumerate()).any(|(i, (_, s))| s.lava && section_seen(&offsets[i]));
        if !underwater && lava && !self.light {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("heat"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: times.as_mut().and_then(|t| t.pass("heat")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.heat);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_bind_group(1, &self.water_bind, &[]);
            pass.set_bind_group(3, &self.near_bind, &[]);
            pass.draw(0..3, 0..1);
        }
        // (A cable's preview has no glow.)
        let glowing = (self.ghost.as_ref())
            .map(|(_, g)| g)
            .filter(|g| g.cables + g.glass_cables == 0);
        if let Some(ghost) = glowing {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glow mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.glow_mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: times.as_mut().and_then(|t| t.pass("glow mask")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bind, &[]);
            self.corners.bind(&mut pass);
            pass.set_bind_group(1, &ghost.bind, &[]);
            pass.set_bind_group(2, &self.shadow_bind, &[]);
            ghost.draw_all(&mut pass, ghost_at, [0, 1, 2].map(|k| &self.ghost_masks[k]));
        }
        // Glass (and crystal) of what's seen, in a pass.
        let see_through: Vec<(u32, &GpuSection)> = {
            let still = (draws.iter().enumerate())
                .filter(|&(i, _)| section_seen(&offsets[i]))
                .map(|(i, (_, g))| (i as u32, *g));
            let moved = (moving.iter().enumerate()).map(|(i, (_, g))| (moving_at + i as u32, *g));
            still.chain(moved).filter(|(_, g)| glass(g)).collect()
        };
        let draw_glass = |pass: &mut wgpu::RenderPass, with: &[wgpu::RenderPipeline; 3]| {
            let [quads, studs, free] = with;
            pass.set_pipeline(quads);
            for &(i, g) in see_through.iter().filter(|(_, g)| g.glass_quads > 0) {
                pass.set_bind_group(1, &g.bind, &[]);
                let from = g.quads + g.clear_quads;
                draw_faces(pass, from..from + g.glass_quads, i..i + 1);
            }
            pass.set_pipeline(studs);
            for &(i, g) in see_through.iter().filter(|(_, g)| g.glass_studs > 0) {
                if near_studs(&offsets[i as usize]) {
                    pass.set_bind_group(1, &g.bind, &[]);
                    let first = (i << STUD_INDEX_BITS) + g.studs + g.clear_studs;
                    pass.draw_indexed(STUD, 0, first..first + g.glass_studs);
                }
            }
            // What's round, and cut crystals.
            pass.set_pipeline(free);
            for &(i, g) in see_through.iter().filter(|(_, g)| g.glass_free > 0) {
                pass.set_bind_group(1, &g.bind, &[]);
                let all = g.all_free();
                draw_faces(pass, all - g.glass_free..all, i..i + 1);
            }
        };
        if any_glass {
            // Which glass is nearest, then crystal (solid as far as the rest
            // goes) and the glass behind that.
            for behind in [false, true] {
                let colour = [Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })];
                let label = if behind {
                    "glass behind"
                } else {
                    "glass depth"
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: if behind { &colour } else { &[] },
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: if behind {
                            &self.depth
                        } else {
                            &self.glass_depth
                        },
                        depth_ops: Some(wgpu::Operations {
                            load: if behind {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(0.0)
                            },
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: times.as_mut().and_then(|t| t.pass(label)),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &self.globals_bind, &[]);
                self.corners.bind(&mut pass);
                pass.set_bind_group(2, &self.shadow_bind, &[]);
                if behind {
                    pass.set_bind_group(3, &self.near_bind, &[]);
                    draw_glass(&mut pass, &self.crystals);
                    draw_glass(&mut pass, &self.glass[1]);
                } else {
                    draw_glass(&mut pass, &self.glass[0]);
                }
            }
            // As it is now, for the nearest to bend.
            encoder.copy_texture_to_texture(
                self.scene.as_image_copy(),
                self.scene_copy.as_image_copy(),
                self.scene.size(),
            );
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("see-through"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: times.as_mut().and_then(|t| t.pass("see-through")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bind, &[]);
            self.corners.bind(&mut pass);
            pass.set_bind_group(2, &self.shadow_bind, &[]);
            // (Water was drawn in its own pass, before this one.)
            // Glass, after water.
            pass.set_bind_group(3, &self.near_bind, &[]);
            if any_glass {
                draw_glass(&mut pass, &self.glass[2]);
            }
            // Fibres' glass, in the world and on constructs.
            pass.set_pipeline(&self.cable_glass);
            for (i, (_, section)) in draws.iter().enumerate() {
                if section.glass_cables == 0 {
                    continue;
                }
                pass.set_bind_group(1, &section.bind, &[]);
                let i = i as u32;
                pass.draw(
                    section.cables..section.cables + section.glass_cables,
                    i..i + 1,
                );
            }
            for (i, (_, g)) in moving.iter().enumerate() {
                if g.glass_cables > 0 {
                    pass.set_bind_group(1, &g.bind, &[]);
                    let i = moving_at + i as u32;
                    pass.draw(g.cables..g.cables + g.glass_cables, i..i + 1);
                }
            }
            if !underwater {
                self.clouds.bind_found(&mut pass);
                let keys = lod_keys.iter().enumerate();
                self.far_lights
                    .draw(&mut pass, keys.map(|(i, &k)| (lods_at + i as u32, k)));
                pass.set_bind_group(2, &self.shadow_bind, &[]);
            }
            if let Some(w) = self.weather.as_ref().filter(|_| !underwater) {
                self.sky_gpu.draw_bolts(&mut pass, w);
                self.sky_gpu.draw_precip(&mut pass, w);
            }
            if let Some((_, ghost)) = &self.ghost {
                let i = ghost_at;
                pass.set_bind_group(1, &ghost.bind, &[]);
                let pipelines = [&self.ghost_terrain, &self.free_ghost, &self.ghost_studs];
                ghost.draw_all(&mut pass, i, pipelines);
                pass.set_pipeline(&self.cable_ghost);
                pass.draw(0..ghost.cables + ghost.glass_cables, i..i + 1);
            }
            if glowing.is_some() {
                pass.set_pipeline(&self.glow);
                pass.set_bind_group(1, &self.glow_bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let saving = self.capture.is_some();
        #[cfg(target_arch = "wasm32")]
        let saving = false;
        let view = self.scene_copy.create_view(&Default::default());
        self.post
            .tone(&self.queue, &mut encoder, &view, saving, times.as_mut());
        // The overlay and menus over that, no brighter than white.
        if self.overlay_shown {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: times.as_mut().and_then(|t| t.pass("overlay")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_pipeline(&self.overlay);
            pass.draw(0..3, 0..1);
        }
        self.ui.draw(
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            Vec2::new(self.config.width as f32, self.config.height as f32),
        );
        let hud_meshes = self.hud_meshes();
        if !hud_meshes.is_empty() {
            // The hotbar's bricks (and a menu's), over everything, in their
            // own depth.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hotbar"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: times.as_mut().and_then(|t| t.pass("hotbar")),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.hud_bind, &[]);
            self.corners.bind(&mut pass);
            pass.set_bind_group(2, &self.shadow_bind, &[]);
            let slots: Vec<(u32, &GpuSection)> = hud_meshes
                .into_iter()
                .enumerate()
                .map(|(k, g)| (hotbar_at + k as u32, g))
                .collect();
            pass.set_pipeline(&self.terrain);
            for &(i, g) in &slots {
                pass.set_bind_group(1, &g.bind, &[]);
                let quads = g.quads + g.clear_quads + g.glass_quads;
                if quads > 0 {
                    draw_faces(&mut pass, 0..quads, i..i + 1);
                }
            }
            pass.set_pipeline(&self.free);
            for &(i, g) in slots.iter().filter(|(_, g)| g.all_free() > 0) {
                pass.set_bind_group(1, &g.bind, &[]);
                draw_faces(&mut pass, 0..g.all_free(), i..i + 1);
            }
            pass.set_pipeline(&self.studs);
            for &(i, g) in &slots {
                pass.set_bind_group(1, &g.bind, &[]);
                let studs = g.studs + g.clear_studs + g.glass_studs;
                let first = i << STUD_INDEX_BITS;
                if studs > 0 {
                    pass.draw_indexed(STUD, 0, first..first + studs);
                }
            }
        }
        self.post.present(&mut encoder, &frame.texture);
        if let Some(t) = &mut times {
            t.resolve(&mut encoder);
        }
        #[cfg(not(target_arch = "wasm32"))]
        match self.capture.take() {
            Some(path) => {
                if let Err(err) = self.save_frame(encoder, &path) {
                    log::error!("saving {}: {err:?}", path.display());
                }
            }
            None => {
                self.queue.submit([encoder.finish()]);
            }
        }
        #[cfg(target_arch = "wasm32")]
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        if let Some(t) = &mut times {
            t.update(&self.device);
        }
        self.times = times;
    }

    /// The hotbar's globals, from the scene's: a camera in screen pixels
    /// (y up, looking down -z), a fixed light, no fog, shadow or lamps; and
    /// an offset per slot brick placing it in its slot, turned to show its
    /// top, front and side.
    /// Fill in the weather's globals for a camera at `cam`.
    fn weather_globals(&self, g: &mut Globals, w: &crate::weather::View, cam: DVec3) {
        use crate::sky_gpu::{PRECIP_BOX, RAIN_SPEED};
        use crate::weather::{GRID, GRID_STEP, ROOF_CELL, ROOF_CELLS};
        let [cover, rain, snow, _] = w.here;
        g.weather = [cover, rain, snow, w.lightning.light];
        // (Wraps where the flakes' swaying does.)
        let sway = w.secs.rem_euclid(20.0 * std::f64::consts::TAU);
        g.cloud_cam = [w.blows[0], cam.y as f32, w.blows[1], sway as f32];
        // Gusts of it, thicker and thinner.
        let gust = 0.55 + 1.1 * w.gust;
        let thick = w.blizzard * w.blizzard * BLIZZARD * gust;
        // (Embers light what they hide.)
        let thick = if w.grit == crate::weather::Grit::Ember {
            0.55 * thick
        } else {
            thick
        };
        g.wet = [w.wet, thick, w.blizzard, w.grit as u8 as f32];
        let o = w.grid_origin - cam;
        g.grid = [o.x as f32, o.z as f32, GRID_STEP as f32, GRID as f32];
        g.cells = w.grid;
        let wrap = |v: f64, k: usize| v.rem_euclid(PRECIP_BOX[k]) as f32;
        g.precip = [
            wrap(cam.x, 0),
            wrap(cam.y, 1),
            wrap(cam.z, 2),
            wrap(w.snowed[2], 2),
        ];
        let wind = superbrick_worldgen::weather::WIND.0 * w.secs;
        g.fall = [
            wrap(RAIN_SPEED * w.secs, 1),
            wrap(w.snowed[0], 1),
            wrap(wind, 0),
            wrap(w.snowed[1], 0),
        ];
        let r = self.roofs_origin - cam;
        g.roofs = [r.x as f32, r.z as f32, ROOF_CELL as f32, ROOF_CELLS as f32];
    }

    fn hud_view(&self, scene: &Globals) -> (Globals, Vec<[f32; 8]>) {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let view_proj = glam::Mat4::from_cols(
            glam::Vec4::new(2.0 / w, 0.0, 0.0, 0.0),
            glam::Vec4::new(0.0, 2.0 / h, 0.0, 0.0),
            glam::Vec4::new(0.0, 0.0, 1.0 / 4000.0, 0.0),
            glam::Vec4::new(-1.0, -1.0, 0.5, 1.0),
        );
        // Everything lands outside the shadow map, so it's all lit.
        let shadow_proj = glam::Mat4::from_cols(
            glam::Vec4::ZERO,
            glam::Vec4::ZERO,
            glam::Vec4::ZERO,
            glam::Vec4::new(5.0, 5.0, 0.5, 1.0),
        );
        let sun = Vec3::new(-0.35, 0.8, 0.5).normalize();
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            shadow_proj: shadow_proj.to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, 1.0],
            sky: [0.0; 4],
            stud_fade: [1e6, 2e6, 0.0, 0.0],
            lod_fade: [0.0; 4],
            // Lamps no brighter than white, among the menus.
            refract: [scene.refract[0], scene.refract[1], 1.0, 0.0],
            ..*scene
        };
        // The menu's icons follow the hotbar's bricks.
        let icons = self
            .icons
            .iter()
            .zip(&self.icon_places)
            .filter_map(|(icon, place)| Some((icon.as_ref()?, place)))
            .map(|((_, mid, size), &(centre, cell, turn))| {
                let rot = glam::Quat::from_rotation_x(28f32.to_radians())
                    * glam::Quat::from_rotation_y(-35f32.to_radians() + turn);
                // Small pieces look small, up to a size that fills the cell.
                let scale = 0.78 * cell / size.length().max(30.0);
                let centre = Vec3::new(centre.x, h - centre.y, 0.0);
                let origin = centre - rot * (*mid * scale);
                [
                    origin.x, origin.y, origin.z, scale, rot.x, rot.y, rot.z, rot.w,
                ]
            });
        let Some(hud) = self.hud else {
            return (globals, icons.collect());
        };
        // Matches the overlay's slots (overlay.wgsl).
        use crate::touch::{GAP, MARGIN, SLOT};
        let n = self.hotbar.len() as f32;
        let left = (w - (n * SLOT + (n - 1.0) * GAP)) / 2.0;
        let offsets = self
            .hotbar
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((i, s.as_ref()?)))
            .map(|(i, (_, mid, size))| {
                let selected = i == hud.selected;
                let turn = if selected {
                    hud.orient.quat().as_quat()
                } else {
                    glam::Quat::IDENTITY
                };
                // Three-quarters on: turned as it'll be placed, then about
                // the vertical, then tipped towards the viewer.
                let rot = glam::Quat::from_rotation_x(28f32.to_radians())
                    * glam::Quat::from_rotation_y((-35f32).to_radians())
                    * turn;
                let fit = if selected { 0.8 } else { 0.7 };
                let scale = fit * SLOT / size.length().max(1.0);
                let centre = Vec3::new(
                    left + i as f32 * (SLOT + GAP) + SLOT / 2.0,
                    MARGIN + SLOT / 2.0,
                    0.0,
                );
                let origin = centre - rot * (*mid * scale);
                [
                    origin.x, origin.y, origin.z, scale, rot.x, rot.y, rot.z, rot.w,
                ]
            })
            .chain(icons)
            .collect();
        (globals, offsets)
    }

    /// Finish `encoder` with a copy of `texture` and write it out as PNG.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_frame(
        &self,
        mut encoder: wgpu::CommandEncoder,
        path: &std::path::Path,
    ) -> anyhow::Result<()> {
        let light: usize = self.sections.values().map(|s| s.light).sum();
        log::info!(
            "light of {} sections: {:.0} MB",
            self.sections.len(),
            light as f64 / 1e6
        );
        let texture = self
            .post
            .picture(&self.device, &mut encoder, self.scene_copy.size());
        let (w, h) = (texture.width(), texture.height());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: row as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map capture buffer"));
        self.device.poll(wgpu::PollType::wait_indefinitely())?;

        let data = slice.get_mapped_range()?;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            for px in data[y * row as usize..][..w as usize * 4]
                .as_chunks::<4>()
                .0
            {
                let &[r, g, b, _] = px;
                pixels.extend([r, g, b, 255]);
            }
        }
        let mut enc =
            png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&pixels)?;
        log::info!("saved {}", path.display());
        Ok(())
    }
}

/// How a pipeline treats depth and colour.
/// How much of the light behind water gets through it, per channel

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Opaque scene geometry: depth-tested and written, back faces culled.
    Scene,
    /// Translucent preview: depth-tested but not written, alpha-blended,
    /// using the `fs_ghost` entry point.
    Ghost,
    /// The nearest glass: like `Ghost`, with `fs_glass`.
    Glass,
    /// Glass behind that, with `fs_glass_behind`.
    GlassBehind,
    /// Only how deep the nearest glass is.
    GlassDepth,
    /// Crystal: opaque, showing what's behind it itself (`fs_crystal`).
    Crystal,
    /// Screen overlay: drawn on top, alpha-blended.
    Overlay,
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    label: &str,
    source: &str,
    pass: Pass,
) -> wgpu::RenderPipeline {
    let scene = pass == Pass::Scene;
    let tested = pass != Pass::Overlay;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: tested.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(scene || matches!(pass, Pass::Crystal | Pass::GlassDepth)),
            depth_compare: Some(if tested {
                wgpu::CompareFunction::Greater
            } else {
                wgpu::CompareFunction::Always
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: (pass != Pass::GlassDepth).then_some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(match pass {
                Pass::Ghost => "fs_ghost",
                Pass::Glass => "fs_glass",
                Pass::GlassBehind => "fs_glass_behind",
                Pass::Crystal => "fs_crystal",
                Pass::Scene | Pass::Overlay | Pass::GlassDepth => "fs_main",
            }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: match pass {
                    Pass::Scene | Pass::Crystal | Pass::GlassDepth => None,
                    Pass::Glass | Pass::GlassBehind => {
                        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)
                    }
                    Pass::Ghost | Pass::Overlay => Some(wgpu::BlendState::ALPHA_BLENDING),
                },
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Camera-relative position to the shadow map's clip space: an
/// orthographic view down the sun's rays, centred on the camera and
/// snapped to whole texels in world space so shadows don't shimmer as the
/// camera moves.
fn shadow_proj(cam: DVec3, sun: Vec3) -> glam::Mat4 {
    let dir = if sun.length_squared() > 1e-8 {
        sun.normalize().as_dvec3()
    } else {
        DVec3::Y
    };
    let up = if dir.y.abs() > 0.99 {
        DVec3::Z
    } else {
        DVec3::Y
    };
    let right = up.cross(dir).normalize();
    let up = dir.cross(right);
    // Where the camera falls between texels, along the map's axes.
    let texel = 2.0 * SHADOW_RANGE / SHADOW_SIZE as f64;
    let off = |axis: DVec3| cam.dot(axis).rem_euclid(texel);
    let centre = -(right * off(right) + up * off(up));
    // Camera-relative values are small, so f32 is exact enough from here.
    let eye = (centre + dir * SHADOW_DEPTH / 2.0).as_vec3();
    let view = glam::camera::rh::view::look_at_mat4(eye, centre.as_vec3(), up.as_vec3());
    let r = SHADOW_RANGE as f32;
    let proj =
        glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.0, SHADOW_DEPTH as f32);
    proj * view
}

fn create_shadow_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &'static str,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shadow"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shadow"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_shadow"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: 1,
                slope_scale: 1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    })
}

fn create_offsets(device: &wgpu::Device, cap: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("section offsets"),
        size: (cap * size_of::<[f32; 8]>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_globals_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    globals: &wgpu::Buffer,
    colours: &wgpu::Buffer,
    offsets: &wgpu::Buffer,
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
                resource: offsets.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wave_cells.as_entire_binding(),
            },
        ],
    })
}

fn create_ao_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    depth: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ao"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(depth),
        }],
    })
}

/// Water's surface: drawn from both sides, depth-tested but not written,
/// blended premultiplied (it works out its own coverage from how much
/// water the view passes through).
fn create_water_pipeline(
    device: &wgpu::Device,
    layouts: &[&wgpu::BindGroupLayout],
    format: wgpu::TextureFormat,
    source: &'static str,
    far: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("water"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layouts: Vec<Option<&wgpu::BindGroupLayout>> = layouts.iter().map(|l| Some(*l)).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("water"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("water"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            // Far terrain's is drawn again over itself.
            depth_compare: Some(if far {
                wgpu::CompareFunction::GreaterEqual
            } else {
                wgpu::CompareFunction::Greater
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if far { "fs_far_water" } else { "fs_water" }),
            compilation_options: Default::default(),
            targets: &[
                Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                // The nearest water surface wins.
                Some(wgpu::ColorTargetState {
                    format: NEAR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Min,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN,
                }),
            ],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// What `ao.wgsl` finds is kept in this.
const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Where the ambient occlusion pass draws to, and its group to read it by.
fn create_ao_found(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    config: &wgpu::SurfaceConfiguration,
) -> (wgpu::TextureView, wgpu::BindGroup) {
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("ao found"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: AO_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ao found"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    (view, bind)
}

/// Ambient occlusion, fullscreen triangles all: finding it, then darkening
/// the scene by it in two drawings. The opaque scene's alpha says how much
/// of it each pixel takes (none where it glows): the first makes that how
/// much the pixel darkens, the second darkens it and leaves its alpha 1.
fn create_ao_pipelines(
    device: &wgpu::Device,
    [globals, depth, found]: [&wgpu::BindGroupLayout; 3],
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, [wgpu::RenderPipeline; 2]) {
    use wgpu::BlendFactor as By;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ao"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("shaders/common.wgsl"),
                include_str!("shaders/ao.wgsl")
            )
            .into(),
        ),
    });
    let pipeline =
        |entry: &str, groups: &[Option<&wgpu::BindGroupLayout>], target: wgpu::ColorTargetState| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ao"),
                bind_group_layouts: groups,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ao"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(target)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
    let blend = |entry: &str, color: (By, By), alpha: (By, By), write_mask| {
        let part = |(src_factor, dst_factor)| wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        pipeline(
            entry,
            &[Some(globals), Some(depth), Some(found)],
            wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: part(color),
                    alpha: part(alpha),
                }),
                write_mask,
            },
        )
    };
    (
        pipeline(
            "fs_main",
            &[Some(globals), Some(depth)],
            wgpu::ColorTargetState {
                format: AO_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
        ),
        [
            blend(
                "fs_blend",
                (By::Zero, By::One),
                (By::DstAlpha, By::Zero),
                wgpu::ColorWrites::ALPHA,
            ),
            blend(
                "fs_darken",
                (By::Zero, By::OneMinusDstAlpha),
                (By::One, By::Zero),
                wgpu::ColorWrites::ALL,
            ),
        ],
    )
}

/// A pass over the finished scene (depth of field, the air over lava): a
/// fullscreen triangle that draws it again from its copy (`scene`: its depth
/// and colour, the water's group; and how far the water in front is,
/// `water_near`).
fn create_over_scene_pipeline(
    device: &wgpu::Device,
    globals: &wgpu::BindGroupLayout,
    (scene, near): (&wgpu::BindGroupLayout, &wgpu::BindGroupLayout),
    format: wgpu::TextureFormat,
    (label, blend, source): (&str, Option<wgpu::BlendState>, &str),
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(globals), Some(scene), None, Some(near)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// `water_near`'s format: distance and what shows, blendable (for `Min`),
/// and fine enough for a tint (a unit in a thousand).
const NEAR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// `water_near` where there's no water: the most an f16 holds.
const NO_WATER: f32 = 65504.0;

/// The ghost's box, as seen, for its glow: 1 where it is.
const GLOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

fn create_glow_mask(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    config: &wgpu::SurfaceConfiguration,
) -> (wgpu::TextureView, wgpu::BindGroup) {
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("glow mask"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: GLOW_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("glow mask"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    (view, bind)
}

fn create_water_near(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    config: &wgpu::SurfaceConfiguration,
    scene_copy: &wgpu::Texture,
    [depth, glass]: [&wgpu::TextureView; 2],
) -> (wgpu::TextureView, wgpu::BindGroup) {
    let scene = scene_copy.create_view(&Default::default());
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("water near"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: NEAR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("water near"),
        layout,
        entries: &[(0, depth), (1, &scene), (2, &view), (3, glass)].map(|(binding, view)| {
            wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            }
        }),
    });
    (view, bind)
}

/// What the scene is drawn in, or copied to (for the water to look through,
/// and what's far off to be blurred from).
fn create_scene(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene"),
        size: wgpu::Extent3d {
            width: config.width,
            height: config.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SCENE,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn create_water_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    depth: &wgpu::TextureView,
    scene: &wgpu::Texture,
) -> wgpu::BindGroup {
    let scene = scene.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("water"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&scene),
            },
        ],
    })
}

fn create_depth(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            // Read back for ambient occlusion.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

/// How far (radians, about `axis`) a wheel of radius `r` turns as it rolls
/// `moved` along the ground: where it meets the ground, its rim stays put.
fn roll(moved: DVec3, axis: DVec3, r: f64) -> f64 {
    moved.dot(axis.cross(DVec3::Y)) / r
}

/// A loose construct as drawn: its pose, its sections' meshes, and its
/// turning parts.
type Loose = (Glide, Vec<(SectionPos, GpuSection)>, Vec<Part>);

/// A construct's turning part, drawn on its own so a wheel can roll.
struct Part {
    /// Its mesh's origin, and the point and axis it turns about (all in
    /// the construct's own frame, as built).
    origin: DVec3,
    pivot: DVec3,
    axis: DVec3,
    /// A wheel's radius; other parts stay as they are.
    wheel: Option<f64>,
    /// A propeller's speed, and how long its construct has been still.
    spin: Option<f32>,
    still: f32,
    /// The wheel (or propeller) it's geared to and turns with (an axle,
    /// a motor's shaft, a gear), and how fast per turn of that.
    follows: Option<(usize, f64)>,
    angle: f64,
    mesh: GpuSection,
}

/// A turning part's train and its ratio in it (`Turner::train`).
type Train = Option<(I64Vec3, f32)>;

/// Which part each part turns with (`Part::follows`), and how fast per
/// turn of it: a wheel in its train, else a propeller. For each part, its
/// train and ratio in it (as `Turner::train`), and whether it's a wheel
/// and whether a propeller; those turn on their own.
fn followers(parts: &[(Train, bool, bool)]) -> Vec<Option<(usize, f64)>> {
    let lead = |train: I64Vec3, wheel: bool| {
        parts
            .iter()
            .position(|&(t, w, p)| t.is_some_and(|t| t.0 == train) && if wheel { w } else { p })
    };
    parts
        .iter()
        .map(|&(train, wheel, propeller)| {
            let (root, ratio) = train?;
            if wheel || propeller {
                return None;
            }
            let j = lead(root, true).or_else(|| lead(root, false))?;
            let (_, by) = parts[j].0?;
            (by != 0.0).then(|| (j, (ratio / by) as f64))
        })
        .collect()
}

/// A construct's pose eased between server updates: each update starts a
/// straight glide from where it's drawn to the new pose, taking one
/// server tick, so motion is smooth at the cost of a tick's delay.
#[derive(Clone, Copy, Debug)]
struct Glide {
    /// The point the construct turns around.
    centre: DVec3,
    from: (DVec3, DQuat),
    to: (DVec3, DQuat),
    /// Seconds since the last update, and how long it glides for; eased
    /// in and out (setting down) or straight (following the server).
    t: f64,
    span: f64,
    eased: bool,
}

/// What a mooring rope's known by: its ends, as they were tied.
pub type RopeKey = (glam::I64Vec3, glam::I64Vec3);

/// How near (units) mooring ropes are drawn: they're too thin to see
/// further off.
const ROPES_SEEN: f64 = 3000.0;

/// Seconds the ghost takes to turn when R or V turns it.
const GHOST_TURN: f64 = 0.12;

/// Seconds between server updates.
const SERVER_TICK: f64 = 1.0 / 30.0;

impl Glide {
    fn new(centre: DVec3) -> Self {
        let rest = (DVec3::ZERO, DQuat::IDENTITY);
        Self {
            centre,
            from: rest,
            to: rest,
            t: 0.0,
            span: SERVER_TICK,
            eased: false,
        }
    }

    /// Offset and rotation as drawn now.
    fn now(&self) -> (DVec3, DQuat) {
        let k = (self.t / self.span).min(1.0);
        let k = if self.eased {
            k * k * (3.0 - 2.0 * k)
        } else {
            k
        };
        (
            self.from.0.lerp(self.to.0, k),
            self.from.1.slerp(self.to.1, k),
        )
    }

    fn retarget(&mut self, offset: DVec3, rot: DQuat) {
        // One far off is told of less often: it takes as long as the last
        // one stood, so it doesn't go by jerks.
        let span = if self.t > 4.0 * SERVER_TICK {
            self.t.min(8.0 * SERVER_TICK)
        } else {
            SERVER_TICK
        };
        self.glide(offset, rot, span, false);
    }

    fn glide(&mut self, offset: DVec3, rot: DQuat, span: f64, eased: bool) {
        self.from = self.now();
        self.to = (offset, rot);
        self.t = 0.0;
        self.span = span;
        self.eased = eased;
    }

    fn advance(&mut self, dt: f64) {
        self.t += dt;
    }

    /// Where a mesh whose origin was at `origin` is drawn now, and turned.
    fn place(&self, origin: DVec3) -> (DVec3, DQuat) {
        let (offset, rot) = self.now();
        (self.centre + offset + rot * (origin - self.centre), rot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number a shader has as `const name`.
    fn shader_const(source: &str, name: &str) -> f64 {
        let value = source
            .lines()
            .find_map(|l| l.strip_prefix(&format!("const {name} = ")))
            .unwrap_or_else(|| panic!("no const {name}"));
        let value = value.split(';').next().unwrap();
        value.trim_end_matches('u').parse().expect("a number")
    }

    /// What the shaders and the rest both go by is the same in both.
    #[test]
    fn shaders_agree_on_constants() {
        use superbrick_common::{colour, water::Fluid};
        use superbrick_worldgen::waves;
        let common = include_str!("shaders/common.wgsl");
        let clouds = include_str!("shaders/clouds.wgsl");
        for (source, name, ours) in [
            (common, "WATER_COLOUR", Fluid::Water.colour().0 as f64),
            (common, "LAVA_COLOUR", Fluid::Lava.colour().0 as f64),
            (common, "AETHER_COLOUR", Fluid::Aether.colour().0 as f64),
            (common, "MAGMA_COLOUR", colour::MAGMA.0 as f64),
            (common, "LAVA_OPEN", crate::water::LAVA_OPEN as f64),
            (common, "WAVE_PERIOD", WAVE_PERIOD),
            (common, "WAVE_SIDE", waves::SIDE as f64),
            (common, "CURRENT_SIDE", crate::water::CURRENT_SIDE as f64),
            (common, "LIGHT_CELL", crate::light::CELL as f64),
            (common, "LIGHT_DIM", crate::light::DIM as f64),
            (common, "ICE_COLOUR", colour::ICE.0 as f64),
            (
                include_str!("shaders/studs.wgsl"),
                "SEGMENTS",
                STUD_SIDES as f64,
            ),
            (clouds, "CLOUD_BASE", CLOUD_BASE),
        ] {
            assert_eq!(shader_const(source, name), ours, "{name}");
        }
    }

    #[test]
    fn wheels_roll_the_way_they_go() {
        // Rolling a quarter of its rim along: a quarter turn, and the
        // point at the bottom (where it touches) stays where it was.
        let r = 30.0;
        let moved = DVec3::new(-r * std::f64::consts::FRAC_PI_2, 0.0, 0.0);
        let a = roll(moved, DVec3::Z, r);
        assert!((a - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        // The point that'll touch next, a quarter turn back: ahead of the
        // axle, at its height.
        let ahead = DVec3::new(-r, 0.0, 0.0);
        let after = moved + DQuat::from_axis_angle(DVec3::Z, a) * ahead;
        assert!(
            (after - DVec3::new(moved.x, -r, 0.0)).length() < 1e-9,
            "{after}"
        );
        assert_eq!(roll(DVec3::new(0.0, 0.0, 5.0), DVec3::Z, r), 0.0);
    }

    #[test]
    fn glides_reach_each_target_in_a_tick() {
        let mut g = Glide::new(DVec3::ZERO);
        g.retarget(DVec3::new(0.0, -30.0, 0.0), DQuat::IDENTITY);
        assert_eq!(g.now().0.y, 0.0);
        g.advance(SERVER_TICK / 2.0);
        assert!((g.now().0.y + 15.0).abs() < 1e-9);
        g.advance(SERVER_TICK);
        assert_eq!(g.now().0.y, -30.0);
        // A new target mid-glide starts from where it's drawn.
        g.retarget(DVec3::new(0.0, -90.0, 0.0), DQuat::IDENTITY);
        g.advance(SERVER_TICK / 2.0);
        assert!((g.now().0.y + 60.0).abs() < 1e-9);
    }

    #[test]
    fn gears_turn_with_the_wheel_they_drive() {
        let (a, b) = (I64Vec3::ZERO, I64Vec3::X);
        let parts = [
            // A train with a motor, a small gear, a medium gear turning
            // half as fast the other way, and a wheel on its axle; one
            // with only a propeller and an axle; a gear alone.
            (Some((a, 1.0)), false, false),
            (Some((a, 1.0)), false, false),
            (Some((a, -0.5)), false, false),
            (Some((a, -0.5)), true, false),
            (Some((b, 1.0)), false, true),
            (Some((b, 1.0)), false, false),
            (None, false, false),
        ];
        assert_eq!(
            followers(&parts),
            vec![
                Some((3, -2.0)),
                Some((3, -2.0)),
                Some((3, 1.0)),
                None,
                None,
                Some((4, 1.0)),
                None
            ]
        );
    }

    #[test]
    fn a_turned_construct_turns_around_its_centre() {
        let mut g = Glide::new(DVec3::new(10.0, 0.0, 0.0));
        let quarter = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
        g.retarget(DVec3::ZERO, quarter);
        g.advance(1.0);
        let (at, rot) = g.place(DVec3::new(10.0, 5.0, 0.0));
        assert!((at - DVec3::new(5.0, 0.0, 0.0)).length() < 1e-9, "{at}");
        assert_eq!(rot, quarter);
    }
}
