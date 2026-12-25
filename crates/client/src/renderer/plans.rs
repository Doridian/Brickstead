//! Plans (docs/building.md §2) on the screen: their pictures among the
//! menus, and in the world the ghost of one that's being set down, what of it
//! has no room, and the frame round a box that's marked.
//!
//! Each is meshed once, elsewhere, and only its place changes from frame to
//! frame.

use std::collections::HashMap;

use glam::{DVec3, Quat, Vec2, Vec3};
use wgpu::{LoadOp, StoreOp};

use super::Renderer;
use super::drawn::{Draw, Drawn};
use super::frame::{Frame, over};
use super::meshes::{GpuSection, draw_whole};
use super::shared::Place;
use crate::plans::model::Model;
use crate::plans::pictures::{Change, Which};

/// A model on the GPU.
pub(super) struct Shape {
    pub(super) parts: Vec<(DVec3, GpuSection)>,
    size: Vec3,
}

/// Where a plan's picture goes: the middle of its cell in window pixels (y
/// down), how big that is, and how it's turned: about the vertical, and
/// towards who looks (radians).
#[derive(Clone, Copy, Debug)]
pub struct PlanPicture {
    pub which: Which,
    pub centre: Vec2,
    pub room: Vec2,
    pub turn: f32,
    pub tilt: f32,
}

#[derive(Default)]
pub(super) struct Plans {
    models: HashMap<Which, Shape>,
    pictures: Vec<PlanPicture>,
    /// What's shown in the world: the plan, what of it has no room, and
    /// where its lowest corner is; and the frame round a box, and where that
    /// is.
    pub(super) ghost: Option<Shape>,
    pub(super) blocked: Option<Shape>,
    pub(super) corner: DVec3,
    pub(super) frame: Option<(DVec3, Shape)>,
}

/// What a frame draws of them in the world.
#[derive(Default)]
pub(super) struct Ghosts<'a> {
    pub(super) ghost: Vec<Draw<'a>>,
    pub(super) blocked: Vec<Draw<'a>>,
    pub(super) frame: Vec<Draw<'a>>,
}

impl Plans {
    /// Forget what's of the world being left.
    pub(super) fn clear(&mut self) {
        (self.ghost, self.blocked, self.frame) = (None, None, None);
    }

    /// The parts of the pictures shown, and where each goes in a window `h`
    /// high.
    pub(super) fn shown(&self, h: f32) -> impl Iterator<Item = (Place, &GpuSection)> {
        self.pictures.iter().flat_map(move |p| {
            let shape = self.models.get(&p.which);
            shape.into_iter().flat_map(move |s| {
                let rot = Quat::from_rotation_x(p.tilt) * Quat::from_rotation_y(p.turn);
                // As big as fits whichever way it's turned about the vertical.
                let across = s.size.with_y(0.0).length().max(1.0);
                let (sin, cos) = p.tilt.abs().sin_cos();
                let high = s.size.y * cos + across * sin;
                // (Small things look small, a little.)
                let fits = p.room / Vec2::new(across, high.max(1.0));
                let scale = fits.min_element().min(p.room.min_element() / 30.0);
                let middle = Vec3::new(p.centre.x, h - p.centre.y, 0.0);
                let middle = middle - rot * (s.size / 2.0 * scale);
                s.parts.iter().map(move |(at, g)| {
                    let origin = middle + rot * (at.as_vec3() * scale);
                    (Place::new(origin, scale, rot), g)
                })
            })
        })
    }

    /// What there is in the world, seen from `eye`: each part that's in view
    /// (as `sees` has it) is put among `places`.
    pub(super) fn ghosts<'a>(
        &'a self,
        eye: DVec3,
        places: &mut Vec<Place>,
        sees: impl Fn(Vec3) -> bool,
    ) -> Ghosts<'a> {
        let mut put = |shape: Option<&'a Shape>, corner: DVec3| -> Vec<Draw<'a>> {
            let mut seen = Vec::new();
            for (at, g) in shape.into_iter().flat_map(|s| &s.parts) {
                let origin = (corner + *at - eye).as_vec3();
                if sees(origin) {
                    places.push(Place::new(origin, 1.0, Quat::IDENTITY));
                    seen.push((places.len() as u32 - 1, g));
                }
            }
            seen
        };
        let frame = self.frame.as_ref();
        Ghosts {
            ghost: put(self.ghost.as_ref(), self.corner),
            blocked: put(self.blocked.as_ref(), self.corner),
            frame: put(frame.map(|f| &f.1), frame.map_or(DVec3::ZERO, |f| f.0)),
        }
    }
}

