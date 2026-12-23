//! The public servers: those that said they're there lately, and that we
//! could reach from here ourselves, holding the key they signed with. So
//! nobody can list a server that isn't theirs, or that isn't at all.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use superbrick_common::auth::Key;
use superbrick_common::master::{Heartbeat, LISTED_SECS, Listed, Listing, one_line};
use superbrick_server::access::network_of;
use superbrick_server::config::{DESCRIPTION_MAX, NAME_MAX};
use superbrick_server::net::{self, Target};

/// How long until a server is tried again: one that worked, and one that
/// didn't.
const RECHECK: Duration = Duration::from_secs(10 * 60);
const RETRY: Duration = Duration::from_secs(60);
const CHECK_TIME: Duration = Duration::from_secs(8);
/// Most servers from one address, and in all.
const FROM_ONE: usize = 20;
const MOST: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
enum State {
    New,
    Reached,
    Failed(String),
}

struct Entry {
    listed: Listed,
    from: IpAddr,
    seen: Instant,
    /// When its last request was signed: older ones are repeats.
    signed: u64,
    state: State,
    /// When it was last tried, or started to be.
    tried: Option<Instant>,
}

#[derive(Default)]
pub struct Servers(HashMap<Key, Entry>);

/// A server to try to reach.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    key: Key,
    address: String,
    cert: [u8; 32],
}

impl Servers {
    fn forget_old(&mut self, now: Instant) {
        let keep = Duration::from_secs(LISTED_SECS);
        self.0
            .retain(|_, e| now.saturating_duration_since(e.seen) < keep);
    }

    /// Take a heartbeat from the server `key` at `from`, signed at
    /// `signed`: how its listing is, and what to check about it.
    pub fn beat(
        &mut self,
        key: Key,
        from: IpAddr,
        signed: u64,
        beat: Heartbeat,
        now: Instant,
    ) -> Result<(Listing, Option<Check>), &'static str> {
        self.forget_old(now);
        let old = self.0.get(&key);
        if old.is_some_and(|e| signed < e.signed) {
            return Err("that's an old request");
        }
        if beat.leaving {
            self.0.remove(&key);
            return Ok((Listing::Gone, None));
        }
        let from = from.to_canonical();
        let address = match &beat.address {
            Some(a) => address(a, beat.port)?,
            None => SocketAddr::new(from, beat.port).to_string(),
        };
        if old.is_none() {
            let network = network_of(from);
            let theirs = |e: &&Entry| network_of(e.from) == network;
            if self.0.len() >= MOST || self.0.values().filter(theirs).count() >= FROM_ONE {
                return Err("too many servers");
            }
        }
        let name = one_line(&beat.name, NAME_MAX);
        if name.is_empty() {
            return Err("a server needs a name");
        }
        let listed = Listed {
            key,
            address,
            name,
            description: one_line(&beat.description, DESCRIPTION_MAX),
            players: beat.players,
            max_players: beat.max_players,
            accounts: beat.accounts,
            rules: one_line(&beat.rules, superbrick_common::rules::TOLD_MAX),
            cert: beat.cert,
            protocol: beat.protocol,
        };
        let entry = self.0.entry(key).or_insert_with(|| Entry {
            listed: listed.clone(),
            from,
            seen: now,
            signed,
            state: State::New,
            tried: None,
        });
        if entry.listed.address != listed.address {
            entry.state = State::New;
            entry.tried = None;
        }
        (entry.listed, entry.from, entry.seen, entry.signed) = (listed, from, now, signed);
        let again = match entry.state {
            State::New => CHECK_TIME * 2, // (One may be going on.)
            State::Reached => RECHECK,
            State::Failed(_) => RETRY,
        };
        let due = entry
            .tried
            .is_none_or(|t| now.saturating_duration_since(t) >= again);
        let check = due.then(|| {
            entry.tried = Some(now);
            Check {
                key,
                address: entry.listed.address.clone(),
                cert: entry.listed.cert,
            }
        });
        let address = entry.listed.address.clone();
        let listing = match &entry.state {
            State::New => Listing::Checking,
            State::Reached => Listing::Listed { address },
            State::Failed(why) => Listing::Unreachable {
                address,
                why: why.clone(),
            },
        };
        Ok((listing, check))
    }

    /// How `check` went.
    pub fn checked(&mut self, check: &Check, result: Result<(), String>) {
        if let Some(e) = self.0.get_mut(&check.key)
            && e.listed.address == check.address
        {
            e.state = match result {
                Ok(()) => State::Reached,
                Err(why) => State::Failed(why),
            };
        }
    }

    /// The servers to show, the busiest first.
    pub fn list(&mut self, now: Instant) -> Vec<Listed> {
        self.forget_old(now);
        let mut list: Vec<Listed> = self
            .0
            .values()
            .filter(|e| e.state == State::Reached)
            .map(|e| e.listed.clone())
            .collect();
        list.sort_by(|a, b| {
            let by = |s: &Listed| (std::cmp::Reverse(s.players), s.name.to_lowercase(), s.key);
            by(a).cmp(&by(b))
        });
        list
    }
}

