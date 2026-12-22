//! The menus (§8): the main menu the game starts in, singleplayer's
//! worlds (play, create, copy, rename, delete), joining a server, and the
//! pause menu over a game. Laid out in screen pixels and drawn as flat
//! rectangles and pixel-font text (see [`crate::ui`]); the mouse points
//! and clicks, the keyboard types into fields (Tab moves between them,
//! Enter does the main thing, Escape goes back).

use glam::Vec2;
use winit::keyboard::{Key, NamedKey};

use crate::inventory::Rect;
use crate::ui::{self, UiRect};
use crate::worlds::{self, WorldInfo, Worlds};

/// What the menu asks the game to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Play(WorldInfo),
    Join {
        address: String,
        hash: String,
    },
    Resume,
    /// Leave the game for the main menu.
    Leave,
    Quit,
    /// Go on to the next HDR setting.
    Hdr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Main,
    Worlds,
    Create {
        name: String,
        seed: String,
    },
    Rename {
        world: WorldInfo,
        name: String,
    },
    Copy {
        world: WorldInfo,
        name: String,
    },
    Delete {
        world: WorldInfo,
    },
    Join {
        address: String,
        hash: String,
    },
    Pause,
    /// Something went wrong: then OK goes to the screen given.
    Message(String, Box<Screen>),
}

/// Draws a button (enabled or not) in a rectangle and notes where it is.
type DrawButton<'a> = dyn FnMut(&mut Vec<UiRect>, &mut Vec<(Rect, Hit)>, Rect, Button, bool) + 'a;

/// What a button or row does when clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Button(Button),
    Row(usize),
    Field(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Singleplayer,
    Multiplayer,
    Quit,
    Play,
    New,
    Copy,
    Rename,
    Delete,
    Back,
    Create,
    Ok,
    Join,
    Resume,
    MainMenu,
    Hdr,
}

impl Button {
    fn label(self) -> &'static str {
        match self {
            Button::Singleplayer => "Singleplayer",
            Button::Multiplayer => "Multiplayer",
            Button::Quit => "Quit to desktop",
            Button::Play => "Play",
            Button::New => "New world",
            Button::Copy => "Copy",
            Button::Rename => "Rename",
            Button::Delete => "Delete",
            Button::Back => "Back",
            Button::Create => "Create",
            Button::Ok => "OK",
            Button::Join => "Join",
            Button::Resume => "Back to game",
            Button::MainMenu => "Main menu",
            // (`Menu::hdr` says how it's set.)
            Button::Hdr => "HDR",
        }
    }
}

/// Rows of worlds shown at once.
const ROWS: usize = 8;

pub struct Menu {
    /// The screen showing, or none while playing.
    screen: Option<Screen>,
    worlds: Worlds,
    /// The world picked in the list, by folder.
    selected: Option<String>,
    /// The first world row shown.
    scroll: usize,
    /// The text field typed into.
    field: usize,
    /// Whether that field still holds what it was filled with, selected:
    /// typing replaces it.
    fresh: bool,
    /// Where the mouse is, in pixels.
    pub cursor: Option<Vec2>,
    /// What the HDR button says, where there's HDR to be had.
    pub hdr: Option<&'static str>,
    /// What can be clicked, as last laid out.
    hits: Vec<(Rect, Hit)>,
}

impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}

impl Menu {
    /// The main menu.
    pub fn new() -> Self {
        Self {
            screen: Some(Screen::Main),
            worlds: Worlds::default(),
            selected: None,
            scroll: 0,
            field: 0,
            fresh: true,
            cursor: None,
            hdr: None,
            hits: Vec::new(),
        }
    }

    /// No menu: playing.
    pub fn closed() -> Self {
        Self {
            screen: None,
            ..Self::new()
        }
    }

    pub fn is_open(&self) -> bool {
        self.screen.is_some()
    }

    #[cfg(test)]
    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    pub fn show(&mut self, screen: Screen) {
        if screen == Screen::Worlds {
            self.worlds.refresh();
        }
        self.field = 0;
        self.fresh = true;
        self.screen = Some(screen);
    }

