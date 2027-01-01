//! Who's who (§7.4): players, servers and the hub are each an
//! Ed25519 key, and prove it by signing.
//!
//! Joining a server starts with a handshake, before any game message:
//!
//! 1. The client sends a [`Knock`]: a random nonce, and the hash of the TLS
//!    certificate it sees at the other end.
//! 2. The server answers [`Hello`]: its key, a nonce of its own, and what it
//!    is ([`ServerStatus`]), signed together with the knock. The client
//!    checks that, against the key it knows the server by if it does. (This
//!    much is also how a server is asked how it's doing.)
//! 3. The client sends a [`Proof`]: its key and name, and a certificate from
//!    the hub if it has an account, signed together with
//!    everything before.
//! 4. The server says yes or no ([`Verdict`]).
//!
//! What's signed holds both nonces, the server's key and its TLS
//! certificate. So a proof can't be used twice, and a server can't pass it
//! on to join another one as the player: the other server's certificate
//! isn't the one the player saw. No secret is ever sent, with or without
//! accounts.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::protocol::{PlayerId, from_wire, to_wire};

/// The version of everything said between client and server, the handshake
/// and the game's messages both. Goes up whenever either changes: the two
/// ends must match.
pub const PROTOCOL: u16 = 14;

/// A public key.
pub type Key = [u8; 32];
pub type Sig = [u8; 64];
/// The SHA-256 of a TLS certificate.
pub type CertHash = [u8; 32];

/// What each end sends first of all, so different versions can tell: this,
/// then [`PROTOCOL`] (little-endian).
const MAGIC: [u8; 4] = *b"SBRK";
pub const PRELUDE: usize = 6;

/// Largest handshake message accepted, in bytes: they come from anyone.
pub const MAX_HANDSHAKE: usize = 4096;

/// How long an account certificate lasts, in seconds. Until it runs out
/// its device can join servers even if the hub is away; and if it's signed
/// out meanwhile, those that haven't heard of it from the hub.
pub const CERTIFICATE_SECS: u64 = 24 * 60 * 60;

pub fn prelude() -> [u8; PRELUDE] {
    let mut out = [0; PRELUDE];
    out[..4].copy_from_slice(&MAGIC);
    out[4..].copy_from_slice(&PROTOCOL.to_le_bytes());
    out
}

pub fn check_prelude(bytes: &[u8; PRELUDE]) -> Result<(), AuthError> {
    if bytes[..4] != MAGIC {
        return Err(AuthError::NotOurs);
    }
    match u16::from_le_bytes([bytes[4], bytes[5]]) {
        PROTOCOL => Ok(()),
        theirs => Err(AuthError::Version(theirs)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("it isn't a {} server", crate::GAME_NAME)]
    NotOurs,
    #[error(
        "the other end runs a different version (protocol {0}, this is {PROTOCOL}): update the older one. In the browser, reload the page"
    )]
    Version(u16),
    #[error(
        "the server at this address isn't the one it should be: its key is another. If it was set up \
         anew, remove it from the list and add it again"
    )]
    WrongServer,
    #[error("the server couldn't prove who it is")]
    BadServer,
    #[error("the server speaks for another connection: someone may be listening in")]
    WrongCertificate,
    #[error("you couldn't prove who you are")]
    BadProof,
    #[error("names are 3 to 16 letters, digits or underscores")]
    BadName,
    #[error("this server needs an account: sign in from the Account menu")]
    NeedsAccount,
    #[error("this server takes accounts from {0}, which isn't your hub")]
    OtherHub(String),
    #[error("your account couldn't be confirmed: sign in again from the Account menu")]
    BadAccount,
    #[error("your sign-in has run out: check that the clock is right, or sign in again")]
    Expired,
    #[error("this server has a password")]
    NeedsPassword,
    #[error("that isn't this server's password")]
    WrongPassword,
}

/// `N` random bytes, fit for secrets.
pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    // Going on without randomness would make guessable secrets.
    getrandom::fill(&mut out).expect("the system has randomness");
    out
}

/// A key pair: what a player, server or hub is known by.
#[derive(Clone)]
pub struct Identity(SigningKey);

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", hex(&self.public()))
    }
}

impl Identity {
    pub fn generate() -> Self {
        Self::from_secret(&random())
    }

