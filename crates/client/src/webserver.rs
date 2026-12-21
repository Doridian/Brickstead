//! Browser singleplayer with the server in a Web Worker (§7, §12), so its
//! ticks, saving and edits stay off the main thread. The game talks to an
//! in-process endpoint as ever; a pump carries its messages to and from
//! the worker as the same length-prefixed frames the network uses.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Uint8Array;
use superbrick_common::protocol::{self, ClientEnd, ClientMsg, ServerMsg};
use superbrick_server::{Server, TICK_HZ};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::webnet::sleep;

/// How often each side flushes what it has to send, in milliseconds.
const FLUSH_MS: i32 = 4;

/// Start the server worker for the world in folder `id`, with `seed`,
/// and connect to it.
pub fn start(id: &str, seed: u64) -> Result<ClientEnd, JsValue> {
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    let worker = web_sys::Worker::new_with_options("worker.js", &options)?;
    let init = js_sys::Object::new();
    let halves = js_sys::Array::of2(
        &JsValue::from(seed as u32),
        &JsValue::from((seed >> 32) as u32),
    );
    js_sys::Reflect::set(&init, &"server".into(), &halves)?;
    js_sys::Reflect::set(&init, &"dir".into(), &id.into())?;
    worker.post_message(&init)?;

    let (game, net) = protocol::in_process();
    let (tx, rx) = net.into_parts();
    let tx = Rc::new(RefCell::new(Some(tx)));
    let buffer = Rc::new(RefCell::new(Vec::new()));
    let on_message = {
        let tx = tx.clone();
        Closure::<dyn FnMut(_)>::new(move |e: web_sys::MessageEvent| {
            let mut buf = buffer.borrow_mut();
            buf.extend(Uint8Array::new(&e.data()).to_vec());
            let mut tx = tx.borrow_mut();
            for msg in protocol::take_frames::<ServerMsg>(&mut buf) {
                let sent = match msg {
                    Ok(m) => tx.as_ref().is_some_and(|t| t.send(m).is_ok()),
                    Err(err) => {
                        log::error!("bad message from the server worker: {err}");
                        false
                    }
                };
                if !sent {
                    *tx = None;
                    return;
                }
            }
        })
    };
    worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    let on_error = Closure::<dyn FnMut(_)>::new(move |e: web_sys::ErrorEvent| {
        log::error!("server worker: {}", e.message());
        tx.borrow_mut().take();
    });
    worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));

    wasm_bindgen_futures::spawn_local(async move {
        // Flush what the game sends until it hangs up.
        'run: loop {
            let mut frames = Vec::new();
            loop {
                match rx.try_recv() {
                    Ok(msg) => frames.extend(protocol::frame(&msg)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'run,
                }
            }
            if !frames.is_empty() {
                let bytes = Uint8Array::from(&frames[..]);
                let transfer = js_sys::Array::of1(&bytes.buffer());
                if let Err(err) = worker.post_message_with_transfer(&bytes, &transfer) {
                    log::error!("posting to the server worker: {err:?}");
                }
            }
            sleep(FLUSH_MS).await;
        }
        worker.terminate();
        // The handlers must outlive the worker; it's gone now.
        drop((on_message, on_error));
    });
    Ok(game)
}

thread_local! {
    /// Frames from the game not yet taken by the server loop (worker side).
    static INBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Bytes from the game (worker side).
pub fn feed(bytes: &[u8]) {
    INBOX.with(|b| b.borrow_mut().extend_from_slice(bytes));
}

/// Run the server for the world in folder `id` with `seed` in this
/// worker, until the game hangs up.
pub async fn serve(id: String, seed: u64) {
    crate::websave::load(&id).await;
    let saves = crate::session::saves(&id);
    let mut server = Server::new(seed, saves);
    let end = server.connect();
    let scope: web_sys::DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let period = 1.0 / TICK_HZ as f64;
    let mut next_tick = web_time::Instant::now();
    loop {
        let raw = INBOX.with(|b| std::mem::take(&mut *b.borrow_mut()));
        let mut raw = raw;
        for msg in protocol::take_frames::<ClientMsg>(&mut raw) {
            match msg {
                Ok(m) => {
                    if end.send(m).is_err() {
                        return;
                    }
                }
                Err(err) => log::error!("bad message from the game: {err}"),
            }
        }
        // A frame split across posts waits for the rest.
        if !raw.is_empty() {
            INBOX.with(|b| {
                let mut b = b.borrow_mut();
                raw.extend_from_slice(&b);
                *b = raw;
            });
        }
        let now = web_time::Instant::now();
        let mut ticks = 0;
        while now >= next_tick && ticks < 4 {
            server.tick();
            next_tick += std::time::Duration::from_secs_f64(period);
            ticks += 1;
        }
        if now >= next_tick {
            // Too far behind: the world just runs slow.
            next_tick = now;
        }
        let mut frames = Vec::new();
        while let Ok(Some(msg)) = end.try_recv() {
            frames.extend(protocol::frame(&msg));
        }
        if !frames.is_empty() {
            let bytes = Uint8Array::from(&frames[..]);
            let transfer = js_sys::Array::of1(&bytes.buffer());
            if let Err(err) = scope.post_message_with_transfer(&bytes, &transfer) {
                log::error!("posting to the game: {err:?}");
            }
        }
        sleep(FLUSH_MS).await;
    }
}
