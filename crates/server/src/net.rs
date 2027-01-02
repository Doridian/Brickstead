//! WebTransport (§7.2): the server listens with `wtransport`, and native
//! clients connect with it. A connection carries one bidirectional stream.
//! On it, first both ends say who they are (`auth.rs`, §7.4), at the
//! [`Door`]; then length-prefixed `bitcode` messages follow.
//!
//! Game code only ever sees in-process [`Endpoint`]s, of players who have
//! proved who they are: [`pump`] copies messages between one and a stream
//! pair until either side hangs up.

use std::collections::HashMap;
use std::future::poll_fn;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use brickstead_common::auth::{
    self, Accept, CertHash, Hello, Key, Knock, Player, Proof, ServerStatus, Verdict,
};
use brickstead_common::protocol::{self, Bounded, ClientEnd, Endpoint, Framer};
use tokio::sync::{Semaphore, oneshot};
use wtransport::endpoint::IncomingSession;
use wtransport::quinn::TransportConfig;
use wtransport::tls::Sha256Digest;
use wtransport::{ClientConfig, Connection, Identity, RecvStream, SendStream, ServerConfig};

use crate::Server;
use crate::access::{Network, networks_of};
use crate::metrics::tally::{Refusal, Traffic};
use crate::revoked::Revoked;
use crate::roster::{Line, SIGNED_OUT};

/// Asks the thread that owns the [`crate::Server`] to let a player in.
pub struct ConnectRequest {
    pub player: Player,
    pub ip: IpAddr,
    /// Kept up to date for as long as they're there.
    pub line: Arc<Line>,
    pub word: Word,
    /// Their endpoint, or why not.
    pub reply: oneshot::Sender<Result<ClientEnd, (Refusal, Verdict)>>,
}

/// What somebody at the door had to say for the password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// It's right, or there's none to know.
    Right,
    Missing,
    Wrong,
    /// Their network had too many wrong ones: this one wasn't looked at.
    TooMany,
}

impl Server {
    /// Let in whoever's at the door, or say why not.
    pub fn admit(&mut self, r: ConnectRequest) {
        if r.reply.is_closed() {
            return; // They've been sent away, as we took too long.
        }
        // (Those the lists keep out hear of that, whatever they know.)
        let needs_word = !self.access.has_allowlist() && self.access.check(&r.player, r.ip).is_ok();
        let refused = match r.word {
            Word::Missing => Some(Verdict::NeedsPassword),
            Word::Wrong => Some(Verdict::WrongPassword),
            Word::TooMany => Some(Verdict::Refused(TOO_MANY.into())),
            Word::Right => None,
        };
        if let Some(verdict) = refused.filter(|_| needs_word) {
            let _ = r.reply.send(Err((Refusal::Password, verdict)));
            return;
        }
        let end = self
            .join(r.player.clone(), r.ip)
            .map_err(|why| (self.refusal(&r.player, r.ip), Verdict::Refused(why)));
        if end.is_ok()
            && let Some(c) = self.clients.last_mut()
        {
            c.line = Some(r.line);
        }
        let _ = r.reply.send(end);
    }

    /// Which kind of refusal it was that `player` has just had from
    /// [`join`](Self::join), for counting.
    fn refusal(&self, player: &Player, ip: IpAddr) -> Refusal {
        let access = &self.access;
        let op = access.is_op(&player.id);
        if access.ban_of(&player.id).is_some() || access.is_ip_banned(ip) {
            Refusal::Banned
        } else if access.has_allowlist() && !op && !access.is_allowed(&player.id) {
            Refusal::NotAllowed
        } else if !op && self.clients.iter().filter(|c| !c.gone).count() >= self.max_players {
            Refusal::Full
        } else if access.find(&player.name).is_some_and(|p| p.id != player.id) {
            Refusal::Name
        } else {
            Refusal::Other
        }
    }
}

/// How often it's looked how good a player's connection is, and whether they're
/// still signed in.
const MEASURED: Duration = Duration::from_secs(1);
/// How long the two ends have to say who they are.
const HANDSHAKE_TIME: Duration = Duration::from_secs(10);
/// By when after they came the game has to have said whether they may come in:
/// if it's too slow they hear that, while they're still there to. (Their own
/// game gives up after 10 seconds.)
const ANSWERED: Duration = Duration::from_secs(7);
/// How long whoever's sent away has to read why, and hang up. It's within
/// [`HANDSHAKE_TIME`], as they're still at the door.
const FAREWELL: Duration = Duration::from_secs(2);
/// How many may be at that at once, in all and from one network (for IPv6 a
/// /64, and eight times as many from a /48): they're anyone at all.
const HANDSHAKES: usize = 128;
const HANDSHAKES_EACH: usize = 8;

/// How many wrong passwords one network may try in how long: guessing one of
/// six letters at that rate takes centuries.
const GUESSES: usize = 10;
const GUESSES_IN: Duration = Duration::from_secs(5 * 60);
const TOO_BUSY: &str = "the server is too busy to let you in: try again in a moment";
const STOPPED: &str = "the server is stopping";
const TOO_MANY: &str = "too many wrong passwords: try again in a few minutes";

/// Most messages of a player's that wait to be heard; and most that do when
/// one joins them that may take up a few MB (`Bounded::GROWS`).
const UNHEARD: protocol::Most = protocol::Most {
    messages: 2000,
    room: usize::MAX,
};
const MOST_BEFORE_GROWN: usize = 16;
/// Messages are written together till they come to so many bytes: the rest
/// stay where they can be counted (`Tx::waiting`).
const AT_ONCE: usize = 1 << 15;
/// Most of a server's that wait for the game. (Tests have less to send.)
const UNTAKEN: protocol::Most = match cfg!(test) {
    false => protocol::Most::FOR_GAME,
    true => protocol::Most {
        messages: 20_000,
        room: 16 << 20,
    },
};
/// Whoever hasn't taken what was written after so long never will. (Tests can't
/// wait that long.)
const TAKES: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 60 });
/// How long what was said before hanging up has to get there, all of it, and
/// to be read: why, or from a game what to keep. (Land may be on its way
/// before it.) It's all in memory till then.
const LAST_WORDS: Duration = Duration::from_secs(10);
/// How often it's looked whether the game's hung up.
const LOOKS: Duration = Duration::from_millis(500);

/// So many bytes at most are on their way to a player, or wait in QUIC to be:
/// what's said next waits for them all, and on a slow line that's long. (It's
/// also all that goes in a round trip, and plenty: 10 Mbit/s with 200 ms.)
const ON_ITS_WAY: u64 = 256 << 10;

