//! The lights of lamps too far off to be drawn, as specks (`lights.wgsl`):
//! those of each node of far terrain in a buffer of their own.

use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::lod::LodKey;

pub struct FarLights {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    nodes: HashMap<LodKey, (wgpu::BindGroup, u32)>,
}

impl FarLights {
    pub fn new(
        device: &wgpu::Device,
        globals: &wgpu::BindGroupLayout,
        clouds: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("far lights"),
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("far lights"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/common.wgsl"),
                    include_str!("shaders/lights.wgsl")
                )
                .into(),
            ),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("far lights"),
            bind_group_layouts: &[Some(globals), Some(&layout), Some(clouds)],
            immediate_size: 0,
        });
        // Their light is added to what's there.
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("far lights"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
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
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: add,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            nodes: HashMap::new(),
        }
    }

    /// Take the lights of node `key`.
    pub fn upload(&mut self, device: &wgpu::Device, key: LodKey, lights: &[[f32; 4]]) {
        if lights.is_empty() {
            self.nodes.remove(&key);
            return;
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("far lights"),
            contents: bytemuck::cast_slice(lights),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("far lights"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        self.nodes.insert(key, (bind, lights.len() as u32));
    }

    pub fn remove(&mut self, key: LodKey) {
        self.nodes.remove(&key);
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Draw them (globals at 0, the clouds before them at 2) for the nodes `keys`, each with its place
    /// among the draws' offsets.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, keys: impl Iterator<Item = (u32, LodKey)>) {
        if self.nodes.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        for (i, key) in keys {
            if let Some((bind, count)) = self.nodes.get(&key) {
                pass.set_bind_group(1, bind, &[]);
                pass.draw(i * 6..i * 6 + 6, 0..*count);
            }
        }
    }
}
