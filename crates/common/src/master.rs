//! What's said to the master server (§7.5): JSON over HTTPS, shared by it,
//! the game and dedicated servers. Requests made by a key rather than from
//! the website are [`Signed`].

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::{self, Identity, Key};

/// The master server used unless told otherwise: set by whoever builds the
/// game (`SUPERBRICK_MASTER`), if there is one.
pub const DEFAULT_URL: Option<&str> = option_env!("SUPERBRICK_MASTER");

/// How far apart the clocks of whoever signs and the master server may
/// be, in seconds.
pub const CLOCK_SLACK: u64 = 5 * 60;

/// How often a public server tells the master server it's there, in
/// seconds, and how long after the last time it's still listed.
pub const HEARTBEAT_SECS: u64 = 60;
pub const LISTED_SECS: u64 = 150;

/// Where requests go.
pub mod paths {
    pub const INFO: &str = "/api/info";
    /// [`Signed`](super::Signed)<[`LinkStart`](super::LinkStart)>: ask to
    /// sign this device in, answered with a [`Link`](super::Link).
    pub const LINK: &str = "/api/link";
    /// `Signed<()>`: the certificate for this device's account, answered
    /// with an [`Account`](super::Account).
    pub const ACCOUNT: &str = "/api/account";
    /// The same, but for the game on the master server's own website: for
    /// the account signed in there, going by its cookie.
    pub const SITE_ACCOUNT: &str = "/api/me/game";
    /// Sign out of the website.
    pub const LOGOUT: &str = "/api/logout";
    /// `Signed<()>`: sign this device out.
    pub const UNLINK: &str = "/api/unlink";
    /// Get the public servers, or as `Signed<Heartbeat>` be one.
    pub const SERVERS: &str = "/api/servers";
    /// Then a name: whose it is, as a [`User`](super::User).
    pub const USERS: &str = "/api/users/";
}

/// Keys and the like, as hex in JSON.
mod as_hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer, const N: usize>(v: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::auth::hex(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<[u8; N], D::Error> {
        let s = String::deserialize(d)?;
        crate::auth::unhex(&s).ok_or_else(|| D::Error::custom("not the right hex digits"))
    }
}

/// The master server itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// What it signs account certificates with.
    #[serde(with = "as_hex")]
    pub key: Key,
}

/// A request signed by a key: for one path of one master server, at one
/// time.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Signed {
    #[serde(with = "as_hex")]
    pub key: Key,
    #[serde(with = "as_hex")]
    pub sig: auth::Sig,
    /// Seconds since 1970.
    pub time: u64,
    /// The request proper, JSON as signed.
    pub body: String,
}

const REQUEST: &str = "superbrick request";

impl Signed {
    /// `body` for `path` at the master server `master` (its URL).
    pub fn new(who: &Identity, master: &str, path: &str, body: &impl Serialize) -> Self {
        let body = serde_json::to_string(body).expect("plain data");
        let time = now();
        let parts: [&[u8]; 4] = [
            master.as_bytes(),
            path.as_bytes(),
            &time.to_le_bytes(),
            body.as_bytes(),
        ];
        Self {
            key: who.public(),
            sig: who.sign(REQUEST, &parts),
            time,
            body,
        }
    }

    /// What's asked, if the signature is right and recent.
    pub fn open<T: DeserializeOwned>(&self, master: &str, path: &str) -> Result<T, String> {
        let parts: [&[u8]; 4] = [
            master.as_bytes(),
            path.as_bytes(),
            &self.time.to_le_bytes(),
            self.body.as_bytes(),
        ];
        if !auth::verify(&self.key, REQUEST, &parts, &self.sig) {
            return Err(format!(
                "the signature is wrong (is this master server at {master}?)"
            ));
        }
        if self.time.abs_diff(now()) > CLOCK_SLACK {
            return Err("the clock is wrong: set it, and try again".into());
        }
        serde_json::from_str(&self.body).map_err(|e| format!("bad request: {e}"))
    }
}

