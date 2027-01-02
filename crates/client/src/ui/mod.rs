//! Flat rectangles over the frame, for the menus and panels in here: panels,
//! cells, colour swatches and pixel-font text, all as filled rectangles in
//! screen pixels.

pub mod bar;
pub mod book;
pub mod brick;
pub mod chat;
pub mod clipboard;
pub mod edit;
pub mod font;
pub mod gizmo;
pub mod goals;
pub mod hearts;
pub mod inventory;
pub mod library;
pub mod making;
pub mod menu;
pub mod options;
pub mod settings;
pub mod ways;
pub mod who;

use glam::Vec2;

/// A filled rectangle: top left corner and size in pixels (y down), and a
/// colour, linear RGB with straight alpha.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiRect {
    pub rect: [f32; 4],
    pub colour: [f32; 4],
}

impl UiRect {
    /// A rectangle in an sRGB colour (as written in a palette or picker).
    pub fn srgb(min: Vec2, size: Vec2, rgb: [f32; 3], alpha: f32) -> Self {
        let [r, g, b] = rgb.map(srgb_to_linear);
        Self {
            rect: [min.x, min.y, size.x, size.y],
            colour: [r, g, b, alpha],
        }
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// An outline `width` thick just inside `min`..`min + size`.
pub fn outline(out: &mut Vec<UiRect>, min: Vec2, size: Vec2, width: f32, rgb: [f32; 3], a: f32) {
    let w = width;
    out.push(UiRect::srgb(min, Vec2::new(size.x, w), rgb, a));
    out.push(UiRect::srgb(
        Vec2::new(min.x, min.y + size.y - w),
        Vec2::new(size.x, w),
        rgb,
        a,
    ));
    out.push(UiRect::srgb(
        Vec2::new(min.x, min.y + w),
        Vec2::new(w, size.y - 2.0 * w),
        rgb,
        a,
    ));
    out.push(UiRect::srgb(
        Vec2::new(min.x + size.x - w, min.y + w),
        Vec2::new(w, size.y - 2.0 * w),
        rgb,
        a,
    ));
}

/// Width of a font cell in font pixels (the glyph and a gap), and height.
pub const CELL: Vec2 = Vec2::new(6.0, 10.0);

/// `text` with its top left corner at `at`, each font pixel `px` screen
/// pixels, with a dark shadow down and to the right.
pub fn text(out: &mut Vec<UiRect>, at: Vec2, text: &str, px: f32, rgb: [f32; 3]) {
    glyphs(out, at + Vec2::splat(px), text, px, [0.0; 3], 0.8);
    plain_text(out, at, text, px, rgb);
}

/// The same without a shadow, for much of it on a dark panel.
pub fn plain_text(out: &mut Vec<UiRect>, at: Vec2, text: &str, px: f32, rgb: [f32; 3]) {
    glyphs(out, at, text, px, rgb, 1.0);
}

fn glyphs(out: &mut Vec<UiRect>, at: Vec2, text: &str, px: f32, colour: [f32; 3], alpha: f32) {
    for (col, c) in text.chars().enumerate() {
        let left = at.x + col as f32 * CELL.x * px;
        // The glyph sits one font pixel down in its cell.
        for y in 0..8 {
            // Runs of lit pixels along the row, one rectangle each.
            let mut x = 0;
            while x < 5 {
                if !crate::ui::font::lit(c, x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < 5 && crate::ui::font::lit(c, x, y) {
                    x += 1;
                }
                let min = Vec2::new(left + start as f32 * px, at.y + (y + 1) as f32 * px);
                out.push(UiRect::srgb(
                    min,
                    Vec2::new((x - start) as f32 * px, px),
                    colour,
                    alpha,
                ));
            }
        }
    }
}

/// How wide `text` is drawn at `px` screen pixels a font pixel.
pub fn text_width(text: &str, px: f32) -> f32 {
    text.chars().count() as f32 * CELL.x * px
}

/// Which rectangles: those under a menu's bricks, or those over them.
#[derive(Clone, Copy, Debug)]
pub enum Layer {
    Under,
    Over,
}

/// Rectangles, and the instance buffer they're in.
#[derive(Default)]
struct Rects {
    buffer: Option<wgpu::Buffer>,
    /// Rectangles the buffer holds room for.
    cap: usize,
    rects: Vec<UiRect>,
    /// What's in the buffer, and for how big a screen.
    sent: (Vec<UiRect>, Vec2),
}

/// The pipeline drawing the rectangles.
pub struct UiPass {
    pipeline: wgpu::RenderPipeline,
    layers: [Rects; 2],
}

impl UiPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<UiRect>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                })],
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
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layers: Default::default(),
        }
    }

    /// The rectangles to draw from now on, in pixels.
    pub fn set(&mut self, rects: &[UiRect], layer: Layer) {
        let to = &mut self.layers[layer as usize].rects;
        to.clear();
        to.extend_from_slice(rects);
    }

    /// Draw the rectangles over `view`, `screen` pixels in size.
    pub fn draw(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        screen: Vec2,
        layer: Layer,
    ) {
        let layer = &mut self.layers[layer as usize];
        if layer.rects.is_empty() {
            return;
        }
        if layer.buffer.is_none() || layer.cap < layer.rects.len() {
            layer.cap = layer.rects.len().next_power_of_two().max(256);
            layer.sent = Default::default();
            layer.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ui rects"),
                size: (layer.cap * std::mem::size_of::<UiRect>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buffer = layer.buffer.as_ref().expect("just made");
        // (A menu's mostly as it was the frame before.)
        if layer.sent.1 != screen || layer.sent.0 != layer.rects {
            // To clip space, y up.
            let clip: Vec<UiRect> = (layer.rects.iter())
                .map(|r| {
                    let [x, y, w, h] = r.rect;
                    UiRect {
                        rect: [
                            x / screen.x * 2.0 - 1.0,
                            1.0 - y / screen.y * 2.0,
                            w / screen.x * 2.0,
                            -h / screen.y * 2.0,
                        ],
                        colour: r.colour,
                    }
                })
                .collect();
            queue.write_buffer(buffer, 0, bytemuck::cast_slice(&clip));
            layer.sent.0.clone_from(&layer.rects);
            layer.sent.1 = screen;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..6, 0..layer.rects.len() as u32);
    }
}
