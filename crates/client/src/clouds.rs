//! The clouds' passes, after the opaque scene: marched at a part of its size
//! (`clouds.wgsl`), smoothed, the sun's rays drawn out from the gaps in
//! them, and laid over the scene (`clouds_blend.wgsl`). And the noises
//! they're made of.

use std::sync::Arc;

use brickstead_common::sky::smoothstep;
use brickstead_worldgen::realms;
use glam::{DVec3, Mat4, Vec3};

use crate::airmap;
use crate::gpu_times::GpuTimes;
use crate::graphics::Graphics;
use crate::peaks;
use crate::storm;
use crate::weather::View;

/// Sizes of the clouds' noises: seen from above, and in 3D.
const MAP: usize = 512;
const PUFF: usize = 64;
/// Units before they repeat (`MAP_TILE` and `PUFF_TILE` in `clouds.wgsl`).
const MAP_TILE: f64 = 128_000.0;
const PUFF_TILE: f64 = 8000.0;
/// What clouds are found in, how far the scene is behind them, and the rays.
const CLOUD: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const FAR: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
/// Which way, and how fast (units a second), the cirrus and the small puffs
/// go: not quite the heaps' way.
const CIRRUS_WIND: (f64, f64) = (420.0, -230.0);
const PUFFS_WIND: (f64, f64) = (150.0, 260.0);

/// `Layers` in `layers.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Layers {
    field: [f32; 4],
    high: [f32; 4],
    glide: [f32; 4],
    sun_at: [f32; 4],
    counts: [f32; 4],
    caps: [[f32; 4]; peaks::MOST],
    sizes: [[f32; 4]; peaks::MOST],
    plumes: [[f32; 4]; peaks::PLUMES],
    moods: [[f32; 4]; peaks::PLUMES],
    flashes: [[f32; 4]; storm::FLASHES],
    air: [f32; 4],
    map: [f32; 4],
    twisters: [[f32; 4]; TWISTERS],
    twists: [[f32; 4]; TWISTERS],
    dusts: [[f32; 4]; TWISTERS],
}

/// Most tornadoes drawn at once.
const TWISTERS: usize = 2;

/// How wide the aurora's pattern is before it repeats, as in clouds.wgsl,
/// and the height its curtains hang down to: over all but the highest sky
/// islands.
const AURORA_TILE: f64 = 240_000.0;
const AURORA_FOOT: f64 = 64_000.0;

pub struct Clouds {
    march: wgpu::RenderPipeline,
    soft: wgpu::RenderPipeline,
    gaps: wgpu::RenderPipeline,
    rays: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    over_water: wgpu::RenderPipeline,
    layers: wgpu::Buffer,
    /// The weather round about (`airmap`), and the map it has.
    airs: wgpu::Texture,
    airs_now: Option<Arc<airmap::Map>>,
    /// Which of `graphics::CLOUDS`.
    quality: u16,
    noise: wgpu::BindGroup,
    from_layout: wgpu::BindGroupLayout,
    found_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sized: AtSize,
    /// Whether the sun's rays show, as last uploaded.
    rays_show: bool,
}

/// What depends on the window's size: what's drawn to, and the groups to
/// read it by in the passes after the march.
struct AtSize {
    cloud: wgpu::TextureView,
    far: wgpu::TextureView,
    soft: wgpu::TextureView,
    gaps: wgpu::TextureView,
    rays: wgpu::TextureView,
    from_cloud: wgpu::BindGroup,
    from_soft: wgpu::BindGroup,
    from_gaps: wgpu::BindGroup,
    to_blend: wgpu::BindGroup,
    found: wgpu::BindGroup,
}

/// How many of the scene's pixels across one of the clouds' is, for each of
/// `graphics::CLOUDS`.
fn part(quality: u16) -> u32 {
    match quality {
        0 | 1 => 4,
        2 => 3,
        _ => 2,
    }
}

