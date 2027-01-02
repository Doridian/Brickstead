//! Fingers on the screen: in a menu they're the mouse, else they play
//! (`input/touch.rs`).

use brickstead_common::power::Input;
use glam::Vec2;
use web_time::Instant;
use winit::event::{MouseButton, TouchPhase};

use super::App;
use super::act::REPEAT_DELAY;
use crate::input::bindings::Act;
use crate::input::touch::{self, Did, InMenu, Pad};

/// How far a finger drags a list for each row it goes on (pixels drawn).
pub(super) const ROW_DRAG: f32 = 30.0;

impl App {
    /// What fingers hold, on foot or driving.
    pub(super) fn by_touch(&self, driving: bool) -> Input {
        let size = self.renderer.as_ref().map(|r| r.size());
        match size.filter(|_| self.touch.on) {
            Some(size) if driving => self.touch.driving(size),
            Some(size) => self.touch.input(size),
            None => Default::default(),
        }
    }

    /// A finger's put down, moved or lifted: in a menu it's the mouse, else
    /// it plays (`input/touch.rs`). True if that quits the game.
    pub(super) fn touched(&mut self, touch: winit::event::Touch) -> bool {
        let at = self.on_screen(touch.location);
        let Some(size) = self.renderer.as_ref().map(|r| r.size()) else {
            return false;
        };
        self.touch.on = true;
        let id = touch.id;
        if self.menu.is_open()
            || self.inventory.is_open()
            || self.book.is_open()
            || self.plans.shelf.is_open()
            || self.shaping.picker.is_open()
            || self.panel.is_some()
        {
            let did = match touch.phase {
                TouchPhase::Started => self.touch.menu_down(id, at),
                TouchPhase::Moved => self.touch.menu_moved(id, at, size),
                TouchPhase::Ended => self.touch.menu_up(id),
                TouchPhase::Cancelled => match self.touch.menu_up(id) {
                    InMenu::Nothing => InMenu::Nothing,
                    _ => InMenu::Up,
                },
            };
            return self.touched_menu(did, at, size);
        }
        if self.is_dead() {
            if touch.phase == TouchPhase::Ended {
                self.get_up();
            }
            return false;
        }
        if self.touched_bar(id, at, touch.phase) {
            return false;
        }
        let slots = self.builder.showing().len() + 1;
        let did = match touch.phase {
            TouchPhase::Started => self.touch.down(id, at, size, slots),
            TouchPhase::Moved => self.touch.moved(id, at, size),
            TouchPhase::Ended | TouchPhase::Cancelled => self.touch.up(id),
        };
        if !self.pointer_locked() {
            // Not playing yet, but for this.
            self.set_grab(true);
        }
        match did {
            Did::Nothing => {}
            Did::Look(left, up) => self.fly.sweep(&mut self.camera, left, up),
            Did::Slot(k) => {
                self.builder.select(k);
                self.tick();
            }
            Did::Release(Pad::Place) if self.plans.marking.is_some() => self.let_go_side(),
            // A plan's set down with the pads, too.
            Did::Press(pad) if pad.act().is_some_and(|a| self.plans_act(a)) => {}
            Did::Press(Pad::Break) => self.hit(MouseButton::Left, true),
            Did::Release(Pad::Break) => self.hit(MouseButton::Left, false),
            Did::Press(Pad::Place) => self.hit(MouseButton::Right, true),
            Did::Release(Pad::Place) => self.hit(MouseButton::Right, false),
            Did::Press(Pad::Use) => {
                if self.session.riding().is_none() && self.aimed_construct().is_some() {
                    if self.aimed_seat().is_some() {
                        self.ride();
                    } else {
                        self.settle();
                    }
                } else {
                    self.use_aimed();
                }
            }
            // Held, it tips it over instead.
            Did::Press(Pad::Turn) => self.turning = Some(Instant::now()),
            Did::Release(Pad::Turn) => {
                let long = |t: Instant| t.elapsed() > REPEAT_DELAY;
                let tip = self.turning.take().is_some_and(long);
                if self
                    .fly
                    .gear
                    .rifle_action(if tip { Act::Tip } else { Act::Turn })
                {
                    return false;
                }
                if tip {
                    self.builder.tip(self.tip_axis());
                } else {
                    self.builder.act(Act::Turn);
                }
                self.tick();
            }
            // (It's what they drive that has it then.)
            Did::Press(Pad::Fly) if self.touch.lamps => {}
            Did::Press(Pad::Fly) => {
                self.fly.act(Act::Fly, true);
                self.tick();
            }
            Did::Press(Pad::Undo) => self.undo(false),
            // (As they're lifted: a browser only asks for text then.)
            Did::Release(Pad::Ways) => self.set_picker(true),
            Did::Release(Pad::Bag) => self.set_inventory(true),
            Did::Release(Pad::Chat) => {
                let line = touch::ask("Say to everyone (or a /command)", "");
                if let Some(line) = line.filter(|l| !l.trim().is_empty()) {
                    self.say(line.trim().to_string());
                }
            }
            Did::Release(Pad::Menu) => {
                self.set_grab(false);
                self.fly.release_all();
                self.pause();
            }
            Did::Press(_) | Did::Release(_) => {}
        }
        false
    }

