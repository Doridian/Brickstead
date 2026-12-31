//! What opens over the world with the pointer free: the inventory, and
//! the settings of a brick.

use brickstead_common::protocol::{EditOp, WireBrick};
use brickstead_common::world::Brick;
use winit::keyboard::KeyCode;

use super::App;
use crate::ui::inventory::Target;
use crate::ui::settings::Panel;

impl App {
    /// Whether something that isn't the world has the keys.
    pub(super) fn busy(&self) -> bool {
        self.menu.is_open()
            || self.chat.is_typing()
            || self.panel.is_some()
            || self.inventory.is_open()
            || self.book.is_open()
            || self.plans.shelf.is_open()
            || self.shaping.picker.is_open()
    }

    /// Open or close the inventory: the pointer goes free to point at it,
    /// and back to looking round after.
    pub(super) fn set_inventory(&mut self, open: bool) {
        if self.inventory.is_open() == open || (open && self.session.looks_on()) {
            return;
        }
        self.book.open(None);
        self.inventory.set_open(open);
        self.held = None;
        self.fly.release_all();
        self.set_grab(!open);
        self.tick();
    }

    /// A click in the open inventory: a shape goes in the selected slot, a
    /// colour becomes the colour.
    pub(super) fn inventory_click(&mut self) {
        if self.on_plans_button() {
            self.set_library(true);
            return;
        }
        let tabs = self.inventory.tabs(&self.pages());
        let at = self.inventory.cursor;
        if let Some(t) = tabs.iter().find(|t| at.is_some_and(|c| t.rect.contains(c))) {
            return self.open_book(Some(t.page));
        }
        let Some(target) = self.inventory.hover() else {
            return;
        };
        match target {
            Target::Shape(shape) => self.builder.set_shape(shape),
            Target::Colour(c) => self.builder.set_colour(c),
            Target::Category(k) => self.inventory.show(k),
            Target::Ready(k) => {
                self.set_inventory(false);
                self.set_down_ready(k);
            }
        }
        self.tick();
    }

    /// Open the settings of `brick`, or shut them.
    pub(super) fn open_panel(&mut self, brick: Option<Brick>) {
        self.panel = brick.and_then(|b| {
            let reg = self.session.terrain()?.registry();
            Some(Panel::new(b, crate::ui::settings::kind(reg, b.kind.shape)?))
        });
        self.held = None;
        self.fly.release_all();
        self.set_grab(brick.is_none());
        self.tick();
    }

    /// How the brick whose settings are open is set in the world (None if
    /// it's gone, which shuts its panel).
    pub(super) fn panel_brick(&mut self) -> Option<Brick> {
        let at = self.panel.as_ref()?.brick;
        let terrain = self.session.terrain()?;
        let (world, reg) = (terrain.world(), terrain.registry());
        let now = world.find(reg, at.key()).and_then(|r| world.get(r));
        if now.is_none() {
            self.open_panel(None);
        }
        now
    }

    /// Set the brick whose settings are open to what `how` makes of how
    /// it's set, if anything.
    pub(super) fn set_panel(&mut self, how: impl FnOnce(&mut Panel, u32) -> Option<u32>) {
        let (Some(now), Some(panel)) = (self.panel_brick(), &mut self.panel) else {
            return;
        };
        let Some(state) = how(panel, now.state).filter(|&s| s != now.state) else {
            return;
        };
        self.edit(EditOp::Configure {
            brick: WireBrick {
                state,
                ..WireBrick::new(&now)
            },
            from: now.state,
        });
    }

    /// A key pressed while a brick's settings are open.
    pub(super) fn panel_key(&mut self, code: KeyCode, repeat: bool) {
        self.set_panel(|p, state| p.key(code, repeat, state));
    }
}