/// Tileable value noise at (x, y) in a lattice `period` cells across.
fn value(seed: u32, x: f64, y: f64, period: u32) -> f64 {
    let hash = |ix: i64, iy: i64| {
        let (ix, iy) = (
            ix.rem_euclid(period as i64) as u32,
            iy.rem_euclid(period as i64) as u32,
        );
        let mut h = seed ^ ix.wrapping_mul(0x8da6_b343) ^ iy.wrapping_mul(0xd816_3841);
        h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ h >> 12).wrapping_mul(0x297a_2d39);
        (h ^ h >> 15) as f64 / u32::MAX as f64
    };
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v) = (s(fx), s(fy));
    let (ix, iy) = (x0 as i64, y0 as i64);
    let a = hash(ix, iy) + (hash(ix + 1, iy) - hash(ix, iy)) * u;
    let b = hash(ix, iy + 1) + (hash(ix + 1, iy + 1) - hash(ix, iy + 1)) * u;
    a + (b - a) * v
}

/// Tileable value noise in 3D, `period` cells across.
fn value3(seed: u32, p: [f64; 3], period: u32) -> f64 {
    let z = p[2].floor();
    let f = p[2] - z;
    let slice = |z: i64| {
        let z = z.rem_euclid(period as i64) as u32;
        value(seed ^ z.wrapping_mul(0xcb1a_b31f), p[0], p[1], period)
    };
    let (a, b) = (slice(z as i64), slice(z as i64 + 1));
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

/// How near the nearest of points strewn one to a cell is, `period` cells
/// across and tiling: 1 at a point, 0 a cell off.
struct Strewn {
    period: i64,
    points: Vec<[f32; 3]>,
}

impl Strewn {
    fn new(seed: u32, period: u32) -> Self {
        let mut h = seed.wrapping_mul(0x9e37_79b9) | 1;
        let mut next = || {
            h ^= h << 13;
            h ^= h >> 17;
            h ^= h << 5;
            h as f32 / u32::MAX as f32
        };
        Self {
            period: period as i64,
            points: (0..period.pow(3))
                .map(|_| [next(), next(), next()])
                .collect(),
        }
    }

    fn near(&self, p: [f64; 3]) -> f64 {
        let cell = p.map(|v| v.floor() as i64);
        let f: [f32; 3] = std::array::from_fn(|k| (p[k] - cell[k] as f64) as f32);
        let wrap = |v: i64| v.rem_euclid(self.period);
        let mut least = 1.0f32;
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let c = [wrap(cell[0] + x), wrap(cell[1] + y), wrap(cell[2] + z)];
                    let i = (c[2] * self.period + c[1]) * self.period + c[0];
                    let q = self.points[i as usize];
                    let d = [x, y, z].map(|v| v as f32);
                    let d: [f32; 3] = std::array::from_fn(|k| d[k] + q[k] - f[k]);
                    least = least.min(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
                }
            }
        }
        1.0 - least.sqrt() as f64
    }
}

/// `vals` stretched to 0..255.
fn stretched(vals: &[f64]) -> impl Iterator<Item = u8> + '_ {
    let (lo, hi) = vals
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    vals.iter()
        .map(move |v| ((v - lo) / (hi - lo) * 255.0).round() as u8)
}

/// What the clouds are made of (`map` and `puffs`).
pub struct Noises {
    map: Vec<u8>,
    puffs: Vec<u8>,
}

/// All blank.
impl Default for Noises {
    fn default() -> Self {
        Self {
            map: vec![0; MAP * MAP * 4],
            puffs: vec![0; PUFF.pow(3) * 4],
        }
    }
}

/// Those being worked out, on threads of their own: it takes a while.
pub struct Making([std::sync::mpsc::Receiver<Vec<u8>>; 2]);

