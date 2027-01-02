//! Starting: what to begin with, a world, a server or the menu.

use std::collections::HashMap;

use brickstead_common::orientation::Dir;
use brickstead_common::shape::ShapeRegistry;
use glam::DVec3;
use web_time::Instant;
use winit::event_loop::EventLoop;

use super::aim::View;
use super::dev::{self, Dev};
use super::{App, TitleStats, UserEvent};
use crate::build::Builder;
use crate::camera::{Camera, FlyController};
use crate::session::Session;
use crate::ui::menu::running::Sheet;
use crate::ui::menu::{Menu, Screen};
use crate::worlds::WorldInfo;

/// The world a dev run plays unless it says which.
pub(super) const DEFAULT_SEED: u64 = 1;

pub fn run() -> anyhow::Result<()> {
    let started = Instant::now();
    let mut event_loop = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    if dev::hidden().is_some() {
        // Not in the Dock either, nor taking the keyboard from others.
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        event_loop
            .with_activation_policy(ActivationPolicy::Prohibited)
            .with_activate_ignoring_other_apps(false);
    }
    let event_loop = event_loop.build()?;
    // Start where singleplayer would spawn; the camera moves by however far
    // the server's spawn turns out to be from that, when it arrives. (For the
    // menu, any will do, and working it out would hold up the window.)
    let world = dev::world();
    let seed = world.as_ref().map_or(DEFAULT_SEED, |w| w.seed);
    let nowhere = world.is_none() && dev::asked_at_home("camera").is_none();
    let ground_y = if nowhere && cfg!(not(target_arch = "wasm32")) {
        0
    } else {
        brickstead_worldgen::WorldGen::new(seed, &ShapeRegistry::builtin()).surface_height(0, 0)
    };
    let spawn = DVec3::new(
        0.0,
        (ground_y + brickstead_server::SPAWN_HEIGHT) as f64,
        0.0,
    );
    let mut dev = Dev::read();
    let camera = start_camera(spawn, &mut dev)?;
    // Started again for a new version, it goes on where it was.
    let back = super::updating::Way::take();
    let session = match back {
        Some(_) => Session::idle(),
        None => start_session(world.as_ref())?,
    };
    let mut app = App::new(dev, session, (spawn, camera), seed);
    app.started = started;
    app.touch.on = app.dev.touch;
    #[cfg(target_arch = "wasm32")]
    {
        // (To ask for its password, or join it again.)
        app.joined = linked();
        app.plans.files.hear_drops();
        crate::web::newer::watch();
    }
    #[cfg(not(target_arch = "wasm32"))]
    app.updating.start();
    if let Some(way) = back {
        app.go_back(way);
    }
    app.proxy = Some(event_loop.create_proxy());

    #[cfg(not(target_arch = "wasm32"))]
    {
        event_loop.run_app(&mut app)?;
        if let Some(next) = app.updating.next.take() {
            drop(app);
            next.start()?;
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
    }
    Ok(())
}

impl App {
    /// The game as it starts, without a window yet: in `session` (the
    /// world of `seed`), its camera placed for a spawn point.
    pub(super) fn new(
        dev: Dev,
        session: Session,
        (spawn, camera): (DVec3, Camera),
        seed: u64,
    ) -> Self {
        Self {
            audio: crate::sound::Audio::new(dev.muted),
            menu: start_menu(session.is_playing()),
            dev,
            times: brickstead_common::times::Steps::new(
                dev::asked("frame_times").is_some(),
                web_time::Duration::from_secs(1),
            ),
            report_said: Default::default(),
            reporting: None,
            shown: false,
            frame_due: None,
            wheel: 0.0,
            lost: false,
            joined: None,
            rejoin: None,
            own: None,
            updating: Default::default(),
            ripples: Default::default(),
            wakes: Default::default(),
            currents: Default::default(),
            waded: None,
            construct_ripples: Default::default(),
            proxy: None,
            window: None,
            #[cfg(not(target_arch = "wasm32"))]
            loading: None,
            renderer: None,
            early: Vec::new(),
            session,
            spawn,
            weather: crate::weather::WeatherState::new(seed),
            started: Instant::now(),
            title: TitleStats::default(),
            camera,
            fly: FlyController::default(),
            kept_sent: None,
            builder: Builder::new(&ShapeRegistry::builtin()),
            history: crate::build::History::default(),
            shaping: Default::default(),
            chat: crate::ui::chat::Chat::default(),
            told_of_doors: false,
            told_of_pumps: false,
            told_of_views: false,
            #[cfg(not(target_arch = "wasm32"))]
            backdrop_since: Instant::now(),
            fullscreen_set: None,
            plans: Default::default(),
            clipboard: Default::default(),
            mods: Default::default(),
            survive: Default::default(),
            wilds: Default::default(),
            particles: Default::default(),
            fights: Default::default(),
            packs: Default::default(),
            bolts: Default::default(),
            held: None,
            touch: crate::input::touch::Touch::new(),
            turning: None,
            reach_said: None,
            entered: None,
            ride_yaw: None,
            hotbar_shown: None,
            inventory: dev::inventory(),
            panel: None,
            list_held: false,
            keys_held: Default::default(),
            down: Vec::new(),
            told_inventory: false,
            pads: crate::input::gamepad::Pads::new(),
            pad_keys: 0,
            eye_open: None,
            damp: 0.0,
            figures: HashMap::new(),
            animals: Default::default(),
            flocks: Default::default(),
            whales: Default::default(),
            sealife: Default::default(),
            soundscape: Default::default(),
            posts_in: 0.0,
            tool_parts: 0,
            tools_known: Vec::new(),
            drift_told: false,
            aimed_animal: None,
            aimed_sea: None,
            holds_on: None,
            icons_shown: None,
            book: Default::default(),
            makes: None,
            goals: Default::default(),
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
        }
    }
}

/// The camera at `spawn`, or where BRICKSTEAD_CAMERA="dx,dy,dz,yaw,pitch"
/// puts it (units relative to spawn, degrees).
fn start_camera(spawn: DVec3, dev: &mut Dev) -> anyhow::Result<Camera> {
    let mut camera = Camera::new(spawn);
    let Some(spec) = dev::asked_at_home("camera") else {
        return Ok(camera);
    };
    // "@x,y,z,yaw,pitch": absolute, as `/report` writes it, and kept there
    // whatever spawn the server sends.
    let spec = match spec.strip_prefix('@') {
        Some(rest) => {
            dev.pinned = true;
            rest
        }
        None => &spec,
    };
    let v: Vec<f64> = spec
        .split(',')
        .map(|x| x.trim().parse())
        .collect::<Result<_, _>>()?;
    anyhow::ensure!(v.len() == 5, "BRICKSTEAD_CAMERA needs 5 numbers");
    let at = DVec3::new(v[0], v[1], v[2]);
    camera.pos = if dev.pinned { at } else { spawn + at };
    camera.yaw = (v[3] as f32).to_radians();
    camera.pitch = (v[4] as f32).to_radians();
    Ok(camera)
}

/// The server asked for (BRICKSTEAD_CONNECT=https://host:port, with
/// BRICKSTEAD_CERT_HASH only if it has that certificate or we know it; in the browser
/// ?connect=https://host:port&hash=<hex>), with its key after a # or in
/// BRICKSTEAD_KEY (?key=), or else `world`, or nothing yet.
#[cfg_attr(target_arch = "wasm32", expect(clippy::unnecessary_wraps))]
fn start_session(world: Option<&WorldInfo>) -> anyhow::Result<Session> {
    if let Some(place) = dev::asked("connect") {
        use brickstead_common::auth;
        let bad = "that's no server's key: it should be 64 digits and letters from a to f";
        let place = match dev::asked("key") {
            Some(key) => format!("{place}#{key}"),
            None => place,
        };
        let Some((address, key)) = auth::split_key(&place) else {
            #[cfg(not(target_arch = "wasm32"))]
            anyhow::bail!(bad);
            #[cfg(target_arch = "wasm32")]
            {
                log::error!("{bad}");
                return Ok(Session::idle());
            }
        };
        let url = crate::worlds::server_url(address);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let cert = dev::asked("cert_hash").map(|h| brickstead_server::net::parse_hash(&h));
            return Session::connect(&url, key, cert.transpose()?, dev::asked("password"));
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Ok(Session::connect(&url, key, linked_cert(), None));
        }
    }
    Ok(world.map_or_else(Session::idle, Session::singleplayer))
}

