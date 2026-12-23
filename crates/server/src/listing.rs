//! A dedicated server's dealings with the master server (§7.5), on a
//! thread of their own: fetching the key it signs accounts with, and for a
//! public server, telling it we're here.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use superbrick_common::auth::{self, Accept, Key, PROTOCOL, Player};
use superbrick_common::master::{
    HEARTBEAT_SECS, Heartbeat, HeartbeatReply, Listing, Signed, paths,
};

use crate::Lookup;
use crate::config::Config;
use crate::http;
use crate::net::Door;

/// The last known key of a master server is kept in the world folder, so
/// that players can join while it's away.
const KEY_FILE: &str = "master-key";

pub fn kept_key(dir: &Path, master: &str) -> Option<Key> {
    let text = std::fs::read_to_string(dir.join(KEY_FILE)).ok()?;
    let (url, key) = text.trim().split_once(' ')?;
    (url == master).then(|| auth::unhex(key))?
}

/// How long until trying again when something isn't settled yet.
const SOON: Duration = Duration::from_secs(10);
/// How often a server that isn't public fetches the key.
const SELDOM: Duration = Duration::from_secs(60 * 60);

struct Work {
    config: Config,
    master: String,
    door: Arc<Door>,
    dir: PathBuf,
    /// What was last said about the listing, not to repeat it.
    said: Mutex<Option<String>>,
}

/// Keeps in touch with the master server until dropped.
pub struct Listed {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listed {
    /// Start, for the server at `door` with its world in `dir`; none if it
    /// has nothing to do with a master server.
    pub fn start(config: &Config, door: Arc<Door>, dir: &Path) -> Option<Self> {
        let master = config.master.clone()?;
        if !config.public && config.accounts_at().is_none() {
            return None;
        }
        let work = Work {
            config: config.clone(),
            master,
            door,
            dir: dir.to_path_buf(),
            said: Mutex::new(None),
        };
        let (stop, stopped) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("master".into())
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
            .expect("failed to spawn the master server's thread");
        Some(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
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
            return match http::info(&self.master) {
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
                        self.say(format!("listed by {} as {address}", self.master));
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
            let kept = format!("{} {}\n", self.master, auth::hex(&key));
            if let Err(err) = std::fs::write(self.dir.join(KEY_FILE), kept) {
                log::warn!("couldn't keep the master server's key: {err}");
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
            cert: self.door.cert(),
            protocol: PROTOCOL,
            leaving,
        };
        let signed = Signed::new(&self.door.identity, &self.master, paths::SERVERS, &beat);
        http::post(&self.master, paths::SERVERS, &signed)
    }
}

/// Finds accounts by name at `master`.
pub fn lookup(master: String) -> Lookup {
    Box::new(move |name| {
        let (tx, rx) = mpsc::channel();
        let (master, name) = (master.clone(), name.to_string());
        std::thread::spawn(move || {
            let found = http::user(&master, &name).and_then(|user| {
                let Some(user) = user else { return Ok(None) };
                let id = auth::parse_uuid(&user.id).ok_or("the master server makes no sense")?;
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
