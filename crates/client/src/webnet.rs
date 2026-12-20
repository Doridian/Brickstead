//! Joining a server from the browser over WebTransport: the same
//! length-prefixed `bitcode` frames on one bidirectional stream as the
//! native client (`superbrick_server::net`), pumped between the browser's
//! streams and an in-process endpoint.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Function, Reflect, Uint8Array};
use superbrick_common::protocol::{self, ClientEnd, ClientMsg, ServerMsg};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// How often outgoing messages are flushed, in milliseconds.
const FLUSH_MS: i32 = 4;

#[wasm_bindgen(inline_js = r#"
export async function wt_connect(url, hash, onData, onClose) {
  const options = hash
    ? { serverCertificateHashes: [{ algorithm: "sha-256", value: hash }] }
    : {};
  const wt = new WebTransport(url, options);
  await wt.ready;
  const stream = await wt.createBidirectionalStream();
  const writer = stream.writable.getWriter();
  const reader = stream.readable.getReader();
  let closed = false;
  const close = () => { if (!closed) { closed = true; onClose(); } };
  (async () => {
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        onData(value);
      }
    } catch (e) {
      console.warn("WebTransport read failed", e);
    }
    close();
  })();
  wt.closed.then(close, close);
  return {
    send: (bytes) => writer.write(bytes).catch(close),
    close: () => { try { wt.close(); } catch (e) {} },
  };
}

export function wt_sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
"#)]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn wt_connect(
        url: &str,
        hash: Option<Uint8Array>,
        on_data: &Function,
        on_close: &Function,
    ) -> Result<JsValue, JsValue>;

    async fn wt_sleep(ms: i32);
}

/// Wait `ms` milliseconds.
pub async fn sleep(ms: i32) {
    wt_sleep(ms).await;
}

/// Start joining `url`, trusting a self-signed certificate with SHA-256
/// `hash` if given. Returns at once; the endpoint hangs up if the
/// connection fails or ends.
pub fn connect(url: String, hash: Option<[u8; 32]>) -> ClientEnd {
    let (game, net) = protocol::in_process();
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(err) = pump(&url, hash, net).await {
            log::error!("connection to {url} failed: {err:?}");
        }
    });
    game
}

async fn pump(
    url: &str,
    hash: Option<[u8; 32]>,
    net: protocol::Endpoint<ServerMsg, ClientMsg>,
) -> Result<(), JsValue> {
    let (tx, rx) = net.into_parts();
    // Dropping the sender tells the game the connection is gone.
    let tx = Rc::new(RefCell::new(Some(tx)));
    let buffer = Rc::new(RefCell::new(Vec::<u8>::new()));

    let on_data = {
        let (tx, buffer) = (tx.clone(), buffer.clone());
        Closure::<dyn FnMut(Uint8Array)>::new(move |chunk: Uint8Array| {
            let mut buf = buffer.borrow_mut();
            buf.extend(chunk.to_vec());
            let mut tx = tx.borrow_mut();
            for msg in protocol::take_frames::<ServerMsg>(&mut buf) {
                let sent = match msg {
                    Ok(m) => tx.as_ref().is_some_and(|t| t.send(m).is_ok()),
                    Err(e) => {
                        log::error!("bad message from server: {e}");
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
    let on_close = {
        let tx = tx.clone();
        Closure::<dyn FnMut()>::new(move || {
            log::info!("connection closed");
            tx.borrow_mut().take();
        })
    };

    let wt = wt_connect(
        url,
        hash.map(|h| Uint8Array::from(&h[..])),
        on_data.as_ref().unchecked_ref(),
        on_close.as_ref().unchecked_ref(),
    )
    .await?;
    log::info!("connected to {url}");
    let send: Function = Reflect::get(&wt, &"send".into())?.dyn_into()?;
    let close: Function = Reflect::get(&wt, &"close".into())?.dyn_into()?;

    // Flush what the game sends until either side hangs up.
    'run: while tx.borrow().is_some() {
        loop {
            match rx.try_recv() {
                Ok(msg) => {
                    let frame = protocol::frame(&msg);
                    send.call1(&JsValue::NULL, &Uint8Array::from(&frame[..]))?;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'run,
            }
        }
        wt_sleep(FLUSH_MS).await;
    }
    close.call0(&JsValue::NULL)?;
    // The closures must outlive the connection; it's over now.
    drop((on_data, on_close));
    Ok(())
}

/// Parse a certificate hash: 64 hex digits, separators ignored.
pub fn parse_hash(s: &str) -> Option<[u8; 32]> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if s.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
