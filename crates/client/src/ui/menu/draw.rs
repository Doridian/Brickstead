//! How the menu's screens look: each laid out on a `Page`, top to bottom.

use brickstead_common::auth;
use brickstead_common::rules::Mode;
use glam::Vec2;

mod keys;
mod report;
mod running;
mod widgets;

pub(super) use running::LEAST_ROWS;

use super::running::ways_in;
use super::servers::Row;
use super::{Button, Hit, Menu, ROWS, SERVER_ROWS, Screen};
use crate::input::bindings::Act;
use crate::net::online::SignIn;
use crate::net::profile;
use crate::ui::brick::{self, Brick};
use crate::ui::edit::{self, Edit, Laid};
use crate::ui::inventory::Rect;
use crate::ui::options::Item;
use crate::ui::{self, UiRect};
use crate::worlds;

/// Lines about the server picked.
const ABOUT: usize = 6;
/// Characters across the column everything's in.
const COLUMN: f32 = 36.0;
/// And as few as they can do with, so that buttons on a phone are as big as
/// they go.
const NARROWEST: f32 = 34.0;

const VERSION: &str = concat!("Brickstead ", env!("CARGO_PKG_VERSION"));

const HEADING: [f32; 3] = [1.0, 0.95, 0.75];
/// The game's name, letter by letter.
const NAME: [[f32; 3]; 4] = [
    [0.85, 0.2, 0.16],
    [0.97, 0.78, 0.2],
    [0.2, 0.45, 0.8],
    [0.25, 0.65, 0.33],
];
/// The plate a screen's on.
const PLATE: [f32; 3] = [0.1, 0.12, 0.17];
/// A row that's picked, and one the mouse is on.
const PICKED: [f32; 3] = [0.16, 0.38, 0.68];
const OVER: [f32; 3] = [0.18, 0.22, 0.32];

impl Button {
    /// The brick it's on.
    fn brick(self) -> Brick {
        match self {
            Button::Singleplayer
            | Button::Play
            | Button::Create
            | Button::Ok
            | Button::Join
            | Button::Resume
            | Button::OpenPage
            | Button::Send => Brick::Go,
            Button::Back | Button::Cancel | Button::Quit | Button::MainMenu => Brick::Quiet,
            Button::Delete | Button::Remove => Brick::Bad,
            Button::Download => Brick::Bright,
            #[cfg(not(target_arch = "wasm32"))]
            Button::Update => Brick::Bright,
            Button::Running(p) if p.is_harsh() => Brick::Bad,
            _ => Brick::Plain,
        }
    }
}

/// A row of a list: what it says at its left and right, and whether it's
/// picked.
struct Entry {
    left: String,
    right: String,
    picked: bool,
    /// Has a checkmark after its name: an official server.
    checked: bool,
}

impl Entry {
    fn new(left: String, right: String, picked: bool) -> Self {
        Self {
            left,
            right,
            picked,
            checked: false,
        }
    }
}

/// The checkmark, in font pixels. It's none of the font's, so that no name can
/// have one in it.
const CHECKMARK: [&str; 7] = [
    ".......", "......#", ".....##", "#...##.", "##.##..", ".###...", "..#....",
];
const CHECKED: [f32; 3] = [0.35, 0.85, 1.0];

/// A screen being laid out, from the top down.
pub(super) struct Page {
    out: Vec<UiRect>,
    /// What can be clicked, and where.
    hits: Vec<(Rect, Hit)>,
    /// Where the fields' text went.
    laid: Vec<(usize, Laid)>,
    /// How big the window is, and a font pixel.
    size: Vec2,
    px: f32,
    /// Where it starts, in window heights, if not where the screen would.
    top: Option<f32>,
    /// What can be in two columns is ([`Page::halves`]).
    wide: bool,
    /// Where those start, and how far down the first goes.
    halves: Option<(f32, f32)>,
    /// The column everything's in, and how far down it that is.
    left: f32,
    width: f32,
    y: f32,
    /// How high a line of text is, and a button; and the room between two.
    line: f32,
    row_h: f32,
    gap: f32,
    hover: Option<Vec2>,
}

