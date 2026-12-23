//! What's drawn over the world: the hotbar, the inventory, the chat, open
//! settings, the menus and the debug overlay.

use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::{Brick, World};
use web_time::Instant;

use super::App;
use crate::mesh::mesh_section;

/// One brick of `shape` in `colour`, meshed on its own for the hotbar, with
/// the middle and size of its bounds in the mesh's frame.
pub(super) fn hotbar_brick(
    reg: &ShapeRegistry,
    shape: superbrick_common::shape::ShapeId,
    colour: u16,
) -> Option<(crate::mesh::SectionMesh, glam::Vec3, glam::Vec3)> {
    let bounds = reg.get(shape)?.bounds;
    let pos = glam::I64Vec3::splat(100);
    let mut world = World::new();
    world
        .place(
            reg,
            Brick {
                kind: superbrick_common::shape::BrickKind {
                    shape,
                    colour: superbrick_common::shape::Colour(colour),
                },
                pos,
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            },
        )
        .ok()?;
    let mesh = mesh_section(
        reg,
        &world,
        superbrick_common::lattice::SectionPos(Default::default()),
    );
    let (min, max) = (bounds.min.as_vec3(), bounds.max.as_vec3());
    Some((mesh, pos.as_vec3() + (min + max) / 2.0, max - min))
}

impl App {
    /// The menu, or while playing all that's over the world.
    pub(super) fn show_ui(&mut self) {
        let Some(r) = &mut self.renderer else {
            return;
        };
        if self.menu.is_open() {
            self.menu.hdr = r.hdr().map(crate::post::label);
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.menu.lan = self.session.lan();
            }
            self.menu.update();
            r.set_ui(&self.menu.draw(r.size(), self.session.is_playing()));
            r.set_overlay_shown(false);
            self.menu_drawn = true;
            return;
        }
        if std::mem::take(&mut self.menu_drawn) {
            r.set_ui(&[]);
        }
        r.set_overlay_shown(true);
        self.update_ghost();
        self.update_hud();
        let Some(r) = &mut self.renderer else {
            return;
        };
        if self.chat.is_typing() {
            r.set_ui(&self.chat.draw(r.size()));
            self.chat_drawn = true;
        } else if std::mem::take(&mut self.chat_drawn) {
            r.set_ui(&[]);
        }
    }

    /// What's been said, and where we are if that's asked for.
    pub(super) fn show_text(&mut self, now: Instant) {
        let debug = self.debug.then(|| self.debug_lines());
        if let Some(r) = &mut self.renderer {
            r.set_text(&self.chat.lines(now));
            r.set_debug_lines(debug.unwrap_or_default());
        }
    }

    pub(super) fn update_hud(&mut self) {
        let (Some(renderer), Some(terrain)) = (&mut self.renderer, self.session.terrain()) else {
            return;
        };
        let reg = terrain.registry();
        // (For pictures of just the world.)
        if self.dev.no_hud {
            renderer.set_overlay_shown(false);
            return;
        }
        renderer.set_hud(self.builder.hud(reg));
        // Remesh the hotbar's bricks when the page or a slot changes.
        let showing = self.builder.showing();
        if self.hotbar_shown.as_ref() != Some(&showing) {
            // The empty hand's cell last, with nothing in it.
            let slots: Vec<_> = showing
                .iter()
                .map(|&(shape, colour)| hotbar_brick(reg, shape, colour))
                .chain([None])
                .collect();
            renderer.set_hotbar(&slots);
            self.hotbar_shown = Some(showing);
        }
        // A brick's settings, over everything else.
        if let Some(panel) = &self.panel {
            let now = terrain
                .world()
                .find(reg, panel.brick.key())
                .and_then(|r| terrain.world().get(r))
                .map_or(panel.brick.state, |b| b.state);
            renderer.set_ui(&panel.draw(renderer.size(), now));
            self.panel_drawn = true;
            return;
        }
        if self.touch.on && !self.inventory.is_open() {
            let slots = self.builder.showing().len() + 1;
            let walking = self.fly.walking || self.session.riding().is_some();
            renderer.set_ui(&self.touch.draw(renderer.size(), slots, walking));
            if self.icons_shown.take().is_some() {
                renderer.set_icons(&[]);
                renderer.set_icon_places(Vec::new());
            }
            self.panel_drawn = true;
            return;
        }
        if std::mem::take(&mut self.panel_drawn) && !self.inventory.is_open() {
            renderer.set_ui(&[]);
        }
        // The inventory: its panel, and its shapes' icons in the colour.
        let inv = &mut self.inventory;
        if !inv.is_open() {
            if self.icons_shown.take().is_some() {
                renderer.set_ui(&[]);
                renderer.set_icons(&[]);
                renderer.set_icon_places(Vec::new());
            }
            return;
        }
        let colour = self.builder.colour();
        inv.layout(reg, renderer.size());
        let hover = inv.hover();
        let layout = inv.layout(reg, renderer.size());
        renderer.set_ui(&layout.draw(
            reg,
            hover,
            (self.builder.shape(), colour),
            self.builder.hud(reg).selected,
        ));
        if self.icons_shown != Some(colour) {
            let icons: Vec<_> = layout
                .shape_cells()
                .map(|(shape, _)| hotbar_brick(reg, shape, colour))
                .collect();
            renderer.set_icons(&icons);
            self.icons_shown = Some(colour);
        }
        // The one pointed at turns slowly, to show all of it.
        let spin = self.started.elapsed().as_secs_f32() * 1.5;
        let places = layout
            .shape_cells()
            .map(|(shape, rect)| {
                let turn = if hover == Some(crate::ui::inventory::Target::Shape(shape)) {
                    spin
                } else {
                    0.0
                };
                (rect.centre(), rect.size.x, turn)
            })
            .collect();
        renderer.set_icon_places(places);
    }

    /// The debug overlay: where we are, which way we face, the time of day
    /// and how hard the renderer works.
    pub(super) fn debug_lines(&self) -> Vec<String> {
        const UNITS_PER_METRE: f64 = 100.0;
        let p = self.camera.pos / UNITS_PER_METRE;
        // Yaw 0 faces -Z (north) and turns towards -X (west).
        let turns = (self.camera.yaw as f64 / std::f64::consts::TAU).rem_euclid(1.0);
        let heading = ["north", "west", "south", "east"][(turns * 4.0).round() as usize % 4];
        let minutes = (self.day().rem_euclid(1.0) * 24.0 * 60.0) as u32;
        let (sections, quads, studs) = self.renderer.as_ref().map_or((0, 0, 0), |r| r.stats());
        vec![
            format!(
                "{} - {:.0} fps",
                superbrick_common::GAME_NAME,
                self.title.fps
            ),
            format!("x {:.1}  y {:.1}  z {:.1} m", p.x, p.y, p.z),
            format!("facing {heading} ({:.0} deg)", turns * 360.0),
            format!(
                "time {:02}:{:02}, {}",
                minutes / 60,
                minutes % 60,
                if self.fly.walking {
                    "walking"
                } else {
                    "flying"
                }
            ),
            format!(
                "{sections} sections, {:.2}M quads, {:.2}M studs",
                quads as f64 / 1e6,
                studs as f64 / 1e6
            ),
            format!("seed {}", self.session.seed().unwrap_or_default()),
        ]
    }
}
