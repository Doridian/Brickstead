//! Joining again by itself: a server that hangs up without a word is most
//! likely starting anew, and up again within a minute.

use std::time::Duration;

use brickstead_common::auth::{CertHash, Key};
use serde::{Deserialize, Serialize};
use web_time::Instant;

use super::App;
use crate::net::online::wants_password;
use crate::session::Session;
use crate::ui::menu::{Action, Screen};

/// How long it's tried for: starting takes a server seconds, but an update
/// of it can take a minute or two.
const LONGEST: Duration = Duration::from_secs(180);
/// From one try to the next.
const EVERY: Duration = Duration::from_secs(5);

/// A server joined, as it was found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Joined {
    pub(super) address: String,
    pub(super) key: Option<Key>,
    pub(super) cert: Option<CertHash>,
}

/// Under way, joining again.
pub(super) struct Rejoin {
    server: Joined,
    until: Instant,
    next: Instant,
}

/// What a server or an error said, as a sentence of its own.
fn sentence(mut why: String) -> String {
    if let Some(first) = why.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    why
}

impl App {
    /// Join `server`, with `password` if one was typed in: at once in the
    /// browser, where it says later if it couldn't. The menu stays as it is.
    pub(super) fn join(&mut self, server: &Joined, password: Option<String>) -> anyhow::Result<()> {
        let url = crate::worlds::server_url(&server.address);
        let session = Session::connect(&url, server.key, server.cert, password);
        #[cfg(not(target_arch = "wasm32"))]
        let session = session?;
        self.enter(session, None);
        self.joined = Some(server.clone());
        Ok(())
    }

    /// Ask for the password of `server`, if `why` we couldn't join is that.
    fn ask_password(&mut self, server: &Joined, why: &str) -> bool {
        let Some(wrong) = wants_password(why) else {
            return false;
        };
        self.rejoin = None;
        self.menu.show(Screen::Password {
            server: (server.address.clone(), server.key, server.cert),
            password: String::new(),
            wrong,
        });
        true
    }

    /// The connection's gone: back to it if the server just went, or to the
    /// menu, which says why.
    pub(super) fn lost_world(&mut self) {
        let why = self.session.take_ended().map(sentence);
        let was_in = self.session.seed().is_some();
        self.leave_world();
        let now = Instant::now();
        if was_in
            && why.is_none()
            && let Some(server) = self.joined.clone()
        {
            self.menu.forget_health();
            self.rejoin = Some(Rejoin {
                server,
                until: now + LONGEST,
                next: now + EVERY,
            });
            self.menu.show(Screen::Rejoin(String::new()));
            return;
        }
        let why = why.unwrap_or_else(|| "Lost the connection to the server.".into());
        if !was_in
            && let Some(server) = self.joined.clone()
            && self.ask_password(&server, &why)
        {
            return;
        }
        if !was_in && let Some(r) = self.rejoin.as_mut().filter(|r| now < r.until) {
            r.next = now + EVERY;
            self.menu.show(Screen::Rejoin(why));
            return;
        }
        self.rejoin = None;
        self.menu.show(Screen::Message(why, Box::new(Screen::Main)));
    }

    /// Join `server`, trying till it's there, as after a loss.
    pub(super) fn wait_for(&mut self, server: Joined) {
        let now = Instant::now();
        self.joined = Some(server.clone());
        self.rejoin = Some(Rejoin {
            server,
            until: now + LONGEST,
            next: now,
        });
        self.menu.show(Screen::Rejoin(String::new()));
    }

    /// See to joining again, if that's under way.
    pub(super) fn go_on_rejoining(&mut self, now: Instant) {
        let Some(r) = &mut self.rejoin else {
            return;
        };
        if self.session.is_playing() {
            if self.session.seed().is_some() {
                self.rejoin = None;
                self.menu.close();
                self.set_grab(true);
            }
            return;
        }
        if now < r.next {
            return;
        }
        if now >= r.until {
            self.rejoin = None;
            self.menu.show(Screen::Message(
                "The server isn't back yet. Try joining it again later.".into(),
                Box::new(Screen::Main),
            ));
            return;
        }
        // Joining is waited for natively, so only once it answers.
        #[cfg(not(target_arch = "wasm32"))]
        if !self.menu.answers(&r.server.address, r.server.key) {
            r.next = now + Duration::from_millis(500);
            return;
        }
        r.next = now + EVERY;
        let server = r.server.clone();
        if let Err(err) = self.join(&server, None) {
            log::warn!("couldn't join again yet: {err:#}");
            if self.ask_password(&server, &err.to_string()) {
                return;
            }
            self.menu.show(Screen::Rejoin(sentence(format!("{err:#}"))));
        }
    }

    /// What's wrong with the server that's being rejoined, if it says.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn rejoin_trouble(&mut self) -> Option<String> {
        let server = &self.rejoin.as_ref()?.server;
        self.menu.trouble(&server.address, server.key)
    }

    /// What a player picked in the menu to join.
    pub(super) fn join_picked(&mut self, server: &Joined, password: Option<String>) {
        self.rejoin = None;
        match self.join(server, password) {
            Ok(()) => self.go_in(),
            Err(err) if self.ask_password(server, &err.to_string()) => {}
            Err(err) => self.menu.show(Screen::Message(
                format!("Couldn't join {}: {err:#}", server.address),
                Box::new(Screen::Servers { public: false }),
            )),
        }
    }

    /// Whether `action` is about another world than the one being rejoined.
    pub(super) fn stop_rejoining(&mut self, action: &Action) {
        if matches!(action, Action::Play(_) | Action::Leave) {
            self.rejoin = None;
            self.joined = None;
        }
    }
}