impl Noises {
    pub fn start() -> Making {
        type Maker = (&'static str, fn() -> Vec<u8>);
        let makers: [Maker; 2] = [("cloud map", map), ("cloud billows", puffs)];
        Making(makers.map(|(name, make)| {
            let (done, made) = std::sync::mpsc::channel();
            brickstead_common::threads::spawn(name.into(), move || {
                // (Nobody's waiting if the game's shut meanwhile.)
                let _ = done.send(make());
            });
            made
        }))
    }
}

impl Making {
    pub async fn ready(self) -> Noises {
        let [map, puffs] = self.0;
        Noises {
            map: made(map).await,
            puffs: made(puffs).await,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn made(from: std::sync::mpsc::Receiver<Vec<u8>>) -> Vec<u8> {
    from.recv().expect("its thread sends it")
}

/// (The page's thread can't sleep, so it looks again every so often.)
#[cfg(target_arch = "wasm32")]
async fn made(from: std::sync::mpsc::Receiver<Vec<u8>>) -> Vec<u8> {
    loop {
        match from.try_recv() {
            Ok(made) => return made,
            Err(std::sync::mpsc::TryRecvError::Empty) => crate::web::net::sleep(4).await,
            Err(err) => panic!("its thread sends it: {err}"),
        }
    }
}

/// The clouds seen from above (`map_tex` in `clouds.wgsl`): RGBA8, `MAP`
/// square, each channel octaves of tileable value noise. Red: the heaps'
/// clusters. Green: what's larger and smoother. Blue: what's finer.
/// Alpha: domes, big ones with smaller by them.
fn map() -> Vec<u8> {
    let channels: [&[(u32, f64)]; 3] = [
        &[(4, 1.0), (9, 0.7), (19, 0.4), (41, 0.22), (87, 0.1)],
        &[(8, 1.0), (16, 0.35), (32, 0.1)],
        &[(32, 1.0), (64, 0.55), (128, 0.3)],
    ];
    let mut out = vec![255u8; MAP * MAP * 4];
    for (c, octaves) in channels.iter().enumerate() {
        let vals: Vec<f64> = (0..MAP * MAP)
            .map(|i| {
                let (x, y) = ((i % MAP) as f64, (i / MAP) as f64);
                (octaves.iter().enumerate())
                    .map(|(k, &(p, a))| {
                        let f = p as f64 / MAP as f64;
                        a * value(c as u32 * 31 + k as u32 + 1, x * f, y * f, p)
                    })
                    .sum()
            })
            .collect();
        for (i, v) in stretched(&vals).enumerate() {
            out[i * 4 + c] = v;
        }
    }
    let strewn = [Strewn::new(9, 14), Strewn::new(10, 33)];
    let domes: Vec<f64> = (0..MAP * MAP)
        .map(|i| {
            let dome = |s: &Strewn| {
                let at = |v: usize| (v * s.period as usize) as f64 / MAP as f64;
                let off = 1.0 - s.near([at(i % MAP), at(i / MAP), 0.5]);
                1.0 - off * off
            };
            dome(&strewn[0]) + 0.35 * dome(&strewn[1])
        })
        .collect();
    for (i, v) in stretched(&domes).enumerate() {
        out[i * 4 + 3] = v;
    }
    out
}

/// The clouds' billows (`puff_tex`): RGBA8, `PUFF` cubed and tiling. Red:
/// round billows with smaller ones on them. Green: finer ones. Blue: smooth
/// noise, for the galaxy's dust.
fn puffs() -> Vec<u8> {
    let strewn = [(1, 4), (2, 8), (3, 16)].map(|(seed, n)| Strewn::new(seed, n));
    let at = |i: usize, n: u32| {
        [i % PUFF, i / PUFF % PUFF, i / PUFF / PUFF].map(|v| v as f64 * n as f64 / PUFF as f64)
    };
    let sum = |i: usize, weights: [f64; 3]| -> f64 {
        (strewn.iter().zip(weights))
            .filter(|(_, w)| *w > 0.0)
            .map(|(s, w)| w * s.near(at(i, s.period as u32)))
            .sum()
    };
    let all = 0..PUFF.pow(3);
    let round: Vec<f64> = all.clone().map(|i| sum(i, [0.62, 0.27, 0.11])).collect();
    let fine: Vec<f64> = all.clone().map(|i| sum(i, [0.0, 0.65, 0.35])).collect();
    let mut out = vec![255u8; PUFF.pow(3) * 4];
    for (i, (r, g)) in stretched(&round).zip(stretched(&fine)).enumerate() {
        let smooth: f64 = [(4, 0.5), (8, 0.28), (17, 0.14), (32, 0.08)]
            .iter()
            .map(|&(n, a)| a * value3(n, at(i, n), n))
            .sum();
        out[i * 4..][..3].copy_from_slice(&[r, g, (smooth * 255.0).round() as u8]);
    }
    out
}

/// A texture entry a fragment shader reads, filtered.
fn texture(binding: u32, view_dimension: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// What the map of the weather is kept in.
fn air_texture(device: &wgpu::Device) -> wgpu::Texture {
    let side = airmap::SIDE as u32;
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("air map"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

impl Clouds {
    /// Reading the globals by `globals` and the scene's depth by `depth`,
    /// drawing to a scene in `format`, `size` pixels. `water_near` is how
    /// far off water is (parts/water.wgsl).
    pub fn new(
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        globals: &wgpu::BindGroupLayout,
        depth: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        water_near: &wgpu::TextureView,
        noises: &Noises,
    ) -> Self {
        use wgpu::TextureViewDimension::{D2, D3};
        use wgpu::util::DeviceExt;
        let noise_texture = |label, side: usize, deep: usize, data: &[u8]| {
            device
                .create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: side as u32,
                            height: side as u32,
                            depth_or_array_layers: deep as u32,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: match deep {
                            1 => wgpu::TextureDimension::D2,
                            _ => wgpu::TextureDimension::D3,
                        },
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    data,
                )
                .create_view(&Default::default())
        };
        let map = noise_texture("cloud map", MAP, 1, &noises.map);
        let puff = noise_texture("cloud billows", PUFF, PUFF, &noises.puffs);
        let sampler = |label, mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let tiling = sampler("cloud noise", wgpu::AddressMode::Repeat);
        let layers = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloud layers"),
            size: size_of::<Layers>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let noise_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud noise"),
            entries: &[
                texture(0, D2),
                sampler_entry(1),
                texture(2, D3),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(4, D2),
            ],
        });
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let airs = air_texture(device);
        let airs_view = airs.create_view(&Default::default());
        let noise = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud noise"),
            layout: &noise_layout,
            entries: &[
                entry(0, wgpu::BindingResource::TextureView(&map)),
                entry(1, wgpu::BindingResource::Sampler(&tiling)),
                entry(2, wgpu::BindingResource::TextureView(&puff)),
                entry(3, layers.as_entire_binding()),
                entry(4, wgpu::BindingResource::TextureView(&airs_view)),
            ],
        });
        let from_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("clouds found"),
            entries: &[
                texture(0, D2),
                texture(1, D2),
                texture(2, D2),
                texture(3, D2),
                sampler_entry(4),
            ],
        });

