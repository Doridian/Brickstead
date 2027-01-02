//! Glass behind a lot of other glass: found before it's drawn, and left out.
//! Each layer costs as much as the nearest, but of what's behind some
//! sixteen hardly anything shows, so a stack of panes needn't cost more the
//! more there are. They're counted for every few pixels, by how far behind
//! the nearest they are (`glass_layers.wgsl`), and where there are that many
//! the scene's depth is brought up to there, which hides the rest before
//! it's shaded.

use wgpu::{LoadOp, StoreOp};

use super::Renderer;
use super::drawn::Drawn;
use super::frame::{Frame, cleared};
use super::layouts::Layouts;
use super::see_through::SeeThrough;
use super::targets::DEPTH_FORMAT;

/// How many pixels across one place they're counted for is: `LAYERS_PART` in
/// glass_layers.wgsl.
pub(super) const PART: u32 = 4;
/// What's counted: in each of four, four steps' layers, a 255th each.
pub(super) const COUNTS: usize = 4;
pub(super) const COUNT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// How deep nothing more is seen.
const END_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// With no more faces than this there can't be enough layers anywhere:
/// `LAYERS_SEEN` in deep_glass.wgsl.
pub(super) const SEEN: u32 = 16;

/// What they're counted in, all of it `PART` times smaller than the scene.
pub(super) struct Layers {
    counts: [wgpu::TextureView; COUNTS],
    counts_bind: wgpu::BindGroup,
    end: wgpu::TextureView,
    end_bind: wgpu::BindGroup,
}

impl Layers {
    pub(super) fn new(device: &wgpu::Device, layouts: &Layouts, scene: wgpu::Extent3d) -> Self {
        let view = |label, format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: scene.width.div_ceil(PART),
                    height: scene.height.div_ceil(PART),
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
            });
            texture.create_view(&Default::default())
        };
        let bind = |layout, views: &[wgpu::TextureView]| {
            let entries: Vec<_> = (0..)
                .zip(views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("glass layers"),
                layout,
                entries: &entries,
            })
        };
        let counts = [(); COUNTS].map(|()| view("glass layers", COUNT_FORMAT));
        let end = view("glass end", END_FORMAT);
        Self {
            counts_bind: bind(&layouts.layers, &counts),
            end_bind: bind(&layouts.texels, std::slice::from_ref(&end)),
            counts,
            end,
        }
    }
}

/// Which of the two drawings that follow the counting.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    /// How deep nothing more is seen.
    Find,
    /// The scene's depth brought up to there.
    Hide,
}

pub(super) fn create_ending_pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    shader: &wgpu::ShaderModule,
    what: Ending,
) -> wgpu::RenderPipeline {
    let finds = what == Ending::Find;
    let globals = Some(&layouts.globals);
    let groups = match what {
        Ending::Find => [globals, Some(&layouts.layers), None, Some(&layouts.near)],
        Ending::Hide => [globals, None, Some(&layouts.texels), None],
    };
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("glass end"),
        bind_group_layouts: if finds { &groups } else { &groups[..3] },
        immediate_size: 0,
    });
    let end = Some(wgpu::ColorTargetState {
        format: END_FORMAT,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("glass end"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: (!finds).then(|| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if finds { "fs_find" } else { "fs_hide" }),
            compilation_options: Default::default(),
            targets: if finds {
                std::slice::from_ref(&end)
            } else {
                &[]
            },
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl Renderer {
    /// Bring the scene's depth up to where no more can be made out through
    /// the glass before it. How deep the nearest is has to be known.
    pub(super) fn end_deep_glass(&self, frame: &mut Frame, drawn: &Drawn, clear: &SeeThrough) {
        if clear.glass_faces() <= SEEN {
            return;
        }
        let (layers, near) = (&self.targets.layers, &self.targets.near_bind);
        // (These are so small that all of them is drawn for a part of the
        // scene, too.)
        let within = frame.within.take();
        let none = wgpu::Color::TRANSPARENT;
        let counts = layers.counts.each_ref().map(|c| cleared(c, none));
        let mut pass = frame.pass("glass layers", &counts, None);
        let size = self.targets.size;
        let across = |pixels: u32| pixels as f32 / PART as f32;
        pass.set_viewport(0.0, 0.0, across(size.width), across(size.height), 0.0, 1.0);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        pass.set_bind_group(3, near, &[]);
        clear.draw_glass(&mut pass, drawn, &self.pipelines.glass_layers);
        drop(pass);

        let [find, hide] = &self.pipelines.glass_end;
        let mut pass = frame.pass("glass end", &[cleared(&layers.end, none)], None);
        pass.set_pipeline(find);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        pass.set_bind_group(1, &layers.counts_bind, &[]);
        pass.set_bind_group(3, near, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        frame.within = within;

        let depth = (&self.targets.depth, LoadOp::Load, StoreOp::Store);
        let mut pass = frame.pass("glass hides", &[], Some(depth));
        pass.set_pipeline(hide);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        pass.set_bind_group(2, &layers.end_bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
