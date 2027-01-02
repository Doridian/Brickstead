//! Dev aids (listed in docs/development.md): what a run is asked to do beforehand,
//! by environment variables or, for some, the page's address, so the game
//! can be looked at and measured without anyone playing.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use brickstead_common::colour::{BLUE, DARK_GREY, LIME, ORANGE, RED, WHITE, YELLOW};
use brickstead_common::craft::Craft;
use brickstead_common::lattice::UNITS_PER_PLATE;
use brickstead_common::orientation::Orientation;
use brickstead_common::plan::Plan;
use brickstead_common::power::Key;
use brickstead_common::rules::Mode;
use brickstead_common::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use brickstead_common::world::{Brick, World};
use glam::{DVec3, I64Vec3};
use web_time::Instant;
use winit::event::MouseButton;

use super::App;
use super::start::DEFAULT_SEED;
use crate::input::bindings::Act;
use crate::plans::shapes;
use crate::ui::book::Page;
use crate::worlds::{self, WorldInfo};

/// How long a picture of the menus waits for the world behind them.
const MENU_PICTURE: f64 = 8.0;

/// The environment variable `name`; there are none in a browser.
fn var<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok()?.trim().parse().ok()
}

/// What's asked for by `name`: `BRICKSTEAD_<NAME>` natively, or in the
/// page's address.
pub(super) fn asked(name: &str) -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    return std::env::var(format!("BRICKSTEAD_{}", name.to_uppercase())).ok();
    #[cfg(target_arch = "wasm32")]
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|s| web_sys::UrlSearchParams::new_with_str(&s).ok())
        .and_then(|p| p.get(name))
}

/// The same, but in a browser only for a page this computer serves: links to
/// the real game mustn't play it for whoever follows them.
pub(crate) fn asked_at_home(name: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let host = web_sys::window()?.location().hostname().ok()?;
        if host != "localhost" && host != "127.0.0.1" {
            return None;
        }
    }
    asked(name)
}

/// What this run was asked to do.
#[derive(Default)]
pub(super) struct Dev {
    /// The time of day it stays (`BRICKSTEAD_DAY`: 0 midnight, 0.5 noon).
    pub day: Option<f64>,
    /// How much brighter than white HDR goes (`BRICKSTEAD_HDR`).
    pub hdr: Option<f32>,
    /// Shortest time between frames (`BRICKSTEAD_FPS`).
    pub min_frame: Option<Duration>,
    /// Save a picture here once the world has loaded, then quit
    /// (`BRICKSTEAD_SCREENSHOT`), or so many seconds in, loaded or not
    /// (`BRICKSTEAD_SCREENSHOT_AFTER`).
    pub picture: Option<PathBuf>,
    /// Whether any of the actions given has been done.
    acted: bool,
    picture_after: Option<f64>,
    /// Pictures of just the world.
    pub no_ghost: bool,
    pub no_hud: bool,
    pub muted: bool,
    /// Draw this big with no window on the screen (`BRICKSTEAD_HIDDEN`).
    pub hidden: Option<(u32, u32)>,
    /// Every animal there is, before the first camera (`BRICKSTEAD_ZOO`).
    zoo: Option<String>,
    /// Birds pass over all the time (`BRICKSTEAD_FLOCKS`).
    pub flocks: bool,
    /// One of all sea life in rows from there (`BRICKSTEAD_SEALIFE`).
    pub sealife: Option<glam::DVec3>,
    /// The list of who's here is up (`BRICKSTEAD_WHO`).
    pub who: bool,
    /// There are buttons for fingers from the start (`BRICKSTEAD_TOUCH`).
    pub touch: bool,
    /// The camera was put somewhere absolute (`BRICKSTEAD_CAMERA="@..."`):
    /// the spawn the server sends doesn't move it.
    pub pinned: bool,
    /// Building actions to go through once the world has loaded
    /// (`BRICKSTEAD_ACTIONS`), and till when they wait.
    pub actions: VecDeque<String>,
    wait_until: Option<Instant>,
    /// Pictures of frames right after each other still to take: what they're called,
    /// which is next and how many there are.
    #[cfg(not(target_arch = "wasm32"))]
    burst: Option<(String, u32, u32)>,
    /// Keys they hold, and till when.
    pub keys: u64,
    keys_until: Option<Instant>,
}