    pub fn from_secret(secret: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(secret))
    }

    /// To keep, and keep to oneself.
    pub fn secret(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    pub fn public(&self) -> Key {
        self.0.verifying_key().to_bytes()
    }

    /// Sign `parts` as a `purpose`: a signature for one says nothing for
    /// another.
    pub fn sign(&self, purpose: &str, parts: &[&[u8]]) -> Sig {
        self.0.sign(&message(purpose, parts)).to_bytes()
    }

    /// The identity kept in `path`, made the first time. Only its owner
    /// can read the file. One that's there but can't be read is an error:
    /// a new one in its place would lose who this is. (An empty one is only
    /// what's left of making it with no room on the disk.)
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_or_create(path: &std::path::Path) -> std::io::Result<Self> {
        use std::io::{Error, ErrorKind, Write};
        match std::fs::read_to_string(path) {
            Ok(text) if !text.is_empty() => {
                return unhex(text.trim())
                    .map(|s| Self::from_secret(&s))
                    .ok_or_else(|| {
                        Error::new(
                            ErrorKind::InvalidData,
                            format!("{} doesn't hold a key", path.display()),
                        )
                    });
            }
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let new = Self::generate();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        // Written beside, then moved there: it's never half a key.
        let mut beside = path.as_os_str().to_owned();
        beside.push(".new");
        let mut file = options.open(&beside)?;
        file.write_all(format!("{}\n", hex(&new.secret())).as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&beside, path)?;
        Ok(new)
    }
}

/// Whether `sig` is `key`'s for `parts` as a `purpose`.
pub fn verify(key: &Key, purpose: &str, parts: &[&[u8]], sig: &Sig) -> bool {
    VerifyingKey::from_bytes(key).is_ok_and(|k| {
        k.verify_strict(&message(purpose, parts), &Signature::from_bytes(sig))
            .is_ok()
    })
}

/// The bytes signed: each part goes with its length, so what's in one
/// can't pass for part of another.
fn message(purpose: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in std::iter::once(&purpose.as_bytes()).chain(parts) {
        out.extend((part.len() as u32).to_le_bytes());
        out.extend(*part);
    }
    out
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `N` bytes from exactly twice as many hex digits.
pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.as_bytes();
    if s.len() != 2 * N {
        return None;
    }
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = [0; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = digit(s[2 * i])? << 4 | digit(s[2 * i + 1])?;
    }
    Some(out)
}

/// A server's `address` with its `key`, for people to pass on: whoever joins by
/// that gets to that server or none, on their first visit, too.
pub fn with_key(address: &str, key: &Key) -> String {
    format!("{address}#{}", hex(key))
}

/// The address and the key in `text`, if it has one. None if what's there is no
/// key: that's not to be joined as if there were none.
pub fn split_key(text: &str) -> Option<(&str, Option<Key>)> {
    match text.split_once('#') {
        Some((address, key)) => Some((address.trim(), Some(unhex(key.trim())?))),
        None => Some((text.trim(), None)),
    }
}

/// However many bytes `s` says, two hex digits each.
pub fn unhex_all(s: &str) -> Option<Vec<u8>> {
    let pairs = s.as_bytes().chunks(2);
    pairs
        .map(|p| unhex::<1>(std::str::from_utf8(p).ok()?).map(|[b]| b))
        .collect()
}

/// A player's id as people write it: a UUID.
pub fn uuid(id: &PlayerId) -> String {
    let h = hex(id);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

pub fn parse_uuid(s: &str) -> Option<PlayerId> {
    let s = s.trim();
    let dashes = s.bytes().filter(|&b| b == b'-').count();
    if dashes != 0 && dashes != 4 {
        return None;
    }
    unhex(&s.replace('-', ""))
}

/// `id` marked as a UUID of `version`.
fn as_uuid(mut id: PlayerId, version: u8) -> PlayerId {
    id[6] = id[6] & 0x0f | version << 4;
    id[8] = id[8] & 0x3f | 0x80;
    id
}

/// A new account's id: a random (version 4) UUID.
pub fn new_account_id() -> PlayerId {
    as_uuid(random(), 4)
}

/// The id of a player without an account, which follows from their key: a
/// version 8 UUID, so never an account's. Making a key for a given id takes
/// some 2^122 tries.
pub fn offline_id(key: &Key) -> PlayerId {
    let hash = Sha256::new()
        .chain_update(b"brickstead offline player")
        .chain_update(key)
        .finalize();
    as_uuid(hash[..16].try_into().expect("16 of 32 bytes"), 8)
}

pub const NAME_MIN: usize = 3;
pub const NAME_MAX: usize = 16;

/// Whether `name` can be a player's: 3 to 16 ASCII letters, digits and
/// underscores, so no two names look alike and none reads as a command's
/// other words.
pub fn valid_name(name: &str) -> bool {
    (NAME_MIN..=NAME_MAX).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// What a server says about itself to whoever asks.
#[derive(Clone, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct ServerStatus {
    pub name: String,
    pub description: String,
    pub players: u16,
    pub max_players: u16,
    /// The hub whose accounts it takes, if it only lets players
    /// with one in.
    pub accounts: Option<String>,
    /// Its rules, as `Rules::told` says them.
    pub rules: String,
    /// Whether it has a password.
    pub password: bool,
}

impl ServerStatus {
    /// What of our account, `account` at the hub `hub`, to
    /// show this server: nothing if it doesn't ask.
    pub fn account_to_show(
        &self,
        hub: Option<&str>,
        account: Option<Vec<u8>>,
    ) -> Result<Option<Vec<u8>>, AuthError> {
        match &self.accounts {
            None => Ok(None),
            Some(theirs) if hub.is_some_and(|m| m != theirs) => {
                Err(AuthError::OtherHub(theirs.clone()))
            }
            Some(_) => account.map(Some).ok_or(AuthError::NeedsAccount),
        }
    }
}

/// The client's opening.
#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Knock {
    pub nonce: [u8; 32],
    /// The certificate the client sees at the other end.
    pub cert: CertHash,
}

/// The server's answer.
#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Hello {
    pub server: Key,
    pub nonce: [u8; 32],
    /// A [`ServerStatus`], as the bytes signed.
    pub status: Vec<u8>,
    pub sig: Sig,
}