    /// The same in a menu or panel.
    pub(super) fn touched_menu(&mut self, did: touch::InMenu, at: Vec2, size: Vec2) -> bool {
        // Sliders go by where they're held.
        let panel = self.panel.is_some();
        match did {
            InMenu::Nothing => {}
            InMenu::Down => {
                self.wheel = 0.0;
                self.menu.begin_swipe();
                self.point(at);
                if self.plans.shelf.is_open() {
                    if self.plans.shelf.on_picture() {
                        self.library_press(true);
                    }
                } else if panel || (self.menu.is_open() && self.menu.on_slider()) {
                    self.mouse(true, MouseButton::Left);
                }
            }
            InMenu::Drag(by) => {
                self.point(at);
                if self.menu.is_open() {
                    // (A booklet's pages turn sideways, too.)
                    let across = if self.menu.is_booklet() { by.x } else { 0.0 };
                    self.wheel += (by.y + across) / ROW_DRAG;
                    let rows = self.wheel.trunc();
                    self.wheel -= rows;
                    if rows != 0.0 && !self.menu.is_sliding() {
                        self.menu.scroll(rows);
                    }
                } else if self.book.is_open() {
                    self.book.cursor = None;
                    self.scroll_book(-by.y);
                } else if self.plans.shelf.is_open() {
                    self.plans.shelf.drag(by.y);
                } else if self.inventory.is_open() {
                    self.inventory.cursor = None;
                    self.inventory.drag(-by.y);
                }
            }
            InMenu::Up => {
                self.mouse(false, MouseButton::Left);
                self.menu.cursor = None;
                self.plans.shelf.cursor = None;
            }
            InMenu::Tap if self.plans.shelf.is_open() => {
                self.point(at);
                let plans = &mut self.plans;
                let field = plans.shelf.on_field(&plans.library);
                self.library_press(true);
                self.library_press(false);
                if let Some((what, now)) = field
                    && let Some(text) = touch::ask(what, &now)
                {
                    self.plans.shelf.fill(&text);
                    self.library_key(Some(winit::keyboard::KeyCode::Enter), None, false);
                }
                self.plans.shelf.cursor = None;
            }
            InMenu::Tap if self.shaping.picker.is_open() => {
                self.point(at);
                self.picker_click();
            }
            InMenu::Tap if panel => {
                self.mouse(false, MouseButton::Left);
                let state = self.panel_brick().map(|b| b.state);
                let on = (self.panel.as_ref().zip(state)).is_some_and(|(p, s)| p.holds(size, s));
                if !on {
                    self.open_panel(None);
                }
            }
            InMenu::Tap if self.menu.is_open() => {
                self.point(at);
                if self.menu.is_sliding() {
                    self.menu.release();
                    return false;
                }
                let field = self.menu.on_field();
                let quit = self.mouse(true, MouseButton::Left);
                self.menu.release();
                if let Some((what, now)) = field
                    && let Some(text) = touch::ask(what, &now)
                {
                    self.menu.fill(&text);
                }
                if !self.menu.is_open() {
                    #[cfg(target_arch = "wasm32")]
                    crate::web::page::fill_screen();
                }
                self.menu.cursor = None;
                return quit;
            }
            InMenu::Tap if self.book.is_open() => {
                self.point(at);
                self.click_book();
                // (Nothing's pointed at once a finger's off it.)
                self.book.cursor = None;
            }
            InMenu::Tap => {
                let slots = self.builder.showing().len() + 1;
                self.point(at);
                if let Some(k) = touch::slot(size, slots, at) {
                    self.builder.select(k);
                } else if self.inventory.holds()
                    || self.inventory.on_tabs(&self.pages())
                    || self.on_plans_button()
                {
                    self.inventory_click();
                } else {
                    self.set_inventory(false);
                }
            }
        }
        false
    }
}