/// Copy messages between `end` and a stream pair: what arrives on `recv`
/// is sent into `end`, what `end` receives is written to `send`. Returns
/// once either side is done. Messages longer than their kind may be aren't
/// taken, and none while the `most` of them wait to be heard, or `grown` for
/// one that grows: the sender's own computer keeps the rest. What's copied is
/// counted in `traffic`.
async fn pump<In, Out>(
    end: Endpoint<In, Out>,
    mut send: SendStream,
    mut recv: RecvStream,
    (most, grown): (protocol::Most, usize),
    traffic: Option<&Traffic>,
) where
    In: protocol::Weigh + Bounded + Send + 'static,
    Out: protocol::Weigh + Bounded + Send + 'static,
{
    let (tx, mut rx) = end.into_parts();
    let game = tx.clone();
    let hung_up = async move {
        while game.is_heard() {
            tokio::time::sleep(LOOKS).await;
        }
        tokio::time::sleep(LAST_WORDS).await;
    };
    let writer = async move {
        let (mut framer, mut frames) = (Framer::default(), Vec::new());
        while let Ok(msg) = poll_fn(|cx| rx.poll_recv(cx)).await {
            // What else there is goes with it: each write is a packet or more,
            // and wakes what sends them.
            let (mut next, mut count) = (Some(msg), 0);
            while let Some(msg) = next {
                match framer.add(&msg, &mut frames) {
                    Ok(()) => count += 1,
                    Err(err) => log::error!("{err}"),
                }
                next = match frames.len() < AT_ONCE {
                    true => rx.try_recv().ok().flatten(),
                    false => None,
                };
            }
            match tokio::time::timeout(TAKES, send.write_all(&frames)).await {
                Ok(Ok(())) => {
                    if let Some(t) = traffic {
                        t.sent.count(count, frames.len());
                    }
                }
                // The other end's hung up, but what it said last may be here
                // and not read yet: the reader's done when it is.
                Ok(Err(_)) => return tokio::time::sleep(LAST_WORDS).await,
                Err(_) => return,
            }
            frames.clear();
            frames.shrink_to(AT_ONCE);
        }
        let _ = send.finish().await;
    };
    let reader = async move {
        loop {
            while tx.is_full(most) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let msg: In = match read_frame(&mut recv, In::most).await {
                Ok(Some(body)) => {
                    while In::GROWS.contains(&body[0]) && tx.waiting() >= grown {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    match protocol::from_wire(&body) {
                        Ok(msg) => {
                            if let Some(t) = traffic {
                                t.received.count(1, 4 + body.len());
                            }
                            msg
                        }
                        Err(err) => {
                            log::warn!("dropping connection: bad message: {err}");
                            return;
                        }
                    }
                }
                Ok(None) => return,
                Err(err) => {
                    log::info!("connection closed: {err:#}");
                    return;
                }
            };
            if tx.send(msg).is_err() {
                // The game side's hung up, which ends the writer once it's
                // written what's left.
                return std::future::pending().await;
            }
        }
        // Dropping `tx` here hangs up the game side, which ends the writer.
    };
    tokio::select! {
        _ = reader => {}
        _ = writer => {}
        _ = hung_up => {}
    }
}

/// Send one handshake message.
async fn say<M: bitcode::Encode>(send: &mut SendStream, msg: &M) -> anyhow::Result<()> {
    send.write_all(&protocol::frame(msg)).await?;
    Ok(())
}

/// The next handshake message, or `None` if the other end is done.
async fn hear<M: bitcode::DecodeOwned>(recv: &mut RecvStream) -> anyhow::Result<Option<M>> {
    let Some(body) = read_frame(recv, |_| auth::MAX_HANDSHAKE).await? else {
        return Ok(None);
    };
    Ok(Some(protocol::from_wire(&body)?))
}

const GONE: &str = "the server hung up";

/// The server's next handshake message, which it owes us.
async fn answer<M: bitcode::DecodeOwned>(recv: &mut RecvStream) -> anyhow::Result<M> {
    hear(recv).await.context(GONE)?.context(GONE)
}

/// One length-prefixed frame, of at most `max` bytes for what it starts with,
/// or `None` at a clean end of stream.
async fn read_frame(
    recv: &mut RecvStream,
    max: impl Fn(u8) -> usize,
) -> anyhow::Result<Option<Vec<u8>>> {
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
    if len == 0 {
        bail!("an empty frame");
    }
    let mut kind = [0];
    recv.read_exact(&mut kind).await?;
    if len > max(kind[0]) {
        bail!("frame of {len} bytes (kind {}) is too large", kind[0]);
    }
    let mut body = vec![0; len];
    body[0] = kind[0];
    recv.read_exact(&mut body[1..]).await?;
    Ok(Some(body))
}

/// A self-signed certificate usable with `serverCertificateHashes`: valid
/// for 14 days, the most browsers accept, so a long-running server swaps
/// in a new one with [`Listener::rotate`].
pub fn self_signed() -> anyhow::Result<Identity> {
    Ok(Identity::self_signed(["localhost", "127.0.0.1", "::1"])?)
}

/// The SHA-256 of `identity`'s certificate.
pub fn cert_hash(identity: &Identity) -> CertHash {
    *identity.certificate_chain().as_slice()[0].hash().as_ref()
}

/// A certificate hash as people write it, colons and all.
pub fn parse_hash(s: &str) -> anyhow::Result<CertHash> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if s.len() != 64 {
        bail!("a certificate hash is 64 hex digits");
    }
    auth::unhex(&s).context("a certificate hash is 64 hex digits")
}

/// What a server shows at its door, and whom it lets through.
pub struct Door {
    pub identity: auth::Identity,
    /// Whom it lets prove themselves: nobody until it's known whose word to
    /// take for accounts.
    pub accept: RwLock<Option<Accept>>,
    pub status: RwLock<ServerStatus>,
    /// Whose accounts' certificates don't count any more.
    pub revoked: RwLock<Revoked>,
    /// The hashes of the certificates in use: the last, and the one before
    /// for connections made as it was replaced.
    certs: Mutex<Vec<CertHash>>,
    /// Handshakes going on.
    busy: Semaphore,
    from: Mutex<HashMap<Network, usize>>,
    /// Who came, and what was said.
    pub traffic: Traffic,
    /// What players have to know, if anything.
    password: RwLock<Option<String>>,
    /// Wrong passwords from each network, since when.
    wrong: Mutex<HashMap<Network, (usize, Instant)>>,
}

