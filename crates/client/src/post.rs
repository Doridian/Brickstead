//! From the finished scene to the window (`post.wgsl`): bloom, tone mapping
//! and HDR output. The scene is drawn in linear light in half floats
//! ([`SCENE`]), so lava, lamps and the sun can be many times as bright as
//! white; here that glows into what's round it, and is brought into what the
//! display can show.

use crate::smooth::Smooth;
use wgpu::{SurfaceColorSpace, SurfaceColorSpaces, TextureFormat};

/// What the scene is drawn in.
pub const SCENE: TextureFormat = TextureFormat::Rgba16Float;
/// What saved frames are in.
const SAVED: TextureFormat = TextureFormat::Rgba8UnormSrgb;
/// Sizes the bloom is gathered at, each half the last.
const SIZES: u32 = 6;
/// How much of it is added.
const BLOOM: f32 = 0.14;

/// How bright HDR goes, in times plain white, as the menu offers it.
const STEPS: [(f32, &str); 6] = [
    (1.0, "HDR: off"),
    (1.5, "HDR: 1.5x white"),
    (2.0, "HDR: 2x white"),
    (3.0, "HDR: 3x white"),
    (4.0, "HDR: 4x white"),
    (6.0, "HDR: 6x white"),
];

/// Which of `STEPS` is nearest `peak`; only no HDR at all is off.
fn step(peak: f32) -> usize {
    if peak <= 1.0 {
        return 0;
    }
    let off = |i: &usize| (STEPS[*i].0 - peak).abs();
    (1..STEPS.len())
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .expect("steps")
}

/// What the menu calls `peak`.
pub fn label(peak: f32) -> &'static str {
    STEPS[step(peak)].1
}

/// What the menu goes on to from `peak`.
pub fn next(peak: f32) -> f32 {
    STEPS[(step(peak) + 1) % STEPS.len()].0
}

/// The HDR output a surface that can show `spaces` in half floats gets.
fn hdr_space(spaces: SurfaceColorSpaces) -> Option<SurfaceColorSpace> {
    [
        SurfaceColorSpace::ExtendedSrgbLinear,
        SurfaceColorSpace::ExtendedSrgb,
    ]
    .into_iter()
    .find(|s| s.to_color_spaces().is_some_and(|s| spaces.contains(s)))
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    peak: f32,
    white: f32,
    bloom: f32,
    /// How much it's like an old tape, and the time for that (seconds).
    tape: f32,
    secs: f32,
    night: f32,
    /// How many times as bright all is, and what brightness is set.
    seen: f32,
    bright: f32,
}

/// How a picture's to look.
#[derive(Clone, Copy)]
pub struct Looks {
    /// How much like an old tape, 0 to 1, and the time (seconds).
    pub tape: f32,
    pub secs: f32,
    /// How far the eye's used to the dark, 0 to 1.
    pub night: f32,
    /// How many times as bright all looks to it (`eyes.rs`).
    pub seen: f32,
    /// How bright the player has set it, 1 for as it is.
    pub bright: f32,
}

pub struct Post {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    bright: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    tone: wgpu::RenderPipeline,
    shader: wgpu::ShaderModule,
    present: wgpu::RenderPipeline,
    save: wgpu::RenderPipeline,
    sized: AtSize,
    smooth: Smooth,
    /// The surface without HDR (format and colour space), and with it, if
    /// it can.
    plain: (TextureFormat, SurfaceColorSpace),
    hdr: Option<SurfaceColorSpace>,
    /// How bright HDR goes; 1 when it's off.
    peak: f32,
    /// What the surface takes plain white as, in HDR.
    white: f32,
}

/// What the scene goes through: it's toned into `toned`, as big as it is.
/// Without its jagged edges (if it's to be `smooth`) that goes back to
/// `scene`, and it's stretched to `shown` if that isn't whichever of the two
/// it's in by then.
#[derive(Clone, Copy)]
pub struct Pictures<'a> {
    pub scene: &'a wgpu::Texture,
    pub toned: &'a wgpu::Texture,
    pub shown: &'a wgpu::Texture,
    pub smooth: bool,
}

/// What depends on the window's size.
struct AtSize {
    /// The bloom's sizes, largest first.
    sizes: Vec<wgpu::TextureView>,
    /// Reading the scene, each size, and the toned scene.
    scene: wgpu::BindGroup,
    /// The scene with its bloom.
    glowing: wgpu::BindGroup,
    from: Vec<wgpu::BindGroup>,
    shown: wgpu::BindGroup,
    toned: wgpu::TextureView,
    on: crate::smooth::AtSize,
}

