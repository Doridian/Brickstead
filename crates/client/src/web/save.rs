//! Singleplayer saves in the browser: the world's files live in memory
//! (`region::MemBackend`), loaded from the origin-private file system
//! before playing and copied back to it whenever they change.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use brickstead_common::region::{MemFiles, SharedFiles};
use js_sys::{Array, Uint8Array};
use wasm_bindgen::prelude::*;

/// What's still to be written or sent, by the page or a worker.
static UNSAVED: AtomicUsize = AtomicUsize::new(0);

/// Held while there's something that would be lost with the page.
pub struct Unsaved(());

impl Unsaved {
    pub fn new() -> Self {
        UNSAVED.fetch_add(1, SeqCst);
        Self(())
    }
}

impl Drop for Unsaved {
    fn drop(&mut self) {
        UNSAVED.fetch_sub(1, SeqCst);
    }
}

/// Whether the page can go without a loss, once no world is played.
pub fn is_all_saved() -> bool {
    UNSAVED.load(SeqCst) == 0
}

/// How often changed files are copied out.
pub const FLUSH_EVERY: Duration = Duration::from_secs(1);

#[wasm_bindgen(inline_js = r#"
async function dir(name) {
  const root = await navigator.storage.getDirectory();
  return root.getDirectoryHandle(name, { create: true });
}

export async function opfs_load(name) {
  if (!navigator.storage || !navigator.storage.getDirectory) return null;
  // Ask the browser not to clear the world when space runs low.
  if (navigator.storage.persist) navigator.storage.persist().catch(() => {});
  const d = await dir(name);
  const out = [];
  for await (const [file, handle] of d.entries()) {
    if (handle.kind !== "file" || file.endsWith(".crswap")) continue;
    const data = await (await handle.getFile()).arrayBuffer();
    out.push([file, new Uint8Array(data)]);
  }
  return out;
}

export async function opfs_write(name, file, bytes) {
  const handle = await (await dir(name)).getFileHandle(file, { create: true });
  // A writable stream replaces the file only when closed.
  const w = await handle.createWritable();
  await w.write(bytes);
  await w.close();
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn opfs_load(dir: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn opfs_write(dir: &str, file: &str, bytes: Uint8Array) -> Result<JsValue, JsValue>;
}

/// The saved world in folder `id`. Without OPFS the world isn't saved.
pub async fn load(id: &str) -> Option<SharedFiles> {
    let list = match opfs_load(id).await {
        Ok(v) if !v.is_null() => Array::from(&v),
        Ok(_) => {
            log::warn!("no origin-private file system: the world won't be saved");
            return None;
        }
        Err(err) => {
            log::error!("loading the saved world: {err:?}");
            return None;
        }
    };
    let mut files = MemFiles::default();
    for entry in list.iter() {
        let entry = Array::from(&entry);
        let (Some(name), data) = (entry.get(0).as_string(), Uint8Array::new(&entry.get(1))) else {
            continue;
        };
        files.files.insert(name, data.to_vec());
    }
    log::info!("loaded {} saved files", files.files.len());
    Some(SharedFiles::new(std::sync::Mutex::new(files)))
}

/// Copy what has changed in `files` to folder `id`.
pub async fn flush(id: &str, files: &SharedFiles) {
    let changed: Vec<(String, Vec<u8>)> = {
        let mut f = files.lock().expect("lock poisoned");
        let names = f.take_dirty();
        names
            .into_iter()
            .filter_map(|n| f.files.get(&n).map(|d| (n, d.clone())))
            .collect()
    };
    // (Tried again next time.)
    let mut left: Vec<String> = Vec::new();
    for (name, data) in changed {
        if MemFiles::waits(&name, &left) {
            left.push(name);
        } else if let Err(err) = opfs_write(id, &name, Uint8Array::from(&data[..])).await {
            log::error!("saving {name}: {err:?}");
            left.push(name);
        }
    }
    files.lock().expect("lock poisoned").copied(left);
}