    pub fn close(&mut self) {
        self.screen = None;
    }

    fn selected(&self) -> Option<WorldInfo> {
        let id = self.selected.as_ref()?;
        self.worlds.list().iter().find(|w| &w.id == id).cloned()
    }

    /// The text fields of the screen showing: label and contents.
    fn fields(&mut self) -> Vec<(&'static str, &mut String)> {
        match &mut self.screen {
            Some(Screen::Create { name, seed }) => {
                vec![("World name", name), ("Seed (blank for random)", seed)]
            }
            Some(Screen::Rename { name, .. }) | Some(Screen::Copy { name, .. }) => {
                vec![("New name", name)]
            }
            Some(Screen::Join { address, hash }) => vec![
                ("Server address (host:port)", address),
                ("Certificate hash (if self-signed)", hash),
            ],
            _ => Vec::new(),
        }
    }

    /// Lay the screen out for a window `size` pixels big: its rectangles,
    /// with what can be clicked remembered.
    pub fn draw(&mut self, size: Vec2, in_game: bool) -> Vec<UiRect> {
        let mut out = Vec::new();
        self.hits.clear();
        let Some(screen) = self.screen.clone() else {
            return out;
        };
        let px = (size.y / 240.0).floor().clamp(2.0, 4.0);
        let line = ui::CELL.y * px;
        // A dim veil over the game, or the sky alone.
        out.push(UiRect::srgb(
            Vec2::ZERO,
            size,
            [0.02, 0.03, 0.06],
            if in_game { 0.55 } else { 0.25 },
        ));
        let width = (ui::CELL.x * px * 36.0).min(size.x - 2.0 * px);
        let left = (size.x - width) / 2.0;
        let mut y = (size.y * 0.16).max(px * 4.0);
        let title = |out: &mut Vec<UiRect>, y: &mut f32, text: &str, scale: f32| {
            let w = ui::text_width(text, px * scale);
            ui::text(
                out,
                Vec2::new((size.x - w) / 2.0, *y),
                text,
                px * scale,
                [1.0, 0.95, 0.75],
            );
            *y += line * scale + line;
        };
        let hover = self.cursor;
        let hdr = self.hdr;
        let mut button = |out: &mut Vec<UiRect>,
                          hits: &mut Vec<(Rect, Hit)>,
                          rect: Rect,
                          b: Button,
                          enabled: bool| {
            let over = enabled && hover.is_some_and(|c| rect.contains(c));
            let (fill, edge) = match (enabled, over) {
                (false, _) => ([0.18, 0.18, 0.2], [0.3, 0.3, 0.32]),
                (true, false) => ([0.25, 0.3, 0.45], [0.55, 0.6, 0.8]),
                (true, true) => ([0.35, 0.45, 0.7], [0.9, 0.92, 1.0]),
            };
            out.push(UiRect::srgb(rect.min, rect.size, fill, 0.92));
            ui::outline(out, rect.min, rect.size, px / 2.0, edge, 1.0);
            let label = hdr.filter(|_| b == Button::Hdr).unwrap_or(b.label());
            let w = ui::text_width(label, px);
            let colour = if enabled { [1.0; 3] } else { [0.55; 3] };
            ui::text(
                out,
                rect.min + Vec2::new((rect.size.x - w) / 2.0, (rect.size.y - line) / 2.0),
                label,
                px,
                colour,
            );
            if enabled {
                hits.push((rect, Hit::Button(b)));
            }
        };
        let row_h = line * 2.0;
        let gap = px * 3.0;
        // A column of buttons, one under another.
        let column = |out: &mut Vec<UiRect>,
                      hits: &mut Vec<(Rect, Hit)>,
                      y: &mut f32,
                      buttons: &[(Button, bool)],
                      button: &mut DrawButton| {
            for &(b, enabled) in buttons {
                let rect = Rect {
                    min: Vec2::new(left, *y),
                    size: Vec2::new(width, row_h),
                };
                button(out, hits, rect, b, enabled);
                *y += row_h + gap;
            }
        };
        // A row of buttons side by side.
        let row = |out: &mut Vec<UiRect>,
                   hits: &mut Vec<(Rect, Hit)>,
                   y: &mut f32,
                   buttons: &[(Button, bool)],
                   button: &mut DrawButton| {
            let n = buttons.len() as f32;
            let w = (width - gap * (n - 1.0)) / n;
            for (k, &(b, enabled)) in buttons.iter().enumerate() {
                let rect = Rect {
                    min: Vec2::new(left + k as f32 * (w + gap), *y),
                    size: Vec2::new(w, row_h),
                };
                button(out, hits, rect, b, enabled);
            }
            *y += row_h + gap;
        };
        let native = cfg!(not(target_arch = "wasm32"));
        let mut hits = Vec::new();
        match &screen {
            Screen::Main => {
                title(&mut out, &mut y, superbrick_common::GAME_NAME, 3.0);
                let mut buttons = vec![(Button::Singleplayer, true), (Button::Multiplayer, true)];
                if hdr.is_some() {
                    buttons.push((Button::Hdr, true));
                }
                if native {
                    buttons.push((Button::Quit, true));
                }
                column(&mut out, &mut hits, &mut y, &buttons, &mut button);
            }
            Screen::Pause => {
                title(&mut out, &mut y, "Paused", 2.0);
                let mut buttons = vec![(Button::Resume, true), (Button::MainMenu, true)];
                if hdr.is_some() {
                    buttons.push((Button::Hdr, true));
                }
                if native {
                    buttons.push((Button::Quit, true));
                }
                column(&mut out, &mut hits, &mut y, &buttons, &mut button);
            }
            Screen::Worlds => {
                title(&mut out, &mut y, "Singleplayer", 2.0);
                let list = self.worlds.list().to_vec();
                self.scroll = self.scroll.min(list.len().saturating_sub(ROWS));
                let rows_top = y;
                out.push(UiRect::srgb(
                    Vec2::new(left, y),
                    Vec2::new(width, ROWS as f32 * row_h),
                    [0.05, 0.06, 0.1],
                    0.8,
                ));
                if list.is_empty() {
                    let text = if self.worlds.busy() {
                        "..."
                    } else {
                        "No worlds yet: make a new one"
                    };
                    ui::text(
                        &mut out,
                        Vec2::new(left + px * 3.0, y + px * 3.0),
                        text,
                        px,
                        [0.7; 3],
                    );
                }
                for (k, w) in list.iter().enumerate().skip(self.scroll).take(ROWS) {
                    let rect = Rect {
                        min: Vec2::new(left, rows_top + (k - self.scroll) as f32 * row_h),
                        size: Vec2::new(width, row_h),
                    };
                    let picked = self.selected.as_ref() == Some(&w.id);
                    let over = hover.is_some_and(|c| rect.contains(c));
                    if picked || over {
                        let fill = if picked {
                            [0.3, 0.4, 0.65]
                        } else {
                            [0.18, 0.2, 0.3]
                        };
                        out.push(UiRect::srgb(rect.min, rect.size, fill, 0.9));
                    }
                    let at = rect.min + Vec2::new(px * 3.0, (row_h - line) / 2.0);
                    ui::text(&mut out, at, &w.name, px, [1.0; 3]);
                    let seed = format!("seed {}", w.seed);
                    let sw = ui::text_width(&seed, px);
                    ui::text(
                        &mut out,
                        Vec2::new(rect.min.x + width - sw - px * 3.0, at.y),
                        &seed,
                        px,
                        [0.6; 3],
                    );
                    hits.push((rect, Hit::Row(k)));
                }
                if list.len() > ROWS {
                    let more = format!(
                        "{}-{} of {} (scroll for more)",
                        self.scroll + 1,
                        (self.scroll + ROWS).min(list.len()),
                        list.len()
                    );
                    let w = ui::text_width(&more, px);
                    ui::text(
                        &mut out,
                        Vec2::new((size.x - w) / 2.0, rows_top + ROWS as f32 * row_h + px),
                        &more,
                        px,
                        [0.6; 3],
                    );
                }
                y = rows_top + ROWS as f32 * row_h + line + gap * 2.0;
                let some = self.selected().is_some();
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(Button::Play, some), (Button::New, true)],
                    &mut button,
                );
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[
                        (Button::Copy, some),
                        (Button::Rename, some),
                        (Button::Delete, some),
                        (Button::Back, true),
                    ],
                    &mut button,
                );
            }
            Screen::Create { .. }
            | Screen::Rename { .. }
            | Screen::Copy { .. }
            | Screen::Join { .. } => {
                let (heading, ok) = match &screen {
                    Screen::Create { .. } => ("New world".to_string(), Button::Create),
                    Screen::Rename { world, .. } => (format!("Rename {}", world.name), Button::Ok),
                    Screen::Copy { world, .. } => (format!("Copy {}", world.name), Button::Ok),
                    _ => ("Multiplayer".to_string(), Button::Join),
                };
                title(&mut out, &mut y, &heading, 2.0);
                let field = self.field;
                let blink = (web_time::Instant::now()
                    .duration_since(*START.get_or_init(web_time::Instant::now))
                    .as_millis()
                    / 500)
                    .is_multiple_of(2);
                let fields: Vec<(&str, String)> = self
                    .fields()
                    .into_iter()
                    .map(|(l, v)| (l, v.clone()))
                    .collect();
                for (k, (label, value)) in fields.iter().enumerate() {
                    ui::text(&mut out, Vec2::new(left, y), label, px, [0.8; 3]);
                    y += line + px;
                    let rect = Rect {
                        min: Vec2::new(left, y),
                        size: Vec2::new(width, row_h),
                    };
                    out.push(UiRect::srgb(rect.min, rect.size, [0.03, 0.04, 0.07], 0.95));
                    let edge = if k == field {
                        [0.9, 0.92, 1.0]
                    } else {
                        [0.35, 0.38, 0.5]
                    };
                    ui::outline(&mut out, rect.min, rect.size, px / 2.0, edge, 1.0);
                    // The end of a long value, so what's typed shows.
                    let room = ((width - px * 6.0) / (ui::CELL.x * px)) as usize;
                    let shown: String = {
                        let chars: Vec<char> = value.chars().collect();
                        let from = chars.len().saturating_sub(room.saturating_sub(1));
                        chars[from..].iter().collect()
                    };
                    let caret = if k == field && blink { "_" } else { "" };
                    if k == field && self.fresh && !shown.is_empty() {
                        // Selected: typing replaces it.
                        out.push(UiRect::srgb(
                            rect.min + Vec2::new(px * 2.0, px * 2.0),
                            Vec2::new(
                                shown.chars().count() as f32 * ui::CELL.x * px + px * 2.0,
                                row_h - px * 4.0,
                            ),
                            [0.2, 0.32, 0.6],
                            1.0,
                        ));
                    }
                    ui::text(
                        &mut out,
                        rect.min + Vec2::new(px * 3.0, (row_h - line) / 2.0),
                        &format!("{shown}{caret}"),
                        px,
                        [1.0; 3],
                    );
                    hits.push((rect, Hit::Field(k)));
                    y += row_h + gap * 2.0;
                }
                y += gap;
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(ok, true), (Button::Back, true)],
                    &mut button,
                );
            }
            Screen::Delete { world } => {
                title(&mut out, &mut y, &format!("Delete {}?", world.name), 2.0);
                let warn = "It's gone for good: this can't be undone.";
                let w = ui::text_width(warn, px);
                ui::text(
                    &mut out,
                    Vec2::new((size.x - w) / 2.0, y),
                    warn,
                    px,
                    [1.0, 0.7, 0.6],
                );
                y += line * 2.0 + gap;
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(Button::Delete, true), (Button::Back, true)],
                    &mut button,
                );
            }
            Screen::Message(text, _) => {
                for l in wrap(text, (width / (ui::CELL.x * px)) as usize) {
                    let w = ui::text_width(&l, px);
                    ui::text(
                        &mut out,
                        Vec2::new((size.x - w) / 2.0, y),
                        &l,
                        px,
                        [1.0, 0.85, 0.7],
                    );
                    y += line + px;
                }
                y += gap * 2.0;
                column(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(Button::Ok, true)],
                    &mut button,
                );
            }
        }
        self.hits = hits;
        out
    }

    /// The mouse wheel turned by `lines` (up positive).
    pub fn scroll(&mut self, lines: f32) {
        if lines > 0.0 {
            self.scroll = self.scroll.saturating_sub(lines.ceil() as usize);
        } else if lines < 0.0 {
            self.scroll += (-lines).ceil() as usize;
        }
    }

    /// A left click where the mouse is.
    pub fn click(&mut self) -> Option<Action> {
        let c = self.cursor?;
        let hit = self.hits.iter().find(|(r, _)| r.contains(c)).map(|h| h.1)?;
        match hit {
            Hit::Row(k) => {
                let w = self.worlds.list().get(k).cloned()?;
                // A second click on the picked world plays it.
                if self.selected.as_ref() == Some(&w.id) {
                    return Some(Action::Play(w));
                }
                self.selected = Some(w.id);
                None
            }
            Hit::Field(k) => {
                self.field = k;
                self.fresh = false;
                None
            }
            Hit::Button(b) => self.press(b),
        }
    }

    fn press(&mut self, b: Button) -> Option<Action> {
        let screen = self.screen.clone()?;
        match b {
            Button::Singleplayer => self.show(Screen::Worlds),
            Button::Multiplayer => {
                let (address, hash) = worlds::last_server().unwrap_or_default();
                self.show(Screen::Join { address, hash });
            }
            Button::Quit => return Some(Action::Quit),
            Button::Resume => return Some(Action::Resume),
            Button::MainMenu => return Some(Action::Leave),
            Button::Hdr => return Some(Action::Hdr),
            Button::Play => return self.selected().map(Action::Play),
            Button::New => self.show(Screen::Create {
                name: "New world".into(),
                seed: String::new(),
            }),
            Button::Copy => {
                let world = self.selected()?;
                let name = worlds::clean_name(&format!("{} copy", world.name));
                self.show(Screen::Copy { world, name });
            }
            Button::Rename => {
                let world = self.selected()?;
                let name = world.name.clone();
                self.show(Screen::Rename { world, name });
            }
            Button::Delete => match screen {
                Screen::Delete { world } => {
                    let r = self.worlds.delete(&world);
                    self.selected = None;
                    self.done(r, "deleting the world");
                }
                _ => {
                    let world = self.selected()?;
                    self.show(Screen::Delete { world });
                }
            },
            Button::Back => return self.back(),
            Button::Create => {
                let Screen::Create { name, seed } = screen else {
                    return None;
                };
                let name = worlds::clean_name(&name);
                let name = if name.is_empty() {
                    "New world".into()
                } else {
                    name
                };
                match self.worlds.create(&name, parse_seed(&seed)) {
                    Ok(w) => {
                        self.selected = Some(w.id.clone());
                        return Some(Action::Play(w));
                    }
                    Err(err) => self.show(Screen::Message(
                        format!("Couldn't make the world: {err}"),
                        Box::new(Screen::Worlds),
                    )),
                }
            }
            Button::Ok => match screen {
                Screen::Rename { world, name } => {
                    let name = worlds::clean_name(&name);
                    let r = if name.is_empty() {
                        Ok(())
                    } else {
                        self.worlds.rename(&world, &name)
                    };
                    self.done(r, "renaming the world");
                }
                Screen::Copy { world, name } => {
                    let name = worlds::clean_name(&name);
                    let r = if name.is_empty() {
                        Ok(())
                    } else {
                        self.worlds.copy(&world, &name)
                    };
                    self.done(r, "copying the world");
                }
                Screen::Message(_, then) => self.show(*then),
                _ => {}
            },
            Button::Join => {
                let Screen::Join { address, hash } = screen else {
                    return None;
                };
                let (address, hash) = (address.trim().to_string(), hash.trim().to_string());
                if address.is_empty() {
                    return None;
                }
                worlds::remember_server(&address, &hash);
                return Some(Action::Join { address, hash });
            }
        }
        None
    }

    /// A change to the saves made: back to the list, or on failure say
    /// what went wrong.
    fn done(&mut self, result: std::io::Result<()>, doing: &str) {
        match result {
            Ok(()) => self.show(Screen::Worlds),
            Err(err) => {
                log::error!("{doing}: {err}");
                self.show(Screen::Message(
                    format!("Failed {doing}: {err}"),
                    Box::new(Screen::Worlds),
                ));
            }
        }
    }

    /// Escape, or Back: up a level, or back to the game from pausing.
    pub fn back(&mut self) -> Option<Action> {
        match self.screen.as_ref()? {
            Screen::Main => {}
            Screen::Pause => return Some(Action::Resume),
            Screen::Message(_, then) => self.show(*then.clone()),
            Screen::Worlds | Screen::Join { .. } => self.show(Screen::Main),
            Screen::Create { .. }
            | Screen::Rename { .. }
            | Screen::Copy { .. }
            | Screen::Delete { .. } => self.show(Screen::Worlds),
        }
        None
    }

    /// A key pressed (with the text it types), while a menu shows.
    pub fn key(&mut self, key: &Key, text: Option<&str>) -> Option<Action> {
        match key {
            Key::Named(NamedKey::Escape) => return self.back(),
            Key::Named(NamedKey::Enter) => {
                let main = match self.screen.as_ref()? {
                    Screen::Create { .. } => Button::Create,
                    Screen::Rename { .. } | Screen::Copy { .. } | Screen::Message(..) => Button::Ok,
                    Screen::Join { .. } => Button::Join,
                    Screen::Delete { .. } => Button::Delete,
                    Screen::Worlds => Button::Play,
                    Screen::Pause => Button::Resume,
                    Screen::Main => Button::Singleplayer,
                };
                return self.press(main);
            }
            Key::Named(NamedKey::Tab) => {
                let n = self.fields().len().max(1);
                self.field = (self.field + 1) % n;
                self.fresh = true;
                return None;
            }
            Key::Named(NamedKey::Backspace) => {
                let (field, fresh) = (self.field, std::mem::take(&mut self.fresh));
                if let Some((_, v)) = self.fields().into_iter().nth(field) {
                    if fresh {
                        v.clear();
                    } else {
                        v.pop();
                    }
                }
                return None;
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)
                if self.screen == Some(Screen::Worlds) =>
            {
                let list = self.worlds.list().to_vec();
                if list.is_empty() {
                    return None;
                }
                let at = self
                    .selected
                    .as_ref()
                    .and_then(|id| list.iter().position(|w| &w.id == id));
                let next = match (key, at) {
                    (_, None) => 0,
                    (Key::Named(NamedKey::ArrowUp), Some(k)) => k.saturating_sub(1),
                    (_, Some(k)) => (k + 1).min(list.len() - 1),
                };
                self.selected = Some(list[next].id.clone());
                if next < self.scroll {
                    self.scroll = next;
                } else if next >= self.scroll + ROWS {
                    self.scroll = next + 1 - ROWS;
                }
                return None;
            }
            _ => {}
        }
        let typed: String = text
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        if !typed.is_empty() {
            let (field, fresh) = (self.field, std::mem::take(&mut self.fresh));
            if let Some((_, v)) = self.fields().into_iter().nth(field)
                && v.chars().count() < 200
            {
                if fresh {
                    v.clear();
                }
                v.push_str(&typed);
            }
        }
        None
    }
}

