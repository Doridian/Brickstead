//! What the page asks of the browser so that playing isn't cut short: the
//! whole screen, and the keys that would otherwise be the browser's own.
//!
//! Control W closes a tab before a page hears of it, and Control's for
//! sprinting. Only the Keyboard Lock API gives such keys to a page, only in
//! fullscreen, and only Chromium's browsers have it. For the others there's
//! being asked first.

use wasm_bindgen::prelude::*;

// Every letter and digit, as Control and any of them may be the browser's.
// With Escape among them a tap of it is ours too (it pauses, still filling
// the screen), and holding it leaves fullscreen, which the browser sees to.
// Not Tab: that would take Alt Tab from the system.
#[wasm_bindgen(inline_js = r#"
const KEYS = ["Escape",
  ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("").map((c) => "Key" + c),
  ..."0123456789".split("").map((c) => "Digit" + c)];

export function can_hold_keys() {
  return !!(navigator.keyboard && navigator.keyboard.lock && document.fullscreenEnabled);
}

let filling = false, catching = false;

export function fill_screen(mouse) {
  catching = mouse;
  if (filling) return true;
  // (iPhones have none of this, and it has to be for a click or a key.)
  const page = document.documentElement;
  if (document.fullscreenElement || !page.requestFullscreen) return false;
  filling = true;
  (async () => {
    // The mouse first: filling the screen uses the click up.
    try {
      if (mouse) await document.querySelector("canvas").requestPointerLock();
    } catch (e) {
      console.info("mouse not caught: " + e.message);
    }
    try {
      await page.requestFullscreen();
      if (can_hold_keys()) await navigator.keyboard.lock(KEYS);
    } catch (e) {
      console.info("not fullscreen: " + e.message);
    }
    filling = false;
    if (!catching && document.pointerLockElement) document.exitPointerLock();
  })();
  return true;
}

export function is_filling() {
  return filling;
}

export function leave_mouse() {
  catching = false;
}

export function leave_full_screen() {
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
}

export function ask_before_closing() {
  // Only with the mouse caught, so in the middle of playing: from a menu
  // it's meant.
  addEventListener("beforeunload", (e) => {
    if (document.pointerLockElement) e.preventDefault();
  });
}
"#)]
extern "C" {
    /// Whether this browser lets a page have Control W and the like.
    pub fn can_hold_keys() -> bool;
    /// Fill the screen, and hold the keys while it's filled if they can be.
    /// True if that's on its way, and catching the mouse with it (if wanted):
    /// both want the same click, so they're asked for in the right order.
    pub fn fill_screen(mouse: bool) -> bool;
    /// Whether that's still going on.
    pub fn is_filling() -> bool;
    /// Never mind the mouse, if it's still going on.
    pub fn leave_mouse();
    pub fn leave_full_screen();
    /// Have the browser ask before it closes the page in mid-play.
    pub fn ask_before_closing();
}
