//! The menus (§8): the main menu the game starts in, singleplayer's
//! worlds (play, create, copy, rename, delete), the servers there are to
//! join (§7.7), our name and account, and the pause menu over a game. Laid out in screen pixels and drawn as flat
//! rectangles and pixel-font text (see [`crate::ui`]); the mouse points
//! and clicks, the keyboard types into fields (Tab moves between them,
//! Enter does the main thing, Escape goes back).

use glam::Vec2;
use superbrick_common::auth::{self, CertHash, Key as ServerKey};
use superbrick_common::master::Listed;
use winit::keyboard::{Key, NamedKey};

use crate::net::online::{self, Health, Online, SignIn};
use crate::net::profile;
use crate::net::servers::{self, Saved};
use crate::ui::inventory::Rect;
use crate::ui::options::{ITEMS, Options};
use crate::ui::{self, UiRect};
use crate::worlds::{self, WorldInfo, Worlds};

/// What the menu asks the game to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Play(WorldInfo),
    Join {
        address: String,
        /// The key the server must have, if we know.
        key: Option<ServerKey>,
        /// Its TLS certificate, which the browser needs to know.
        cert: Option<CertHash>,
    },
    Resume,
    /// Leave the game for the main menu.
    Leave,
    Quit,
    /// Go on to the next HDR setting.
    Hdr,
    /// Let others on the local network into this world.
    OpenLan,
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
    /// The servers we know and those nearby, or the public ones.
    Servers {
        public: bool,
    },
    /// Add a server by its address. `hash` is its key, or in the browser
    /// its certificate's hash.
    Join {
        address: String,
        hash: String,
    },
    /// Our name, and the account we're signed in to.
    Account {
        name: String,
        master: String,
    },
    /// Signing in: waiting for a yes on the master server's website.
    SignIn,
    /// What players set to their liking; then back to where it was opened.
    Settings(Box<Screen>),
    Pause,
    /// Something went wrong: then OK goes to the screen given.
    Message(String, Box<Screen>),
}

impl Screen {
    pub fn account() -> Self {
        profile::with(|p| Screen::Account {
            name: p.own_name().into(),
            master: p.master().unwrap_or_default().into(),
        })
    }
}

/// A server in the list.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    name: String,
    address: String,
    key: Option<ServerKey>,
    cert: Option<CertHash>,
    /// Which of the saved ones it is, if any.
    saved: Option<usize>,
    /// On the local network.
    near: bool,
    /// How it is, if asked.
    health: Option<Health>,
    /// What the public list says, for one from there.
    listed: Option<Listed>,
}

impl Row {
    /// What tells it from the others: its key, wherever it is, or else its
    /// address.
    fn id(&self) -> (String, Option<ServerKey>) {
        match self.key {
            Some(key) => (String::new(), Some(key)),
            None => (self.address.clone(), None),
        }
    }

    /// What's at the right of its row.
    fn state(&self) -> String {
        let full = |n: u16, max: u16| format!("{n}/{max}");
        match (&self.listed, &self.health) {
            (Some(l), _) if l.protocol != auth::PROTOCOL => "other version".into(),
            (Some(l), _) => full(l.players, l.max_players),
            (
                None,
                Some(Health::Up {
                    players,
                    max_players,
                    millis,
                    ..
                }),
            ) => format!("{} {millis}ms", full(*players, *max_players)),
            (None, Some(Health::Down(_))) => "offline".into(),
            (None, Some(Health::Asking)) => "...".into(),
            (None, None) => String::new(),
        }
    }

    /// What's said about it when it's picked.
    fn about(&self) -> String {
        let place = if self.near {
            format!("{} on the local network.", self.address)
        } else {
            format!("{}.", self.address)
        };
        let (description, accounts) = match (&self.listed, &self.health) {
            (Some(l), _) => (l.description.as_str(), l.accounts),
            (
                None,
                Some(Health::Up {
                    description,
                    accounts,
                    ..
                }),
            ) => (description.as_str(), *accounts),
            (None, Some(Health::Down(why))) => return format!("{place} Offline: {why}"),
            _ => ("", false),
        };
        let accounts = if accounts { " Needs an account." } else { "" };
        format!("{place}{accounts} {description}")
    }
}

/// Draws a button (enabled or not) in a rectangle and notes where it is.
type DrawButton<'a> = dyn FnMut(&mut Vec<UiRect>, &mut Vec<(Rect, Hit)>, Rect, Button, bool) + 'a;

/// What a button or row does when clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Button(Button),
    Row(usize),
    /// A setting, by where it is in `ITEMS`.
    Setting(usize),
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
    Add,
    Save,
    Remove,
    Public,
    Mine,
    Account,
    SignIn,
    SignOut,
    OpenPage,
    Settings,
    Defaults,
    OpenLan,
    Download,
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
            Button::Add => "Add server",
            Button::Save => "Save",
            Button::Remove => "Remove",
            Button::Public => "Public servers",
            Button::Mine => "My servers",
            Button::Account => "Account",
            Button::SignIn => "Sign in",
            Button::SignOut => "Sign out",
            Button::OpenPage => "Open the page",
            Button::Settings => "Settings",
            Button::Defaults => "Defaults",
            // (`Menu::lan` says if it is.)
            Button::OpenLan => "Open to LAN",
            Button::Download => "Get the app",
            // (`Menu::hdr` says how it's set.)
            Button::Hdr => "HDR",
        }
    }
}

