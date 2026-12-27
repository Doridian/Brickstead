//! A new version of the game: started when that's in nobody's way, or when
//! the player says so, and going on where they were. In the browser that's
//! loading the page again (`web/newer.rs`, which has the banner), natively
//! starting the file that took this one's place (`update/`).

use serde::{Deserialize, Serialize};

use super::App;
use super::rejoin::Joined;
use crate::ui::menu::Screen;
use crate::worlds::{self, WorldInfo};

/// Where the player was, for the game that comes next.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Way {
    Server(Joined),
    /// A world of their own: its folder, and what `world.txt` says.
    World(String, String),
}

impl Way {
    fn to_world(world: &WorldInfo) -> Self {
        let meta = worlds::meta(&world.name, world.seed, world.mode);
        Way::World(world.id.clone(), meta)
    }
}

/// Whether `why` we couldn't join is that one end is older
/// (`AuthError::Version`).
fn is_about_versions(why: &str) -> bool {
    why.contains("runs a different version")
}

impl App {
    /// Whether joining failed as one end is older, and that still shows.
    fn is_refused(&self) -> bool {
        matches!(self.menu.screen(), Some(Screen::Message(why, _)) if is_about_versions(why))
    }

    /// Whether a new version is what's being waited for: the server went,
    /// or doesn't take this one.
    fn needs_update(&self) -> bool {
        self.rejoin.is_some() || self.is_refused()
    }