impl Renderer {
    fn shape(&self, model: &Model) -> Shape {
        let parts = model.parts.iter();
        Shape {
            parts: parts.map(|(at, m)| (*at, self.meshes.take(m))).collect(),
            size: model.size.as_vec3(),
        }
    }

    /// A picture's there to be shown, or no longer.
    pub fn change_picture(&mut self, change: Change) {
        match change {
            Change::Show(which, model) => {
                let shape = self.shape(&model);
                self.plans.models.insert(which, shape);
            }
            Change::Forget(which) => {
                self.plans.models.remove(&which);
            }
        }
    }

    /// The pictures of plans to show from this frame on.
    pub fn set_pictures(&mut self, pictures: Vec<PlanPicture>) {
        self.plans.pictures = pictures;
    }

    /// No pictures are to be shown for a while.
    pub fn forget_pictures(&mut self) {
        self.plans.pictures.clear();
        self.plans.models.clear();
    }

    /// Show the ghost of a plan, or none; nothing of it is said to have no
    /// room yet.
    pub fn set_plan_ghost(&mut self, model: Option<&Model>) {
        self.plans.ghost = model.map(|m| self.shape(m));
        self.plans.blocked = None;
    }

    /// What of it has no room.
    pub fn set_blocked(&mut self, model: Option<&Model>) {
        self.plans.blocked = model.map(|m| self.shape(m));
    }

    /// Where the lowest corner of the ghost is.
    pub fn move_plan_ghost(&mut self, corner: DVec3) {
        self.plans.corner = corner;
    }

    /// Show a frame in the world whose lowest corner is there, or none.
    pub fn set_frame(&mut self, frame: Option<(DVec3, &Model)>) {
        self.plans.frame = frame.map(|(at, m)| (at, self.shape(m)));
    }

    /// The ghost of a plan and the frame round a box, over all else in the
    /// world: first how deep it is, so that only what's nearest of it shows.
    /// `depth` still has the scene's.
    pub(super) fn draw_ghosts(&self, frame: &mut Frame, drawn: &Drawn) {
        let Ghosts {
            ghost,
            blocked,
            frame: bars,
        } = &drawn.ghosts;
        if drawn.no_ghosts() {
            return;
        }
        let begin = |pass: &mut wgpu::RenderPass| {
            pass.set_bind_group(0, &self.shared.bind, &[]);
            self.meshes.corners.bind(pass);
            pass.set_bind_group(2, &self.shadow.bind, &[]);
        };
        let depth = (&self.targets.depth, LoadOp::Load, StoreOp::Store);
        let mut pass = frame.pass("ghost depth", &[], Some(depth));
        begin(&mut pass);
        draw_whole(&mut pass, ghost, &self.pipelines.glass_depth);
        drop(pass);
        let depth = (&self.targets.depth, LoadOp::Load, StoreOp::Discard);
        let colours = [over(&self.targets.scene_view)];
        let mut pass = frame.pass("ghosts", &colours, Some(depth));
        begin(&mut pass);
        draw_whole(&mut pass, ghost, &self.pipelines.plan_ghost);
        draw_whole(&mut pass, blocked, &self.pipelines.plan_ghost);
        draw_whole(&mut pass, bars, &self.pipelines.whole);
        for &(i, g) in ghost.iter().filter(|(_, g)| g.cables + g.glass_cables > 0) {
            pass.set_pipeline(&self.pipelines.ghost_cable);
            pass.set_bind_group(1, &g.bind, &[]);
            pass.draw(0..g.cables + g.glass_cables, i..i + 1);
        }
    }
}