impl Page {
    fn new(size: Vec2, px: f32, top: Option<f32>, hover: Option<Vec2>) -> Self {
        let width = (ui::CELL.x * px * COLUMN).min(size.x - 2.0 * px);
        let line = ui::CELL.y * px;
        let mut page = Self {
            out: Vec::new(),
            hits: Vec::new(),
            laid: Vec::new(),
            size,
            px,
            top,
            wide: false,
            halves: None,
            left: (size.x - width) / 2.0,
            width,
            y: 0.0,
            line,
            row_h: line * 2.0,
            gap: px * 3.0,
            hover,
        };
        page.start(0.16);
        page
    }

    /// Start as far down the window as this screen usually does.
    fn start(&mut self, usual: f32) {
        self.y = (self.size.y * self.top.unwrap_or(usual)).max(self.px * 2.0);
    }

    /// On a low, wide window what follows is in the left half, up to
    /// [`Page::other_half`], and what's after that in the right.
    fn halves(&mut self) {
        if self.wide {
            let most = ui::CELL.x * self.px * COLUMN;
            self.width = ((self.size.x - 3.0 * self.gap) / 2.0).min(most);
            self.left = (self.size.x - self.gap) / 2.0 - self.width;
            self.halves = Some((self.y, self.y));
        }
    }

    fn other_half(&mut self) {
        if let Some((top, _)) = self.halves {
            self.halves = Some((top, self.y));
            self.y = top;
            self.left = (self.size.x + self.gap) / 2.0;
        }
    }

    /// Put a plate under all that's been laid out from the `from`th
    /// rectangle on, as far as there's room round it.
    fn plate(&mut self, from: usize) {
        let around = |(min, max): (Vec2, Vec2), r: &UiRect| {
            let [x, y, w, h] = r.rect;
            (min.min(Vec2::new(x, y)), max.max(Vec2::new(x + w, y + h)))
        };
        let none = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        let (min, max) = self.out[from..].iter().fold(none, around);
        if min.x > max.x {
            return;
        }
        let px = self.px;
        let studs = brick::STUD * px;
        let min = (min - 6.0 * px).max(Vec2::ZERO).floor();
        let max = (max + 6.0 * px).min(self.size).floor();
        let mut under = Vec::new();
        if min.y >= studs {
            brick::studs(&mut under, min.x, min.y, max.x - min.x, px, PLATE, 0.9);
        }
        let rect = Rect {
            min,
            size: max - min,
        };
        brick::side(&mut under, rect, px, PLATE, 0.86);
        self.out.splice(from..from, under);
    }

    /// How far down it goes.
    fn bottom(&self) -> f32 {
        self.halves.map_or(self.y, |(_, left)| self.y.max(left))
    }

    /// The next row's rectangle, all across.
    fn next_row(&self) -> Rect {
        Rect {
            min: Vec2::new(self.left, self.y),
            size: Vec2::new(self.width, self.row_h),
        }
    }

    fn is_over(&self, rect: Rect) -> bool {
        self.hover.is_some_and(|c| rect.contains(c))
    }

    fn fill(&mut self, rect: Rect, rgb: [f32; 3], alpha: f32) {
        self.out.push(UiRect::srgb(rect.min, rect.size, rgb, alpha));
    }

    fn text(&mut self, at: Vec2, text: &str, rgb: [f32; 3]) {
        ui::text(&mut self.out, at, text, self.px, rgb);
    }

    /// `text` in the middle of the window, `scale` times as big.
    fn centred(&mut self, text: &str, scale: f32, rgb: [f32; 3]) {
        let px = self.px * scale;
        let left = (self.size.x - ui::text_width(text, px)) / 2.0;
        ui::text(&mut self.out, Vec2::new(left, self.y), text, px, rgb);
    }

    pub(super) fn title(&mut self, text: &str, scale: f32) {
        self.lettered(text, scale, &[HEADING]);
    }

