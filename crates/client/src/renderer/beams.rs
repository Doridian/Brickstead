//! Drawing the beams lamps throw (`terrain/beams.rs`) in the air
//! (shaders/beams.wgsl). What they fall on, the nearest of them light as other
//! lights that move about do (`sight/`).

use glam::DVec3;

use super::Renderer;
use super::frame::{Frame, over};
use super::layouts::Layouts;
use crate::post::SCENE;
use crate::terrain::Thrown;
use crate::tools::light::{Shines, Source};

/// How many are drawn at most, those that look the largest: `MOST` lamps in
/// one place cover the screen as often.
const MOST: usize = 32;
/// Further off than this (units) they aren't: fog has all of them there.
const SEEN: f64 = 38_000.0;
/// How much wider they get for each unit on, thrown by a mirror and not.
const WIDENS: [f32; 2] = [0.03, 0.2];

/// Of `all`, those to draw for `eye`, the ones that look the largest first.
fn seen(eye: DVec3, all: impl Iterator<Item = Thrown>) -> Vec<Thrown> {
    let large = |b: &Thrown| b.reach / b.at.distance(eye).max(1.0);
    let mut out: Vec<_> = all.filter(|b| b.at.distance(eye) < SEEN).collect();
    out.sort_by(|a, b| large(b).total_cmp(&large(a)));
    out.truncate(MOST);
    out
}

pub(super) struct Beams {
    /// The light in the air, and the lamp itself glaring at whom it points.
    air: wgpu::RenderPipeline,
    glare: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Beams {
    pub(super) fn new(device: &wgpu::Device, layouts: &Layouts) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("beams"),
            size: (MOST * size_of::<[[f32; 4]; 3]>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("beams"),
            layout: &layouts.beams,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("beams"),
            source: wgpu::ShaderSource::Wgsl(crate::shaders::BEAMS.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("beams"),
            bind_group_layouts: &[
                Some(&layouts.globals),
                Some(&layouts.beams),
                Some(&layouts.depth),
            ],
            immediate_size: 0,
        });
        // Their light is added to what's there.
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = |label, [vertex, fragment]: [&str; 2], cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE,
                        blend: Some(wgpu::BlendState {
                            color: add,
                            alpha: add,
                        }),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            air: pipeline("beams", ["vs_air", "fs_air"], Some(wgpu::Face::Front)),
            glare: pipeline("beams' glare", ["vs_glare", "fs_glare"], None),
            buffer,
            bind,
        }
    }
}

impl Renderer {
    /// Draw the beams of `all` that `eye` may see.
    pub fn set_beams(&mut self, eye: DVec3, all: impl Iterator<Item = Thrown>) {
        self.world.beams = seen(eye, all);
        if self.world.beams.is_empty() {
            return;
        }
        // Which of the lights drawn it is, if it's one.
        let lights = &self.world.hand_lights;
        let light = |b: &Thrown| {
            let is = |l: &Option<_>| {
                let (l, _): &(Shines, _) = l.as_ref()?;
                let beam = matches!(l.what, Source::Beam { .. });
                (beam && l.at.distance(b.at) < 20.0 && l.dir.dot(b.along) > 0.9).then_some(())
            };
            lights.iter().position(|l| is(l).is_some())
        };
        let of = |b: &Thrown| {
            let ([x, y, z], [i, j, k]) = (
                (b.at - eye).as_vec3().to_array(),
                b.along.as_vec3().to_array(),
            );
            let widens = WIDENS[usize::from(!b.mirror)];
            let light = light(b).map_or(-1.0, |i| i as f32);
            [
                [x, y, z, b.reach as f32],
                [i, j, k, widens],
                [light, 0.0, 0.0, 0.0],
            ]
        };
        let all: Vec<[[f32; 4]; 3]> = self.world.beams.iter().map(of).collect();
        (self.queue).write_buffer(&self.beams.buffer, 0, bytemuck::cast_slice(&all));
    }

    /// The beams, over the scene and the water: before glass, or a lamp room's
    /// panes would hide them.
    pub(super) fn draw_beams(&self, frame: &mut Frame) {
        let count = self.world.beams.len() as u32;
        if count == 0 {
            return;
        }
        let mut pass = frame.pass("beams", &[over(&self.targets.scene_view)], None);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        pass.set_bind_group(1, &self.beams.bind, &[]);
        pass.set_bind_group(2, &self.targets.depth_bind, &[]);
        pass.set_pipeline(&self.beams.air);
        pass.draw(0..60, 0..count);
        pass.set_pipeline(&self.beams.glare);
        pass.draw(0..6, 0..count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sight::Whose;

    #[test]
    fn many_small_lamps_near_do_not_hide_a_lighthouse_far_off() {
        let one = |x: f64, reach| Thrown {
            whose: Whose::Own,
            at: DVec3::X * x,
            along: DVec3::Z,
            soon: DVec3::Z,
            speed: 0.0,
            reach,
            mirror: reach > 5000.0,
        };
        let far = one(20_000.0, 9000.0);
        let near = (0..100).map(|i| one(4000.0 + i as f64, 1300.0));
        let all = seen(DVec3::ZERO, near.chain([far, one(50_000.0, 9000.0)]));
        assert_eq!(all.len(), MOST);
        assert!(all.contains(&far));
    }
}
