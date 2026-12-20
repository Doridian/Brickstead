// A Web Worker running the client's generation and meshing jobs
// (crates/client/src/jobs.rs, `web`). The first message is the world's
// seed, as [low, high] 32-bit halves; every other one is a job, answered
// with its result, both as bytes.
import init, { worker_init, worker_run } from "./pkg/superbrick_client.js";

// Messages can arrive before the module is ready: hold them until it is.
const early = [];
let ready = false;

function handle(data) {
  if (Array.isArray(data)) {
    worker_init(data[0], data[1]);
    return;
  }
  const out = worker_run(new Uint8Array(data.buffer ?? data));
  self.postMessage(out, [out.buffer]);
}

self.onmessage = (e) => (ready ? handle(e.data) : early.push(e.data));
await init();
ready = true;
for (const data of early) handle(data);
early.length = 0;