    /// The same, its letters in `colours` by turns.
    fn lettered(&mut self, text: &str, scale: f32, colours: &[[f32; 3]]) {
        let px = self.px * scale;
        let left = ((self.size.x - ui::text_width(text, px)) / 2.0).floor();
        let at = Vec2::new(left, self.y.floor());
        match scale > 1.0 {
            true => brick::lettering(&mut self.out, at, text, px, colours),
            false => self.centred(text, scale, colours[0]),
        }
        self.y += self.line * scale + self.line;
    }

    /// `text` in lines as long as fit.
    fn wrapped(&self, text: &str) -> Vec<String> {
        wrap(text, (self.width / (ui::CELL.x * self.px)) as usize)
    }

    pub(super) fn paragraph(&mut self, text: &str, rgb: [f32; 3]) {
        for l in self.wrapped(text) {
            self.text(Vec2::new(self.left, self.y), &l, rgb);
            self.y += self.line + self.px;
        }
        self.y += self.gap;
    }

    /// The same with each line in the middle; nothing for no text.
    fn middle(&mut self, text: &str, rgb: [f32; 3]) {
        let lines = self.wrapped(text);
        for l in &lines {
            self.centred(l, 1.0, rgb);
            self.y += self.line + self.px;
        }
        if !lines.is_empty() {
            self.y += self.gap * 2.0;
        }
    }

    /// Button `b` saying `label`, which can be pressed if it's `enabled`.
    fn button(&mut self, rect: Rect, b: Button, label: &str, enabled: bool) {
        let brick = if enabled { b.brick() } else { Brick::Off };
        let look = (self.is_over(rect), true);
        brick::button(&mut self.out, rect, self.px, brick, label, look);
        if enabled {
            self.hits.push((rect, Hit::Button(b)));
        }
    }

    /// A column of buttons, one under another.
    fn column(&mut self, menu: &Menu, buttons: &[(Button, bool)]) {
        for &(b, enabled) in buttons {
            self.button(self.next_row(), b, &menu.label(b), enabled);
            self.y += self.row_h + self.gap;
        }
    }

    /// A row of buttons side by side.
    pub(super) fn row(&mut self, menu: &Menu, buttons: &[(Button, bool)]) {
        let n = buttons.len() as f32;
        let w = (self.width - self.gap * (n - 1.0)) / n;
        for (k, &(b, enabled)) in buttons.iter().enumerate() {
            let rect = Rect {
                min: Vec2::new(self.left + k as f32 * (w + self.gap), self.y),
                size: Vec2::new(w, self.row_h),
            };
            self.button(rect, b, &menu.label(b), enabled);
        }
        self.y += self.row_h + self.gap;
    }

    /// The mark of an official server, as high as text at `at`.
    fn checkmark(&mut self, at: Vec2) {
        let px = self.px;
        for (y, row) in CHECKMARK.iter().enumerate() {
            for (x, _) in row.bytes().enumerate().filter(|&(_, b)| b == b'#') {
                // (A font pixel down, as glyphs are.)
                let min = at + Vec2::new(x as f32, y as f32 + 1.0) * px;
                let size = Vec2::splat(px);
                self.fill(Rect { min, size }, CHECKED, 1.0);
            }
        }
    }

    /// A list of `rows` from the `scroll`th on, `shown` at once, or `empty`
    /// if there are none.
    fn list(&mut self, rows: &[Entry], scroll: usize, shown: usize, empty: &str) {
        let some = rows.get(scroll..).unwrap_or_default();
        self.list_part(some, rows.len(), scroll, shown, empty);
    }

