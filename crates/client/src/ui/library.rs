//! The library: the player's plans as small pictures, and the one chosen big
//! and turning, with what it takes. What's pressed is told to the game
//! ([`Ask`]), which has the plans themselves (`plans/`).

use std::collections::BTreeMap;

use brickstead_common::plan::{MAX_NAME, clean_name};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::survival::bag::Bag;
use glam::Vec2;
use winit::keyboard::KeyCode;

use crate::plans::{Entry, Library, Source};
use crate::ui::edit::{Edit, Laid, Mods, Room, Typed};
use crate::ui::inventory::Rect;

mod draw;
#[cfg(test)]
mod tests;

pub use draw::{count, pieces_of};

/// What a plan's file can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The game's own.
    Plan,
    /// What other programs for bricks read.
    Ldraw,
}

/// What's asked about the one chosen, instead of what can be done with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Asking {
    #[default]
    Nothing,
    /// Whether it's really to be deleted.
    Delete,
    /// As what it's to be saved.
    Export,
}

/// What the player wants done.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Set it down in the world.
    Place(u64),
    /// Keep what was copied.
    Keep(u64),
    Rename(u64, String),
    Delete(u64),
    /// Save it as a file of this form.
    Export(u64, Form),
    Import,
    /// Mark a box in the world to make a plan of.
    Mark,
    /// Copy what the player looks at.
    Copy,
    Close,
    /// To the clipboard, and from there.
    CopyText(String),
    PasteText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Place,
    Keep,
    Rename,
    Delete,
    /// Yes, delete it; or no.
    Really,
    No,
    Export,
    As(Form),
    Import,
    Mark,
    Copy,
    Close,
    /// From the one chosen to all of them, where there's no room for both.
    Back,
}

/// What's listed of the plan chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Stuff,
    Pieces,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Plan(u64),
    Search,
    Name,
    /// The big picture, to turn it.
    Big,
    List,
    Tab(Tab),
    Press(Press),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Typing {
    #[default]
    Nothing,
    Search,
    Name,
}

/// What can't be built with what's in the bag: material by colour, and
/// pieces that are only found, by shape.
type Short = (BTreeMap<u16, u32>, BTreeMap<u16, u32>);

#[derive(Default)]
pub struct Shelf {
    open: bool,
    /// The pointer, in window pixels.
    pub cursor: Option<Vec2>,
    chosen: Option<u64>,
    /// Whether that one's gone into, where only it or all of them fit.
    inside: bool,
    search: String,
    name: String,
    typing: Typing,
    /// Where in that field, and what's selected.
    edit: Edit,
    /// Where the text of either field was last drawn.
    laid: Vec<(Typing, Laid)>,
    tab: Tab,
    asking: Asking,
    /// Rows of pictures, and lines of the list, that are scrolled past; and
    /// how many of each there are, and are shown.
    row: usize,
    line: usize,
    rows: (usize, usize),
    lines: (usize, usize),
    /// How high a row and a line are, and how far of one's dragged.
    highs: (f32, f32),
    dragged: f32,
    /// How many pictures are side by side.
    across: usize,
    /// How the big picture's turned by hand, and since when it turns by
    /// itself (seconds).
    turn: f32,
    tilt: f32,
    dragging: Option<Vec2>,
    hits: Vec<(Rect, Hit)>,
    /// The bag that what's short was worked out for, and which plan.
    short: Option<(u64, Bag, Short)>,
    /// What went wrong last.
    pub said: Option<String>,
}

/// What may be typed.
const ROOM: Room = Room {
    most: MAX_NAME,
    lines: false,
};
/// How far towards who looks a picture leans at first (radians).
const TILT: f32 = 0.45;
/// How far it's turned by a pixel's drag, and by itself in a second.
const BY_PIXEL: f32 = 0.01;
const BY_ITSELF: f32 = 0.5;

impl Shelf {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open it, at plan `at` if that's said.
    pub fn open(&mut self, at: Option<u64>) {
        self.open = true;
        self.typing = Typing::Nothing;
        self.asking = Asking::Nothing;
        self.said = None;
        self.dragging = None;
        self.cursor = None;
        self.inside = at.is_some();
        self.choose(at.or(self.chosen));
    }

    pub fn close(&mut self) {
        self.open = false;
        self.hits.clear();
    }

    /// Have the name of plan `id` typed over.
    pub fn name(&mut self, plan: &Entry) {
        self.choose(Some(plan.id));
        self.inside = true;
        if plan.source == Source::Kept && plan.missing.is_empty() {
            self.name.clone_from(&plan.plan.name);
            self.edit = Edit::all();
            self.typing = Typing::Name;
        }
    }

    fn choose(&mut self, id: Option<u64>) {
        if self.chosen != id {
            (self.turn, self.tilt) = (0.6, TILT);
            self.line = 0;
        }
        self.asking = Asking::Nothing;
        self.chosen = id;
    }

    #[cfg(test)]
    fn is_typing(&self) -> bool {
        self.typing != Typing::Nothing
    }

