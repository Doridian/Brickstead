//! The menus (§8): the main menu the game starts in, singleplayer's
//! worlds (play, create, copy, rename, delete), the servers there are to
//! join (§7.7), our name and account, and the pause menu over a game. The
//! mouse points and clicks, the keyboard types into fields (Tab moves
//! between them, Enter does the main thing, Escape goes back). How they
//! look is in `draw.rs`.

use brickstead_common::auth::{self, CertHash, Key as ServerKey};
use brickstead_common::rules::Mode;
use glam::Vec2;
use winit::keyboard::{Key, NamedKey};

mod draw;
mod keys;
mod report;
pub mod running;
mod servers;

use crate::net::online::{self, Online, SignIn};
use crate::net::profile;
use crate::net::servers::{self as known, Saved};
use crate::ui::inventory::Rect;
use crate::ui::options::{GRAPHICS, ITEMS, Item, Options};
use crate::worlds::{self, WorldInfo, Worlds};
use running::{Press, Running, Sheet};
use servers::Row;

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
    /// Start the new version, or go where it is.
    #[cfg(not(target_arch = "wasm32"))]
    Update,
    /// Go on to the next HDR setting.
    Hdr,
    /// Let others on the local network into this world.
    OpenLan,
    /// Have a report written, of what there is to see behind the menu.
    Plans,
    Report,
    SendReport {
        text: String,
        /// Whether what was seen goes with it.
        shot: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Main,
    Worlds,
    Create {
        name: String,
        seed: String,
        mode: Mode,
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
        hub: String,
    },
    /// Signing in: waiting for a yes on the hub's website.
    SignIn,
    /// What players set to their liking; then back to where it was opened.
    Settings(Box<Screen>),
    /// How much to draw; then back to the settings.
    Graphics(Box<Screen>),
    /// Which key does what (`keys.rs`); then back to the settings.
    Keys(Box<Screen>),
    Pause,
    /// Saying what's wrong (`report.rs`).
    Report {
        text: String,
        shot: bool,
        /// From the pause menu, and back to it.
        paused: bool,
    },
    /// One's own mode, the world's rules, or the players.
    Running(Sheet),
    /// The server went: it's being joined again. And what was wrong with the
    /// last try, if anything's known.
    Rejoin(String),
    /// Something went wrong: then OK goes to the screen given.
    Message(String, Box<Screen>),
}

impl Screen {
    pub fn account() -> Self {
        profile::with(|p| Screen::Account {
            name: p.own_name().into(),
            hub: p.hub().unwrap_or_default().into(),
        })
    }
}

/// What a button or row does when clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Button(Button),
    Row(usize),
    /// A setting, by where it is in `Menu::items`.
    Setting(usize),
    /// An action with a key, by where it is in the list of them.
    Key(usize),
    Field(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Singleplayer,
    Multiplayer,
    Quit,
    /// To the new version.
    #[cfg(not(target_arch = "wasm32"))]
    Update,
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
    Graphics,
    Keys,
    /// The key picked back to what it was at first.
    Reset,
    Defaults,
    OpenLan,
    Fullscreen,
    Download,
    /// What kind of game a new world is.
    Mode,
    Plans,
    Report,
    /// Whether one goes with a report.
    Screenshot,
    Send,
    Cancel,
    /// For running a game (`running.rs`).
    Running(Press),
}

impl Button {
    fn label(self) -> &'static str {
        match self {
            Button::Singleplayer => "Singleplayer",
            Button::Multiplayer => "Multiplayer",
            Button::Quit => "Quit to desktop",
            // (`Menu::label` says to which.)
            #[cfg(not(target_arch = "wasm32"))]
            Button::Update => "Update",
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
            Button::Graphics => "Graphics",
            Button::Keys => "Keys",
            Button::Reset => "Reset",
            Button::Defaults => "Defaults",
            // (`Menu::lan` says if it is.)
            Button::OpenLan => "Open to LAN",
            // (`Menu::label` says its key.)
            Button::Fullscreen => "Fullscreen",
            Button::Download => "Get the app",
            // (`Menu::label` says which.)
            Button::Mode => "Mode",
            Button::Plans => "Plans",
            Button::Report => "Report a problem",
            Button::Screenshot => "Include screenshot",
            Button::Send => "Send",
            Button::Cancel => "Cancel",
            // (`Menu::hdr` says how it's set.)
            Button::Hdr => "HDR",
            Button::Running(p) => p.label(),
        }
    }
}

