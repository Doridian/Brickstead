//! WebTransport (§7.2): the server listens with `wtransport`, and native
//! clients connect with it. A connection carries one bidirectional stream
//! of length-prefixed `bitcode` messages; datagrams come with entities.
//!
//! Game code only ever sees in-process [`Endpoint`]s: [`pump`] copies
//! messages between one and a stream pair until either side hangs up.

use std::net::SocketAddr;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, bail};
use superbrick_common::protocol::{self, ClientEnd, Endpoint};
use tokio::sync::oneshot;
use wtransport::endpoint::IncomingSession;
use wtransport::tls::Sha256Digest;
use wtransport::{ClientConfig, Identity, RecvStream, SendStream, ServerConfig};

/// Asks the thread that owns the [`crate::Server`] for a new client.
pub type ConnectRequest = oneshot::Sender<ClientEnd>;

/// Copy messages between `end` and a stream pair: what arrives on `recv`
/// is sent into `end`, what `end` receives is written to `send`. Returns
/// once either side is done.
pub async fn pump<In, Out>(end: Endpoint<In, Out>, mut send: SendStream, mut recv: RecvStream)
where
    In: bitcode::DecodeOwned + Send + 'static,
    Out: bitcode::Encode + Send + 'static,
{
    let (tx, rx) = end.into_parts();
    // The endpoint's receiver blocks, so a plain thread forwards it to the
    // async writer. (Not Tokio's blocking pool: a runtime waits for those
    // on shutdown, and this one only ends when the game side hangs up.)
    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Out>();
    std::thread::Builder::new()
        .name("net-forward".into())
        .spawn(move || {
            while let Ok(msg) = rx.recv() {
                if out_tx.send(msg).is_err() {
                    return;
                }
            }
        })
        .expect("failed to spawn forwarding thread");
    let writer = async move {
        while let Some(msg) = out_rx.recv().await {
            if send.write_all(&protocol::frame(&msg)).await.is_err() {
                return;
            }
        }
        let _ = send.finish().await;
    };
    let reader = async move {
        loop {
            let msg: In = match read_frame(&mut recv).await {
                Ok(Some(body)) => match protocol::from_wire(&body) {
                    Ok(msg) => msg,
                    Err(err) => {
                        log::warn!("dropping connection: bad message: {err}");
                        return;
                    }
                },
                Ok(None) => return,
                Err(err) => {
                    log::info!("connection closed: {err:#}");
                    return;
                }
            };
            if tx.send(msg).is_err() {
                return;
            }
        }
        // Dropping `tx` here hangs up the game side, which ends the writer.
    };
    tokio::select! {
        _ = reader => {}
        _ = writer => {}
    }
}

