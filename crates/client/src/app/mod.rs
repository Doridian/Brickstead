//! The game itself: the window, and what goes on in it from frame to frame.
//!
//! `App` holds it all; what it does is split by what it's about.

use std::collections::HashMap;
use std::sync::Arc;

use brickstead_common::cable::{Cable, CableKind};
use brickstead_common::orientation::Dir;
use brickstead_common::world::Brick;
use glam::DVec3;
use web_time::Instant;
use winit::event::MouseButton;
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

mod act;
mod aim;
mod angling;
mod book;
mod cabling;
mod copy;
mod dark;
pub(crate) mod dev;
mod fights;
mod fingers;
mod frame;
mod goals;
mod hud;
mod library;
#[cfg(not(target_arch = "wasm32"))]
mod loading;
mod marking;
mod open;
mod placing;
mod play;
mod preview;
mod rejoin;
mod report;
mod shaping;
mod start;
mod survive;
#[cfg(test)]
mod tests;
mod updating;
mod wilds;
mod window;
mod works;

pub use start::run;

use crate::avatar::Figure;
use crate::build::Builder;
use crate::camera::{Camera, FlyController};
use crate::renderer::Renderer;
use crate::session::Session;
use crate::terrain::TerrainEvent;
use crate::tools::Tool;
use aim::View;
use cabling::Exits;

/// The player's own among the figures.
const OWN_FIGURE: u32 = u32::MAX;

/// Events sent to the event loop from outside it.
pub enum UserEvent {
    /// Async renderer setup finished (needed because wasm can't block on it).
    #[cfg(target_arch = "wasm32")]
    RendererReady(Renderer),
    /// Another stage of `App::loading` is over.
    #[cfg(not(target_arch = "wasm32"))]
    Loaded,
}

