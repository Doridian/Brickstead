//! The pages beside the bag (`ui/book.rs`) at work: opening them, what's
//! pressed on them, and their icons.

use brickstead_common::colour::DARK_GREY;
use brickstead_common::shape::{Colour, ShapeRegistry};

use super::App;
use super::hud::hotbar_brick;
use crate::input::bindings::Act;
use crate::renderer::Renderer;
use crate::sound::Sound;
use crate::ui::book::{Frame, Hit, Laid, Page};
use crate::ui::goals;
use crate::ui::making::{self, Chosen, Do, Makes};

/// What the icons over a panel were last meshed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Icons {
    /// The inventory's, in a colour, of a category.
    Bag(u16, usize),
    Page(Page),
}

/// How far (pixels) the wheel moves a list a notch.
const NOTCH: f32 = 66.0;

impl App {
    /// The pages there are here, with the keys that open them: none where
    /// it isn't survival. (By touch the keys aren't told.)
    pub(super) fn pages(&self) -> Vec<(Page, String)> {
        let key = |act| self.keys().name(act);
        let mut all = vec![
            (Page::Bag, key(Act::Inventory)),
            (Page::Make, key(Act::Make)),
        ];
        if self.shows_goals() {
            all.push((Page::Goals, key(Act::Goals)));
        }
        if self.touch.on {
            all.iter_mut().for_each(|(_, key)| key.clear());
        }
        all
    }

    /// Open `page`, or shut whichever's open.
    pub(super) fn open_book(&mut self, page: Option<Page>) {
        if page == Some(Page::Goals) && !self.shows_goals() {
            self.chat.push("goals are off: see Settings".into());
            return;
        }
        if page.is_some() && (!self.session.survival() || self.is_dead()) {
            let line = match page {
                Some(Page::Goals) => "there are goals only in survival",
                _ => "in a creative world there's nothing to make: it's all in the inventory",
            };
            if !self.session.survival() {
                self.chat.push(line.into());
            }
            return;
        }
        if page == Some(Page::Bag) {
            self.book.open(None);
            self.set_inventory(true);
            return;
        }
        if page.is_none() && !self.book.is_open() {
            return;
        }
        self.inventory.set_open(false);
        self.book.open(page);
        self.held = None;
        self.fly.release_all();
        self.set_grab(page.is_none());
        self.tick();
    }

    /// The key of `page`: opens it, or shuts it if it's the one open.
    pub(super) fn turn_to(&mut self, page: Page) {
        let to = (self.book.page() != Some(page)).then_some(page);
        self.open_book(to);
    }

    fn book_frame(&self) -> Option<Frame> {
        Some(Frame::new(self.renderer.as_ref()?.size()))
    }

    fn makes(&mut self) -> Option<&Makes> {
        let reg = self.session.terrain()?.registry();
        Some(self.makes.get_or_insert_with(|| Makes::new(reg)))
    }

    /// The open page's list, laid out.
    fn lay_book(&mut self, frame: &Frame) -> Option<Laid> {
        if self.book.page() == Some(Page::Goals) {
            let foes = self.session.rules().foes();
            return Some(self.goals.trees.lay(frame, foes));
        }
        Some(self.makes()?.lay(frame))
    }

    /// The open page's list moved up, by as many pixels.
    pub(super) fn scroll_book(&mut self, by: f32) {
        let Some(frame) = self.book_frame() else {
            return;
        };
        let Some(laid) = self.lay_book(&frame) else {
            return;
        };
        self.book.scroll(by, &frame, &laid);
    }

    pub(super) fn wheel_book(&mut self, notches: f32) {
        self.scroll_book(-notches * NOTCH);
    }

    /// A press where the pointer is, on the open page.
    pub(super) fn click_book(&mut self) {
        let keys = self.pages();
        let Some(frame) = self.book_frame() else {
            return;
        };
        let Some(laid) = self.lay_book(&frame) else {
            return;
        };
        let goals = self.book.page() == Some(Page::Goals);
        let chosen = if goals { None } else { self.chosen_make() };
        let buttons = match goals {
            true => goals::buttons(&self.book, &frame, &self.doing()),
            false => chosen.as_ref().map_or(Vec::new(), |c| c.buttons(&frame)),
        };
        match self.book.hit(&frame, &laid, &buttons, &keys) {
            Hit::Nothing => {}
            Hit::Shut => self.open_book(None),
            Hit::Turn(page) => self.open_book(Some(page)),
            Hit::Choose(k) => {
                self.book.choose(k);
                self.tick();
            }
            Hit::Button(k) => {
                if let Some(c) = chosen {
                    self.do_with(&c, k);
                } else if let Some(goal) = self.book.chosen() {
                    self.keep_goal(goal);
                }
            }
        }
    }