impl Door {
    pub fn new(identity: auth::Identity, accept: Option<Accept>, status: ServerStatus) -> Self {
        Self {
            identity,
            accept: RwLock::new(accept),
            status: RwLock::new(status),
            revoked: RwLock::default(),
            certs: Mutex::default(),
            busy: Semaphore::new(HANDSHAKES),
            from: Mutex::default(),
            traffic: Traffic::default(),
            password: RwLock::default(),
            wrong: Mutex::default(),
        }
    }

    /// Have players need `password` from here on, or none.
    pub fn set_password(&self, password: Option<String>) {
        self.status.write().expect("not poisoned").password = password.is_some();
        *self.password.write().expect("not poisoned") = password;
    }

    /// What `proof` says for the password, from `ip`.
    fn word(&self, ip: IpAddr, knock: &Knock, hello: &Hello, proof: &Proof) -> Word {
        let password = self.password.read().expect("not poisoned");
        let Some(password) = &*password else {
            return Word::Right;
        };
        let Some(shown) = proof.password else {
            return Word::Missing;
        };
        let mut wrong = self.wrong.lock().expect("not poisoned");
        wrong.retain(|_, (_, since)| since.elapsed() < GUESSES_IN);
        let full = |(network, times): (Network, usize)| {
            (wrong.get(&network)).is_some_and(|&(n, _)| n >= GUESSES * times)
        };
        if networks_of(ip).any(full) {
            return Word::TooMany;
        }
        if shown == knock.knows(hello, &proof.key, password) {
            return Word::Right;
        }
        for (network, _) in networks_of(ip) {
            wrong.entry(network).or_insert((0, Instant::now())).0 += 1;
        }
        Word::Wrong
    }

    /// Whether who came with `pass` was signed out since.
    fn is_out(&self, pass: Option<&Pass>) -> bool {
        let revoked = self.revoked.read().expect("not poisoned");
        pass.is_some_and(|p| revoked.is_out(&p.device, p.expires))
    }

    /// The hash of the TLS certificate in use.
    pub fn cert(&self) -> CertHash {
        let certs = self.certs.lock().expect("not poisoned");
        *certs.last().expect("a listener's door has one")
    }

    fn add_cert(&self, hash: CertHash) {
        let mut certs = self.certs.lock().expect("not poisoned");
        certs.push(hash);
        let old = certs.len().saturating_sub(2);
        certs.drain(..old);
    }
}

/// The account's certificate somebody came in with, as far as it matters then.
struct Pass {
    device: Key,
    expires: u64,
}

impl Pass {
    /// That of a `proof` that was found to be good.
    fn of(proof: &Proof, accept: &Accept) -> Option<Self> {
        let Accept::Accounts(hub) = accept else {
            return None;
        };
        let c = auth::Certificate::check(proof.account.as_ref()?, hub).ok()?;
        Some(Self {
            device: c.device,
            expires: c.expires,
        })
    }
}

/// One handshake of those a network may have at once.
struct Turn<'a> {
    door: &'a Door,
    ip: IpAddr,
}

impl<'a> Turn<'a> {
    fn take(door: &'a Door, ip: IpAddr) -> Option<Self> {
        let mut from = door.from.lock().expect("not poisoned");
        let full = |(network, times): (Network, usize)| {
            from.get(&network)
                .is_some_and(|&n| n >= HANDSHAKES_EACH * times)
        };
        if networks_of(ip).any(full) {
            return None;
        }
        for (network, _) in networks_of(ip) {
            *from.entry(network).or_default() += 1;
        }
        Some(Self { door, ip })
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut from = self.door.from.lock().expect("not poisoned");
        for (network, _) in networks_of(self.ip) {
            if let Some(n) = from.get_mut(&network) {
                *n -= 1;
                if *n == 0 {
                    from.remove(&network);
                }
            }
        }
    }
}

/// A listening server endpoint.
pub struct Listener {
    endpoint: wtransport::Endpoint<wtransport::endpoint::endpoint_side::Server>,
    door: Arc<Door>,
}

impl Listener {
    fn config(addr: SocketAddr, identity: Identity) -> ServerConfig {
        let mut transport = TransportConfig::default();
        transport.keep_alive_interval(Some(Duration::from_secs(3)));
        transport.send_window(ON_ITS_WAY);
        ServerConfig::builder()
            .with_bind_address(addr)
            .with_custom_transport(identity, transport)
            .build()
    }

    /// Listen at `addr` with the TLS certificate `identity`.
    pub fn bind(addr: SocketAddr, identity: Identity, door: Arc<Door>) -> anyhow::Result<Self> {
        door.add_cert(cert_hash(&identity));
        let endpoint =
            wtransport::Endpoint::server(Self::config(addr, identity)).context("binding")?;
        Ok(Self { endpoint, door })
    }

    /// Present `identity` to new connections from now on; open ones are
    /// unaffected.
    pub fn rotate(&self, identity: Identity) -> anyhow::Result<()> {
        // Known before it's used, so nobody's turned away over it.
        self.door.add_cert(cert_hash(&identity));
        let config = Self::config(self.local_addr(), identity);
        self.endpoint
            .reload_config(config, false)
            .context("reloading the certificate")
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.endpoint.local_addr().expect("bound")
    }

    /// Accept clients forever, asking `connect` for each one's endpoint
    /// once they've proved who they are.
    pub async fn run(self: Arc<Self>, connect: mpsc::Sender<ConnectRequest>) {
        loop {
            let incoming = self.endpoint.accept().await;
            // With many at the door, first make sure each is where it says
            // it is, which costs next to nothing.
            if self.door.busy.available_permits() < HANDSHAKES / 2
                && !incoming.remote_address_validated()
            {
                incoming.retry();
                continue;
            }
            let (connect, door) = (connect.clone(), self.door.clone());
            tokio::spawn(async move {
                if let Err(err) = serve(incoming, connect, &door).await {
                    log::info!("client failed: {err:#}");
                }
            });
        }
    }
}