    /// Whether loading the page again would interrupt nothing.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) fn is_free(&self) -> bool {
        self.needs_update()
            || (!self.session.is_playing() && self.menu.screen() == Some(&Screen::Main))
    }

    /// Where to go on in the new version.
    pub(super) fn way_back(&self) -> Option<Way> {
        if self.needs_update() || (self.session.is_playing() && !self.session.is_alone()) {
            return self.joined.clone().map(Way::Server);
        }
        let world = self.own.as_ref().filter(|_| self.session.is_alone())?;
        Some(Way::to_world(world))
    }

    /// Go on where the game before this one was.
    pub(super) fn go_back(&mut self, way: Way) {
        match way {
            // (It may well be starting anew itself.)
            Way::Server(server) => self.wait_for(server),
            Way::World(id, meta) => {
                if let Some(world) = worlds::parse(&id, Some(&meta)) {
                    self.play_own(world);
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod page {
    use std::time::Duration;

    use web_time::Instant;

    use super::*;
    use crate::session::Session;
    use crate::web::{newer, save};

    /// How often to ask while a new version is waited for.
    const ASK_EVERY: Duration = Duration::from_secs(5);
    /// How long the last words to a server have to get out.
    const LAST_WORDS: Duration = Duration::from_millis(300);

    #[derive(Default)]
    pub struct Updating {
        asked: Option<Instant>,
        /// Since when we're on our way out.
        leaving: Option<Instant>,
    }

    impl Way {
        /// What the page before this one left, once.
        pub fn take() -> Option<Self> {
            serde_json::from_str(&newer::take_way()?).ok()
        }
    }

    impl App {
        /// See to new versions. True once the page is on its way out: then
        /// nothing else is to happen.
        pub fn see_to_update(&mut self, now: Instant) -> bool {
            if let Some(since) = self.updating.leaving {
                if now - since >= LAST_WORDS && save::is_all_saved() {
                    newer::reload();
                }
                return true;
            }
            let due = |t: Instant| now - t >= ASK_EVERY;
            if self.needs_update() && self.updating.asked.is_none_or(due) {
                self.updating.asked = Some(now);
                newer::look();
            }
            if !newer::is_there() {
                return false;
            }
            // By itself only once for each version: should the old page come
            // again all the same, that would go on for ever.
            if !newer::is_wanted() && (newer::was_tried() || !self.is_free()) {
                newer::show();
                return false;
            }
            let way = self.way_back();
            newer::leave(way.and_then(|w| serde_json::to_string(&w).ok()));
            log::info!("loading the new version");
            if self.session.is_playing() {
                self.leave_world();
            }
            // (Also one that's only being tried.)
            self.session = Session::idle();
            self.rejoin = None;
            self.updating.leaving = Some(now);
            true
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod program {
    use std::time::Duration;

    use web_time::Instant;

    use super::*;
    use crate::update::{self, Updates};

    /// How often to ask while a new version is waited for.
    const ASK_EVERY: Duration = Duration::from_secs(15);
    /// Has where to go on, for the new version.
    const WAY: &str = "BRICKSTEAD_WAY_BACK";

    #[derive(Default)]
    pub struct Updating {
        updates: Updates,
        asked: Option<Instant>,
        /// What's to be started when this game is done.
        pub(in crate::app) next: Option<update::Next>,
    }

    impl Updating {
        pub fn start(&mut self) {
            self.updates = Updates::start();
        }

        pub fn allow(&self, yes: bool) {
            self.updates.allow(yes);
        }
    }

    impl Way {
        /// What the game before this one left.
        pub fn take() -> Option<Self> {
            serde_json::from_str(&std::env::var(WAY).ok()?).ok()
        }
    }

    impl App {
        /// See to new versions. True to quit, for one to start.
        pub fn see_to_update(&mut self, now: Instant) -> bool {
            if self.needs_update() {
                let due = |t: Instant| now - t >= ASK_EVERY;
                if self.updating.asked.is_none_or(due) {
                    self.updating.asked = Some(now);
                    self.updating.updates.look_now();
                }
            }
            self.menu.newer = self.updating.updates.found();
            if !self.menu.newer.as_ref().is_some_and(|n| n.ready) {
                return false;
            }
            // Only where this version won't do: a server that's just starting
            // anew may not be of the new one, and there's no way back.
            let why = self.rejoin_trouble();
            (self.is_refused() || why.is_some_and(|w| is_about_versions(&w))) && self.update()
        }

        /// Start the new version, or show where it is. True to quit.
        pub fn update(&mut self) -> bool {
            let Some(newer) = self.menu.newer.clone() else {
                return false;
            };
            if !newer.ready {
                if let Some(site) = brickstead_common::hub::DEFAULT_URL {
                    crate::net::online::open_url(&format!("{site}/#download"));
                }
                return false;
            }
            let way = self.way_back();
            let way = way.and_then(|w| serde_json::to_string(&w).ok());
            // All's saved before the new one looks.
            if self.session.is_playing() {
                self.leave_world();
            }
            self.rejoin = None;
            match update::next(&newer.version, (WAY, way)) {
                Ok(next) => {
                    self.updating.next = Some(next);
                    return true;
                }
                Err(why) => {
                    log::error!("can't start the new version: {why}");
                    self.menu.show(Screen::Message(
                        "The update is there: quit, and start the game again.".into(),
                        Box::new(Screen::Main),
                    ));
                }
            }
            false
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub(super) use page::Updating;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use program::Updating;

#[cfg(test)]
mod tests {
    use brickstead_common::auth::AuthError;
    use brickstead_common::rules::Mode;

    use super::*;

    #[test]
    fn a_server_of_another_version_is_told_from_one_that_says_no() {
        assert!(is_about_versions(&AuthError::Version(1).to_string()));
        assert!(!is_about_versions(&AuthError::NeedsAccount.to_string()));
        assert!(!is_about_versions("Banned"));
    }

    #[test]
    fn where_one_was_survives_the_page() {
        let world = WorldInfo {
            id: "castle-2".into(),
            name: "Castle = home".into(),
            seed: u64::MAX,
            played: None,
            mode: Some(Mode::Survival),
        };
        let server = Joined {
            address: "example.org:4433".into(),
            key: Some([7; 32]),
            cert: None,
        };
        for way in [Way::to_world(&world), Way::Server(server)] {
            let text = serde_json::to_string(&way).unwrap();
            assert_eq!(serde_json::from_str::<Way>(&text).unwrap(), way);
        }
        let Way::World(id, meta) = Way::to_world(&world) else {
            panic!("a world");
        };
        assert_eq!(worlds::parse(&id, Some(&meta)), Some(world));
    }
}