        let found_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("clouds before"),
            entries: &[wgpu::BindGroupLayoutEntry {
                visibility: wgpu::ShaderStages::VERTEX,
                ..texture(0, D2)
            }],
        });

        let shader = |label, source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let marching = shader("clouds", crate::shaders::CLOUDS);
        let blending = shader("cloud blend", crate::shaders::CLOUDS_BLEND);
        let pipeline =
            |entry: &str, module, after: bool, targets: &[wgpu::TextureFormat], blend| {
                let groups = [
                    Some(globals),
                    Some(depth),
                    Some(&noise_layout),
                    Some(&from_layout),
                ];
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("clouds"),
                    bind_group_layouts: &groups[..if after { 4 } else { 3 }],
                    immediate_size: 0,
                });
                let targets: Vec<_> = (targets.iter())
                    .map(|&format| {
                        Some(wgpu::ColorTargetState {
                            format,
                            blend,
                            write_mask: match blend {
                                Some(_) => wgpu::ColorWrites::COLOR,
                                None => wgpu::ColorWrites::ALL,
                            },
                        })
                    })
                    .collect();
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_main"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let smooth = sampler("clouds found", wgpu::AddressMode::ClampToEdge);
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        Self {
            march: pipeline("fs_main", &marching, false, &[CLOUD, FAR], None),
            soft: pipeline("fs_soft", &blending, true, &[CLOUD], None),
            gaps: pipeline("fs_gaps", &blending, true, &[FAR], None),
            rays: pipeline("fs_rays", &blending, true, &[FAR], None),
            blend: pipeline("fs_blend", &blending, true, &[format], over),
            over_water: pipeline("fs_over_water", &blending, true, &[format], over),
            layers,
            airs,
            airs_now: None,
            quality: Graphics::FULL.clouds,
            noise,
            sized: AtSize::new(
                device,
                [&from_layout, &found_layout],
                &smooth,
                (size, part(Graphics::FULL.clouds)),
                water_near,
            ),
            from_layout,
            found_layout,
            sampler: smooth,
            rays_show: false,
        }
    }

    /// Which of `graphics::CLOUDS` to draw: how finely, in how many steps
    /// and with how simple a shade. Goes for the next `resize`.
    pub fn set_quality(&mut self, quality: u16) {
        self.quality = quality;
    }

    /// Take the map of the weather, if it's a new one.
    fn take_airs(&mut self, queue: &wgpu::Queue, airs: &Arc<airmap::Map>) {
        let old = self.airs_now.as_ref().is_some_and(|a| Arc::ptr_eq(a, airs));
        if old || airs.cells.is_empty() {
            return;
        }
        let side = airmap::SIDE as u32;
        queue.write_texture(
            self.airs.as_image_copy(),
            bytemuck::cast_slice(&airs.cells),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * side),
                rows_per_image: None,
            },
            self.airs.size(),
        );
        self.airs_now = Some(airs.clone());
    }

    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        size: (u32, u32),
        water_near: &wgpu::TextureView,
    ) {
        self.sized = AtSize::new(
            device,
            [&self.from_layout, &self.found_layout],
            &self.sampler,
            (size, part(self.quality)),
            water_near,
        );
    }

    /// Take the weather for a camera at `cam`, whose view is `view_proj`
    /// (of what's relative to it), with the sun shining `sun`, towards
    /// `sun_dir`.
    pub fn upload(
        &mut self,
        queue: &wgpu::Queue,
        view: &View,
        cam: DVec3,
        view_proj: Mat4,
        (sun, sun_dir): (Vec3, Vec3),
    ) {
        let wrap = |v: f64| v.rem_euclid(MAP_TILE) as f32;
        // What drifts with a wind is where it was upwind.
        let drifted = |wind: (f64, f64)| {
            let gone = view.clock;
            [wrap(cam.x - wind.0 * gone), wrap(cam.z - wind.1 * gone)]
        };
        self.take_airs(queue, &view.airs);
        let most = view.airs.cells.iter().map(|l| l[2]).max().unwrap_or(0);
        let [x, z] = [wrap(cam.x - view.gone.0), wrap(cam.z - view.gone.1)];
        let ([cx, cz], [px, pz]) = (drifted(CIRRUS_WIND), drifted(PUFFS_WIND));
        let turn = |rate: f64| (view.secs * rate).rem_euclid(1.0) as f32;
        let (sun_at, rays) = sun_on_screen(view_proj, sun_dir);
        // Rays want broken cloud, and air to be seen in.
        let cloudy = smoothstep(0.2, 0.6, view.here[0]);
        let rays = rays * sun.length() * (0.35 + 1.25 * cloudy) * (1.0 - realms::depth(cam.y).0);
        self.rays_show = rays > 0.004 && self.quality > 0;
        let mut out = Layers {
            field: [
                x,
                heap_height(most as f32 / 255.0),
                z,
                (self.quality < Graphics::FULL.clouds) as u8 as f32,
            ],
            high: [cx, cz, px, pz],
            // The billows rise 8 units a second; the aurora goes sideways.
            glide: [turn(8.0 / PUFF_TILE), turn(0.0011), turn(0.0007), view.murk],
            sun_at: [
                sun_at[0],
                sun_at[1],
                if self.rays_show { rays } else { 0.0 },
                // Smoke rolls up 110 units a second.
                turn(110.0 / PUFF_TILE),
            ],
            counts: [
                view.caps.len() as f32,
                (cam.x / AURORA_TILE).rem_euclid(1.0) as f32,
                (cam.z / AURORA_TILE).rem_euclid(1.0) as f32,
                (AURORA_FOOT - cam.y) as f32,
            ],
            caps: [[0.0; 4]; peaks::MOST],
            sizes: [[0.0; 4]; peaks::MOST],
            plumes: [[0.0; 4]; peaks::PLUMES],
            moods: [[0.0; 4]; peaks::PLUMES],
            flashes: [[0.0; 4]; storm::FLASHES],
            air: [
                view.way.0 as f32,
                view.way.1 as f32,
                view.omen,
                view.twisters.len().min(TWISTERS) as f32,
            ],
            map: [
                view.airs_off[0],
                view.airs_off[1],
                part(self.quality) as f32,
                (self.quality == 0) as u8 as f32,
            ],
            twisters: [[0.0; 4]; TWISTERS],
            twists: [[0.0; 4]; TWISTERS],
            dusts: [[0.0; 4]; TWISTERS],
        };
        for (i, (t, foot)) in view.twisters.iter().enumerate().take(TWISTERS) {
            let at = (DVec3::new(t.x, foot.ground, t.z) - cam).as_vec3();
            out.twisters[i] = [at.x, at.y, at.z, t.wide as f32];
            let turned = lap(view.secs * 3.1);
            out.twists[i] = [t.lean.0 as f32, t.lean.1 as f32, t.down as f32, turned];
            out.dusts[i] = foot.dust.extend(0.0).to_array();
        }
        // Overcast swallows them, and rain.
        let clear = (1.0 - smoothstep(0.75, 0.92, view.here[0])) * (1.0 - view.here[1]);
        for (i, cap) in view.caps.iter().enumerate() {
            let at = (cap.at - cam).as_vec3();
            out.caps[i] = [at.x, at.y, at.z, cap.thick as f32 * clear];
            out.sizes[i] = [cap.wide as f32, cap.tall as f32, cap.shape as f32, 0.0];
        }
        for (i, plume) in view.plumes.iter().enumerate().take(peaks::PLUMES) {
            let at = (plume.at - cam).as_vec3();
            out.plumes[i] = [at.x, at.y, at.z, plume.wide as f32];
            out.moods[i] = [plume.thick as f32, plume.tall as f32, plume.fury, 0.0];
        }
        for (to, (at, bright)) in out.flashes.iter_mut().zip(&view.lightning.flashes) {
            *to = [at.x, at.y, at.z, *bright];
        }
        queue.write_buffer(&self.layers, 0, bytemuck::bytes_of(&out));
    }

    /// The layout of what `bind_found` binds.
    pub fn found_layout(&self) -> &wgpu::BindGroupLayout {
        &self.found_layout
    }

    /// Bind (at 2) the clouds found by `draw`, for vertices.
    pub fn bind_found(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(2, &self.sized.found, &[]);
    }

    /// Lay the clouds found by `draw` over the water in `scene` too.
    pub fn draw_over_water(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        globals: &wgpu::BindGroup,
        depth: &wgpu::BindGroup,
        times: Option<&mut GpuTimes>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clouds over water"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: times.and_then(|t| t.pass("clouds over water")),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.over_water);
        pass.set_bind_group(0, globals, &[]);
        pass.set_bind_group(1, depth, &[]);
        pass.set_bind_group(2, &self.noise, &[]);
        pass.set_bind_group(3, &self.sized.to_blend, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The clouds as `find` leaves them.
    pub fn found(&self) -> &wgpu::TextureView {
        &self.sized.soft
    }

    /// Find where there are clouds, with the globals and the scene's depth to
    /// read by, and draw them nowhere yet.
    pub fn find(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        globals: &wgpu::BindGroup,
        depth: &wgpu::BindGroup,
        times: Option<&mut GpuTimes>,
        within: Option<[f32; 4]>,
    ) {
        let at = &self.sized;
        let mut pass = Passes {
            encoder,
            groups: [globals, depth, &self.noise],
            times,
            within,
        };
        pass.run("clouds", &self.march, None, &[&at.cloud, &at.far]);
        pass.run("cloud soft", &self.soft, Some(&at.from_cloud), &[&at.soft]);
    }

    /// Find the clouds and draw them over `scene`.
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::TextureView,
        globals: &wgpu::BindGroup,
        depth: &wgpu::BindGroup,
        mut times: Option<&mut GpuTimes>,
        within: Option<[f32; 4]>,
    ) {
        self.find(encoder, globals, depth, times.as_deref_mut(), within);
        let at = &self.sized;
        let mut pass = Passes {
            encoder,
            groups: [globals, depth, &self.noise],
            times,
            within,
        };
        if self.rays_show {
            pass.run("sun rays", &self.gaps, Some(&at.from_soft), &[&at.gaps]);
            pass.run("sun rays", &self.rays, Some(&at.from_gaps), &[&at.rays]);
        }
        pass.run("cloud blend", &self.blend, Some(&at.to_blend), &[scene]);
    }
}