/// Rows of worlds shown at once, and of servers, which have more said
/// under them.
const ROWS: usize = 8;
const SERVER_ROWS: usize = 6;
/// Lines about the server picked.
const ABOUT: usize = 4;

const VERSION: &str = concat!("SuperBrick ", env!("CARGO_PKG_VERSION"));

/// What the second field of adding a server is: natively a server vouches
/// for its certificate with its key, but the browser has to know that
/// beforehand.
const HASH_LABEL: &str = if cfg!(target_arch = "wasm32") {
    "Certificate hash"
} else {
    "Server key (if you were given it)"
};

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
    /// Whether this world could be opened to the local network, and what
    /// port it's at if it is.
    pub lan: Option<Option<u16>>,
    /// What's set, for the game to go by.
    pub options: Options,
    /// The slider being dragged.
    sliding: Option<usize>,
    online: Online,
    /// The servers saved, as of when the list was shown.
    saved: Vec<Saved>,
    /// The servers listed, as last drawn, and the one picked.
    rows: Vec<Row>,
    picked: Option<(String, Option<ServerKey>)>,
    /// Whether the page to sign in at was opened.
    opened: bool,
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
            lan: None,
            options: Options::load(),
            sliding: None,
            online: Online::default(),
            saved: Vec::new(),
            rows: Vec::new(),
            picked: None,
            opened: false,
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
            self.scroll = 0;
        }
        if matches!(screen, Screen::Servers { .. }) {
            self.saved = servers::list();
            self.scroll = 0;
        }
        self.field = 0;
        self.fresh = true;
        self.screen = Some(screen);
    }

    pub fn close(&mut self) {
        self.screen = None;
        self.online.stop_looking();
        self.online.stop_signing_in();
    }

    /// See to what goes on behind the menu; called each frame it shows.
    pub fn update(&mut self) {
        self.online.refresh_account();
        match self.screen {
            Some(Screen::Servers { public }) => {
                self.online.look_near();
                self.online.refresh_public();
                self.rows = if public {
                    self.public_rows()
                } else {
                    self.own_rows()
                };
            }
            Some(Screen::SignIn) => match self.online.signing_in() {
                SignIn::Waiting(link) if !self.opened => {
                    self.opened = true;
                    // (Browsers only let a click open a page.)
                    if cfg!(not(target_arch = "wasm32")) {
                        online::open_url(&link.url);
                    }
                }
                SignIn::Done => {
                    self.online.stop_signing_in();
                    self.show(Screen::account());
                }
                SignIn::Failed(why) => {
                    self.online.stop_signing_in();
                    self.show(Screen::Message(
                        format!("Couldn't sign in: {why}"),
                        Box::new(Screen::account()),
                    ));
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn public_rows(&self) -> Vec<Row> {
        let Some(Ok(list)) = self.online.public() else {
            return Vec::new();
        };
        list.into_iter()
            .map(|l| Row {
                name: l.name.clone(),
                address: l.address.clone(),
                key: Some(l.key),
                cert: Some(l.cert),
                saved: self.saved.iter().position(|s| s.key() == Some(l.key)),
                near: false,
                health: None,
                listed: Some(l),
            })
            .collect()
    }

    /// The servers saved, wherever they are now, then those nearby that
    /// aren't.
    fn own_rows(&mut self) -> Vec<Row> {
        let near = self.online.near();
        let public = match self.online.public() {
            Some(Ok(list)) => list,
            _ => Vec::new(),
        };
        let mut rows = Vec::new();
        for (i, s) in self.saved.iter().enumerate() {
            let now = s
                .key()
                .and_then(|k| online::whereabouts(&k, &near, &public));
            let (address, cert) = now.unwrap_or_else(|| (s.address.clone(), s.cert()));
            rows.push(Row {
                name: s.name.clone(),
                near: near.iter().any(|n| Some(n.key) == s.key()),
                health: self.online.health(&address, s.key()),
                address,
                key: s.key(),
                cert,
                saved: Some(i),
                listed: None,
            });
        }
        for n in near {
            if !self.saved.iter().any(|s| s.key() == Some(n.key)) {
                rows.push(Row {
                    name: n.name,
                    health: self.online.health(&n.address, Some(n.key)),
                    address: n.address,
                    key: Some(n.key),
                    cert: None,
                    saved: None,
                    near: true,
                    listed: None,
                });
            }
        }
        rows
    }

    fn picked(&self) -> Option<&Row> {
        let id = self.picked.as_ref()?;
        self.rows.iter().find(|r| &r.id() == id)
    }

    /// Rows a list shows at once, and how many there are in all.
    fn listing(&self) -> (usize, usize) {
        match self.screen {
            Some(Screen::Servers { .. }) => (SERVER_ROWS, self.rows.len()),
            _ => (ROWS, self.worlds.list().len()),
        }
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
            Some(Screen::Join { address, hash }) => {
                vec![("Server address (host:port)", address), (HASH_LABEL, hash)]
            }
            Some(Screen::Account { name, master }) => {
                vec![("Name", name), ("Master server (for accounts)", master)]
            }
            _ => Vec::new(),
        }
    }

    /// The account's name, if that's what the first field shows, which then
    /// can't be typed into.
    fn locked_name(&self) -> Option<String> {
        matches!(self.screen, Some(Screen::Account { .. }))
            .then(|| profile::with(|p| p.account().map(|a| a.user.name.clone())))
            .flatten()
    }

    /// The field typed into.
    fn focus(&self) -> usize {
        match self.field {
            0 if self.locked_name().is_some() => 1,
            field => field,
        }
    }

    /// Lay the screen out for a window `size` pixels big: its rectangles,
    /// with what can be clicked remembered.
    pub fn draw(&mut self, size: Vec2, in_game: bool) -> Vec<UiRect> {
        let mut out = self.fit(size, in_game);
        // The version, in a corner of them all.
        let px = (size.y / 360.0).round().clamp(1.0, 4.0);
        let at = Vec2::new(4.0, 0.0) * px + Vec2::Y * (size.y - (ui::CELL.y + 3.0) * px);
        ui::text(&mut out, at.floor(), VERSION, px, [0.8, 0.83, 0.9]);
        out
    }

    fn fit(&mut self, size: Vec2, in_game: bool) -> Vec<UiRect> {
        // As big as goes on the window: first with less room over it, then
        // smaller.
        let most = (size.y / 240.0).floor().clamp(2.0, 4.0);
        for (px, top) in [
            (most, None),
            (most, Some(0.025)),
            (most - 1.0, None),
            (most - 1.0, Some(0.025)),
        ] {
            let (out, bottom) = self.lay_out(size, in_game, px.max(1.0), top);
            if bottom <= size.y {
                return out;
            }
        }
        self.lay_out(size, in_game, 1.0, Some(0.01)).0
    }

    /// The same with font pixels of `px`, starting at `top` of the window's
    /// height or where the screen usually does; and how far down it goes.
    fn lay_out(
        &mut self,
        size: Vec2,
        in_game: bool,
        px: f32,
        top: Option<f32>,
    ) -> (Vec<UiRect>, f32) {
        let mut out = Vec::new();
        self.hits.clear();
        let Some(screen) = self.screen.clone() else {
            return (out, 0.0);
        };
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
        let start = |usual: f32| (size.y * top.unwrap_or(usual)).max(px * 2.0);
        let mut y = start(0.16);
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
        let lan = self.lan;
        let open_at = lan
            .flatten()
            .map(|port| format!("Open to LAN, port {port}"));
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
            let label = match &open_at {
                Some(at) if b == Button::OpenLan => at,
                _ => label,
            };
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
        let table = Table {
            left,
            width,
            px,
            hover,
        };
        match &screen {
            Screen::Main => {
                title(&mut out, &mut y, superbrick_common::GAME_NAME, 3.0);
                let mut buttons = vec![
                    (Button::Singleplayer, true),
                    (Button::Multiplayer, true),
                    (Button::Settings, true),
                ];
                if native {
                    buttons.push((Button::Quit, true));
                } else if crate::RELEASE.is_some() {
                    buttons.push((Button::Download, true));
                }
                column(&mut out, &mut hits, &mut y, &buttons, &mut button);
            }
            Screen::Pause => {
                title(&mut out, &mut y, "Paused", 2.0);
                let mut buttons = vec![
                    (Button::Resume, true),
                    (Button::Settings, true),
                    (Button::MainMenu, true),
                ];
                if let Some(open) = lan {
                    buttons.insert(1, (Button::OpenLan, open.is_none()));
                }
                if native {
                    buttons.push((Button::Quit, true));
                }
                column(&mut out, &mut hits, &mut y, &buttons, &mut button);
            }
            Screen::Settings(_) => {
                y = start(0.06);
                title(&mut out, &mut y, "Settings", 2.0);
                for (k, &item) in ITEMS.iter().enumerate() {
                    let rect = Rect {
                        min: Vec2::new(left, y),
                        size: Vec2::new(width, row_h),
                    };
                    let picked = self.field == k || hover.is_some_and(|c| rect.contains(c));
                    let fill = if picked {
                        [0.16, 0.19, 0.3]
                    } else {
                        [0.05, 0.06, 0.1]
                    };
                    out.push(UiRect::srgb(rect.min, rect.size, fill, 0.85));
                    if let Some(along) = self.options.along(item) {
                        // The row is its own slider, filled as far as it's
                        // set.
                        let far = Vec2::new(width * along, row_h);
                        out.push(UiRect::srgb(rect.min, far, [0.3, 0.42, 0.72], 0.75));
                    }
                    let at = rect.min + Vec2::new(px * 5.0, (row_h - line) / 2.0);
                    ui::text(&mut out, at, item.label(), px, [1.0; 3]);
                    let value = self.options.shown(item);
                    let w = ui::text_width(&value, px);
                    let at = Vec2::new(left + width - w - px * 5.0, at.y);
                    ui::text(&mut out, at, &value, px, [1.0, 0.95, 0.75]);
                    hits.push((rect, Hit::Setting(k)));
                    y += row_h + px;
                }
                y += gap;
                let mut buttons = vec![(Button::Back, true), (Button::Defaults, true)];
                if hdr.is_some() {
                    buttons.push((Button::Hdr, true));
                }
                row(&mut out, &mut hits, &mut y, &buttons, &mut button);
            }
            Screen::Worlds => {
                title(&mut out, &mut y, "Singleplayer", 2.0);
                let list = self.worlds.list().to_vec();
                self.scroll = self.scroll.min(list.len().saturating_sub(ROWS));
                let empty = if self.worlds.busy() {
                    "..."
                } else {
                    "No worlds yet: make a new one"
                };
                let rows: Vec<_> = list
                    .iter()
                    .map(|w| {
                        let picked = self.selected.as_ref() == Some(&w.id);
                        let when = match w.played {
                            _ if picked => format!("seed {}", w.seed),
                            Some(at) => worlds::ago(at, superbrick_common::master::now()),
                            None => format!("seed {}", w.seed),
                        };
                        (w.name.clone(), when, picked)
                    })
                    .collect();
                table.draw(&mut out, &mut hits, &mut y, ROWS, self.scroll, &rows, empty);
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
            Screen::Servers { public } => {
                y = start(0.04);
                let heading = if *public {
                    "Public servers"
                } else {
                    "Multiplayer"
                };
                title(&mut out, &mut y, heading, 2.0);
                let count = self.rows.len();
                self.scroll = self.scroll.min(count.saturating_sub(SERVER_ROWS));
                let has_master = profile::with(|p| p.master().is_some());
                let empty = match (public, self.online.public()) {
                    (false, _) => "None yet: add one to get started",
                    (true, _) if !has_master => "No master server: see Account",
                    (true, None) => "...",
                    (true, Some(Err(_))) => "Can't reach the master server",
                    (true, Some(Ok(_))) => "Nobody has a public server up",
                };
                let rows: Vec<_> = self
                    .rows
                    .iter()
                    .map(|r| {
                        let picked = self.picked.as_ref() == Some(&r.id());
                        let near = if r.near { "LAN " } else { "" };
                        (r.name.clone(), format!("{near}{}", r.state()), picked)
                    })
                    .collect();
                table.draw(
                    &mut out,
                    &mut hits,
                    &mut y,
                    SERVER_ROWS,
                    self.scroll,
                    &rows,
                    empty,
                );
                let picked = self.picked().cloned();
                let about = picked.as_ref().map(Row::about).unwrap_or_default();
                let lines = wrap(&about, (width / (ui::CELL.x * px)) as usize);
                for (k, l) in lines.iter().take(ABOUT).enumerate() {
                    let at = Vec2::new(left, y + k as f32 * line);
                    ui::text(&mut out, at, l, px, [0.8; 3]);
                }
                y += ABOUT as f32 * line + gap;
                let saved = picked.as_ref().is_some_and(|r| r.saved.is_some());
                let other = if *public {
                    Button::Mine
                } else {
                    Button::Public
                };
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(Button::Join, picked.is_some()), (other, true)],
                    &mut button,
                );
                let keep = if picked.is_none() || saved {
                    (Button::Remove, saved)
                } else {
                    (Button::Save, true)
                };
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(Button::Add, true), keep],
                    &mut button,
                );
                row(
                    &mut out,
                    &mut hits,
                    &mut y,
                    &[(Button::Account, true), (Button::Back, true)],
                    &mut button,
                );
            }
            Screen::SignIn => {
                title(&mut out, &mut y, "Sign in", 2.0);
                let say = |out: &mut Vec<UiRect>, y: &mut f32, text: &str| {
                    for l in wrap(text, (width / (ui::CELL.x * px)) as usize) {
                        ui::text(out, Vec2::new(left, *y), &l, px, [0.85; 3]);
                        *y += line + px;
                    }
                    *y += gap;
                };
                let mut buttons = Vec::new();
                match self.online.signing_in() {
                    SignIn::Waiting(link) => {
                        say(
                            &mut out,
                            &mut y,
                            "Sign in on the page in your browser, check that it shows this \
                             code, and say yes:",
                        );
                        title(&mut out, &mut y, &link.code, 3.0);
                        say(&mut out, &mut y, &format!("The page is {}", link.url));
                        buttons.push((Button::OpenPage, true));
                    }
                    SignIn::OnSite => {
                        say(
                            &mut out,
                            &mut y,
                            "Sign in on the account page that opened: the game follows by itself.",
                        );
                        buttons.push((Button::OpenPage, true));
                    }
                    _ => say(&mut out, &mut y, "Asking the master server..."),
                }
                buttons.push((Button::Back, true));
                row(&mut out, &mut hits, &mut y, &buttons, &mut button);
            }
            Screen::Create { .. }
            | Screen::Rename { .. }
            | Screen::Copy { .. }
            | Screen::Account { .. }
            | Screen::Join { .. } => {
                let (heading, ok) = match &screen {
                    Screen::Create { .. } => ("New world".to_string(), Button::Create),
                    Screen::Rename { world, .. } => (format!("Rename {}", world.name), Button::Ok),
                    Screen::Copy { world, .. } => (format!("Copy {}", world.name), Button::Ok),
                    Screen::Account { .. } => ("Account".to_string(), Button::Save),
                    _ => ("Add a server".to_string(), Button::Join),
                };
                title(&mut out, &mut y, &heading, 2.0);
                let (field, locked) = (self.focus(), self.locked_name());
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
                    let locked = locked.as_ref().filter(|_| k == 0);
                    let value = locked.unwrap_or(value);
                    let label = locked.map_or(*label, |_| "Name (your account's)");
                    ui::text(&mut out, Vec2::new(left, y), label, px, [0.8; 3]);
                    y += line + px;
                    let rect = Rect {
                        min: Vec2::new(left, y),
                        size: Vec2::new(width, row_h),
                    };
                    let back = if locked.is_some() {
                        [0.16, 0.17, 0.2]
                    } else {
                        [0.03, 0.04, 0.07]
                    };
                    out.push(UiRect::srgb(rect.min, rect.size, back, 0.95));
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
                        if locked.is_some() {
                            [0.55; 3]
                        } else {
                            [1.0; 3]
                        },
                    );
                    if locked.is_none() {
                        hits.push((rect, Hit::Field(k)));
                    }
                    y += row_h + gap * 2.0;
                }
                y += gap;
                let mut buttons = vec![(ok, true)];
                match &screen {
                    Screen::Join { .. } => buttons.push((Button::Save, true)),
                    Screen::Account { .. } => {
                        let (who, signed_in) = profile::with(|p| match p.account() {
                            Some(a) => (format!("Signed in as {}", a.user.name), true),
                            None => (
                                format!(
                                    "Not signed in. Without an account your id is {}",
                                    auth::uuid(&auth::offline_id(&p.identity.public()))
                                ),
                                false,
                            ),
                        });
                        for l in wrap(&who, (width / (ui::CELL.x * px)) as usize) {
                            ui::text(&mut out, Vec2::new(left, y), &l, px, [1.0, 0.95, 0.75]);
                            y += line + px;
                        }
                        y += gap;
                        buttons.push(if signed_in {
                            (Button::SignOut, true)
                        } else {
                            (Button::SignIn, true)
                        });
                    }
                    _ => {}
                }
                buttons.push((Button::Back, true));
                row(&mut out, &mut hits, &mut y, &buttons, &mut button);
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
        (out, y)
    }

    /// The mouse wheel turned by `lines` (up positive).
    pub fn scroll(&mut self, lines: f32) {
        if lines > 0.0 {
            self.scroll = self.scroll.saturating_sub(lines.ceil() as usize);
        } else if lines < 0.0 {
            self.scroll += (-lines).ceil() as usize;
        }
    }

    /// Whether the mouse is on a slider, which goes by where it's pressed.
    pub fn on_slider(&self) -> bool {
        let on = |c| self.hits.iter().find(|(r, _)| r.contains(c));
        match self.cursor.and_then(on) {
            Some((_, Hit::Setting(k))) => self.options.along(ITEMS[*k]).is_some(),
            _ => false,
        }
    }

    /// The field the mouse is on: what it's called and what's in it.
    pub fn on_field(&mut self) -> Option<(&'static str, String)> {
        let c = self.cursor?;
        let (_, hit) = self.hits.iter().find(|(r, _)| r.contains(c))?;
        let Hit::Field(k) = *hit else { return None };
        let (label, v) = self.fields().into_iter().nth(k)?;
        Some((label, v.clone()))
    }

    /// Have `text` be what's in the field typed into.
    pub fn fill(&mut self, text: &str) {
        let field = self.focus();
        if let Some((_, v)) = self.fields().into_iter().nth(field) {
            v.clear();
        }
        self.fresh = false;
        self.paste(text);
    }

    /// A left click where the mouse is.
    pub fn click(&mut self) -> Option<Action> {
        let c = self.cursor?;
        let hit = self.hits.iter().find(|(r, _)| r.contains(c)).map(|h| h.1)?;
        match hit {
            Hit::Row(k) if matches!(self.screen, Some(Screen::Servers { .. })) => {
                let id = self.rows.get(k)?.id();
                // As for worlds, a second click joins it.
                if self.picked.as_ref() == Some(&id) {
                    return self.press(Button::Join);
                }
                self.picked = Some(id);
                None
            }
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
            Hit::Setting(k) => {
                self.field = k;
                if self.options.along(ITEMS[k]).is_some() {
                    self.sliding = Some(k);
                    self.slide();
                } else {
                    self.options.step(ITEMS[k], true);
                    self.options.save();
                }
                None
            }
            Hit::Button(b) => self.press(b),
        }
    }

    /// The mouse moved: a slider held goes with it.
    pub fn slide(&mut self) {
        let (Some(k), Some(c)) = (self.sliding, self.cursor) else {
            return;
        };
        let row = self.hits.iter().find(|(_, h)| *h == Hit::Setting(k));
        if let Some((r, _)) = row {
            self.options.slide(ITEMS[k], (c.x - r.min.x) / r.size.x);
        }
    }

    pub fn is_sliding(&self) -> bool {
        self.sliding.is_some()
    }

    /// The mouse button's let go.
    pub fn release(&mut self) {
        if self.sliding.take().is_some() {
            self.options.save();
        }
    }

    fn press(&mut self, b: Button) -> Option<Action> {
        let screen = self.screen.clone()?;
        match b {
            Button::Singleplayer => self.show(Screen::Worlds),
            Button::Multiplayer | Button::Mine => self.show(Screen::Servers { public: false }),
            Button::Public => self.show(Screen::Servers { public: true }),
            Button::Add => self.show(Screen::Join {
                address: String::new(),
                hash: String::new(),
            }),
            Button::Account => self.show(Screen::account()),
            // (The master server's front page, beside a release.)
            Button::Download => online::open_url("/"),
            Button::SignIn => {
                // With what's typed in, which says where.
                self.keep_profile()?;
                if profile::with(|p| p.master().is_none()) {
                    self.show(Screen::Message(
                        "Accounts are kept by a master server: type its address first.".into(),
                        Box::new(Screen::account()),
                    ));
                    return None;
                }
                self.opened = false;
                self.online.sign_in();
                self.show(Screen::SignIn);
                if self.online.signing_in() == SignIn::OnSite {
                    online::open_url("/account");
                }
            }
            Button::SignOut => {
                self.online.sign_out();
                self.show(Screen::account());
            }
            Button::OpenPage => match self.online.signing_in() {
                SignIn::Waiting(link) => online::open_url(&link.url),
                SignIn::OnSite => online::open_url("/account"),
                _ => {}
            },
            Button::Remove => {
                let i = self.picked()?.saved?;
                self.saved.remove(i);
                servers::save(&self.saved);
                self.picked = None;
            }
            Button::Save => match screen {
                Screen::Account { .. } => {
                    self.keep_profile()?;
                    self.show(Screen::Servers { public: false });
                }
                Screen::Join { .. } => {
                    let (address, key, cert) = self.typed_server()?;
                    let mut all = servers::list();
                    all.push(Saved::new(&address, &address, key, cert));
                    servers::save(&all);
                    self.show(Screen::Servers { public: false });
                }
                _ => {
                    let r = self.picked()?.clone();
                    self.saved
                        .push(Saved::new(&r.name, &r.address, r.key, r.cert));
                    servers::save(&self.saved);
                }
            },
            Button::Quit => return Some(Action::Quit),
            Button::Resume => return Some(Action::Resume),
            Button::MainMenu => return Some(Action::Leave),
            Button::Hdr => return Some(Action::Hdr),
            Button::OpenLan => return Some(Action::OpenLan),
            Button::Settings => self.show(Screen::Settings(Box::new(screen))),
            Button::Defaults => {
                self.options = Options::default();
                self.options.save();
            }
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
                let (address, key, cert) = match screen {
                    Screen::Join { .. } => self.typed_server()?,
                    _ => {
                        let r = self.picked()?;
                        (r.address.clone(), r.key, r.cert)
                    }
                };
                return Some(Action::Join { address, key, cert });
            }
        }
        None
    }

    /// The server typed in: its address, and key or certificate. None,
    /// saying so, if that can't be.
    fn typed_server(&mut self) -> Option<(String, Option<ServerKey>, Option<CertHash>)> {
        let Some(Screen::Join { address, hash }) = self.screen.clone() else {
            return None;
        };
        let address = address.trim().to_string();
        if address.is_empty() {
            return None;
        }
        // (Certificate hashes are also written with colons.)
        let digits = hash.replace([':', ' '], "");
        let hash = auth::unhex(&digits);
        if hash.is_none() && !digits.is_empty() {
            let back = self.screen.clone()?;
            self.show(Screen::Message(
                "That should be 64 digits and letters from a to f.".into(),
                Box::new(back),
            ));
            return None;
        }
        Some(if cfg!(target_arch = "wasm32") {
            (address, None, hash)
        } else {
            (address, hash, None)
        })
    }

    /// Keep the name and master server typed in. None, saying why, if they
    /// can't be.
    fn keep_profile(&mut self) -> Option<()> {
        let Some(Screen::Account { name, master }) = &self.screen else {
            return None;
        };
        match profile::with(|p| p.set(name, master)) {
            Ok(()) => {
                self.online.forget_public();
                Some(())
            }
            Err(why) => {
                let back = self.screen.clone()?;
                self.show(Screen::Message(
                    format!("That won't do: {why}."),
                    Box::new(back),
                ));
                None
            }
        }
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
            Screen::Message(_, then) | Screen::Settings(then) => self.show(*then.clone()),
            Screen::Worlds => self.show(Screen::Main),
            Screen::Servers { .. } => {
                self.online.stop_looking();
                self.show(Screen::Main);
            }
            Screen::Join { .. } | Screen::Account { .. } => {
                self.show(Screen::Servers { public: false })
            }
            Screen::SignIn => {
                self.online.stop_signing_in();
                self.show(Screen::account());
            }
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
                    Screen::Join { .. } | Screen::Servers { .. } => Button::Join,
                    Screen::Account { .. } => Button::Save,
                    Screen::SignIn => Button::OpenPage,
                    Screen::Delete { .. } => Button::Delete,
                    Screen::Worlds => Button::Play,
                    Screen::Settings(_) => {
                        self.options.step(ITEMS[self.field], true);
                        self.options.save();
                        return None;
                    }
                    Screen::Pause => Button::Resume,
                    Screen::Main => Button::Singleplayer,
                };
                return self.press(main);
            }
            Key::Named(
                k @ (NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Tab),
            ) if matches!(self.screen, Some(Screen::Settings(_))) => {
                let n = ITEMS.len();
                match k {
                    NamedKey::ArrowUp => self.field = (self.field + n - 1) % n,
                    NamedKey::ArrowDown | NamedKey::Tab => self.field = (self.field + 1) % n,
                    _ => {
                        let up = *k == NamedKey::ArrowRight;
                        self.options.step(ITEMS[self.field], up);
                        self.options.save();
                    }
                }
                return None;
            }
            Key::Named(NamedKey::Tab) => {
                let n = self.fields().len().max(1);
                self.field = (self.focus() + 1) % n;
                self.fresh = true;
                return None;
            }
            Key::Named(NamedKey::Backspace) => {
                let (field, fresh) = (self.focus(), std::mem::take(&mut self.fresh));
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
                if matches!(self.screen, Some(Screen::Worlds | Screen::Servers { .. })) =>
            {
                let (shown, count) = self.listing();
                if count == 0 {
                    return None;
                }
                let worlds = self.screen == Some(Screen::Worlds);
                let list = self.worlds.list().to_vec();
                let at = if worlds {
                    let id = self.selected.as_ref();
                    id.and_then(|id| list.iter().position(|w| &w.id == id))
                } else {
                    let id = self.picked.as_ref();
                    id.and_then(|id| self.rows.iter().position(|r| &r.id() == id))
                };
                let next = match (key, at) {
                    (_, None) => 0,
                    (Key::Named(NamedKey::ArrowUp), Some(k)) => k.saturating_sub(1),
                    (_, Some(k)) => (k + 1).min(count - 1),
                };
                if worlds {
                    self.selected = Some(list[next].id.clone());
                } else {
                    self.picked = Some(self.rows[next].id());
                }
                if next < self.scroll {
                    self.scroll = next;
                } else if next >= self.scroll + shown {
                    self.scroll = next + 1 - shown;
                }
                return None;
            }
            _ => {}
        }
        self.paste(text.unwrap_or(""));
        None
    }

    /// Type `text` into the field typed into.
    pub fn paste(&mut self, text: &str) {
        let typed: String = text.chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() {
            let (field, fresh) = (self.focus(), std::mem::take(&mut self.fresh));
            if let Some((_, v)) = self.fields().into_iter().nth(field)
                && v.chars().count() < 200
            {
                if fresh {
                    v.clear();
                }
                v.extend(typed.chars().take(200));
            }
        }
    }
}