    /// The plans that match what's searched for.
    fn matching<'a>(&self, all: &'a Library) -> Vec<&'a Entry> {
        let words = self.search.to_lowercase();
        let has = |e: &&Entry| {
            let name = e.plan.name.to_lowercase();
            words.split_whitespace().all(|w| name.contains(w))
        };
        all.all().iter().filter(has).collect()
    }

    /// What of plan `e` isn't in `bag`, worked out when either is new.
    fn short(&mut self, reg: &ShapeRegistry, e: &Entry, bag: &Bag) -> &Short {
        let known = |(id, b, _): &(u64, Bag, Short)| *id == e.id && b == bag;
        if !self.short.as_ref().is_some_and(known) {
            self.short = Some((e.id, bag.clone(), e.bill.short(reg, bag)));
        }
        &self.short.as_ref().expect("just worked out").2
    }

    fn hit(&self) -> Option<Hit> {
        let at = self.cursor?;
        // (What's on top was drawn last.)
        let hit = self.hits.iter().rev().find(|h| h.0.contains(at));
        hit.map(|h| h.1)
    }

    /// The pointer's at `at`.
    pub fn point(&mut self, at: Vec2) {
        self.cursor = Some(at);
        self.edit.drag(at);
        if let Some(from) = &mut self.dragging {
            let by = at - std::mem::replace(from, at);
            self.turn += by.x * BY_PIXEL;
            self.tilt = (self.tilt + by.y * BY_PIXEL).clamp(-0.2, 1.5);
        }
    }

    /// It's a while later: the picture turns, unless it's held.
    pub fn pass(&mut self, secs: f32) {
        if self.dragging.is_none() {
            self.turn = (self.turn + secs * BY_ITSELF) % std::f32::consts::TAU;
        }
    }

    pub fn release(&mut self) {
        self.dragging = None;
        self.edit.release();
    }

    /// Whether what's under the pointer is turned by dragging.
    pub fn on_picture(&self) -> bool {
        self.hit() == Some(Hit::Big)
    }

    /// The field under the pointer: what it's for, and what's in it.
    pub fn on_field(&self, all: &Library) -> Option<(&'static str, String)> {
        match self.hit()? {
            Hit::Press(Press::Rename) => {
                let e = all.get(self.chosen?)?;
                Some(("Name", e.plan.name.clone()))
            }
            Hit::Search => Some(("Search for", self.search.clone())),
            Hit::Name => Some(("Name", self.name.clone())),
            _ => None,
        }
    }

    /// Have `text` be in the field that's typed in.
    pub fn fill(&mut self, text: &str) {
        match self.typing {
            Typing::Search => self.search = text.trim().chars().take(MAX_NAME).collect(),
            Typing::Name => self.name = clean_name(text),
            Typing::Nothing => {}
        }
        self.edit = Edit::at_end();
    }

    /// What's typed into, with where in it.
    fn typed(&mut self) -> Option<(&mut Edit, &mut String)> {
        let text = match self.typing {
            Typing::Search => &mut self.search,
            Typing::Name => &mut self.name,
            Typing::Nothing => return None,
        };
        Some((&mut self.edit, text))
    }

    /// See to the text typed into, if any is.
    fn with_typed<T>(&mut self, f: impl FnOnce(&mut Edit, &mut Vec<char>) -> T) -> Option<T> {
        let (edit, text) = self.typed()?;
        let mut chars: Vec<char> = text.chars().collect();
        let done = f(edit, &mut chars);
        let new: String = chars.into_iter().collect();
        if *text != new {
            *text = new;
            if self.typing == Typing::Search {
                self.row = 0;
            }
        }
        Some(done)
    }

    /// The text of the field for `what` was drawn there.
    fn lay(&mut self, what: Typing, laid: Laid) {
        if self.typing == what {
            self.edit.lay(laid.clone());
        }
        self.laid.retain(|l| l.0 != what);
        self.laid.push((what, laid));
    }

    /// The pointer pressed in the field for `what`, typed into before or not.
    fn press_field(&mut self, what: Typing, was: Typing, shift: bool) {
        self.typing = what;
        if was != what {
            self.edit = Edit::at_end();
        }
        if let Some((_, laid)) = self.laid.iter().find(|l| l.0 == what) {
            self.edit.lay(laid.clone());
        }
        if let Some(at) = self.cursor {
            self.with_typed(|edit, text| edit.press(text, at, shift));
        }
    }

    /// A press at the pointer (`shift`: to select on to there). What's to be
    /// done, if the game's to do it.
    pub fn press(&mut self, all: &Library, shift: bool) -> Option<Ask> {
        let hit = self.hit();
        let was = std::mem::take(&mut self.typing);
        // (Whatever else is pressed, the name typed is taken.)
        let named = match (was, hit) {
            (Typing::Name, Some(Hit::Name)) => None,
            (Typing::Name, _) => self.named(all),
            _ => None,
        };
        match hit {
            None | Some(Hit::List) => {}
            Some(Hit::Plan(id)) => {
                self.choose(Some(id));
                self.inside = true;
            }
            Some(Hit::Search) => self.press_field(Typing::Search, was, shift),
            Some(Hit::Name) => self.press_field(Typing::Name, was, shift),
            Some(Hit::Big) => self.dragging = self.cursor,
            Some(Hit::Tab(tab)) => (self.tab, self.line) = (tab, 0),
            Some(Hit::Press(p)) => return named.or_else(|| self.pressed(p, all)),
        }
        named
    }

    fn pressed(&mut self, press: Press, all: &Library) -> Option<Ask> {
        let chosen = self.chosen.and_then(|id| all.get(id));
        let asking = std::mem::take(&mut self.asking);
        match press {
            Press::Close => Some(Ask::Close),
            Press::Import => Some(Ask::Import),
            Press::Mark => Some(Ask::Mark),
            Press::Copy => Some(Ask::Copy),
            Press::Back => {
                self.inside = false;
                None
            }
            Press::Place => Some(Ask::Place(chosen?.id)),
            Press::Keep => Some(Ask::Keep(chosen?.id)),
            Press::Export => {
                self.asking = Asking::Export;
                None
            }
            Press::As(form) => Some(Ask::Export(chosen?.id, form)),
            Press::Rename => {
                self.name(chosen?);
                None
            }
            Press::Delete => {
                self.asking = Asking::Delete;
                None
            }
            Press::Really if asking == Asking::Delete => {
                let id = chosen?.id;
                self.choose(None);
                self.inside = false;
                Some(Ask::Delete(id))
            }
            Press::Really | Press::No => None,
        }
    }

    /// What's been typed as its name is it.
    fn named(&mut self, all: &Library) -> Option<Ask> {
        self.typing = Typing::Nothing;
        let e = self.chosen.and_then(|id| all.get(id))?;
        let name = clean_name(&self.name);
        let new = !self.name.trim().is_empty() && name != e.plan.name;
        new.then_some(Ask::Rename(e.id, name))
    }

    /// Text put in from elsewhere, or typed.
    pub fn enter(&mut self, text: &str) {
        self.with_typed(|edit, field| edit.insert(field, text, ROOM));
    }

    /// A key pressed, with the text it types and what's held: `closes` if
    /// it's one that opened this.
    pub fn key(
        &mut self,
        code: Option<KeyCode>,
        (text, mods): (Option<&str>, Mods),
        closes: bool,
        all: &Library,
    ) -> Option<Ask> {
        if self.typing != Typing::Nothing {
            match code {
                Some(KeyCode::Enter | KeyCode::NumpadEnter) if self.typing == Typing::Name => {
                    return self.named(all);
                }
                Some(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape) => {
                    self.typing = Typing::Nothing;
                    return None;
                }
                _ => {}
            }
            let typed = self.with_typed(|edit, field| edit.key(field, code, text, mods, ROOM));
            return match typed? {
                Typed::Copy(text) => Some(Ask::CopyText(text)),
                Typed::Paste => Some(Ask::PasteText),
                Typed::Done | Typed::NotOurs => None,
            };
        }
        let code = code?;
        match code {
            KeyCode::Escape if self.asking != Asking::Nothing => self.asking = Asking::Nothing,
            KeyCode::Escape => return Some(Ask::Close),
            _ if closes => return Some(Ask::Close),
            KeyCode::Enter | KeyCode::NumpadEnter => return self.pressed(Press::Place, all),
            KeyCode::ArrowLeft => self.step(-1, all),
            KeyCode::ArrowRight => self.step(1, all),
            KeyCode::ArrowUp => self.step(-(self.across.max(1) as isize), all),
            KeyCode::ArrowDown => self.step(self.across.max(1) as isize, all),
            _ => {}
        }
        None
    }

    /// Choose the plan so many on from the one that is.
    fn step(&mut self, by: isize, all: &Library) {
        let shown = self.matching(all);
        let now = shown.iter().position(|e| Some(e.id) == self.chosen);
        let to = match now {
            Some(k) => k.saturating_add_signed(by).min(shown.len() - 1),
            None => 0,
        };
        let id = shown.get(to).map(|e| e.id);
        self.choose(id.or(self.chosen));
        let row = to / self.across.max(1);
        self.row = self
            .row
            .clamp((row + 1).saturating_sub(self.rows.1.max(1)), row);
    }

    /// A finger's dragged so far down (pixels): what's under it goes along.
    pub fn drag(&mut self, by: f32) {
        if self.dragging.is_some() {
            return;
        }
        let on_list = matches!(self.hit(), Some(Hit::List | Hit::Tab(_)));
        let high = if on_list { self.highs.1 } else { self.highs.0 };
        self.dragged += by / high.max(1.0);
        let rows = self.dragged.trunc();
        self.dragged -= rows;
        if rows != 0.0 {
            self.scroll(rows);
        }
    }

    /// The wheel turned by so many notches, up being more.
    pub fn scroll(&mut self, by: f32) {
        let on_list = matches!(self.hit(), Some(Hit::List | Hit::Tab(_)));
        let (at, (all, shown)) = match on_list {
            true => (&mut self.line, self.lines),
            false => (&mut self.row, self.rows),
        };
        let by = -(by.abs().ceil().copysign(by)) as isize;
        *at = at.saturating_add_signed(by).min(all.saturating_sub(shown));
    }
}
