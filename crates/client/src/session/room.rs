//! What hearing a server may cost: so long of a frame, and so much memory
//! for all it says. One that goes beyond that, by mistake or not, is left,
//! saying why: a game that stands still or runs out of memory is worse.

use std::collections::VecDeque;
use std::time::Duration;

use brickstead_common::protocol::{ServerMsg, Weigh};

use web_time::Instant;

use super::{Disconnected, Session};
use crate::terrain::Total;

/// How long a frame hears the server at least, and the share of the time
/// that's gone by since the last one it may take. (What's over is heard in the
/// next. A town's moving parts take 0.1 ms; hidden, a game hears but once a
/// second.)
const HEARS: Duration = Duration::from_millis(4);
const SHARE: u32 = 3;
/// The same till the world's there: nobody plays yet, and it's to be soon.
const HEARS_LOADING: Duration = Duration::from_millis(50);
/// It's never longer, however long ago that was.
const HEARS_MOST: Duration = Duration::from_millis(500);

/// All there is is counted again after this many bytes of messages, and this
/// long: what comes of a short one may be much.
const COUNTED: usize = 8 << 20;
const COUNTS: Duration = Duration::from_millis(250);
/// Most bytes of what's waiting to be taken, of each kind. (Nobody draws while
/// the window's hidden.)
const NEWS: usize = 4 << 20;
/// Most players there may be, and names kept: those of players who left are
/// let go of past that.
const PLAYERS: usize = 2000;
pub(super) const NAMES: usize = 1 << 14;
/// Most lines of chat kept till they're shown.
pub(super) const LINES: usize = 1 << 9;
/// Longest name, and line of chat (bytes; `CHAT_MAX` of the longest
/// characters).
pub(super) const NAME: usize = 256;
pub(super) const LINE: usize = 4 * brickstead_common::protocol::CHAT_MAX;

/// How long to hear the server, `since` the last time.
pub(super) fn hears(since: Duration, loaded: bool) -> Duration {
    let least = if loaded { HEARS } else { HEARS_LOADING };
    (since / SHARE).clamp(least, HEARS_MOST)
}

/// What's been told of something and not taken yet, oldest first, and how many
/// bytes each takes up.
pub(super) struct Pile<T> {
    all: VecDeque<(T, usize)>,
    room: usize,
}

impl<T> Default for Pile<T> {
    fn default() -> Self {
        Self {
            all: VecDeque::new(),
            room: 0,
        }
    }
}

impl<T> Pile<T> {
    /// Add `news`, which takes up `room` bytes, and let go of the oldest there
    /// are if that's too much: nobody's taking any. At most `most` are kept.
    pub fn add(&mut self, news: T, room: usize, most: usize) {
        self.all.push_back((news, room));
        self.room += room;
        while self.room > NEWS || self.all.len() > most {
            let Some((_, room)) = self.all.pop_front() else {
                break;
            };
            self.room -= room;
        }
    }

    pub fn take(&mut self) -> Vec<T> {
        self.room = 0;
        std::mem::take(&mut self.all)
            .into_iter()
            .map(|n| n.0)
            .collect()
    }
}

impl Session {
    /// Whether the server is this game's own, open to others or not: nobody's
    /// kept out of what they built themselves, however much it is.
    fn runs_here(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.server_thread.is_some() {
            return true;
        }
        self.is_own
    }

    /// Whether there's more of something than a server may have us keep, with
    /// `msg`: what.
    pub(super) fn too_much(&mut self, msg: &ServerMsg) -> Option<&'static str> {
        if self.runs_here() {
            return None;
        }
        let beyond = self.terrain.as_ref().and_then(|t| t.beyond(msg));
        if beyond.is_some() {
            return beyond;
        }
        self.uncounted += msg.room();
        if self.uncounted < COUNTED {
            return None;
        }
        self.beyond_total()
    }

    /// The same of all there is, if it's time to look again.
    pub(super) fn grown_too_much(&mut self) -> Option<&'static str> {
        if self.runs_here() || self.counted.is_some_and(|t| t.elapsed() < COUNTS) {
            return None;
        }
        self.beyond_total()
    }

    fn beyond_total(&mut self) -> Option<&'static str> {
        (self.uncounted, self.counted) = (0, Some(Instant::now()));
        let over = self.totals().into_iter().find(|t| t.is > t.most)?;
        log::error!("the server told of too much: {over:?}");
        Some(over.what)
    }

    /// Leave the server: there's more of `what` than there's room for.
    pub(super) fn leave_for(&mut self, what: &str) -> Disconnected {
        self.ended = Some(format!(
            "The server told of more than this game has room for: {what}."
        ));
        Disconnected
    }

    /// All that's kept of what the server says.
    pub(super) fn totals(&self) -> Vec<Total> {
        let mut all = self.terrain.as_ref().map_or(Vec::new(), |t| t.totals());
        all.push(Total {
            what: "players",
            is: self.players.len(),
            most: PLAYERS,
        });
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ones_own_world_may_be_as_big_as_it_likes() {
        let news = ServerMsg::Chat("Hello".into());
        let mut s = Session::blank(None);
        for id in 0..=PLAYERS as u32 {
            let state = brickstead_common::protocol::PlayerState {
                id,
                pos: glam::DVec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                seated: false,
                holding: Default::default(),
                light: Default::default(),
                posture: Default::default(),
                kit: Default::default(),
            };
            s.players.insert(id, (state, (state.pos, 0.0, 0.0)));
        }
        s.uncounted = COUNTED;
        assert_eq!(s.too_much(&news), Some("players"));
        s.is_own = true;
        s.uncounted = COUNTED;
        assert_eq!((s.too_much(&news), s.grown_too_much()), (None, None));
    }

    #[test]
    fn what_nobody_takes_has_an_end_in_bytes() {
        let mut pile = Pile::default();
        for k in 0..100 {
            pile.add(k, NEWS / 10, 1000);
            assert!(pile.room <= NEWS);
        }
        assert_eq!(pile.take(), (90..100).collect::<Vec<_>>());
        pile.add(1, NEWS + 1, 1000);
        assert!(pile.take().is_empty(), "too big by itself");
        (0..9).for_each(|k| pile.add(k, 1, 3));
        assert_eq!((pile.take(), pile.room), (vec![6, 7, 8], 0));
    }

    #[test]
    fn a_frame_hears_for_a_share_of_the_time_gone_by() {
        let ms = Duration::from_millis;
        assert_eq!(hears(ms(7), true), HEARS);
        assert_eq!(hears(ms(30), true), ms(10));
        assert_eq!(hears(ms(1000), true), ms(1000) / 3);
        assert_eq!(hears(Duration::from_secs(9999), true), HEARS_MOST);
        assert_eq!(hears(ms(7), false), HEARS_LOADING);
    }
}
