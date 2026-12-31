//! A dedicated server's dealings with the hub (§7.5), on a
//! thread of their own: fetching the key it signs accounts with, and for a
//! public server, telling it we're here.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use brickstead_common::auth::{self, Accept, Key, PROTOCOL, Player};
use brickstead_common::hub::{
    self, HEARTBEAT_SECS, Heartbeat, HeartbeatReply, Listing, Signed, paths,
};

use crate::Lookup;
use crate::config::Config;
use crate::http;
use crate::net::Door;

/// The last known key of a hub is kept in the world folder, so
/// that players can join while it's away.
const KEY_FILE: &str = "hub-key";

pub fn kept_key(dir: &Path, hub: &str) -> Option<Key> {
    let text = std::fs::read_to_string(dir.join(KEY_FILE)).ok()?;
    let (url, key) = text.trim().split_once(' ')?;
    (url == hub).then(|| auth::unhex(key))?
}

/// How long until trying again when something isn't settled yet.
const SOON: Duration = Duration::from_secs(10);
/// How often a server that isn't public fetches the key.
const SELDOM: Duration = Duration::from_secs(60 * 60);

struct Work {
    config: Config,
    hub: String,
    door: Arc<Door>,
    dir: PathBuf,
    /// What was last said about the listing, not to repeat it.
    said: Mutex<Option<String>>,
}

/// Keeps in touch with the hub until dropped.
pub struct Listed {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listed {
    /// Start, for the server at `door` with its world in `dir`; none if it
    /// has nothing to do with a hub.
    pub fn start(config: &Config, door: Arc<Door>, dir: &Path) -> Option<Self> {
        let hub = config.hub.clone()?;
        if !config.public && config.accounts_at().is_none() {
            return None;
        }
        let work = Work {
            config: config.clone(),
            hub,
            door,
            dir: dir.to_path_buf(),
            said: Mutex::new(None),
        };
        if config.accounts_at().is_some() {
            watch_revoked(&work.hub, &work.door);
        }
        let (stop, stopped) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hub".into())
            .spawn(move || {
                loop {
                    let wait = work.round();
                    match stopped.recv_timeout(wait) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
                if work.config.public {
                    let _ = work.heartbeat(true);
                }
            })
            .expect("failed to spawn the hub's thread");
        Some(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

/// How long until the hub is asked again when it couldn't say who was signed
/// out, at first and at most: it may be from before it could.
const AGAIN: Duration = Duration::from_secs(5);
const AGAIN_MOST: Duration = Duration::from_secs(60);

/// Keep hearing from `hub` who was signed out, for as long as there's a `door`,
/// on a thread of its own, as it waits for the hub most of the time.
fn watch_revoked(hub: &str, door: &Arc<Door>) {
    let (hub, door) = (hub.to_string(), Arc::downgrade(door));
    let watch = move || {
        let mut again = AGAIN;
        while let Some(after) = door
            .upgrade()
            .map(|d| d.revoked.read().expect("not poisoned").upto())
        {
            let asked = Instant::now();
            let wait = match http::revoked(&hub, after) {
                Ok(said) => {
                    again = AGAIN;
                    let news = said.upto != after;
                    if let Some(door) = door.upgrade() {
                        let mut revoked = door.revoked.write().expect("not poisoned");
                        revoked.hear(said, hub::now());
                    }
                    // (Not over and over, should it not have waited.)
                    if news {
                        Duration::ZERO
                    } else {
                        Duration::from_secs(1).saturating_sub(asked.elapsed())
                    }
                }
                Err(err) => {
                    log::debug!("can't hear who was signed out: {err}");
                    let wait = again;
                    again = (again * 2).min(AGAIN_MOST);
                    wait
                }
            };
            std::thread::sleep(wait);
        }
    };
    std::thread::Builder::new()
        .name("revoked".into())
        .spawn(watch)
        .expect("failed to spawn the thread that hears who was signed out");
}

impl Drop for Listed {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Work {
    /// Say or ask what's due; how long until the next time.
    fn round(&self) -> Duration {
        if !self.config.public {
            return match http::info(&self.hub) {
                Ok(info) => {
                    self.learn(info.key);
                    SELDOM
                }
                Err(err) => {
                    self.say(format!("can't get the key accounts are signed with: {err}"));
                    SOON
                }
            };
        }
        match self.heartbeat(false) {
            Ok(reply) => {
                self.learn(reply.key);
                match reply.listing {
                    Listing::Checking => return SOON,
                    Listing::Listed { address } => {
                        self.say(format!("listed by {} as {address}", self.hub));
                    }
                    Listing::Unreachable { address, why } => self.say(format!(
                        "not listed: {address} can't be reached from outside ({why}). Is the \
                         port (UDP) forwarded?"
                    )),
                    Listing::Gone => {}
                }
                Duration::from_secs(HEARTBEAT_SECS)
            }
            Err(err) => {
                self.say(format!("not listed: {err}"));
                SOON
            }
        }
    }

    fn say(&self, what: String) {
        let mut said = self.said.lock().expect("not poisoned");
        if said.as_ref() != Some(&what) {
            log::info!("{what}");
            *said = Some(what);
        }
    }

    fn learn(&self, key: Key) {
        if self.config.accounts_at().is_none() {
            return;
        }
        let new = Some(Accept::Accounts(key));
        let mut accept = self.door.accept.write().expect("not poisoned");
        if *accept != new {
            *accept = new;
            let kept = format!("{} {}\n", self.hub, auth::hex(&key));
            if let Err(err) = std::fs::write(self.dir.join(KEY_FILE), kept) {
                log::warn!("couldn't keep the hub's key: {err}");
            }
        }
    }

    fn heartbeat(&self, leaving: bool) -> Result<HeartbeatReply, String> {
        let status = self.door.status.read().expect("not poisoned").clone();
        let beat = Heartbeat {
            address: self.config.address.clone(),
            port: self.config.port,
            name: status.name,
            description: status.description,
            players: status.players,
            max_players: status.max_players,
            accounts: status.accounts.is_some(),
            rules: status.rules,
            password: status.password,
            cert: self.door.cert(),
            protocol: PROTOCOL,
            leaving,
        };
        let signed = Signed::new(&self.door.identity, &self.hub, paths::SERVERS, &beat);
        http::post(&self.hub, paths::SERVERS, &signed)
    }
}

/// Finds accounts by name at `hub`.
pub fn lookup(hub: String) -> Lookup {
    Box::new(move |name| {
        let (tx, rx) = mpsc::channel();
        let (hub, name) = (hub.clone(), name.to_string());
        std::thread::spawn(move || {
            let found = http::user(&hub, &name).and_then(|user| {
                let Some(user) = user else { return Ok(None) };
                let id = auth::parse_uuid(&user.id).ok_or("the hub makes no sense")?;
                Ok(Some(Player {
                    id,
                    name: user.name,
                }))
            });
            let _ = tx.send(found);
        });
        rx
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_kept_is_one_hubs() {
        let dir = std::env::temp_dir().join(format!("kept-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = "https://m.example";
        assert_eq!(kept_key(&dir, hub), None);
        std::fs::write(
            dir.join(KEY_FILE),
            format!("{hub} {}\n", auth::hex(&[2; 32])),
        )
        .unwrap();
        assert_eq!(kept_key(&dir, hub), Some([2; 32]));
        assert_eq!(kept_key(&dir, "https://other.example"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
