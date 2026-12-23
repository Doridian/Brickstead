//! The sun's shadow map: what near the camera the sun sees first.

use glam::{DVec3, Vec3};
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE};

use super::Renderer;
use super::drawn::Drawn;
use super::frame::Frame;
use super::layouts::Layouts;
use super::meshes::draw_faces;
use super::targets::DEPTH_FORMAT;
use crate::camera::Frustum;

/// The sun's shadow map: its size in texels, the half-width it covers
/// around the camera and the depth it spans (units).
const SHADOW_SIZE: u32 = 2048;
const SHADOW_RANGE: f64 = 1600.0;
const SHADOW_DEPTH: f64 = 6000.0;
/// How far the sun turns (radians) before the shadow map follows.
const SHADOW_SUN_STEP: f32 = 0.005;
/// Plants on the ground cast shadows only nearer than this.
const GRASS_SHADOWS: f32 = 500.0;

pub(super) struct Shadow {
    map: wgpu::TextureView,
    /// For the lit passes to read it by.
    pub(super) bind: wgpu::BindGroup,
    /// The sun's direction it was last turned to.
    sun: Vec3,
}

impl Shadow {
    pub(super) fn new(device: &wgpu::Device, layouts: &Layouts) -> Self {
        let map = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow map"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow map"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow map"),
            layout: &layouts.shadow,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&map),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            map,
            bind,
            sun: Vec3::ZERO,
        }
    }

    /// Follow the sun, now towards `sun`: only in steps, as every turn moves
    /// the texel grid it's snapped to, and turning a little each frame
    /// makes shadow edges jitter by a texel.
    pub(super) fn follow(&mut self, sun: Vec3) {
        let turned = self.sun.angle_between(sun);
        // The first frame's angle is NaN (from zero): take the sun then too.
        if turned.is_nan() || turned > SHADOW_SUN_STEP {
            self.sun = sun;
        }
    }

    /// Camera-relative position to its clip space, for a camera at `cam`.
    pub(super) fn proj(&self, cam: DVec3) -> glam::Mat4 {
        proj(cam, self.sun)
    }
}

/// Camera-relative position to the shadow map's clip space: an
/// orthographic view down the sun's rays, centred on the camera and
/// snapped to whole texels in world space so shadows don't shimmer as the
/// camera moves.
fn proj(cam: DVec3, sun: Vec3) -> glam::Mat4 {
    let dir = if sun.length_squared() > 1e-8 {
        sun.normalize().as_dvec3()
    } else {
        DVec3::Y
    };
    let up = if dir.y.abs() > 0.99 {
        DVec3::Z
    } else {
        DVec3::Y
    };
    let right = up.cross(dir).normalize();
    let up = dir.cross(right);
    // Where the camera falls between texels, along the map's axes.
    let texel = 2.0 * SHADOW_RANGE / SHADOW_SIZE as f64;
    let off = |axis: DVec3| cam.dot(axis).rem_euclid(texel);
    let centre = -(right * off(right) + up * off(up));
    // Camera-relative values are small, so f32 is exact enough from here.
    let eye = (centre + dir * SHADOW_DEPTH / 2.0).as_vec3();
    let view = glam::camera::rh::view::look_at_mat4(eye, centre.as_vec3(), up.as_vec3());
    let r = SHADOW_RANGE as f32;
    let proj =
        glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.0, SHADOW_DEPTH as f32);
    proj * view
}

impl Renderer {
    /// Draw everything near enough to cast into it, seen from the sun.
    pub(super) fn draw_shadows(&self, frame: &mut Frame, drawn: &Drawn) {
        let clear = wgpu::LoadOp::Clear(1.0);
        let depth = (&self.shadow.map, clear, wgpu::StoreOp::Store);
        let mut pass = frame.pass("shadow", &[], Some(depth));
        pass.set_pipeline(&self.pipelines.shadow.faces);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        let frustum = Frustum::new(self.shadow.proj(drawn.eye));
        let size = (SECTION_SIZE + MAX_BRICK_EXTENT) as f32;
        let casts = |i: u32| {
            let min = drawn.at(i);
            frustum.sees(min, min + Vec3::splat(size))
        };
        let casting: Vec<_> = drawn.sections().filter(|&(i, _)| casts(i)).collect();
        for &(i, g) in casting.iter().filter(|(_, g)| g.quads > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(&mut pass, 0..g.quads, i..i + 1);
        }
        for (i, g) in drawn.casting().filter(|(_, g)| g.quads > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(&mut pass, 0..g.quads, i..i + 1);
        }
        pass.set_pipeline(&self.pipelines.shadow.free);
        for &(i, g) in &casting {
            let n = drawn.free_within(i, g, GRASS_SHADOWS);
            if n > 0 {
                pass.set_bind_group(1, &g.bind, &[]);
                draw_faces(&mut pass, 0..n, i..i + 1);
            }
        }
        drawn.draw_figures(&mut pass);
        for (i, g) in drawn.casting().filter(|(_, g)| g.free + g.grass_free > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(&mut pass, 0..g.free + g.grass_free, i..i + 1);
        }
        pass.set_pipeline(&self.pipelines.shadow.cables);
        let cables = casting.iter().copied().chain(drawn.casting());
        for (i, g) in cables.filter(|(_, g)| g.cables > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            pass.draw(0..g.cables, i..i + 1);
        }
    }
}
