//! Brickstead client: windowing, input and rendering.
//!
//! Rendering goes through `wgpu`, which uses Vulkan natively (Metal on
//! macOS) and WebGPU in the browser, so one renderer serves them all.

mod airmap;
mod animals;
mod app;
mod avatar;
mod bolts;
mod build;
mod cables;
mod camera;
mod clouds;
mod cooling;
mod cracks;
mod damp;
mod eyes;
mod far_lights;
mod files;
mod flocks;
mod flood;
mod gi;
mod glide;
mod gpu_times;
mod graphics;
mod hidden;
mod hulls;
mod input;
mod jobs;
mod keep;
mod light;
mod lit;
mod lit_air;
mod lod;
mod mesh;
mod net;
mod packs;
mod particles;
mod peaks;
mod physics;
mod plans;
mod post;
mod power;
mod renderer;
mod sealife;
mod seasons;
mod session;
mod shaders;
mod shaping;
mod sight;
mod sky_gpu;
mod smooth;
mod sound;
mod soundscape;
mod storm;
mod terrain;
mod times;
mod tools;
mod trails;
mod trickle;
mod ui;
#[cfg(not(target_arch = "wasm32"))]
mod update;
mod water;
mod weather;
#[cfg(any(target_arch = "wasm32", test))]
mod web;
mod whales;
mod worlds;

use brickstead_common::sky;

pub use app::run;

/// The version, if this is one of the builds people download or the
/// browser build beside them (tools/release/build.sh).
const RELEASE: Option<&str> = option_env!("BRICKSTEAD_RELEASE");

#[cfg(target_arch = "wasm32")]
#[global_allocator]
static ALLOCATOR: web::alloc::PerThread = web::alloc::PerThread;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub async fn wasm_start() {
    // Every worker starts here too, but there's no game to start in one.
    if web_sys::window().is_none() {
        return;
    }
    console_error_panic_hook::set_once();
    console_log::init_with_level(log::Level::Info).expect("failed to init logger");
    web::threads::init();
    if let Err(err) = run() {
        log::error!("{err:?}");
    }
}
