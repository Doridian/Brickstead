// Starts the game. In a file of its own, as the master server has browsers
// refuse scripts written into the page.
import init from "./pkg/superbrick_client.js";

// Threads share memory, which browsers only let pages do that are served
// with these headers.
if (crossOriginIsolated) init();
else document.body.textContent = "SuperBrick needs to be served over HTTPS (or from localhost) with the headers " +
  "Cross-Origin-Opener-Policy: same-origin and Cross-Origin-Embedder-Policy: require-corp.";