/// Cloud passes, clipped to the scope when drawing the magnified view.
struct Passes<'a> {
    encoder: &'a mut wgpu::CommandEncoder,
    groups: [&'a wgpu::BindGroup; 3],
    times: Option<&'a mut GpuTimes>,
    within: Option<[f32; 4]>,
}

impl Passes<'_> {
    fn run(
        &mut self,
        name: &'static str,
        pipeline: &wgpu::RenderPipeline,
        from: Option<&wgpu::BindGroup>,
        to: &[&wgpu::TextureView],
    ) {
        let load = match name {
            "cloud blend" => wgpu::LoadOp::Load,
            _ => wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        };
        let targets: Vec<_> = (to.iter())
            .map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            })
            .collect();
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(name),
            color_attachments: &targets,
            depth_stencil_attachment: None,
            timestamp_writes: self.times.as_mut().and_then(|t| t.pass(name)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let (Some([x, y, w, h]), Some(to)) = (self.within, to.first()) {
            // With some round it, for what's smoothed.
            let size = [to.texture().width(), to.texture().height()];
            let part = |from: f32, long: f32, of: u32| {
                let lo = ((from * of as f32) as u32).saturating_sub(24).min(of - 1);
                let hi = (((from + long) * of as f32) as u32 + 24).min(of);
                (lo, hi.max(lo + 1) - lo)
            };
            let ((x, w), (y, h)) = (part(x, w, size[0]), part(y, h, size[1]));
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_pipeline(pipeline);
        for (i, group) in (0..).zip(self.groups) {
            pass.set_bind_group(i, group, &[]);
        }
        if let Some(from) = from {
            pass.set_bind_group(3, from, &[]);
        }
        pass.draw(0..3, 0..1);
    }
}