/// One length-prefixed frame, or `None` at a clean end of stream.
async fn read_frame(recv: &mut RecvStream) -> anyhow::Result<Option<Vec<u8>>> {
    let mut len = [0; 4];
    let mut got = 0;
    while got < 4 {
        match recv.read(&mut len[got..]).await? {
            Some(n) => got += n,
            None if got == 0 => return Ok(None),
            None => bail!("stream ended inside a frame header"),
        }
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > protocol::MAX_FRAME {
        bail!("frame of {len} bytes is too large");
    }
    let mut body = vec![0; len];
    recv.read_exact(&mut body).await?;
    Ok(Some(body))
}

/// A self-signed certificate usable with `serverCertificateHashes`: valid
/// for 14 days, the most browsers accept, so a long-running server swaps
/// in a new one with [`Listener::rotate`].
pub fn self_signed() -> anyhow::Result<Identity> {
    Ok(Identity::self_signed(["localhost", "127.0.0.1", "::1"])?)
}

/// The SHA-256 of `identity`'s certificate, as lowercase hex.
pub fn cert_hash(identity: &Identity) -> String {
    let cert = &identity.certificate_chain().as_slice()[0];
    hex(cert.hash().as_ref())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn parse_hash(s: &str) -> anyhow::Result<Sha256Digest> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if s.len() != 64 {
        bail!("a certificate hash is 64 hex digits");
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?;
    }
    Ok(out.into())
}

/// A listening server endpoint.
pub struct Listener {
    endpoint: wtransport::Endpoint<wtransport::endpoint::endpoint_side::Server>,
}

impl Listener {
    fn config(addr: SocketAddr, identity: Identity) -> ServerConfig {
        ServerConfig::builder()
            .with_bind_address(addr)
            .with_identity(identity)
            .keep_alive_interval(Some(Duration::from_secs(3)))
            .build()
    }

    pub fn bind(addr: SocketAddr, identity: Identity) -> anyhow::Result<Self> {
        let endpoint =
            wtransport::Endpoint::server(Self::config(addr, identity)).context("binding")?;
        Ok(Self { endpoint })
    }

    /// Present `identity` to new connections from now on; open ones are
    /// unaffected.
    pub fn rotate(&self, identity: Identity) -> anyhow::Result<()> {
        let config = Self::config(self.local_addr(), identity);
        self.endpoint
            .reload_config(config, false)
            .context("reloading the certificate")
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.endpoint.local_addr().expect("bound")
    }

    /// Accept clients forever, asking `connect` for each one's endpoint.
    pub async fn run(self: std::sync::Arc<Self>, connect: mpsc::Sender<ConnectRequest>) {
        loop {
            let incoming = self.endpoint.accept().await;
            let connect = connect.clone();
            tokio::spawn(async move {
                if let Err(err) = serve(incoming, connect).await {
                    log::info!("client failed: {err:#}");
                }
            });
        }
    }
}

async fn serve(
    incoming: IncomingSession,
    connect: mpsc::Sender<ConnectRequest>,
) -> anyhow::Result<()> {
    let request = incoming.await?;
    let who = request.remote_address();
    let connection = request.accept().await?;
    let (send, recv) = connection.accept_bi().await?;
    let (reply, end) = oneshot::channel();
    connect.send(reply).context("server stopped")?;
    let end = end.await.context("server stopped")?;
    log::info!("{who} connected");
    pump(end, send, recv).await;
    log::info!("{who} disconnected");
    Ok(())
}

/// Connect to a server at `url` (`https://host:port`). With `hash`, its
/// certificate must have that SHA-256 (§7.2); without, it must chain to a
/// trusted root. The connection runs as a task on the current Tokio
/// runtime: drop the endpoint to hang up, then await the handle so the
/// server hears about it before the runtime goes away.
pub async fn connect(
    url: &str,
    hash: Option<Sha256Digest>,
) -> anyhow::Result<(ClientEnd, tokio::task::JoinHandle<()>)> {
    let config = ClientConfig::builder().with_bind_default();
    let config = match hash {
        Some(h) => config.with_server_certificate_hashes([h]),
        None => config.with_native_certs(),
    }
    .keep_alive_interval(Some(Duration::from_secs(3)))
    .build();
    let endpoint = wtransport::Endpoint::client(config)?;
    let connection = endpoint
        .connect(url)
        .await
        .with_context(|| format!("connecting to {url}"))?;
    // A new stream only reaches the server once something is written on
    // it; the client always speaks first, with Hello.
    let (send, recv) = connection.open_bi().await?.await?;
    let (game, net) = protocol::in_process();
    let task = tokio::spawn(async move {
        pump(net, send, recv).await;
        connection.close(0u32.into(), b"bye");
        let _ = tokio::time::timeout(Duration::from_millis(500), endpoint.wait_idle()).await;
    });
    Ok((game, task))
}

#[cfg(test)]
mod tests {
    use superbrick_common::protocol::{ClientMsg, ServerMsg};
    use superbrick_common::worldgen::GEN_VERSION;

    use super::*;
    use crate::Server;

    /// After a rotation, new clients need the new hash.
    #[test]
    fn rotated_certificates_need_the_new_hash() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (old, new) = (self_signed().unwrap(), self_signed().unwrap());
        let (old_hash, new_hash) = (cert_hash(&old), cert_hash(&new));
        assert_ne!(old_hash, new_hash);
        let listener = rt
            .block_on(async { Listener::bind("127.0.0.1:0".parse().unwrap(), old) })
            .map(std::sync::Arc::new)
            .unwrap();
        let url = format!("https://127.0.0.1:{}", listener.local_addr().port());
        let (connect_tx, _requests) = mpsc::channel::<ConnectRequest>();
        rt.spawn(listener.clone().run(connect_tx));
        let try_hash = |hash: &str| {
            let hash = parse_hash(hash).unwrap();
            rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), connect(&url, Some(hash))).await
            })
            .is_ok_and(|r| r.is_ok())
        };
        assert!(try_hash(&old_hash));
        listener.rotate(new).unwrap();
        assert!(!try_hash(&old_hash));
        assert!(try_hash(&new_hash));
    }

    /// A real server over WebTransport on localhost, with a client that
    /// trusts it by certificate hash.
    #[test]
    fn streams_over_webtransport() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let identity = self_signed().unwrap();
        let hash = parse_hash(&cert_hash(&identity)).unwrap();
        let listener = rt
            .block_on(async { Listener::bind("127.0.0.1:0".parse().unwrap(), identity) })
            .unwrap();
        let url = format!("https://127.0.0.1:{}", listener.local_addr().port());
        let (connect, requests) = mpsc::channel::<ConnectRequest>();
        rt.spawn(std::sync::Arc::new(listener).run(connect));

        let (client, task) = rt.block_on(super::connect(&url, Some(hash))).unwrap();
        client
            .send(ClientMsg::Hello {
                gen_version: GEN_VERSION,
                player: [0; 16],
            })
            .unwrap();
        client.send(ClientMsg::Position(glam::DVec3::ZERO)).unwrap();

        let mut server = Server::new(7, None);
        let request = requests
            .recv_timeout(Duration::from_secs(10))
            .expect("client reached the listener");
        assert!(request.send(server.connect()).is_ok());

        let mut welcome = false;
        let mut sections = 0;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while sections < 50 && std::time::Instant::now() < deadline {
            server.tick();
            std::thread::sleep(Duration::from_millis(5));
            while let Ok(Some(msg)) = client.try_recv() {
                match msg {
                    ServerMsg::Welcome { seed, .. } => {
                        assert_eq!(seed, 7);
                        welcome = true;
                    }
                    ServerMsg::Section { .. } => sections += 1,
                    _ => {}
                }
            }
        }
        assert!(welcome);
        assert!(sections >= 50, "only {sections} sections arrived");

        // Hanging up reaches the server at once.
        drop(client);
        rt.block_on(task).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while server.has_clients() && std::time::Instant::now() < deadline {
            server.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!server.has_clients());
    }

    #[test]
    fn hashes_round_trip() {
        let identity = self_signed().unwrap();
        let hex = cert_hash(&identity);
        assert_eq!(hex.len(), 64);
        let parsed = parse_hash(&hex).unwrap();
        assert_eq!(super::hex(parsed.as_ref()), hex);
        assert!(parse_hash("abc").is_err());
    }
}