impl Post {
    /// For a surface configured as `config` that can do `caps`, on a display
    /// said to be `info`. `asked`: how bright HDR's to go, if that's been set.
    pub fn new(
        device: &wgpu::Device,
        config: &mut wgpu::SurfaceConfiguration,
        caps: &wgpu::SurfaceCapabilities,
        info: &wgpu::DisplayHdrInfo,
        pictures: Pictures,
        asked: Option<f32>,
    ) -> Self {
        let hdr = hdr_space(caps.color_spaces(SCENE));
        // Not said to be HDR (Linux doesn't say): a little over white does no
        // harm if it isn't.
        let said = info.tone_map_headroom();
        let high = info.coarse.and_then(|c| c.high_dynamic_range);
        let peak = asked.unwrap_or(match (said, high) {
            (Some(p), _) => p,
            (None, Some(true)) => 2.0,
            (None, _) if cfg!(target_arch = "wasm32") => 1.0,
            (None, _) => 1.5,
        });
        // Windows takes 1 as 80 nits, whatever its white is; everywhere else
        // it's white.
        let white = info
            .luminance
            .and_then(|l| l.sdr_white_nits)
            .filter(|_| cfg!(windows) && hdr == Some(SurfaceColorSpace::ExtendedSrgbLinear))
            .map_or(1.0, |nits| nits / 80.0);
        log::info!("HDR output {hdr:?}, display {said:?} times white, going to {peak}");

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                texture(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(3),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post"),
            size: size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let plain = (config.format, config.color_space);
        let make = |entry, format, add| pipeline(device, &layout, &shader, entry, format, add);
        let sized = AtSize::new(device, &reads(device, &layout, &sampler, &params), pictures);
        let mut post = Self {
            bright: make("fs_bright", SCENE, false),
            down: make("fs_down", SCENE, false),
            up: make("fs_up", SCENE, true),
            tone: make("fs_tone", SCENE, false),
            save: make("fs_sdr", SAVED, false),
            present: make("fs_sdr", plain.0.add_srgb_suffix(), false),
            sized,
            smooth: Smooth::new(device, &layout),
            shader,
            layout,
            sampler,
            params,
            plain,
            hdr,
            peak: 1.0,
            white,
        };
        post.set_peak(device, config, peak);
        post
    }

    /// How bright HDR goes, in times white (1: off); none if there's no HDR
    /// to be had.
    pub fn peak(&self) -> Option<f32> {
        self.hdr.map(|_| self.peak)
    }

    /// Have HDR go that bright, or off at 1. `config` is what to configure
    /// the surface as from now on.
    pub fn set_peak(
        &mut self,
        device: &wgpu::Device,
        config: &mut wgpu::SurfaceConfiguration,
        peak: f32,
    ) {
        let hdr = self.hdr.filter(|_| peak > 1.0);
        self.peak = if hdr.is_some() { peak.min(20.0) } else { 1.0 };
        let entry = match hdr {
            None => "fs_sdr",
            Some(SurfaceColorSpace::ExtendedSrgbLinear) => "fs_linear",
            Some(_) => "fs_encoded",
        };
        (config.format, config.color_space) = hdr.map_or(self.plain, |space| (SCENE, space));
        // (Through an sRGB view, where the surface itself isn't.)
        let through = config.format.add_srgb_suffix();
        config.view_formats = if through == config.format {
            Vec::new()
        } else {
            vec![through]
        };
        self.present = pipeline(device, &self.layout, &self.shader, entry, through, false);
    }

    pub fn resize(&mut self, device: &wgpu::Device, pictures: Pictures) {
        let read = reads(device, &self.layout, &self.sampler, &self.params);
        self.sized = AtSize::new(device, &read, pictures);
    }

    /// Gather the scene's bloom, and tone, smooth and stretch the scene into
    /// what's shown (`Pictures`); for a picture (`saving`), within white.
    pub fn tone(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        saving: bool,
        Looks {
            tape,
            secs,
            night,
            seen,
            bright,
        }: Looks,
        mut times: Option<&mut crate::gpu_times::GpuTimes>,
    ) {
        let params = Params {
            peak: if saving { 1.0 } else { self.peak },
            white: self.white,
            bloom: BLOOM,
            tape,
            secs,
            night,
            seen,
            bright,
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let s = &self.sized;
        let last = s.sizes.len() - 1;
        let mut draw = |name, to: &wgpu::TextureView, pipeline, from: &wgpu::BindGroup, add| {
            let writes = times.as_mut().and_then(|t| t.pass(name));
            fill(encoder, name, to, pipeline, from, add, writes);
        };
        draw("bloom", &s.sizes[0], &self.bright, &s.scene, false);
        for i in 0..last {
            draw("bloom", &s.sizes[i + 1], &self.down, &s.from[i], false);
        }
        for i in (0..last).rev() {
            draw("bloom", &s.sizes[i], &self.up, &s.from[i + 1], true);
        }
        draw("tone", &s.toned, &self.tone, &s.glowing, false);
        for (name, step, to, from) in &s.on.steps {
            draw(name, to, self.smooth.pipeline(*step), from, false);
        }
    }

    /// Put what's shown, by now with the overlay and menus on it, in the
    /// window's `frame`.
    pub fn present(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::Texture) {
        let view = frame.create_view(&wgpu::TextureViewDescriptor {
            format: Some(frame.format().add_srgb_suffix()),
            ..Default::default()
        });
        let shown = &self.sized.shown;
        fill(encoder, "present", &view, &self.present, shown, false, None);
    }

    /// The same to a picture to save.
    pub fn picture(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        size: wgpu::Extent3d,
    ) -> wgpu::Texture {
        let picture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SAVED,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = picture.create_view(&Default::default());
        let shown = &self.sized.shown;
        fill(encoder, "picture", &view, &self.save, shown, false, None);
        picture
    }
}

/// Makes what reads one picture, and with it another.
fn reads<'a>(
    device: &'a wgpu::Device,
    layout: &'a wgpu::BindGroupLayout,
    sampler: &'a wgpu::Sampler,
    params: &'a wgpu::Buffer,
) -> impl Fn(&wgpu::TextureView, &wgpu::TextureView) -> wgpu::BindGroup + 'a {
    |from, with| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(from),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(with),
                },
            ],
        })
    }
}

