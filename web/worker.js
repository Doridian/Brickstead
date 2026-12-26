// A Web Worker as a thread of the client's wasm (crates/client/src/
// web/threads.rs). Its one message has the module, the memory it shares,
// and the name of our export to run.
import * as client from "./pkg/brickstead_client.js";

self.onmessage = async ({ data: [module_or_path, memory, main] }) => {
  await client.default({ module_or_path, memory });
  await client[main]();
};
