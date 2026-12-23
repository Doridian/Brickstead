//! What the page asks of the browser so that playing isn't cut short: to ask
//! before it closes the tab, and, for who wants it, the whole screen and with
//! it the keys that would otherwise be the browser's own.
//!
//! Control W closes a tab before a page hears of it, and Control's for
//! sprinting. Only the Keyboard Lock API gives such keys to a page, only in
//! fullscreen, and only Chromium's browsers have it.

use wasm_bindgen::prelude::*;

// Every letter and digit, as Control and any of them may be the browser's.
// With Escape among them a tap of it is ours too (it pauses, still filling
// the screen), and holding it leaves fullscreen, which the browser sees to.
// F11 would leave it before we hear of it, and we'd fill it again.
// Not Tab: that would take Alt Tab from the system.
#[wasm_bindgen(inline_js = r#"
const KEYS = ["Escape", "F11",
  ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("").map((c) => "Key" + c),
  ..."0123456789".split("").map((c) => "Digit" + c)];

export function can_hold_keys() {
  return !!(navigator.keyboard && navigator.keyboard.lock && document.fullscreenEnabled);
}

let filling = false, leaving = false;

export function can_fill_screen() {
  return !!document.fullscreenEnabled;
}

export function fill_screen() {
  // (iPhones have none of this, and it has to be for a click or a key.)
  const page = document.documentElement;
  if (filling || document.fullscreenElement || !page.requestFullscreen) return;
  filling = true;
  (async () => {
    try {
      await page.requestFullscreen();
      if (can_hold_keys()) await navigator.keyboard.lock(KEYS);
    } catch (e) {
      console.info("not fullscreen: " + e.message);
    }
    filling = false;
  })();
}

export function is_full_screen() {
  return !leaving && (filling || !!document.fullscreenElement);
}

export function leave_full_screen() {
  if (!document.fullscreenElement) return;
  leaving = true;
  document.exitFullscreen().catch(() => {}).finally(() => { leaving = false; });
}

export function doing(what) {
  const line = document.getElementById("doing");
  if (line) line.textContent = what;
}

export function age() {
  return performance.now() / 1000;
}

export function loaded() {
  document.getElementById("loading")?.remove();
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
    /// Whether it lets a page fill the screen at all.
    pub fn can_fill_screen() -> bool;
    /// Fill the screen, and hold the keys while it's filled if they can be.
    pub fn fill_screen();
    /// Whether it's filled, or about to be.
    pub fn is_full_screen() -> bool;
    pub fn leave_full_screen();
    /// Say what's being done, while the page shows that it's loading.
    pub fn doing(what: &str);
    /// Seconds since the page was opened.
    pub fn age() -> f64;
    /// There's something to see: no more of that.
    pub fn loaded();
    /// Have the browser ask before it closes the page in mid-play.
    pub fn ask_before_closing();
}