/// Who the client is.
#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Proof {
    pub key: Key,
    /// What to call them; an account's name goes before it.
    pub name: String,
    /// The hub's word for the account the key belongs to
    /// ([`Certificate`]), if it does.
    pub account: Option<Vec<u8>>,
    /// That they know the server's password ([`Knock::knows`]), if they have
    /// one for it.
    pub password: Option<[u8; 32]>,
    pub sig: Sig,
}

#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Verdict {
    /// Come in: the game's messages follow.
    Welcome,
    Refused(String),
    /// It takes the server's password.
    NeedsPassword,
    WrongPassword,
}

/// Longest password a server can have, in characters, and the shortest for
/// one that's open to the internet, where anyone can try.
pub const PASSWORD_MAX: usize = 64;
pub const PASSWORD_MIN: usize = 6;

/// `typed` as a server's password; none if there's nothing of it.
pub fn password(typed: &str) -> Option<String> {
    let password: String = typed.trim().chars().take(PASSWORD_MAX).collect();
    (!password.is_empty()).then_some(password)
}

/// A player who has proved who they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
}

/// Whom a server lets prove themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Accept {
    /// Anyone, known by their key.
    Keys,
    /// Those with an account at the hub with this key.
    Accounts(Key),
}

const SERVER: &str = "brickstead server";
const PLAYER: &str = "brickstead player";
const PASSWORD: &str = "brickstead password";

impl Knock {
    pub fn new(cert: CertHash) -> Self {
        Self {
            nonce: random(),
            cert,
        }
    }

    /// The server's side: answer the knock.
    pub fn answer(&self, server: &Identity, status: &ServerStatus) -> Hello {
        let (nonce, status) = (random(), to_wire(status));
        let sig = server.sign(
            SERVER,
            &[&self.nonce, &self.cert, &server.public(), &nonce, &status],
        );
        Hello {
            server: server.public(),
            nonce,
            status,
            sig,
        }
    }

    /// The client's side: whether `hello` is a good answer, from the server
    /// with the key `expect` if that's known.
    pub fn check(&self, hello: &Hello, expect: Option<&Key>) -> Result<ServerStatus, AuthError> {
        let parts: [&[u8]; 5] = [
            &self.nonce,
            &self.cert,
            &hello.server,
            &hello.nonce,
            &hello.status,
        ];
        if !verify(&hello.server, SERVER, &parts, &hello.sig) {
            return Err(AuthError::BadServer);
        }
        if expect.is_some_and(|k| *k != hello.server) {
            return Err(AuthError::WrongServer);
        }
        from_wire(&hello.status).map_err(|_| AuthError::BadServer)
    }

