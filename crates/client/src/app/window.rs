//! The window: its size, the pointer, and what comes in by it.

use std::sync::Arc;
use std::time::Duration;

use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton};
use winit::event::{MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use super::act::REPEAT_DELAY;
use super::{App, UserEvent};
use crate::input::bindings::{Act, On};
use crate::renderer::Renderer;
use crate::ui::book::Page;
use crate::ui::edit::{Typed, meant};

/// Clicks do nothing in a world just entered till it has loaded, or for
/// this long: a double click on it in the list enters with the first, and
/// shouldn't break a brick with the second (which may come late, as loading
/// keeps the browser busy).
pub(super) const ENTER_DELAY: Duration = Duration::from_secs(5);

/// With nothing drawn for so long nobody sees the window.
const UNSEEN: Duration = Duration::from_secs(1);

/// The window's size in pixels. In a browser it's worked out as where
/// touches are is: winit's own can leave out how dense the screen is.
pub(super) fn window_size(w: &Window) -> winit::dpi::PhysicalSize<u32> {
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::WindowExtWebSys;
        if let Some(c) = w.canvas() {
            let (width, height) = (c.client_width() as f64, c.client_height() as f64);
            return winit::dpi::LogicalSize::new(width, height).to_physical(w.scale_factor());
        }
    }
    w.inner_size()
}

/// Notches the wheel turned: a touchpad's pixels add up to them.
fn notches(delta: MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
    }
}

/// The key somebody typing means.
fn typed_key(event: &KeyEvent) -> Option<KeyCode> {
    let place = match event.physical_key {
        PhysicalKey::Code(code) => Some(code),
        PhysicalKey::Unidentified(_) => None,
    };
    meant(&event.logical_key, place)
}

impl App {
    /// The click of a button or a setting changed.
    pub(super) fn tick(&mut self) {
        self.audio.play(crate::sound::Sound::Tick, 1.0);
    }

    pub(super) fn set_grab(&mut self, grab: bool) {
        let Some(window) = &self.window else {
            return;
        };
        if self.touch.on {
            // There's no pointer to catch.
            self.grabbed = grab;
            return;
        }
        if grab {
            // Locked gives relative motion; X11 only supports Confined.
            let ok = window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
            if let Err(err) = ok {
                log::warn!("cursor grab failed: {err}");
                return;
            }
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        window.set_cursor_visible(!grab);
        self.grabbed = grab;
    }

    /// The browser releases pointer lock on Escape without telling winit,
    /// so check the real state before using mouse motion.
    pub(super) fn pointer_locked(&mut self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if self.grabbed && !self.touch.on {
            let locked = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.pointer_lock_element())
                .is_some();
            if !locked {
                self.grabbed = false;
                self.fly.release_all();
                if let Some(window) = &self.window {
                    window.set_cursor_visible(true);
                }
                if !self.chat.is_typing() {
                    self.pause();
                }
            }
        }
        self.grabbed
    }

    /// Where on what's drawn `at`, in the window's pixels, is: a browser may
    /// have us draw fewer than there are.
    pub(super) fn on_screen(&self, at: winit::dpi::PhysicalPosition<f64>) -> glam::Vec2 {
        let at = glam::DVec2::new(at.x, at.y).as_vec2();
        let (Some(r), Some(w)) = (&self.renderer, &self.window) else {
            return at;
        };
        let size = window_size(w);
        at * r.size() / glam::UVec2::new(size.width.max(1), size.height.max(1)).as_vec2()
    }

    /// Draw as many pixels as there are, or on a small touch screen in a
    /// browser, which stretches them, fewer: so that what's to be tapped is
    /// big enough, and fewer still if the world's to be drawn in few.
    pub(super) fn fit(&mut self) {
        let (Some(r), Some(w)) = (&mut self.renderer, &self.window) else {
            return;
        };
        let mut size = window_size(w);
        let short = size.width.min(size.height);
        let most = match self.menu.options.graphics.lines {
            _ if cfg!(not(target_arch = "wasm32")) || !self.touch.on => u32::MAX,
            1..=720 => 640,
            _ => 900,
        };
        // (The hotbar has to fit, too.)
        let least = if self.touch.on { 600 } else { 0 };
        let to = short.max(least).min(most);
        if short > 0 && short != to {
            let of = to as f64 / short as f64;
            size.width = (size.width as f64 * of).round() as u32;
            size.height = (size.height as f64 * of).round() as u32;
        }
        if size.width > 0 && glam::UVec2::new(size.width, size.height).as_vec2() != r.size() {
            r.resize(size);
        }
    }