impl Dev {
    pub fn read() -> Self {
        let is_set = |name: &str| std::env::var_os(name).is_some();
        // Chat and names keep their case.
        let action = |s: &str| match s.trim() {
            s if s.contains('=') => s.to_string(),
            s => s.to_uppercase(),
        };
        Self {
            day: var("BRICKSTEAD_DAY"),
            hdr: var("BRICKSTEAD_HDR"),
            min_frame: var("BRICKSTEAD_FPS")
                .filter(|&f: &f64| f > 0.0)
                .map(|f| Duration::from_secs_f64(1.0 / f)),
            picture: std::env::var_os("BRICKSTEAD_SCREENSHOT").map(Into::into),
            picture_after: var("BRICKSTEAD_SCREENSHOT_AFTER"),
            no_ghost: is_set("BRICKSTEAD_NO_GHOST"),
            no_hud: is_set("BRICKSTEAD_NO_HUD"),
            muted: ["MUTE", "SCREENSHOT", "HIDDEN"]
                .iter()
                .any(|n| is_set(&format!("BRICKSTEAD_{n}"))),
            hidden: hidden(),
            zoo: std::env::var("BRICKSTEAD_ZOO").ok(),
            flocks: is_set("BRICKSTEAD_FLOCKS"),
            sealife: std::env::var("BRICKSTEAD_SEALIFE").ok().and_then(|at| {
                let at: Vec<f64> = at
                    .split(',')
                    .filter_map(|v| v.trim().parse().ok())
                    .collect();
                Some(glam::DVec3::from_array(at.try_into().ok()?))
            }),
            who: asked_at_home("who").is_some(),
            touch: asked_at_home("touch").is_some(),
            actions: asked_at_home("actions")
                .map(|a| a.split(',').map(action).collect())
                .unwrap_or_default(),
            ..Self::default()
        }
    }

    fn waiting(&self, now: Instant) -> bool {
        self.wait_until.is_some_and(|t| now < t)
    }
}

