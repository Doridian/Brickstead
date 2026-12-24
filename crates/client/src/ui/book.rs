//! The pages one leafs through in survival, beside the bag
//! (`inventory.rs`): what can be made (`making.rs`), and goals (`goals.rs`).
//! Here's what they share: the panel with a list to the left and what's
//! chosen to the right (below it on a narrow screen), tabs along the top,
//! and what the pointer and fingers do to them.

use glam::Vec2;

use super::inventory::Rect;
use super::{CELL, UiRect, outline, text, text_width};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Bag,
    Make,
    Goals,
}

/// How many there are.
const PAGES: usize = 3;

pub const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
pub const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
pub const DIM: [f32; 3] = [0.65, 0.68, 0.74];
pub const GREEN: [f32; 3] = [0.5, 0.88, 0.5];
pub const RED: [f32; 3] = [1.0, 0.52, 0.45];

/// Screen pixels per font pixel, and how far lines are apart.
pub const PX: f32 = 2.0;
pub const LINE: f32 = CELL.y * PX + 2.0;
const PAD: f32 = 14.0;
const MARGIN: f32 = 12.0;
/// The tabs' row.
pub const TOP: f32 = 30.0;
/// Kept clear for the hotbar.
const BELOW: f32 = 84.0;
/// Wider than this, the panel has both side by side.
const WIDE: f32 = 640.0;
const WIDEST: f32 = 1080.0;
const HIGHEST: f32 = 820.0;

impl Page {
    fn label(self) -> &'static str {
        match self {
            Page::Bag => "Bag",
            Page::Make => "Make",
            Page::Goals => "Goals",
        }
    }
}

/// The tabs, their row's top left corner at `at`. they're those of
/// `keys`, which open them (by touch there's no naming those).
pub fn tabs(at: Vec2, keys: &[(Page, String)]) -> Vec<Tab> {
    let mut x = at.x;
    keys.iter()
        .map(|(page, key)| {
            let page = *page;
            let label = match key.is_empty() {
                true => page.label().into(),
                false => format!("{} {key}", page.label()),
            };
            let size = Vec2::new(text_width(&label, PX) + 14.0, TOP - 4.0);
            let rect = Rect {
                min: Vec2::new(x, at.y),
                size,
            };
            x += size.x + 6.0;
            Tab { page, label, rect }
        })
        .collect()
}

pub struct Tab {
    pub page: Page,
    label: String,
    pub rect: Rect,
}

pub fn draw_tabs(out: &mut Vec<UiRect>, tabs: &[Tab], open: Page, cursor: Option<Vec2>) {
    for t in tabs {
        let on = t.page == open;
        let hot = cursor.is_some_and(|c| t.rect.contains(c));
        button(out, t.rect, &t.label, (on, hot, true));
    }
}

/// The bag's tabs, over its own panel: on something dark, whatever's behind.
pub fn draw_strip(out: &mut Vec<UiRect>, tabs: &[Tab], cursor: Option<Vec2>) {
    if let (Some(a), Some(b)) = (tabs.first(), tabs.last()) {
        let min = a.rect.min - 4.0;
        let size = b.rect.min + b.rect.size + 4.0 - min;
        out.push(UiRect::srgb(min, size, [0.04, 0.05, 0.07], 0.93));
        draw_tabs(out, tabs, Page::Bag, cursor);
    }
}

/// A button: `(chosen, pointed at, does something)`.
pub fn button(out: &mut Vec<UiRect>, r: Rect, label: &str, (on, hot, live): (bool, bool, bool)) {
    let (a, rgb) = match (on, hot && live) {
        (true, _) => (0.2, GOLD),
        (_, true) => (0.18, WHITE),
        _ => (0.08, if live { WHITE } else { [0.45, 0.47, 0.52] }),
    };
    out.push(UiRect::srgb(r.min, r.size, [1.0; 3], a));
    if on || (hot && live) {
        outline(out, r.min, r.size, 2.0, GOLD, 0.9);
    }
    let wide = Vec2::new(text_width(label, PX) - PX, CELL.y * PX);
    text(out, (r.centre() - wide / 2.0).round(), label, PX, rgb);
}

/// Where everything goes on a screen of some size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub panel: Rect,
    /// What the list shows of itself, and where what's chosen is told of.
    pub list: Rect,
    pub detail: Rect,
}