/// Where a list of rows is drawn.
struct Table {
    left: f32,
    width: f32,
    px: f32,
    hover: Option<Vec2>,
}

impl Table {
    /// Draw `rows` (what each says at its left and right, and whether it's
    /// picked) from the `scroll`th on, `shown` at once, or `empty` if there
    /// are none; `y` moves on below.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        out: &mut Vec<UiRect>,
        hits: &mut Vec<(Rect, Hit)>,
        y: &mut f32,
        shown: usize,
        scroll: usize,
        rows: &[(String, String, bool)],
        empty: &str,
    ) {
        let &Self {
            left,
            width,
            px,
            hover,
        } = self;
        let line = ui::CELL.y * px;
        let row_h = line * 2.0;
        let top = *y;
        let height = shown as f32 * row_h;
        out.push(UiRect::srgb(
            Vec2::new(left, top),
            Vec2::new(width, height),
            [0.05, 0.06, 0.1],
            0.8,
        ));
        if rows.is_empty() {
            let at = Vec2::new(left + px * 3.0, top + px * 3.0);
            ui::text(out, at, empty, px, [0.7; 3]);
        }
        for (k, (name, right, picked)) in rows.iter().enumerate().skip(scroll).take(shown) {
            let rect = Rect {
                min: Vec2::new(left, top + (k - scroll) as f32 * row_h),
                size: Vec2::new(width, row_h),
            };
            if *picked || hover.is_some_and(|c| rect.contains(c)) {
                let fill = if *picked {
                    [0.3, 0.4, 0.65]
                } else {
                    [0.18, 0.2, 0.3]
                };
                out.push(UiRect::srgb(rect.min, rect.size, fill, 0.9));
            }
            let at = rect.min + Vec2::new(px * 3.0, (row_h - line) / 2.0);
            let room = (width - px * 6.0) / (ui::CELL.x * px);
            let room = (room as usize).saturating_sub(right.chars().count() + 1);
            let name: String = name.chars().take(room).collect();
            ui::text(out, at, &name, px, [1.0; 3]);
            let w = ui::text_width(right, px);
            let at = Vec2::new(left + width - w - px * 3.0, at.y);
            ui::text(out, at, right, px, [0.6; 3]);
            hits.push((rect, Hit::Row(k)));
        }
        if rows.len() > shown {
            let more = format!(
                "{}-{} of {} (scroll for more)",
                scroll + 1,
                (scroll + shown).min(rows.len()),
                rows.len()
            );
            let w = ui::text_width(&more, px);
            let at = Vec2::new(left + (width - w) / 2.0, top + height + px);
            ui::text(out, at, &more, px, [0.6; 3]);
        }
        *y = top + height + line + px * 6.0;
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
    use superbrick_common::master::{Account, User};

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
        assert_eq!(click_on(&mut m, "Settings"), None);
        assert_eq!(click_on(&mut m, "HDR"), Some(Action::Hdr));
        assert!(hdr(&m));
        // A slider goes with the mouse while it's held.
        let (r, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Setting(0)).unwrap();
        m.cursor = Some(r.centre());
        m.click();
        assert_eq!(m.options.volume, 50);
        m.cursor = Some(r.min);
        m.slide();
        m.release();
        assert_eq!(m.options.volume, 0);
        m.cursor = Some(r.centre());
        m.slide();
        assert_eq!((m.options.volume, Options::load().volume), (0, 0));
        m.key(&Key::Named(NamedKey::ArrowRight), None);
        assert_eq!(m.options.volume, 5);
        assert_eq!(click_on(&mut m, "Defaults"), None);
        assert_eq!(m.options, Options::default());
        m.key(&Key::Named(NamedKey::Escape), None);
        assert_eq!(m.screen(), Some(&Screen::Main));
        assert_eq!(click_on(&mut m, "Multiplayer"), None);
        assert_eq!(m.screen(), Some(&Screen::Servers { public: false }));
        assert_eq!(click_on(&mut m, "Public servers"), None);
        assert_eq!(click_on(&mut m, "My servers"), None);
        assert_eq!(click_on(&mut m, "Add server"), None);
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
        // That's no key: it says so, and what was typed is still there.
        assert_eq!(click_on(&mut m, "Join"), None);
        assert!(matches!(m.screen(), Some(Screen::Message(..))));
        assert_eq!(click_on(&mut m, "OK"), None);
        m.key(&Key::Named(NamedKey::Tab), None);
        m.key(&Key::Character("a".into()), Some(&"0a".repeat(32)));
        assert_eq!(
            click_on(&mut m, "Join"),
            Some(Action::Join {
                address: "example.org".into(),
                key: Some([10; 32]),
                cert: None
            })
        );
        // Saved, picked from the list and joined with a second click.
        assert_eq!(click_on(&mut m, "Save"), None);
        assert_eq!(m.screen(), Some(&Screen::Servers { public: false }));
        m.rows = vec![Row {
            name: "Example".into(),
            address: "example.org".into(),
            key: Some([10; 32]),
            cert: None,
            saved: Some(m.saved.len() - 1),
            near: false,
            health: None,
            listed: None,
        }];
        m.draw(size, false);
        let (row, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Row(0)).unwrap();
        m.cursor = Some(row.centre());
        assert_eq!(m.click(), None);
        assert!(matches!(m.click(), Some(Action::Join { key: Some(_), .. })));
        let before = m.saved.len();
        assert_eq!(click_on(&mut m, "Remove"), None);
        assert_eq!(servers::list().len(), before - 1);

        // A name nobody could have isn't kept.
        assert_eq!(click_on(&mut m, "Account"), None);
        m.key(&Key::Character("x".into()), Some("no good"));
        assert_eq!(click_on(&mut m, "Save"), None);
        assert!(matches!(m.screen(), Some(Screen::Message(..))));
        m.key(&Key::Named(NamedKey::Escape), None);
        m.key(&Key::Character("x".into()), Some("Better"));
        assert_eq!(click_on(&mut m, "Save"), None);
        assert_eq!(profile::with(|p| p.name().to_string()), "Better");
        // With an account the name's the account's, and isn't typed.
        let member = Account {
            user: User {
                id: String::new(),
                name: "Member".into(),
            },
            certificate: String::new(),
            expires: u64::MAX,
        };
        let master = "https://m.example";
        profile::with(|p| {
            p.set("Better", master).unwrap();
            p.set_account(master, Some(member));
        });
        assert_eq!(click_on(&mut m, "Account"), None);
        m.draw(size, false);
        assert!(!m.hits.iter().any(|(_, h)| *h == Hit::Field(0)));
        m.key(&Key::Named(NamedKey::Tab), None);
        m.key(&Key::Character("x".into()), Some(master));
        assert_eq!(click_on(&mut m, "Save"), None);
        let names = profile::with(|p| (p.name().to_string(), p.own_name().to_string()));
        assert_eq!(names, ("Member".into(), "Better".into()));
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
        p.lan = Some(None);
        assert_eq!(click_on(&mut p, "Open to LAN"), Some(Action::OpenLan));
        // Once it is, there's nothing to press.
        p.lan = Some(Some(4433));
        p.draw(size, true);
        assert!(!p.hits.iter().any(|h| h.1 == Hit::Button(Button::OpenLan)));
        assert_eq!(click_on(&mut p, "Main menu"), Some(Action::Leave));
        assert_eq!(click_on(&mut p, "Back to game"), Some(Action::Resume));
        assert_eq!(
            p.key(&Key::Named(NamedKey::Escape), None),
            Some(Action::Resume)
        );
    }

    /// Whatever the window's size, every button is on it.
    #[test]
    fn screens_fit_the_window() {
        let mut m = Menu::new();
        m.hdr = Some("HDR: off");
        for screen in [
            Screen::Main,
            Screen::Pause,
            Screen::Worlds,
            Screen::Servers { public: true },
            Screen::Settings(Box::new(Screen::Main)),
            Screen::account(),
        ] {
            m.show(screen.clone());
            for (w, h) in [
                (640.0, 480.0),
                (800.0, 600.0),
                (1280.0, 720.0),
                (1280.0, 800.0),
                (1920.0, 1080.0),
                (3840.0, 1528.0),
                (3840.0, 2160.0),
            ] {
                m.draw(Vec2::new(w, h), false);
                assert!(!m.hits.is_empty());
                for (r, hit) in &m.hits {
                    let end = r.min + r.size;
                    let on = r.min.cmpge(Vec2::ZERO).all() && end.x <= w && end.y <= h;
                    assert!(on, "{hit:?} of {screen:?} at {w}x{h}: {r:?}");
                }
            }
        }
    }

    #[test]
    fn long_messages_wrap() {
        assert_eq!(wrap("a bb ccc dddd", 6), ["a bb", "ccc", "dddd"]);
        assert_eq!(wrap("a bbbbbbbb c", 6), ["a", "bbbbbb", "bb c"]);
    }
}
