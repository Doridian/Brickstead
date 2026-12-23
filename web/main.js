// Starts the game. In a file of its own, as the master server has browsers
// refuse scripts written into the page.
import init from "./pkg/superbrick_client.js";

function failed(why) {
  const loading = document.getElementById("loading");
  if (!loading) return; // It's running: the game says what's wrong itself.
  loading.className = "failed";
  document.getElementById("doing").textContent = why;
}

// The wasm may come from elsewhere (the master server's `--cdn`). If that
// doesn't work, it's here too.
async function wasm() {
  const { game, wasm } = document.documentElement.dataset;
  const here = `${game}pkg/superbrick_client_bg.wasm`;
  if (wasm !== here) {
    const there = await fetch(wasm).catch(() => null);
    if (there?.ok) return there;
  }
  return fetch(here);
}

// Threads share memory, which browsers only let pages do that are served
// with these headers.
if (crossOriginIsolated) {
  init({ module_or_path: wasm() }).catch((e) => {
    console.error(e);
    failed("The game couldn't start. Loading the page again may help.");
  });
} else {
  failed("SuperBrick needs to be served over HTTPS (or from localhost) with the headers " +
    "Cross-Origin-Opener-Policy: same-origin and Cross-Origin-Embedder-Policy: require-corp.");
}