/// `text` as `host:port`, with `port` if it has none.
fn address(text: &str, port: u16) -> Result<String, &'static str> {
    const BAD: &str = "a server's address is host or host:port";
    let text = text.trim();
    if let Ok(ip) = text.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port).to_string());
    }
    if let Ok(a) = text.parse::<SocketAddr>() {
        return Ok(a.to_string());
    }
    let (host, port) = match text.split_once(':') {
        Some((host, p)) => (host, p.parse().map_err(|_| BAD)?),
        None => (text, port),
    };
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    if host.is_empty() || host.len() > 253 || !host.chars().all(ok) {
        return Err(BAD);
    }
    Ok(format!("{}:{port}", host.to_ascii_lowercase()))
}

impl Check {
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Try to reach the server. Unless `private`, only out on the internet:
    /// it's not for others to have us knock on doors in here.
    pub async fn run(&self, private: bool) -> Result<(), String> {
        let reach = async {
            let found = tokio::net::lookup_host(&self.address)
                .await
                .map_err(|_| "its address isn't known".to_string())?;
            let mut why = "it's a private address".to_string();
            for addr in found.filter(|a| private || is_public(a.ip())).take(4) {
                let target = Target {
                    url: format!("https://{addr}"),
                    key: Some(self.key),
                    cert: Some(self.cert),
                };
                match net::probe(&target).await {
                    Ok(_) => return Ok(()),
                    Err(err) => why = err.root_cause().to_string(),
                }
            }
            Err(why)
        };
        tokio::time::timeout(CHECK_TIME, reach)
            .await
            .unwrap_or_else(|_| Err("no answer".into()))
    }
}

/// Whether `ip` is out on the internet, not on a network of someone's own
/// or special in some way.
fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            // Global unicast, but for documentation, and the ways to write
            // an IPv4 address in it (6to4, Teredo).
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && s[1] == 0xdb8)
                && !(s[0] == 0x2001 && s[1] == 0)
                && s[0] != 0x2002
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beat(address: Option<&str>) -> Heartbeat {
        Heartbeat {
            address: address.map(str::to_string),
            port: 4433,
            name: "Ours\n".into(),
            description: "x".repeat(1000),
            players: 1,
            max_players: 16,
            accounts: true,
            rules: String::new(),
            cert: [1; 32],
            protocol: 1,
            leaving: false,
        }
    }

    const FROM: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(8, 8, 8, 8));

    #[test]
    fn servers_are_listed_once_reached_until_they_go_quiet() {
        let (mut s, now) = (Servers::default(), Instant::now());
        let (listing, check) = s.beat([1; 32], FROM, 10, beat(None), now).unwrap();
        assert_eq!(listing, Listing::Checking);
        let check = check.unwrap();
        assert_eq!(check.address, "8.8.8.8:4433");
        assert!(s.list(now).is_empty());
        // Not again while that's going on.
        assert_eq!(s.beat([1; 32], FROM, 11, beat(None), now).unwrap().1, None);
        s.checked(&check, Ok(()));
        let list = s.list(now);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Ours");
        assert_eq!(list[0].description.len(), DESCRIPTION_MAX);
        assert!(s.beat([1; 32], FROM, 5, beat(None), now).is_err(), "old");
        // Somewhere else: to be checked anew.
        let moved = s
            .beat([1; 32], FROM, 12, beat(Some("Play.example:1")), now)
            .unwrap();
        assert_eq!(moved.0, Listing::Checking);
        assert_eq!(moved.1.as_ref().unwrap().address, "play.example:1");
        s.checked(&check, Ok(())); // Of the old address: no matter.
        assert!(s.list(now).is_empty());
        s.checked(&moved.1.unwrap(), Ok(()));
        assert_eq!(s.list(now).len(), 1);
        assert!(s.list(now + Duration::from_secs(LISTED_SECS)).is_empty());
    }

    #[test]
    fn one_address_doesnt_fill_the_list() {
        let (mut s, now) = (Servers::default(), Instant::now());
        for n in 0..FROM_ONE as u8 {
            s.beat([n; 32], FROM, 1, beat(None), now).unwrap();
        }
        assert!(s.beat([99; 32], FROM, 1, beat(None), now).is_err());
        let other = "9.9.9.9".parse().unwrap();
        assert!(s.beat([99; 32], other, 1, beat(None), now).is_ok());
        let mut leaving = beat(None);
        leaving.leaving = true;
        assert_eq!(
            s.beat([0; 32], FROM, 2, leaving, now).unwrap().0,
            Listing::Gone
        );
        assert!(s.beat([98; 32], FROM, 1, beat(None), now).is_ok());
    }

    #[test]
    fn addresses_are_read_and_private_ones_known() {
        assert_eq!(address("a.example", 5).unwrap(), "a.example:5");
        assert_eq!(address("::1", 5).unwrap(), "[::1]:5");
        assert_eq!(address("1.2.3.4:6", 5).unwrap(), "1.2.3.4:6");
        for bad in ["", "a b", "a/b", "a:b", "user@a", "a:1:2"] {
            assert!(address(bad, 5).is_err(), "{bad}");
        }
        let public = |a: &str| is_public(a.parse().unwrap());
        assert!(public("8.8.8.8") && public("2606:4700::1"));
        for no in [
            "10.1.2.3",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "::ffff:10.0.0.1",
            "fd00::1",
            "fe80::1",
            "2002:0a00:0001::1",
            "0.0.0.0",
        ] {
            assert!(!public(no), "{no}");
        }
    }
}