/// The certificate of the server a link is for.
#[cfg(target_arch = "wasm32")]
fn linked_cert() -> Option<brickstead_common::auth::CertHash> {
    brickstead_common::auth::unhex(&dev::asked("hash")?)
}

/// The server whose link brought us here, if one did.
#[cfg(target_arch = "wasm32")]
fn linked() -> Option<super::rejoin::Joined> {
    use brickstead_common::auth;
    let place = dev::asked("connect")?;
    let (address, key) = auth::split_key(&place)?;
    Some(super::rejoin::Joined {
        address: address.to_string(),
        key: key.or_else(|| auth::unhex(&dev::asked("key")?)),
        cert: linked_cert(),
    })
}

/// The main menu, unless we're playing already, or the one asked for with
/// BRICKSTEAD_MENU=main|worlds|create|servers|public|join|account|settings|graphics|keys|keys-taken|pause|
/// open|password|mode|rules|players
/// (?menu= in the browser), for screenshots.
fn start_menu(playing: bool) -> Menu {
    let mut menu = if playing { Menu::closed() } else { Menu::new() };
    #[cfg(target_arch = "wasm32")]
    if crate::web::page::can_fill_screen() {
        menu.fill = Some(crate::web::page::can_hold_keys());
    }
    if let Some(m) = dev::asked("menu") {
        menu.show(match m.as_str() {
            "worlds" => Screen::Worlds,
            "create" => Screen::Create {
                name: "New world".into(),
                seed: String::new(),
                mode: brickstead_common::rules::Mode::Survival,
            },
            "servers" => Screen::Servers { public: false },
            "public" => Screen::Servers { public: true },
            "account" => Screen::account(),
            "settings" => Screen::Settings(Box::new(Screen::Main)),
            "graphics" => Screen::Graphics(Box::new(Screen::Main)),
            "keys" | "keys-taken" => Screen::Keys(Box::new(Screen::Main)),
            "join" => Screen::Join {
                address: "example.org:4433".into(),
                hash: String::new(),
            },
            "pause" => Screen::Pause,
            "open" => Screen::Open {
                password: String::new(),
            },
            "password" => Screen::Password {
                server: ("example.org:4433".into(), None, None),
                password: String::new(),
                wrong: false,
            },
            "mode" => Screen::Running(Sheet::Mode),
            "rules" => Screen::Running(Sheet::Rules),
            "players" => Screen::Running(Sheet::Players),
            _ => Screen::Main,
        });
        if m == "keys-taken" {
            menu.ask_for_taken();
        }
    }
    menu
}