    /// The client's side: who we are, for the server that answered `hello`
    /// (once [`check`](Self::check)ed).
    pub fn prove(
        &self,
        hello: &Hello,
        player: &Identity,
        name: &str,
        account: Option<Vec<u8>>,
    ) -> Proof {
        let key = player.public();
        let sig = player.sign(PLAYER, &self.proved(hello, &key, name, account.as_deref()));
        Proof {
            key,
            name: name.to_string(),
            account,
            password: None,
            sig,
        }
    }

    /// What shows the server that answered `hello` that the player with `key`
    /// knows `password`. It goes for this knock, this server and this player
    /// only, so whoever gets it can't use it anywhere, and has to guess to
    /// learn the password from it.
    pub fn knows(&self, hello: &Hello, key: &Key, password: &str) -> [u8; 32] {
        let parts: [&[u8]; 6] = [
            &self.nonce,
            &self.cert,
            &hello.server,
            &hello.nonce,
            key,
            password.as_bytes(),
        ];
        Sha256::digest(message(PASSWORD, &parts)).into()
    }

    fn proved<'a>(
        &'a self,
        hello: &'a Hello,
        key: &'a Key,
        name: &'a str,
        account: Option<&'a [u8]>,
    ) -> [&'a [u8]; 7] {
        [
            &self.nonce,
            &self.cert,
            &hello.server,
            &hello.nonce,
            key,
            name.as_bytes(),
            account.unwrap_or_default(),
        ]
    }

    /// The server's side: who `proof` proves the client to be, at `now`
    /// (seconds since 1970). `hello` is what this knock was answered with.
    pub fn admit(
        &self,
        hello: &Hello,
        proof: &Proof,
        accept: &Accept,
        now: u64,
    ) -> Result<Player, AuthError> {
        let parts = self.proved(hello, &proof.key, &proof.name, proof.account.as_deref());
        if !verify(&proof.key, PLAYER, &parts, &proof.sig) {
            return Err(AuthError::BadProof);
        }
        match accept {
            Accept::Keys => {
                if !valid_name(&proof.name) {
                    return Err(AuthError::BadName);
                }
                Ok(Player {
                    id: offline_id(&proof.key),
                    name: proof.name.clone(),
                })
            }
            Accept::Accounts(hub) => {
                let account = proof.account.as_ref().ok_or(AuthError::NeedsAccount)?;
                let c = Certificate::check(account, hub)?;
                if c.device != proof.key {
                    return Err(AuthError::BadAccount);
                }
                if now >= c.expires {
                    return Err(AuthError::Expired);
                }
                Ok(c.player)
            }
        }
    }
}

/// The hub's word that the device with key `device` is
/// `player`'s, until `expires` (seconds since 1970). It's no secret: only
/// the device can use it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certificate {
    pub player: Player,
    pub device: Key,
    pub expires: u64,
}

const ACCOUNT: &str = "brickstead account";