/// When the menu first drew, for the caret's blink.
static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();

/// A seed typed in: a whole number as it is, other text hashed, nothing a
/// random one.
pub fn parse_seed(text: &str) -> u64 {
    let t = text.trim();
    if t.is_empty() {
        let now = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        // Mixed, and small enough to read and type again.
        return (now.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 33) % 1_000_000_000;
    }
    if let Ok(n) = t.parse::<u64>() {
        return n;
    }
    // FNV-1a: the same text always makes the same world.
    t.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    }) % 1_000_000_000
}

/// `text` in lines of at most `width` characters, broken between words.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if l.len() + 1 + word.len() <= width => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_from_numbers_words_or_nothing() {
        assert_eq!(parse_seed(" 42 "), 42);
        assert_eq!(parse_seed("castle"), parse_seed("castle"));
        assert_ne!(parse_seed("castle"), parse_seed("castles"));
        assert!(parse_seed("") < 1_000_000_000);
    }

    #[test]
    fn menus_go_where_their_buttons_say() {
        let mut m = Menu::new();
        let size = Vec2::new(1280.0, 800.0);
        let click_on = |m: &mut Menu, label: &str| {
            m.draw(size, false);
            let (rect, _) = *m
                .hits
                .iter()
                .find(|(_, h)| matches!(h, Hit::Button(b) if b.label() == label))
                .unwrap_or_else(|| panic!("no {label} button"));
            m.cursor = Some(rect.centre());
            m.click()
        };
        // HDR's button is there only where there's HDR.
        m.draw(size, false);
        let hdr = |m: &Menu| m.hits.iter().any(|h| h.1 == Hit::Button(Button::Hdr));
        assert!(!hdr(&m));
        m.hdr = Some("HDR: off");
        assert_eq!(click_on(&mut m, "HDR"), Some(Action::Hdr));
        assert!(hdr(&m));
        assert_eq!(click_on(&mut m, "Multiplayer"), None);
        assert!(matches!(m.screen(), Some(Screen::Join { .. })));
        // Typing goes in the address, replacing the last one; Tab moves
        // to the hash.
        m.key(&Key::Character("x".into()), Some("example.org"));
        m.key(&Key::Named(NamedKey::Tab), None);
        m.key(&Key::Character("a".into()), Some("ab"));
        m.key(&Key::Named(NamedKey::Backspace), None);
        assert_eq!(
            m.screen(),
            Some(&Screen::Join {
                address: "example.org".into(),
                hash: "a".into()
            })
        );
        m.key(&Key::Named(NamedKey::Escape), None);
        assert_eq!(m.screen(), Some(&Screen::Main));

        // A new world's name starts as "New world", selected.
        m.show(Screen::Create {
            name: "New world".into(),
            seed: String::new(),
        });
        m.key(&Key::Character("C".into()), Some("Castle"));
        assert!(matches!(m.screen(), Some(Screen::Create { name, .. }) if name == "Castle"));
        m.show(Screen::Create {
            name: "New world".into(),
            seed: String::new(),
        });
        m.draw(size, false);
        let (field, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Field(0)).unwrap();
        m.cursor = Some(field.centre());
        m.click();
        m.key(&Key::Named(NamedKey::Backspace), None);
        assert!(matches!(m.screen(), Some(Screen::Create { name, .. }) if name == "New worl"));

        let mut p = Menu::closed();
        assert!(!p.is_open());
        p.show(Screen::Pause);
        assert_eq!(click_on(&mut p, "Main menu"), Some(Action::Leave));
        assert_eq!(click_on(&mut p, "Back to game"), Some(Action::Resume));
        assert_eq!(
            p.key(&Key::Named(NamedKey::Escape), None),
            Some(Action::Resume)
        );
    }

    #[test]
    fn long_messages_wrap() {
        assert_eq!(wrap("a bb ccc dddd", 6), ["a bb", "ccc", "dddd"]);
    }
}
