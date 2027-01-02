//! The bricks that stand in the menus (`ui::menu::bricks`): a stack to pick
//! from, and the booklet's pictures. Each is meshed once, by a thread, and
//! kept; only where it is goes up with a frame.

use std::collections::HashMap;

use glam::Vec3;

use super::Renderer;
use super::meshes::GpuSection;
use super::plans::Shape;
use super::shared::Place;
use crate::plans::later::Later;
use crate::plans::model::Model;
use crate::ui::menu::bricks::{Standing as Stand, What};

#[derive(Default)]
pub(super) struct Standing {
    models: HashMap<What, Shape>,
    /// What's shown, and as what: something like it, until it's made.
    shown: Vec<(Stand, What)>,
    /// What's being made.
    making: Option<Later<Vec<(What, Model)>>>,
}

impl Standing {
    /// The parts shown, and where each goes in a window `h` high.
    pub(super) fn shown(&self, h: f32) -> impl Iterator<Item = (Place, &GpuSection)> {
        self.shown.iter().flat_map(move |(s, as_what)| {
            let parts = self.models.get(as_what).map(|m| &m.parts);
            let base = Vec3::new(s.base.x, h - s.base.y, 0.0);
            parts.into_iter().flatten().map(move |(at, g)| {
                let origin = base + s.rot * ((s.pos + at.as_vec3()) * s.scale);
                (Place::new(origin, s.scale, s.rot), g)
            })
        })
    }

    /// What there is to show for `what`, for now.
    fn as_what(&self, what: &What) -> Option<What> {
        if self.models.contains_key(what) {
            return Some(what.clone());
        }
        let before = self.shown.iter().map(|s| &s.1).find(|w| w.is_like(what));
        let like = before.or_else(|| self.models.keys().find(|w| w.is_like(what)));
        like.cloned()
    }
}

impl Renderer {
    /// Have these made, if they aren't, for when they're wanted.
    pub fn make_standing(&mut self, all: Vec<What>) {
        let made = self.standing.making.as_ref().and_then(Later::take);
        if let Some(made) = made {
            for (what, model) in made {
                let shape = self.shape(&model);
                self.standing.models.insert(what, shape);
            }
            self.standing.making = None;
        }
        if self.standing.making.as_ref().is_some_and(|m| !m.is_over()) {
            return;
        }
        let missing: Vec<What> = (all.into_iter())
            .filter(|w| !self.standing.models.contains_key(w))
            .collect();
        self.standing.making = (!missing.is_empty()).then(|| {
            Later::of("menu bricks", move || {
                let make = |w: What| {
                    let model = w.model();
                    (w, model)
                };
                missing.into_iter().map(make).collect()
            })
        });
    }

    /// Show these from this frame on.
    pub fn set_standing(&mut self, stands: Vec<Stand>) {
        if !stands.is_empty() {
            self.make_standing(stands.iter().map(|s| s.what.clone()).collect());
        }
        let shown = (stands.into_iter())
            .filter_map(|s| {
                let what = self.standing.as_what(&s.what)?;
                Some((s, what))
            })
            .collect();
        self.standing.shown = shown;
    }
}
