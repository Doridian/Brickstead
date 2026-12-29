//! The beams of lighthouses' lamps, sweeping round over all else: which
//! there are and which way each points, which the clock says, so everybody
//! sees them alike and the server needn't; and drawing them
//! (shaders/beams.wgsl). They light the air, not what they fall on: that
//! would want what each sees worked out anew every frame.

use std::f64::consts::TAU;

use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::slab;
use glam::{DQuat, DVec3, I64Vec3};

use super::Renderer;
use super::frame::{Frame, over};
use super::layouts::Layouts;
use super::world::World;
use crate::post::SCENE;

/// How many are drawn at most, the nearest: `MOST` lamps in one place cover
/// the screen as often.
const MOST: usize = 16;
/// Further off than this (units) they aren't: fog has all of them there.
const SEEN: f64 = 30_000.0;
/// Seconds a turn takes.
const TURN: f64 = 12.0;

/// One of them: from where, and which way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Beam {
    at: DVec3,
    along: DVec3,
}

/// How far round the lamp at `at` (as built) is after `secs`: each starts
/// somewhere else, or those along a coast would all turn as one.
fn turned(at: DVec3, secs: f64) -> f64 {
    let from = (at.x * 0.0137 + at.z * 0.0311).rem_euclid(1.0);
    (secs / TURN + from).fract() * TAU
}

impl World {
    /// Turn the lamps' mirrors to where they are at `secs`, those that are
    /// `lit`, and find the beams `eye` may see.
    fn sweep(&mut self, eye: DVec3, secs: f64, lit: impl Fn(I64Vec3) -> bool) {
        self.beams.clear();
        for &(at, pivot, axis, along, _) in self.turners.values().flatten() {
            if let Some(along) = along.filter(|_| lit(at)) {
                let angle = turned(pivot, secs);
                self.turned.insert(at, angle);
                let along = DQuat::from_axis_angle(axis, angle) * along;
                self.beams.push(Beam { at: pivot, along });
            }
        }
        for c in self.constructs.values_mut() {
            for p in &mut c.parts {
                if let Some(s) = p.sweep.filter(|s| s.lit) {
                    p.angle = turned(p.pivot, secs);
                    let (at, rot) = c.glide.place(p.pivot);
                    let along = rot * DQuat::from_axis_angle(p.axis, p.angle) * s.along;
                    self.beams.push(Beam { at, along });
                }
            }
        }
        // Those too far off for their bricks. A node may be there along with
        // those it's made way for.
        for &at in self.lighthouses.values().flatten() {
            let there = slab(SectionPos::containing(at.as_i64vec3()));
            let had = |b: &Beam| (b.at - at).with_y(0.0).length() < 1.0;
            if self.whole.contains(&there) || self.beams.iter().any(had) {
                continue;
            }
            let along = DQuat::from_rotation_y(turned(at, secs)) * DVec3::Z;
            self.beams.push(Beam { at, along });
        }
        let off = |b: &Beam| b.at.distance(eye);
        self.beams.retain(|b| off(b) < SEEN);
        self.beams.sort_by(|a, b| off(a).total_cmp(&off(b)));
        self.beams.truncate(MOST);
    }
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
            size: (MOST * size_of::<[[f32; 4]; 2]>()) as u64,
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
    /// Turn lighthouses' lamps to where they are at `secs`, by the clock all
    /// go by; `lit` says which of those standing in the world are.
    pub fn sweep(&mut self, eye: DVec3, secs: f64, lit: impl Fn(I64Vec3) -> bool) {
        self.world.sweep(eye, secs, lit);
        if self.world.beams.is_empty() {
            return;
        }
        let of = |b: &Beam| {
            let ([x, y, z], [i, j, k]) = (
                (b.at - eye).as_vec3().to_array(),
                b.along.as_vec3().to_array(),
            );
            [[x, y, z, 0.0], [i, j, k, 0.0]]
        };
        let all: Vec<[[f32; 4]; 2]> = self.world.beams.iter().map(of).collect();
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
    use crate::lod::LodKey;

    #[test]
    fn a_lamp_turns_once_in_its_time_and_not_as_its_neighbours() {
        let at = DVec3::new(1080.0, 60.0, -92_073.0);
        let by = |a: f64, b: f64| (a - b).rem_euclid(TAU);
        assert!((by(turned(at, 1e6 + TURN / 4.0), turned(at, 1e6)) - TAU / 4.0).abs() < 1e-6);
        let other = at + DVec3::X * 1900.0;
        assert!(by(turned(at, 0.0), turned(other, 0.0)) > 0.01);
    }

    #[test]
    fn a_lighthouse_far_off_has_one_beam_till_its_bricks_are_here() {
        let mut world = World::default();
        let at = DVec3::new(9000.0, 200.0, 300.0);
        let there = slab(SectionPos::containing(at.as_i64vec3()));
        let key = |level| LodKey {
            layer: there.0,
            level,
            x: 0,
            z: 0,
        };
        world.lighthouses.insert(key(3), vec![at]);
        world.lighthouses.insert(key(4), vec![at]);
        world.sweep(DVec3::ZERO, 5.0, |_| true);
        assert_eq!(world.beams.len(), 1);
        assert!(world.beams[0].along.y.abs() < 1e-9);
        world.whole.insert(there);
        world.sweep(DVec3::ZERO, 5.0, |_| true);
        assert!(world.beams.is_empty(), "its own lamp says if it's lit");
    }
}
