//! SuperBrick client: windowing, input and rendering.
//!
//! Rendering goes through `wgpu`, which uses Vulkan natively and WebGPU
//! in the browser, so one renderer serves both targets.

#[cfg(any(target_arch = "wasm32", test))]
mod alloc;
mod animals;
mod app;
mod avatar;
mod build;
mod cables;
mod camera;
mod chat;
mod clipboard;
mod clouds;
mod far_lights;
mod flocks;
mod font;
mod gamepad;
mod gi;

mod gizmo;
mod gpu_times;
mod inventory;
mod jobs;
mod keep;
mod keypanel;
mod settings;

mod keys;

mod light;
mod lit;
mod lod;
mod menu;
mod mesh;
mod online;
mod options;
mod particles;
mod peaks;
mod physics;
mod post;
mod power;
mod renderer;
#[cfg(not(target_arch = "wasm32"))]
mod report;
mod session;
use superbrick_common::sky;
mod profile;
mod servers;
mod shaders;
mod sky_gpu;
mod sound;
mod soundscape;
mod storm;
mod terrain;
mod tools;
mod touch;
mod ui;
mod water;
mod weather;
#[cfg(target_arch = "wasm32")]
mod webnet;
#[cfg(target_arch = "wasm32")]
mod webpipes;
#[cfg(target_arch = "wasm32")]
mod websave;
#[cfg(target_arch = "wasm32")]
mod webserver;
#[cfg(target_arch = "wasm32")]
mod webthreads;
mod worlds;

pub use app::run;

/// The version, if this is one of the builds people download or the
/// browser build beside them (tools/release/build.sh).
const RELEASE: Option<&str> = option_env!("SUPERBRICK_RELEASE");

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOCATOR: alloc::PerThread = alloc::PerThread;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub async fn wasm_start() {
    // Every worker starts here too, but there's no game to start in one.
    if web_sys::window().is_none() {
        return;
    }
    console_error_panic_hook::set_once();
    console_log::init_with_level(log::Level::Info).expect("failed to init logger");
    webthreads::init();
    if let Err(err) = run() {
        log::error!("{err:?}");
    }
}
