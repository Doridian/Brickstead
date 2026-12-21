// A Web Worker running the client's wasm, in one of two roles set by its
// first message:
// - [low, high] (the world's seed in 32-bit halves): generation and
//   meshing jobs (crates/client/src/jobs.rs, `web`). Every later message
//   is a job, answered with its result, both as bytes.
// - { server: [low, high], dir }: the singleplayer server for the world
//   in OPFS folder `dir`
//   (crates/client/src/webserver.rs). Later messages are protocol frames
//   from the game; the server posts its own back.
import init, {
  server_feed,
  server_main,
  worker_init,
  worker_run,
} from "./pkg/superbrick_client.js";

// Messages can arrive before the module is ready: hold them until it is.
const early = [];
let ready = false;

let serving = false;

function handle(data) {
  if (Array.isArray(data)) {
    worker_init(data[0], data[1]);
    return;
  }
  if (data.server) {
    serving = true;
    server_main(data.server[0], data.server[1], data.dir);
    return;
  }
  if (serving) {
    server_feed(new Uint8Array(data.buffer ?? data));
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