    fn chosen_make(&self) -> Option<Chosen> {
        let shape = self.makes.as_ref()?.shape(self.book.chosen()?)?;
        let reg = self.session.terrain()?.registry();
        Chosen::new(reg, self.session.bag(), shape)
    }

    fn do_with(&mut self, chosen: &Chosen, button: usize) {
        let Some(&(what, live)) = chosen.dos.get(button) else {
            return;
        };
        match what {
            Do::Make if live => {
                self.session.make(chosen.shape);
                self.audio.play(Sound::Place { size: 0.8 }, 1.0);
            }
            Do::Make => self.audio.play(Sound::Glance, 0.5),
            Do::Hold => {
                self.builder.set_shape(chosen.shape);
                self.open_book(None);
            }
        }
    }

    /// Choose what's to be made by its name (for pictures).
    pub(super) fn choose_make(&mut self, name: &str) {
        let Some(shape) = (self.session.terrain()).and_then(|t| t.registry().by_name(name)) else {
            return;
        };
        if let Some(k) = (self.makes()).and_then(|m| m.shapes().position(|s| s == shape)) {
            self.choose_in_book(k);
        }
    }

    /// Choose this of the open page's list, and have it in sight.
    pub(super) fn choose_in_book(&mut self, k: usize) {
        let Some(frame) = self.book_frame() else {
            return;
        };
        if let Some(laid) = self.lay_book(&frame) {
            self.book.choose(k);
            self.book.show(k, &frame, &laid);
        }
    }

    fn show_goals(&mut self) {
        let (keys, spin) = (self.pages(), (self.going() * 1.5) as f32);
        let Some(frame) = self.book_frame() else {
            return;
        };
        let Some(laid) = self.lay_book(&frame) else {
            return;
        };
        self.book.scroll(0.0, &frame, &laid);
        let (at, doing) = ((&frame, &laid), self.doing());
        let all = goals::draw(&self.book, at, &doing, &keys);
        let places = goals::icons(&self.book, at, &doing, spin);
        let (Some(renderer), Some(terrain)) = (&mut self.renderer, self.session.terrain()) else {
            return;
        };
        renderer.set_ui(&all);
        let page = Icons::Page(Page::Goals);
        if self.icons_shown != Some(page) {
            let reg = terrain.registry();
            let icon = |of: Option<(_, Colour)>| {
                let (shape, colour) = of?;
                hotbar_brick(reg, shape, colour.0)
            };
            let icons: Vec<_> = goals::shapes(reg).map(icon).collect();
            renderer.set_icons(&icons);
            self.icons_shown = Some(page);
        }
        renderer.set_icon_places(places);
    }

    /// The open page, drawn.
    pub(super) fn show_book(&mut self) {
        if self.book.page() == Some(Page::Goals) {
            return self.show_goals();
        }
        let (keys, going) = (self.pages(), self.going());
        if self.makes().is_none() {
            return;
        }
        let (Some(renderer), Some(terrain), Some(makes), Some(page)) = (
            &mut self.renderer,
            self.session.terrain(),
            &self.makes,
            self.book.page(),
        ) else {
            return;
        };
        let (reg, bag) = (terrain.registry(), self.session.bag());
        let frame = Frame::new(renderer.size());
        let laid = makes.lay(&frame);
        // (The screen may have changed since.)
        self.book.scroll(0.0, &frame, &laid);
        let at = (&frame, &laid);
        renderer.set_ui(&making::draw(makes, &self.book, at, reg, bag, &keys));
        if self.icons_shown != Some(Icons::Page(page)) {
            mesh_icons(renderer, reg, makes);
            self.icons_shown = Some(Icons::Page(page));
        }
        let spin = (going * 1.5) as f32;
        renderer.set_icon_places(making::icons(makes, &self.book, at, reg, bag, spin));
    }
}

fn mesh_icons(renderer: &mut Renderer, reg: &ShapeRegistry, makes: &Makes) {
    let icon = |shape| hotbar_brick(reg, shape, DARK_GREY.0);
    renderer.set_icons(&makes.shapes().map(icon).collect::<Vec<_>>());
}
