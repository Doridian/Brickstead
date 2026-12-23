use std::collections::HashMap;
use std::sync::Arc;

use glam::DVec3;
use std::time::Duration;

use superbrick_common::shape::ShapeRegistry;
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use superbrick_common::cable::{self, Cable, CableKind};
use superbrick_common::orientation::Dir;
use superbrick_common::protocol::{EditOp, WireBrick};
use superbrick_common::world::{Brick, World};

use crate::avatar::{Figure, Stance};
use crate::build::Builder;
use crate::camera::{Camera, FlyController};
use crate::mesh::mesh_section;
use crate::renderer::Renderer;
use crate::session::Session;
use crate::terrain::{Terrain, TerrainEvent};
use crate::tools::Tool;

/// Clicks do nothing in a world just entered till it has loaded, or for
/// this long: a double click on it in the list enters with the first, and
/// shouldn't break a brick with the second (which may come late, as loading
/// keeps the browser busy).
const ENTER_DELAY: Duration = Duration::from_secs(5);
/// World seed until there is a server to ask.
/// The singleplayer world, unless `SUPERBRICK_SEED` (natively) or
/// `?seed=` (in the browser) picks another.
/// Holding a mouse button breaks or places again after `REPEAT_DELAY`,
/// then every `REPEAT_EVERY`.
const REPEAT_DELAY: Duration = Duration::from_millis(350);
/// The window's size in pixels. In a browser it's worked out as where
/// touches are is: winit's own can leave out how dense the screen is.
fn window_size(w: &Window) -> winit::dpi::PhysicalSize<u32> {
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

/// How far a finger drags a list for each row it goes on (pixels drawn).
const ROW_DRAG: f32 = 30.0;
const REPEAT_EVERY: Duration = Duration::from_millis(200);
/// How high a seated driver's eye is above the seat.
const SEATED_EYE: f64 = 30.0;

/// Where the view is from (F5 goes round them): the player's eye, behind
/// them, or in front looking back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    First,
    Behind,
    Front,
}

impl View {
    fn next(self) -> Self {
        match self {
            View::First => View::Behind,
            View::Behind => View::Front,
            View::Front => View::First,
        }
    }
}

/// How far behind (or in front of) the eye an outside view is, on foot and
/// driving; how far over the right shoulder and up it sits (so the
/// player's own head isn't in front of the crosshair); and how far short
/// of anything in the way it stops.
const VIEW_BACK: f64 = 110.0;
const VIEW_BACK_DRIVING: f64 = 260.0;
const VIEW_SHOULDER: f64 = 18.0;
const VIEW_UP: f64 = 10.0;
const VIEW_CLEAR: f64 = 6.0;
/// Nearer the eye than this, the player's own figure isn't drawn: the view
/// would be inside it.
const VIEW_IN_FIGURE: f64 = 14.0;
const VIEW_HIDE_FIGURE: f64 = 30.0;

/// One brick of `shape` in `colour`, meshed on its own for the hotbar, with
/// the middle and size of its bounds in the mesh's frame.
fn hotbar_brick(
    reg: &ShapeRegistry,
    shape: superbrick_common::shape::ShapeId,
    colour: u16,
) -> Option<(crate::mesh::SectionMesh, glam::Vec3, glam::Vec3)> {
    let bounds = reg.get(shape)?.bounds;
    let pos = glam::I64Vec3::splat(100);
    let mut world = World::new();
    world
        .place(
            reg,
            Brick {
                kind: superbrick_common::shape::BrickKind {
                    shape,
                    colour: superbrick_common::shape::Colour(colour),
                },
                pos,
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            },
        )
        .ok()?;
    let mesh = mesh_section(
        reg,
        &world,
        superbrick_common::lattice::SectionPos(Default::default()),
    );
    let (min, max) = (bounds.min.as_vec3(), bounds.max.as_vec3());
    Some((mesh, pos.as_vec3() + (min + max) / 2.0, max - min))
}
/// The inventory, closed; dev aid: SUPERBRICK_INVENTORY=1 opens it (for
/// screenshots), or =x,y opens it with the pointer at that pixel.
fn dev_inventory() -> crate::inventory::Inventory {
    #[allow(unused_mut)]
    let mut inv = crate::inventory::Inventory::default();
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(v) = std::env::var("SUPERBRICK_INVENTORY") {
        inv.set_open(true);
        let xy: Vec<f32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if let [x, y] = xy[..] {
            inv.cursor = Some(glam::Vec2::new(x, y));
        }
    }
    inv
}

/// Distance (units) between the ripples a wader or a moving construct
/// leaves.
const WADE_STEP: f64 = 30.0;
/// How far above a player's eye their name tag floats, in units.
const LABEL_ABOVE_EYE: f64 = 20.0;
/// The player's own among the figures.
const OWN_FIGURE: u32 = u32::MAX;
const DEFAULT_SEED: u64 = 1;
/// The world behind the menus: which, from how high over its spawn point
/// (units), and how fast the view turns (radians a second).
#[cfg(not(target_arch = "wasm32"))]
const BACKDROP_SEED: u64 = 55;
#[cfg(not(target_arch = "wasm32"))]
const BACKDROP_HEIGHT: f64 = 450.0;
#[cfg(not(target_arch = "wasm32"))]
const BACKDROP_TURN: f64 = 0.02;

/// The world a dev run asks for at once (`SUPERBRICK_SEED`, or any
/// scripted screenshot; `?seed=` in the browser), skipping the menu:
/// the folder `seed-<n>`.
fn dev_world() -> Option<crate::worlds::WorldInfo> {
    #[cfg(not(target_arch = "wasm32"))]
    let asked = {
        // A menu asked for is shown alone, but pausing is over a world.
        let menu = std::env::var("SUPERBRICK_MENU").ok();
        (std::env::var_os("SUPERBRICK_SEED").is_some()
            || std::env::var_os("SUPERBRICK_SCREENSHOT").is_some())
            && menu.as_deref().is_none_or(|m| m == "pause")
    };
    #[cfg(target_arch = "wasm32")]
    let asked = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|s| s.contains("seed="));
    if !asked {
        return None;
    }
    let seed = seed();
    let id = format!("seed-{seed}");
    #[cfg(not(target_arch = "wasm32"))]
    let meta =
        std::fs::read_to_string(crate::worlds::root().join(&id).join(crate::worlds::META)).ok();
    #[cfg(target_arch = "wasm32")]
    let meta: Option<String> = None;
    // (One that isn't saved yet has no name.)
    let meta = meta.unwrap_or_else(|| crate::worlds::meta("", seed));
    crate::worlds::parse(&id, Some(&meta))
}

/// The seed a dev run asks for.
fn seed() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    let chosen = std::env::var("SUPERBRICK_SEED").ok();
    #[cfg(target_arch = "wasm32")]
    let chosen = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|s| web_sys::UrlSearchParams::new_with_str(&s).ok())
        .and_then(|p| p.get("seed"));
    match chosen.map(|s| s.trim().parse()) {
        Some(Ok(seed)) => seed,
        Some(Err(_)) => {
            log::warn!("the seed must be a whole number: playing seed {DEFAULT_SEED}");
            DEFAULT_SEED
        }
        None => DEFAULT_SEED,
    }
}
/// Spawn height above the terrain surface, in units (about 2 m).
/// Longest frame step fed to movement, so a stall doesn't teleport the camera.
const MAX_DT: f32 = 0.1;

/// Events sent to the event loop from outside it.
pub enum UserEvent {
    /// Async renderer setup finished (needed because wasm can't block on it).
    RendererReady(Renderer),
}