struct App {
    /// The menu showing, if any.
    menu: crate::ui::menu::Menu,
    /// Wheel turned but not yet a whole notch.
    wheel: f32,
    /// The connection to the server was lost: back to the menu.
    lost: bool,
    /// The server joined, and joining it again after it went.
    joined: Option<rejoin::Joined>,
    rejoin: Option<rejoin::Rejoin>,
    /// The world of one's own played last.
    own: Option<crate::worlds::WorldInfo>,
    updating: updating::Updating,
    proxy: Option<EventLoopProxy<UserEvent>>,
    window: Option<Arc<Window>>,
    /// Getting the renderer ready, till it is.
    #[cfg(not(target_arch = "wasm32"))]
    loading: Option<crate::renderer::Loading>,
    renderer: Option<Renderer>,
    /// What's to be drawn of the world, till there's a renderer.
    early: Vec<TerrainEvent>,
    session: Session,
    title: TitleStats,
    camera: Camera,
    fly: FlyController,
    builder: Builder,
    /// Our own edits, for undoing and redoing.
    history: crate::build::History,
    shaping: shaping::Shaping,
    chat: crate::ui::chat::Chat,
    /// Whether it was said how a door's opened.
    told_of_doors: bool,
    told_of_pumps: bool,
    /// And how what one drives is seen from outside.
    told_of_views: bool,
    #[cfg(not(target_arch = "wasm32"))]
    backdrop_since: Instant,
    /// What was last asked of the window.
    fullscreen_set: Option<bool>,
    /// The library, and what's being set down, marked and built of it.
    plans: library::Plans,
    clipboard: crate::ui::clipboard::Clipboard,
    mods: crate::ui::edit::Mods,
    survive: survive::Survive,
    wilds: wilds::Wilds,
    particles: crate::particles::Particles,
    fights: fights::Fights,
    /// What the server's packs add, and what that's fired.
    packs: crate::packs::Packs,
    bolts: crate::bolts::Bolts,
    audio: crate::sound::Audio,
    /// Rings on the water, where wading started its last one, and where
    /// each construct last made one.
    ripples: crate::water::Ripples,
    /// Wakes and splashes round the camera.
    wakes: crate::water::Wakes,
    /// The rivers' current round the camera.
    currents: crate::water::Currents,
    waded: Option<DVec3>,
    construct_ripples: HashMap<u32, DVec3>,
    /// Fingers on the screen, and since when one's held Turn.
    touch: crate::input::touch::Touch,
    turning: Option<Instant>,
    /// How many columns off we've asked this server for.
    reach_said: Option<i32>,
    /// A mouse button held down to break or place again, and when next.
    held: Option<(MouseButton, Instant)>,
    /// When the world being played was entered, till it takes clicks.
    entered: Option<Instant>,
    /// While driving: the vehicle's heading last frame (to turn the view
    /// with it) and the controls last sent.
    ride_yaw: Option<f64>,
    /// The slots last meshed for the hotbar.
    hotbar_shown: Option<Vec<crate::build::Slot>>,
    /// The creative inventory; what icons over a panel were
    /// last meshed for is in `icons_shown`.
    inventory: crate::ui::inventory::Inventory,
    /// The settings of a brick, while they're open.
    panel: Option<crate::ui::settings::Panel>,
    /// The player list's key is held.
    pub(super) list_held: bool,
    /// The keys key sensors read that are held.
    keys_held: crate::input::keys::Held,
    /// Every key and button that's down.
    down: Vec<crate::input::bindings::On>,
    /// Whether they've been told that using isn't the inventory's key.
    told_inventory: bool,
    /// Gamepads, for key sensors too.
    pads: crate::input::gamepad::Pads,
    /// Which of its buttons were down last frame, on foot.
    pad_keys: u64,
    /// How everyone stands, the player too (`OWN_FIGURE`).
    figures: HashMap<u32, Figure>,
    /// The animals near by, and the one that's looked at, within reach.
    animals: crate::animals::Animals,
    /// Birds passing over.
    flocks: crate::flocks::Flocks,
    whales: crate::whales::Whales,
    sealife: crate::sealife::SeaLife,
    /// What's heard of the land about.
    soundscape: crate::soundscape::Soundscape,
    /// Seconds until mooring ropes' surroundings are looked at again.
    posts_in: f32,
    /// Where the tools' meshes start among the figures' parts, and the
    /// tools whose use has been told.
    tool_parts: usize,
    tools_known: Vec<Tool>,
    /// Whether they've been told how to get about where nothing falls.
    drift_told: bool,
    aimed_animal: Option<brickstead_common::fauna::Who>,
    aimed_sea: Option<crate::sealife::Aimed>,
    /// The one of the sea they hold on to.
    holds_on: Option<crate::sealife::Aimed>,
    /// How much daylight there is about the eye, easing.
    eye_open: Option<f32>,
    /// How wet the floors are drawn (`damp.rs`), eased.
    damp: f32,
    icons_shown: Option<book::Icons>,
    /// The pages beside the bag, and what can be made there.
    book: crate::ui::book::Book,
    makes: Option<crate::ui::making::Makes>,
    goals: goals::Goals,
    /// What the pilot holds, as the server was last told.
    driven: brickstead_common::power::Input,
    /// Whether the debug overlay (F3) shows.
    debug: bool,
    view: View,

    /// The spawn point the camera was placed relative to.
    spawn: DVec3,
    weather: crate::weather::WeatherState,
    /// When the game started, for the clouds' drift.
    started: Instant,
    /// The brick the placement preview shows.
    ghost: Option<Brick>,
    /// The cable it shows instead, while one's being strung.
    ghost_cable: Option<Cable>,
    /// Where a cable being strung starts (§5.4): the first connector's
    /// exit, which way, and the kind of cable.
    cable_start: Option<(Exits, CableKind)>,
    /// The axis tipping was about when the ghost was last shown, and where
    /// the gizmo's keys are.
    ghost_tip: Dir,
    gizmo_keys: Vec<(DVec3, String)>,
    last_frame: Option<Instant>,
    /// Whether the pointer is locked for mouse look.
    grabbed: bool,
    /// What the server was last told the player keeps (`Kept`), and when.
    kept_sent: Option<(brickstead_common::protocol::Kept, Instant)>,
    dev: dev::Dev,
    times: brickstead_common::times::Steps,
    report_said: report::Said,
    /// What the report being written is of.
    reporting: Option<report::Seen>,
    /// Whether there's been anything to see yet.
    shown: bool,
    /// When the last capped frame was due.
    frame_due: Option<Instant>,
}

impl App {
    /// Which key does what.
    fn keys(&self) -> &crate::input::bindings::Bindings {
        &self.menu.options.keys
    }
}

/// Frame counter for the stats shown in the window title.
#[derive(Default)]
struct TitleStats {
    frames: u32,
    since: Option<Instant>,
    /// Frames a second, over the last whole second.
    fps: f64,
}