impl AtSize {
    fn new(
        device: &wgpu::Device,
        [layout, found_layout]: [&wgpu::BindGroupLayout; 2],
        sampler: &wgpu::Sampler,
        ((width, height), part): ((u32, u32), u32),
        water_near: &wgpu::TextureView,
    ) -> Self {
        let target = |label, format, part: u32| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: width.div_ceil(part),
                        height: height.div_ceil(part),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let cloud = target("clouds", CLOUD, part);
        let far = target("cloud scene", FAR, part);
        let soft = target("clouds smoothed", CLOUD, part);
        let gaps = target("gaps in clouds", FAR, 2 * part);
        let rays = target("sun rays", FAR, 2 * part);
        let read = |what: &wgpu::TextureView, rays: &wgpu::TextureView| {
            let views = [(0, what), (1, &far), (2, water_near), (3, rays)];
            let mut entries: Vec<_> = views
                .into_iter()
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sampler),
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("clouds found"),
                layout,
                entries: &entries,
            })
        };
        // (Those that don't look at the rays get something else for them:
        // what's drawn to can't be bound.)
        Self {
            from_cloud: read(&cloud, &rays),
            from_soft: read(&soft, &cloud),
            from_gaps: read(&gaps, &cloud),
            to_blend: read(&soft, &rays),
            found: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("clouds before"),
                layout: found_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&soft),
                }],
            }),
            cloud,
            far,
            soft,
            gaps,
            rays,
        }
    }
}