    /// The mouse (or a finger in a menu) is at `at`.
    pub(super) fn point(&mut self, at: glam::Vec2) {
        self.inventory.cursor = Some(at);
        self.book.cursor = Some(at);
        self.menu.cursor = Some(at);
        self.menu.slide();
        self.plans.shelf.point(at);
        self.shaping.picker.cursor = Some(at);
        self.chat.moved(at);
        let size = self.renderer.as_ref().map(|r| r.size());
        if let Some(size) = size {
            self.set_panel(|p, state| {
                p.cursor = Some(at);
                p.drag(size, state)
            });
        }
    }

    /// A mouse button pressed or let go. True if that quits the game.
    pub(super) fn mouse(&mut self, pressed: bool, button: MouseButton) -> bool {
        let left = button == MouseButton::Left;
        let size = self.renderer.as_ref().map(|r| r.size());
        self.press(button.into(), pressed);
        if self.menu.is_open() {
            self.menu.shift = self.mods.shift;
            if !pressed {
                self.menu.release();
            } else if !self.touch.on && self.menu.take_button(button, self.mods) {
                self.tick();
            } else if left && let Some(a) = self.menu.click() {
                return self.menu_action(a);
            }
        } else if self.chat.is_typing() {
            if left {
                self.chat.click(pressed, self.mods.shift);
            }
        } else if self.plans.shelf.is_open() {
            if left {
                self.library_press(pressed);
            }
        } else if self.shaping.picker.is_open() {
            if left && pressed {
                self.picker_click();
            }
        } else if self.is_dead() && self.pointer_locked() {
            if pressed {
                self.get_up();
            }
        } else if self.panel.is_some() && left {
            if let Some(size) = size {
                self.set_panel(|p, state| {
                    if pressed {
                        p.press(size, state)
                    } else {
                        p.release();
                        None
                    }
                });
            }
        } else if !pressed {
            self.end(button.into());
        } else if self.book.is_open() && left {
            self.click_book();
        } else if self.inventory.is_open() && left {
            self.inventory_click();
        } else if left && !self.pointer_locked() {
            self.set_grab(true);
        } else if let Some(act) = self.keys().find(button.into(), self.mods) {
            if self.panel.is_none() {
                self.begin(act, false);
            } else if act == Act::Use {
                self.open_panel(None);
            }
        }
        false
    }

    /// Breaking (left), placing (right) or picking (middle), whatever key
    /// that's on: begun or ended.
    pub(super) fn hit(&mut self, button: MouseButton, pressed: bool) {
        if !pressed {
            self.tool_button(button, false);
            if button == MouseButton::Right {
                self.end_pull();
            }
            if self.held.is_some_and(|(b, _)| b == button) {
                self.held = None;
            }
            return;
        }
        let early = |t: Instant| t.elapsed() < ENTER_DELAY && !self.session.is_loaded();
        if self.entered.is_some_and(early) {
            return;
        }
        self.entered = None;
        if self.fly.gear.held().is_some() && button != MouseButton::Middle {
            self.tool_button(button, true);
            return;
        }
        if button == MouseButton::Right && self.begin_pull() {
            return;
        }
        self.click(button);
        self.mirror_one();
        if matches!(button, MouseButton::Left | MouseButton::Right) {
            self.held = Some((button, Instant::now() + REPEAT_DELAY));
        }
    }

