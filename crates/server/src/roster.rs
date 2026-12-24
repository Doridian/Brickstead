//! The list of who's here that players can hold up (`Present`), with how long
//! what they say takes to get here and back. Their connection knows that of
//! itself (QUIC measures it, for games and browsers alike), so nothing's
//! asked of them for it, and the worst one can do is to seem further off.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use superbrick_common::protocol::{Present, ServerMsg};

use crate::{Server, TICK_HZ};

/// It's looked over this often (ticks), and sooner when somebody comes or
/// goes.
const EVERY: u64 = 2 * TICK_HZ as u64;
const SOON: u64 = 6;
/// Longest ping told, in milliseconds.
const LONGEST: u32 = 9999;

/// Somebody's connection, as whoever sees to it last measured it.
#[derive(Debug, Default)]
pub struct Line(AtomicU32);

impl Line {
    pub fn set(&self, there_and_back: Duration) {
        let ms = there_and_back.as_millis().min(LONGEST.into()) as u32;
        self.0.store(ms, Ordering::Relaxed);
    }

    fn ping(&self) -> u16 {
        self.0.load(Ordering::Relaxed) as u16
    }
}

/// The list as last told.
#[derive(Default)]
pub(crate) struct Roster {
    all: Vec<Present>,
    /// `Server::comings` then.
    comings: u64,
}

/// `now`, or what was told before if it's as good as that: it's never quite
/// the same twice.
fn steady(before: Option<u16>, now: u16) -> u16 {
    match before {
        Some(b) if b.abs_diff(now) <= (b / 8).max(4) => b,
        _ => now,
    }
}

impl Server {
    /// Everyone who's here, by id: whoever comes gets the next.
    fn present(&self) -> Vec<Present> {
        let there = (0..self.clients.len()).filter(|&i| {
            let c = &self.clients[i];
            c.player.is_some() && !c.gone
        });
        there
            .map(|i| {
                let c = &self.clients[i];
                let last = &self.roster.all;
                let before = last.binary_search_by_key(&c.id, |p| p.id);
                let before = before.ok().and_then(|k| last[k].ping);
                Present {
                    id: c.id,
                    ping: c.line.as_ref().map(|l| steady(before, l.ping())),
                    host: c.proven.is_none(),
                    op: self.may_run(i),
                    spectates: self.spectates(i),
                }
            })
            .collect()
    }

    /// Tell everyone who's here, if that's changed. (That somebody looks on
    /// is for ops and others who do.)
    pub(crate) fn tell_roster(&mut self) {
        let came = self.roster.comings != self.comings && self.ticks.is_multiple_of(SOON);
        if !came && !self.ticks.is_multiple_of(EVERY) {
            return;
        }
        self.roster.comings = self.comings;
        let all = self.present();
        if all == self.roster.all {
            return;
        }
        let mut plain = all.clone();
        for p in &mut plain {
            p.spectates = false;
        }
        // (Those there are in the same order as in the list.)
        let mut list = all.iter();
        for c in &mut self.clients {
            if c.player.is_none() || c.gone {
                continue;
            }
            let sees_all = list.next().is_some_and(|p| p.op || p.spectates);
            let all = if sees_all { &all } else { &plain };
            c.send(ServerMsg::Here {
                you: c.id,
                all: all.clone(),
            });
        }
        self.roster.all = all;
    }
}