async fn serve(
    incoming: IncomingSession,
    connect: mpsc::Sender<ConnectRequest>,
    door: &Door,
) -> anyhow::Result<()> {
    let ip = incoming.remote_address().ip().to_canonical();
    let (Ok(permit), Some(turn)) = (door.busy.try_acquire(), Turn::take(door, ip)) else {
        incoming.refuse();
        door.traffic.refused(Refusal::Busy);
        bail!("{ip} turned away: too many at the door");
    };
    let met = tokio::time::timeout(HANDSHAKE_TIME, meet(incoming, connect, door, ip))
        .await
        .with_context(|| format!("{ip} took too long to say who they are"))
        .flatten()
        .inspect_err(|err| door.traffic.refused(Refusal::of_failure(err)));
    drop((permit, turn));
    let Some((connection, line, pass, (end, send, recv))) = met? else {
        return Ok(());
    };
    let measure = async {
        loop {
            line.set(connection.rtt());
            door.traffic.ping.add(connection.rtt());
            if door.is_out(pass.as_ref()) {
                line.sign_out(); // (The server says so, and hangs up.)
            }
            tokio::time::sleep(MEASURED).await;
        }
    };
    tokio::select! {
        () = pump(end, send, recv, (UNHEARD, MOST_BEFORE_GROWN), Some(&door.traffic)) => {}
        () = measure => {}
    }
    // For who was kicked to read why: see `part`. (Most have hung up already.)
    let _ = tokio::time::timeout(FAREWELL, connection.closed()).await;
    drop(connection);
    log::info!("{ip} disconnected");
    Ok(())
}

type Met = (
    Connection,
    Arc<Line>,
    Option<Pass>,
    (ClientEnd, SendStream, RecvStream),
);

/// That was all, on `send`: wait a moment for them to have read it and hang up.
/// Once it's hung up on them, browsers forget what hasn't been read, though it
/// got there.
async fn part(connection: &Connection, send: &mut SendStream) {
    let _ = tokio::time::timeout(FAREWELL, async {
        let _ = send.finish().await;
        connection.closed().await
    })
    .await;
}

/// Say who we are and hear who they are: a player let in, or none if they
/// only asked, or were refused.
async fn meet(
    incoming: IncomingSession,
    connect: mpsc::Sender<ConnectRequest>,
    door: &Door,
    ip: IpAddr,
) -> anyhow::Result<Option<Met>> {
    let answered = tokio::time::Instant::now() + ANSWERED;
    let connection = incoming.await?.accept().await?;
    let (mut send, mut recv) = connection.accept_bi().await?;
    // Ours goes out whatever theirs is, so that they can tell too.
    send.write_all(&auth::prelude()).await?;
    let mut theirs = [0; auth::PRELUDE];
    recv.read_exact(&mut theirs).await?;
    if let Err(err) = auth::check_prelude(&theirs) {
        part(&connection, &mut send).await;
        return Err(anyhow::Error::new(err).context(ip));
    }
    let Some(knock) = hear::<Knock>(&mut recv).await? else {
        return Ok(None);
    };
    // Someone in between has a certificate of their own.
    let ours = door
        .certs
        .lock()
        .expect("not poisoned")
        .contains(&knock.cert);
    if !ours {
        bail!("{ip} sees a certificate that isn't ours");
    }
    let status = door.status.read().expect("not poisoned").clone();
    let hello = knock.answer(&door.identity, &status);
    say(&mut send, &hello).await?;
    let Some(proof) = hear::<Proof>(&mut recv).await? else {
        return Ok(None); // They only wanted to know.
    };
    let accept = door.accept.read().expect("not poisoned").clone();
    let mut pass = None;
    let admitted = match accept {
        Some(accept) => knock
            .admit(&hello, &proof, &accept, brickstead_common::hub::now())
            .map_err(|err| (Refusal::of(&err), err.to_string()))
            .and_then(|player| {
                pass = Pass::of(&proof, &accept);
                match door.is_out(pass.as_ref()) {
                    true => Err((Refusal::Account, SIGNED_OUT.into())),
                    false => Ok(player),
                }
            }),
        None => Err((
            Refusal::NoHub,
            "the server can't confirm accounts yet: try again in a minute".into(),
        )),
    };
    let line = Arc::new(Line::default());
    line.set(connection.rtt());
    let let_in = match admitted {
        Ok(player) => {
            let (reply, end) = oneshot::channel();
            let word = door.word(ip, &knock, &hello, &proof);
            let line = line.clone();
            // (If the game's over, so is `reply`, and that's heard below.)
            let _ = connect.send(ConnectRequest {
                player,
                ip,
                line,
                word,
                reply,
            });
            match tokio::time::timeout_at(answered, end).await {
                Ok(Ok(said)) => said,
                Ok(Err(_)) => Err((Refusal::Other, Verdict::Refused(STOPPED.into()))),
                Err(_) => {
                    log::warn!("{ip} was sent away: the game took too long to let them in");
                    Err((Refusal::Busy, Verdict::Refused(TOO_BUSY.into())))
                }
            }
        }
        Err((kind, why)) => {
            log::info!("{ip} was refused: {why}");
            Err((kind, Verdict::Refused(why)))
        }
    };
    match let_in {
        Ok(end) => {
            say(&mut send, &Verdict::Welcome).await?;
            door.traffic.joined();
            Ok(Some((connection, line, pass, (end, send, recv))))
        }
        Err((kind, verdict)) => {
            door.traffic.refused(kind);
            // (Hanging up on it isn't one more that failed.)
            if say(&mut send, &verdict).await.is_ok() {
                part(&connection, &mut send).await;
            }
            Ok(None)
        }
    }
}

/// A server to connect to.
#[derive(Clone, Debug)]
pub struct Target {
    /// `https://host:port`.
    pub url: String,
    /// The key it must have, if known.
    pub key: Option<Key>,
    /// The hash its TLS certificate must have if its key isn't known. With
    /// the key it doesn't count: the server vouches for its certificate with
    /// that, and has a new one each time it starts.
    pub cert: Option<CertHash>,
}

/// Who's connecting.
#[derive(Clone)]
pub struct Login {
    pub identity: auth::Identity,
    pub name: String,
    /// The hub they use, and its certificate for their account.
    pub hub: Option<String>,
    pub account: Option<Vec<u8>>,
    /// The server's password, if they have one for it.
    pub password: Option<String>,
}

/// A connection to a server that has proved who it is.
struct Reached {
    endpoint: wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>,
    connection: Connection,
    send: SendStream,
    recv: RecvStream,
    knock: Knock,
    hello: Hello,
    status: ServerStatus,
}