    /// A key pressed or let go: for what's open, or else for playing. True
    /// if that quits the game.
    fn keyboard(&mut self, event: &KeyEvent) -> bool {
        let pressed = event.state == ElementState::Pressed;
        let code = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        // (Held, it's to leave a browser's fullscreen, not to pause and go
        // on over and over.)
        if event.repeat && code == Some(KeyCode::Escape) {
            return false;
        }
        if self.menu.is_asking() {
            if !event.repeat && self.menu.take_key(code, pressed, self.mods) {
                self.tick();
            }
            return false;
        }
        let on = code.map(On::from);
        if let Some(on) = on {
            self.press(on, pressed);
        }
        let act = on.and_then(|on| self.keys().find(on, self.mods));
        // (In a browser too: filled by its own F11 it wouldn't let us have
        // its keys. On a key that types it's only for playing.)
        if act == Some(Act::Fullscreen) && (!self.busy() || on.is_some_and(On::is_apart)) {
            if pressed && !event.repeat {
                self.menu.options.fullscreen = !self.menu.options.fullscreen;
                self.menu.options.save();
            }
            return false;
        }
        if self.menu.is_open() {
            return self.menu_key(event);
        }
        let (Some(code), Some(on)) = (code, on) else {
            return false;
        };
        self.keys_held.key(code, pressed);
        let fresh = pressed && !event.repeat;
        if self.panel.is_some() {
            if fresh && (act == Some(Act::Use) || code == KeyCode::Escape) {
                self.open_panel(None);
            } else if pressed {
                self.panel_key(code, event.repeat);
            }
        } else if self.plans.shelf.is_open() {
            let text = event.text.as_deref();
            if pressed {
                let closes = !event.repeat && act == Some(Act::Plans);
                self.library_key(typed_key(event), text, closes);
            }
        } else if self.shaping.picker.is_open() {
            if fresh {
                self.picker_key(code, act);
            }
        } else if self.chat.is_typing() {
            if pressed {
                self.chat_key(typed_key(event), event.text.as_deref());
            }
        } else if !pressed {
            self.end(on);
        } else if code == KeyCode::Escape {
            if self.book.is_open() {
                self.open_book(None);
            } else if self.inventory.is_open() {
                self.set_inventory(false);
            } else if self.leave_pull() {
                self.tick();
            } else if self.plans.placing.is_some() {
                self.stop_placing();
            } else if self.plans.marking.is_some() {
                self.stop_marking();
            } else {
                self.set_grab(false);
                self.fly.release_all();
                self.pause();
            }
        } else if let Some(act) = act {
            self.begin(act, event.repeat);
        }
        false
    }

    /// The key for `act` was pressed in the world or the inventory, or it's
    /// held and `repeat`s.
    pub(super) fn begin(&mut self, act: Act, repeat: bool) {
        let locked = self.pointer_locked();
        if repeat && !act.moves() && !act.nudges() {
            return;
        }
        match act {
            Act::Chat if locked => {
                self.chat.open();
                // The mouse is for the chat now, as in a menu.
                self.held = None;
                self.fly.release_all();
                self.set_grab(false);
            }
            Act::Players if locked => self.list_held = true,
            Act::Up if self.is_dead() => {
                if !repeat {
                    self.get_up();
                }
            }
            Act::Debug => self.debug = !self.debug,
            Act::View => self.view = self.view.next(),
            Act::Report => self.ask_report(false, String::new()),
            // The hotbar's keys still work there, the walking ones don't.
            Act::Make if self.book.is_open() || self.inventory.is_open() || locked => {
                self.turn_to(Page::Make);
            }
            Act::Goals if self.book.is_open() || self.inventory.is_open() || locked => {
                self.turn_to(Page::Goals);
            }
            Act::Inventory if self.book.is_open() => self.open_book(Some(Page::Bag)),
            _ if self.book.is_open() => {}
            Act::Inventory if self.inventory.is_open() => self.set_inventory(false),
            Act::Plans if self.inventory.is_open() => self.set_library(true),
            _ if self.inventory.is_open() => {
                if self.builder.act(act) {
                    self.tick();
                }
            }
            // (The dead do nothing.)
            _ if self.is_dead() => {}
            // With the pointer already free (after Escape, say).
            Act::Inventory if !locked => self.set_inventory(true),
            Act::Plans if !locked => self.set_library(true),
            _ if !locked => {}
            _ if self.plans_act(act) => {}
            Act::Break => self.hit(MouseButton::Left, true),
            Act::Place => self.hit(MouseButton::Right, true),
            Act::Pick => self.hit(MouseButton::Middle, true),
            _ => {
                if !self.fly.act(act, true) {
                    self.play(act);
                }
            }
        }
    }

