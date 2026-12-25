//! The preview of what a right click would build, and round it which keys
//! turn it.

use superbrick_common::orientation::Orientation;
use superbrick_common::world::World;

use super::App;
use crate::build::Builder;
use crate::cables;
use crate::input::bindings::Act;
use crate::mesh::{SectionMesh, mesh_section};
use crate::ui::gizmo::{Turn, gizmo};

impl App {
    /// Point the placement preview at where a right click would build.
    pub(super) fn update_ghost(&mut self) {
        let (eye, dir) = self.aim();
        if let Some(spool) = self.spool() {
            let cable = self.cable_preview(spool, eye, dir);
            if cable == self.ghost_cable && self.ghost.is_none() {
                return;
            }
            self.ghost = None;
            self.ghost_cable = cable;
            let Some(renderer) = &mut self.renderer else {
                return;
            };
            let mesh = cable.zip(self.session.terrain()).map(|(c, t)| {
                let mut mesh = SectionMesh::default();
                let origin = c.section().origin();
                let (pts, _) = cables::draped(t.registry(), t.world(), &c, origin);
                // A ghost is see-through anyway: its glass drawn with it.
                let mut glass = Vec::new();
                cables::mesh_cable(&mut mesh.cables, &mut glass, &c, origin, pts);
                mesh.cables.extend(glass);
                (c.section(), mesh)
            });
            renderer.set_ghost(mesh.as_ref().map(|(p, m)| (*p, m)));
            renderer.set_gizmo(None);
            self.gizmo_keys.clear();
            return;
        }
        if self.ghost_cable.take().is_some() {
            self.cable_start = None;
            if let Some(renderer) = &mut self.renderer {
                renderer.set_ghost(None);
            }
        }
        // Shown where it would go even where it doesn't fit (so turning
        // it shows what's happening), but tinted red there.
        let blocked = self.aimed_construct().is_some();
        let (brick, fits) = self
            .session
            .terrain()
            .and_then(|t| {
                let b = (self.builder.place_brick(t, eye, dir))
                    .filter(|_| !self.is_dead() && !self.session.looks_on())?;
                Some((b, !blocked && t.can_place(&b) && !self.inside_player(t, &b)))
            })
            .map_or((None, false), |(b, f)| (Some(b), f));
        // Locked pointer, or a scripted screenshot. (A plan has a ghost of its
        // own.)
        let planning =
            self.plans.wants_hands() || self.shaping.is_pulling() || self.shaping.way.brushes();
        let showing = self.grabbed || (self.dev.picture.is_some() && !self.dev.no_ghost);
        let brick = brick.filter(|_| showing && !planning);
        self.show_image(brick);
        let tip = self.tip_axis();
        if let Some(renderer) = &mut self.renderer {
            renderer.set_ghost_fits(fits);
        }
        if brick == self.ghost && tip == self.ghost_tip {
            return;
        }
        // Turned: drawn turning from how it was.
        let turned = match (self.ghost, brick) {
            (Some(old), Some(new))
                if old.kind.shape == new.kind.shape && old.orient != new.orient =>
            {
                Some((new, new.orient.quat() * old.orient.quat().inverse()))
            }
            _ => None,
        };
        self.ghost = brick;
        self.ghost_tip = tip;
        let (Some(renderer), Some(terrain)) = (&mut self.renderer, self.session.terrain()) else {
            return;
        };
        let reg = terrain.registry();
        let mesh = brick.and_then(|b| {
            let mut world = World::new();
            let r = world.place(reg, b).ok()?;
            Some((r.section, mesh_section(reg, &world, r.section)))
        });
        renderer.set_ghost(mesh.as_ref().map(|(p, m)| (*p, m)));
        if let Some((b, turn)) = turned
            && let Some(s) = reg.get(b.kind.shape)
        {
            let bounds = s.placed_bounds(b.orient);
            let pivot = b.pos.as_dvec3() + (bounds.min + bounds.max).as_dvec3() / 2.0;
            renderer.turn_ghost(pivot, turn);
        }
        let bounds = brick.and_then(|b| {
            let bounds = reg.get(b.kind.shape)?.placed_bounds(b.orient);
            Some((
                (b.pos + bounds.min.as_i64vec3()).as_dvec3(),
                (b.pos + bounds.max.as_i64vec3()).as_dvec3(),
            ))
        });
        // Round it, what the keys for that would do to it.
        let gizmo = bounds.map(|(lo, hi)| {
            gizmo(
                lo,
                hi,
                &[
                    Turn {
                        axis: Builder::TURN_AXIS,
                        step: Orientation::yaw(1),
                        key: self.menu.options.keys.name(Act::Turn),
                        colour: superbrick_common::colour::YELLOW,
                    },
                    Turn {
                        axis: tip,
                        step: crate::build::quarter_turn(tip),
                        key: self.menu.options.keys.name(Act::Tip),
                        colour: superbrick_common::colour::MEDIUM_BLUE,
                    },
                ],
            )
        });
        renderer.set_gizmo(gizmo.as_ref().map(|g| (g.section, &g.mesh)));
        self.gizmo_keys = gizmo.map_or_else(Vec::new, |g| g.keys);
    }
}