    /// The same for a list of `count`, given the rows from the `scroll`th on.
    fn list_part(
        &mut self,
        rows: &[Entry],
        count: usize,
        scroll: usize,
        shown: usize,
        empty: &str,
    ) {
        let (left, width, px, row_h) = (self.left, self.width, self.px, self.row_h);
        let top = self.y;
        let whole = Rect {
            min: Vec2::new(left, top),
            size: Vec2::new(width, shown as f32 * row_h),
        };
        self.fill(whole, [0.05, 0.06, 0.1], 0.8);
        if rows.is_empty() {
            self.text(whole.min + px * 3.0, empty, [0.7; 3]);
        }
        for (k, entry) in rows.iter().enumerate().take(shown) {
            let (right, picked) = (&entry.right, entry.picked);
            let rect = Rect {
                min: Vec2::new(left, top + k as f32 * row_h),
                size: Vec2::new(width, row_h),
            };
            if picked {
                brick::side(&mut self.out, rect, px, PICKED, 1.0);
            } else if self.is_over(rect) {
                self.fill(rect, OVER, 0.9);
            }
            let at = rect.min + Vec2::new(px * 3.0, (row_h - self.line) / 2.0);
            let room = (width - px * 6.0) / (ui::CELL.x * px);
            let room = (room as usize).saturating_sub(right.chars().count() + 1);
            let room = room.saturating_sub(if entry.checked { 2 } else { 0 });
            let name: String = entry.left.chars().take(room).collect();
            self.text(at, &name, [1.0; 3]);
            if entry.checked {
                let after = ui::text_width(&name, px) + 2.0 * px;
                self.checkmark(at + Vec2::new(after, 0.0));
            }
            let w = ui::text_width(right, px);
            let at = Vec2::new(left + width - w - px * 3.0, at.y);
            self.text(at, right, [0.6; 3]);
            self.hits.push((rect, Hit::Row(scroll + k)));
        }
        self.y = top + whole.size.y;
        if count > shown {
            let more = format!(
                "{}-{} of {} (scroll for more)",
                scroll + 1,
                (scroll + shown).min(count),
                count
            );
            let w = ui::text_width(&more, px);
            let at = Vec2::new(left + (width - w) / 2.0, self.y + px);
            self.text(at, &more, [0.6; 3]);
        }
        self.y += self.line + px * 6.0;
    }

    /// A text field, the `k`th. Can't be typed into if it's `locked`; typed
    /// into it's where `focus` says.
    fn field(&mut self, k: usize, label: &str, value: &str, locked: bool, focus: Option<&Edit>) {
        let px = self.px;
        self.text(Vec2::new(self.left, self.y), label, [0.8; 3]);
        self.y += self.line + px;
        let rect = self.next_row();
        let back = if locked {
            [0.16, 0.17, 0.2]
        } else {
            [0.03, 0.04, 0.07]
        };
        self.fill(rect, back, 0.95);
        let edge = if focus.is_some() {
            [0.9, 0.92, 1.0]
        } else {
            [0.35, 0.38, 0.5]
        };
        ui::outline(&mut self.out, rect.min, rect.size, px / 2.0, edge, 1.0);
        let frame = edit::Frame {
            at: rect.min + Vec2::new(px * 3.0, (self.row_h - self.line) / 2.0),
            px,
            across: ((self.width - px * 6.0) / (ui::CELL.x * px)) as usize,
            rows: 1,
        };
        let text: Vec<char> = value.chars().collect();
        let rgb = if locked { [0.55; 3] } else { [1.0; 3] };
        let laid = edit::draw(&mut self.out, frame, &text, focus, rgb);
        if !locked {
            self.hits.push((rect, Hit::Field(k)));
            self.laid.push((k, laid));
        }
        self.y += self.row_h + self.gap * 2.0;
    }

    /// Setting `k`, called `label` and at `value`: its row is its own
    /// slider, filled as far `along` as it's set.
    fn setting(&mut self, k: usize, label: &str, value: &str, along: Option<f32>, picked: bool) {
        let (rect, px) = (self.next_row(), self.px);
        let fill = if picked || self.is_over(rect) {
            [0.16, 0.19, 0.3]
        } else {
            [0.05, 0.06, 0.1]
        };
        self.fill(rect, fill, 0.85);
        if let Some(along) = along {
            let far = Rect {
                min: rect.min,
                size: Vec2::new(self.width * along, self.row_h),
            };
            brick::side(&mut self.out, far, px, PICKED, 1.0);
        }
        let at = rect.min + Vec2::new(px * 5.0, (self.row_h - self.line) / 2.0);
        self.text(at, label, [1.0; 3]);
        let w = ui::text_width(value, px);
        let at = Vec2::new(self.left + self.width - w - px * 5.0, at.y);
        self.text(at, value, HEADING);
        self.hits.push((rect, Hit::Setting(k)));
        self.y += self.row_h + px;
    }
}