    /// Keep what's held, whatever has the keys.
    fn press(&mut self, on: On, pressed: bool) {
        self.down.retain(|&o| o != on);
        if pressed {
            self.down.push(on);
        }
    }

    /// `on` was let go, and with it whatever it's held for.
    pub(super) fn end(&mut self, on: On) {
        for act in self.keys().all_on(on) {
            // (It goes on by another of its keys that's still held.)
            let on = |&o: &On| self.keys().find(o, self.mods) == Some(act);
            if self.down.iter().any(on) {
                continue;
            }
            match act {
                Act::Break => self.hit(MouseButton::Left, false),
                Act::Place => {
                    self.let_go_side();
                    self.hit(MouseButton::Right, false);
                }
                Act::Players => self.list_held = false,
                _ if act.moves() => {
                    self.fly.act(act, false);
                }
                _ => {}
            }
        }
    }

    /// A key in the menu. True if that quits the game.
    fn menu_key(&mut self, event: &KeyEvent) -> bool {
        if event.state != ElementState::Pressed {
            return false;
        }
        let text = event.text.as_deref();
        match self.menu.type_key(typed_key(event), text, self.mods) {
            Typed::NotOurs if self.mods.control => {}
            Typed::NotOurs => {
                let action = self.menu.key(&event.logical_key, text);
                return action.is_some_and(|a| self.menu_action(a));
            }
            Typed::Done => {}
            Typed::Copy(text) => self.clipboard.copy(text),
            Typed::Paste => self.clipboard.ask(),
        }
        false
    }

    /// A key while typing in the chat.
    fn chat_key(&mut self, code: Option<KeyCode>, text: Option<&str>) {
        use crate::ui::chat::Ask;
        match self.chat.key(code, text, self.mods) {
            Ask::Nothing => {}
            Ask::Copy(text) => self.clipboard.copy(text),
            Ask::Paste => self.clipboard.ask(),
            Ask::Send(line) => {
                self.set_grab(true);
                self.say(line);
            }
            Ask::Close => self.set_grab(true),
        }
    }

    /// Do what's done once at a press, other than getting about.
    pub(super) fn play(&mut self, act: Act) {
        match act {
            // (There's nothing for them to do but look.)
            _ if self.session.looks_on() && !matches!(act, Act::Flashlight | Act::Mute) => {}
            _ if self.fly.gear.rifle_action(act) => {}
            Act::Copy => self.copy(false),
            Act::Cut => self.copy(true),
            Act::Paste => self.paste(),
            Act::Undo => self.undo(false),
            Act::Redo => self.undo(true),
            Act::Use => {
                if !self.use_aimed() {
                    self.nothing_to_use();
                }
            }
            // (Or it's a key of what they drive.)
            Act::Inventory if self.drives_with(Act::Inventory) => {}
            Act::Inventory => self.set_inventory(true),
            Act::Settle => self.settle(),
            // (What they drive may have lamps that go by the same key.)
            Act::Flashlight if self.keys_held.bits() & self.keys_read() != 0 => {}
            Act::Flashlight => self.flick(),
            Act::Tip => {
                self.builder.tip(self.tip_axis());
                self.tick();
            }
            Act::Mute => {
                self.audio.muted = !self.audio.muted;
                let state = if self.audio.muted { "off" } else { "on" };
                self.chat.push(format!("sound {state}"));
            }
            _ => {
                if self.builder.act(act) {
                    self.tick();
                }
            }
        }
    }

