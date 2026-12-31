//! The sun's shadow map: what near the camera the sun sees first.

use std::cell::Cell;

use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE};
use glam::{DVec3, Mat4, Vec3};

use super::Renderer;
use super::drawn::Drawn;
use super::far_shadow::FarShadow;
use super::frame::Frame;
use super::layouts::Layouts;
use super::meshes::draw_faces;
use super::targets::DEPTH_FORMAT;
use crate::camera::Frustum;

/// The sun's shadow map: its size in texels and the half-width it covers
/// around the camera (units), for each of `graphics::SHADOWS`.
const SHADOWS: [(u32, f64); 3] = [(16, 1000.0), (1024, 1000.0), (2048, 1600.0)];
/// The depth it spans.
const SHADOW_DEPTH: f64 = 6000.0;
/// How far the sun turns (radians) before the shadow map follows.
const SHADOW_SUN_STEP: f32 = 0.005;
/// Plants on the ground cast shadows only nearer than this.
const GRASS_SHADOWS: f32 = 500.0;

pub(super) struct Shadow {
    /// What's further off than this one reaches.
    pub(super) far: FarShadow,
    map: wgpu::TextureView,
    /// For the lit passes to read it by.
    pub(super) bind: wgpu::BindGroup,
    /// The sun's direction it was last turned to.
    sun: Vec3,
    size: u32,
    range: f64,
    /// Which of `graphics::SHADOWS`: all are drawn each frame, few every
    /// other, and none once, to be empty.
    quality: u16,
    /// Whether to draw it this frame.
    due: bool,
    /// Where the camera was when it was last drawn, and its clip space then.
    drawn: Cell<Option<(DVec3, Mat4)>>,
}

impl Shadow {
    pub(super) fn new(device: &wgpu::Device, layouts: &Layouts, quality: u16) -> Self {
        let (size, range) = SHADOWS[(quality as usize).min(SHADOWS.len() - 1)];
        let map = map(device, "shadow map", size);
        let far = FarShadow::new(device, quality);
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
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&far.map),
                },
            ],
        });
        Self {
            far,
            map,
            bind,
            sun: Vec3::ZERO,
            size,
            range,
            quality,
            due: true,
            drawn: Default::default(),
        }
    }

    /// Follow the sun, now towards `sun`: only in steps, as every turn moves
    /// the texel grid it's snapped to, and turning a little each frame
    /// makes shadow edges jitter by a texel.
    pub(super) fn follow(&mut self, sun: Vec3, cam: DVec3) {
        let turned = self.sun.angle_between(sun);
        // The first frame's angle is NaN (from zero): take the sun then too.
        let turned = turned.is_nan() || turned > SHADOW_SUN_STEP;
        if turned {
            self.sun = sun;
        }
        self.far.follow(cam, turned && sun != Vec3::ZERO);
        self.due = self.drawn.get().is_none()
            || match self.quality {
                0 => false,
                1 => !self.due,
                _ => true,
            };
    }

    /// Camera-relative position to its clip space, for a camera at `cam`.
    pub(super) fn proj(&self, cam: DVec3) -> Mat4 {
        match self.drawn.get().filter(|_| !self.due) {
            Some((eye, proj)) => proj * Mat4::from_translation((cam - eye).as_vec3()),
            None => self.proj_from(cam),
        }
    }

    pub(super) fn sun(&self) -> Vec3 {
        self.sun
    }

    /// The same for the far one.
    pub(super) fn far_proj(&self, cam: DVec3) -> Mat4 {
        self.far.proj(self.sun, cam)
    }

    fn proj_from(&self, cam: DVec3) -> Mat4 {
        let span = Span {
            size: self.size,
            range: self.range,
            depth: SHADOW_DEPTH,
        };
        from_sun(self.sun, cam, span)
    }
}

/// How much of the world a shadow map covers, and how finely.
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub size: u32,
    /// The half-width it covers around the camera (units), and the depth.
    pub range: f64,
    pub depth: f64,
}

pub(super) fn map(device: &wgpu::Device, label: &str, size: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

/// Camera-relative position to clip space: an orthographic view down the
/// rays of `sun`, centred on the camera and snapped to whole texels in world
/// space so shadows don't shimmer as the camera moves.
pub(super) fn from_sun(sun: Vec3, cam: DVec3, span: Span) -> Mat4 {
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
    let texel = 2.0 * span.range / span.size as f64;
    let off = |axis: DVec3| cam.dot(axis).rem_euclid(texel);
    let centre = -(right * off(right) + up * off(up));
    // Camera-relative values are small, so f32 is exact enough from here.
    let eye = (centre + dir * span.depth / 2.0).as_vec3();
    let view = glam::camera::rh::view::look_at_mat4(eye, centre.as_vec3(), up.as_vec3());
    let r = span.range as f32;
    let proj = glam::camera::rh::proj::directx::orthographic(-r, r, -r, r, 0.0, span.depth as f32);
    proj * view
}

impl Renderer {
    /// Draw everything near enough to cast into it, seen from the sun, if
    /// it's due.
    pub(super) fn draw_shadows(&self, frame: &mut Frame, drawn: &Drawn) {
        if !self.shadow.due {
            return;
        }
        let proj = self.shadow.proj_from(drawn.eye);
        self.shadow.drawn.set(Some((drawn.eye, proj)));
        let clear = wgpu::LoadOp::Clear(1.0);
        let depth = (&self.shadow.map, clear, wgpu::StoreOp::Store);
        let mut pass = frame.pass("shadow", &[], Some(depth));
        if self.shadow.quality == 0 {
            return;
        }
        pass.set_pipeline(&self.pipelines.shadow.faces);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        let frustum = Frustum::new(proj);
        let size = (SECTION_SIZE + MAX_BRICK_EXTENT) as f32;
        let casts = |i: u32| {
            let min = drawn.at(i);
            frustum.sees(min, min + Vec3::splat(size))
        };
        let casting: Vec<_> = drawn.sections().filter(|&(i, _)| casts(i)).collect();
        let moving = drawn.casting(&frustum);
        for &(i, g) in casting.iter().filter(|(_, g)| g.quads > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(&mut pass, 0..g.quads, i..i + 1);
        }
        for &(i, g) in moving.iter().filter(|(_, g)| g.quads > 0) {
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
        drawn.draw_figures(&mut pass, 0.0);
        drawn.draw_shades(&mut pass);
        for &(i, g) in moving.iter().filter(|(_, g)| g.free + g.grass_free > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(&mut pass, 0..g.free + g.grass_free, i..i + 1);
        }
        pass.set_pipeline(&self.pipelines.shadow.cables);
        let cables = casting.iter().copied().chain(moving.iter().copied());
        for (i, g) in cables.filter(|(_, g)| g.cables > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            pass.draw(0..g.cables, i..i + 1);
        }
    }
}