impl Frame {
    pub fn new(screen: Vec2) -> Self {
        let size = Vec2::new(
            (screen.x - 2.0 * MARGIN).min(WIDEST),
            (screen.y - MARGIN - BELOW).min(HIGHEST),
        )
        .max(Vec2::splat(120.0));
        let min = Vec2::new(
            ((screen.x - size.x) / 2.0).round(),
            ((screen.y - BELOW - size.y) / 2.0).max(MARGIN).round(),
        );
        let from = min + Vec2::new(PAD, 10.0 + TOP + 6.0);
        let room = min + size - PAD - from;
        let (list, detail) = if size.x > WIDE {
            // (Room for what's told of it, whatever the list could use.)
            let told = (room.x * 0.4).clamp(290.0, 400.0);
            let list = Vec2::new(room.x - told - PAD, room.y);
            let at = from + Vec2::X * (list.x + PAD);
            (list, (at, Vec2::new(told, room.y)))
        } else {
            let told = (room.y * 0.42).clamp(120.0, 270.0);
            let list = Vec2::new(room.x, room.y - told - PAD);
            let at = from + Vec2::Y * (list.y + PAD);
            (list, (at, Vec2::new(room.x, told)))
        };
        Self {
            panel: Rect { min, size },
            list: Rect {
                min: from,
                size: list.round(),
            },
            detail: Rect {
                min: detail.0.round(),
                size: detail.1.round(),
            },
        }
    }

    pub fn tabs(&self, keys: &[(Page, String)]) -> Vec<Tab> {
        tabs(Vec2::new(self.list.min.x, self.panel.min.y + 8.0), keys)
    }

    /// The corner that shuts it.
    fn shut(&self) -> Rect {
        let size = Vec2::splat(TOP - 4.0);
        let right = self.panel.min.x + self.panel.size.x - PAD;
        Rect {
            min: Vec2::new(right - size.x, self.panel.min.y + 8.0),
            size,
        }
    }

    /// The panel, its tabs, the line between its halves, and the bar that
    /// says how far the list, `long` in all, is moved up.
    fn draw(&self, out: &mut Vec<UiRect>, book: &Book, long: f32, keys: &[(Page, String)]) {
        let p = self.panel;
        out.push(UiRect::srgb(p.min, p.size, [0.04, 0.05, 0.07], 0.93));
        outline(out, p.min, p.size, 2.0, [1.0; 3], 0.14);
        draw_tabs(
            out,
            &self.tabs(keys),
            book.page.unwrap_or(Page::Bag),
            book.cursor,
        );
        let shut = self.shut();
        let hot = book.cursor.is_some_and(|c| shut.contains(c));
        button(out, shut, "x", (false, hot, true));
        let d = self.detail;
        out.push(UiRect::srgb(d.min, d.size, [1.0; 3], 0.04));
        let l = self.list;
        if long > l.size.y {
            let part = l.size.y / long;
            let at = l.min + Vec2::new(l.size.x - 4.0, book.up() * part);
            let size = Vec2::new(4.0, l.size.y * part);
            out.push(UiRect::srgb(at, size, [1.0; 3], 0.3));
        }
    }
}

/// Something in a list to choose: which, and where from the list's own top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub of: usize,
    pub rect: Rect,
}

/// What a press on an open book means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Off it, or on its corner: shut it.
    Shut,
    Turn(Page),
    /// Choose this of the list.
    Choose(usize),
    /// One of the buttons under what's chosen.
    Button(usize),
    Nothing,
}

/// A page as laid out for a screen.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub cells: Vec<Cell>,
    /// How long the list is.
    pub long: f32,
}

/// How far each page is moved up, what's chosen on it, and which is open
/// (never the bag: that's `inventory.rs`).
#[derive(Default)]
pub struct Book {
    page: Option<Page>,
    pub cursor: Option<Vec2>,
    up: [f32; PAGES],
    chosen: [Option<usize>; PAGES],
}

impl Book {
    pub fn page(&self) -> Option<Page> {
        self.page
    }

    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    pub fn open(&mut self, page: Option<Page>) {
        self.page = page.filter(|p| *p != Page::Bag);
    }

    fn at(&self) -> usize {
        self.page.unwrap_or(Page::Bag) as usize
    }

    pub fn up(&self) -> f32 {
        self.up[self.at()]
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen[self.at()]
    }

    pub fn choose(&mut self, of: usize) {
        let at = self.at();
        self.chosen[at] = Some(of);
    }

    /// Move the list up by `by`, as far as it goes.
    pub fn scroll(&mut self, by: f32, frame: &Frame, laid: &Laid) {
        let most = (laid.long - frame.list.size.y).max(0.0);
        let at = self.at();
        self.up[at] = (self.up[at] + by).clamp(0.0, most);
    }

    /// Have `of` in sight.
    pub fn show(&mut self, of: usize, frame: &Frame, laid: &Laid) {
        if let Some(c) = laid.cells.iter().find(|c| c.of == of) {
            let middle = c.rect.centre().y - self.up() - frame.list.size.y / 2.0;
            self.scroll(middle, frame, laid);
        }
    }

    /// Where a cell is on the screen; none if it isn't all in sight.
    pub fn place(&self, frame: &Frame, r: Rect) -> Option<Rect> {
        let l = frame.list;
        let y = r.min.y - self.up();
        (y >= -0.5 && y + r.size.y <= l.size.y + 0.5).then_some(Rect {
            min: l.min + Vec2::new(r.min.x, y),
            size: r.size,
        })
    }

    /// Whether the pointer's on this of the list.
    pub fn over(&self, r: Rect) -> bool {
        self.cursor.is_some_and(|c| r.contains(c))
    }