impl Certificate {
    /// Signed bytes: the signature, then the id, device and expiry, then
    /// the name. Laid out by hand, as hubs outlast game versions.
    pub fn issue(&self, hub: &Identity) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(self.player.id);
        body.extend(self.device);
        body.extend(self.expires.to_le_bytes());
        body.extend(self.player.name.as_bytes());
        let mut out = hub.sign(ACCOUNT, &[&body]).to_vec();
        out.extend(body);
        out
    }

    /// Read a certificate and check that `hub` signed it. (Not whether
    /// it has run out.)
    pub fn check(bytes: &[u8], hub: &Key) -> Result<Self, AuthError> {
        let bad = AuthError::BadAccount;
        let (sig, body) = bytes.split_first_chunk::<64>().ok_or(bad.clone())?;
        if !verify(hub, ACCOUNT, &[body], sig) {
            return Err(bad);
        }
        let (id, rest) = body.split_first_chunk::<16>().ok_or(bad.clone())?;
        let (device, rest) = rest.split_first_chunk::<32>().ok_or(bad.clone())?;
        let (expires, name) = rest.split_first_chunk::<8>().ok_or(bad.clone())?;
        let name = std::str::from_utf8(name).map_err(|_| bad.clone())?;
        if !valid_name(name) {
            return Err(bad);
        }
        Ok(Self {
            player: Player {
                id: *id,
                name: name.to_string(),
            },
            device: *device,
            expires: u64::from_le_bytes(*expires),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CERT: CertHash = [7; 32];

    fn joined(
        accept: &Accept,
        player: &Identity,
        account: Option<Vec<u8>>,
    ) -> Result<Player, AuthError> {
        let server = Identity::generate();
        let knock = Knock::new(CERT);
        let hello = knock.answer(&server, &ServerStatus::default());
        knock.check(&hello, Some(&server.public())).unwrap();
        let proof = knock.prove(&hello, player, "Somebody", account);
        knock.admit(&hello, &proof, accept, 1000)
    }

    #[test]
    fn an_address_can_bring_its_key() {
        let text = with_key("a.example:4433", &[10; 32]);
        assert_eq!(split_key(&text), Some(("a.example:4433", Some([10; 32]))));
        assert_eq!(split_key(" a.example "), Some(("a.example", None)));
        for cut_short in ["a.example#", "a.example#0a0a", &text[..text.len() - 1]] {
            assert_eq!(split_key(cut_short), None);
        }
    }

    #[test]
    fn a_key_is_the_same_player_each_time_and_nobody_else() {
        let (a, b) = (Identity::generate(), Identity::generate());
        let first = joined(&Accept::Keys, &a, None).unwrap();
        assert_eq!(first.name, "Somebody");
        assert_eq!(joined(&Accept::Keys, &a, None).unwrap().id, first.id);
        assert_ne!(joined(&Accept::Keys, &b, None).unwrap().id, first.id);
        // Marked as not an account's.
        assert_eq!(uuid(&first.id).as_bytes()[14], b'8');
        assert_eq!(uuid(&new_account_id()).as_bytes()[14], b'4');
    }

    #[test]
    fn claiming_anothers_key_or_name_after_signing_fails() {
        let (server, me, them) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let knock = Knock::new(CERT);
        let hello = knock.answer(&server, &ServerStatus::default());
        let good = knock.prove(&hello, &me, "Myself", None);
        let admit = |p: &Proof| knock.admit(&hello, p, &Accept::Keys, 0);
        assert!(admit(&good).is_ok());
        let mut stolen = good.clone();
        stolen.key = them.public();
        assert_eq!(admit(&stolen), Err(AuthError::BadProof));
        let mut renamed = good.clone();
        renamed.name = "Another".into();
        assert_eq!(admit(&renamed), Err(AuthError::BadProof));
        let rude = knock.prove(&hello, &me, "a b\n", None);
        assert_eq!(admit(&rude), Err(AuthError::BadName));
    }

    /// A server the player joins can't use what they sent to join another
    /// as them.
    #[test]
    fn proofs_cant_be_replayed_or_passed_on() {
        let (server, player) = (Identity::generate(), Identity::generate());
        let knock = Knock::new(CERT);
        let hello = knock.answer(&server, &ServerStatus::default());
        let proof = knock.prove(&hello, &player, "Somebody", None);
        // Again to the same server, which has a new nonce by then.
        let again = knock.answer(&server, &ServerStatus::default());
        assert_eq!(
            knock.admit(&again, &proof, &Accept::Keys, 0),
            Err(AuthError::BadProof)
        );
        // Passed on: the server in the middle hands the player the real
        // one's hello, but had to knock with the real one's certificate.
        let real = Identity::generate();
        let theirs = Knock {
            nonce: knock.nonce,
            cert: [9; 32],
        };
        let real_hello = theirs.answer(&real, &ServerStatus::default());
        assert_eq!(
            knock.check(&real_hello, None),
            Err(AuthError::BadServer),
            "the player notices"
        );
        let fooled = knock.prove(&real_hello, &player, "Somebody", None);
        assert_eq!(
            theirs.admit(&real_hello, &fooled, &Accept::Keys, 0),
            Err(AuthError::BadProof),
            "and the server would too"
        );
    }

    #[test]
    fn servers_are_who_they_were() {
        let (server, other) = (Identity::generate(), Identity::generate());
        let knock = Knock::new(CERT);
        let status = ServerStatus {
            name: "Home".into(),
            ..Default::default()
        };
        let hello = knock.answer(&server, &status);
        assert_eq!(knock.check(&hello, None), Ok(status));
        assert_eq!(
            knock.check(&hello, Some(&other.public())),
            Err(AuthError::WrongServer)
        );
        let mut lying = hello.clone();
        lying.status = to_wire(&ServerStatus::default());
        assert_eq!(knock.check(&lying, None), Err(AuthError::BadServer));
    }

    #[test]
    fn accounts_need_the_hubs_word_for_this_very_device() {
        let (hub, device, other) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let accept = Accept::Accounts(hub.public());
        let c = Certificate {
            player: Player {
                id: new_account_id(),
                name: "Member".into(),
            },
            device: device.public(),
            expires: 2000,
        };
        let good = c.issue(&hub);
        assert_eq!(Certificate::check(&good, &hub.public()), Ok(c.clone()));
        // The account's name, whatever was asked for.
        assert_eq!(
            joined(&accept, &device, Some(good.clone())),
            Ok(c.player.clone())
        );
        assert_eq!(joined(&accept, &device, None), Err(AuthError::NeedsAccount));
        assert_eq!(
            joined(&accept, &other, Some(good.clone())),
            Err(AuthError::BadAccount)
        );
        assert_eq!(
            joined(&accept, &device, Some(c.issue(&other))),
            Err(AuthError::BadAccount)
        );
        let old = Certificate {
            expires: 1000,
            ..c.clone()
        };
        assert_eq!(
            joined(&accept, &device, Some(old.issue(&hub))),
            Err(AuthError::Expired)
        );
        for i in 0..good.len() {
            let mut bent = good.clone();
            bent[i] ^= 1;
            assert!(Certificate::check(&bent, &hub.public()).is_err());
            assert!(Certificate::check(&good[..i], &hub.public()).is_err());
        }
    }

    #[test]
    fn accounts_are_shown_only_where_asked_for() {
        let mut s = ServerStatus::default();
        let mine = Some(vec![1]);
        assert_eq!(s.account_to_show(Some("a"), mine.clone()), Ok(None));
        s.accounts = Some("a".into());
        assert_eq!(s.account_to_show(Some("a"), mine.clone()), Ok(mine.clone()));
        assert_eq!(s.account_to_show(None, None), Err(AuthError::NeedsAccount));
        assert_eq!(
            s.account_to_show(Some("b"), mine),
            Err(AuthError::OtherHub("a".into()))
        );
    }

    #[test]
    fn versions_are_told_apart() {
        assert_eq!(check_prelude(&prelude()), Ok(()));
        let mut newer = prelude();
        newer[4] = newer[4].wrapping_add(1);
        assert!(matches!(check_prelude(&newer), Err(AuthError::Version(_))));
        assert_eq!(check_prelude(b"HTTP/1"), Err(AuthError::NotOurs));
    }

    #[test]
    fn ids_and_keys_read_back() {
        let id = new_account_id();
        assert_eq!(parse_uuid(&uuid(&id)), Some(id));
        assert_eq!(parse_uuid(&hex(&id)), Some(id));
        assert_eq!(parse_uuid("Somebody"), None);
        assert_eq!(unhex::<2>("0aFf"), Some([10, 255]));
        assert_eq!(unhex::<2>("+a+f"), None);
        assert_eq!(unhex_all("0aff01"), Some(vec![10, 255, 1]));
        assert_eq!(unhex_all("0af"), None);
        assert!(valid_name("Dori_42") && !valid_name("ab") && !valid_name("a-b-c"));
        assert!(!valid_name("seventeen_letters") && !valid_name("n\u{e4}me"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn identities_are_kept() {
        let dir = std::env::temp_dir().join(format!("sb-key-{}", hex(&random::<8>())));
        let path = dir.join("key");
        let made = Identity::load_or_create(&path).unwrap();
        let read = Identity::load_or_create(&path).unwrap();
        assert_eq!(made.public(), read.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A damaged one isn't replaced.
        std::fs::write(&path, "junk").unwrap();
        assert!(Identity::load_or_create(&path).is_err());
        // One there was no room to write held nobody.
        std::fs::write(&path, "").unwrap();
        let anew = Identity::load_or_create(&path).unwrap();
        let read = Identity::load_or_create(&path).unwrap();
        assert_eq!(anew.public(), read.public());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_password_shown_to_one_server_is_no_use_at_another() {
        let (knock, me) = (Knock::new([1; 32]), Identity::generate().public());
        let hello = |s: &Identity| knock.answer(s, &ServerStatus::default());
        let (one, other) = (Identity::generate(), Identity::generate());
        let hello_one = hello(&one);
        let shown = knock.knows(&hello_one, &me, "open sesame");
        assert_eq!(shown, knock.knows(&hello_one, &me, "open sesame"));
        assert_ne!(shown, knock.knows(&hello_one, &me, "open sesam"));
        assert_ne!(shown, knock.knows(&hello(&other), &me, "open sesame"));
        assert_ne!(shown, knock.knows(&hello(&one), &me, "open sesame"));
        assert_ne!(shown, knock.knows(&hello_one, &[9; 32], "open sesame"));
        assert_eq!(password("  a b "), Some("a b".into()));
        assert_eq!(password("   "), None);
    }
}
