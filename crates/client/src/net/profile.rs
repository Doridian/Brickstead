//! Who we are to servers (§7.4): a key made the first time and never sent
//! anywhere, which is what makes us the same player each time; the name to
//! go by where no account is needed; and the account we're signed in to, if
//! we are.

#[cfg(not(test))]
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use superbrick_common::auth::{self, Identity};
use superbrick_common::hub::{self, Account};

/// Kept as `profile.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    name: String,
    /// The hub's address, if not the one the game comes with.
    /// (`master` in what games up to 0.2.5 saved.)
    #[serde(alias = "master")]
    hub: Option<String>,
    account: Option<Account>,
}

pub struct Profile {
    pub identity: Identity,
    kept: Kept,
    /// How many times we've signed out since the start.
    outs: u32,
}

/// Which account was asked for: the hub's, and by [`Profile::outs`]
/// since when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub hub: String,
    outs: u32,
}

impl Profile {
    fn load() -> Self {
        let mut p = Self {
            identity: identity(),
            kept: crate::keep::read_json("profile.json").unwrap_or_default(),
            outs: 0,
        };
        if !auth::valid_name(&p.kept.name) {
            let [a, b] = auth::random();
            p.kept.name = format!("Player{}", 1000 + u16::from_le_bytes([a, b]) % 9000);
            p.save();
        }
        p
    }

    fn save(&self) {
        crate::keep::write_json("profile.json", &self.kept);
    }

    /// The name to go by: our account's, or without one our own.
    pub fn name(&self) -> &str {
        self.account().map_or(&self.kept.name, |a| &a.user.name)
    }

    /// The name to go by without an account.
    pub fn own_name(&self) -> &str {
        &self.kept.name
    }

    /// The hub to use, if there's one.
    pub fn hub(&self) -> Option<&str> {
        self.kept.hub.as_deref().or(hub::DEFAULT_URL)
    }

    pub fn account(&self) -> Option<&Account> {
        self.kept.account.as_ref()
    }

    /// Set the name and hub, as typed in; or why not.
    pub fn set(&mut self, name: &str, hub: &str) -> Result<(), String> {
        let name = name.trim();
        if !auth::valid_name(name) {
            return Err(auth::AuthError::BadName.to_string());
        }
        let hub = match hub.trim() {
            "" => None,
            url => Some(hub::clean_url(url)?),
        };
        let before = self.hub().map(str::to_string);
        self.kept.name = name.into();
        self.kept.hub = hub.filter(|m| Some(m.as_str()) != hub::DEFAULT_URL);
        if self.hub() != before.as_deref() {
            // An account is one hub's.
            self.kept.account = None;
        }
        self.save();
        Ok(())
    }

    /// Who we're to ask for our account, for [`set_account`](Self::set_account)
    /// with the answer.
    pub fn asking(&self) -> Option<Asking> {
        Some(Asking {
            hub: self.hub()?.to_string(),
            outs: self.outs,
        })
    }

    /// We're signed in to `account`, or no longer to any, says the answer to
    /// `asked`. Whether that still counts: it doesn't if we use another
    /// hub by now, or have signed out meanwhile.
    pub fn set_account(&mut self, asked: &Asking, account: Option<Account>) -> bool {
        if self.asking().as_ref() != Some(asked) {
            return false;
        }
        if self.kept.account != account {
            self.kept.account = account;
            self.save();
        }
        true
    }

    /// Be signed in no longer.
    pub fn sign_out(&mut self) {
        self.outs += 1;
        self.kept.account = None;
        self.save();
    }

    /// The hub's word for our account, unless it has run out.
    pub fn certificate(&self) -> Option<Vec<u8>> {
        let a = self.account().filter(|a| a.expires > hub::now())?;
        auth::unhex_all(&a.certificate)
    }

    /// Whether we have an account whose certificate has run out, or is about
    /// to: without a new one we can't join with it.
    #[cfg_attr(target_arch = "wasm32", expect(dead_code))]
    pub fn has_run_out(&self) -> bool {
        const SPARE: u64 = 10 * 60;
        self.account()
            .is_some_and(|a| a.expires < hub::now() + SPARE)
    }