async fn reach(target: &Target) -> anyhow::Result<Reached> {
    let config = ClientConfig::builder().with_bind_default();
    // Without a hash any certificate will do for now: TLS makes sure the
    // server holds it, and below the server's key has to vouch for it.
    let config = match target.cert.filter(|_| target.key.is_none()) {
        Some(h) => config.with_server_certificate_hashes([Sha256Digest::from(h)]),
        None => config.with_no_cert_validation(),
    }
    .keep_alive_interval(Some(Duration::from_secs(3)))
    .build();
    let endpoint = wtransport::Endpoint::client(config)?;
    let url = &target.url;
    let mut tries = 0;
    let connection = loop {
        use wtransport::error::{ConnectingError::ConnectionError as Lost, ConnectionError};
        tries += 1;
        match endpoint.connect(url).await {
            // On a busy computer a server with wtransport 0.7 now and then loses
            // its place in the greeting, and hangs up over it (1 in 1000; with
            // 0.8 none of 30,000 did).
            Err(Lost(ConnectionError::ApplicationClosed(_) | ConnectionError::LocalH3Error(_)))
                if tries < 4 => {}
            other => break other.with_context(|| format!("connecting to {url}"))?,
        }
    };
    let chain = connection
        .peer_identity()
        .context("the server has no certificate")?;
    let cert = chain
        .as_slice()
        .first()
        .context("the server has no certificate")?;
    // A new stream only reaches the server once something is written on
    // it; the client always speaks first.
    let (mut send, mut recv) = connection.open_bi().await?.await?;
    let knock = Knock::new(*cert.hash().as_ref());
    let mut first = auth::prelude().to_vec();
    first.extend(protocol::frame(&knock));
    send.write_all(&first).await?;
    let mut theirs = [0; auth::PRELUDE];
    recv.read_exact(&mut theirs)
        .await
        .map_err(|_| auth::AuthError::NotOurs)?;
    auth::check_prelude(&theirs)?;
    let hello: Hello = answer(&mut recv).await?;
    let status = knock.check(&hello, target.key.as_ref())?;
    Ok(Reached {
        endpoint,
        connection,
        send,
        recv,
        knock,
        hello,
        status,
    })
}

/// Ask the server at `target` how it's doing: its key, what it says, and
/// how long it took to.
pub async fn probe(target: &Target) -> anyhow::Result<(Key, ServerStatus, Duration)> {
    let mut r = reach(target).await?;
    let rtt = r.connection.rtt();
    // Done, properly: it's waiting to hear who we are.
    let _ = tokio::time::timeout(Duration::from_millis(500), r.send.finish()).await;
    // (Not `close`, which waits up to two seconds for the other end's answer:
    // we go before that.)
    r.connection.abort(0u32.into(), b"thanks");
    let _ = tokio::time::timeout(Duration::from_millis(500), r.endpoint.wait_idle()).await;
    Ok((r.hello.server, r.status, rtt))
}

/// A game joined.
pub struct Joined {
    pub end: ClientEnd,
    /// Runs the connection: drop `end` to hang up, then await this so the
    /// server hears about it before the runtime goes away.
    pub task: tokio::task::JoinHandle<()>,
    /// The server's key.
    pub server: Key,
    pub status: ServerStatus,
}

/// Join the server at `target` as `login`. The connection runs as a task
/// on the current Tokio runtime.
pub async fn connect(target: &Target, login: &Login) -> anyhow::Result<Joined> {
    let Reached {
        endpoint,
        connection,
        mut send,
        mut recv,
        knock,
        hello,
        status,
    } = reach(target).await?;
    let account = status.account_to_show(login.hub.as_deref(), login.account.clone())?;
    let mut proof = knock.prove(&hello, &login.identity, &login.name, account);
    let password = login.password.as_deref();
    proof.password = password.map(|p| knock.knows(&hello, &proof.key, p));
    say(&mut send, &proof).await.context(GONE)?;
    let refused = match answer(&mut recv).await? {
        Verdict::Welcome => None,
        Verdict::Refused(why) => Some(anyhow::anyhow!(why)),
        Verdict::NeedsPassword => Some(auth::AuthError::NeedsPassword.into()),
        Verdict::WrongPassword => Some(auth::AuthError::WrongPassword.into()),
    };
    if let Some(why) = refused {
        // It waits for that. (Said before the runtime goes away.)
        connection.abort(0u32.into(), b"bye");
        let _ = tokio::time::timeout(Duration::from_millis(100), endpoint.wait_idle()).await;
        return Err(why);
    }
    let (end, net) = protocol::in_process();
    let task = tokio::spawn(async move {
        pump(net, send, recv, (UNTAKEN, usize::MAX), None).await;
        connection.abort(0u32.into(), b"bye"); // (As in `probe`.)
        let _ = tokio::time::timeout(Duration::from_millis(500), endpoint.wait_idle()).await;
    });
    Ok(Joined {
        end,
        task,
        server: hello.server,
        status,
    })
}

#[cfg(test)]
mod tests {
    use brickstead_common::protocol::{ClientMsg, EditOp, ServerMsg, Weigh, WireBrick};
    use brickstead_worldgen::GEN_VERSION;

    use super::*;

    mod parting;

    /// A server listening on localhost, ticked by the test.
    struct Hosted {
        rt: tokio::runtime::Runtime,
        door: Arc<Door>,
        listener: Arc<Listener>,
        requests: mpsc::Receiver<ConnectRequest>,
        server: Server,
    }

    fn host(accept: Option<Accept>) -> Hosted {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let status = ServerStatus {
            name: "Test".into(),
            ..Default::default()
        };
        let door = Arc::new(Door::new(auth::Identity::generate(), accept, status));
        let listener = rt
            .block_on(async {
                Listener::bind(
                    "127.0.0.1:0".parse().unwrap(),
                    self_signed().unwrap(),
                    door.clone(),
                )
            })
            .map(Arc::new)
            .unwrap();
        let (connect, requests) = mpsc::channel();
        rt.spawn(listener.clone().run(connect));
        Hosted {
            rt,
            door,
            listener,
            requests,
            server: Server::new(7, None),
        }
    }

    fn login(name: &str) -> Login {
        Login {
            identity: auth::Identity::generate(),
            name: name.into(),
            hub: None,
            account: None,
            password: None,
        }
    }

    impl Hosted {
        fn target(&self) -> Target {
            Target {
                url: format!("https://127.0.0.1:{}", self.listener.local_addr().port()),
                key: Some(self.door.identity.public()),
                cert: None,
            }
        }

        /// Whether anyone asked to come in, too.
        fn serve_requests(&mut self) -> bool {
            let mut any = false;
            while let Ok(r) = self.requests.try_recv() {
                self.server.admit(r);
                any = true;
            }
            self.server.tick();
            any
        }

