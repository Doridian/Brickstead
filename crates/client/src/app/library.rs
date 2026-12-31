//! The library of plans in the game (docs/building.md §2): its screen
//! (`ui/library.rs`), and how plans come into it and go out.
//!
//! Files come by the system's dialog or are dropped on the game
//! (`files.rs`), and are ours or LDraw models.

use std::collections::BTreeMap;
use std::sync::Arc;

use brickstead_common::ldraw;
use brickstead_common::plan::Plan;
use glam::Vec2;
use winit::event::TouchPhase;
use winit::keyboard::KeyCode;

use super::App;
use super::marking::Marking;
use super::placing::Placing;
use super::works::Job;
use crate::files::{Came, Files, plain_name};
use crate::input::bindings::Act;
use crate::plans::later::Later;
use crate::plans::pictures::Pictures;
use crate::plans::{Library, News, shapes};
use crate::ui::inventory::{Inventory, Rect};
use crate::ui::library::{Ask, Form, Shelf};
use crate::ui::menu::Screen;
use crate::ui::{self, UiRect};

/// A plan's file as it's read, and what of it there's nothing of here.
type Opened = Result<(Plan, Vec<String>), String>;

/// The plan in the file `name`, ours or an LDraw model. Not for the main
/// thread: a big one takes a while.
fn read_file(name: &str, bytes: &[u8]) -> Opened {
    if Plan::is_file(bytes) {
        let (plan, missing) = Plan::read(bytes, shapes()).map_err(|e| e.to_string())?;
        return Ok((plan, missing.say()));
    }
    let (plan, report) = ldraw::read(name, bytes, shapes()).map_err(|e| e.to_string())?;
    Ok((plan, report.say()))
}

/// What to say of pieces, by name, that an LDraw file can't have.
fn left_out(left: &BTreeMap<String, u32>) -> Option<String> {
    let n: u32 = left.values().sum();
    let names: Vec<_> = (left.keys().take(4)).map(|s| s.replace('_', " ")).collect();
    let more = if left.len() > 4 { " and more" } else { "" };
    let what = names.join(", ");
    (n > 0).then(|| format!("Not in it, as LDraw has none like them ({n}): {what}{more}"))
}

/// What's to be set down once it's there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wish {
    Copied,
    Ready(usize),
}

/// All there is of plans in the game.
#[derive(Default)]
pub(super) struct Plans {
    pub library: Library,
    pub shelf: Shelf,
    pictures: Pictures,
    /// Whether all that are looked at are there.
    pictured: bool,
    /// The one being set down, the box being marked, and what's being built.
    pub placing: Option<Placing>,
    pub marking: Option<Marking>,
    pub jobs: Vec<Job>,
    pub wish: Option<Wish>,
    /// What's being copied, on its way to the library.
    pub copying: Option<Later<Result<Plan, String>>>,
    /// Files being read.
    opening: Vec<Later<Opened>>,
    /// Files picked, dropped on the game, and being saved; and what of the
    /// one being saved can't be in it.
    pub files: Files,
    left: Option<String>,
    /// Whether the next one kept is to be shown, as it's from a file.
    show: bool,
    /// Whether the next one kept is to be given a name.
    naming: bool,
    /// Buttons of the bar over the world, for fingers.
    pub buttons: Vec<(Rect, Act)>,
    /// The finger on one.
    finger: Option<u64>,
    /// The one in the inventory that opens the library.
    pub button: Option<Button>,
}

impl Plans {
    /// Another world: what was going on in the last is over.
    pub fn leave(&mut self) {
        (self.placing, self.marking, self.wish) = (None, None, None);
        self.jobs.clear();
        self.shelf.close();
        self.buttons.clear();
    }

    /// Whether something's being set down or marked.
    pub fn wants_hands(&self) -> bool {
        self.placing.is_some() || self.marking.is_some()
    }

    /// Whether something that was asked for isn't there yet. (For pictures.)
    pub fn is_busy(&self) -> bool {
        self.copying.is_some()
            || self.wish.is_some()
            || !self.opening.is_empty()
            || self.library.is_adding()
            || (self.shelf.is_open() && (self.library.is_busy() || !self.pictured))
            || self.placing.as_ref().is_some_and(Placing::is_busy)
            || self.marking.as_ref().is_some_and(Marking::is_busy)
    }
}

/// The button in the inventory that opens the library.
pub(super) struct Button {
    rect: Rect,
    label: String,
    px: f32,
    lit: bool,
}