    /// Whether to get a new certificate: well before this one runs out.
    pub fn is_stale(&self) -> bool {
        let soon = hub::now() + auth::CERTIFICATE_SECS / 2;
        self.account().is_some_and(|a| a.expires < soon)
    }
}

/// Our key: natively in `player-key` in the saves folder, which only its
/// owner can read; in the browser in local storage.
fn identity() -> Identity {
    #[cfg(all(not(target_arch = "wasm32"), not(test)))]
    {
        let path = crate::worlds::root().join("player-key");
        Identity::load_or_create(&path).unwrap_or_else(|err| {
            log::error!(
                "can't use the key in {}: {err}. Playing as someone new this time",
                path.display()
            );
            Identity::generate()
        })
    }
    #[cfg(any(target_arch = "wasm32", test))]
    {
        let kept = crate::keep::read("player-key").and_then(|s| auth::unhex(s.trim()));
        kept.map_or_else(
            || {
                let new = Identity::generate();
                crate::keep::write("player-key", &auth::hex(&new.secret()));
                new
            },
            |s| Identity::from_secret(&s),
        )
    }
}

/// Look at or change our profile.
#[cfg(not(test))]
pub fn with<R>(f: impl FnOnce(&mut Profile) -> R) -> R {
    static PROFILE: OnceLock<Mutex<Profile>> = OnceLock::new();
    let profile = PROFILE.get_or_init(|| Mutex::new(Profile::load()));
    f(&mut profile.lock().expect("not poisoned"))
}

/// The same, but each test has its own, so none renames another's player.
#[cfg(test)]
pub fn with<R>(f: impl FnOnce(&mut Profile) -> R) -> R {
    thread_local! {
        static PROFILE: std::cell::RefCell<Profile> = std::cell::RefCell::new(Profile::load());
    }
    PROFILE.with_borrow_mut(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hub_set_in_an_older_game_is_kept() {
        let old = r#"{"name":"Ann","master":"https://m.example","account":null}"#;
        let kept: Kept = serde_json::from_str(old).unwrap();
        assert_eq!(kept.hub.as_deref(), Some("https://m.example"));
        let text = serde_json::to_string(&kept).unwrap();
        let again: Kept = serde_json::from_str(&text).unwrap();
        assert_eq!(again.hub, kept.hub);
    }

    #[test]
    fn accounts_are_one_hubs() {
        let mut p = Profile {
            identity: Identity::generate(),
            kept: Kept::default(),
            outs: 0,
        };
        assert!(p.set("no spaces", "").is_err());
        assert!(p.set("Somebody", "http://m.example").is_err());
        p.set("Somebody", "https://m.example/").unwrap();
        let account = Account {
            user: hub::User {
                id: String::new(),
                name: "Member".into(),
            },
            certificate: "0a0b".into(),
            expires: hub::now() + 60,
        };
        let other = Asking {
            hub: "https://other.example".into(),
            outs: 0,
        };
        assert!(!p.set_account(&other, Some(account.clone())));
        assert!(p.account().is_none());
        assert_eq!(p.name(), "Somebody");
        let asked = p.asking().unwrap();
        assert!(p.set_account(&asked, Some(account)));
        assert_eq!((p.name(), p.own_name()), ("Member", "Somebody"));
        assert_eq!(p.certificate(), Some(vec![10, 11]));
        assert!(p.is_stale() && p.has_run_out());
        p.set("Someone", "https://m.example").unwrap();
        assert!(p.account().is_some());
        p.set("Someone", "https://n.example").unwrap();
        assert!(p.account().is_none());
    }

    #[test]
    fn an_answer_on_its_way_doesnt_sign_us_in_again() {
        let mut p = Profile {
            identity: Identity::generate(),
            kept: Kept::default(),
            outs: 0,
        };
        p.set("Somebody", "https://m.example").unwrap();
        let account = Account {
            user: hub::User {
                id: String::new(),
                name: "Member".into(),
            },
            certificate: String::new(),
            expires: hub::now() + 60,
        };
        let asked = p.asking().unwrap();
        p.sign_out();
        assert!(!p.set_account(&asked, Some(account.clone())));
        assert!(p.account().is_none());
        // Signing in again is another matter.
        let asked = p.asking().unwrap();
        assert!(p.set_account(&asked, Some(account)));
        assert!(p.account().is_some());
    }
}