impl Menu {
    /// Lay the screen out for a window `size` pixels big: its rectangles,
    /// with what can be clicked remembered.
    pub fn draw(&mut self, size: Vec2, in_game: bool) -> Vec<UiRect> {
        let mut out = self.fit(size, in_game);
        // The version, in a corner of them all.
        let px = (size.min_element() / 360.0).round().clamp(1.0, 4.0);
        let at = Vec2::new(4.0, 0.0) * px + Vec2::Y * (size.y - (ui::CELL.y + 3.0) * px);
        ui::text(&mut out, at.floor(), VERSION, px, [0.8, 0.83, 0.9]);
        out
    }

    fn fit(&mut self, size: Vec2, in_game: bool) -> Vec<UiRect> {
        // As big as goes on the window: first with less room over it, then in
        // two columns if it's a low one (a phone held sideways), then smaller. The column goes across it whole, too.
        let across = (size.x / (ui::CELL.x * NARROWEST + 2.0)).floor().max(1.0);
        let most = (size.y / 240.0).floor().clamp(2.0, 4.0).min(across);
        let wide = size.x > size.y * 1.6;
        for (px, top, wide) in [
            (most, None, false),
            (most, Some(0.025), false),
            (most, Some(0.025), wide),
            (most - 1.0, None, false),
            (most - 1.0, Some(0.025), false),
        ] {
            let (out, bottom) = self.lay_out(size, in_game, px.max(1.0), (top, wide));
            if bottom <= size.y {
                return out;
            }
        }
        self.lay_out(size, in_game, 1.0, (Some(0.01), false)).0
    }

    /// The same with font pixels of `px`, starting at `top` of the window's
    /// height or where the screen usually does, and `wide` or not; and how far
    /// down it goes.
    fn lay_out(
        &mut self,
        size: Vec2,
        in_game: bool,
        px: f32,
        (top, wide): (Option<f32>, bool),
    ) -> (Vec<UiRect>, f32) {
        self.hits.clear();
        let Some(screen) = self.screen.clone() else {
            return (Vec::new(), 0.0);
        };
        let mut page = Page::new(size, px, top, self.cursor);
        page.wide = wide;
        // A dim veil over the game, or the sky alone.
        let veil = Rect {
            min: Vec2::ZERO,
            size,
        };
        page.fill(veil, [0.02, 0.03, 0.06], if in_game { 0.5 } else { 0.1 });
        let from = page.out.len();
        match &screen {
            Screen::Main => self.main_page(&mut page),
            Screen::Pause => self.pause_page(&mut page),
            Screen::Settings(_) => self.settings_page(&mut page, "Settings"),
            Screen::Graphics(_) => self.settings_page(&mut page, "Graphics"),
            Screen::Report { text, shot, .. } => self.report_page(&mut page, text, *shot),
            Screen::Keys(_) => self.keys_page(&mut page),
            Screen::Worlds => self.worlds_page(&mut page),
            Screen::Servers { public } => self.servers_page(&mut page, *public),
            Screen::SignIn => self.sign_in_page(&mut page),
            Screen::Create { .. } => self.form_page(&mut page, "New world", Button::Create),
            Screen::Rename { world, .. } => {
                self.form_page(&mut page, &format!("Rename {}", world.name), Button::Ok)
            }
            Screen::Copy { world, .. } => {
                self.form_page(&mut page, &format!("Copy {}", world.name), Button::Ok)
            }
            Screen::Open { .. } => self.open_page(&mut page),
            Screen::Password { wrong, .. } => self.password_page(&mut page, *wrong),
            Screen::Join { .. } => self.form_page(&mut page, "Add a server", Button::Join),
            Screen::Account { .. } => self.form_page(&mut page, "Account", Button::Save),
            Screen::Delete { world } => {
                page.title(&format!("Delete {}?", world.name), 2.0);
                page.middle("It's gone for good: this can't be undone.", [1.0, 0.7, 0.6]);
                page.row(self, &[(Button::Delete, true), (Button::Back, true)]);
            }
            Screen::Running(sheet) => self.sheet_page(&mut page, sheet),
            Screen::Rejoin(why) => {
                page.title("Connection lost", 2.0);
                page.middle(
                    "Joining again by itself as soon as the server is back...",
                    [1.0; 3],
                );
                page.middle(why, [1.0, 0.85, 0.7]);
                page.column(self, &[(Button::MainMenu, true)]);
            }
            Screen::Message(text, _) => {
                page.middle(text, [1.0, 0.85, 0.7]);
                page.column(self, &[(Button::Ok, true)]);
            }
        }
        let bottom = page.bottom();
        if screen != Screen::Main {
            page.plate(from);
        }
        self.hits = page.hits;
        let field = self.focus();
        if let Some((_, laid)) = page.laid.iter().find(|l| l.0 == field) {
            self.edit.lay(laid.clone());
        }
        self.laid = page.laid;
        (page.out, bottom)
    }