/// Rows of worlds shown at once, and of servers, which have more said
/// under them.
const ROWS: usize = 8;
const SERVER_ROWS: usize = 6;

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
    /// In a browser that can fill the screen: whether that gives us its
    /// shortcut keys, too.
    pub fill: Option<bool>,
    /// A newer version of the game, if there is one.
    #[cfg(not(target_arch = "wasm32"))]
    pub newer: Option<crate::update::Newer>,
    /// Whether it's played by touch.
    pub touch: bool,
    /// The key being asked for.
    asking: keys::Asking,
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
    /// What the screens for running a game go by.
    pub running: Running,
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
            fill: None,
            #[cfg(not(target_arch = "wasm32"))]
            newer: None,
            touch: false,
            asking: Default::default(),
            sliding: None,
            online: Online::default(),
            saved: Vec::new(),
            rows: Vec::new(),
            picked: None,
            opened: false,
            running: Running::default(),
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

    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    pub fn show(&mut self, screen: Screen) {
        if screen == Screen::Worlds {
            self.worlds.refresh();
            self.scroll = 0;
        }
        if matches!(screen, Screen::Servers { .. }) {
            self.saved = known::list();
            self.scroll = 0;
        }
        self.field = 0;
        self.fresh = true;
        self.asking = Default::default();
        self.screen = Some(screen);
    }

    pub fn close(&mut self) {
        self.screen = None;
        self.asking = Default::default();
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

    /// Whether the server at `address` answers, asking it every so often.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn answers(&mut self, address: &str, key: Option<ServerKey>) -> bool {
        let health = self.online.health(address, key);
        matches!(health, Some(online::Health::Up { .. }))
    }

    /// What's wrong with it, if it was asked and something is.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn trouble(&mut self, address: &str, key: Option<ServerKey>) -> Option<String> {
        match self.online.health(address, key) {
            Some(online::Health::Down(why)) => Some(why),
            _ => None,
        }
    }

    /// How servers were doing says nothing of how they are.
    pub fn forget_health(&mut self) {
        self.online.forget_health();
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
            Some(Screen::Create { name, seed, .. }) => {
                vec![("World name", name), ("Seed (blank for random)", seed)]
            }
            Some(Screen::Rename { name, .. }) | Some(Screen::Copy { name, .. }) => {
                vec![("New name", name)]
            }
            Some(Screen::Join { address, hash }) => {
                vec![("Server address (host:port)", address), (HASH_LABEL, hash)]
            }
            Some(Screen::Account { name, hub }) => {
                vec![("Name", name), ("Hub (for accounts)", hub)]
            }
            Some(Screen::Report { text, .. }) => vec![("What's wrong?", text)],
            Some(Screen::Running(sheet)) => running::fields(sheet, &mut self.running.find),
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

    /// The mouse wheel turned by `lines` (up positive).
    pub fn scroll(&mut self, lines: f32) {
        if lines > 0.0 {
            self.scroll = self.scroll.saturating_sub(lines.ceil() as usize);
        } else if lines < 0.0 {
            self.scroll += (-lines).ceil() as usize;
        }
    }

    /// The settings on this page.
    fn items(&self) -> &'static [Item] {
        match self.screen {
            Some(Screen::Graphics(_)) => GRAPHICS,
            _ => ITEMS,
        }
    }

    /// Whether the mouse is on a slider, which goes by where it's pressed.
    pub fn on_slider(&self) -> bool {
        let on = |c| self.hits.iter().find(|(r, _)| r.contains(c));
        match self.cursor.and_then(on) {
            Some((_, Hit::Setting(k))) => self.options.along(self.items()[*k]).is_some(),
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
        let hit = self.hits.iter().find(|(r, _)| r.contains(c)).map(|h| h.1);
        let asked = self.stop_asking();
        match hit? {
            Hit::Key(k) => {
                if asked != Some(k) {
                    self.ask_key(k);
                }
                None
            }
            Hit::Row(k) if matches!(self.screen, Some(Screen::Servers { .. })) => {
                let id = self.rows.get(k)?.id();
                // As for worlds, a second click joins it.
                if self.picked.as_ref() == Some(&id) {
                    return self.press(Button::Join);
                }
                self.picked = Some(id);
                None
            }
            Hit::Row(k) if self.is_running() => {
                self.running_row(k);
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
                if self.options.along(self.items()[k]).is_some() {
                    self.sliding = Some(k);
                    self.slide();
                } else {
                    let item = self.items()[k];
                    self.options.step(item, true);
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
            let item = self.items()[k];
            self.options.slide(item, (c.x - r.min.x) / r.size.x);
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
            // (The hub's front page, beside a release.)
            Button::Download => online::open_url("/"),
            Button::SignIn => {
                // With what's typed in, which says where.
                self.keep_profile()?;
                if profile::with(|p| p.hub().is_none()) {
                    self.show(Screen::Message(
                        "Accounts are kept by a hub: type its address first.".into(),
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
                known::save(&self.saved);
                self.picked = None;
            }
            Button::Save => match screen {
                Screen::Account { .. } => {
                    self.keep_profile()?;
                    self.show(Screen::Servers { public: false });
                }
                Screen::Join { .. } => {
                    let (address, key, cert) = self.typed_server()?;
                    let mut all = known::list();
                    all.push(Saved::new(&address, &address, key, cert));
                    known::save(&all);
                    self.show(Screen::Servers { public: false });
                }
                _ => {
                    let r = self.picked()?.clone();
                    self.saved
                        .push(Saved::new(&r.name, &r.address, r.key, r.cert));
                    known::save(&self.saved);
                }
            },
            Button::Quit => return Some(Action::Quit),
            #[cfg(not(target_arch = "wasm32"))]
            Button::Update => return Some(Action::Update),
            Button::Resume => return Some(Action::Resume),
            Button::MainMenu => return Some(Action::Leave),
            Button::Hdr => return Some(Action::Hdr),
            Button::OpenLan => return Some(Action::OpenLan),
            Button::Plans => return Some(Action::Plans),
            Button::Report => return Some(Action::Report),
            Button::Screenshot => {
                if let Some(Screen::Report { shot, .. }) = &mut self.screen {
                    *shot = !*shot;
                }
            }
            Button::Send => return self.send_report(),
            Button::Fullscreen => {
                self.options.fullscreen = !self.options.fullscreen;
            }
            Button::Settings => self.show(Screen::Settings(Box::new(screen))),
            Button::Graphics => self.show(Screen::Graphics(Box::new(screen))),
            Button::Keys => {
                self.show(Screen::Keys(Box::new(screen)));
                self.scroll = 0;
            }
            Button::Reset => self.reset_key(),
            Button::Defaults => {
                match screen {
                    Screen::Keys(_) => self.options.keys = Default::default(),
                    _ => self.options.reset(self.items()),
                }
                self.options.save();
            }
            Button::Play => return self.selected().map(Action::Play),
            Button::New => self.show(Screen::Create {
                name: "New world".into(),
                seed: String::new(),
                mode: Mode::Creative,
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
            Button::Back | Button::Cancel => return self.back(),
            Button::Running(p) => self.running_press(p),
            Button::Mode => {
                if let Some(Screen::Create { mode, .. }) = &mut self.screen {
                    *mode = match mode {
                        Mode::Creative => Mode::Survival,
                        _ => Mode::Creative,
                    };
                }
            }
            Button::Create => {
                let Screen::Create { name, seed, mode } = screen else {
                    return None;
                };
                let name = worlds::clean_name(&name);
                let name = if name.is_empty() {
                    "New world".into()
                } else {
                    name
                };
                match self.worlds.create(&name, parse_seed(&seed), Some(mode)) {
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

    /// Keep the name and hub typed in. None, saying why, if they
    /// can't be.
    fn keep_profile(&mut self) -> Option<()> {
        let Some(Screen::Account { name, hub }) = &self.screen else {
            return None;
        };
        match profile::with(|p| p.set(name, hub)) {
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
            Screen::Pause | Screen::Report { paused: false, .. } => return Some(Action::Resume),
            Screen::Report { .. } => self.show(Screen::Pause),
            Screen::Running(_) => self.running_back(),
            Screen::Rejoin(_) => return Some(Action::Leave),
            Screen::Message(_, then)
            | Screen::Settings(then)
            | Screen::Graphics(then)
            | Screen::Keys(then) => self.show(*then.clone()),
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
        if self.keys_page_key(key) || self.running_key(key) {
            return None;
        }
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
                    Screen::Settings(_) | Screen::Graphics(_) => {
                        let item = self.items()[self.field];
                        self.options.step(item, true);
                        self.options.save();
                        return None;
                    }
                    Screen::Pause => Button::Resume,
                    Screen::Report { .. } => Button::Send,
                    Screen::Main => Button::Singleplayer,
                    Screen::Rejoin(_) | Screen::Keys(_) | Screen::Running(_) => return None,
                };
                return self.press(main);
            }
            Key::Named(
                k @ (NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Tab),
            ) if matches!(self.screen, Some(Screen::Settings(_) | Screen::Graphics(_))) => {
                let n = self.items().len();
                match k {
                    NamedKey::ArrowUp => self.field = (self.field + n - 1) % n,
                    NamedKey::ArrowDown | NamedKey::Tab => self.field = (self.field + 1) % n,
                    _ => {
                        let up = *k == NamedKey::ArrowRight;
                        let item = self.items()[self.field];
                        self.options.step(item, up);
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
        // (A report has lines, and room for more.)
        let long = self.is_reporting();
        let typed: String = match long {
            true => (text.replace('\t', " ").chars())
                .filter(|&c| c == '\n' || !c.is_control())
                .collect(),
            false => text.chars().filter(|c| !c.is_control()).collect(),
        };
        let most = if long { report::MOST } else { 200 };
        if !typed.is_empty() {
            let (field, fresh) = (self.focus(), std::mem::take(&mut self.fresh));
            if let Some((_, v)) = self.fields().into_iter().nth(field)
                && v.chars().count() < most
            {
                if fresh {
                    v.clear();
                }
                let room = most - v.chars().count();
                v.extend(typed.chars().take(room));
            }
        }
    }
}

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

#[cfg(test)]
mod tests;
