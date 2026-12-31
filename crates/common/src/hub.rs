//! What's said to the hub (§7.5): JSON over HTTPS, shared by it,
//! the game and dedicated servers. Requests made by a key rather than from
//! the website are [`Signed`].

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::{self, Identity, Key};

/// The hub used unless told otherwise: set by whoever builds the
/// game (`BRICKSTEAD_HUB`), if there is one.
pub const DEFAULT_URL: Option<&str> = option_env!("BRICKSTEAD_HUB");

/// How far apart the clocks of whoever signs and the hub may
/// be, in seconds.
pub const CLOCK_SLACK: u64 = 5 * 60;

/// How often a public server tells the hub it's there, in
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
    /// The same, but for the game on the hub's own website: for
    /// the account signed in there, going by its cookie.
    pub const SITE_ACCOUNT: &str = "/api/me/game";
    /// Sign out of the website.
    pub const LOGOUT: &str = "/api/logout";
    /// `Signed<()>`: sign this device out.
    pub const UNLINK: &str = "/api/unlink";
    /// Get the public servers, or as `Signed<Heartbeat>` be one.
    pub const SERVERS: &str = "/api/servers";
    /// Then the number of the last one heard of (0 for none): the devices signed
    /// out since, as [`Revoked`](super::Revoked). With none it's answered once
    /// there's one, or after [`REVOKED_WAIT`](super::REVOKED_WAIT).
    pub const REVOKED: &str = "/api/revoked/";
    /// Then a name: whose it is, as a [`User`](super::User).
    pub const USERS: &str = "/api/users/";
    /// `Signed<Report>`: something's wrong, says who's signed in on this
    /// device.
    pub const REPORT: &str = "/api/report";
    /// The same, for the game on the hub's own website.
    pub const SITE_REPORT: &str = "/api/me/report";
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

/// The hub itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// What it signs account certificates with.
    #[serde(with = "as_hex")]
    pub key: Key,
}

/// A request signed by a key: for one path of one hub, at one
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

const REQUEST: &str = "brickstead request";

impl Signed {
    /// `body` for `path` at the hub `hub` (its URL).
    pub fn new(who: &Identity, hub: &str, path: &str, body: &impl Serialize) -> Self {
        let body = serde_json::to_string(body).expect("plain data");
        let time = now();
        let parts: [&[u8]; 4] = [
            hub.as_bytes(),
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
    pub fn open<T: DeserializeOwned>(&self, hub: &str, path: &str) -> Result<T, String> {
        let parts: [&[u8]; 4] = [
            hub.as_bytes(),
            path.as_bytes(),
            &self.time.to_le_bytes(),
            self.body.as_bytes(),
        ];
        if !auth::verify(&self.key, REQUEST, &parts, &self.sig) {
            return Err(format!("the signature is wrong (is this hub at {hub}?)"));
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

/// For how long servers are kept waiting for news of devices signed out, in
/// seconds: less than any proxy in between gives up after.
pub const REVOKED_WAIT: u64 = 20;

/// Devices whose certificates count no longer, though they haven't run out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoked {
    /// The number to ask for the next ones with. Less than the one asked with
    /// if the hub began anew.
    pub upto: u64,
    pub devices: Vec<SignedOut>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOut {
    #[serde(with = "as_hex")]
    pub key: Key,
    /// Its certificates that run out by then don't count (seconds since 1970).
    /// One from signing in again runs out later.
    pub until: u64,
}

/// What a player says is wrong (`/report`), for whoever runs the hub
///  to look into.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Their words, and where and when it was, as Markdown.
    pub text: String,
    /// What they saw: a PNG, in Base64, or nothing if they left it out.
    pub shot: String,
}

/// Said of a picture that isn't one. Hubs up to 0.2.7 say it of none, too,
/// which games know them by.
pub const NO_PNG: &str = "the picture isn't a PNG";

/// The longest text and the biggest picture (bytes) a report may have.
pub const REPORT_TEXT: usize = 8 << 10;
pub const REPORT_SHOT: usize = 6 << 20;

impl Report {
    /// An empty `png` is none.
    pub fn new(text: String, png: &[u8]) -> Self {
        use base64::prelude::*;
        Self {
            text,
            shot: BASE64_STANDARD.encode(png),
        }
    }

    /// The picture, if there's one: it has to be a PNG and not too big.
    pub fn png(&self) -> Result<Option<Vec<u8>>, String> {
        use base64::prelude::*;
        if self.shot.is_empty() {
            return Ok(None);
        }
        let png = (BASE64_STANDARD.decode(&self.shot)).map_err(|_| "the picture isn't readable")?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(NO_PNG.into());
        }
        if png.len() > REPORT_SHOT {
            return Err("the picture's too big".into());
        }
        Ok(Some(png))
    }
}

/// A UTC date and time from seconds since 1970: ("2026-12-21", "10:12:45").
pub fn civil(secs: u64) -> (String, String) {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        format!("{y:04}-{m:02}-{d:02}"),
        format!("{:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60),
    )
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
    /// Its rules, as `Rules::told` says them; older servers don't.
    #[serde(default)]
    pub rules: String,
    /// Whether it has a password; older servers don't say.
    #[serde(default)]
    pub password: bool,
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
    /// The hub's key now.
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
    /// Its rules, as `Rules::told` says them; older servers don't.
    #[serde(default)]
    pub rules: String,
    /// Whether it has a password; older servers don't say.
    #[serde(default)]
    pub password: bool,
    #[serde(with = "as_hex")]
    pub cert: auth::CertHash,
    pub protocol: u16,
    /// Run by those who run the hub, who say so: it's not for the server to.
    #[serde(default)]
    pub official: bool,
}

/// What went wrong with a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub error: String,
}

/// A hub's URL, tidied: a scheme, host and maybe port, no more.
/// Only `https`, as its word is taken for who players are, or this very
/// computer.
pub fn clean_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/').to_ascii_lowercase();
    let (scheme, host) = url
        .split_once("://")
        .ok_or("a hub's address starts with https://")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
    if host.is_empty() || !host.chars().all(plain) {
        return Err("a hub's address is https://host or https://host:port".into());
    }
    let bare = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next(),
        None => host.split(':').next(),
    };
    let here = matches!(bare, Some("localhost" | "127.0.0.1" | "::1"));
    match scheme {
        "https" => Ok(url),
        "http" if here => Ok(url),
        _ => Err("a hub's address starts with https://".into()),
    }
}

/// Whether `c` shows as nothing itself but may change how what's round it
/// reads: turns it about, breaks the line, or tells apart two names that look
/// the same.
pub fn is_unseen(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{e0000}'..='\u{e007f}')
}

/// `text` fit to show in a list: on one line, `max` characters at most.
pub fn one_line(text: &str, max: usize) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !is_unseen(c))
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
    fn what_cant_be_seen_isnt_in_a_name() {
        assert_eq!(one_line("a\u{202e}b\u{2028}c\u{200b}\n", 9), "abc");
        assert_eq!(one_line(" \u{200b}\u{2060} ", 9), "");
        assert_eq!(one_line("Bäckerei 🧱", 9), "Bäckerei");
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil(0), ("1970-01-01".into(), "00:00:00".into()));
        assert_eq!(
            civil(1_798_020_765),
            ("2026-12-23".into(), "10:12:45".into())
        );
        assert_eq!(civil(951_782_400), ("2000-02-29".into(), "00:00:00".into()));
    }

    #[test]
    fn hubs_are_reached_safely() {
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