    /// The wheel turned: through what's open, or along the hotbar.
    fn wheel(&mut self, delta: MouseScrollDelta) {
        let by = notches(delta);
        if self.chat.is_typing() {
            self.chat.wheel(by);
        } else if self.plans.shelf.is_open() {
            self.plans.shelf.scroll(by);
        } else if self.menu.is_open() {
            self.menu.scroll(by);
        } else if self.book.is_open() {
            self.wheel_book(by);
        } else if !self.busy() && self.fly.gear.rifle.aiming() {
            self.fly.gear.rifle.magnify(by);
        } else if (self.fly.sprinting() || self.session.looks_on()) && !self.inventory.is_open() {
            // Sprinting, the wheel says how fast to fly. (Without a hotbar, the
            // wheel alone.)
            self.fly.scroll(delta);
        } else if !(self.inventory.is_open() && self.inventory.wheel(by)) {
            self.wheel += by;
            let steps = self.wheel.trunc();
            self.wheel -= steps;
            if steps != 0.0 {
                if !self.shaping.layers(steps as i64) {
                    self.builder.scroll(steps as i32);
                }
                self.tick();
            }
        }
    }

    /// The window's no longer what's typed in.
    fn unfocused(&mut self) {
        self.held = None;
        self.list_held = false;
        self.keys_held.clear();
        self.down.clear();
        let was = self.grabbed;
        self.set_grab(false);
        self.fly.release_all();
        self.touch.let_go();
        // (Asking for text takes it too, by touch.)
        if was && !self.touch.on {
            self.pause();
        }
    }

    /// Here's what to draw with: begin.
    pub(super) fn show_with(&mut self, mut renderer: Renderer) {
        if let Some(window) = &self.window {
            renderer.resize(window.inner_size());
            window.request_redraw();
        }
        let mut parts = crate::avatar::parts();
        let (animals, theirs) = crate::animals::Animals::new(parts.len());
        parts.extend(theirs);
        self.animals = animals;
        let seed = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(1, |t| t.as_nanos() as u64);
        let (flocks, theirs) = crate::flocks::Flocks::new(parts.len(), seed);
        parts.extend(theirs);
        self.flocks = flocks;
        let (whales, theirs) = crate::whales::Whales::new(parts.len());
        parts.extend(theirs);
        self.whales = whales;
        let (sealife, theirs) = crate::sealife::SeaLife::new(parts.len());
        parts.extend(theirs);
        self.sealife = sealife;
        self.sealife.row = self.dev.sealife;
        self.tool_parts = parts.len();
        parts.extend(crate::tools::show::parts());
        debug_assert_eq!(parts.len(), self.tool_parts + crate::tools::show::given());
        parts.extend((0..crate::packs::PARTS).map(|_| Default::default()));
        self.packs.redraw();
        renderer.set_figure_parts(&parts);
        self.renderer = Some(renderer);
    }

