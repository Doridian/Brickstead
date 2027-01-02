//! Joining a server from the browser over WebTransport: the same
//! length-prefixed `bitcode` frames on one bidirectional stream as the
//! native client (`brickstead_server::net`), pumped between the browser's
//! streams and an in-process endpoint, once both ends have said who they
//! are (`auth.rs`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use brickstead_common::auth::{self, CertHash, Hello, Key, Knock, ServerStatus, Verdict};
use brickstead_common::protocol::{self, ClientEnd, ClientMsg, Framer, Most, ServerMsg};
use js_sys::{Function, Reflect, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::net::online;

/// How often outgoing messages are flushed, in milliseconds.
const FLUSH_MS: i32 = 4;
/// Most bytes that have come and aren't made messages of yet: two of the
/// longest.
const MOST_RAW: usize = 8 << 20;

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
  // Once we've hung up there's nobody to tell any more.
  let over = false;
  const close = () => { if (!closed && !over) { closed = true; onClose(); } };
  (async () => {
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done || over) break;
        // While there's no room for more none is read, so that the server
        // waits with it. (Each look takes what there's room for since.)
        let full = onData(value);
        while (full && !over) {
          await wt_sleep(20);
          full = onData(new Uint8Array(0));
        }
      }
    } catch (e) {
      if (!over) console.warn("WebTransport read failed", e);
    }
    close();
  })();
  wt.closed.then(close, close);
  return {
    send: (bytes) => writer.write(bytes).catch(close),
    close: () => { over = true; try { wt.close(); } catch (e) {} },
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

/// How long the server has to say who it is, in milliseconds.
const HANDSHAKE_MS: i32 = 10_000;

/// Start joining `url`: the server with the key `key` and the TLS
/// certificate with SHA-256 `cert`, if those are known. Returns at once; if
/// it fails the endpoint says why (`ServerMsg::Kicked`) and hangs up.
///
/// `password` is what was typed in for it, or else it's what let us in before.
/// The server's key goes to `proved` before anything it says.
pub fn connect(
    url: String,
    key: Option<Key>,
    cert: Option<CertHash>,
    password: Option<String>,
    proved: Arc<OnceLock<Key>>,
) -> ClientEnd {
    let (game, net) = protocol::in_process();
    let (tx, rx) = net.into_parts();
    wasm_bindgen_futures::spawn_local(async move {
        let why = tx.clone();
        if let Err(err) = pump(&url, (key, cert), password, (tx, rx), &proved).await {
            log::error!("connection to {url} failed: {err}");
            let _ = why.send(ServerMsg::Kicked(format!("Couldn't join: {err}")));
        }
    });
    game
}

/// The address, key and certificate to use: browsers need the certificate's
/// hash beforehand, and it changes, so the public list's word for it goes
/// before what we knew. And so does it for whose address it is, if we don't
/// know that.
async fn look_up(
    url: &str,
    key: Option<Key>,
    cert: Option<CertHash>,
) -> Result<(String, Option<Key>, CertHash), String> {
    let hub = crate::net::profile::with(|p| p.hub().map(str::to_string));
    if let Some(hub) = hub
        && let Ok(list) = online::fetch_public(&hub).await
    {
        // (Who has the certificate's hash from somewhere means that one.)
        let key = key.or_else(|| {
            let there = online::listed_at(url, &list).filter(|_| cert.is_none());
            there.map(|l| l.key)
        });
        if let Some(key) = key
            && let Some((address, Some(cert))) = online::whereabouts(&key, &[], &list)
        {
            return Ok((crate::worlds::server_url(&address), Some(key), cert));
        }
    }
    let cert = cert.ok_or(
        "browsers need to know a server's certificate hash, which it says when it starts, \
         unless it's a public one",
    )?;
    Ok((url.to_string(), key, cert))
}

/// What a browser's error says.
fn said(err: JsValue) -> String {
    err.dyn_ref::<js_sys::Error>()
        .map_or_else(|| format!("{err:?}"), |e| e.message().into())
}

/// What has arrived and wasn't used yet.
type Arrived = Rc<RefCell<Vec<u8>>>;

/// Wait until `take` finds what it wants in `arrived`.
async fn wait_for<T>(
    arrived: &Arrived,
    closed: &RefCell<bool>,
    mut take: impl FnMut(&mut Vec<u8>) -> Option<Result<T, String>>,
) -> Result<T, String> {
    for _ in 0..HANDSHAKE_MS / FLUSH_MS {
        if let Some(found) = take(&mut arrived.borrow_mut()) {
            return found;
        }
        if *closed.borrow() {
            return Err("the server hung up".into());
        }
        wt_sleep(FLUSH_MS).await;
    }
    Err("the server took too long".into())
}

async fn pump(
    url: &str,
    (key, cert): (Option<Key>, Option<CertHash>),
    mut password: Option<String>,
    (tx, rx): (protocol::Tx<ServerMsg>, protocol::Rx<ClientMsg>),
    proved: &OnceLock<Key>,
) -> Result<(), String> {
    let mut renewing = None;
    if online::account_due()
        && let Err(err) = online::fetch_account_now().await
    {
        log::warn!("couldn't refresh the account: {err}");
        renewing = Some(err);
    }
    let (url, key, cert) = look_up(url, key, cert).await?;

    // Dropping the sender tells the game the connection is gone. It's
    // handed over once we've joined; until then messages wait.
    let game = Rc::new(RefCell::new(None::<protocol::Tx<ServerMsg>>));
    let closed = Rc::new(RefCell::new(false));
    let arrived = Arrived::default();
    let deliver = {
        let (game, arrived, closed) = (game.clone(), arrived.clone(), closed.clone());
        move || {
            let game = game.borrow();
            let Some(tx) = &*game else { return };
            let room = || !*closed.borrow() && !tx.is_full(Most::FOR_GAME);
            protocol::take_frames_while::<ServerMsg>(&mut arrived.borrow_mut(), room, |msg| {
                let sent = match msg {
                    Ok(m) => tx.send(m).is_ok(),
                    Err(e) => {
                        log::error!("bad message from server: {e}");
                        false
                    }
                };
                if !sent {
                    *closed.borrow_mut() = true;
                }
            });
        }
    };
    let on_data = {
        let (arrived, deliver, game) = (arrived.clone(), deliver.clone(), game.clone());
        // Says whether there's no room for more.
        Closure::<dyn FnMut(Uint8Array) -> bool>::new(move |chunk: Uint8Array| {
            arrived.borrow_mut().extend(chunk.to_vec());
            deliver();
            let full = |tx: &protocol::Tx<_>| tx.is_full(Most::FOR_GAME);
            arrived.borrow().len() > MOST_RAW || game.borrow().as_ref().is_some_and(full)
        })
    };
    let on_close = {
        let closed = closed.clone();
        Closure::<dyn FnMut()>::new(move || {
            log::info!("connection closed");
            *closed.borrow_mut() = true;
        })
    };

    let wt = wt_connect(
        &url,
        Some(Uint8Array::from(&cert[..])),
        on_data.as_ref().unchecked_ref(),
        on_close.as_ref().unchecked_ref(),
    )
    .await
    .map_err(|err| {
        // (What a browser says of it means nothing to a player.)
        log::warn!("can't reach {url}: {}", said(err));
        "the server isn't answering".to_string()
    })?;
    log::info!("connected to {url}");
    let function = |name: &str| -> Result<Function, String> {
        let f = Reflect::get(&wt, &name.into()).map_err(said)?;
        f.dyn_into().map_err(said)
    };
    let (send, close) = (function("send")?, function("close")?);
    let write = |bytes: &[u8]| {
        send.call1(&JsValue::NULL, &Uint8Array::from(bytes))
            .map(drop)
            .map_err(said)
    };

    let known = (key, cert, renewing.as_deref());
    let joined = join(known, &mut password, &write, &arrived, &closed).await;
    let result = match joined {
        Ok((server, status)) => {
            let address = url.trim_start_matches("https://");
            let met = crate::net::servers::Saved::new(
                &brickstead_common::hub::one_line(&status.name, 48),
                address,
                Some(server),
                Some(cert),
            );
            crate::net::servers::remember(met.with_password(password));
            let _ = proved.set(server);
            *game.borrow_mut() = Some(tx);
            deliver();
            // Flush what the game sends until either side hangs up.
            // (All there is in one go: each write may be a packet.)
            let (mut framer, mut frames, mut over) = (Framer::default(), Vec::new(), false);
            while !over && !*closed.borrow() {
                over = loop {
                    match rx.try_recv() {
                        Ok(Some(msg)) => {
                            if let Err(err) = framer.add(&msg, &mut frames) {
                                log::error!("{err}");
                            }
                        }
                        Ok(None) => break false,
                        Err(protocol::Disconnected) => break true,
                    }
                };
                if !frames.is_empty() {
                    over |= write(&frames).is_err();
                    frames.clear();
                }
                wt_sleep(FLUSH_MS).await;
            }
            Ok(())
        }
        Err(err) => Err(err),
    };
    let _ = close.call0(&JsValue::NULL);
    // The closures must outlive the connection; it's over now.
    game.borrow_mut().take();
    drop((on_data, on_close));
    result
}

/// Hear who the server is and say who we are. `renewing` is why our account's
/// certificate couldn't be renewed, if it couldn't. Without a `password` it
/// becomes the one that let us in before.
async fn join(
    (key, cert, renewing): (Option<Key>, CertHash, Option<&str>),
    password: &mut Option<String>,
    write: &impl Fn(&[u8]) -> Result<(), String>,
    arrived: &Arrived,
    closed: &RefCell<bool>,
) -> Result<(Key, ServerStatus), String> {
    // The browser made sure the server has this certificate.
    let knock = Knock::new(cert);
    let mut first = auth::prelude().to_vec();
    first.extend(protocol::frame(&knock));
    write(&first)?;
    wait_for(arrived, closed, |buf| {
        let theirs = *buf.first_chunk::<{ auth::PRELUDE }>()?;
        buf.drain(..auth::PRELUDE);
        Some(auth::check_prelude(&theirs).map_err(|e| e.to_string()))
    })
    .await?;
    let hello: Hello = wait_for(arrived, closed, |buf| {
        protocol::take_frame(buf, auth::MAX_HANDSHAKE)
    })
    .await?;
    let status = knock
        .check(&hello, key.as_ref())
        .map_err(|e| e.to_string())?;
    if password.is_none() {
        *password = crate::net::servers::password_of(&hello.server);
    }
    let mut proof = crate::net::profile::with(|p| {
        let account = status.account_to_show(p.hub(), p.certificate())?;
        Ok::<_, auth::AuthError>(knock.prove(&hello, &p.identity, p.name(), account))
    })
    .map_err(|e| online::why_not(&e, renewing))?;
    proof.password = (password.as_ref()).map(|p| knock.knows(&hello, &proof.key, p));
    write(&protocol::frame(&proof))?;
    let verdict: Verdict = wait_for(arrived, closed, |buf| {
        protocol::take_frame(buf, auth::MAX_HANDSHAKE)
    })
    .await?;
    match verdict {
        Verdict::Welcome => Ok((hello.server, status)),
        Verdict::Refused(why) => Err(why),
        Verdict::NeedsPassword => Err(auth::AuthError::NeedsPassword.to_string()),
        Verdict::WrongPassword => Err(auth::AuthError::WrongPassword.to_string()),
    }
}
