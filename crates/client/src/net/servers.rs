//! The servers we know (§7.7), kept in `servers.json`: each by its address
//! and, once joined, its key. From then on only the server with that key
//! is taken for it, wherever it is.

use serde::{Deserialize, Serialize};
use superbrick_common::auth::{self, CertHash, Key};

use crate::worlds::{self, server_url};

const FILE: &str = "servers.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    /// `host` or `host:port`.
    pub address: String,
    /// In hex; none until we've met.
    #[serde(default)]
    key: Option<String>,
    /// Its TLS certificate's hash when last seen, for the browser.
    #[serde(default)]
    cert: Option<String>,
}

impl Saved {
    pub fn new(name: &str, address: &str, key: Option<Key>, cert: Option<CertHash>) -> Self {
        Self {
            name: name.into(),
            address: address.into(),
            key: key.map(|k| auth::hex(&k)),
            cert: cert.map(|c| auth::hex(&c)),
        }
    }

    pub fn key(&self) -> Option<Key> {
        auth::unhex(self.key.as_ref()?)
    }

    pub fn cert(&self) -> Option<CertHash> {
        auth::unhex(self.cert.as_ref()?)
    }
}

/// The servers kept, in order. The first time, the one joined last before
/// there was a list.
pub fn list() -> Vec<Saved> {
    if crate::keep::read(FILE).is_some() {
        return crate::keep::read_json(FILE).unwrap_or_default();
    }
    let old = worlds::last_server().map(|(address, hash)| {
        let mut s = Saved::new(&address, &address, None, None);
        s.cert = auth::unhex::<32>(&hash).map(|h| auth::hex(&h));
        s
    });
    old.into_iter().collect()
}

pub fn save(list: &[Saved]) {
    crate::keep::write_json(FILE, &list);
}

/// The key and certificate the server at `url` had, if we know it.
pub fn known(url: &str) -> (Option<Key>, Option<CertHash>) {
    list()
        .iter()
        .find(|s| server_url(&s.address) == url)
        .map_or((None, None), |s| (s.key(), s.cert()))
}

/// Keep the server just joined: `met`, with its key.
pub fn remember(met: Saved) {
    let mut all = list();
    note(&mut all, met);
    save(&all);
}

/// Put `met` in `list`: over what was there with its key, or with its
/// address and no key yet; or as another.
fn note(list: &mut Vec<Saved>, met: Saved) {
    let same_key = list
        .iter()
        .position(|s| s.key.is_some() && s.key == met.key);
    let at = same_key.or_else(|| {
        list.iter()
            .position(|s| s.key.is_none() && server_url(&s.address) == server_url(&met.address))
    });
    match at {
        Some(i) => list[i] = met,
        None => list.push(met),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_are_known_by_their_keys() {
        let mut list = vec![Saved::new("home", "home.example", None, None)];
        // Met: the entry typed in gets its key and name.
        let met = |name: &str, address: &str, key: u8| {
            Saved::new(name, address, Some([key; 32]), Some([0; 32]))
        };
        note(&mut list, met("Home", "home.example:4433", 1));
        assert_eq!(list, [met("Home", "home.example:4433", 1)]);
        // Moved: the same one, elsewhere.
        note(&mut list, met("Home", "10.0.0.5:4433", 1));
        assert_eq!(list, [met("Home", "10.0.0.5:4433", 1)]);
        // Another in its old place doesn't take over from it.
        note(&mut list, met("Other", "10.0.0.5:4433", 2));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].key(), Some([1; 32]));
    }

    #[test]
    fn the_list_is_kept() {
        assert!(known("https://a.example:4433").0.is_none());
        remember(Saved::new("A", "a.example", Some([3; 32]), None));
        assert_eq!(known("https://a.example:4433"), (Some([3; 32]), None));
        assert_eq!(list().len(), 1 + worlds::last_server().map_or(0, |_| 1));
    }
}