    /// What a press where the pointer is means, with `buttons` under what's
    /// chosen.
    pub fn hit(
        &self,
        frame: &Frame,
        laid: &Laid,
        buttons: &[Rect],
        keys: &[(Page, String)],
    ) -> Hit {
        let Some(c) = self.cursor else {
            return Hit::Nothing;
        };
        if !frame.panel.contains(c) || frame.shut().contains(c) {
            return Hit::Shut;
        }
        if let Some(t) = frame.tabs(keys).iter().find(|t| t.rect.contains(c)) {
            return Hit::Turn(t.page);
        }
        if let Some(k) = buttons.iter().position(|b| b.contains(c)) {
            return Hit::Button(k);
        }
        let on = |k: &&Cell| self.place(frame, k.rect).is_some_and(|r| r.contains(c));
        match laid.cells.iter().find(on) {
            Some(k) => Hit::Choose(k.of),
            None => Hit::Nothing,
        }
    }

    pub fn draw(&self, frame: &Frame, laid: &Laid, keys: &[(Page, String)]) -> Vec<UiRect> {
        let mut out = Vec::new();
        frame.draw(&mut out, self, laid.long, keys);
        out
    }
}

/// `n` buttons as wide as `within`, side by side at its bottom.
pub fn buttons(within: Rect, n: usize) -> Vec<Rect> {
    const HIGH: f32 = 32.0;
    let wide = (within.size.x - 16.0 - 8.0 * (n as f32 - 1.0)) / n.max(1) as f32;
    let at = within.min + Vec2::new(8.0, within.size.y - HIGH - 8.0);
    (0..n)
        .map(|k| Rect {
            min: (at + Vec2::X * k as f32 * (wide + 8.0)).round(),
            size: Vec2::new(wide.floor(), HIGH),
        })
        .collect()
}

/// Lines of text down a pane, wrapped to it, for as far as there's room.
pub struct Pen {
    at: Vec2,
    wide: f32,
    end: f32,
}

impl Pen {
    /// In `within`, down to `end` of it.
    pub fn new(within: Rect, end: f32) -> Self {
        Self {
            at: within.min + 8.0,
            wide: within.size.x - 16.0,
            end,
        }
    }

    pub fn skip(&mut self, by: f32) {
        self.at.y += by;
    }

    /// Where the next line goes, if there's room for one.
    pub fn next(&self) -> Option<Vec2> {
        (self.at.y + CELL.y * PX <= self.end).then_some(self.at)
    }

    pub fn write(&mut self, out: &mut Vec<UiRect>, said: &str, rgb: [f32; 3]) {
        self.write_in(out, said, rgb, 0.0);
    }

    /// The same, `in_by` further in.
    pub fn write_in(&mut self, out: &mut Vec<UiRect>, said: &str, rgb: [f32; 3], in_by: f32) {
        let most = ((self.wide - in_by) / (CELL.x * PX)).max(4.0) as usize;
        for line in wrap(said, most) {
            let Some(at) = self.next() else {
                return;
            };
            text(out, at + Vec2::X * in_by, &line, PX, rgb);
            self.at.y += LINE;
        }
    }
}

/// `text` in lines of at most `most` characters, broken between words.
pub fn wrap(text: &str, most: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("there's always one");
        let long = line.chars().count() + word.chars().count();
        if line.is_empty() {
            line.push_str(word);
        } else if long < most {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.into());
        }
    }
    lines
}

#[cfg(test)]
pub const SCREENS: [Vec2; 5] = [
    Vec2::new(1920.0, 1080.0),
    Vec2::new(1280.0, 720.0),
    Vec2::new(844.0, 390.0),
    Vec2::new(390.0, 844.0),
    Vec2::new(600.0, 1298.0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_halves_and_the_tabs_are_on_the_panel_on_any_screen() {
        for screen in SCREENS {
            let f = Frame::new(screen);
            let all = [(Page::Bag, "E"), (Page::Make, "K"), (Page::Goals, "J")];
            let keys = all.map(|(p, k)| (p, k.to_string()));
            let tabs = f.tabs(&keys);
            let within = |r: Rect, out: Rect| {
                let (a, b) = (r.min + r.size, out.min + out.size);
                r.min.cmpge(out.min).all() && a.cmple(b + 0.6).all()
            };
            let all = [f.list, f.detail, f.shut()];
            for r in all.into_iter().chain(tabs.iter().map(|t| t.rect)) {
                assert!(within(r, f.panel), "{screen}: {r:?} in {:?}", f.panel);
                assert!(r.size.min_element() > 20.0);
            }
            let last = tabs.last().unwrap().rect;
            assert!(last.min.x + last.size.x < f.shut().min.x, "{screen}");
            assert!(f.panel.min.y + f.panel.size.y <= screen.y - 80.0);
        }
    }

    #[test]
    fn text_wraps_between_words() {
        assert_eq!(wrap("to be or not", 6), ["to be", "or not"]);
        assert_eq!(wrap("", 6), [""]);
    }
}
