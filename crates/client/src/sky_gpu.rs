//! The rain and snow the weather draws, falling in a box around the camera
//! and stopped by the roofs, and lightning's bolts (`storm.rs`). (Its clouds are in `clouds.rs`.)

use crate::storm::PIECES;
use crate::weather::{ROOF_CELLS, View};

/// Most drops or flakes at once, in the heaviest rain, and how many more in
/// a snowstorm.
pub const MAX_DROPS: u32 = 14_000;
const STORM_DROPS: u32 = 26_000;
/// Splashes at once in the heaviest rain (gone as quickly as they come).
const SPLASHES: u32 = 2_600;
/// The box rain and snow fall in, around the camera (units).
pub const PRECIP_BOX: [f64; 3] = [3200.0, 2000.0, 3200.0];
/// Rain and snow speeds, in units per second.
pub const RAIN_SPEED: f64 = 850.0;
pub const SNOW_SPEED: f64 = 110.0;

pub struct SkyGpu {
    precip: wgpu::RenderPipeline,
    splash: wgpu::RenderPipeline,
    roofs: wgpu::Buffer,
    roofs_bind: wgpu::BindGroup,
    bolts: wgpu::RenderPipeline,
    pieces: wgpu::Buffer,
    pieces_bind: wgpu::BindGroup,
}

impl SkyGpu {
    pub fn new(
        device: &wgpu::Device,
        globals: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let storage = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let roofs = storage("roofs", ROOF_CELLS * ROOF_CELLS * 4);
        let pieces = storage("bolts", PIECES * size_of::<[f32; 8]>());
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
        let bind = |label, buffer: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &roofs_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        };
        let roofs_bind = bind("roofs", &roofs);
        let pieces_bind = bind("bolts", &pieces);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rain and snow"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/common.wgsl"),
                    include_str!("shaders/weather.wgsl")
                )
                .into(),
            ),
        });
        let bolt_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lightning"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/common.wgsl"),
                    include_str!("shaders/bolts.wgsl")
                )
                .into(),
            ),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rain and snow"),
            bind_group_layouts: &[Some(globals), Some(&roofs_layout)],
            immediate_size: 0,
        });
        let pipeline = |label, shader: &wgpu::ShaderModule, vs, fs, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs),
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
        let over = wgpu::BlendState::ALPHA_BLENDING;
        let precip = pipeline("rain and snow", &shader, "vs_main", "fs_main", over);
        let splash = pipeline("splashes", &shader, "vs_splash", "fs_splash", over);
        // The brightest shows (bolts.wgsl).
        let most = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Max,
        };
        let most = wgpu::BlendState {
            color: most,
            alpha: most,
        };
        let bolts = pipeline("lightning", &bolt_shader, "vs_main", "fs_main", most);
        Self {
            precip,
            splash,
            roofs,
            roofs_bind,
            bolts,
            pieces,
            pieces_bind,
        }
    }

    /// Take the weather's new roof heights, if it has any.
    pub fn upload(&self, queue: &wgpu::Queue, view: &View) {
        if let Some((_, roofs)) = &view.roofs {
            queue.write_buffer(&self.roofs, 0, bytemuck::cast_slice(roofs));
        }
        let pieces = &view.lightning.pieces;
        if !pieces.is_empty() {
            queue.write_buffer(&self.pieces, 0, bytemuck::cast_slice(pieces));
        }
    }

    /// Draw lightning's bolts (globals at 0).
    pub fn draw_bolts(&self, pass: &mut wgpu::RenderPass<'_>, view: &View) {
        let count = view.lightning.pieces.len() as u32;
        if count > 0 {
            pass.set_pipeline(&self.bolts);
            pass.set_bind_group(1, &self.pieces_bind, &[]);
            pass.draw(0..6, 0..count);
        }
    }

    /// Draw rain and snow (globals at 0), as much as falls.
    pub fn draw_precip(&self, pass: &mut wgpu::RenderPass<'_>, view: &View) {
        let rain = view.here[1].clamp(0.0, 1.0);
        let drops = (MAX_DROPS as f32 * rain + STORM_DROPS as f32 * view.blizzard) as u32;
        if drops == 0 {
            return;
        }
        pass.set_pipeline(&self.precip);
        pass.set_bind_group(1, &self.roofs_bind, &[]);
        pass.draw(0..6, 0..drops);
        if view.here[2] < 1.0 {
            pass.set_pipeline(&self.splash);
            pass.draw(0..6, 0..(SPLASHES as f32 * rain) as u32);
        }
    }
}