        /// Join, with the server kept going meanwhile.
        fn join(&mut self, target: Target, login: &Login) -> anyhow::Result<Joined> {
            let login = login.clone();
            let task = self.rt.spawn(async move { connect(&target, &login).await });
            while !task.is_finished() {
                self.serve_requests();
                std::thread::sleep(Duration::from_millis(2));
            }
            self.rt.block_on(task).unwrap()
        }

        /// Join as `name` and leave the rest, what's sent too, to the test.
        fn join_barely(&mut self, name: &str) -> Reached {
            let (target, login) = (self.target(), login(name));
            let task = self.rt.spawn(async move {
                let mut r = reach(&target).await.unwrap();
                let proof = r.knock.prove(&r.hello, &login.identity, &login.name, None);
                say(&mut r.send, &proof).await.unwrap();
                assert_eq!(hear(&mut r.recv).await.unwrap(), Some(Verdict::Welcome));
                say(&mut r.send, &hello()).await.unwrap();
                r
            });
            while !task.is_finished() || self.server.players() == 0 {
                self.serve_requests();
                std::thread::sleep(Duration::from_millis(2));
            }
            self.rt.block_on(task).unwrap()
        }

        /// Tick until `done` with a message `end` receives.
        fn until(&mut self, end: &ClientEnd, mut done: impl FnMut(ServerMsg) -> bool) -> bool {
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                self.serve_requests();
                std::thread::sleep(Duration::from_millis(5));
                loop {
                    match end.try_recv() {
                        Ok(Some(msg)) if done(msg.clone()) => return true,
                        Ok(Some(_)) => {}
                        Ok(None) => break,
                        Err(_) => return false,
                    }
                }
            }
            false
        }
    }

    fn hello() -> ClientMsg {
        ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        }
    }

    /// After a rotation, new clients see the new certificate; those who
    /// know the server by its key needn't care.
    #[test]
    fn rotated_certificates_need_the_new_hash() {
        let h = host(Some(Accept::Keys));
        let old = h.door.cert();
        let probed = |key: Option<Key>, cert: Option<CertHash>| {
            let url = h.target().url;
            let target = Target { url, key, cert };
            h.rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), probe(&target)).await
            })
            .is_ok_and(|r| r.is_ok())
        };
        let try_cert = |cert| probed(None, cert);
        assert!(try_cert(Some(old)) && try_cert(None));
        h.listener.rotate(self_signed().unwrap()).unwrap();
        assert_ne!(h.door.cert(), old);
        assert!(!try_cert(Some(old)));
        assert!(try_cert(Some(h.door.cert())) && try_cert(None));
        // As one does who was there before it started anew.
        assert!(probed(Some(h.door.identity.public()), Some(old)));
        assert!(!probed(Some([7; 32]), Some(h.door.cert())));
    }

    /// A real server over WebTransport on localhost, with a client that
    /// knows it by its key.
    #[test]
    fn streams_over_webtransport() {
        let mut h = host(Some(Accept::Keys));
        let Joined { end, task, .. } = h.join(h.target(), &login("Somebody")).unwrap();
        end.send(hello()).unwrap();
        end.send(ClientMsg::Position(glam::DVec3::ZERO)).unwrap();
        let (mut welcome, mut sections) = (false, 0);
        assert!(h.until(&end, |msg| {
            match msg {
                ServerMsg::Welcome { seed, .. } => {
                    assert_eq!(seed, 7);
                    welcome = true;
                }
                ServerMsg::Section { .. } => sections += 1,
                _ => {}
            }
            sections >= 50
        }));
        assert!(welcome);

        // Hanging up reaches the server at once.
        drop(end);
        h.rt.block_on(task).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while h.server.has_clients() && Instant::now() < deadline {
            h.server.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!h.server.has_clients());
    }

    /// What a server can't keep up with stays with whoever says it.
    #[test]
    fn everyone_hears_how_far_off_those_are_who_are_here() {
        let mut h = host(Some(Accept::Keys));
        let Joined { end, .. } = h.join(h.target(), &login("Somebody")).unwrap();
        end.send(hello()).unwrap();
        // (Here it's next to nothing, but known.)
        let told = h.until(&end, |m| {
            matches!(m, ServerMsg::Here { all, .. }
                if all.len() == 1 && all[0].ping.is_some_and(|ms| ms < 1000))
        });
        assert!(told);
    }

    #[test]
    fn a_flood_waits_at_its_source() {
        let mut h = host(Some(Accept::Keys));
        let joined = h.join(h.target(), &login("Chatty")).unwrap();
        joined.end.send(hello()).unwrap();
        // (Big ones, so that they don't all fit on the way there.)
        let long = "x".repeat(1000);
        for _ in 0..30_000 {
            joined.end.send(ClientMsg::Chat(long.clone())).unwrap();
        }
        std::thread::sleep(Duration::from_secs(3));
        assert!(joined.end.unsent() > 10_000, "{}", joined.end.unsent());
        let before = joined.end.unsent();
        assert!(h.until(&joined.end, |_| joined.end.unsent() + 2000 < before));
    }

    /// Whoever's kicked is told why, whatever they're still saying and
    /// had yet to hear.
    #[test]
    fn last_words_arrive() {
        let mut h = host(Some(Accept::Keys));
        let joined = h.join(h.target(), &login("Chatty")).unwrap();
        joined.end.send(hello()).unwrap();
        assert!(h.until(&joined.end, |m| matches!(m, ServerMsg::Welcome { .. })));
        let long = "x".repeat(1000);
        for _ in 0..3000 {
            h.server.chat(long.clone());
        }
        h.server.close("that's all");
        h.server.tick();
        let mut why = None;
        while let Ok(msg) = joined.end.recv() {
            let _ = joined.end.send(ClientMsg::Chat("and another thing".into()));
            if let ServerMsg::Kicked(w) = msg {
                why = Some(w);
            }
        }
        assert_eq!(why.as_deref(), Some("that's all"));
    }

    /// A connection that's kept open, but not read from.
    #[test]
    fn whoever_takes_nothing_is_not_waited_for_for_good() {
        let mut h = host(Some(Accept::Keys));
        let _connection = h.join_barely("Deaf");
        // (More than fits on the way there.)
        let since = Instant::now();
        let long = "x".repeat(10_000);
        for _ in 0..3000 {
            h.server.chat(long.clone());
        }
        while h.server.has_clients() && since.elapsed() < 5 * TAKES {
            h.server.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!h.server.has_clients());
        assert!(since.elapsed() >= TAKES, "{:?}", since.elapsed());
    }

    /// It's loading, or its window's hidden: then the server keeps the rest, or
    /// what it's fallen behind by. And nothing's lost.
    #[test]
    fn a_game_that_takes_nothing_for_a_while_has_only_so_much_to_keep() {
        let mut h = host(Some(Accept::Keys));
        let joined = h.join(h.target(), &login("Hidden")).unwrap();
        joined.end.send(hello()).unwrap();
        assert!(h.until(&joined.end, |m| matches!(m, ServerMsg::Welcome { .. })));
        let long = "x".repeat(5000);
        let (n, since) = (8000, Instant::now());
        for k in 0..n {
            h.server.chat(format!("{k} {long}"));
        }
        // (Not as long as it takes to be taken for gone.)
        while since.elapsed() < TAKES / 2 {
            h.server.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        let (mut next, mut first) = (0, 0);
        while let Ok(Some(msg)) = joined.end.try_recv() {
            first += msg.room();
            if let ServerMsg::Chat(l) = &msg
                && l.ends_with('x')
            {
                assert!(l.starts_with(&format!("{next} ")));
                next += 1;
            }
        }
        assert!(next > 1000 && next < n, "{next}");
        assert!(first < UNTAKEN.room + (4 << 20), "{first}");
        let all = h.until(&joined.end, |m| {
            if let ServerMsg::Chat(l) = m
                && l.ends_with('x')
            {
                assert!(l.starts_with(&format!("{next} ")));
                next += 1;
            }
            next == n
        });
        assert!(all && h.server.has_clients(), "{next}");
    }

    /// Whoever's hung up on has only so long for all that's left, though they
    /// take a little of it now and then and say nothing.
    #[test]
    fn last_words_arent_kept_for_long() {
        let mut h = host(Some(Accept::Keys));
        let mut slow = h.join_barely("Slow");
        let long = "x".repeat(10_000);
        for _ in 0..3000 {
            h.server.chat(long.clone());
        }
        h.server.close("that's all");
        h.server.tick();
        let since = Instant::now();
        h.rt.block_on(async {
            let Reached {
                connection, recv, ..
            } = &mut slow;
            let sipping = async {
                let mut some = vec![0; 20_000];
                while let Ok(Some(_)) = recv.read(&mut some).await {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            };
            tokio::select! {
                _ = connection.closed() => {}
                _ = tokio::time::sleep(3 * LAST_WORDS) => {}
                _ = async { sipping.await; std::future::pending().await } => {}
            }
        });
        assert!(since.elapsed() < 2 * LAST_WORDS, "{:?}", since.elapsed());
    }

    #[test]
    fn servers_say_how_they_are_and_prove_it() {
        let h = host(None);
        let (key, status, _) = h.rt.block_on(probe(&h.target())).unwrap();
        assert_eq!(
            (key, status.name.as_str()),
            (h.door.identity.public(), "Test")
        );
        let imposter = Target {
            key: Some([1; 32]),
            ..h.target()
        };
        let err = h.rt.block_on(probe(&imposter)).unwrap_err();
        assert_eq!(
            err.downcast_ref(),
            Some(&auth::AuthError::WrongServer),
            "{err:#}"
        );
    }

    /// Two players with a key each: nobody becomes someone else, whatever
    /// they say, and names are shown.
    #[test]
    fn players_are_who_their_keys_say() {
        let mut h = host(Some(Accept::Keys));
        let (ann, eve) = (login("Ann"), login("Eve"));
        let ann_id = auth::offline_id(&ann.identity.public());
        let a = h.join(h.target(), &ann).unwrap();
        a.end.send(hello()).unwrap();
        // Eve can't have Ann's name, nor get Ann's id by asking.
        let as_ann = Login {
            name: "ann".into(),
            ..eve.clone()
        };
        let err = h.join(h.target(), &as_ann).err().unwrap().to_string();
        assert!(err.contains("another name"), "{err}");
        let e = h.join(h.target(), &eve).unwrap();
        // Nothing counts before hello.
        let spot = WireBrick {
            shape: 0,
            colour: 0,
            pos: [0, 9000, 0],
            orient: 0,
            state: 0,
        };
        e.end.send(ClientMsg::Edit(1, EditOp::Place(spot))).unwrap();
        e.end
            .send(ClientMsg::Hello {
                gen_version: GEN_VERSION,
                player: ann_id,
            })
            .unwrap();
        let mut answered = false;
        assert!(h.until(
            &a.end,
            |m| matches!(m, ServerMsg::Names(n) if n.iter().any(|n| n.1 == "Eve"))
        ));
        h.until(&e.end, |m| {
            answered |= matches!(m, ServerMsg::Edit { .. } | ServerMsg::Rejected { .. });
            matches!(m, ServerMsg::Chat(l) if l == "Eve joined")
        });
        assert!(!answered);
        e.end.send(ClientMsg::Chat("hi".into())).unwrap();
        assert!(h.until(
            &a.end,
            |m| matches!(m, ServerMsg::Chat(l) if l == "Eve: hi")
        ));

        // Eve's no op, so can't ban Ann; the console can ban Eve, who's
        // told, and stays out.
        std::thread::sleep(Duration::from_millis(20));
        for _ in 0..12 {
            h.server.tick();
        }
        e.end.send(ClientMsg::Chat("/ban Ann".into())).unwrap();
        assert!(h.until(
            &e.end,
            |m| matches!(m, ServerMsg::Chat(l) if l.contains("unknown"))
        ));
        let said = h.server.console("bans add Eve being rude");
        assert!(said.contains("banned Eve"), "{said}");
        assert!(h.until(
            &e.end,
            |m| matches!(m, ServerMsg::Kicked(why) if why.contains("being rude"))
        ));
        let err = h.join(h.target(), &eve).err().unwrap().to_string();
        assert!(err.contains("banned"), "{err}");

        // Ann again from elsewhere takes over from the first.
        let again = h.join(h.target(), &ann).unwrap();
        assert!(h.until(&a.end, |m| matches!(m, ServerMsg::Kicked(_))));
        h.server.console("ops add ann");
        again.end.send(hello()).unwrap();
        again.end.send(ClientMsg::Chat("/bans".into())).unwrap();
        assert!(h.until(
            &again.end,
            |m| matches!(m, ServerMsg::Chat(l) if l.contains("Eve"))
        ));
    }

    /// What kept `login` out of `h`, or nothing.
    fn refused(h: &mut Hosted, login: &Login) -> Option<String> {
        h.join(h.target(), login).err().map(|err| err.to_string())
    }

    #[test]
    fn a_password_lets_in_who_knows_it_and_the_allowlist_goes_before_it() {
        let mut h = host(Some(Accept::Keys));
        h.door.set_password(Some("open sesame".into()));
        let mut ann = login("Ann");
        assert!(refused(&mut h, &ann).unwrap().contains("has a password"));
        ann.password = Some("open sesam".into());
        assert!(refused(&mut h, &ann).unwrap().contains("isn't this server"));
        ann.password = Some("open sesame".into());
        assert_eq!(refused(&mut h, &ann), None);

        // On the list one needn't know it; off it that's no help.
        ann.password = None;
        let eve = Login {
            password: Some("open sesame".into()),
            ..login("Eve")
        };
        h.server.console("allowlist add Ann");
        assert!(refused(&mut h, &ann).unwrap().contains("has a password"));
        h.server.console("allowlist on");
        assert_eq!(refused(&mut h, &ann), None);
        assert!(refused(&mut h, &eve).unwrap().contains("allowlist"));

        // Whoever's banned is told so.
        h.server.console("allowlist off");
        h.server.console("bans add Ann");
        assert!(refused(&mut h, &ann).unwrap().contains("banned"));
    }

    #[test]
    fn passwords_cant_be_guessed_for_long() {
        let mut h = host(Some(Accept::Keys));
        h.door.set_password(Some("open sesame".into()));
        let mut eve = login("Eve");
        for n in 0..GUESSES {
            eve.password = Some(format!("guess {n}"));
            assert!(refused(&mut h, &eve).unwrap().contains("isn't this server"));
        }
        eve.password = Some("open sesame".into());
        assert!(refused(&mut h, &eve).unwrap().contains("too many"));
    }

    #[test]
    fn servers_with_accounts_want_one() {
        let hub = auth::Identity::generate();
        let mut h = host(Some(Accept::Accounts(hub.public())));
        h.door.status.write().unwrap().accounts = Some("https://m.example".into());
        let mut member = login("Whatever");
        let err = h.join(h.target(), &member).err().unwrap().to_string();
        assert!(err.contains("needs an account"), "{err}");
        let id = auth::new_account_id();
        let c = auth::Certificate {
            player: Player {
                id,
                name: "Member".into(),
            },
            device: member.identity.public(),
            expires: brickstead_common::hub::now() + 60,
        };
        member.account = Some(c.issue(&hub));
        let joined = h.join(h.target(), &member).unwrap();
        joined.end.send(hello()).unwrap();
        assert!(h.until(
            &joined.end,
            |m| matches!(m, ServerMsg::Chat(l) if l == "Member joined")
        ));
        // Stolen from the server, it's no use with another key.
        let thief = Login {
            account: member.account.clone(),
            ..login("Member")
        };
        assert!(h.join(h.target(), &thief).is_err());
        // With the hub's key not known, nobody gets in.
        *h.door.accept.write().unwrap() = None;
        assert!(h.join(h.target(), &member).is_err());
    }

    /// At once, though what the hub signed is good for a while yet; and until
    /// they sign in again.
    #[test]
    fn who_is_signed_out_is_sent_off_and_stays_out() {
        let hub = auth::Identity::generate();
        let mut h = host(Some(Accept::Accounts(hub.public())));
        h.door.status.write().unwrap().accounts = Some("https://m.example".into());
        let now = brickstead_common::hub::now();
        let id = auth::new_account_id();
        let member = |who: &str, expires: u64| {
            let mut l = login(who);
            let c = auth::Certificate {
                player: Player {
                    id: if who == "Ann" {
                        id
                    } else {
                        auth::new_account_id()
                    },
                    name: who.into(),
                },
                device: l.identity.public(),
                expires,
            };
            l.account = Some(c.issue(&hub));
            (l, c)
        };
        let ((ann, mut c), (bob, _)) = (member("Ann", now + 60), member("Bob", now + 60));
        let a = h.join(h.target(), &ann).unwrap();
        let b = h.join(h.target(), &bob).unwrap();
        for end in [&a.end, &b.end] {
            end.send(hello()).unwrap();
        }
        let out = brickstead_common::hub::Revoked {
            upto: 1,
            devices: vec![brickstead_common::hub::SignedOut {
                key: ann.identity.public(),
                until: now + 60,
            }],
        };
        h.door.revoked.write().unwrap().hear(out, now);
        assert!(h.until(
            &a.end,
            |m| matches!(m, ServerMsg::Kicked(why) if why == SIGNED_OUT)
        ));
        let err = h.join(h.target(), &ann).err().unwrap().to_string();
        assert!(err.contains("signed out"), "{err}");
        assert_eq!(h.server.players(), 1, "Bob stays");
        c.expires = now + 61;
        let again = Login {
            account: Some(c.issue(&hub)),
            ..ann
        };
        assert!(h.join(h.target(), &again).is_ok());
    }

    /// Too many from one address wait outside; when they're done, others
    /// get in.
    #[test]
    fn idlers_at_the_door_dont_block_it_for_good() {
        let h = host(Some(Accept::Keys));
        let turns: Vec<_> = (0..HANDSHAKES_EACH)
            .map(|_| Turn::take(&h.door, "127.0.0.1".parse().unwrap()).unwrap())
            .collect();
        let ask = || h.rt.block_on(probe(&h.target()));
        assert!(ask().is_err());
        drop(turns);
        assert!(ask().is_ok());
        assert!(h.door.from.lock().unwrap().len() <= 1);
    }

    /// However many addresses one line comes with.
    #[test]
    fn one_network_cant_fill_the_door() {
        let h = host(Some(Accept::Keys));
        let from = |net: u16, host: u16| {
            Turn::take(
                &h.door,
                IpAddr::from([0x2a01, 0x4f8, 1, net, 0, 0, 0, host]),
            )
        };
        let one: Vec<_> = (0..100).filter_map(|n| from(1, n)).collect();
        assert_eq!(one.len(), HANDSHAKES_EACH);
        assert!(from(2, 1).is_some(), "a neighbour gets in");
        let line: Vec<_> = (2..200).filter_map(|n| from(n, 1)).collect();
        assert!(one.len() + line.len() < HANDSHAKES);
        let other = Turn::take(&h.door, "10.0.0.1".parse().unwrap());
        assert!(other.is_some());
        drop((one, line, other));
        assert!(h.door.from.lock().unwrap().is_empty());
    }

    #[test]
    fn hashes_round_trip() {
        let hash = cert_hash(&self_signed().unwrap());
        assert_eq!(parse_hash(&auth::hex(&hash)).unwrap(), hash);
        assert!(parse_hash("abc").is_err());
    }
}
