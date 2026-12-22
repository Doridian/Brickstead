//! SuperBrick client: windowing, input and rendering.
//!
//! Rendering goes through `wgpu`, which uses Vulkan natively and WebGPU
//! in the browser, so one renderer serves both targets.

mod app;
mod avatar;
mod build;
mod cables;
mod camera;
mod chat;
mod clipboard;
mod clouds;
mod font;
mod gamepad;

mod gizmo;
mod gpu_times;
mod inventory;
mod jobs;
mod keep;
mod keypanel;
mod settings;

mod keys;

mod light;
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
mod sky_gpu;
mod sound;
mod terrain;
mod ui;
mod water;
mod weather;
#[cfg(target_arch = "wasm32")]
mod webnet;
#[cfg(target_arch = "wasm32")]
mod websave;
#[cfg(target_arch = "wasm32")]
mod webserver;
mod worlds;

pub use app::run;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub async fn wasm_start() {
    console_error_panic_hook::set_once();
    console_log::init_with_level(log::Level::Info).expect("failed to init logger");
    // In a Web Worker (see web/worker.js) there's no game to start.
    if web_sys::window().is_none() {
        return;
    }
    if let Err(err) = run() {
        log::error!("{err:?}");
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WORKER: std::cell::OnceCell<std::sync::Arc<jobs::Context>> =
        const { std::cell::OnceCell::new() };
}

/// Set up a Web Worker for the world with this seed (in two halves, as
/// JavaScript numbers can't hold it).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn worker_init(seed_lo: u32, seed_hi: u32) {
    let seed = seed_lo as u64 | (seed_hi as u64) << 32;
    WORKER.with(|w| {
        let _ = w.set(jobs::context(seed));
    });
}

/// Run one job in a Web Worker: bytes in, bytes out (`jobs::web`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn worker_run(job: &[u8]) -> Vec<u8> {
    WORKER.with(|w| jobs::web::run(w.get().expect("worker_init first"), job))
}

/// Run the singleplayer server in this Web Worker (see `webserver`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn server_main(seed_lo: u32, seed_hi: u32, dir: String) {
    webserver::serve(dir, seed_lo as u64 | (seed_hi as u64) << 32).await;
}

/// Bytes from the game for the server worker.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn server_feed(bytes: &[u8]) {
    webserver::feed(bytes);
}
