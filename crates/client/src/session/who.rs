//! Who's playing in their own worlds.

use brickstead_common::auth::{hex, new_account_id, unhex};
use brickstead_common::protocol::PlayerId;

/// This player's lasting id in their own worlds, made up the first time and
/// kept (servers know players by their keys, `net/profile.rs`): natively
/// in `player-id` in the saves folder, in the browser in local storage.
pub(super) fn player_id() -> PlayerId {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let root = crate::worlds::root();
        let path = root.join("player-id");
        if cfg!(test) {
            return new_account_id(); // Tests leave the saves alone.
        }
        if let Some(id) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| unhex(s.trim()))
        {
            return id;
        }
        let id = new_account_id();
        let saved = std::fs::create_dir_all(&root).and_then(|()| std::fs::write(&path, hex(&id)));
        if let Err(err) = saved {
            log::error!("can't save {}: {err}", path.display());
        }
        id
    }
    #[cfg(target_arch = "wasm32")]
    {
        let storage = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
        let key = "brickstead-player-id";
        if let Some(id) = storage
            .as_ref()
            .and_then(|s| s.get_item(key).ok().flatten())
            .and_then(|s| unhex(s.trim()))
        {
            return id;
        }
        let id = new_account_id();
        if let Some(s) = storage {
            let _ = s.set_item(key, &hex(&id));
        }
        id
    }
}