pub fn run() -> anyhow::Result<()> {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    // Start where singleplayer would spawn; the camera moves by however far
    // the server's spawn turns out to be from that, when it arrives.
    let world = dev_world();
    let seed = world.as_ref().map_or(DEFAULT_SEED, |w| w.seed);
    let ground_y =
        superbrick_worldgen::WorldGen::new(seed, &ShapeRegistry::builtin()).surface_height(0, 0);
    let spawn = DVec3::new(
        0.0,
        (ground_y + superbrick_server::SPAWN_HEIGHT) as f64,
        0.0,
    );
    #[allow(unused_mut)]
    let mut camera = Camera::new(spawn);
    // Dev aid: SUPERBRICK_CAMERA="dx,dy,dz,yaw,pitch" (units relative to
    // spawn, degrees).
    #[allow(unused_mut)]
    let mut pinned = false;
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(spec) = std::env::var("SUPERBRICK_CAMERA") {
        // "@x,y,z,yaw,pitch": absolute, as `/report` writes it, and kept
        // there whatever spawn the server sends.
        let spec = match spec.strip_prefix('@') {
            Some(rest) => {
                pinned = true;
                rest.to_owned()
            }
            None => spec,
        };
        let v: Vec<f64> = spec
            .split(',')
            .map(|x| x.trim().parse())
            .collect::<Result<_, _>>()?;
        anyhow::ensure!(v.len() == 5, "SUPERBRICK_CAMERA needs 5 numbers");
        if pinned {
            camera.pos = DVec3::new(v[0], v[1], v[2]);
        } else {
            camera.pos += DVec3::new(v[0], v[1], v[2]);
        }
        camera.yaw = (v[3] as f32).to_radians();
        camera.pitch = (v[4] as f32).to_radians();
    }
    // SUPERBRICK_CONNECT=https://host:port joins a server instead; with
    // SUPERBRICK_CERT_HASH only if it has that certificate.
    // Otherwise, a world asked for, or the main menu.
    #[cfg(not(target_arch = "wasm32"))]
    let session = match std::env::var("SUPERBRICK_CONNECT") {
        Ok(url) => {
            let cert = std::env::var("SUPERBRICK_CERT_HASH").ok();
            let cert = cert.map(|h| superbrick_server::net::parse_hash(&h));
            Session::connect(&url, None, cert.transpose()?)?
        }
        Err(_) => world
            .as_ref()
            .map_or_else(Session::idle, Session::singleplayer),
    };
    // In the browser, ?connect=https://host:port&hash=<hex> joins a server.
    #[cfg(target_arch = "wasm32")]
    let session = {
        let params = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .and_then(|s| web_sys::UrlSearchParams::new_with_str(&s).ok());
        let param = |k: &str| params.as_ref().and_then(|p| p.get(k));
        match param("connect") {
            Some(url) => {
                let hash = param("hash").and_then(|h| superbrick_common::auth::unhex(&h));
                Session::connect(&url, None, hash)
            }
            None => world
                .as_ref()
                .map_or_else(Session::idle, Session::singleplayer),
        }
    };
    #[allow(unused_mut)]
    let mut menu = if session.is_playing() {
        crate::menu::Menu::closed()
    } else {
        crate::menu::Menu::new()
    };
    // Dev aid: SUPERBRICK_MENU=main|worlds|servers|public|join|account|pause (?menu= in the
    // browser) opens that menu, for screenshots.
    #[cfg(not(target_arch = "wasm32"))]
    let asked = std::env::var("SUPERBRICK_MENU").ok();
    #[cfg(target_arch = "wasm32")]
    let asked = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|q| {
            q.trim_start_matches('?')
                .split('&')
                .find_map(|kv| kv.strip_prefix("menu=").map(str::to_string))
        });
    if let Some(m) = asked {
        use crate::menu::Screen;
        menu.show(match m.as_str() {
            "worlds" => Screen::Worlds,
            "servers" => Screen::Servers { public: false },
            "public" => Screen::Servers { public: true },
            "account" => Screen::account(),
            "settings" => Screen::Settings(Box::new(Screen::Main)),
            "join" => Screen::Join {
                address: "example.org:4433".into(),
                hash: String::new(),
            },
            "pause" => Screen::Pause,
            _ => Screen::Main,
        });
    }
    // Dev runs that take a screenshot (or ask) stay quiet.
    #[cfg(not(target_arch = "wasm32"))]
    let muted = std::env::var_os("SUPERBRICK_MUTE").is_some()
        || std::env::var_os("SUPERBRICK_SCREENSHOT").is_some();
    #[cfg(target_arch = "wasm32")]
    let muted = false;
    let app = App {
        audio: crate::sound::Audio::new(muted),
        menu,
        menu_drawn: false,
        wheel: 0.0,
        lost: false,
        ripples: Default::default(),
        wakes: Default::default(),
        currents: Default::default(),
        waded: None,
        construct_ripples: Default::default(),
        proxy: Some(event_loop.create_proxy()),
        window: None,
        renderer: None,
        early: Vec::new(),
        session,
        spawn,
        weather: crate::weather::WeatherState::new(seed),
        started: Instant::now(),
        title: TitleStats::default(),
        camera,
        #[cfg(not(target_arch = "wasm32"))]
        screenshot: std::env::var_os("SUPERBRICK_SCREENSHOT").map(Into::into),
        #[cfg(not(target_arch = "wasm32"))]
        report_note: None,
        pinned,
        #[cfg(not(target_arch = "wasm32"))]
        wait_until: None,
        #[cfg(not(target_arch = "wasm32"))]
        min_frame: std::env::var("SUPERBRICK_FPS")
            .ok()
            .and_then(|f| f.parse::<f64>().ok())
            .filter(|&f| f > 0.0)
            .map(|f| Duration::from_secs_f64(1.0 / f)),
        #[cfg(not(target_arch = "wasm32"))]
        frame_due: None,
        #[cfg(not(target_arch = "wasm32"))]
        actions: std::env::var("SUPERBRICK_ACTIONS")
            .map(|a| {
                a.split(',')
                    .map(|s| match s.trim() {
                        // Chat text keeps its case.
                        s if s.starts_with("T=")
                            || s.starts_with("V=")
                            || s.starts_with("K=")
                            || s.starts_with("H=")
                            || s.starts_with("TOOL=") =>
                        {
                            s.to_string()
                        }
                        s => s.to_uppercase(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        fly: FlyController::default(),
        kept_sent: None,
        builder: Builder::new(&ShapeRegistry::builtin()),
        history: crate::build::History::default(),
        chat: crate::chat::Chat::default(),
        chat_drawn: false,
        #[cfg(not(target_arch = "wasm32"))]
        backdrop_since: Instant::now(),
        #[cfg(not(target_arch = "wasm32"))]
        fullscreen_set: None,
        clipboard: Default::default(),
        mods: Default::default(),
        particles: Default::default(),
        held: None,
        touch: crate::touch::Touch::new(),
        turning: None,
        reach_said: None,
        entered: None,
        ride_yaw: None,
        hotbar_shown: None,
        inventory: dev_inventory(),
        key_panel: None,
        settings_panel: None,
        panel_drawn: false,
        keys_held: Default::default(),
        dev_keys: 0,
        #[cfg(not(target_arch = "wasm32"))]
        dev_keys_until: None,
        pads: crate::gamepad::Pads::new(),
        pad_keys: 0,
        figures: HashMap::new(),
        animals: Default::default(),
        flocks: Default::default(),
        soundscape: Default::default(),
        posts_in: 0.0,
        tool_parts: 0,
        tools_known: Vec::new(),
        aimed_animal: None,
        icons_shown: None,
        driven: Default::default(),
        debug: false,
        view: View::First,

        ghost: None,
        ghost_cable: None,
        cable_start: None,
        ghost_tip: Dir::PosX,
        gizmo_keys: Vec::new(),
        last_frame: None,
        grabbed: false,
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        event_loop.run_app(&mut app)?;
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
    }
    Ok(())
}

/// Where a connector's cables can leave it, and which way (§5.4).
type Exits = Vec<(glam::I64Vec3, Dir)>;

struct App {
    /// The menu showing, if any, and whether its rectangles are up.
    menu: crate::menu::Menu,
    menu_drawn: bool,
    /// Wheel turned but not yet a whole notch.
    wheel: f32,
    /// The connection to the server was lost: back to the menu.
    lost: bool,
    proxy: Option<EventLoopProxy<UserEvent>>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// What's to be drawn of the world, till there's a renderer.
    early: Vec<TerrainEvent>,
    session: Session,
    title: TitleStats,
    camera: Camera,
    fly: FlyController,
    builder: Builder,
    /// Our own edits, for Z (undo) and Y (redo).
    history: crate::build::History,
    chat: crate::chat::Chat,
    /// Whether the open chat's rectangles are up.
    chat_drawn: bool,
    #[cfg(not(target_arch = "wasm32"))]
    backdrop_since: Instant,
    /// What was last asked of the window.
    #[cfg(not(target_arch = "wasm32"))]
    fullscreen_set: Option<bool>,
    clipboard: crate::clipboard::Clipboard,
    mods: crate::chat::Mods,
    particles: crate::particles::Particles,
    audio: crate::sound::Audio,
    /// Rings on the water, where wading started its last one, and where
    /// each construct last made one.
    ripples: crate::water::Ripples,
    /// Wakes and splashes round the camera.
    wakes: crate::water::Wakes,
    /// The rivers' current round the camera.
    currents: crate::water::Currents,
    waded: Option<DVec3>,
    construct_ripples: std::collections::HashMap<u32, DVec3>,
    /// Fingers on the screen, and since when one's held Turn.
    touch: crate::touch::Touch,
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
    /// The creative inventory (E), and the colour its icons were last
    /// meshed in, while they're shown.
    inventory: crate::inventory::Inventory,
    /// A key sensor's settings, while they're open.
    key_panel: Option<crate::keypanel::KeyPanel>,
    /// A motor's settings, while they're open.
    settings_panel: Option<crate::settings::SettingsPanel>,
    /// Whether a settings panel was drawn last frame (to clear it once
    /// shut).
    panel_drawn: bool,
    /// The keys key sensors read that are held.
    keys_held: crate::keys::Held,
    /// Dev aid: keys held for driving by `SUPERBRICK_ACTIONS` (`H=key`).
    dev_keys: u64,
    #[cfg(not(target_arch = "wasm32"))]
    dev_keys_until: Option<Instant>,
    /// Gamepads, for key sensors too.
    pads: crate::gamepad::Pads,
    /// Which of its buttons were down last frame, on foot.
    pad_keys: u64,
    /// How everyone stands, the player too (`OWN_FIGURE`).
    figures: HashMap<u32, Figure>,
    /// The animals near by, and the one that's looked at, within reach.
    animals: crate::animals::Animals,
    /// Birds passing over.
    flocks: crate::flocks::Flocks,
    /// What's heard of the land about.
    soundscape: crate::soundscape::Soundscape,
    /// Seconds until mooring ropes' surroundings are looked at again.
    posts_in: f32,
    /// Where the tools' meshes start among the figures' parts, and the
    /// tools whose use has been told.
    tool_parts: usize,
    tools_known: Vec<Tool>,
    aimed_animal: Option<u16>,
    icons_shown: Option<u16>,
    /// What the pilot holds, as the server was last told.
    driven: superbrick_common::power::Input,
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
    /// The axis V tipped about when the ghost was last shown, and where
    /// the gizmo's keys are.
    ghost_tip: Dir,
    gizmo_keys: Vec<(DVec3, char)>,
    last_frame: Option<Instant>,
    /// Whether the pointer is locked for mouse look.
    grabbed: bool,
    /// What the server was last told the player keeps (`Kept`), and when.
    kept_sent: Option<(superbrick_common::protocol::Kept, Instant)>,
    #[cfg(not(target_arch = "wasm32"))]
    screenshot: Option<std::path::PathBuf>,
    /// The camera was put somewhere absolute (`SUPERBRICK_CAMERA="@..."`):
    /// the spawn the server sends doesn't move it.
    pinned: bool,
    /// A report just saved, to say so once its screenshot is taken.
    #[cfg(not(target_arch = "wasm32"))]
    report_note: Option<String>,
    /// Scripted actions pause until then.
    #[cfg(not(target_arch = "wasm32"))]
    wait_until: Option<Instant>,
    /// Shortest time between frames, from SUPERBRICK_FPS, and when the
    /// last capped frame was due.
    #[cfg(not(target_arch = "wasm32"))]
    min_frame: Option<Duration>,
    #[cfg(not(target_arch = "wasm32"))]
    frame_due: Option<Instant>,
    #[cfg(not(target_arch = "wasm32"))]
    actions: std::collections::VecDeque<String>,
}

impl App {
    /// Do what the menu asks. Returns true to quit.
    fn menu_action(&mut self, action: crate::menu::Action) -> bool {
        use crate::menu::{Action, Screen};
        self.audio.play(crate::sound::Sound::Tick, 1.0);
        match action {
            Action::Play(world) => {
                log::info!("playing {} ({})", world.name, world.id);
                self.start(Session::singleplayer(&world), Some(world.seed));
            }
            Action::Join { address, key, cert } => {
                let url = crate::worlds::server_url(&address);
                #[cfg(not(target_arch = "wasm32"))]
                match Session::connect(&url, key, cert) {
                    Ok(session) => self.start(session, None),
                    Err(err) => self.menu.show(Screen::Message(
                        format!("Couldn't join {address}: {err:#}"),
                        Box::new(Screen::Servers { public: false }),
                    )),
                }
                #[cfg(target_arch = "wasm32")]
                self.start(Session::connect(&url, key, cert), None);
            }
            Action::Resume => {
                self.menu.close();
                self.set_grab(true);
            }
            Action::Leave => {
                self.leave_world();
                self.menu.show(Screen::Main);
            }
            Action::Quit => return true,
            Action::OpenLan =>
            {
                #[cfg(not(target_arch = "wasm32"))]
                match self.session.open_to_lan() {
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

    /// Play `session` (a world with `seed`, if known), leaving any other.
    fn start(&mut self, session: Session, seed: Option<u64>) {
        self.entered = Some(Instant::now());
        // The old one goes first, saving as it does.
        self.session = Session::idle();
        self.reset_world();
        self.session = session;
        self.weather = crate::weather::WeatherState::new(seed.unwrap_or(DEFAULT_SEED));
        self.menu.close();
        self.set_grab(true);
    }

    /// Leave the game for the menus: the world saves as its server stops.
    fn leave_world(&mut self) {
        self.chat.close();
        self.send_kept(true);
        self.session = Session::idle();
        self.reset_world();
        self.set_grab(false);
    }

    /// Tell the server what the player keeps (`Kept`) if it changed: at
    /// most once a second, or now when `now`.
    fn send_kept(&mut self, now: bool) {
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
        let kept = superbrick_common::protocol::Kept {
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
    fn reset_world(&mut self) {
        self.animals.clear();
        self.flocks.clear();
        self.early.clear();
        if let Some(r) = &mut self.renderer {
            r.clear_world();
        }
        // High in an empty sky, until a server says where to be.
        let at = DVec3::new(0.0, 2000.0, 0.0);
        self.camera = Camera::new(at);
        self.spawn = at;
        self.history = Default::default();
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
        self.inventory.set_open(false);
        self.icons_shown = None;
        self.hotbar_shown = None;
        self.reach_said = None;
        self.fly.release_all();
        self.fly.gear = Default::default();
    }

    /// Pause, if playing and nothing else has the pointer: the pause menu.
    fn pause(&mut self) {
        if self.session.is_playing() && !self.menu.is_open() && !self.inventory.is_open() {
            self.menu.show(crate::menu::Screen::Pause);
        }
    }

    fn set_grab(&mut self, grab: bool) {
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
    fn pointer_locked(&mut self) -> bool {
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

    /// Returns true when the app should exit.
    /// The time to draw, in days: the server's, or the morning until it's
    /// said.
    /// Dev aid: SUPERBRICK_DAY=0.8 fixes it (0 midnight, 0.5 noon).
    fn day(&self) -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(day) = std::env::var("SUPERBRICK_DAY")
            .ok()
            .and_then(|d| d.parse().ok())
        {
            return day;
        }
        if self.session.is_backdrop() {
            return 0.31;
        }
        self.session.day().unwrap_or(0.35)
    }

    /// The weather clock and forced weather, from the server. Dev aid:
    /// `SUPERBRICK_WEATHER` forces a kind (as `/weather` names them).
    fn weather_clock(&self) -> Option<(f64, Option<superbrick_common::weather::Weather>)> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(w) = std::env::var("SUPERBRICK_WEATHER")
            .ok()
            .and_then(|w| superbrick_common::weather::Weather::by_name(&w))
        {
            let secs = self.session.weather().map_or(0.0, |c| c.0);
            return Some((secs, Some(w)));
        }
        if self.session.is_backdrop() {
            let secs = self.session.weather().map_or(0.0, |c| c.0);
            return Some((secs, Some(superbrick_common::weather::Weather::Cloudy)));
        }
        self.session.weather()
    }

    /// Whether `brick` would overlap the walking player.
    fn inside_player(&self, terrain: &Terrain, brick: &Brick) -> bool {
        let Some(body) = self.fly.body(&self.camera) else {
            return false;
        };
        let reg = terrain.registry();
        reg.get(brick.kind.shape).is_some_and(|s| {
            !s.is_soft()
                && s.placed_boxes(brick.orient)
                    .any(|b| body.intersects(b.to_world(brick.pos)))
        })
    }

    /// The construct under the crosshair, if one is nearer than the world:
    /// its id and the brick aimed at (as the construct was spawned).
    fn aimed_construct(&self) -> Option<(u32, superbrick_common::world::Brick)> {
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let world = terrain
            .raycast(eye, dir, crate::build::REACH)
            .map_or(crate::build::REACH, |h| h.2);
        let (id, brick, _) = terrain.raycast_constructs(eye, dir, world)?;
        Some((id, brick))
    }

    /// The rope under the crosshair that a construct's tied up with, if
    /// nothing's nearer: the construct's id and the rope.
    fn aimed_mooring(&self) -> Option<(u32, superbrick_common::cable::Cable)> {
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let near = terrain
            .raycast(eye, dir, crate::build::REACH)
            .map_or(crate::build::REACH, |h| h.2);
        let near = terrain
            .raycast_constructs(eye, dir, near)
            .map_or(near, |h| h.2);
        let (id, rope, _) = terrain.raycast_moorings(eye, dir, near)?;
        Some((id, rope))
    }

    /// Set the construct under the crosshair back into the world.
    fn settle(&mut self) {
        match self.aimed_construct() {
            Some((id, _)) => {
                self.session.settle(id);
                self.audio
                    .play(crate::sound::Sound::Place { size: 1.0 }, 1.0);
            }
            None => self
                .chat
                .push("aim at something loose and press G to set it into the world".into()),
        }
    }

    /// Point the placement preview at where a right click would build.
    fn update_ghost(&mut self) {
        let (eye, dir) = self.aim();
        if let Some(spool) = self.spool() {
            let cable = self.cable_preview(spool, eye, dir);
            if cable == self.ghost_cable && self.ghost.is_none() {
                return;
            }
            self.ghost = None;
            self.ghost_cable = cable;
            let Some(renderer) = &mut self.renderer else {
                return;
            };
            let mesh = cable.zip(self.session.terrain()).map(|(c, t)| {
                let mut mesh = crate::mesh::SectionMesh::default();
                let origin = c.section().origin();
                let (pts, _) = crate::cables::draped(t.registry(), t.world(), &c, origin);
                // A ghost is see-through anyway: its glass drawn with it.
                let mut glass = Vec::new();
                crate::cables::mesh_cable(&mut mesh.cables, &mut glass, &c, origin, pts);
                mesh.cables.extend(glass);
                (c.section(), mesh)
            });
            renderer.set_ghost(mesh.as_ref().map(|(p, m)| (*p, m)));
            renderer.set_gizmo(None);
            self.gizmo_keys.clear();
            return;
        }
        if self.ghost_cable.take().is_some() {
            self.cable_start = None;
            if let Some(renderer) = &mut self.renderer {
                renderer.set_ghost(None);
            }
        }
        // Shown where it would go even where it doesn't fit (so turning
        // it shows what's happening), but tinted red there.
        let blocked = self.aimed_construct().is_some();
        let (brick, fits) = self
            .session
            .terrain()
            .and_then(|t| {
                let b = self.builder.place_brick(t, eye, dir)?;
                Some((b, !blocked && t.can_place(&b) && !self.inside_player(t, &b)))
            })
            .map_or((None, false), |(b, f)| (Some(b), f));
        // Locked pointer, or a scripted screenshot.
        #[cfg(not(target_arch = "wasm32"))]
        let showing = self.grabbed
            || (self.screenshot.is_some() && std::env::var_os("SUPERBRICK_NO_GHOST").is_none());
        #[cfg(target_arch = "wasm32")]
        let showing = self.grabbed;
        let brick = brick.filter(|_| showing);
        let tip = self.tip_axis();
        if let Some(renderer) = &mut self.renderer {
            renderer.set_ghost_fits(fits);
        }
        if brick == self.ghost && tip == self.ghost_tip {
            return;
        }
        // Turned (R or V): drawn turning from how it was.
        let turned = match (self.ghost, brick) {
            (Some(old), Some(new))
                if old.kind.shape == new.kind.shape && old.orient != new.orient =>
            {
                Some((new, new.orient.quat() * old.orient.quat().inverse()))
            }
            _ => None,
        };
        self.ghost = brick;
        self.ghost_tip = tip;
        let (Some(renderer), Some(terrain)) = (&mut self.renderer, self.session.terrain()) else {
            return;
        };
        let reg = terrain.registry();
        let mesh = brick.and_then(|b| {
            let mut world = World::new();
            let r = world.place(reg, b).ok()?;
            Some((r.section, mesh_section(reg, &world, r.section)))
        });
        renderer.set_ghost(mesh.as_ref().map(|(p, m)| (*p, m)));
        if let Some((b, turn)) = turned
            && let Some(s) = reg.get(b.kind.shape)
        {
            let bounds = s.placed_bounds(b.orient);
            let pivot = b.pos.as_dvec3() + (bounds.min + bounds.max).as_dvec3() / 2.0;
            renderer.turn_ghost(pivot, turn);
        }
        let bounds = brick.and_then(|b| {
            let bounds = reg.get(b.kind.shape)?.placed_bounds(b.orient);
            Some((
                (b.pos + bounds.min.as_i64vec3()).as_dvec3(),
                (b.pos + bounds.max.as_i64vec3()).as_dvec3(),
            ))
        });
        // Round it, what R and V would do to it.
        let gizmo = bounds.map(|(lo, hi)| {
            crate::gizmo::gizmo(
                lo,
                hi,
                &[
                    crate::gizmo::Turn {
                        axis: crate::build::Builder::TURN_AXIS,
                        step: superbrick_common::orientation::Orientation::yaw(1),
                        key: 'R',
                        colour: superbrick_common::colour::YELLOW,
                    },
                    crate::gizmo::Turn {
                        axis: tip,
                        step: crate::build::quarter_turn(tip),
                        key: 'V',
                        colour: superbrick_common::colour::MEDIUM_BLUE,
                    },
                ],
            )
        });
        renderer.set_gizmo(gizmo.as_ref().map(|g| (g.section, &g.mesh)));
        self.gizmo_keys = gizmo.map_or_else(Vec::new, |g| g.keys);
    }

    fn update_hud(&mut self) {
        let (Some(renderer), Some(terrain)) = (&mut self.renderer, self.session.terrain()) else {
            return;
        };
        let reg = terrain.registry();
        // (For pictures of just the world.)
        if std::env::var_os("SUPERBRICK_NO_HUD").is_some() {
            renderer.set_overlay_shown(false);
            return;
        }
        renderer.set_hud(self.builder.hud(reg));
        // Remesh the hotbar's bricks when the page or a slot changes.
        let showing = self.builder.showing();
        if self.hotbar_shown.as_ref() != Some(&showing) {
            // The empty hand's cell last, with nothing in it.
            let slots: Vec<_> = showing
                .iter()
                .map(|&(shape, colour)| hotbar_brick(reg, shape, colour))
                .chain([None])
                .collect();
            renderer.set_hotbar(&slots);
            self.hotbar_shown = Some(showing);
        }
        // A key sensor's settings, over everything else.
        if let Some(panel) = &self.key_panel {
            let now = terrain
                .world()
                .find(reg, panel.brick.key())
                .and_then(|r| terrain.world().get(r))
                .map_or(panel.brick.state, |b| b.state);
            renderer.set_ui(&panel.draw(renderer.size(), now));
            self.panel_drawn = true;
            return;
        }
        if let Some(panel) = &self.settings_panel {
            let now = terrain
                .world()
                .find(reg, panel.brick.key())
                .and_then(|r| terrain.world().get(r))
                .map_or(panel.brick.state, |b| b.state);
            renderer.set_ui(&panel.draw(renderer.size(), now));
            self.panel_drawn = true;
            return;
        }
        if self.touch.on && !self.inventory.is_open() {
            let slots = self.builder.showing().len() + 1;
            let walking = self.fly.walking || self.session.riding().is_some();
            renderer.set_ui(&self.touch.draw(renderer.size(), slots, walking));
            if self.icons_shown.take().is_some() {
                renderer.set_icons(&[]);
                renderer.set_icon_places(Vec::new());
            }
            self.panel_drawn = true;
            return;
        }
        if std::mem::take(&mut self.panel_drawn) && !self.inventory.is_open() {
            renderer.set_ui(&[]);
        }
        // The inventory: its panel, and its shapes' icons in the colour.
        let inv = &mut self.inventory;
        if !inv.is_open() {
            if self.icons_shown.take().is_some() {
                renderer.set_ui(&[]);
                renderer.set_icons(&[]);
                renderer.set_icon_places(Vec::new());
            }
            return;
        }
        let colour = self.builder.colour();
        inv.layout(reg, renderer.size());
        let hover = inv.hover();
        let layout = inv.layout(reg, renderer.size());
        renderer.set_ui(&layout.draw(
            reg,
            hover,
            (self.builder.shape(), colour),
            self.builder.hud(reg).selected,
        ));
        if self.icons_shown != Some(colour) {
            let icons: Vec<_> = layout
                .shape_cells()
                .map(|(shape, _)| hotbar_brick(reg, shape, colour))
                .collect();
            renderer.set_icons(&icons);
            self.icons_shown = Some(colour);
        }
        // The one pointed at turns slowly, to show all of it.
        let spin = self.started.elapsed().as_secs_f32() * 1.5;
        let places = layout
            .shape_cells()
            .map(|(shape, rect)| {
                let turn = if hover == Some(crate::inventory::Target::Shape(shape)) {
                    spin
                } else {
                    0.0
                };
                (rect.centre(), rect.size.x, turn)
            })
            .collect();
        renderer.set_icon_places(places);
    }

    /// Open or close the inventory: the pointer goes free to point at it,
    /// and back to looking round after.
    fn set_inventory(&mut self, open: bool) {
        if self.inventory.is_open() == open {
            return;
        }
        self.inventory.set_open(open);
        self.held = None;
        self.fly.release_all();
        self.set_grab(!open);
        self.audio.play(crate::sound::Sound::Tick, 1.0);
    }

    /// A click in the open inventory: a shape goes in the selected slot, a
    /// colour becomes the colour.
    fn inventory_click(&mut self) {
        let Some(target) = self.inventory.hover() else {
            return;
        };
        match target {
            crate::inventory::Target::Shape(shape) => self.builder.set_shape(shape),
            crate::inventory::Target::Colour(c) => self.builder.set_colour(c),
        }
        self.audio.play(crate::sound::Sound::Tick, 1.0);
    }

    /// The brick at the crosshair with settings to change (a key sensor or
    /// a motor).
    fn aimed_configurable(&self) -> Option<Brick> {
        let terrain = self.session.terrain()?;
        let reg = terrain.registry();
        let (eye, dir) = self.aim();
        terrain
            .raycast(eye, dir, crate::build::REACH)
            .map(|(b, _, _)| b)
            .filter(|b| superbrick_common::power::configurable(reg, b.kind.shape))
    }

    /// Whether a settings panel is open.
    fn panel_open(&self) -> bool {
        self.key_panel.is_some() || self.settings_panel.is_some()
    }

    /// Open the settings of a key sensor or a piece set with sliders, or
    /// shut them.
    fn set_key_panel(&mut self, brick: Option<Brick>) {
        let open = brick.is_some();
        let kind = brick.and_then(|b| {
            let reg = self.session.terrain()?.registry();
            crate::settings::kind(reg, b.kind.shape)
        });
        self.settings_panel = brick
            .zip(kind)
            .map(|(b, k)| crate::settings::SettingsPanel::new(b, k));
        self.key_panel = brick
            .filter(|_| kind.is_none())
            .map(crate::keypanel::KeyPanel::new);
        self.held = None;
        self.fly.release_all();
        self.set_grab(!open);
        self.audio.play(crate::sound::Sound::Tick, 1.0);
    }

    /// The brick whose settings are open, as the world has it now (None if
    /// it's gone, which shuts its panel).
    fn panel_brick(&mut self) -> Option<Brick> {
        let at = self
            .key_panel
            .as_ref()
            .map(|p| p.brick)
            .or_else(|| self.settings_panel.as_ref().map(|p| p.brick))?;
        let terrain = self.session.terrain()?;
        let (world, reg) = (terrain.world(), terrain.registry());
        let now = world.find(reg, at.key()).and_then(|r| world.get(r));
        if now.is_none() {
            self.set_key_panel(None);
        }
        now
    }

    /// Set the brick whose settings are open to `state`.
    fn set_panel_state(&mut self, state: u32) {
        let Some(now) = self.panel_brick() else {
            return;
        };
        if now.state == state {
            return;
        }
        let op = EditOp::Configure {
            brick: WireBrick {
                state,
                ..WireBrick::new(&now)
            },
            from: now.state,
        };
        self.edit_sound(op);
        self.session.edit(op);
        self.history.record(op);
    }

    /// Set the open key sensor to read `key` (at the level it had).
    fn set_sensor_key(&mut self, key: superbrick_common::power::Key) {
        use superbrick_common::power::{key_level, key_state};
        if self.key_panel.is_none() {
            return;
        }
        if let Some(now) = self.panel_brick() {
            self.set_panel_state(key_state(key, key_level(now.state)));
        }
    }

    /// Set the open key sensor to drive at `level` (reading the key it did).
    fn set_sensor_level(&mut self, level: f32) {
        use superbrick_common::power::{Key, key_state};
        if self.key_panel.is_none() {
            return;
        }
        if let Some(now) = self.panel_brick() {
            self.set_panel_state(key_state(Key::of_state(now.state), level));
        }
    }

    /// Move the open settings panel's slider `k` to `step`.
    fn set_slider(&mut self, k: usize, step: u8) {
        let Some(kind) = self.settings_panel.as_ref().map(|p| p.kind) else {
            return;
        };
        if let Some(now) = self.panel_brick() {
            self.set_panel_state(crate::settings::set(kind, now.state, k, step));
        }
    }

    /// The settings panel's keys: left and right move the chosen slider a
    /// step, up and down choose another.
    fn settings_key(&mut self, code: KeyCode) {
        let Some(panel) = &mut self.settings_panel else {
            return;
        };
        let kind = panel.kind;
        let count = crate::settings::view(kind, panel.brick.state).sliders.len();
        let by = match code {
            KeyCode::ArrowLeft | KeyCode::KeyA => -1,
            KeyCode::ArrowRight | KeyCode::KeyD => 1,
            KeyCode::ArrowDown | KeyCode::KeyS | KeyCode::Tab => {
                panel.focus = (panel.focus + 1) % count;
                return;
            }
            KeyCode::ArrowUp | KeyCode::KeyW => {
                panel.focus = (panel.focus + count - 1) % count;
                return;
            }
            _ => return,
        };
        let k = panel.focus;
        if let Some(now) = self.panel_brick() {
            self.set_panel_state(crate::settings::nudge(kind, now.state, k, by));
        }
    }

    /// Whether E should drive (or get out): riding, or aiming at a seat.
    /// The switch at the crosshair, if that's what it is.
    fn aimed_switch(&self) -> Option<Brick> {
        let terrain = self.session.terrain()?;
        let reg = terrain.registry();
        let (eye, dir) = self.aim();
        terrain
            .raycast(eye, dir, crate::build::REACH)
            .map(|(b, _, _)| b)
            .filter(|b| superbrick_common::power::toggled(reg, b.kind.shape).is_some())
    }

    /// The animal under the crosshair, if it's near enough and nothing's in
    /// the way.
    fn look_at_animal(&self) -> Option<u16> {
        if self.animals.is_empty() || !self.session.is_playing() {
            return None;
        }
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let far = superbrick_common::fauna::REACH;
        let within = terrain.raycast(eye, dir, far).map_or(far, |h| h.2);
        self.animals.aimed(eye, dir, within)
    }

    /// Feed the animal under the crosshair, or tell it to stay or come if
    /// it's ours.
    fn greet(&mut self) {
        if let Some(id) = self.aimed_animal {
            self.session.greet(id);
            self.audio.play(crate::sound::Sound::Tick, 1.0);
        }
    }

    /// Where we look from: not up and down with every stud walked over.
    fn eye(&self) -> DVec3 {
        self.camera.pos + DVec3::Y * self.fly.lag()
    }

    /// Where the view is drawn from: the eye, or out behind or in front of
    /// it (stopping short of anything in the way).
    fn view_camera(&self) -> Camera {
        let eye = self.eye();
        let mut view = Camera {
            pos: eye,
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            fov_y: self.camera.fov_y,
            roll: 0.0,
        };
        if self.view == View::First {
            view.pos += self.fly.gear.swayed();
            view.roll = self.fly.gear.roll();
            return view;
        }
        let back = if self.session.riding().is_some() {
            VIEW_BACK_DRIVING
        } else {
            VIEW_BACK
        };
        let forward = self.camera.forward().as_dvec3().normalize();
        let (s, c) = (self.camera.yaw as f64).sin_cos();
        let right = DVec3::new(c, 0.0, -s);
        let want = match self.view {
            View::Behind => eye - forward * back + right * VIEW_SHOULDER + DVec3::Y * VIEW_UP,
            _ => {
                view.yaw += std::f32::consts::PI;
                view.pitch = -view.pitch;
                eye + forward * back + DVec3::Y * VIEW_UP
            }
        };
        let (dir, far) = ((want - eye).normalize_or_zero(), want.distance(eye));
        let reach = self
            .session
            .terrain()
            .and_then(|t| t.raycast_firm(eye, dir, far))
            .map_or(far, |hit| (hit.2 - VIEW_CLEAR).max(0.0));
        view.pos = eye + dir * reach;
        view
    }

    /// The ray aiming starts along: from the eye, towards what's under the
    /// crosshair (seen from behind, that's along the view's line, which
    /// doesn't start at the eye).
    fn aim(&self) -> (DVec3, DVec3) {
        let eye = self.eye();
        let forward = self.camera.forward().as_dvec3().normalize();
        if self.view != View::Behind {
            return (eye, forward);
        }
        let from = self.view_camera().pos;
        let far = crate::build::REACH + from.distance(eye);
        let hit = self.session.terrain().and_then(|t| {
            let world = t.raycast(from, forward, far).map(|h| h.2);
            let loose = t.raycast_constructs(from, forward, far).map(|h| h.2);
            [world, loose].into_iter().flatten().reduce(f64::min)
        });
        let target = from + forward * hit.unwrap_or(far);
        (eye, (target - eye).try_normalize().unwrap_or(forward))
    }

    fn aiming_at_seat(&self) -> bool {
        if self.session.riding().is_some() {
            return true;
        }
        let Some(terrain) = self.session.terrain() else {
            return false;
        };
        let reg = terrain.registry();
        let is_seat = |b: &Brick| reg.get(b.kind.shape).is_some_and(|s| s.is_seat());
        if let Some((_, brick)) = self.aimed_construct() {
            return is_seat(&brick);
        }
        let (eye, dir) = self.aim();
        terrain
            .raycast(eye, dir, crate::build::REACH)
            .is_some_and(|(b, _, _)| is_seat(&b))
    }

    /// The horizontal axis along the view, which V tips pieces over
    /// about (sideways, so its arc faces the viewer).
    fn tip_axis(&self) -> Dir {
        let f = self.camera.forward();
        if f.x.abs() >= f.z.abs() {
            if f.x > 0.0 { Dir::PosX } else { Dir::NegX }
        } else if f.z > 0.0 {
            Dir::PosZ
        } else {
            Dir::NegZ
        }
    }

    /// The kind of cable the selected piece strings, if it's a spool.
    fn spool(&self) -> Option<CableKind> {
        if self.builder.empty() {
            return None;
        }
        let reg = self.session.terrain()?.registry();
        match reg.get(self.builder.shape())?.name.as_str() {
            "wire_spool" => Some(CableKind::Wire),
            "fiber_spool" => Some(CableKind::Fiber),
            "belt_spool" => Some(CableKind::Belt),
            "rope_spool" => Some(CableKind::Rope),
            _ => None,
        }
    }

    /// The connector at the crosshair that takes a `kind` cable: where its
    /// cables can leave it and which way.
    fn aimed_connector(&self, kind: CableKind, eye: DVec3, dir: DVec3) -> Option<Exits> {
        let t = self.session.terrain()?;
        let (brick, _, at) = t.raycast(eye, dir, crate::build::REACH)?;
        let mut exits = cable::exits_of(t.registry(), &brick, kind)?;
        if kind == CableKind::Rope {
            // It ties to the very stud that's aimed at.
            let p = eye + dir * at;
            let far = |e: &(glam::I64Vec3, Dir)| e.0.as_dvec3().distance_squared(p);
            exits.sort_by(|a, b| far(a).total_cmp(&far(b)));
            exits.truncate(1);
        }
        Some(exits)
    }

    /// The best cable to string between `from` and `to` (§5.4).
    fn best_cable(
        &self,
        from: &[(glam::I64Vec3, Dir)],
        to: &[(glam::I64Vec3, Dir)],
        kind: CableKind,
    ) -> Result<Cable, cable::Refused> {
        let t = self.session.terrain().ok_or(cable::Refused::InTheWay)?;
        let (reg, world) = (t.registry(), t.world());
        // Rope comes in the colour that's picked.
        let colour = match kind {
            CableKind::Rope => superbrick_common::shape::Colour(self.builder.colour()),
            _ => cable_colour(kind),
        };
        cable::string(from, to, kind, colour, |x, z, lo, hi| {
            cable::column_top(reg, world, x, z, lo, hi)
        })
    }

    /// The cable a right click would string now: from the first connector
    /// to the one aimed at, or else hanging to where the crosshair is.
    fn cable_preview(&self, kind: CableKind, eye: DVec3, dir: DVec3) -> Option<Cable> {
        let (start, _) = self.cable_start.as_ref().filter(|s| s.1 == kind)?;
        let end = self.aimed_connector(kind, eye, dir).or_else(|| {
            let t = self.session.terrain()?;
            let (_, face, at) = t.raycast(eye, dir, crate::build::REACH)?;
            let p = eye + dir * at;
            Some(vec![(p.round().as_i64vec3(), face)])
        })?;
        self.best_cable(start, &end, kind).ok()
    }

    /// Right click with a spool: start a cable at a connector, or finish
    /// it at another.
    fn string_cable(&mut self, kind: CableKind) {
        let (eye, dir) = self.aim();
        let Some(end) = self.aimed_connector(kind, eye, dir) else {
            self.chat.push(match kind {
                CableKind::Wire => "wires plug into wire connectors".into(),
                CableKind::Fiber => "fibres go into fibre holders".into(),
                CableKind::Belt => "belts go round pulleys".into(),
                CableKind::Rope => "rope ties to studs".into(),
            });
            return;
        };
        let Some((start, _)) = self.cable_start.take().filter(|s| s.1 == kind) else {
            self.cable_start = Some((end, kind));
            return;
        };
        if start == end {
            return;
        }
        let c = match self.best_cable(&start, &end, kind) {
            Ok(c) => c,
            Err(why) => {
                self.chat.push(match why {
                    cable::Refused::TooFar if kind == CableKind::Belt => {
                        "a belt runs between pulleys side by side, turning about the same way, \
                         within 64 studs"
                            .into()
                    }
                    cable::Refused::TooFar => format!(
                        "that's too far: cables reach {} studs",
                        cable::MAX_LEN / superbrick_common::lattice::UNITS_PER_STUD as i64
                    ),
                    cable::Refused::InTheWay => {
                        "something's in the way: a cable can't be pulled up over it".into()
                    }
                });
                // Still holding the first end: try another.
                self.cable_start = Some((start, kind));
                return;
            }
        };
        let op = EditOp::Cable(c);
        self.edit_sound(op);
        self.session.edit(op);
        self.history.record(op);
    }

    /// The tool in the player's hand, as the hotbar has it: and what to do
    /// with it, the first time.
    fn take_tool(&mut self, riding: bool) {
        let tool = (self.session.terrain()).and_then(|t| self.builder.tool(t.registry()));
        let Some(tool) = tool.filter(|_| !riding) else {
            self.fly.gear.hold(None);
            return;
        };
        if self.fly.gear.hold(Some(tool)) && !self.tools_known.contains(&tool) {
            self.tools_known.push(tool);
            self.chat.push(tool.hint().into());
        }
        if let Some(why) = self.fly.gear.take_word() {
            self.chat.push(why);
        }
    }

    /// A mouse button pressed or let go with a tool in hand.
    fn tool_button(&mut self, button: MouseButton, down: bool) {
        match button {
            MouseButton::Right => self.fly.gear.button(false, down),
            MouseButton::Left => self.fly.gear.button(true, down),
            _ => {}
        }
    }

    /// What fingers hold, on foot or driving.
    fn by_touch(&self, driving: bool) -> superbrick_common::power::Input {
        let size = self.renderer.as_ref().map(|r| r.size());
        match size.filter(|_| self.touch.on) {
            Some(size) if driving => self.touch.driving(size),
            Some(size) => self.touch.input(size),
            None => Default::default(),
        }
    }

    /// What the gamepad holds, for getting about on foot: nothing while
    /// something else is open. Its shoulder buttons go along the hotbar.
    fn pad_on_foot(&mut self) -> superbrick_common::power::Input {
        use superbrick_common::power::{Input, Key};
        let busy = self.menu.is_open()
            || self.chat.is_typing()
            || self.panel_open()
            || self.inventory.is_open();
        let pad = if busy {
            Input::default()
        } else {
            self.pads.on_foot()
        };
        let was = std::mem::replace(&mut self.pad_keys, pad.keys);
        for (key, by) in [(Key::PAD_LB, 1), (Key::PAD_RB, -1)] {
            if pad.keys & !was & key.bit() != 0 {
                self.builder.scroll(by);
                self.audio.play(crate::sound::Sound::Tick, 1.0);
            }
        }
        let touch = if busy {
            Input::default()
        } else {
            self.by_touch(false)
        };
        Input {
            keys: pad.keys | touch.keys | self.dev_keys,
            axes: std::array::from_fn(|k| match touch.axes[k] {
                0 => pad.axes[k],
                pushed => pushed,
            }),
        }
    }

    /// Where on what's drawn `at`, in the window's pixels, is: a browser may
    /// have us draw fewer than there are.
    fn on_screen(&self, at: winit::dpi::PhysicalPosition<f64>) -> glam::Vec2 {
        let at = glam::DVec2::new(at.x, at.y).as_vec2();
        let (Some(r), Some(w)) = (&self.renderer, &self.window) else {
            return at;
        };
        let size = window_size(w);
        at * r.size() / glam::UVec2::new(size.width.max(1), size.height.max(1)).as_vec2()
    }

    /// Draw as many pixels as there are, or in a browser, which stretches
    /// them, fewer: for light graphics, and so that what's to be tapped is
    /// big enough on a small screen.
    fn fit(&mut self) {
        let (Some(r), Some(w)) = (&mut self.renderer, &self.window) else {
            return;
        };
        let mut size = window_size(w);
        let short = size.width.min(size.height);
        let most = match (self.touch.on, self.menu.options.light) {
            _ if cfg!(not(target_arch = "wasm32")) => u32::MAX,
            (true, true) => 640,
            (true, false) => 900,
            (false, true) => 720,
            (false, false) => u32::MAX,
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
    fn point(&mut self, at: glam::Vec2) {
        self.inventory.cursor = Some(at);
        self.menu.cursor = Some(at);
        self.menu.slide();
        self.chat.moved(at);
        let size = self.renderer.as_ref().map(|r| r.size());
        if let Some(p) = &mut self.key_panel {
            p.cursor = Some(at);
            if let Some(step) = size.and_then(|size| p.drag(size)) {
                self.set_sensor_level(crate::keypanel::step_level(step));
            }
        }
        let state = self.settings_panel.as_ref().map(|p| p.brick.key());
        let state = state.and_then(|_| self.panel_brick()).map(|b| b.state);
        if let (Some(p), Some(state)) = (&mut self.settings_panel, state) {
            p.cursor = Some(at);
            if let Some((k, step)) = size.and_then(|size| p.drag(size, state)) {
                self.set_slider(k, step);
            }
        }
    }

    /// A mouse button pressed or let go. True if that quits the game.
    fn mouse(&mut self, pressed: bool, button: MouseButton) -> bool {
        let left = button == MouseButton::Left;
        let size = self.renderer.as_ref().map(|r| r.size());
        if self.menu.is_open() {
            if !pressed {
                self.menu.release();
            } else if left && let Some(a) = self.menu.click() {
                return self.menu_action(a);
            }
        } else if self.chat.is_typing() {
            if left {
                self.chat.click(pressed, self.mods.shift);
            }
        } else if let Some(p) = &mut self.key_panel {
            if !left {
                return false;
            }
            if !pressed {
                p.dragging = false;
                return false;
            }
            match size.and_then(|size| p.hover(size)) {
                Some(crate::keypanel::Hit::Key(k)) => self.set_sensor_key(k),
                Some(crate::keypanel::Hit::Level(step)) => {
                    p.dragging = true;
                    self.set_sensor_level(crate::keypanel::step_level(step));
                }
                None => {}
            }
        } else if self.settings_panel.is_some() {
            let now = self.panel_brick();
            let (true, Some(now), Some(p)) = (left, now, &mut self.settings_panel) else {
                return false;
            };
            if !pressed {
                p.dragging = None;
            } else if let Some((k, step)) = size.and_then(|size| p.hover(size, now.state)) {
                p.focus = k;
                p.dragging = Some(k);
                self.set_slider(k, step);
            }
        } else if !pressed {
            self.tool_button(button, false);
            if self.held.is_some_and(|(b, _)| b == button) {
                self.held = None;
            }
        } else if self.inventory.is_open() {
            if left {
                self.inventory_click();
            }
        } else if !self.pointer_locked() {
            if left {
                self.set_grab(true);
            }
        } else {
            let early = |t: Instant| t.elapsed() < ENTER_DELAY && !self.session.is_loaded();
            if self.entered.is_some_and(early) {
                return false;
            }
            self.entered = None;
            if self.fly.gear.held().is_some() && button != MouseButton::Middle {
                self.tool_button(button, true);
                return false;
            }
            self.click(button);
            if matches!(button, MouseButton::Left | MouseButton::Right) {
                self.held = Some((button, Instant::now() + REPEAT_DELAY));
            }
        }
        false
    }

    /// A finger's put down, moved or lifted: in a menu it's the mouse, else
    /// it plays (`touch.rs`). True if that quits the game.
    fn touched(&mut self, touch: winit::event::Touch) -> bool {
        use crate::touch::{Did, InMenu, Pad};
        use winit::event::TouchPhase;
        let at = self.on_screen(touch.location);
        let Some(size) = self.renderer.as_ref().map(|r| r.size()) else {
            return false;
        };
        self.touch.on = true;
        let id = touch.id;
        if self.menu.is_open() || self.inventory.is_open() || self.panel_open() {
            let did = match touch.phase {
                TouchPhase::Started => self.touch.menu_down(id, at),
                TouchPhase::Moved => self.touch.menu_moved(id, at, size),
                TouchPhase::Ended => self.touch.menu_up(id),
                TouchPhase::Cancelled => match self.touch.menu_up(id) {
                    InMenu::Nothing => InMenu::Nothing,
                    _ => InMenu::Up,
                },
            };
            return self.touched_menu(did, at, size);
        }
        let slots = self.builder.showing().len() + 1;
        let did = match touch.phase {
            TouchPhase::Started => self.touch.down(id, at, size, slots),
            TouchPhase::Moved => self.touch.moved(id, at, size),
            TouchPhase::Ended | TouchPhase::Cancelled => self.touch.up(id),
        };
        if !self.pointer_locked() {
            // Not playing yet, but for this.
            self.set_grab(true);
        }
        let tick = |app: &mut Self| app.audio.play(crate::sound::Sound::Tick, 1.0);
        match did {
            Did::Nothing => {}
            Did::Look(left, up) => self.fly.sweep(&mut self.camera, left, up),
            Did::Slot(k) => {
                self.builder.select(k);
                tick(self);
            }
            Did::Press(Pad::Break) => return self.mouse(true, MouseButton::Left),
            Did::Release(Pad::Break) => return self.mouse(false, MouseButton::Left),
            Did::Press(Pad::Place) => return self.mouse(true, MouseButton::Right),
            Did::Release(Pad::Place) => return self.mouse(false, MouseButton::Right),
            Did::Press(Pad::Use) => {
                if self.session.riding().is_none() && self.aimed_construct().is_some() {
                    if self.aiming_at_seat() {
                        self.ride();
                    } else {
                        self.settle();
                    }
                } else {
                    self.use_aimed();
                }
            }
            // Held, it tips it over instead.
            Did::Press(Pad::Turn) => self.turning = Some(Instant::now()),
            Did::Release(Pad::Turn) => {
                let long = |t: Instant| t.elapsed() > REPEAT_DELAY;
                if self.turning.take().is_some_and(long) {
                    self.builder.tip(self.tip_axis());
                } else {
                    self.builder.key(KeyCode::KeyR);
                }
                tick(self);
            }
            Did::Press(Pad::Fly) => {
                self.fly.key(KeyCode::KeyF, ElementState::Pressed);
                tick(self);
            }
            Did::Press(Pad::Undo) => self.undo(false),
            // (As they're lifted: a browser only asks for text then.)
            Did::Release(Pad::Bag) => self.set_inventory(true),
            Did::Release(Pad::Chat) => {
                let line = crate::touch::ask("Say to everyone (or a /command)", "");
                if let Some(line) = line.filter(|l| !l.trim().is_empty()) {
                    self.say(line.trim().to_string());
                }
            }
            Did::Release(Pad::Menu) => {
                self.set_grab(false);
                self.fly.release_all();
                self.pause();
            }
            Did::Press(_) | Did::Release(_) => {}
        }
        false
    }

    /// The same in a menu or panel.
    fn touched_menu(
        &mut self,
        did: crate::touch::InMenu,
        at: glam::Vec2,
        size: glam::Vec2,
    ) -> bool {
        use crate::touch::InMenu;
        // Sliders go by where they're held.
        let panel = self.panel_open();
        match did {
            InMenu::Nothing => {}
            InMenu::Down => {
                self.wheel = 0.0;
                self.point(at);
                if panel || (self.menu.is_open() && self.menu.on_slider()) {
                    self.mouse(true, MouseButton::Left);
                }
            }
            InMenu::Drag(by) => {
                self.point(at);
                if self.menu.is_open() {
                    self.wheel += by.y / ROW_DRAG;
                    let rows = self.wheel.trunc();
                    self.wheel -= rows;
                    if rows != 0.0 && !self.menu.is_sliding() {
                        self.menu.scroll(rows);
                    }
                } else if self.inventory.is_open() {
                    self.inventory.cursor = None;
                    self.inventory.drag(-by.y);
                }
            }
            InMenu::Up => {
                self.mouse(false, MouseButton::Left);
                self.menu.cursor = None;
            }
            InMenu::Tap if panel => {
                self.mouse(false, MouseButton::Left);
                let state = self.panel_brick().map(|b| b.state);
                let on = self.key_panel.as_ref().is_some_and(|p| p.holds(size))
                    || (self.settings_panel.as_ref())
                        .is_some_and(|p| state.is_some_and(|s| p.holds(size, s)));
                if !on {
                    self.set_key_panel(None);
                }
            }
            InMenu::Tap if self.menu.is_open() => {
                self.point(at);
                if self.menu.is_sliding() {
                    self.menu.release();
                    return false;
                }
                let field = self.menu.on_field();
                let quit = self.mouse(true, MouseButton::Left);
                self.menu.release();
                if let Some((what, now)) = field
                    && let Some(text) = crate::touch::ask(what, &now)
                {
                    self.menu.fill(&text);
                }
                if !self.menu.is_open() {
                    crate::touch::fill_screen();
                }
                self.menu.cursor = None;
                return quit;
            }
            InMenu::Tap => {
                let slots = self.builder.showing().len() + 1;
                self.point(at);
                if let Some(k) = crate::touch::slot(size, slots, at) {
                    self.builder.select(k);
                } else if self.inventory.holds() {
                    self.inventory_click();
                } else {
                    self.set_inventory(false);
                }
            }
        }
        false
    }

    /// Use what's aimed at. False if there's nothing there to.
    fn use_aimed(&mut self) -> bool {
        if self.aiming_at_seat() {
            self.ride();
        } else if let Some(b) = self.aimed_switch() {
            self.session.toggle(WireBrick::new(&b));
            self.audio.play(crate::sound::Sound::Tick, 1.0);
        } else if let Some(b) = self.aimed_configurable() {
            self.set_key_panel(Some(b));
        } else if self.aimed_animal.is_some() {
            self.greet();
        } else {
            return false;
        }
        true
    }

    /// Break (left), place (right) or pick (middle) at the crosshair.
    fn click(&mut self, button: MouseButton) {
        // An empty hand only picks.
        if self.builder.empty() && button != MouseButton::Middle {
            return;
        }
        // Nor does a tool build or break.
        if self.fly.gear.held().is_some() && button != MouseButton::Middle {
            return;
        }
        // A rope something's tied up with comes off it, if it's in front.
        if button == MouseButton::Left
            && let Some((id, rope)) = self.aimed_mooring()
        {
            self.edit_sound(EditOp::Uncable(rope));
            self.session.untie(id, rope);
            return;
        }
        // Loose things aren't built on or broken, but set down first.
        if let Some((_, brick)) = self.aimed_construct() {
            if matches!(button, MouseButton::Middle) {
                self.builder.pick_brick(&brick);
            } else {
                self.chat
                    .push("that's loose: press G to set it into the world first".into());
            }
            return;
        }
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let (eye, dir) = self.aim();
        if let (MouseButton::Right, Some(kind)) = (button, self.spool()) {
            self.string_cable(kind);
            return;
        }
        // A cable in front of what's aimed at comes down first.
        if button == MouseButton::Left {
            let brick_at = terrain.raycast(eye, dir, crate::build::REACH).map(|h| h.2);
            if let Some((c, at)) = crate::cables::aimed(
                terrain.registry(),
                terrain.world(),
                eye,
                dir,
                crate::build::REACH,
            ) && brick_at.is_none_or(|b| at < b)
            {
                let op = EditOp::Uncable(c);
                self.edit_sound(op);
                self.session.edit(op);
                self.history.record(op);
                return;
            }
        }
        let op = match button {
            MouseButton::Left => self.builder.break_target(terrain, eye, dir),
            MouseButton::Right => self
                .builder
                .place_brick(terrain, eye, dir)
                .filter(|b| !self.inside_player(terrain, b))
                .map(|b| EditOp::Place(WireBrick::new(&b))),
            MouseButton::Middle => {
                self.builder.pick(terrain, eye, dir);
                None
            }
            _ => None,
        };
        if let (Some(EditOp::Remove(w)), Some(terrain)) = (op, self.session.terrain()) {
            let reg = terrain.registry();
            if let Some((brick, shape)) =
                w.brick(reg).and_then(|b| Some((b, reg.get(b.kind.shape)?)))
            {
                let b = shape.placed_bounds(brick.orient).to_world(brick.pos);
                self.particles
                    .burst(b.min.as_dvec3(), b.max.as_dvec3(), brick.kind.colour.0);
            }
        }
        if let Some(op) = op {
            self.edit_sound(op);
            self.session.edit(op);
            self.history.record(op);
        }
    }

    /// The snap of a brick going on, or the pop of one coming off: lower
    /// for bigger bricks.
    fn edit_sound(&mut self, op: EditOp) {
        let Some(reg) = self.session.terrain().map(|t| t.registry()) else {
            return;
        };
        let w = match op {
            EditOp::Place(w) | EditOp::Remove(w) => w,
            EditOp::Cable(_) => {
                self.audio
                    .play(crate::sound::Sound::Place { size: 0.0 }, 0.7);
                return;
            }
            EditOp::Uncable(_) => {
                self.audio
                    .play(crate::sound::Sound::Break { size: 0.0 }, 0.7);
                return;
            }
            EditOp::Configure { .. } => {
                self.audio.play(crate::sound::Sound::Tick, 1.0);
                return;
            }
        };
        let Some((brick, shape)) = w.brick(reg).and_then(|b| Some((b, reg.get(b.kind.shape)?)))
        else {
            return;
        };
        let b = shape.placed_bounds(brick.orient);
        let volume = (b.max - b.min).as_vec3().element_product();
        // From a 1x1 plate (400) up to a 4x8 brick or so.
        let size = ((volume / 400.0).log2() / 7.0).clamp(0.0, 1.0);
        let sound = match op {
            EditOp::Remove(_) => crate::sound::Sound::Break { size },
            _ => crate::sound::Sound::Place { size },
        };
        self.audio.play(sound, 1.0);
        // A brick going into or coming out of water rings it.
        if let Some(terrain) = self.session.terrain() {
            let mid = (brick.pos.as_dvec3() * 2.0 + (b.min + b.max).as_dvec3()) / 2.0;
            let t = (Instant::now() - self.started).as_secs_f64();
            self.ripples.disturb(terrain, mid, 12.0, t, 0.8);
        }
    }

    /// Send a chat line, or carry out a command that's ours to do: `/tp x y
    /// z` moves the camera there (in metres); `/report text` saves a bug
    /// report (`report.rs`). The server does the rest.
    fn say(&mut self, line: String) {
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
            [x, y, z] => {
                self.camera.pos = DVec3::new(x, y, z) * 100.0;
                self.chat.push(format!("moved to {x} {y} {z}"));
            }
            _ => self.chat.push("usage: /tp x y z (metres)".into()),
        }
    }

    /// Save a bug report: `text`, where we are and which world, and the
    /// next frame drawn.
    fn report(&mut self, text: &str) {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = text;
            self.chat
                .push("reports can only be saved in the desktop game".into());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if text.is_empty() {
                self.chat.push("usage: /report what's wrong".into());
                return;
            }
            let facts = crate::report::Facts {
                world: self.session.place().to_owned(),
                seed: self.session.seed(),
                pos: self.camera.pos,
                yaw: self.camera.yaw,
                pitch: self.camera.pitch,
                day: self.day(),
                weather: self
                    .session
                    .weather()
                    .and_then(|(_, w)| w)
                    .map_or("as the world has it".into(), |w| format!("{w:?} (set)")),
                walking: self.fly.walking,
            };
            match crate::report::write(text, &facts) {
                Ok(shot) => {
                    let dir = shot.parent().and_then(|d| d.canonicalize().ok());
                    let dir = dir.map(|d| d.display().to_string()).unwrap_or_default();
                    if let Some(r) = self.renderer.as_mut() {
                        r.capture_next_frame(shot);
                    }
                    log::info!("report saved to {dir}");
                    self.report_note = Some(dir);
                }
                Err(err) => self.chat.push(format!("couldn't save the report: {err}")),
            }
        }
    }

    /// The debug overlay: where we are, which way we face, the time of day
    /// and how hard the renderer works.
    fn debug_lines(&self) -> Vec<String> {
        const UNITS_PER_METRE: f64 = 100.0;
        let p = self.camera.pos / UNITS_PER_METRE;
        // Yaw 0 faces -Z (north) and turns towards -X (west).
        let turns = (self.camera.yaw as f64 / std::f64::consts::TAU).rem_euclid(1.0);
        let heading = ["north", "west", "south", "east"][(turns * 4.0).round() as usize % 4];
        let minutes = (self.day().rem_euclid(1.0) * 24.0 * 60.0) as u32;
        let (sections, quads, studs) = self.renderer.as_ref().map_or((0, 0, 0), |r| r.stats());
        vec![
            format!(
                "{} - {:.0} fps",
                superbrick_common::GAME_NAME,
                self.title.fps
            ),
            format!("x {:.1}  y {:.1}  z {:.1} m", p.x, p.y, p.z),
            format!("facing {heading} ({:.0} deg)", turns * 360.0),
            format!(
                "time {:02}:{:02}, {}",
                minutes / 60,
                minutes % 60,
                if self.fly.walking {
                    "walking"
                } else {
                    "flying"
                }
            ),
            format!(
                "{sections} sections, {:.2}M quads, {:.2}M studs",
                quads as f64 / 1e6,
                studs as f64 / 1e6
            ),
            format!("seed {}", self.session.seed().unwrap_or_default()),
        ]
    }

    /// Undo (Z) or redo (Y) our own last edit.
    /// Ripples from wading through water and from constructs moving in or
    /// over it.
    fn make_ripples(&mut self, t: f64) {
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let wading = self
            .fly
            .body(&self.camera)
            .filter(|b| crate::physics::wet(terrain, *b));
        match (wading, self.waded) {
            (Some(_), Some(from)) if from.distance(self.camera.pos) < WADE_STEP => {}
            (Some(_), _) => {
                self.ripples.add(self.camera.pos, t, 0.4);
                self.waded = Some(self.camera.pos);
            }
            (None, _) => self.waded = None,
        }
        let Some(renderer) = &self.renderer else {
            return;
        };
        let centres = renderer.construct_centres();
        self.construct_ripples
            .retain(|id, _| centres.iter().any(|(c, _)| c == id));
        for (id, at) in centres {
            let last = self.construct_ripples.get(&id);
            if last.is_some_and(|l| l.distance(at) < WADE_STEP) {
                continue;
            }
            self.construct_ripples.insert(id, at);
            // Its centre may ride well above the water (a hovercraft).
            self.ripples
                .disturb(terrain, at - DVec3::Y * 30.0, 30.0, t, 0.6);
        }
    }

    /// Get into the seat under the crosshair and drive, or get out.
    fn ride(&mut self) {
        if self.session.riding().is_some() {
            self.session.leave();
            return;
        }
        let is_seat = |reg: &superbrick_common::shape::ShapeRegistry,
                       b: &superbrick_common::world::Brick| {
            reg.get(b.kind.shape).is_some_and(|s| s.is_seat())
        };
        if let Some((id, brick)) = self.aimed_construct() {
            let Some(reg) = self.session.terrain().map(|t| t.registry()) else {
                return;
            };
            if is_seat(reg, &brick) {
                self.session.board_construct(id, WireBrick::new(&brick));
                self.audio.play(crate::sound::Sound::Tick, 1.0);
            } else {
                self.chat.push("aim at a seat and press E to drive".into());
            }
            return;
        }
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let (eye, dir) = self.aim();
        // What's aimed at, whatever's in hand (the empty hand too).
        let Some(seat) = terrain
            .raycast(eye, dir, crate::build::REACH)
            .map(|(b, _, _)| WireBrick::new(&b))
        else {
            return;
        };
        let reg = terrain.registry();
        if seat
            .brick(reg)
            .and_then(|b| reg.get(b.kind.shape))
            .is_some_and(|s| s.is_seat())
        {
            self.session.board(seat);
            self.audio.play(crate::sound::Sound::Tick, 1.0);
        } else {
            self.chat.push("aim at a seat and press E to drive".into());
        }
    }

    fn undo(&mut self, redo: bool) {
        let op = if redo {
            self.history.redo()
        } else {
            self.history.undo()
        };
        if let Some(op) = op {
            self.edit_sound(op);
            self.session.edit(op);
        }
    }

    /// Go by the settings, as they are now.
    fn apply_options(&mut self) {
        let o = self.menu.options;
        self.audio.volume = o.volume as f32 / 100.0;
        self.audio.weather = o.weather as f32 / 100.0;
        self.fly.mouse = o.mouse as f32 / 100.0;
        self.fly.invert_y = o.invert_y;
        self.camera.fov_y = (o.fov as f32).to_radians();
        if let Some(r) = &mut self.renderer {
            r.set_vsync(o.vsync);
            r.set_far_blur(o.far_blur);
            r.set_light(o.light);
        }
        let reach = if o.light {
            crate::lod::LIGHT_REACH
        } else {
            superbrick_server::STREAM_RADIUS
        };
        crate::lod::set_reach(reach);
        if self.session.is_playing() && self.reach_said != Some(reach) {
            self.reach_said = Some(reach);
            self.session.reach(reach);
        }
        self.inventory.set_touch(self.touch.on);
        self.fit();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(w) = &self.window
            && w.fullscreen().is_some() != o.fullscreen
            && self.fullscreen_set != Some(o.fullscreen)
        {
            // Asked for once: not every window system obliges.
            self.fullscreen_set = Some(o.fullscreen);
            let full = winit::window::Fullscreen::Borderless(None);
            w.set_fullscreen(o.fullscreen.then_some(full));
        }
    }

    /// Behind the menus, a world drifts by (natively; a browser has enough
    /// to do starting up).
    fn show_backdrop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.menu.is_open() || self.renderer.is_none() || self.session.is_playing() {
                return;
            }
            if !self.session.is_backdrop() {
                self.reset_world();
                self.session = Session::backdrop(BACKDROP_SEED);
                self.weather = crate::weather::WeatherState::new(BACKDROP_SEED);
                self.backdrop_since = Instant::now();
            }
            let secs = self.backdrop_since.elapsed().as_secs_f64();
            // (The spawn point is only right once the server has said.)
            self.camera.pos = self.spawn + DVec3::Y * BACKDROP_HEIGHT;
            self.camera.yaw = (0.3 + secs * BACKDROP_TURN) as f32;
            self.camera.pitch = -0.12;
        }
    }

    fn frame(&mut self) -> bool {
        self.apply_options();
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |last| (now - last).as_secs_f32().min(MAX_DT));
        self.last_frame = Some(now);

        if std::mem::take(&mut self.lost) {
            let why = self.session.take_ended();
            self.leave_world();
            self.menu.show(crate::menu::Screen::Message(
                match why {
                    Some(mut why) => {
                        // Servers say it as part of a sentence.
                        if let Some(first) = why.get_mut(..1) {
                            first.make_ascii_uppercase();
                        }
                        why
                    }
                    None => "Lost the connection to the server.".into(),
                },
                Box::new(crate::menu::Screen::Main),
            ));
        }
        self.show_backdrop();
        if let Some((spawn, yaw)) = self.session.take_spawn() {
            let kept = self.session.take_kept();
            if !self.pinned {
                self.camera.pos += spawn - self.spawn;
                if let Some(yaw) = yaw {
                    self.camera.yaw = yaw;
                }
                if let Some(k) = &kept {
                    self.camera.pitch = k.pitch.clamp(-1.57, 1.57);
                }
            }
            self.spawn = spawn;
            // A returning player's hotbar and way of moving; a new one's
            // as they start.
            let reg = ShapeRegistry::builtin();
            self.builder = Builder::new(&reg);
            self.kept_sent = None;
            if let Some(k) = kept {
                self.fly.walking = k.walking;
                self.fly.set_speed(k.speed);
                self.builder.restore(&reg, &k.hotbar);
                self.kept_sent = Some((k, now));
            }
        }
        self.send_kept(false);
        // Gamepads: what they hold, and with a key sensor's settings open,
        // a button pressed or a stick pushed sets it.
        if let Some(k) = self.pads.poll()
            && self.key_panel.is_some()
        {
            self.set_sensor_key(k);
        }
        // The sea as it stands now, for walking and for the view.
        if let (Some(seed), Some((secs, forced))) = (
            self.session.terrain().map(|t| t.seed()),
            self.weather_clock(),
        ) {
            let (x, z) = (self.camera.pos.x, self.camera.pos.z);
            let look = superbrick_worldgen::weather::at(seed, x, z, secs, forced);
            self.session.set_surface(crate::physics::Surface {
                sea: superbrick_worldgen::swell::Sea::felt(seed, x, z, look),
                secs,
                wake: self.wakes.height(x, z),
            });
        }
        let riding = self.session.riding();
        if let Some(push) = self.session.take_shove().filter(|_| riding.is_none()) {
            self.fly.shove(push);
        }
        self.take_tool(riding.is_some());
        if riding.is_some() {
            self.fly.stand();
        }
        if riding.is_none() && self.session.is_playing() {
            let pad = self.pad_on_foot();
            self.fly.set_pad(pad);
            self.fly
                .update(&mut self.camera, dt, self.session.terrain());
            if let Some(push) = self.fly.pushing() {
                self.session.push(push);
            }
        }
        // Before there's anything to draw with, the world can already load.
        let (renderer, early) = (&mut self.renderer, &mut self.early);
        if let Some(r) = renderer {
            early.drain(..).for_each(|event| show_terrain(r, event));
        }
        let update = self.session.update(
            self.camera.pos,
            (self.camera.yaw, self.camera.pitch),
            (self.fly.gear.holding(), self.fly.posture()),
            |event| match renderer {
                Some(r) => show_terrain(r, event),
                None => early.push(event),
            },
        );
        if update.is_err() {
            log::error!("lost connection to the server");
            #[cfg(not(target_arch = "wasm32"))]
            if self.screenshot.is_some() {
                return true;
            }
            self.lost = true;
        }
        let Some(renderer) = &mut self.renderer else {
            return false;
        };

        renderer.set_labels(
            self.animals
                .labels(self.aimed_animal, self.camera.pos)
                .into_iter()
                .chain(
                    self.session.players().map(|(id, at)| {
                        (at.eye + DVec3::Y * LABEL_ABOVE_EYE, self.session.name(id))
                    }),
                )
                .chain(
                    self.gizmo_keys
                        .iter()
                        .map(|&(at, key)| (at, key.to_string())),
                ),
        );
        renderer.advance(dt);
        self.session.constructs_drawn(renderer.constructs_drawn());
        // Now and then: what stands in mooring ropes' way hardly changes.
        self.posts_in -= dt;
        if self.posts_in < 0.0
            && let Some(t) = self.session.terrain()
        {
            self.posts_in = 0.7;
            let ropes = renderer.ropes_near(self.camera.pos);
            let posts = ropes.into_iter().map(|(rope, space)| {
                let mut all = Vec::new();
                t.solid_boxes(space, |b| all.push(b));
                (rope, all)
            });
            renderer.set_posts(posts.collect());
        }
        if let Some(t) = self.session.terrain() {
            renderer.turn(dt as f64, t.spins());
        }

        // Riding: sit in the seat, turning with the vehicle, and send the
        // controls when they change.
        match riding {
            Some(ride) => {
                if let Some((seat, rot)) =
                    renderer.construct_point(ride.id, DVec3::from_array(ride.seat))
                {
                    self.camera.pos = seat + DVec3::Y * SEATED_EYE;
                    let f = rot * DVec3::from_array(ride.forward);
                    let yaw = (-f.x).atan2(-f.z);
                    // Face the way the seat does on getting in, then turn
                    // with the vehicle.
                    match self.ride_yaw {
                        Some(last) => self.camera.yaw += (yaw - last) as f32,
                        None => self.camera.yaw = yaw as f32,
                    }
                    self.ride_yaw = Some(yaw);
                }
                let input = if self.chat.is_typing()
                    || self.panel_open()
                    || (!self.pointer_locked() && self.dev_keys == 0)
                {
                    Default::default()
                } else {
                    let (pad, touch) = (self.pads.input(), self.by_touch(true));
                    superbrick_common::power::Input {
                        keys: self.keys_held.bits() | pad.keys | touch.keys | self.dev_keys,
                        axes: std::array::from_fn(|k| match touch.axes[k] {
                            0 => pad.axes[k],
                            pushed => pushed,
                        }),
                    }
                };
                if input != self.driven {
                    self.driven = input;
                    self.session.drive(input);
                }
            }
            None => {
                self.ride_yaw = None;
                self.driven = Default::default();
            }
        }
        // Everyone else, and the player too when seen from outside.
        let outside = self.view != View::First
            && self.view_camera().pos.distance(self.camera.pos) > VIEW_HIDE_FIGURE;
        let own = Stance {
            // (Going down as smoothly as the view does.)
            eye: self.camera.pos + DVec3::Y * self.fly.bend(),
            yaw: self.camera.yaw as f64,
            pitch: self.camera.pitch as f64,
            seated: riding.is_some(),
            holding: self.fly.gear.holding(),
            posture: self.fly.posture(),
        };
        // The player's own is kept apart from the others' by its number,
        // which the server doesn't give out.
        let all: Vec<(u32, Stance)> = self.session.players().chain([(OWN_FIGURE, own)]).collect();
        self.figures.retain(|id, _| all.iter().any(|p| p.0 == *id));
        for &(id, at) in &all {
            self.figures
                .entry(id)
                .or_insert_with(|| Figure::new(at))
                .step(at, dt as f64);
        }
        // Nor anyone we're standing in: all there'd be to see is their
        // inside.
        let view = self.view_camera();
        let from = view.pos;
        let within: Vec<u32> = (all.iter())
            .filter(|(_, at)| {
                let d = at.eye - from;
                d.with_y(0.0).length() < VIEW_IN_FIGURE && d.y.abs() < 60.0
            })
            .map(|p| p.0)
            .collect();
        for (news, moves) in self.session.take_animals() {
            self.animals.told(news, moves, self.camera.pos);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.animals.is_empty()
            && let Ok(zoo) = std::env::var("SUPERBRICK_ZOO")
        {
            // Dev aid: every animal there is, before the first camera; or
            // only some, if it says from which kind to which.
            let mut n = zoo
                .split(',')
                .map(|v| v.trim().parse::<f64>().unwrap_or(0.0));
            let mut next = || n.next().unwrap_or(0.0);
            let (act, x, y, z) = (next(), next(), next(), next());
            let kinds = match (next() as usize, next() as usize) {
                (_, 0) => 0..usize::MAX,
                (from, to) => from..to,
            };
            // (And how much it leans, as on a slope.)
            let lean = next();
            self.animals
                .zoo(DVec3::new(x, y, z), act as u8, kinds, lean);
        }
        self.animals
            .step(dt as f64, self.camera.pos, self.session.terrain());
        self.audio
            .hear_from(self.camera.pos, self.camera.yaw as f64);
        for (sound, at) in (self.animals.take_heard().into_iter()).chain(self.flocks.take_heard()) {
            self.audio.play_at(sound, at);
        }
        for (at, dir) in self.animals.take_puffs() {
            self.particles.puff(at, dir);
        }
        self.aimed_animal = self.look_at_animal();
        // The player's own hands, if there's a tool in them.
        let mut own_hands = Vec::new();
        if self.view == View::First && riding.is_none() && self.session.is_playing() {
            let view = self.view_camera();
            own_hands = (self.fly.gear).first_person(&view, self.tool_parts, dt as f64);
        }
        let tool_parts = self.tool_parts;
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        let view = crate::animals::View::new(&view, renderer.aspect());
        renderer.set_figures(
            self.figures
                .iter()
                .filter(|&(&id, _)| (id != OWN_FIGURE || outside) && !within.contains(&id))
                .flat_map(|(&id, f)| {
                    let look = if id == OWN_FIGURE { 0 } else { id };
                    f.pose(look).into_iter().chain(f.tool(tool_parts))
                })
                .chain(own_hands)
                .chain(self.animals.placed(&view))
                .chain(self.flocks.placed()),
        );
        let mut treads: Vec<_> = self.figures.values().flat_map(|f| f.treads()).collect();
        let eye = self.camera.pos;
        treads.sort_by(|a, b| {
            let far = |t: &(DVec3, f32)| t.0.distance_squared(eye);
            far(a).total_cmp(&far(b))
        });
        renderer.set_walkers(treads);
        // Dev aid: SUPERBRICK_SCREENSHOT=file.png saves one frame once
        // terrain has loaded, then exits.
        // Dev aid: SUPERBRICK_ACTIONS="P,P,C,P,B" runs building actions one
        // at a time once terrain has settled (P place, B break, M pick, Z
        // undo, Y redo, C colour, R rotate, F walk/fly, W wait half a
        // second, 1-8 shape, TAB next page, T=text say text, F5 next view,
        // H=key hold a key for driving, or W A S D, Space or Ctrl on foot,
        // H=key;secs for that long; TOOL=name take a tool in hand, USE and
        // USE2 press its first and second button, or let go again).
        #[cfg(not(target_arch = "wasm32"))]
        if self.dev_keys_until.is_some_and(|t| now >= t) {
            self.dev_keys = 0;
            self.dev_keys_until = None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.session.is_loaded()
            && self.wait_until.is_none_or(|t| now >= t)
            && let Some(action) = self.actions.pop_front()
        {
            self.session.settle_again();
            match action.as_str() {
                "P" => self.click(MouseButton::Right),
                "B" => self.click(MouseButton::Left),
                "M" => self.click(MouseButton::Middle),
                say if say.starts_with("T=") => self.say(say[2..].to_string()),
                view if view.starts_with("V=") => {
                    // V=yaw,pitch: turn the camera (degrees).
                    let mut it = view[2..].split(';').map(|v| v.trim().parse::<f32>());
                    if let (Some(Ok(yaw)), Some(Ok(pitch))) = (it.next(), it.next()) {
                        self.camera.yaw = yaw.to_radians();
                        self.camera.pitch = pitch.to_radians();
                    }
                }
                take if take.starts_with("TOOL=") => {
                    let shape = (self.session.terrain())
                        .and_then(|t| t.registry().by_name(&take["TOOL=".len()..]));
                    match shape {
                        Some(shape) => self.builder.set_shape(shape),
                        None => log::warn!("no such tool"),
                    }
                }
                "LIE" => self.fly.lie(),
                "USE" => self.fly.gear.toggle_button(false),
                "USE2" => self.fly.gear.toggle_button(true),
                "D" => self.debug = !self.debug,
                "HDR" => {
                    self.menu_action(crate::menu::Action::Hdr);
                }
                "F5" => self.view = self.view.next(),
                "Z" => self.undo(false),
                "Y" => self.undo(true),
                "E" if self.aimed_animal.is_some() => self.greet(),
                "E" => self.ride(),
                // Use the key sensor at the crosshair: its settings.
                "U" => {
                    let b = self.aimed_configurable();
                    if b.is_some() {
                        self.set_key_panel(b);
                    }
                }
                "ESC" if self.panel_open() => self.set_key_panel(None),
                // The open settings panel's sliders, by step.
                set if set.starts_with("M=") => {
                    let steps: Vec<u8> =
                        set[2..].split(';').filter_map(|v| v.parse().ok()).collect();
                    for (k, step) in steps.into_iter().enumerate() {
                        self.set_slider(k, step);
                    }
                }
                // The open key sensor's level, in percent.
                set if set.starts_with("L=") => {
                    if let Ok(pct) = set[2..].parse::<f32>() {
                        self.set_sensor_level(pct / 100.0);
                    }
                }
                hold if hold.starts_with("H=") => {
                    // H=key;seconds: let go after that long (and wait).
                    let mut it = hold[2..].split(';');
                    let name = it.next().unwrap_or_default();
                    self.dev_keys = superbrick_common::power::Key::all()
                        .find(|k| k.name().eq_ignore_ascii_case(name))
                        .map_or(0, |k| k.bit());
                    self.dev_keys_until = it
                        .next()
                        .and_then(|s| s.trim().parse::<f64>().ok())
                        .map(|secs| now + Duration::from_secs_f64(secs));
                    self.wait_until = self.dev_keys_until;
                }
                set if set.starts_with("K=") => {
                    let name = &set[2..];
                    match superbrick_common::power::Key::all()
                        .find(|k| k.name().eq_ignore_ascii_case(name))
                    {
                        Some(k) => self.set_sensor_key(k),
                        None => log::warn!("no key {name:?}"),
                    }
                }
                "G" => self.settle(),
                "C" => drop(self.builder.key(KeyCode::KeyC)),
                "X" => drop(self.builder.key(KeyCode::KeyX)),
                "TAB" => drop(self.builder.key(KeyCode::Tab)),
                "R" => drop(self.builder.key(KeyCode::KeyR)),
                "V" => self.builder.tip(self.tip_axis()),
                "F" => drop(self.fly.key(KeyCode::KeyF, ElementState::Pressed)),
                "W" => self.wait_until = Some(now + Duration::from_millis(500)),
                d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                    let code = [
                        KeyCode::Digit1,
                        KeyCode::Digit2,
                        KeyCode::Digit3,
                        KeyCode::Digit4,
                        KeyCode::Digit5,
                        KeyCode::Digit6,
                        KeyCode::Digit7,
                        KeyCode::Digit8,
                        KeyCode::Digit9,
                    ];
                    let i = (d.as_bytes()[0] - b'1') as usize;
                    if let Some(&c) = code.get(i) {
                        self.builder.key(c);
                    }
                }
                other => log::warn!("unknown action {other:?}"),
            }
        }
        // A held button breaks or places again every so often.
        if let Some((button, at)) = self.held
            && now >= at
        {
            if self.pointer_locked() && !self.chat.is_typing() {
                self.click(button);
                self.held = Some((button, now + REPEAT_EVERY));
            } else {
                self.held = None;
            }
        }
        if self.menu.is_open() {
            if let Some(r) = &mut self.renderer {
                self.menu.hdr = r.hdr().map(crate::post::label);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.menu.lan = self.session.lan();
                }
                self.menu.update();
                let rects = self.menu.draw(r.size(), self.session.is_playing());
                r.set_ui(&rects);
                r.set_overlay_shown(false);
                self.menu_drawn = true;
            }
        } else {
            if std::mem::take(&mut self.menu_drawn)
                && let Some(r) = &mut self.renderer
            {
                r.set_ui(&[]);
            }
            if let Some(r) = &mut self.renderer {
                r.set_overlay_shown(true);
            }
            self.update_ghost();
            self.update_hud();
            if let Some(r) = &mut self.renderer {
                if self.chat.is_typing() {
                    r.set_ui(&self.chat.draw(r.size()));
                    self.chat_drawn = true;
                } else if std::mem::take(&mut self.chat_drawn) {
                    r.set_ui(&[]);
                }
            }
        }
        if let Some(text) = self.clipboard.pasted() {
            if self.menu.is_open() {
                self.menu.paste(&text);
            } else {
                self.chat.type_text(&text);
            }
        }
        let mut chatted = false;
        let said = self.session.take_chat();
        for line in said.into_iter().filter(|_| self.session.is_playing()) {
            self.chat.push(line);
            chatted = true;
        }
        if chatted {
            self.audio.play(crate::sound::Sound::Chat, 1.0);
        }
        let t = (now - self.started).as_secs_f64();
        for (sound, volume) in self.fly.take_sounds() {
            if sound == crate::sound::Sound::Splash {
                self.ripples.add(self.camera.pos, t, volume);
                self.wakes.splash(self.camera.pos, volume);
            }
            self.audio.play(sound, volume);
        }
        for (at, colour) in self.fly.gear.take_chips() {
            self.particles.chip(at, colour.0);
        }
        self.make_ripples(t);
        let debug = self.debug.then(|| self.debug_lines());
        if let Some(renderer) = &mut self.renderer {
            renderer.set_text(&self.chat.lines(now));
            renderer.set_debug_lines(debug.unwrap_or_default());
        }
        // A server only says which world it is once we've joined.
        if let Some(seed) = self.session.seed().filter(|&s| s != self.weather.seed()) {
            self.weather = crate::weather::WeatherState::new(seed);
        }
        let day = self.day();
        let sky = crate::sky::at(day);
        let clock = self.weather_clock();
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        #[cfg(not(target_arch = "wasm32"))]
        let exit = match &self.screenshot {
            Some(path)
                if (self.session.is_loaded()
                    || (!self.session.is_playing()
                        && now - self.started > Duration::from_secs(8)))
                    && self.actions.is_empty()
                    && self.wait_until.is_none_or(|t| now >= t) =>
            {
                renderer.capture_next_frame(path.clone());
                true
            }
            // Dev aid: `SUPERBRICK_SCREENSHOT_AFTER` takes it so many seconds
            // in, loaded or not.
            Some(path)
                if std::env::var("SUPERBRICK_SCREENSHOT_AFTER").is_ok_and(|s| {
                    s.parse()
                        .is_ok_and(|s: f64| (now - self.started).as_secs_f64() > s)
                }) =>
            {
                renderer.capture_next_frame(path.clone());
                true
            }
            _ => false,
        };
        #[cfg(target_arch = "wasm32")]
        let exit = false;
        let quake;
        let sky = {
            let terrain = self.session.terrain();
            let world = terrain.map(|t| (t.registry(), t.world()));
            let (view, sounds) = self
                .weather
                .update(dt as f64, self.camera.pos, clock, world);
            for (sound, volume, at) in sounds {
                self.audio.play_towards(sound, volume, at);
            }
            let mut mix = [0.0; crate::sound::Ambience::ALL.len()];
            if let Some(t) = terrain {
                let out = crate::soundscape::Out {
                    hour: day.rem_euclid(1.0),
                    rain: view.here[1],
                    roofed: self.weather.under_roof(),
                };
                let falls = self.currents.falls();
                mix = self
                    .soundscape
                    .update(dt as f64, self.camera.pos, &out, falls, t);
                for (sound, volume, pan) in self.soundscape.take_calls() {
                    self.audio.play_panned(sound, volume, pan);
                }
            }
            // (Under water there's no weather.)
            if mix[crate::sound::Ambience::Underwater as usize] == 0.0 {
                self.weather.ambience(view.here, &mut mix);
            }
            // The air going by a glider.
            let wind = &mut mix[crate::sound::Ambience::Wind as usize];
            *wind = wind.max(0.9 * self.fly.gear.rush());
            // (Not from in the water, which is one dull sound anyway.)
            self.audio.muffle(self.weather.shut_in());
            self.audio.ambience(mix);
            quake = view.quake as f64;
            let (sky, fog) = crate::weather::sky(sky, &view);
            let (sky, fog) = crate::weather::realm_sky(sky, fog, self.camera.pos.y);
            let sky = crate::weather::firelight(sky, &view);
            let wind = crate::weather::wind(&view) as f64;
            let [_, rain, _, storm] = view.here;
            let out = crate::flocks::Out {
                hour: day.rem_euclid(1.0),
                foul: rain.max(storm) as f64,
            };
            renderer.set_weather(view, fog);
            if let Some(t) = self.session.terrain() {
                self.particles
                    .blow(self.camera.pos, wind, &self.weather, t, dt as f64);
                #[cfg(not(target_arch = "wasm32"))]
                if std::env::var_os("SUPERBRICK_FLOCKS").is_some() {
                    self.flocks
                        .all_come(self.camera.pos, self.camera.yaw as f64, t);
                }
                self.flocks.step(dt as f64, self.camera.pos, &out, t);
            }
            sky
        };
        self.particles.update(dt as f64);
        if let Some(seed) = self.session.terrain().map(|t| t.seed()) {
            let secs = clock.map_or(0.0, |c| c.0);
            let vents = crate::particles::vents_near(seed, self.camera.pos, secs);
            self.particles.vents(self.camera.pos, &vents, dt as f64);
            let far = |v: &&crate::particles::Vent| v.at.distance_squared(self.camera.pos);
            let crater =
                (vents.iter().filter(|v| !v.underwater)).min_by(|a, b| far(a).total_cmp(&far(b)));
            renderer.set_crater(crater.map(|v| (v.at, v.radius as f32)));
            self.particles
                .spray(self.camera.pos, self.currents.falls(), dt as f64);
            if let Some(t) = self.session.terrain() {
                self.particles.lava(self.camera.pos, t, &vents, dt as f64);
            }
        }
        let bits = self.particles.mesh();
        renderer.set_particles(bits.as_ref().map(|(o, m)| (*o, m)));
        let mut view = self.view_camera();
        // The ground shaking (only what's seen: aiming stays steady).
        if quake > 0.0 {
            let shake = |a: f64, b: f64| 0.6 * (a * t).sin() + 0.4 * (b * t).sin();
            view.pos +=
                DVec3::new(shake(41.0, 67.0), shake(53.0, 79.0), shake(47.0, 71.0)) * (2.5 * quake);
            view.pitch += (0.005 * quake * shake(37.0, 61.0)) as f32;
            view.yaw += (0.004 * quake * shake(33.0, 57.0)) as f32;
        }
        let underwater = self
            .session
            .terrain()
            .and_then(|terrain| crate::water::under(terrain, view.pos));
        let detail = self.session.terrain().map(|t| t.detail());
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        renderer.set_water(t, self.ripples.live(t), underwater);
        renderer.set_detail(detail.unwrap_or_default());
        if let Some(t) = self.session.terrain() {
            renderer.set_whole(t.whole());
        }
        let pushes = self.session.take_waves();
        if let Some(terrain) = self.session.terrain() {
            self.wakes.update(terrain, view.pos, dt as f64, &pushes);
            self.currents
                .update(terrain.seed(), terrain.world(), view.pos);
        }
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        renderer.set_waves(self.wakes.take());
        renderer.set_currents(self.currents.take());
        if let (Some(seed), Some((secs, forced))) =
            (self.session.terrain().map(|t| t.seed()), clock)
        {
            let (x, z) = (view.pos.x, view.pos.z);
            let look = superbrick_worldgen::weather::at(seed, x, z, secs, forced);
            let sea = superbrick_worldgen::swell::Sea::at(seed, x, z, look);
            let warmth = superbrick_worldgen::biome::water_warmth(seed, x, z);
            renderer.set_swell(&sea, (x, z), secs, warmth);
        }
        renderer.set_crosshair(self.view != View::Front);
        renderer.render(&view, sky);
        // Said once the report's screenshot is taken, so it isn't in it.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(dir) = self.report_note.take() {
            self.chat.push(format!("report saved to {dir}"));
        }

        self.title.frames += 1;
        let since = now - *self.title.since.get_or_insert(now);
        if since >= Duration::from_secs(1) {
            let fps = self.title.frames as f64 / since.as_secs_f64();
            let (sections, quads, studs) = renderer.stats();
            let loading = if self.session.is_loaded() {
                ""
            } else {
                ", loading"
            };
            log::debug!("{fps:.0} fps, {sections} sections, {quads} quads, {studs} studs{loading}");
            if let Some(window) = &self.window {
                window.set_title(&format!(
                    "{} - {fps:.0} fps, {sections} sections, {:.2}M quads, {:.2}M studs{loading}",
                    superbrick_common::GAME_NAME,
                    quads as f64 / 1e6,
                    studs as f64 / 1e6,
                ));
            }
            self.title = TitleStats {
                frames: 0,
                since: Some(now),
                fps,
            };
        }
        exit
    }
}

/// Have `renderer` draw what's changed about the terrain.
fn show_terrain(renderer: &mut Renderer, event: TerrainEvent) {
    match event {
        TerrainEvent::Upload(pos, mesh) => renderer.upload_section(pos, &mesh),
        TerrainEvent::Remove(pos) => renderer.remove_section(pos),
        TerrainEvent::Turners(pos, turners) => renderer.set_turners(pos, turners),
        TerrainEvent::UploadLod(key, lod) => renderer.upload_lod(key, &lod),
        TerrainEvent::RemoveLod(key) => renderer.remove_lod(key),
        TerrainEvent::Construct(id, centre, meshes, turners) => {
            renderer.add_construct(id, centre, &meshes, &turners)
        }
        TerrainEvent::ConstructMove(id, offset, rot) => renderer.move_construct(id, offset, rot),
        TerrainEvent::ConstructSettle(id, offset, rot) => {
            renderer.settle_construct(id, offset, rot, crate::terrain::SETTLE_GLIDE)
        }
        TerrainEvent::ConstructGone(id) => renderer.remove_construct(id),
        TerrainEvent::Moored(id, ropes) => renderer.moor_construct(id, ropes),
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

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // Only create the window once; `resumed` can fire again on some platforms.
        let Some(proxy) = self.proxy.take() else {
            return;
        };

        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes().with_title(superbrick_common::GAME_NAME);
        #[cfg(target_arch = "wasm32")]
        {
            use winit::platform::web::WindowAttributesExtWebSys;
            attrs = attrs.with_append(true);
        }

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create window"),
        );
        self.window = Some(window.clone());

        let display = event_loop.owned_display_handle();
        #[cfg(not(target_arch = "wasm32"))]
        let hdr = std::env::var("SUPERBRICK_HDR")
            .ok()
            .and_then(|v| v.parse().ok());
        #[cfg(target_arch = "wasm32")]
        let hdr = None;
        let hdr = hdr.or_else(crate::worlds::hdr);
        let init = async move {
            let renderer = match Renderer::new(window, display, hdr).await {
                Ok(r) => r,
                #[cfg(target_arch = "wasm32")]
                Err(err) => {
                    log::error!("failed to initialise renderer: {err:?}");
                    show_page_error("SuperBrick needs a browser with WebGPU.");
                    return;
                }
                #[cfg(not(target_arch = "wasm32"))]
                Err(err) => panic!("failed to initialise renderer: {err:?}"),
            };
            // Fails only if the event loop already exited.
            let _ = proxy.send_event(UserEvent::RendererReady(renderer));
        };

        #[cfg(not(target_arch = "wasm32"))]
        pollster::block_on(init);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(init);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::RendererReady(mut renderer) => {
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
                self.tool_parts = parts.len();
                parts.extend(crate::tools::show::parts());
                renderer.set_figure_parts(&parts);
                self.renderer = Some(renderer);
            }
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
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if size.width > 0 {
                    self.fit();
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                let held = mods.state();
                self.mods = crate::chat::Mods {
                    // (Or Command, on a Mac. With Alt it's AltGr, which types.)
                    control: (held.control_key() && !held.alt_key()) || held.super_key(),
                    shift: held.shift_key(),
                };
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.physical_key == PhysicalKey::Code(KeyCode::F11)
                    && cfg!(not(target_arch = "wasm32")) =>
            {
                if event.state == ElementState::Pressed && !event.repeat {
                    self.menu.options.fullscreen = !self.menu.options.fullscreen;
                    self.menu.options.save();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if self.menu.is_open() {
                    if self.mods.control {
                        let paste = event.physical_key == PhysicalKey::Code(KeyCode::KeyV);
                        if paste && event.state == ElementState::Pressed {
                            self.clipboard.ask();
                        }
                        return;
                    }
                    if event.state == ElementState::Pressed
                        && let Some(a) = self.menu.key(&event.logical_key, event.text.as_deref())
                        && self.menu_action(a)
                    {
                        event_loop.exit();
                    }
                    return;
                }
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let pressed = event.state == ElementState::Pressed;
                self.keys_held.key(code, pressed);
                if self.settings_panel.is_some() {
                    // Open: arrows set it, E or Escape shuts it.
                    if pressed {
                        match code {
                            KeyCode::KeyE | KeyCode::Escape if !event.repeat => {
                                self.set_key_panel(None)
                            }
                            c => self.settings_key(c),
                        }
                    }
                    return;
                }
                if self.key_panel.is_some() {
                    // Open: a key sets it, E or Escape shuts it.
                    if pressed && !event.repeat {
                        match code {
                            KeyCode::KeyE | KeyCode::Escape => self.set_key_panel(None),
                            c => {
                                if let Some(k) = crate::keys::of(c) {
                                    self.set_sensor_key(k);
                                }
                            }
                        }
                    }
                    return;
                }
                if self.chat.is_typing() {
                    if !pressed {
                        return;
                    }
                    use crate::chat::Ask;
                    match self.chat.key(code, event.text.as_deref(), self.mods) {
                        Ask::Nothing => {}
                        Ask::Copy(text) => self.clipboard.copy(text),
                        Ask::Paste => self.clipboard.ask(),
                        Ask::Send(line) => {
                            self.set_grab(true);
                            self.say(line);
                        }
                        Ask::Close => self.set_grab(true),
                    }
                    return;
                }
                if pressed
                    && !event.repeat
                    && self.pointer_locked()
                    && matches!(code, KeyCode::KeyT | KeyCode::Enter)
                {
                    self.chat.open();
                    // The mouse is for the chat now, as in a menu.
                    self.held = None;
                    self.fly.release_all();
                    self.set_grab(false);
                    return;
                }
                if pressed && !event.repeat && code == KeyCode::F3 {
                    self.debug = !self.debug;
                    return;
                }
                if pressed && !event.repeat && code == KeyCode::F5 {
                    self.view = self.view.next();
                    return;
                }
                if self.inventory.is_open() {
                    // Open: E or Escape closes it; the hotbar keys still
                    // work, the walking ones don't.
                    if pressed && !event.repeat {
                        match code {
                            KeyCode::KeyE | KeyCode::Escape => self.set_inventory(false),
                            _ => {
                                if self.builder.key(code) {
                                    self.audio.play(crate::sound::Sound::Tick, 1.0);
                                }
                            }
                        }
                    }
                    return;
                }
                if pressed && !event.repeat && code == KeyCode::KeyE && !self.pointer_locked() {
                    // With the pointer already free (after Escape, say).
                    self.set_inventory(true);
                    return;
                }
                if code == KeyCode::Escape && event.state == ElementState::Pressed {
                    self.set_grab(false);
                    self.fly.release_all();
                    self.pause();
                } else if self.pointer_locked()
                    && !self.fly.key(code, event.state)
                    && event.state == ElementState::Pressed
                    && !event.repeat
                {
                    match code {
                        KeyCode::Tab if self.mods.shift => {
                            self.builder.page_back();
                            self.audio.play(crate::sound::Sound::Tick, 1.0);
                        }
                        KeyCode::KeyZ => self.undo(false),
                        KeyCode::KeyY => self.undo(true),
                        KeyCode::KeyE => {
                            if !self.use_aimed() {
                                self.set_inventory(true);
                            }
                        }
                        KeyCode::KeyG => self.settle(),
                        KeyCode::KeyV => {
                            self.builder.tip(self.tip_axis());
                            self.audio.play(crate::sound::Sound::Tick, 1.0);
                        }
                        KeyCode::KeyM => {
                            self.audio.muted = !self.audio.muted;
                            let state = if self.audio.muted { "off" } else { "on" };
                            self.chat.push(format!("sound {state}"));
                        }
                        _ => {
                            if self.builder.key(code) {
                                self.audio.play(crate::sound::Sound::Tick, 1.0);
                            }
                        }
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let at = self.on_screen(position);
                self.point(at);
            }
            WindowEvent::CursorLeft { .. } => {
                self.inventory.cursor = None;
                self.menu.cursor = None;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed && std::mem::take(&mut self.touch.on) {
                    // Someone's got a mouse after all: it's caught anew.
                    self.touch.let_go();
                    self.grabbed = false;
                }
                if self.mouse(state == ElementState::Pressed, button) {
                    event_loop.exit();
                }
            }
            WindowEvent::Touch(touch) => {
                if self.touched(touch) {
                    event_loop.exit();
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.chat.is_typing() => {
                self.chat.wheel(match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                });
            }
            WindowEvent::MouseWheel { delta, .. } if self.menu.is_open() => {
                self.menu.scroll(match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                });
            }
            WindowEvent::MouseWheel { delta, .. }
                if self.fly.sprinting() && !self.inventory.is_open() =>
            {
                // Control and the wheel: how fast to fly.
                self.fly.scroll(delta);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // The wheel moves along the hotbar, a notch a slot (a
                // touchpad's pixels add up to notches).
                self.wheel += match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
                };
                let steps = self.wheel.trunc();
                self.wheel -= steps;
                if steps != 0.0 {
                    self.builder.scroll(steps as i32);
                    self.audio.play(crate::sound::Sound::Tick, 1.0);
                }
            }
            WindowEvent::Focused(false) => {
                self.held = None;
                self.keys_held.clear();
                let was = self.grabbed;
                self.set_grab(false);
                self.fly.release_all();
                self.touch.let_go();
                // (Asking for text takes it too, by touch.)
                if was && !self.touch.on {
                    self.pause();
                }
            }
            WindowEvent::RedrawRequested => {
                if self.frame() {
                    event_loop.exit();
                }
                // SUPERBRICK_FPS=n caps the frame rate below the display's.
                #[cfg(not(target_arch = "wasm32"))]
                let limit = match self.menu.options.fps {
                    0 => None,
                    n => Some(Duration::from_secs_f64(1.0 / n as f64)),
                };
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(min) = self.min_frame.or(limit) {
                    let next = self.frame_due.map_or(Instant::now(), |d| d + min);
                    let now = Instant::now();
                    if next > now {
                        std::thread::sleep(next - now);
                    }
                    // Don't try to catch up after a slow frame.
                    self.frame_due = Some(next.max(now));
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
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
fn show_page_error(text: &str) {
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

/// What colour a new cable is: wires black, fibres (drawn lit or dark)
/// grey, belts dark grey rubber.
fn cable_colour(kind: CableKind) -> superbrick_common::shape::Colour {
    match kind {
        CableKind::Wire => superbrick_common::colour::BLACK,
        CableKind::Fiber => superbrick_common::colour::LIGHT_GREY,
        CableKind::Belt => superbrick_common::colour::DARK_GREY,
        CableKind::Rope => superbrick_common::colour::TAN,
    }
}
