//! Whether the website has a newer game than this page runs: the page there
//! names the folder its game is in after what's in it (`web/pack.sh`), so
//! another name is another version. (Served as it was built, by
//! `web/serve.py`, it's always the same.)

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
// How often it's looked for, and how soon again when the tab's come back to.
const EVERY = 5 * 60e3, AGAIN = 60e3;
// In the tab's own storage: where to go on, and the version last loaded for.
const WAY = "superbrick-way-back", TRIED = "superbrick-updated-to";

let found = null, asking = false, last = 0, wanted = false, later = false;

export async function look() {
  if (asking || found) return;
  asking = true;
  last = Date.now();
  try {
    const page = await fetch(location.pathname, {
      cache: "no-cache", signal: AbortSignal.timeout(20e3),
    });
    const game = page.ok && /<html[^>]* data-game="([^"]+)"/.exec(await page.text());
    if (game && game[1] !== document.documentElement.dataset.game) found = game[1];
  } catch (e) {
    // (The website's away, maybe for this very update.)
  }
  asking = false;
}

export function watch() {
  setInterval(look, EVERY);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && Date.now() - last > AGAIN) look();
  });
  // With the mouse caught there's no clicking it.
  document.addEventListener("pointerlockchange", () => {
    const caught = !!document.pointerLockElement;
    document.getElementById("update")?.classList.toggle("caught", caught);
  });
  const on = (id, act) => {
    const button = document.getElementById(id);
    // The keyboard stays with the game.
    button?.addEventListener("mousedown", (e) => e.preventDefault());
    button?.addEventListener("click", act);
  };
  on("update-now", () => { wanted = true; });
  on("update-later", () => { later = true; document.getElementById("update").hidden = true; });
}

export function is_there() { return found !== null; }
export function is_wanted() { return wanted; }

function kept(name) {
  try { return sessionStorage.getItem(name); } catch (e) { return null; }
}

function keep(name, what) {
  try {
    if (what == null) sessionStorage.removeItem(name);
    else sessionStorage.setItem(name, what);
    return true;
  } catch (e) {
    return false;
  }
}

let tried;
export function was_tried() {
  // (Without storage we'd not know, so it's left to the player.)
  if (tried === undefined) tried = kept(TRIED) === found || !keep(TRIED, kept(TRIED));
  return tried;
}

export function show() {
  const banner = document.getElementById("update");
  if (banner && !later && banner.hidden) banner.hidden = false;
}

export function leave(way) {
  keep(WAY, way);
  keep(TRIED, found);
  document.getElementById("update")?.remove();
  document.activeElement?.blur();
  const cover = document.createElement("div");
  cover.id = "loading";
  cover.innerHTML = '<div id="bricks" aria-hidden="true"><i></i><i></i><i></i><i></i></div>' +
    '<p role="status">Getting the update…</p>';
  document.body.append(cover);
}

export function take_way() {
  const way = kept(WAY);
  keep(WAY, null);
  return way ?? undefined;
}

let going = false;
export function reload() {
  if (!going) location.reload();
  going = true;
}
"#)]
extern "C" {
    /// Ask the website, unless that's being done.
    pub fn look();
    /// Look every so often from now on.
    pub fn watch();
    /// Whether there's a newer one.
    pub fn is_there() -> bool;
    /// Whether the player said to load it.
    pub fn is_wanted() -> bool;
    /// Whether the page was loaded again for that very one before.
    pub fn was_tried() -> bool;
    /// Show the banner that says so, unless it was put off.
    pub fn show();
    /// Cover the page, and keep `way` for the next.
    pub fn leave(way: Option<String>);
    /// What the page before this one kept.
    pub fn take_way() -> Option<String>;
    pub fn reload();
}