    /// What button `b` says, as things are.
    fn label(&self, b: Button) -> String {
        match (b, self.hdr, self.lan.as_ref().and_then(|o| o.port)) {
            (Button::Hdr, Some(set), _) => set.into(),
            (Button::Fullscreen, ..) if self.touch && self.options.fullscreen => {
                "Leave fullscreen".into()
            }
            // (No key for it where there are no keys.)
            (Button::Fullscreen, ..) if self.touch => "Fullscreen".into(),
            (Button::Fullscreen, ..) => {
                let what = match self.options.fullscreen {
                    true => "Leave fullscreen",
                    false => "Fullscreen",
                };
                format!("{what} ({})", self.options.keys.name(Act::Fullscreen))
            }
            #[cfg(not(target_arch = "wasm32"))]
            (Button::Update, ..) => match &self.newer {
                Some(n) if n.ready => format!("Restart to update to {}", n.version),
                Some(n) => format!("Get version {}", n.version),
                None => b.label().into(),
            },
            (Button::Running(p), ..) => self.running_label(p),
            (Button::Share, _, Some(port)) => format!("Open to others, port {port}"),
            (Button::Mode, ..) => match self.screen {
                Some(Screen::Create { mode, .. }) => format!("Mode: {}", mode.name()),
                _ => b.label().into(),
            },
            _ => b.label().into(),
        }
    }

    fn main_page(&self, page: &mut Page) {
        // As big as fits, with room for its rim.
        let name = brickstead_common::GAME_NAME;
        let most = (page.size.x - 4.0 * page.px) / ui::text_width(name, page.px);
        page.lettered(name, most.floor().clamp(2.0, 4.0), &NAME);
        let mut buttons = vec![
            (Button::Singleplayer, true),
            (Button::Multiplayer, true),
            (Button::Settings, true),
        ];
        #[cfg(not(target_arch = "wasm32"))]
        if self.newer.is_some() {
            buttons.insert(0, (Button::Update, true));
        }
        if cfg!(not(target_arch = "wasm32")) {
            buttons.push((Button::Quit, true));
        } else if crate::RELEASE.is_some() && !self.touch {
            buttons.push((Button::Download, true));
        }
        page.column(self, &buttons);
    }