impl AtSize {
    fn new(
        device: &wgpu::Device,
        bind: &impl Fn(&wgpu::TextureView, &wgpu::TextureView) -> wgpu::BindGroup,
        pictures: Pictures,
    ) -> Self {
        let scene = pictures.scene;
        let half = |v: u32| (v / 2).max(1);
        let size = wgpu::Extent3d {
            width: half(scene.width()),
            height: half(scene.height()),
            depth_or_array_layers: 1,
        };
        let count = SIZES.min(size.max_mips(wgpu::TextureDimension::D2));
        let bloom = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bloom"),
            size,
            mip_level_count: count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let sizes: Vec<_> = (0..count)
            .map(|i| {
                bloom.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: i,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let on = crate::smooth::AtSize::new(device, bind, pictures);
        let [scene, toned, shown] =
            [scene, pictures.toned, pictures.shown].map(|t| t.create_view(&Default::default()));
        // (A pass can't have what it draws to bound, so those that make the
        // bloom have something else in its place.)
        Self {
            scene: bind(&scene, &scene),
            glowing: bind(&scene, &sizes[0]),
            from: sizes.iter().map(|s| bind(s, s)).collect(),
            shown: bind(&shown, &shown),
            sizes,
            toned,
            on,
        }
    }
}

/// A fullscreen triangle over `to`, or `add`ed to what's there.
fn fill(
    encoder: &mut wgpu::CommandEncoder,
    name: &str,
    to: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    from: &wgpu::BindGroup,
    add: bool,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(name),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if add {
                    wgpu::LoadOp::Load
                } else {
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, from, &[]);
    pass.draw(0..3, 0..1);
}

pub(crate) fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    entry: &str,
    format: TextureFormat,
    add: bool,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("post"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let one = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: add.then_some(wgpu::BlendState {
                    color: one,
                    alpha: one,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_goes_round_every_step() {
        let mut peak = 1.0;
        for (at, name) in STEPS {
            assert_eq!((peak, label(peak)), (at, name));
            peak = next(peak);
        }
        assert_eq!(peak, 1.0);
        // What a display says is between steps, but is never "off".
        assert_eq!(label(1.1), "HDR: 1.5x white");
        assert_eq!(label(50.0), "HDR: 6x white");
    }

    #[test]
    fn linear_hdr_is_preferred() {
        use SurfaceColorSpaces as S;
        let both = S::EXTENDED_SRGB | S::EXTENDED_SRGB_LINEAR | S::SRGB;
        let linear = Some(SurfaceColorSpace::ExtendedSrgbLinear);
        assert_eq!(hdr_space(both), linear);
        assert_eq!(
            hdr_space(S::EXTENDED_SRGB),
            Some(SurfaceColorSpace::ExtendedSrgb)
        );
        assert_eq!(hdr_space(S::SRGB), None);
    }
}
