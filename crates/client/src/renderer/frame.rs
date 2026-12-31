//! A frame as it's recorded, pass by pass.

use wgpu::{LoadOp, StoreOp};

use crate::gpu_times::GpuTimes;

pub(super) type Colour<'a> = Option<wgpu::RenderPassColorAttachment<'a>>;

/// Draw over what's in `view`.
pub(super) fn over(view: &wgpu::TextureView) -> Colour<'_> {
    onto(view, LoadOp::Load)
}

/// Draw on `view`, cleared to `colour`.
pub(super) fn cleared(view: &wgpu::TextureView, colour: wgpu::Color) -> Colour<'_> {
    onto(view, LoadOp::Clear(colour))
}

fn onto(view: &wgpu::TextureView, load: LoadOp<wgpu::Color>) -> Colour<'_> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load,
            store: StoreOp::Store,
        },
    })
}

/// The depth a pass goes by, what it starts as, and whether it's kept.
pub(super) type Depth<'a> = (&'a wgpu::TextureView, LoadOp<f32>, StoreOp);

pub(super) struct Frame {
    pub(super) encoder: wgpu::CommandEncoder,
    pub(super) times: Option<GpuTimes>,
    /// The only part of the scene that's drawn, if not all of it: a corner,
    /// width and height.
    pub(super) within: Option<[u32; 4]>,
}

impl Frame {
    pub(super) fn new(device: &wgpu::Device, times: Option<GpuTimes>) -> Self {
        Self {
            encoder: device.create_command_encoder(&Default::default()),
            times,
            within: None,
        }
    }

    pub(super) fn pass(
        &mut self,
        name: &'static str,
        colours: &[Colour],
        depth: Option<Depth>,
    ) -> wgpu::RenderPass<'_> {
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(name),
            color_attachments: colours,
            depth_stencil_attachment: depth.map(|(view, load, store)| {
                wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations { load, store }),
                    stencil_ops: None,
                }
            }),
            timestamp_writes: self.times.as_mut().and_then(|t| t.pass(name)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // (The shadows are a map of their own.)
        if let Some([x, y, w, h]) = self.within.filter(|_| name != "shadow") {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass
    }
}