    fn pause_page(&self, page: &mut Page) {
        page.title("Paused", 2.0);
        let mut buttons = vec![
            (Button::Resume, true),
            (Button::Plans, true),
            (Button::Settings, true),
            (Button::Report, true),
            (Button::MainMenu, true),
        ];
        if self.lan.is_some() {
            buttons.insert(1, (Button::Share, true));
        }
        if cfg!(not(target_arch = "wasm32")) {
            buttons.push((Button::Quit, true));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.newer.is_some() {
            buttons.insert(1, (Button::Update, true));
        }
        if self.fill.is_some() {
            buttons.insert(1, (Button::Fullscreen, true));
        }
        // (Side by side over the settings.)
        let at = buttons.iter().position(|b| b.0 == Button::Settings);
        let rest = buttons.split_off(at.unwrap_or(buttons.len()));
        page.column(self, &buttons);
        let running = ways_in(&self.running);
        if !running.is_empty() {
            page.row(self, &running);
        }
        page.column(self, &rest);
        // (With another key for it there's nothing to look out for.)
        let control = self.options.keys.name(Act::Sprint) == "Control";
        if control && self.fill == Some(true) && !self.options.fullscreen && !self.touch {
            page.y += page.gap;
            let forward = self.options.keys.name(Act::Forward);
            let why =
                format!("In fullscreen, Control {forward} sprints and doesn't close the tab.");
            page.centred(&why, 1.0, [0.8, 0.85, 0.9]);
            page.y += page.line;
        }
    }

    fn settings_page(&self, page: &mut Page, title: &str) {
        page.start(0.06);
        page.title(title, 2.0);
        for (k, &item) in self.items().iter().enumerate() {
            let (value, along) = (self.options.shown(item), self.options.along(item));
            let label = match item {
                Item::Fullscreen if !self.touch => {
                    format!(
                        "{} ({})",
                        item.label(),
                        self.options.keys.name(Act::Fullscreen)
                    )
                }
                _ => item.label().into(),
            };
            page.setting(k, &label, &value, along, self.field == k);
        }
        page.y += page.gap;
        let mut buttons = vec![(Button::Back, true), (Button::Defaults, true)];
        match self.screen {
            Some(Screen::Settings(_)) => {
                page.row(self, &[(Button::Graphics, true), (Button::Keys, true)]);
            }
            _ if self.hdr.is_some() => buttons.push((Button::Hdr, true)),
            _ => {}
        }
        page.row(self, &buttons);
    }

    fn worlds_page(&mut self, page: &mut Page) {
        page.title("Singleplayer", 2.0);
        let list = self.worlds.list();
        self.scroll = self.scroll.min(list.len().saturating_sub(ROWS));
        let now = brickstead_common::hub::now();
        let rows: Vec<Entry> = list
            .iter()
            .map(|w| {
                let picked = self.selected.as_ref() == Some(&w.id);
                let when = match w.played {
                    Some(at) if !picked => worlds::ago(at, now),
                    _ => format!("seed {}", w.seed),
                };
                Entry::new(w.name.clone(), when, picked)
            })
            .collect();
        let empty = if self.worlds.busy() {
            "..."
        } else {
            "No worlds yet: make a new one"
        };
        page.list(&rows, self.scroll, ROWS, empty);
        let some = self.selected().is_some();
        page.row(self, &[(Button::Play, some), (Button::New, true)]);
        page.row(
            self,
            &[
                (Button::Copy, some),
                (Button::Rename, some),
                (Button::Delete, some),
                (Button::Back, true),
            ],
        );
    }

    fn servers_page(&mut self, page: &mut Page, public: bool) {
        page.start(0.04);
        let (heading, other) = if public {
            ("Public servers", Button::Mine)
        } else {
            ("Multiplayer", Button::Public)
        };
        page.title(heading, 2.0);
        self.scroll = (self.scroll).min(self.rows.len().saturating_sub(SERVER_ROWS));
        let has_hub = profile::with(|p| p.hub().is_some());
        let empty = match (public, self.online.public()) {
            (false, _) => "None yet: look at Public servers",
            (true, _) if !has_hub => "No hub: see Account",
            (true, None) => "...",
            (true, Some(Err(_))) => "Can't reach the hub",
            (true, Some(Ok(_))) => "Nobody has a public server up",
        };
        let rows: Vec<Entry> = (self.rows.iter())
            .map(|r| {
                let picked = self.picked.as_ref() == Some(&r.id());
                let near = if r.near { "LAN " } else { "" };
                Entry {
                    left: r.name.clone(),
                    right: format!("{near}{}", r.state()),
                    picked,
                    checked: r.official,
                }
            })
            .collect();
        page.list(&rows, self.scroll, SERVER_ROWS, empty);
        let picked = self.picked();
        let about = page.wrapped(&picked.map(Row::about).unwrap_or_default());
        for (k, l) in about.iter().take(ABOUT).enumerate() {
            let at = Vec2::new(page.left, page.y + k as f32 * page.line);
            page.text(at, l, [0.8; 3]);
        }
        page.y += ABOUT as f32 * page.line + page.gap;
        page.row(self, &[(Button::Join, picked.is_some()), (other, true)]);
        let keep = match picked {
            Some(r) if r.saved.is_none() => (Button::Save, true),
            _ => (Button::Remove, picked.is_some()),
        };
        page.row(self, &[(Button::Add, true), keep]);
        page.row(self, &[(Button::Account, true), (Button::Back, true)]);
    }

    fn sign_in_page(&mut self, page: &mut Page) {
        const PLAIN: [f32; 3] = [0.85; 3];
        page.title("Sign in", 2.0);
        let mut buttons = vec![(Button::OpenPage, true)];
        match self.online.signing_in() {
            SignIn::Waiting(link) => {
                page.paragraph(
                    "Sign in on the page in your browser, check that it shows this code, and \
                     say yes:",
                    PLAIN,
                );
                page.title(&link.code, 3.0);
                page.paragraph(&format!("The page is {}", link.url), PLAIN);
            }
            SignIn::OnSite => page.paragraph(
                "Sign in on the account page that opened: the game follows by itself.",
                PLAIN,
            ),
            _ => {
                page.paragraph("Asking the hub...", PLAIN);
                buttons.clear();
            }
        }
        buttons.push((Button::Back, true));
        page.row(self, &buttons);
    }

    /// The fields to fill in on this screen.
    pub(super) fn fields_part(&mut self, page: &mut Page) {
        let (focus, name) = (self.focus(), self.locked_name());
        let edit = self.edit.clone();
        for (k, (label, value)) in self.fields().into_iter().enumerate() {
            let focus = (k == focus).then_some(&edit);
            match name.as_ref().filter(|_| k == 0) {
                Some(name) => page.field(k, "Name (your account's)", name, true, focus),
                None => page.field(k, label, value, false, focus),
            }
        }
        page.y += page.gap;
    }

    /// A screen with text to fill in, and `ok` to go by it.
    fn form_page(&mut self, page: &mut Page, heading: &str, ok: Button) {
        page.title(heading, 2.0);
        self.fields_part(page);
        if let Some(Screen::Create { mode, .. }) = &self.screen {
            let what = match mode {
                Mode::Creative => "Fly, build with everything, and nothing hurts.",
                _ => "Mine what you build with, and stay alive.",
            };
            page.column(self, &[(Button::Mode, true)]);
            page.paragraph(what, HEADING);
        }
        let mut buttons = vec![(ok, true)];
        match self.screen {
            Some(Screen::Join { .. }) => buttons.push((Button::Save, true)),
            Some(Screen::Account { .. }) => {
                let (who, button) = profile::with(|p| match p.account() {
                    Some(a) => (format!("Signed in as {}", a.user.name), Button::SignOut),
                    None => (
                        format!(
                            "Not signed in. Without an account your id is {}",
                            auth::uuid(&auth::offline_id(&p.identity.public()))
                        ),
                        Button::SignIn,
                    ),
                });
                page.paragraph(&who, HEADING);
                buttons.push((button, true));
            }
            _ => {}
        }
        buttons.push((Button::Back, true));
        page.row(self, &buttons);
    }
}

/// `text` in lines of at most `width` characters, broken between words,
/// and within those longer than a line.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut last = 0;
    for word in text.split_whitespace() {
        let word: Vec<char> = word.chars().collect();
        for (k, part) in word.chunks(width.max(1)).enumerate() {
            match lines.last_mut() {
                Some(l) if k == 0 && last + 1 + part.len() <= width => {
                    l.push(' ');
                    l.extend(part);
                    last += 1 + part.len();
                }
                _ => {
                    lines.push(part.iter().collect());
                    last = part.len();
                }
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_messages_wrap() {
        assert_eq!(wrap("a bb ccc dddd", 6), ["a bb", "ccc", "dddd"]);
        assert_eq!(wrap("a bbbbbbbb c", 6), ["a", "bbbbbb", "bb c"]);
    }
}
