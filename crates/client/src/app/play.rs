//! Into worlds and out of them: what the menu asks for, spawning, what a
//! server keeps for us, and the world behind the menus.

use crate::input::bindings::Act;
use std::time::Duration;

use brickstead_common::protocol::Kept;
use glam::DVec3;
use web_time::Instant;

use super::App;
use super::rejoin::Joined;
use super::start::DEFAULT_SEED;
use crate::build::Builder;
use crate::camera::Camera;
use crate::session::Session;
use crate::ui::menu::{Action, Screen};
use crate::weather::WeatherState;
use crate::worlds::WorldInfo;

/// The world behind the menus: which, from how high over its spawn point
/// (units), and how fast the view turns (radians a second).
#[cfg(not(target_arch = "wasm32"))]
pub(super) const BACKDROP_SEED: u64 = 55;
#[cfg(not(target_arch = "wasm32"))]
pub(super) const BACKDROP_HEIGHT: f64 = 450.0;
#[cfg(not(target_arch = "wasm32"))]
pub(super) const BACKDROP_TURN: f64 = 0.02;

impl App {
    /// Do what the menu asks. Returns true to quit.
    pub(super) fn menu_action(&mut self, action: Action) -> bool {
        self.tick();
        self.stop_rejoining(&action);
        match action {
            Action::Play(world) => {
                self.play_own(world);
            }
            Action::Join {
                address,
                key,
                cert,
                password,
            } => self.join_picked(&Joined { address, key, cert }, password),
            Action::Resume => {
                self.menu.close();
                self.set_grab(true);
            }
            Action::Leave => {
                self.leave_world();
                self.menu.show(Screen::Main);
            }
            Action::Quit => return true,
            #[cfg(not(target_arch = "wasm32"))]
            Action::Update => return self.update(),
            Action::CopyLink(link) => self.clipboard.copy(link),
            #[cfg(target_arch = "wasm32")]
            Action::Open { .. } => {}
            #[cfg(not(target_arch = "wasm32"))]
            Action::Open { password, internet } => {
                match self.session.open(&password, internet) {
                    // (The screen says how that goes.)
                    Ok(_) if internet => {}
                    Ok(port) => {
                        self.menu.close();
                        self.set_grab(true);
                        self.chat.push(format!(
                            "open to your local network at port {port}: others there find it \
                             under Multiplayer. /help lists what you can do about guests"
                        ));
                    }
                    Err(err) => self.menu.show(Screen::Message(
                        format!("Couldn't open it: {err:#}"),
                        Box::new(Screen::Pause),
                    )),
                }
            }
            Action::Plans => {
                self.menu.close();
                self.set_library(true);
            }
            Action::Report => self.ask_report(true, String::new()),
            Action::SendReport { text, shot } => {
                self.menu.close();
                self.set_grab(true);
                self.send_report(&text, shot);
            }
            Action::Hdr => {
                if let Some(r) = &mut self.renderer
                    && let Some(peak) = r.hdr()
                {
                    let peak = crate::post::next(peak);
                    r.set_hdr(peak);
                    crate::worlds::remember_hdr(peak);
                }
            }
        }
        false
    }

    /// Play `world`, one of the player's own.
    pub(super) fn play_own(&mut self, world: WorldInfo) {
        log::info!("playing {} ({})", world.name, world.id);
        self.start(Session::singleplayer(&world), Some(world.seed));
        self.own = Some(world);
    }

    /// Play `session` (a world with `seed`, if known), leaving any other.
    pub(super) fn start(&mut self, session: Session, seed: Option<u64>) {
        self.enter(session, seed);
        self.go_in();
    }

    /// The same behind the menu, if one shows.
    pub(super) fn enter(&mut self, session: Session, seed: Option<u64>) {
        self.entered = Some(Instant::now());
        // The old one goes first, saving as it does.
        self.session = Session::idle();
        self.reset_world();
        self.session = session;
        self.weather = WeatherState::new(seed.unwrap_or(DEFAULT_SEED));
    }

    /// From the menu to the world entered.
    pub(super) fn go_in(&mut self) {
        self.menu.close();
        self.set_grab(true);
    }

    /// Leave the game for the menus: the world saves as its server stops.
    pub(super) fn leave_world(&mut self) {
        self.chat.close();
        self.send_kept(true);
        self.session = Session::idle();
        self.reset_world();
        self.set_grab(false);
    }

    /// Tell the server what the player keeps (`Kept`) if it changed: at
    /// most once a second, or now when `now`.
    pub(super) fn send_kept(&mut self, now: bool) {
        if !self.session.is_playing() {
            return;
        }
        let at = Instant::now();
        if !now
            && self
                .kept_sent
                .as_ref()
                .is_some_and(|(_, t)| at - *t < Duration::from_secs(1))
        {
            return;
        }
        let Some(t) = self.session.terrain() else {
            return;
        };
        let kept = Kept {
            pitch: self.camera.pitch,
            walking: self.fly.walking,
            speed: self.fly.speed(),
            hotbar: self.builder.kept(t.registry()),
        };
        if self.kept_sent.as_ref().is_none_or(|(k, _)| *k != kept) {
            self.session.keep(kept.clone());
            self.kept_sent = Some((kept, at));
        }
    }

