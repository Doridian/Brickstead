//! SuperBrick client: windowing, input and rendering.
//!
//! Rendering goes through `wgpu`, which uses Vulkan natively and WebGPU
//! in the browser, so one renderer serves both targets.

mod app;
mod avatar;
mod build;
mod camera;
mod jobs;
mod lod;
mod mesh;
mod physics;
mod renderer;
mod session;
mod sky;
mod terrain;
#[cfg(target_arch = "wasm32")]
mod webnet;
#[cfg(target_arch = "wasm32")]
mod websave;

pub use app::run;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub async fn wasm_start() {
    console_error_panic_hook::set_once();
    console_log::init_with_level(log::Level::Info).expect("failed to init logger");
    websave::load(app::SEED).await;
    if let Err(err) = run() {
        log::error!("{err:?}");
    }
}
