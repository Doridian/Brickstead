// No console window beside the game.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    brickstead_client::run()
}

// The web build starts from `wasm_start` in lib.rs instead.
#[cfg(target_arch = "wasm32")]
fn main() {}
