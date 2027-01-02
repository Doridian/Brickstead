//! What's drawn over the world: the hotbar, the inventory, the chat, open
//! settings, the menus and the debug overlay.

use brickstead_common::shape::{BrickKind, Colour, ShapeRegistry};
use brickstead_common::survival::bag::ROOM;
use brickstead_common::world::{Brick, World};
use web_time::Instant;

use super::App;
use super::book::Icons;
use crate::input::bindings::Act;
use crate::mesh::mesh_section;
use crate::sound::Sound;
use crate::ui::bar::Bar;
use crate::ui::book;
use crate::ui::inventory::{Carried, Target};
use crate::ui::menu::Heard;

/// One brick of `shape` in `colour`, meshed on its own for the hotbar, with
/// the middle and size of its bounds in the mesh's frame.
pub(super) fn hotbar_brick(
    reg: &ShapeRegistry,
    shape: brickstead_common::shape::ShapeId,
    colour: u16,
) -> Option<(crate::mesh::SectionMesh, glam::Vec3, glam::Vec3)> {
    let bounds = reg.get(shape)?.bounds;
    let pos = glam::I64Vec3::splat(100);
    let mut world = World::new();
    world
        .place(
            reg,
            Brick {
                kind: brickstead_common::shape::BrickKind {
                    shape,
                    colour: brickstead_common::shape::Colour(colour),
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
        brickstead_common::lattice::SectionPos(Default::default()),
    );
    let (min, max) = (bounds.min.as_vec3(), bounds.max.as_vec3());
    Some((mesh, pos.as_vec3() + (min + max) / 2.0, max - min))
}

impl App {
    /// The menus' part in running the game: what the server's said, and what
    /// it's asked.
    fn run_menu(&mut self) {
        let playing = self.session.is_playing();
        let standing = self.session.desk.standing.filter(|_| playing);
        self.menu.stand(standing);
        self.menu.running.rules = *self.session.rules();
        (self.menu.running.held).clone_from(&self.session.desk.held);
        self.menu.running.alone = self.session.is_alone();
        if self.menu.is_running() {
            let here = self.session.here().into_iter();
            self.menu.running.pings = here.map(|r| (r.distance(), r.name)).collect();
        }
        if let Some(people) = self.session.desk.take_people() {
            self.menu.meet(people);
        }
        for line in self.session.desk.take_done() {
            if self.menu.is_running() {
                self.menu.running.said = Some(line);
            } else {
                self.chat.push(line);
            }
        }
        for ask in self.menu.take_asks() {
            self.session.run(ask);
        }
        let look = self.menu.looks_at().filter(|_| standing.is_some());
        self.session.look_at(look);
    }

    /// The menu, or while playing all that's over the world.
    pub(super) fn show_ui(&mut self) {
        self.run_menu();
        let Some(r) = &mut self.renderer else {
            return;
        };
        // Each frame says all of it anew: what's kept from the last may have
        // been drawn over since.
        r.set_ui(&[]);
        r.set_ui_over(&[]);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.menu.lan = self.session.lan();
        }
        // (So that pausing has them at once. Mostly there's nothing new.)
        if self.drawn_ui.is_multiple_of(64) {
            r.make_standing(self.menu.builds(r.size()));
        }
        self.drawn_ui = self.drawn_ui.wrapping_add(1);
        match self.menu.heard.take() {
            Some(Heard::Brick) => {
                self.audio.play(Sound::Place { size: 1.0 }, 0.7);
            }
            Some(Heard::Click) => self.audio.play(Sound::Tick, 1.0),
            None => {}
        }
        if !self.menu.is_open() {
            r.set_standing(Vec::new());
        }
        if self.menu.is_open() {
            self.menu.hdr = r.hdr().map(crate::post::label);
            self.menu.touch = self.touch.on;
            self.menu.update();
            let in_game = self.session.is_playing() && self.session.seed().is_some();
            let drawn = self.menu.draw(r.size(), in_game);
            r.set_ui(&drawn.under);
            r.set_ui_over(&drawn.over);
            r.set_standing(drawn.bricks);
            r.set_overlay_shown(false);
            return;
        }
        if self.plans.shelf.is_open() {
            self.show_library();
            return;
        }
        r.set_overlay_shown(!self.shaping.picker.is_open());
        self.update_ghost();
        self.update_hud();
        let Some(r) = &mut self.renderer else {
            return;
        };
        if self.chat.is_typing() {
            r.set_ui(&self.chat.draw(r.size()));
        } else if (self.list_held || self.dev.who)
            && !self.inventory.is_open()
            && !self.book.is_open()
            && self.panel.is_none()
        {
            let here = self.session.here();
            if !here.is_empty() {
                r.set_ui(&crate::ui::who::draw(r.size(), &here));
            }
        }
    }

    /// What's been said, and where we are if that's asked for.
    pub(super) fn show_text(&mut self, now: Instant) {
        let debug = self.debug.then(|| self.debug_lines());
        let key = self.keys().name(Act::Chat);
        // (Over the hearts, where there are any.)
        let up = if self.session.survival() {
            crate::ui::hearts::ROWS
        } else {
            0
        };
        if let Some(r) = &mut self.renderer {
            let mut lines = vec![(String::new(), 0.0); up];
            let size = r.size();
            let slots = self.builder.showing().len() + 1;
            let room = match self.touch.on {
                true => crate::input::touch::left_of_buttons(size, slots),
                false => size.x,
            };
            // (It'd show through an open page.)
            if !self.book.is_open() {
                lines.extend(self.chat.lines(now, room, &key));
            }
            r.set_text(&lines);
            r.set_debug_lines(debug.unwrap_or_default());
        }
    }

    /// How far the world being joined has come, till it's there.
    pub(super) fn world_bar(&self) -> Option<Bar> {
        if !self.session.is_playing() {
            return None;
        }
        let (title, along) = match self.session.terrain() {
            None => ("Joining", None),
            Some(t) if t.is_loaded() => return None,
            Some(t) => ("Loading the world", Some(t.along())),
        };
        Some(Bar {
            title: title.into(),
            along,
            ..Bar::default()
        })
    }

    pub(super) fn update_hud(&mut self) {
        let size = self.renderer.as_ref().map(|r| r.size());
        let pages = self.pages();
        let mut life = size.map_or_else(Vec::new, |s| self.survival_ui(s));
        self.plans.buttons.clear();
        if let Some(size) = size.filter(|_| !self.busy()) {
            self.fly.gear.rifle_hud(size, &mut life);
            let bar = self.plans_bar(size);
            life.extend(self.goals_ui(size, &bar));
            life.extend(bar);
            life.extend(self.ways_chip(size));
        } else {
            life.extend(size.map_or_else(Vec::new, |s| self.goals_ui(s, &[])));
        }
        self.touch.way = self.shaping.way.short();
        let picker = size
            .filter(|_| self.shaping.picker.is_open())
            .map(|s| self.picker_ui(s));
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let Some(terrain) = self.session.terrain() else {
            if !self.dev.no_hud {
                renderer.set_ui(&life);
            }
            return;
        };
        let reg = terrain.registry();
        // (For pictures of just the world.)
        if self.dev.no_hud {
            renderer.set_overlay_shown(false);
            let mut dot = Vec::new();
            self.fly.gear.rifle_dot(renderer.size(), &mut dot);
            renderer.set_ui(&dot);
            return;
        }
        let looks_on = self.session.looks_on();
        // (Its bricks would lie over the choice of ways.)
        renderer.set_hud((!looks_on && picker.is_none()).then(|| self.builder.hud(reg)));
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
        let key = self.menu.options.keys.name(Act::Use);
        // A brick's settings, over everything else.
        if let Some(panel) = &self.panel {
            let now = terrain
                .world()
                .find(reg, panel.brick.key())
                .and_then(|r| terrain.world().get(r))
                .map_or(panel.brick.state, |b| b.state);
            renderer.set_ui(&panel.draw(renderer.size(), now, &key));
            return;
        }
        if self.book.is_open() {
            return self.show_book();
        }
        if let Some(picker) = picker {
            renderer.set_ui(&picker);
            return;
        }
        if self.touch.on && !self.inventory.is_open() {
            let slots = self.builder.showing().len() + 1;
            let walking = self.fly.walking || self.session.riding().is_some();
            let mut all = life;
            all.extend(self.touch.draw(renderer.size(), slots, walking));
            renderer.set_ui(&all);
            if self.icons_shown.take().is_some() {
                renderer.set_icons(&[]);
                renderer.set_icon_places(Vec::new());
            }
            return;
        }
        if !self.inventory.is_open() {
            renderer.set_ui(&life);
        }
        // The inventory: its panel, and its shapes' icons in the colour.
        let inv = &mut self.inventory;
        if !inv.is_open() {
            if self.icons_shown.take().is_some() {
                renderer.set_icons(&[]);
                renderer.set_icon_places(Vec::new());
            }
            return;
        }
        let colour = self.builder.colour();
        let (survival, bag) = (self.session.survival(), self.session.bag());
        let kind = |shape| BrickKind {
            shape,
            colour: Colour(colour),
        };
        let carried = Carried {
            full: bag.full(reg) * 100 / ROOM,
            of: &|c| bag.has(Colour(c)),
            told: &|shape| super::survive::told(reg, bag, kind(shape)),
        };
        inv.set_tabs(survival);
        inv.layout(reg, renderer.size());
        let shuts = self.menu.options.keys.name(Act::Inventory);
        let plans_key = self.menu.options.keys.name(Act::Plans);
        let button = super::library::Button::over(inv, self.touch.on, &plans_key);
        let (hover, shown) = (inv.hover(), inv.shown());
        let tabs = inv.tabs(&pages);
        let cursor = inv.cursor;
        let layout = inv.layout(reg, renderer.size());
        let mut all = layout.draw(
            reg,
            hover,
            (self.builder.shape(), colour),
            self.builder.hud(reg).selected,
            survival.then_some(carried),
            &shuts,
        );
        book::draw_strip(&mut all, &tabs, cursor);
        all.extend(button.iter().flat_map(|b| b.draw()));
        renderer.set_ui(&all);
        self.plans.button = button;
        if self.icons_shown != Some(Icons::Bag(colour, shown)) {
            let icons: Vec<_> = layout
                .icon_cells()
                .map(|(shape, ..)| hotbar_brick(reg, shape, colour))
                .collect();
            renderer.set_icons(&icons);
            self.icons_shown = Some(Icons::Bag(colour, shown));
        }
        // The one pointed at turns slowly, to show all of it.
        let spin = self.started.elapsed().as_secs_f32() * 1.5;
        let places = layout
            .icon_cells()
            .map(|(shape, rect, target)| {
                let turn = if hover == Some(target) { spin } else { 0.0 };
                // What there isn't enough for is small.
                let some = !survival
                    || matches!(target, Target::Category(_))
                    || bag.enough_for(reg, kind(shape)) > 0;
                let size = rect.size.x * if some { 1.0 } else { 0.5 };
                (rect.centre(), size, turn)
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
        // (As many lines as the overlay's shader has room for.)
        let danger = self.wilds.here.map_or_else(String::new, |d| {
            format!(", danger {d} of {}", brickstead_worldgen::danger::MOST)
        });
        let mut lines = vec![
            format!(
                "{} - {:.0} fps",
                brickstead_common::GAME_NAME,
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
            format!("seed {}{danger}", self.session.seed().unwrap_or_default()),
        ];
        // (Only a server of our own tells.)
        if let Some(pace) = self.session.pace() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            lines.push(format!(
                "ticks {:.1} ms, longest {:.1}, of {:.0}",
                ms(pace.mean),
                ms(pace.longest),
                1000.0 / brickstead_server::TICK_HZ as f64
            ));
            let steps: Vec<String> = (pace.steps.iter().take(4))
                .map(|(name, took)| format!("{name} {:.2}", ms(*took)))
                .collect();
            lines.push(format!("most of it: {}", steps.join(", ")));
        }
        lines
    }
}
