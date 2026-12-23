//! The game's files beside its wasm: where they are, and sounds. The page
//! says so (`web/play.html`), as `web/pack.sh` puts them where a new build
//! has a new address, for browsers to keep them.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export function worker_at() {
  // (From a worker it's beside itself.)
  const at = globalThis.document ? document.documentElement.dataset.game : "./";
  return new URL(at + "worker.js", globalThis.location.href).href;
}

export async function sound(name) {
  // They may come from elsewhere, as the wasm may (`main.js`). If that
  // doesn't work, they're here too, at the same path.
  const at = document.documentElement.dataset.sounds;
  const here = at.slice(at.indexOf("/sounds/"));
  for (let wait = 1; ; wait *= 4) {
    let why;
    for (const from of new Set([at, here])) {
      try {
        const r = await fetch(`${from}${name}.ogg`);
        if (r.ok) return new Uint8Array(await r.arrayBuffer());
        why = r.status;
      } catch (e) {
        why = e;
      }
    }
    if (wait > 60) throw new Error(why);
    await new Promise((go) => setTimeout(go, wait * 1000));
  }
}
"#)]
extern "C" {
    pub fn worker_at() -> String;
    #[wasm_bindgen(catch, js_name = sound)]
    async fn sound_js(name: &str) -> Result<js_sys::Uint8Array, JsValue>;
}

/// What's in the sound file `name`.
pub async fn sound(name: &str) -> Result<Vec<u8>, JsValue> {
    Ok(sound_js(name).await?.to_vec())
}