/// The angle a tornado has turned, kept small: two whole turns a lap, as its
/// bends sway by half of it, and would jump to the other side after one.
fn lap(angle: f64) -> f32 {
    angle.rem_euclid(2.0 * std::f64::consts::TAU) as f32
}

/// How high over their base heaps reach where they `tower` so (as in
/// `layers.wgsl`).
fn heap_height(tower: f32) -> f32 {
    4500.0 + (16_500.0 - 4500.0) * tower
}

/// Where the sun, towards `dir`, is on screen (from its top left corner,
/// each way 0 to 1), and how well its rays show: not from behind, and less
/// the further it's off screen.
fn sun_on_screen(view_proj: Mat4, dir: Vec3) -> ([f32; 2], f32) {
    let clip = view_proj * dir.extend(0.0);
    if clip.w <= 0.05 {
        return ([0.5; 2], 0.0);
    }
    let at = [0.5 + 0.5 * clip.x / clip.w, 0.5 - 0.5 * clip.y / clip.w];
    let off = at.map(|v| (v - 0.5).abs() - 0.5);
    let shows = 1.0 - smoothstep(0.0, 0.45, off[0].max(off[1]));
    (at, shows)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Neither what goes by how far it's turned nor what goes by half of that
    /// (the bends in it) jumps where the angle starts over.
    #[test]
    fn a_tornado_turns_on_without_a_jump() {
        for k in 0..20_000 {
            let (a, b) = (k as f64 * 0.01, (k + 1) as f64 * 0.01);
            for part in [1.0, 0.5] {
                let at = |angle: f64| glam::Vec2::from_angle(lap(angle) * part);
                assert!(at(a).distance(at(b)) < 0.02, "at {a}, {part} of it");
            }
        }
    }

    #[test]
    fn noises_tile_and_span_their_range() {
        let n = map();
        for c in 0..4 {
            let at = |x: usize, y: usize| n[(y * MAP + x) * 4 + c] as i32;
            let (lo, hi) = (0..MAP * MAP)
                .map(|i| n[i * 4 + c])
                .fold((255, 0), |(l, h), v| (l.min(v), h.max(v)));
            assert_eq!((lo, hi), (0, 255));
            // Across the wrap it's as smooth as anywhere.
            for y in 0..MAP {
                assert!((at(MAP - 1, y) - at(0, y)).abs() < 60, "{c} row {y}");
            }
        }
        let n = puffs();
        for c in 0..3 {
            let at = |x: usize, y: usize, z: usize| n[((z * PUFF + y) * PUFF + x) * 4 + c] as i32;
            for i in 0..PUFF * PUFF {
                let (a, b) = (i % PUFF, i / PUFF);
                let last = PUFF - 1;
                assert!((at(last, a, b) - at(0, a, b)).abs() < 100, "{c}: {a} {b}");
                assert!((at(a, b, last) - at(a, b, 0)).abs() < 100, "{c}: {a} {b}");
            }
        }
    }

    /// The sun's found on screen when it's ahead, and has no rays from
    /// behind.
    #[test]
    fn the_sun_is_found_on_screen() {
        // Looking along -z, twice as wide as high.
        let ahead = Mat4::from_cols(
            glam::Vec4::new(0.5, 0.0, 0.0, 0.0),
            glam::Vec4::Y,
            glam::Vec4::new(0.0, 0.0, 0.0, -1.0),
            glam::Vec4::Z,
        );
        let (at, shows) = sun_on_screen(ahead, Vec3::NEG_Z);
        assert!((at[0] - 0.5).abs() < 1e-6 && (at[1] - 0.5).abs() < 1e-6);
        assert_eq!(shows, 1.0);
        let (at, _) = sun_on_screen(ahead, Vec3::new(0.2, 0.2, -1.0));
        assert!(at[0] > 0.5 && at[1] < 0.5, "{at:?}");
        assert_eq!(sun_on_screen(ahead, Vec3::Z).1, 0.0);
    }

    /// The grid's tallest heaps are what the march goes up to.
    #[test]
    fn heaps_are_as_high_as_the_shader_has_them() {
        let source = include_str!("shaders/layers.wgsl");
        assert!(source.contains("mix(4500.0, 16500.0, tower)"));
        assert_eq!(heap_height(1.0), 16_500.0);
        assert_eq!(heap_height(0.0), 4500.0);
        let source = include_str!("shaders/clouds.wgsl");
        assert!(source.contains(&format!("AIR_SIDE = {}.0", airmap::SIDE)));
        assert!(source.contains(&format!("AIR_STEP = {}.0", airmap::STEP)));
    }
}
