//! Small texts kept between runs: natively files in the saves folder, in
//! the browser local storage.

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
mod store {
    use std::io::ErrorKind;

    /// What was kept as `name`, if anything.
    pub fn read(name: &str) -> Option<String> {
        let path = crate::worlds::root().join(name);
        match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(err) => {
                if err.kind() != ErrorKind::NotFound {
                    log::warn!("can't read {}: {err}", path.display());
                }
                None
            }
        }
    }

    /// Keep `text` as `name`: written beside, then moved over.
    pub fn write(name: &str, text: &str) {
        let root = crate::worlds::root();
        let (path, new) = (root.join(name), root.join(format!("{name}.new")));
        let saved = std::fs::create_dir_all(&root)
            .and_then(|()| std::fs::write(&new, text))
            .and_then(|()| std::fs::rename(&new, &path));
        if let Err(err) = saved {
            log::warn!("can't write {}: {err}", path.display());
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod store {
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub fn read(name: &str) -> Option<String> {
        storage()?.get_item(&format!("brickstead-{name}")).ok()?
    }

    pub fn write(name: &str, text: &str) {
        let kept = storage().map(|s| s.set_item(&format!("brickstead-{name}"), text));
        if !matches!(kept, Some(Ok(()))) {
            log::warn!("the browser doesn't let us keep {name}");
        }
    }
}

/// Tests leave the saves alone.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod store {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static KEPT: RefCell<HashMap<String, String>> = RefCell::default();
    }

    pub fn read(name: &str) -> Option<String> {
        KEPT.with_borrow(|k| k.get(name).cloned())
    }

    pub fn write(name: &str, text: &str) {
        KEPT.with_borrow_mut(|k| k.insert(name.into(), text.into()));
    }
}

pub use store::*;

/// What was kept as `name`, from JSON. If it makes no sense it's set aside
/// rather than lost when `name` is next written.
pub fn read_json<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    let text = read(name)?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(err) => {
            log::error!("{name} can't be read, so it's set aside as {name}.bad: {err}");
            write(&format!("{name}.bad"), &text);
            None
        }
    }
}

pub fn write_json(name: &str, value: &impl serde::Serialize) {
    write(
        name,
        &serde_json::to_string_pretty(value).expect("plain data"),
    );
}