impl Button {
    /// Where it goes in the inventory as it's laid out: beside its title.
    pub fn over(inv: &Inventory, touch: bool, key: &str) -> Option<Self> {
        let (title, px) = inv.title()?;
        let label = if touch {
            "Plans".into()
        } else {
            format!("Plans ({key})")
        };
        // (Beside the longest title there is.)
        let left = ui::text_width("Creative inventory", px) + 8.0 * px;
        let rect = Rect {
            min: (title + Vec2::new(left, -2.0 * px)).floor(),
            size: Vec2::new(ui::text_width(&label, px) + 6.0 * px, 13.0 * px),
        };
        let lit = inv.cursor.is_some_and(|c| rect.contains(c));
        Some(Self {
            rect,
            label,
            px,
            lit,
        })
    }

    pub fn draw(&self) -> Vec<UiRect> {
        let (r, px) = (self.rect, self.px);
        let fill = if self.lit {
            [0.32, 0.4, 0.62]
        } else {
            [0.2, 0.24, 0.36]
        };
        let mut out = vec![UiRect::srgb(r.min, r.size, fill, 0.95)];
        ui::outline(&mut out, r.min, r.size, 1.0, [0.6, 0.65, 0.8], 1.0);
        let at = r.min + Vec2::new(3.0, 1.5) * px;
        ui::plain_text(&mut out, at.floor(), &self.label, px, [1.0; 3]);
        out
    }
}

impl App {
    /// Whether the pointer's on the inventory's button for plans.
    pub(super) fn on_plans_button(&self) -> bool {
        let button = self.plans.button.as_ref().map(|b| b.rect);
        (button.zip(self.inventory.cursor)).is_some_and(|(r, c)| r.contains(c))
    }

    /// Do `act` if it's about plans: with what's being set down, the box
    /// being marked, what's being built, or to begin with one of those.
    pub(super) fn plans_act(&mut self, act: Act) -> bool {
        if self.session.looks_on() || self.is_dead() {
            return false;
        }
        if self.shaping_act(act) || self.placing_act(act) || self.marking_act(act) {
            return true;
        }
        match act {
            Act::Plans => self.set_library(true),
            Act::Mark => self.start_marking(),
            Act::Hold => return self.stop_building(),
            _ => return false,
        }
        true
    }

    /// Set down the plan called `name`. (For pictures.)
    pub(super) fn place_named(&mut self, name: &str) {
        let library = &mut self.plans.library;
        if library.is_coming() {
            library.read();
            // (Once they're there.)
            self.dev.actions.push_front(format!("PLAN={name}"));
            return;
        }
        let named = |e: &&crate::plans::Entry| e.plan.name.eq_ignore_ascii_case(name);
        match library.all().iter().find(named).cloned() {
            Some(entry) => self.place_plan(&entry),
            None => log::warn!("no plan called {name:?}"),
        }
    }

    /// The bar over the world, for a window of `size`: of what's going on
    /// with plans, if anything is.
    pub(super) fn plans_bar(&mut self, size: Vec2) -> Vec<UiRect> {
        let bar = (self.placing_bar())
            .or_else(|| self.marking_bar())
            .or_else(|| self.pulling_bar())
            .or_else(|| self.works_bar())
            .or_else(|| self.world_bar());
        let under = self.touch.on.then(|| crate::input::touch::under_top(size));
        let (rects, buttons) = bar.map_or_else(Default::default, |b| b.draw(size, under));
        self.plans.buttons = buttons;
        rects
    }