    /// Wait till the next frame may start, if they're capped.
    fn cap_frames(&mut self) {
        // (A browser draws when it likes, and mustn't sleep.)
        if cfg!(target_arch = "wasm32") {
            return;
        }
        let limit = match self.menu.options.fps {
            0 => None,
            n => Some(Duration::from_secs_f64(1.0 / n as f64)),
        };
        if let Some(min) = self.dev.min_frame.or(limit) {
            let next = self.frame_due.map_or(Instant::now(), |d| d + min);
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
            // Don't try to catch up after a slow frame.
            self.frame_due = Some(next.max(now));
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // Only create the window once; `resumed` can fire again on some platforms.
        let Some(proxy) = self.proxy.take() else {
            return;
        };

        let attrs = Window::default_attributes().with_title(brickstead_common::GAME_NAME);
        #[cfg(target_arch = "wasm32")]
        let attrs = {
            use winit::platform::web::WindowAttributesExtWebSys;
            attrs.with_append(true)
        };

        #[cfg(not(target_arch = "wasm32"))]
        let attrs = match self.dev.hidden {
            Some((w, h)) => attrs
                .with_visible(false)
                .with_decorations(false)
                .with_inner_size(winit::dpi::PhysicalSize::new(w, h)),
            None => attrs,
        };
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create window"),
        );
        self.window = Some(window.clone());
        #[cfg(target_arch = "wasm32")]
        crate::web::page::ask_before_closing();

        let display = event_loop.owned_display_handle();
        let hdr = self.dev.hdr.or_else(crate::worlds::hdr);
        #[cfg(not(target_arch = "wasm32"))]
        self.load(window, display, hdr, proxy);
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::page::doing("Starting…");
            wasm_bindgen_futures::spawn_local(async move {
                match Renderer::new(window, display, hdr).await {
                    // Fails only if the event loop already exited.
                    Ok(r) => drop(proxy.send_event(UserEvent::RendererReady(r))),
                    Err(err) => {
                        log::error!("failed to initialise renderer: {err:?}");
                        show_page_error("Brickstead needs a browser with WebGPU.");
                    }
                }
            });
        }
    }

    /// While nobody sees the window nothing's drawn, but what the server says is
    /// heard all the same: it would pile up, here and then there, till it's
    /// taken for gone.
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        let unseen = |last: Instant| last.elapsed() >= UNSEEN;
        if matches!(cause, StartCause::ResumeTimeReached { .. })
            && self.last_frame.is_some_and(unseen)
            && !self.lost
        {
            self.hear_server();
            if let Some(renderer) = &self.renderer {
                renderer.hand_over();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let wake = ControlFlow::WaitUntil(Instant::now() + UNSEEN);
        event_loop.set_control_flow(wake);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            #[cfg(target_arch = "wasm32")]
            UserEvent::RendererReady(renderer) => self.show_with(renderer),
            #[cfg(not(target_arch = "wasm32"))]
            UserEvent::Loaded => self.load_on(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Any of these lets a browser play sound, some only while they're
        // being told of. (A finger only counts as it lifts.)
        #[cfg(target_arch = "wasm32")]
        match event {
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::Touch(_) => self.audio.wake(),
            WindowEvent::Occluded(hidden) => self.audio.hide(hidden),
            _ => {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.loading.is_some() {
            self.while_loading(event_loop, &event);
            return;
        }
        let quit = match event {
            WindowEvent::CloseRequested => true,
            WindowEvent::Resized(size) => {
                if size.width > 0 {
                    self.fit();
                }
                false
            }
            WindowEvent::ModifiersChanged(mods) => {
                let held = mods.state();
                self.mods = crate::ui::edit::Mods {
                    // (Or Command, on a Mac. With Alt it's AltGr, which types.)
                    control: (held.control_key() && !held.alt_key()) || held.super_key(),
                    shift: held.shift_key(),
                };
                false
            }
            WindowEvent::KeyboardInput { event, .. } => self.keyboard(&event),
            WindowEvent::CursorMoved { position, .. } => {
                let at = self.on_screen(position);
                self.point(at);
                false
            }
            WindowEvent::CursorLeft { .. } => {
                self.inventory.cursor = None;
                self.book.cursor = None;
                self.menu.cursor = None;
                self.plans.shelf.cursor = None;
                false
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed && std::mem::take(&mut self.touch.on) {
                    // Someone's got a mouse after all: it's caught anew.
                    self.touch.let_go();
                    self.grabbed = false;
                }
                self.mouse(state == ElementState::Pressed, button)
            }
            WindowEvent::Touch(touch) => self.touched(touch),
            // (Not in Wayland, where the window isn't told. In a browser the
            // page hears it: `files.rs`.)
            #[cfg(not(target_arch = "wasm32"))]
            WindowEvent::DroppedFile(path) => {
                self.plans.files.dropped(path);
                false
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.wheel(delta);
                false
            }
            WindowEvent::Focused(false) => {
                self.unfocused();
                false
            }
            WindowEvent::RedrawRequested => {
                let quit = self.frame();
                self.cap_frames();
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
                quit
            }
            _ => false,
        };
        if quit {
            event_loop.exit();
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.pointer_locked()
        {
            self.fly.mouse_motion(&mut self.camera, dx, dy);
        }
    }
}

/// Replace the page with a message, for errors the game can't run past.
#[cfg(target_arch = "wasm32")]
pub(super) fn show_page_error(text: &str) {
    if let Some(body) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.body())
    {
        body.set_inner_html("");
        let _ = body.set_attribute(
            "style",
            "color:#eee;font:16px sans-serif;display:flex;align-items:center;justify-content:center",
        );
        body.set_text_content(Some(text));
    }
}
