//! The far shadow map: what shades the land from further off than the near one
//! (`shadow.rs`) reaches, such as mountains, morning and evening, and towers.
//!
//! It's drawn from the same meshes as the land itself, so what players have
//! built or dug casts its shadow too. That's some 1500 draws, so it's drawn
//! again only once the sun has turned, the camera has gone some way, or a mesh
//! is another one, and not each frame.

use std::cell::Cell;

use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE};
use glam::{DVec3, Mat4, Vec3};

use super::Renderer;
use super::drawn::Drawn;
use super::frame::Frame;
use super::shadow::{Span, from_sun};
use crate::camera::Frustum;

/// How large it is in texels, for each of `graphics::SHADOWS`.
const SIZES: [u32; 3] = [16, 1024, 2048];
/// The half-width it covers around the camera, and the depth it spans (units):
/// as far as mountains show through the haze.
const RANGE: f64 = 24_000.0;
const DEPTH: f64 = 60_000.0;
/// How far the camera goes before it's drawn again.
const GONE: f64 = RANGE / 32.0;
/// How many frames it's left as it is at least, but if the sun has turned.
const REST: u32 = 20;

pub(super) struct FarShadow {
    pub(super) map: wgpu::TextureView,
    span: Span,
    /// Nothing's drawn into it: shadows are off.
    off: bool,
    due: bool,
    /// Frames since it was drawn, and whether a mesh has changed since.
    rested: Cell<u32>,
    stale: Cell<bool>,
    drawn: Cell<Option<(DVec3, Mat4)>>,
}

impl FarShadow {
    pub(super) fn new(device: &wgpu::Device, quality: u16) -> Self {
        let size = SIZES[(quality as usize).min(SIZES.len() - 1)];
        Self {
            map: super::shadow::map(device, "far shadow map", size),
            span: Span {
                size,
                range: RANGE,
                depth: DEPTH,
            },
            off: quality == 0,
            due: true,
            rested: Cell::new(0),
            stale: Cell::new(false),
            drawn: Cell::default(),
        }
    }

    /// Something it may show isn't as it was.
    pub(super) fn touch(&self) {
        self.stale.set(true);
    }

    /// A frame from `cam` comes, and whether the sun has `turned`.
    pub(super) fn follow(&mut self, cam: DVec3, turned: bool) {
        self.rested.set(self.rested.get().saturating_add(1));
        self.due = match self.drawn.get() {
            None => true,
            Some(_) if self.off => false,
            Some((eye, _)) => {
                let gone = eye.distance(cam);
                turned
                    || gone > RANGE / 4.0
                    || self.rested.get() > REST && (self.stale.get() || gone > GONE)
            }
        };
    }

    /// As `Shadow::proj`.
    pub(super) fn proj(&self, sun: Vec3, cam: DVec3) -> Mat4 {
        match self.drawn.get().filter(|_| !self.due) {
            Some((eye, proj)) => proj * Mat4::from_translation((cam - eye).as_vec3()),
            None => from_sun(sun, cam, self.span),
        }
    }
}

impl Renderer {
    /// Draw the land and what stands on it, seen from the sun, if it's due.
    /// (Slopes and other odd shapes are left out near by, where a texel is as
    /// wide as they are.)
    pub(super) fn draw_far_shadows(&self, frame: &mut Frame, drawn: &Drawn) {
        let far = &self.shadow.far;
        if !far.due {
            return;
        }
        let proj = from_sun(self.shadow.sun(), drawn.eye, far.span);
        far.drawn.set(Some((drawn.eye, proj)));
        far.rested.set(0);
        far.stale.set(false);
        let clear = wgpu::LoadOp::Clear(1.0);
        let depth = (&far.map, clear, wgpu::StoreOp::Store);
        let mut pass = frame.pass("far shadow", &[], Some(depth));
        if far.off {
            return;
        }
        pass.set_pipeline(&self.pipelines.shadow.far);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        let frustum = Frustum::new(proj);
        let size = Vec3::splat((SECTION_SIZE + MAX_BRICK_EXTENT) as f32);
        let sections =
            (drawn.sections().filter(|(_, g)| !g.buried())).map(|(i, g)| (i, g, g.quads, size));
        // (Its water comes last, and lies flat.)
        let lods = (drawn.all_far()).map(|(i, f)| {
            (
                i,
                &f.mesh,
                f.mesh.quads - f.mesh.clear_quads,
                f.extent.as_vec3(),
            )
        });
        for (i, g, quads, size) in sections.chain(lods) {
            let min = drawn.at(i);
            if quads > 0 && frustum.sees(min, min + size) {
                for run in g.sunny(self.shadow.sun()) {
                    g.draw_quads(&mut pass, run.start..run.end.min(quads), i..i + 1);
                }
            }
        }
    }
}