    /// Whether a finger's on the bar's buttons, and does what they do.
    pub(super) fn touched_bar(&mut self, id: u64, at: Vec2, phase: TouchPhase) -> bool {
        match phase {
            TouchPhase::Started => {
                let on = self.plans.buttons.iter().find(|b| b.0.contains(at));
                let Some(act) = on.map(|b| b.1) else {
                    return false;
                };
                self.plans.finger = Some(id);
                self.plans_act(act);
                true
            }
            TouchPhase::Moved => self.plans.finger == Some(id),
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let ours = self.plans.finger == Some(id);
                if ours {
                    self.plans.finger = None;
                    self.let_go_side();
                }
                ours
            }
        }
    }

    /// Keep `plan` in the player's library, in a file of its own.
    pub(super) fn keep_plan(&mut self, plan: Plan) {
        self.plans.library.keep(plan, Vec::new());
    }

    /// A file from elsewhere, called `name`: the plan in it, or the LDraw
    /// model, goes in the library once it's read, on another thread.
    fn open_file(&mut self, name: String, bytes: Vec<u8>) {
        self.plans.naming = false;
        (self.plans.opening).push(Later::of("open plan", move || read_file(&name, &bytes)));
    }

    /// The player wants `plan` as a file to give to others.
    fn export_plan(&mut self, plan: Arc<Plan>, form: Form) {
        let name = plain_name(&plan.name);
        let (name, bytes) = match form {
            Form::Plan => {
                let end = brickstead_common::plan::file::EXTENSION;
                (format!("{name}.{end}"), plan.write(shapes()))
            }
            Form::Ldraw => {
                let (text, left) = ldraw::write(&plan, shapes());
                self.plans.left = left_out(&left);
                (format!("{name}.ldr"), text.into_bytes())
            }
        };
        self.plans.files.save(&name, bytes);
    }

    /// See what's come of files that were asked for, dropped on the game or
    /// saved.
    fn see_to_files(&mut self) {
        for came in self.plans.files.take() {
            let mut line = match came {
                Came::File { name, bytes } => {
                    self.open_file(name, bytes);
                    continue;
                }
                Came::Saved(None) => "It's saved".into(),
                Came::Saved(Some(path)) => format!("It's saved: {}", path.display()),
                Came::Not(why) => why,
            };
            if let Some(left) = self.plans.left.take() {
                line = format!("{line}. {left}");
            }
            self.tell_of_plans(line);
        }
    }

    /// Say something about plans where it's seen: the chat isn't behind the
    /// library, nor in the menu.
    fn tell_of_plans(&mut self, line: String) {
        if self.plans.shelf.is_open() {
            self.plans.shelf.said = Some(line);
        } else if let Some(screen) = self.menu.screen().cloned() {
            let then = match screen {
                Screen::Message(_, then) => then,
                other => Box::new(other),
            };
            self.menu.show(Screen::Message(line, then));
        } else {
            self.chat.push(line);
        }
    }

    /// Open the library, or shut it: the pointer goes free, and back to
    /// looking round after.
    pub(super) fn set_library(&mut self, open: bool) {
        if self.plans.shelf.is_open() == open {
            return;
        }
        // (Who only looks on has nothing to build.)
        if open && self.session.looks_on() {
            return self.set_grab(true);
        }
        if open {
            self.plans.library.read();
            self.set_inventory(false);
            self.plans.shelf.open(None);
        } else {
            self.plans.shelf.close();
            self.show_no_pictures();
        }
        self.held = None;
        self.fly.release_all();
        self.touch.let_go();
        self.set_grab(!open);
        self.tick();
    }

    pub(super) fn show_no_pictures(&mut self) {
        self.plans.pictures.clear();
        if let Some(r) = &mut self.renderer {
            r.forget_pictures();
        }
    }

    /// The mouse, or a finger, pressed or let go in it.
    pub(super) fn library_press(&mut self, pressed: bool) {
        let plans = &mut self.plans;
        if !pressed {
            plans.shelf.release();
        } else if let Some(ask) = plans.shelf.press(&plans.library, self.mods.shift) {
            self.library_ask(ask);
        }
    }

    pub(super) fn library_key(&mut self, code: Option<KeyCode>, text: Option<&str>, closes: bool) {
        let plans = &mut self.plans;
        let typed = (text, self.mods);
        if let Some(ask) = plans.shelf.key(code, typed, closes, &plans.library) {
            self.library_ask(ask);
        }
    }

    fn library_ask(&mut self, ask: Ask) {
        let library = &mut self.plans.library;
        match ask {
            Ask::Close => return self.set_library(false),
            Ask::CopyText(text) => return self.clipboard.copy(text),
            Ask::PasteText => return self.clipboard.ask(),
            Ask::Place(id) => {
                let Some(entry) = library.get(id).cloned() else {
                    return;
                };
                self.set_library(false);
                self.place_plan(&entry);
            }
            Ask::Keep(id) => {
                let Some(entry) = library.get(id) else {
                    return;
                };
                let plan = (*entry.plan).clone();
                library.keep(plan, Vec::new());
                self.plans.naming = true;
            }
            Ask::Rename(id, name) => library.rename(id, &name),
            Ask::Delete(id) => library.delete(id),
            Ask::Export(id, form) => {
                let Some(entry) = library.get(id) else {
                    return;
                };
                let plan = entry.plan.clone();
                self.export_plan(plan, form);
            }
            Ask::Import => self.plans.files.ask(),
            Ask::Copy => {
                self.set_library(false);
                self.copy(false);
                return;
            }
            Ask::Mark => {
                self.set_library(false);
                self.start_marking();
            }
        }
        self.tick();
    }

    /// Keep `plan` and have the player say what it's called.
    pub(super) fn keep_and_name(&mut self, plan: Plan) {
        self.plans.naming = true;
        self.keep_plan(plan);
        self.set_library(true);
    }

    /// See what's come of everything that goes on with plans off this
    /// thread; each frame.
    pub(super) fn see_to_plans(&mut self, dt: f32) {
        self.hear_works();
        self.update_pull();
        self.see_to_files();
        let playing = self.session.is_playing() && !self.session.looks_on();
        let plans = &mut self.plans;
        let mut said = Vec::new();
        plans.opening.retain(|later| {
            match later.take() {
                Some(Ok((plan, missing))) => {
                    plans.library.keep(plan, missing);
                    plans.show = playing;
                }
                Some(Err(why)) => said.push(why),
                None => return !later.is_over(),
            }
            false
        });
        if let Some(later) = &plans.copying {
            match later.take() {
                Some(Ok(plan)) => {
                    let n = crate::ui::library::pieces_of(plan.bricks.len());
                    plans.library.copy(plan);
                    let paste = self.menu.options.keys.name(Act::Paste);
                    said.push(format!("copied {n}: {paste} sets it down"));
                    plans.copying = None;
                }
                Some(Err(why)) => {
                    said.push(why);
                    (plans.copying, plans.wish) = (None, None);
                }
                None if later.is_over() => plans.copying = None,
                None => {}
            }
        }
        let mut show = None;
        for news in plans.library.update() {
            match news {
                News::Added(id) => {
                    let Some(entry) = plans.library.get(id) else {
                        continue;
                    };
                    if std::mem::take(&mut plans.naming) {
                        plans.shelf.name(entry);
                    } else if std::mem::take(&mut plans.show) {
                        show = Some(id);
                    } else if plans.shelf.is_open() {
                        plans.shelf.open(Some(id));
                    } else {
                        said.push(format!("{} is in your plans", entry.plan.name));
                    }
                }
                News::Failed(why) => said.push(why),
            }
        }
        if let Some(id) = show {
            self.menu.close();
            self.panel = None;
            self.set_library(true);
            self.plans.shelf.open(Some(id));
        }
        for line in said {
            self.tell_of_plans(line);
        }
        if self.plans.copying.is_none()
            && !self.plans.library.is_coming()
            && let Some(wish) = self.plans.wish.take()
        {
            let entry = match wish {
                Wish::Copied => self.plans.library.copied(),
                Wish::Ready(k) => self.plans.library.ready(k),
            };
            if let Some(entry) = entry.cloned() {
                self.place_plan(&entry);
            }
        }
        self.plans.shelf.pass(dt);
        if self.session.looks_on() && self.plans.wants_hands() {
            self.stop_placing();
            self.stop_marking();
        }
        self.update_placing();
        self.update_marking();
    }

    /// Lay the library out, over everything.
    pub(super) fn show_library(&mut self) {
        let Some(r) = &mut self.renderer else {
            return;
        };
        let survival = self.session.survival();
        let bag = survival.then(|| self.session.bag());
        let plans = &mut self.plans;
        let drawn = plans.shelf.draw(shapes(), &plans.library, bag, r.size());
        r.set_overlay_shown(false);
        r.set_ui(&drawn.rects);
        for change in plans.pictures.look(&drawn.looked_at) {
            r.change_picture(change);
        }
        r.set_pictures(drawn.pictures);
        plans.pictured = plans.pictures.has(&drawn.looked_at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_as_what_it_is_whatever_its_name() {
        let line =
            b"1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 nosuch.dat\n";
        let (plan, missing) = read_file("a hut.ldr", line).unwrap();
        assert_eq!((plan.name.as_str(), plan.bricks.len()), ("a hut", 1));
        assert!(missing[0].contains("nosuch"), "{missing:?}");
        let (again, missing) = read_file("a.ldr", &plan.write(shapes())).unwrap();
        assert_eq!((again.name.as_str(), missing.len()), ("a hut", 0));
        assert!(read_file("a.txt", b"hello").is_err());
    }
}
