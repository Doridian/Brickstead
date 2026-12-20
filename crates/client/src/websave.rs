//! Singleplayer saves in the browser: the world's files live in memory
//! (`region::MemBackend`), loaded from the origin-private file system at
//! startup and copied back to it whenever they change. OPFS's synchronous
//! access only exists in workers, and the server runs on the main thread,
//! hence the copy.

use std::cell::RefCell;

use js_sys::{Array, Uint8Array};
use superbrick_common::region::{MemFiles, SharedFiles};
use wasm_bindgen::prelude::*;

/// How often changed files are copied out, in milliseconds.
const FLUSH_MS: i32 = 1000;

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

thread_local! {
    /// The loaded world, waiting for the singleplayer session.
    static LOADED: RefCell<Option<(u64, SharedFiles)>> = const { RefCell::new(None) };
}

fn dir(seed: u64) -> String {
    format!("seed-{seed}")
}

/// Load the saved world for `seed`, for [`take`]. Without OPFS the world
/// isn't saved.
pub async fn load(seed: u64) {
    let list = match opfs_load(&dir(seed)).await {
        Ok(v) if !v.is_null() => Array::from(&v),
        Ok(_) => {
            log::warn!("no origin-private file system: the world won't be saved");
            return;
        }
        Err(err) => {
            log::error!("loading the saved world: {err:?}");
            return;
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
    let files = SharedFiles::new(std::sync::Mutex::new(files));
    LOADED.with(|l| *l.borrow_mut() = Some((seed, files)));
}

/// The world [`load`] loaded for `seed`, copied back to OPFS as it changes
/// from now on.
pub fn take(seed: u64) -> Option<SharedFiles> {
    let files = LOADED
        .with(|l| l.borrow_mut().take_if(|(s, _)| *s == seed))?
        .1;
    wasm_bindgen_futures::spawn_local(flush(dir(seed), files.clone()));
    Some(files)
}

async fn flush(dir: String, files: SharedFiles) {
    loop {
        crate::webnet::sleep(FLUSH_MS).await;
        let changed: Vec<(String, Vec<u8>)> = {
            let mut f = files.lock().expect("lock poisoned");
            let names = f.take_dirty();
            names
                .into_iter()
                .filter_map(|n| f.files.get(&n).map(|d| (n, d.clone())))
                .collect()
        };
        for (name, data) in changed {
            if let Err(err) = opfs_write(&dir, &name, Uint8Array::from(&data[..])).await {
                log::error!("saving {name}: {err:?}");
                // Try again next time.
                files.lock().expect("lock poisoned").mark_dirty(name);
            }
        }
    }
}