/// Seconds since 1970.
pub fn now() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::{SystemTime, UNIX_EPOCH};
    #[cfg(target_arch = "wasm32")]
    use web_time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkStart {
    /// What to call the device where its owner sees it.
    pub device: String,
}

/// Signing in: the player opens `url`, checks that it shows `code`, and
/// says yes there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub code: String,
    pub url: String,
    /// Seconds it stays open for.
    pub expires_in: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    /// A UUID.
    pub id: String,
    pub name: String,
}

/// The account a device is signed in to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    #[serde(flatten)]
    pub user: User,
    /// An [`auth::Certificate`], in hex.
    pub certificate: String,
    /// When it runs out (seconds since 1970).
    pub expires: u64,
}

/// A server saying it's there, and wants listing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heartbeat {
    /// `host:port` to be reached at, or none for wherever this request
    /// comes from.
    pub address: Option<String>,
    pub port: u16,
    pub name: String,
    pub description: String,
    pub players: u16,
    pub max_players: u16,
    pub accounts: bool,
    /// Its TLS certificate's hash, which browsers need.
    #[serde(with = "as_hex")]
    pub cert: auth::CertHash,
    pub protocol: u16,
    /// Stopping: take it off the list.
    pub leaving: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatReply {
    pub listing: Listing,
    /// The master server's key now.
    #[serde(with = "as_hex")]
    pub key: Key,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Listing {
    /// Being tried from outside; listed once that works.
    Checking,
    Listed {
        address: String,
    },
    /// It can't be reached from outside, and why.
    Unreachable {
        address: String,
        why: String,
    },
    Gone,
}

/// A public server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    #[serde(with = "as_hex")]
    pub key: Key,
    pub address: String,
    pub name: String,
    pub description: String,
    pub players: u16,
    pub max_players: u16,
    pub accounts: bool,
    #[serde(with = "as_hex")]
    pub cert: auth::CertHash,
    pub protocol: u16,
}

/// What went wrong with a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub error: String,
}

/// A master server's URL, tidied: a scheme, host and maybe port, no more.
/// Only `https`, as its word is taken for who players are, or this very
/// computer.
pub fn clean_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/').to_ascii_lowercase();
    let (scheme, host) = url
        .split_once("://")
        .ok_or("a master server's address starts with https://")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
    if host.is_empty() || !host.chars().all(plain) {
        return Err("a master server's address is https://host or https://host:port".into());
    }
    let bare = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next(),
        None => host.split(':').next(),
    };
    let here = matches!(bare, Some("localhost" | "127.0.0.1" | "::1"));
    match scheme {
        "https" => Ok(url),
        "http" if here => Ok(url),
        _ => Err("a master server's address starts with https://".into()),
    }
}

/// `text` fit to show in a list: on one line, `max` characters at most.
pub fn one_line(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_requests_are_for_one_place_and_time() {
        let who = Identity::generate();
        let start = LinkStart {
            device: "desk".into(),
        };
        let s = Signed::new(&who, "https://a.example", paths::LINK, &start);
        let json = serde_json::to_string(&s).unwrap();
        let s: Signed = serde_json::from_str(&json).unwrap();
        assert_eq!(s.open("https://a.example", paths::LINK), Ok(start));
        assert!(
            s.open::<LinkStart>("https://b.example", paths::LINK)
                .is_err()
        );
        assert!(
            s.open::<LinkStart>("https://a.example", paths::UNLINK)
                .is_err()
        );
        let mut late = s.clone();
        late.time += 1;
        assert!(
            late.open::<LinkStart>("https://a.example", paths::LINK)
                .is_err()
        );
    }

    #[test]
    fn master_servers_are_reached_safely() {
        assert_eq!(
            clean_url(" https://Bricks.example/ ").as_deref(),
            Ok("https://bricks.example")
        );
        assert!(clean_url("http://localhost:8080").is_ok());
        assert!(clean_url("http://[::1]:8080").is_ok());
        for bad in [
            "bricks.example",
            "http://bricks.example",
            "http://localhost.evil.example",
            "http://localhost@evil.example",
            "https://a.example/path",
            "https://",
        ] {
            assert!(clean_url(bad).is_err(), "{bad}");
        }
    }
}
