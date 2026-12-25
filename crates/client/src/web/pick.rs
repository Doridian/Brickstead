//! Files in the browser: its own dialog, what's dropped on the page, and
//! saving as a download.

use wasm_bindgen::prelude::*;

use super::{Came, Files, MOST, too_big};

#[wasm_bindgen(inline_js = r#"
async function hand(file, most, give) {
  if (file.size > most) return give(file.name, null);
  try {
    give(file.name, new Uint8Array(await file.arrayBuffer()));
  } catch (e) {
    give(file.name, undefined);
  }
}

export function pick_file(most, give) {
  // (No telling it which kinds: a phone would grey out those it doesn't know.)
  const input = document.createElement("input");
  input.type = "file";
  input.id = "file-picker";
  input.style.display = "none";
  // Some browsers forget one that isn't in the page.
  document.getElementById("file-picker")?.remove();
  document.body.append(input);
  input.onchange = () => {
    if (input.files.length) hand(input.files[0], most, give);
    input.remove();
  };
  input.oncancel = () => input.remove();
  // A finger that's only just come down doesn't let the page open one yet:
  // it does once it's lifted.
  if (navigator.userActivation && !navigator.userActivation.isActive) {
    addEventListener("pointerup", () => setTimeout(() => input.click()), { once: true });
  } else {
    input.click();
  }
}

export function hear_drops(most, give) {
  addEventListener("dragover", (e) => {
    if (e.dataTransfer?.types.includes("Files")) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
    }
  });
  addEventListener("drop", (e) => {
    const files = e.dataTransfer?.files;
    if (!files?.length) return;
    e.preventDefault();
    for (const f of [...files].slice(0, 8)) hand(f, most, give);
  });
}

export function save_file(name, bytes) {
  const a = document.createElement("a");
  // (A copy: what the game has may be shared with its threads.)
  a.href = URL.createObjectURL(new Blob([bytes.slice()]));
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
}
"#)]
extern "C" {
    fn pick_file(most: f64, give: &JsValue);
    fn hear_drops(most: f64, give: &JsValue);
    fn save_file(name: &str, bytes: js_sys::Uint8Array);
}

/// What the page calls with a file: its name, and what's in it, null if
/// it's too big, or nothing if it couldn't be read.
fn giver(files: &Files) -> Closure<dyn FnMut(String, JsValue)> {
    let files = files.clone();
    Closure::new(move |name: String, bytes: JsValue| {
        files.give(if bytes.is_null() {
            too_big()
        } else if bytes.is_undefined() {
            Came::Not(format!("Couldn't open {name}."))
        } else {
            let bytes = js_sys::Uint8Array::from(bytes).to_vec();
            Came::File { name, bytes }
        });
    })
}

pub(super) fn ask(files: &Files) {
    // (The page may drop it once nothing there needs it any more.)
    pick_file(MOST as f64, &giver(files).into_js_value());
}

pub(super) fn save(files: &Files, name: &str, bytes: Vec<u8>) {
    save_file(name, js_sys::Uint8Array::from(&bytes[..]));
    files.give(Came::Saved(None));
}

impl Files {
    /// Have what's dropped on the page come, from here on.
    pub fn hear_drops(&self) {
        hear_drops(MOST as f64, &giver(self).into_js_value());
    }
}
