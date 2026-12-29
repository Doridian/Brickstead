//! Devices that were signed out of their accounts before their certificates ran
//! out, as the hub tells of them (§7.4): nobody gets in with those, and who's
//! in with one is sent off. They're kept in the world folder, so that they stay
//! out if the server starts anew while the hub's away.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Context;
use brickstead_common::auth::Key;
use brickstead_common::hub;
use serde::{Deserialize, Serialize};

const FILE: &str = "hub-revoked.json";

/// As kept.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    /// Whose word it is.
    hub: String,
    #[serde(flatten)]
    said: hub::Revoked,
}

#[derive(Default)]
pub struct Revoked {
    /// The number of the last one heard of.
    upto: u64,
    /// Until when the certificates of each don't count.
    all: HashMap<Key, u64>,
    kept: Option<(PathBuf, String)>,
}

impl Revoked {
    /// Those the hub at `hub` told of before, kept in folder `dir`. What
    /// can't be read is put aside: the hub tells of them all again.
    pub fn load(dir: &std::path::Path, hub: &str) -> Self {
        let path = dir.join(FILE);
        let mut out = Self::default();
        match std::fs::read(&path) {
            Ok(text) => match serde_json::from_slice::<Kept>(&text) {
                Ok(kept) if kept.hub == hub => out.take(kept.said),
                Ok(_) => {}
                Err(err) => {
                    log::warn!("{} can't be read, so it's put aside: {err}", path.display());
                    let _ = std::fs::rename(&path, path.with_extension("json.bad"));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => log::warn!("reading {}: {err}", path.display()),
        }
        out.kept = Some((path, hub.to_string()));
        out
    }

    /// The number of the last one heard of, to ask for the next with.
    pub fn upto(&self) -> u64 {
        self.upto
    }

    /// Whether a certificate of the device `key` that runs out at `expires` is
    /// from before it was signed out.
    pub fn is_out(&self, key: &Key, expires: u64) -> bool {
        self.all.get(key).is_some_and(|&until| expires <= until)
    }

    fn take(&mut self, said: hub::Revoked) {
        self.upto = said.upto;
        for d in said.devices {
            let until = self.all.entry(d.key).or_default();
            *until = d.until.max(*until);
        }
    }

    /// Hear what the hub has `said`, at `now`.
    pub fn hear(&mut self, said: hub::Revoked, now: u64) {
        if said.upto == self.upto && said.devices.is_empty() {
            return;
        }
        self.take(said);
        self.all.retain(|_, until| *until > now);
        if let Err(err) = self.keep() {
            log::warn!("couldn't keep who was signed out: {err:#}");
        }
    }

    fn keep(&self) -> anyhow::Result<()> {
        let Some((path, hub)) = &self.kept else {
            return Ok(());
        };
        let devices = (self.all.iter())
            .map(|(&key, &until)| hub::SignedOut { key, until })
            .collect();
        let kept = Kept {
            hub: hub.clone(),
            said: hub::Revoked {
                upto: self.upto,
                devices,
            },
        };
        let new = path.with_extension("json.new");
        std::fs::write(&new, serde_json::to_vec(&kept)?)
            .and_then(|()| std::fs::rename(&new, path))
            .with_context(|| format!("writing {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::auth;

    use super::*;

    fn said(upto: u64, devices: &[(u8, u64)]) -> hub::Revoked {
        let devices = devices.iter().map(|&(key, until)| hub::SignedOut {
            key: [key; 32],
            until,
        });
        hub::Revoked {
            upto,
            devices: devices.collect(),
        }
    }

    #[test]
    fn who_was_signed_out_stays_out_over_a_restart() {
        let name = format!("revoked-{}", auth::hex(&auth::random::<8>()));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Revoked::load(&dir, "https://a.example");
        r.hear(said(3, &[(1, 100), (2, 50)]), 10);
        assert!(r.is_out(&[1; 32], 100) && !r.is_out(&[1; 32], 101));
        assert!(!r.is_out(&[3; 32], 1));
        let r = Revoked::load(&dir, "https://a.example");
        assert!(r.is_out(&[1; 32], 100) && r.is_out(&[2; 32], 50));
        assert_eq!(r.upto(), 3);
        // Another hub's word is another matter.
        assert_eq!(Revoked::load(&dir, "https://b.example").upto(), 0);
        std::fs::write(dir.join(FILE), "junk").unwrap();
        assert_eq!(Revoked::load(&dir, "https://a.example").upto(), 0);
        assert!(dir.join("hub-revoked.json.bad").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_has_run_out_anyway_is_forgotten() {
        let mut r = Revoked::default();
        r.hear(said(1, &[(1, 100)]), 10);
        r.hear(said(2, &[(2, 300)]), 200);
        assert_eq!(r.all.len(), 1);
        // A hub that began anew counts from there.
        r.hear(said(1, &[]), 200);
        assert_eq!(r.upto(), 1);
    }
}