/// How big to draw without a window (`BRICKSTEAD_HIDDEN=1280x720`), if so.
pub(super) fn hidden() -> Option<(u32, u32)> {
    let said = std::env::var("BRICKSTEAD_HIDDEN").ok()?;
    let size = (said.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    Some(size.filter(|&(w, h)| w > 0 && h > 0).unwrap_or((1280, 720)))
}

/// The inventory, closed; BRICKSTEAD_INVENTORY=1 opens it (for
/// screenshots), or =x,y opens it with the pointer at that pixel, and =x,y,s
/// moved down by s.
pub(super) fn inventory() -> crate::ui::inventory::Inventory {
    let mut inv = crate::ui::inventory::Inventory::default();
    if let Ok(v) = std::env::var("BRICKSTEAD_INVENTORY") {
        inv.set_open(true);
        let xy: Vec<f32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if let [x, y, ..] = xy[..] {
            inv.cursor = Some(glam::Vec2::new(x, y));
        }
        if let Some(down) = xy.get(2) {
            inv.drag(*down);
        }
    }
    inv
}

/// The world a dev run asks for at once (a seed, or any scripted
/// screenshot), skipping the menu: the one of that seed, or the one in
/// folder `$BRICKSTEAD_WORLD`, which is made from the seed if it's new.
pub(super) fn world() -> Option<WorldInfo> {
    // A menu asked for is shown alone, but those of a game are over a world.
    let of_game = |m: &str| matches!(m, "pause" | "mode" | "rules" | "players");
    let menu = asked("menu").filter(|m| !of_game(m) && cfg!(not(target_arch = "wasm32")));
    let picture = std::env::var_os("BRICKSTEAD_SCREENSHOT").is_some();
    let folder = std::env::var("BRICKSTEAD_WORLD").ok();
    if (asked("seed").is_none() && folder.is_none() && !picture) || menu.is_some() {
        return None;
    }
    let (seed, mode) = (seed(), asked("mode").and_then(|m| Mode::of_world(&m)));
    #[cfg(not(target_arch = "wasm32"))]
    let meta_of = worlds::meta_of;
    // (Not to be read without waiting. No other world is kept there.)
    #[cfg(target_arch = "wasm32")]
    let meta_of = |_: &str| None;
    let Some(id) = folder else {
        return Some(worlds::of_seed(seed, mode, meta_of));
    };
    let meta = meta_of(&id).unwrap_or_else(|| worlds::meta(&id, seed, mode));
    worlds::parse(&id, Some(&meta))
}

/// The seed a dev run asks for.
pub(super) fn seed() -> u64 {
    match asked("seed").map(|s| s.trim().parse()) {
        Some(Ok(seed)) => seed,
        Some(Err(_)) => {
            log::warn!("the seed must be a whole number: playing seed {DEFAULT_SEED}");
            DEFAULT_SEED
        }
        None => DEFAULT_SEED,
    }
}

/// One of each piece whose name starts with one of `names` (between
/// semicolons), in rows on a floor.
fn laid_out(reg: &ShapeRegistry, names: &str) -> Option<Craft> {
    const WIDE: i64 = 230;
    const COLOURS: [Colour; 6] = [RED, YELLOW, BLUE, LIME, ORANGE, WHITE];
    let brick = |id: ShapeId, colour, orient, pos| Brick {
        kind: BrickKind { shape: id, colour },
        pos,
        orient,
        flags: Default::default(),
        state: 0,
    };
    let names: Vec<&str> = names.split(';').map(str::trim).collect();
    let mut world = World::new();
    let (mut x, mut z, mut deep) = (0, 0, 0);
    let wanted = (0..reg.len() as u16).map(ShapeId).filter(|&id| {
        let name = &reg.get(id).expect("one of them").name;
        names.iter().any(|n| name.starts_with(n))
    });
    for (k, id) in wanted.enumerate() {
        // The long ones across.
        let shape = reg.get(id)?;
        let size = shape.placed_bounds(Orientation::IDENTITY).size();
        let across = size.z > 40 && size.z > size.x;
        let o = Orientation::yaw(across as u8);
        let size = shape.placed_bounds(o).size().as_i64vec3();
        let room = (size + 9) / 10 * 10;
        if x + room.x > WIDE {
            (x, z, deep) = (0, z + deep + 20, 0);
        }
        let at = I64Vec3::new(x, 2 * UNITS_PER_PLATE as i64, z);
        // (What can't stand there by itself isn't shown.)
        let _ = world.place(reg, brick(id, COLOURS[k % COLOURS.len()], o, at));
        x += room.x + 10;
        deep = deep.max(room.z);
    }
    let floor = reg.by_name("plate_16x16")?;
    let mut first = None;
    for (layer, shift) in [(0, 0), (1, 80)] {
        for i in 0..=(WIDE - 1 + shift) / 160 {
            for j in 0..=(z + deep - 1 + shift) / 160 {
                let at = I64Vec3::new(
                    i * 160 - shift,
                    layer * UNITS_PER_PLATE as i64,
                    j * 160 - shift,
                );
                let floor = brick(floor, DARK_GREY, Orientation::IDENTITY, at);
                let _ = world.place(reg, floor);
                first.get_or_insert(floor);
            }
        }
    }
    Craft::joined(reg, &world, first?)
}

impl App {
    /// The next of the building actions asked for (P place, B break, M
    /// pick, and so on: docs/development.md lists them), one a frame once the
    /// world has loaded.
    pub(super) fn dev_action(&mut self, now: Instant) {
        if self.dev.keys_until.is_some_and(|t| now >= t) {
            self.dev.keys = 0;
            self.dev.keys_until = None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.dev_burst() {
            return;
        }
        if !self.session.is_loaded() || self.dev.waiting(now) {
            return;
        }
        // (What's asked for next is done to what the last asked for.)
        if self.plans.is_busy() || self.shaping.is_busy() {
            return;
        }
        self.dev.acted |= !self.dev.actions.is_empty();
        let Some(action) = self.dev.actions.pop_front() else {
            return;
        };
        self.session.settle_again();
        if let Some((what, with)) = action.split_once('=') {
            return self.dev_action_with(what, with, now);
        }
        match action.as_str() {
            "P" => {
                self.click(MouseButton::Right);
                self.mirror_one();
            }
            // What was begun with PULL.
            "LET" => self.end_pull(),
            "B" => self.click(MouseButton::Left),
            // In survival that's held down, or let go.
            "MINE" => {
                let held = Some((MouseButton::Left, now + Duration::from_secs(3600)));
                self.held = held.filter(|_| self.held.is_none());
            }
            "M" => self.click(MouseButton::Middle),
            // Till something's on the hook.
            "BITE" if self.session.line().is_none_or(|l| !l.bite) => {
                self.dev.wait_until = Some(now + Duration::from_millis(50));
                self.dev.actions.push_front(action);
            }
            "BITE" => {}
            "LIE" => self.fly.lie(),
            "USE" if self.fly.gear.held().is_some_and(|t| t.angles()) => self.angle(false),
            "USE2" if self.fly.gear.held().is_some_and(|t| t.angles()) => self.angle(true),
            "USE" => self.fly.gear.toggle_button(false),
            "USE2" => self.fly.gear.toggle_button(true),
            "D" => self.debug = !self.debug,
            "HDR" => {
                self.menu_action(crate::ui::menu::Action::Hdr);
            }
            "F5" => self.view = self.view.next(),
            "Z" => self.undo(false),
            "Y" => self.undo(true),
            "E" if self.aimed_animal.is_some() => self.greet(),
            "E" if self.aimed_sea.is_some() || self.holds_on.is_some() => {
                self.greet_sea();
            }
            "E" if self.aimed_bed().is_some() || self.aimed_switch().is_some() => {
                self.use_aimed();
            }
            "E" => self.ride(),
            // Use the key sensor at the crosshair: its settings.
            "U" => {
                let b = self.aimed_configurable();
                if b.is_some() {
                    self.open_panel(b);
                }
            }
            "ESC" if self.plans.shelf.is_open() => self.set_library(false),
            "ESC" if self.shaping.picker.is_open() => self.set_picker(false),
            "ESC" if self.panel.is_some() => self.open_panel(None),
            "MENU" if self.menu.is_open() => {
                self.menu_action(crate::ui::menu::Action::Resume);
            }
            "MENU" => self.menu.show(crate::ui::menu::Screen::Pause),
            "REPORT" => self.ask_report(false, String::new()),
            "ENTER" if self.plans.shelf.is_open() => {
                self.library_key(Some(winit::keyboard::KeyCode::Enter), None, false);
            }
            // What Enter does in a menu: sends a report, say.
            "ENTER" => {
                let enter = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter);
                if let Some(a) = self.menu.key(&enter, None) {
                    self.menu_action(a);
                }
            }
            // As if by touch, from here on.
            "TOUCH" => self.touch.on = true,
            "STRIKE" => self.fly.gear.strikes(),
            "INV" => self.set_inventory(!self.inventory.is_open()),
            "SCROLL" => drop(self.inventory.wheel(-10.0)),
            "G" => self.settle(),
            "COPY" => self.copy(false),
            "CUT" => self.copy(true),
            "PASTE" => self.paste(),
            "L" => self.flick(),
            "C" => drop(self.builder.act(Act::NextColour)),
            "X" => drop(self.builder.act(Act::LastColour)),
            "TAB" => drop(self.builder.act(Act::NextPage)),
            "R" => drop(self.builder.act(Act::Turn)),
            "V" => self.builder.tip(self.tip_axis()),
            "F" => drop(self.fly.act(Act::Fly, true)),
            "W" => self.dev.wait_until = Some(now + Duration::from_millis(500)),
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                self.builder.act(match d.as_bytes()[0] {
                    b'9' => Act::EmptyHand,
                    n => Act::Slot(n.saturating_sub(b'1')),
                });
            }
            other => log::warn!("unknown action {other:?}"),
        }
    }

    /// The next picture of `burst`. Whether there was one.
    #[cfg(not(target_arch = "wasm32"))]
    fn dev_burst(&mut self) -> bool {
        let Some((name, k, n)) = self.dev.burst.take_if(|b| b.1 < b.2) else {
            return false;
        };
        if let (Some(path), Some(r)) = (&self.dev.picture, &mut self.renderer) {
            r.save_in_passing(path.with_file_name(format!("{name}-{k}.png")));
        }
        self.dev.burst = Some((name, k + 1, n));
        true
    }

    /// Those that say with what.
    fn dev_action_with(&mut self, what: &str, with: &str, now: Instant) {
        let key = |name: &str| Key::all().find(|k| k.name().eq_ignore_ascii_case(name));
        match what {
            "INV" => {
                self.set_inventory(true);
                self.inventory.show_named(with);
            }
            "T" => self.say(with.to_string()),
            // RELOAD=way;seconds;rounds: stay at that moment of it.
            "RELOAD" => {
                let mut it = with.split(';').map(|v| v.trim().parse::<f64>());
                if let (Some(Ok(way)), Some(Ok(secs)), Some(Ok(left))) =
                    (it.next(), it.next(), it.next())
                {
                    let gear = &mut self.fly.gear;
                    gear.rifle_still(way as usize, secs, left as u8);
                }
            }
            // W=ms: wait that long.
            "W" => {
                let ms = with.parse().unwrap_or(500);
                self.dev.wait_until = Some(now + Duration::from_millis(ms));
            }
            // CLICK=x;y: in a menu, at that pixel.
            "CLICK" => {
                let mut it = with.split(';').map(|v| v.trim().parse::<f32>());
                if let (Some(Ok(x)), Some(Ok(y))) = (it.next(), it.next()) {
                    self.point(glam::Vec2::new(x, y));
                    self.mouse(true, MouseButton::Left);
                    self.mouse(false, MouseButton::Left);
                }
            }
            // V=yaw;pitch: turn the camera (degrees).
            "V" => {
                let mut it = with.split(';').map(|v| v.trim().parse::<f32>());
                if let (Some(Ok(yaw)), Some(Ok(pitch))) = (it.next(), it.next()) {
                    self.camera.yaw = yaw.to_radians();
                    self.camera.pitch = pitch.to_radians();
                }
            }
            // GO=x;y;z;yaw;pitch: put the camera there, as BRICKSTEAD_CAMERA's
            // "@" does.
            "GO" => {
                let n: Vec<f64> = (with.split(';')).filter_map(|v| v.parse().ok()).collect();
                if let [x, y, z, yaw, pitch] = n[..] {
                    self.camera.pos = DVec3::new(x, y, z);
                    self.camera.yaw = yaw.to_radians() as f32;
                    self.camera.pitch = pitch.to_radians() as f32;
                }
            }
            // SEA=herring: look at the nearest of those, or by the number after
            // it so far (units) from it, too.
            "SEA" => {
                let (name, far) = with.split_once(';').unwrap_or((with, ""));
                if let Some(at) = self.sealife.nearest(name, self.camera.pos) {
                    let way = (at - self.camera.pos).normalize_or(DVec3::NEG_Z);
                    if let Ok(far) = far.parse::<f64>() {
                        self.camera.pos = at - way * far;
                    }
                    self.camera.yaw = (-way.x).atan2(-way.z) as f32;
                    self.camera.pitch = way.y.asin() as f32;
                }
            }
            // SHOT=name: a picture now, too, next to the one at the end.
            #[cfg(not(target_arch = "wasm32"))]
            "SHOT" => {
                if let (Some(path), Some(r)) = (&self.dev.picture, &mut self.renderer) {
                    r.save_next_frame(path.with_file_name(format!("{with}.png")));
                }
            }
            // SHOTS=name;n: of so many frames right after each other, which
            // SHOT, for waiting till all's settled, isn't.
            #[cfg(not(target_arch = "wasm32"))]
            "SHOTS" => {
                let (name, n) = with.split_once(';').unwrap_or((with, "8"));
                self.dev.burst = Some((name.to_string(), 0, n.parse().unwrap_or(8)));
            }
            "REPORT" => self.ask_report(false, with.to_string()),
            // MAKE=name: that page, with that chosen; or a ; after it to
            // make it at once.
            "MAKE" => match with.strip_suffix(';') {
                Some(name) => {
                    let reg = self.session.terrain().map(|t| t.registry());
                    if let Some(shape) = reg.and_then(|r| r.by_name(name)) {
                        self.session.make(shape);
                    }
                }
                None => {
                    self.open_book(Some(Page::Make));
                    self.choose_make(with);
                }
            },
            // GOALS=name: that page, with that one chosen.
            "GOALS" => {
                self.open_book(Some(Page::Goals));
                if let Some(k) = brickstead_common::goals::by_name(with) {
                    self.choose_in_book(k);
                }
            }
            // PIECES=slope_;arch_: set down one of each whose name starts so.
            "PIECES" => {
                let terrain = self.session.terrain();
                let all = terrain.and_then(|t| laid_out(t.registry(), with));
                let all = all.map(|c| Plan::of_craft(shapes(), "pieces", true, &c));
                if let Some(plan) = all {
                    self.copied(plan);
                    self.paste();
                }
            }
            // OPEN=file: as if it was dropped on the window.
            #[cfg(not(target_arch = "wasm32"))]
            "OPEN" => {
                self.plans.files.dropped(with.into());
                self.dev.wait_until = Some(now + Duration::from_millis(500));
            }
            // ACT=name: what the key kept under that name does (`bindings.rs`).
            "ACT" => match Act::named(with) {
                Some(act) if !self.plans_act(act) => self.play(act),
                Some(_) => {}
                None => log::warn!("no such act"),
            },
            // PLAN=name: set down the plan of that name.
            "PLAN" => self.place_named(with),
            // WAY=stairs: how it's built.
            "WAY" => {
                let way = (crate::shaping::Way::ALL.into_iter())
                    .find(|w| w.short().eq_ignore_ascii_case(with));
                match way {
                    Some(way) => self.shaping.way = way,
                    None => log::warn!("no such way to build"),
                }
            }
            // PULL=yaw;pitch;layers: press, and look there (degrees). LET ends
            // it.
            "PULL" => {
                let n: Vec<f32> = (with.split(';')).filter_map(|v| v.parse().ok()).collect();
                if let [yaw, pitch, layers] = n[..] {
                    self.begin_pull();
                    self.camera.yaw = yaw.to_radians();
                    self.camera.pitch = pitch.to_radians();
                    self.shaping.layers(layers as i64);
                }
            }
            "TYPE" => self.plans.shelf.enter(with),
            "READY" => self.set_down_ready(with.parse().unwrap_or(0)),
            "TOOL" => {
                let reg = self.session.terrain().map(|t| t.registry());
                match reg.and_then(|r| r.by_name(with)) {
                    Some(shape) => self.builder.set_shape(shape),
                    None => log::warn!("no such tool"),
                }
            }
            // The open settings panel's sliders, by step.
            "M" => {
                for (k, step) in with.split(';').enumerate() {
                    if let Ok(step) = step.parse() {
                        self.set_panel(|p, state| Some(p.slide(k, step, state)));
                    }
                }
            }
            // The key the open key sensor reads, and its level in percent.
            "K" => match key(with) {
                Some(k) => self.set_panel(|p, state| p.read_key(k, state)),
                None => log::warn!("no key {with:?}"),
            },
            "L" => {
                if let Ok(pct) = with.parse::<f32>() {
                    let step = crate::ui::settings::level_step(pct / 100.0);
                    self.set_panel(|p, state| Some(p.slide(0, step, state)));
                }
            }
            // H=key;seconds: let go after that long (and wait).
            "H" => {
                let mut it = with.split(';');
                self.dev.keys = key(it.next().unwrap_or_default()).map_or(0, |k| k.bit());
                self.dev.keys_until = it
                    .next()
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .map(|secs| now + Duration::from_secs_f64(secs));
                self.dev.wait_until = self.dev.keys_until;
            }
            _ => log::warn!("unknown action {what:?}"),
        }
    }

    /// Bring on the zoo: how they act, where, and from which kind to which
    /// (0: all), leaning how much, as on a slope.
    pub(super) fn show_zoo(&mut self) {
        let Some(zoo) = self.dev.zoo.as_ref().filter(|_| self.animals.is_empty()) else {
            return;
        };
        let mut n = zoo
            .split(',')
            .map(|v| v.trim().parse::<f64>().unwrap_or(0.0));
        let mut next = || n.next().unwrap_or(0.0);
        let (act, x, y, z) = (next(), next(), next(), next());
        let kinds = match (next() as usize, next() as usize) {
            (_, 0) => 0..usize::MAX,
            (from, to) => from..to,
        };
        let lean = next();
        self.animals
            .zoo(DVec3::new(x, y, z), act as u8, kinds, lean);
    }

    /// Whether it's played with nobody at the mouse, for pictures and checks.
    pub(super) fn plays_itself(&self) -> bool {
        self.dev.picture.is_some() || self.dev.acted
    }

    /// Where to save the next frame as the picture asked for, once it's
    /// time, to quit after it.
    pub(super) fn dev_picture(&self, now: Instant) -> Option<PathBuf> {
        let secs = (now - self.started).as_secs_f64();
        let there = self.session.is_loaded() || (!self.session.is_playing() && secs > MENU_PICTURE);
        let done = there
            && !self.plans.is_busy()
            && !self.shaping.is_busy()
            && self.dev.actions.is_empty()
            && !self.dev.waiting(now);
        let due = done || self.dev.picture_after.is_some_and(|s| secs > s);
        self.dev.picture.clone().filter(|_| due)
    }
}
