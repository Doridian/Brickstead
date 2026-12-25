//! A new version of the game on the website: the page is loaded again when
//! that's in nobody's way, or when the player says so (`web/newer.rs` has the
//! banner), and goes on where it was. (Only the browser's; natively it's here
//! for the tests.)

use serde::{Deserialize, Serialize};

use super::App;
use super::rejoin::Joined;
use crate::ui::menu::Screen;
use crate::worlds::{self, WorldInfo};

/// Where the player was, for the page that comes next.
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
    pub(super) fn is_free(&self) -> bool {
        self.needs_update()
            || (!self.session.is_playing() && self.menu.screen() == Some(&Screen::Main))
    }

    /// Where to go on after loading the page again.
    pub(super) fn way_back(&self) -> Option<Way> {
        if self.needs_update() || (self.session.is_playing() && !self.session.is_alone()) {
            return self.joined.clone().map(Way::Server);
        }
        let world = self.own.as_ref().filter(|_| self.session.is_alone())?;
        Some(Way::to_world(world))
    }

    /// Go on where the page before this one was.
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

#[cfg(target_arch = "wasm32")]
pub(super) use page::Updating;

#[cfg(test)]
mod tests {
    use superbrick_common::auth::AuthError;
    use superbrick_common::rules::Mode;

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
