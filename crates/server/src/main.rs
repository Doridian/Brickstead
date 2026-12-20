//! Dedicated server. A placeholder for now; multiplayer comes later.

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    log::info!(
        "{} server starting (nothing to do yet)",
        superbrick_common::GAME_NAME
    );
    Ok(())
}
