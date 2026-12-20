//! The weather's draws: clouds, raymarched through a layer of
//! noise after the opaque scene (reading its depth, so they pass in front
//! of what's further), and rain and snow, falling in a box around the
//! camera and stopped by the roofs.

use crate::weather::{ROOF_CELLS, View};

/// Noise texture size: tileable value noise, a different pattern in each
/// channel.
const NOISE: usize = 256;
/// Most drops or flakes at once, in the heaviest rain.
pub const MAX_DROPS: u32 = 14_000;
/// The box rain and snow fall in, around the camera (units).
pub const PRECIP_BOX: [f64; 3] = [3200.0, 2000.0, 3200.0];
/// Rain and snow speeds, in units per second.
pub const RAIN_SPEED: f64 = 850.0;
pub const SNOW_SPEED: f64 = 110.0;

pub struct SkyGpu {
    clouds: wgpu::RenderPipeline,
    noise_bind: wgpu::BindGroup,
    precip: wgpu::RenderPipeline,
    roofs: wgpu::Buffer,
    roofs_bind: wgpu::BindGroup,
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

/// The clouds' noise: RGBA8, `NOISE` square, each channel octaves of
/// tileable value noise stretched to 0..255.
pub fn noise() -> Vec<u8> {
    let channels: [&[(u32, f64)]; 4] = [
        &[(4, 1.0), (8, 0.5), (16, 0.25), (32, 0.12)],
        &[(8, 1.0), (16, 0.5), (32, 0.25)],
        &[(16, 1.0), (32, 0.6), (64, 0.3)],
        &[(32, 1.0), (64, 0.5)],
    ];
    let mut out = vec![0u8; NOISE * NOISE * 4];
    for (c, octaves) in channels.iter().enumerate() {
        let vals: Vec<f64> = (0..NOISE * NOISE)
            .map(|i| {
                let (x, y) = ((i % NOISE) as f64, (i / NOISE) as f64);
                octaves
                    .iter()
                    .enumerate()
                    .map(|(k, &(p, a))| {
                        let f = p as f64 / NOISE as f64;
                        a * value(c as u32 * 31 + k as u32 + 1, x * f, y * f, p)
                    })
                    .sum()
            })
            .collect();
        let (lo, hi) = vals
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        for (i, v) in vals.iter().enumerate() {
            out[i * 4 + c] = ((v - lo) / (hi - lo) * 255.0).round() as u8;
        }
    }
    out
}

impl SkyGpu {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        globals: &wgpu::BindGroupLayout,
        depth: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        common: &str,
    ) -> Self {
        use wgpu::util::DeviceExt;
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("cloud noise"),
                size: wgpu::Extent3d {
                    width: NOISE as u32,
                    height: NOISE as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &noise(),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cloud noise"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let noise_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud noise"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let noise_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud noise"),
            layout: &noise_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let roofs = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("roofs"),
            size: (ROOF_CELLS * ROOF_CELLS * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let roofs_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("roofs"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let roofs_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("roofs"),
            layout: &roofs_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: roofs.as_entire_binding(),
            }],
        });

        let pipeline = |label: &str,
                        src: &str,
                        layouts: &[Option<&wgpu::BindGroupLayout>],
                        tested: bool,
                        blend: wgpu::BlendState| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(format!("{common}{src}").into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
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
                depth_stencil: tested.then(|| wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let clouds = pipeline(
            "clouds",
            include_str!("shaders/clouds.wgsl"),
            &[Some(globals), Some(depth), Some(&noise_layout)],
            false,
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        );
        let precip = pipeline(
            "rain and snow",
            include_str!("shaders/weather.wgsl"),
            &[Some(globals), Some(&roofs_layout)],
            true,
            wgpu::BlendState::ALPHA_BLENDING,
        );
        Self {
            clouds,
            noise_bind,
            precip,
            roofs,
            roofs_bind,
        }
    }

    /// Take the weather's new roof heights, if it has any.
    pub fn upload(&self, queue: &wgpu::Queue, view: &View) {
        if let Some((_, roofs)) = &view.roofs {
            queue.write_buffer(&self.roofs, 0, bytemuck::cast_slice(roofs));
        }
    }

    /// Draw the clouds into a pass over the opaque scene (with globals at
    /// 0 and its depth at 1).
    pub fn draw_clouds(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.clouds);
        pass.set_bind_group(2, &self.noise_bind, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draw rain and snow (globals at 0), as much as falls.
    pub fn draw_precip(&self, pass: &mut wgpu::RenderPass<'_>, view: &View) {
        let drops = (MAX_DROPS as f32 * view.here[1].clamp(0.0, 1.0)) as u32;
        if drops == 0 {
            return;
        }
        pass.set_pipeline(&self.precip);
        pass.set_bind_group(1, &self.roofs_bind, &[]);
        pass.draw(0..6, 0..drops);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_tiles_and_spans_its_range() {
        let n = noise();
        for c in 0..4 {
            let at = |x: usize, y: usize| n[(y * NOISE + x) * 4 + c] as i32;
            let (lo, hi) = (0..NOISE * NOISE)
                .map(|i| n[i * 4 + c])
                .fold((255, 0), |(l, h), v| (l.min(v), h.max(v)));
            assert_eq!((lo, hi), (0, 255));
            // Across the wrap it's as smooth as anywhere.
            for y in 0..NOISE {
                assert!(
                    (at(NOISE - 1, y) - at(0, y)).abs() < 40,
                    "channel {c} row {y}"
                );
            }
        }
    }
}