    /// Forget all of the world left: what's drawn, the preview, undo.
    pub(super) fn reset_world(&mut self) {
        self.animals.clear();
        self.flocks.clear();
        self.whales.clear();
        self.sealife.clear();
        self.holds_on = None;
        self.early.clear();
        if let Some(r) = &mut self.renderer {
            r.clear_world();
            r.set_plan_ghost(None);
        }
        // High in an empty sky, until a server says where to be.
        let at = DVec3::new(0.0, 2000.0, 0.0);
        self.camera = Camera::new(at);
        self.spawn = at;
        self.history = Default::default();
        self.shaping.leave();
        self.plans.leave();
        self.show_frame(None);
        self.show_no_pictures();
        self.ghost = None;
        self.ghost_cable = None;
        self.cable_start = None;
        self.gizmo_keys.clear();
        self.ripples = Default::default();
        self.wakes.clear();
        self.currents.clear();
        self.waded = None;
        self.construct_ripples.clear();
        self.held = None;
        self.ride_yaw = None;
        self.driven = Default::default();
        self.particles = Default::default();
        self.fights = Default::default();
        self.bolts.clear();
        self.packs.leave();
        self.audio.forget_given();
        self.inventory.set_open(false);
        self.book = Default::default();
        self.goals = Default::default();
        self.icons_shown = None;
        self.hotbar_shown = None;
        self.reach_said = None;
        self.fly = Default::default();
        self.panel = None;
        self.lost = false;
        self.survive = Default::default();
    }

    /// Pause, if playing and nothing else has the pointer: the pause menu.
    pub(super) fn pause(&mut self) {
        if self.session.is_playing()
            && !self.menu.is_open()
            && !self.inventory.is_open()
            && !self.book.is_open()
        {
            self.menu.show(Screen::Pause);
        }
    }

    /// Go where the server says we are, once it does, with what it kept.
    pub(super) fn take_spawn(&mut self, now: Instant) {
        let Some((spawn, yaw)) = self.session.take_spawn() else {
            return;
        };
        let kept = self.session.take_kept();
        if !self.dev.pinned {
            self.camera.pos += spawn - self.spawn;
            if let Some(yaw) = yaw {
                self.camera.yaw = yaw;
            }
            if let Some(k) = &kept {
                self.camera.pitch = k.pitch.clamp(-1.57, 1.57);
            }
        }
        self.spawn = spawn;
        // A returning player's hotbar and way of moving; a new one's are
        // as they start.
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let reg = terrain.registry();
        self.builder = Builder::new(reg);
        self.kept_sent = None;
        self.survive.newcomer = kept.is_none();
        if let Some(k) = kept {
            self.fly.walking = k.walking;
            self.fly.set_speed(k.speed);
            self.builder.restore(reg, &k.hotbar);
            self.kept_sent = Some((k, now));
        }
    }

    /// Behind the menus, a world drifts by (natively; a browser has enough
    /// to do starting up).
    pub(super) fn show_backdrop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.menu.is_open() || self.renderer.is_none() || self.session.is_playing() {
                return;
            }
            if !self.session.is_backdrop() {
                self.reset_world();
                self.session = Session::backdrop(BACKDROP_SEED);
                self.weather = WeatherState::new(BACKDROP_SEED);
                self.backdrop_since = Instant::now();
            }
            let secs = self.backdrop_since.elapsed().as_secs_f64();
            // (The spawn point is only right once the server has said.)
            self.camera.pos = self.spawn + DVec3::Y * BACKDROP_HEIGHT;
            self.camera.yaw = (0.3 + secs * BACKDROP_TURN) as f32;
            self.camera.pitch = -0.12;
        }
    }

    /// They've come where nothing falls: tell them how to get about there.
    pub(super) fn tell_of_drifting(&mut self) {
        let line = match self.touch.on {
            true => "nothing weighs anything here: the stick goes where you look, and Jump \
                     kicks you off from what you touch"
                .into(),
            false => {
                let keys = self.keys();
                let (on, kick) = (keys.name(Act::Forward), keys.name(Act::Up));
                format!(
                    "nothing weighs anything here: {on} pushes you where you look, and {kick} \
                     kicks you off from what you touch"
                )
            }
        };
        self.chat.push(line);
    }

    /// Send a chat line, or carry out a command that's ours to do: `/tp x y
    /// z` moves the camera there (in metres); `/report text` is a bug
    /// report (`report.rs`). The server does the rest.
    pub(super) fn say(&mut self, line: String) {
        if let Some(text) = line.strip_prefix("/report") {
            self.report(text.trim());
            return;
        }
        let Some(args) = line.strip_prefix("/tp") else {
            self.session.chat(line);
            return;
        };
        let at: Vec<f64> = args
            .split_whitespace()
            .map_while(|w| w.parse().ok())
            .filter(|v: &f64| v.is_finite())
            .collect();
        match at[..] {
            _ if self.session.survival() => {
                self.chat
                    .push("no /tp in survival: walk, or build something that goes".into());
            }
            _ if self.session.riding().is_some() => {
                self.chat.push("no /tp from a seat: get out first".into());
            }
            [x, y, z] => {
                self.camera.pos = DVec3::new(x, y, z) * 100.0;
                self.fly.settle();
                self.chat.push(format!("moved to {x} {y} {z}"));
            }
            _ => self.chat.push("usage: /tp x y z (metres)".into()),
        }
    }
}
