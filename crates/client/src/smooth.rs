//! The toned picture's edges without steps, and stretched to the window
//! where it's drawn smaller (`smooth.wgsl`): the last passes of `post.rs`.

use wgpu::{TextureFormat, TextureView};

use crate::post::{Pictures, SCENE, pipeline};

/// Whether there's an edge at a pixel's left and top.
const EDGES: TextureFormat = TextureFormat::Rg8Unorm;
/// How much of the pixels at them those cover.
const COVER: TextureFormat = TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy)]
pub enum Step {
    Edges,
    Cover,
    Mix,
    Stretch,
}

pub struct Smooth([wgpu::RenderPipeline; 4]);

impl Smooth {
    /// `layout` as for the rest of `post.rs`.
    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("smooth"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/smooth.wgsl").into()),
        });
        let make = |(entry, format)| pipeline(device, layout, &shader, entry, format, false);
        Self(
            [
                ("fs_edges", EDGES),
                ("fs_cover", COVER),
                ("fs_mix", SCENE),
                ("fs_stretch", SCENE),
            ]
            .map(make),
        )
    }

    pub fn pipeline(&self, step: Step) -> &wgpu::RenderPipeline {
        &self.0[step as usize]
    }
}

/// The passes there are at a size.
pub struct AtSize {
    /// What each is called, does, draws to and reads.
    pub steps: Vec<(&'static str, Step, TextureView, wgpu::BindGroup)>,
}

impl AtSize {
    /// `bind` makes what reads one picture, and with it another.
    pub fn new(
        device: &wgpu::Device,
        bind: impl Fn(&TextureView, &TextureView) -> wgpu::BindGroup,
        pictures: Pictures,
    ) -> Self {
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let mut steps = Vec::new();
        let mut last = pictures.toned;
        if pictures.smooth {
            let sized = |label, format| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: pictures.scene.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                view(&texture)
            };
            let toned = view(pictures.toned);
            let edges = sized("edges", EDGES);
            let cover = sized("cover", COVER);
            let read = [
                bind(&toned, &toned),
                bind(&edges, &edges),
                bind(&toned, &cover),
            ];
            let to = [edges, cover, view(pictures.scene)];
            let all = [Step::Edges, Step::Cover, Step::Mix];
            for ((step, to), from) in all.into_iter().zip(to).zip(read) {
                steps.push(("smooth", step, to, from));
            }
            last = pictures.scene;
        }
        if last != pictures.shown {
            let from = view(last);
            let read = bind(&from, &from);
            steps.push(("stretch", Step::Stretch, view(pictures.shown), read));
        }
        Self { steps }
    }
}
