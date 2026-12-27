//! Threads in the browser: Web Workers running this same module on the
//! same memory (`web/worker.js`). The page has to be cross-origin isolated
//! for that: `web/main.js` checks, docs/development.md has the headers to
//! send.
//!
//! A worker costs memory that's never given back, so those done with their
//! work wait for more.

use std::collections::VecDeque;
use std::sync::Condvar;

use brickstead_common::threads::{self, Mutex};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

type Work = Box<dyn FnOnce() + Send>;

struct Pool {
    work: VecDeque<Work>,
    /// Workers waiting for some.
    idle: usize,
}

static POOL: Mutex<Pool> = Mutex::new(Pool {
    work: VecDeque::new(),
    idle: 0,
});
static WAKE: Condvar = Condvar::new();

/// Have threads be workers. For the page to call, first thing.
pub fn init() {
    let cores = web_sys::window().map_or(2.0, |w| w.navigator().hardware_concurrency());
    threads::set_spawner(spawn, cores as usize);
}

fn spawn(f: Work) {
    let mut pool = POOL.lock().expect("lock poisoned");
    pool.work.push_back(f);
    if pool.work.len() <= pool.idle {
        WAKE.notify_one();
        return;
    }
    drop(pool);
    if let Err(err) = start("worker_main") {
        log::error!("starting a worker: {err:?}");
    }
}

/// Start a worker, which will call our export `main`.
pub fn start(main: &str) -> Result<(), JsValue> {
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    let worker = web_sys::Worker::new_with_options(&super::files::worker_at(), &options)?;
    let on_error = Closure::<dyn FnMut(_)>::new(|e: JsValue| {
        // (One whose script didn't come has nothing more to say.)
        let why = js_sys::Reflect::get(&e, &"message".into()).ok();
        let why = why.and_then(|w| w.as_string());
        log::error!("a worker failed: {}", why.unwrap_or_default());
    });
    worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    // For as long as there's a page.
    on_error.forget();
    let init = js_sys::Array::of3(
        &wasm_bindgen::module(),
        &wasm_bindgen::memory(),
        &main.into(),
    );
    worker.post_message(&init)
}

/// A worker's life: whatever work there is, forever.
#[wasm_bindgen]
pub fn worker_main() {
    threads::set_waits();
    loop {
        let mut pool = POOL.lock().expect("lock poisoned");
        let work = loop {
            if let Some(work) = pool.work.pop_front() {
                break work;
            }
            pool.idle += 1;
            pool = WAKE.wait(pool).expect("lock poisoned");
            pool.idle -= 1;
        };
        drop(pool);
        work();
    }
}
