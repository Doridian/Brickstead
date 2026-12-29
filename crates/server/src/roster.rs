//! The list of who's here that players can hold up (`Present`), with how long
//! what they say takes to get here and back. Their connection knows that of
//! itself (QUIC measures it, for games and browsers alike), so nothing's
//! asked of them for it, and the worst one can do is to seem further off.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use brickstead_common::protocol::{Present, ServerMsg};

use crate::{Server, TICK_HZ};

/// It's looked over this often (ticks), and sooner when somebody comes or
/// goes.
const EVERY: u64 = 2 * TICK_HZ as u64;
const SOON: u64 = 6;
/// Longest ping told, in milliseconds.
const LONGEST: u32 = 9999;

/// What those are told whose account's certificate counts no longer.
pub const SIGNED_OUT: &str =
    "this device was signed out of your account: sign in again from the Account menu";

/// Somebody's connection, as whoever sees to it last found it.
#[derive(Debug, Default)]
pub struct Line {
    ping: AtomicU32,
    /// They've been signed out of the account they came in with.
    out: AtomicBool,
}

impl Line {
    pub fn set(&self, there_and_back: Duration) {
        let ms = there_and_back.as_millis().min(LONGEST.into()) as u32;
        self.ping.store(ms, Ordering::Relaxed);
    }

    fn ping(&self) -> u16 {
        self.ping.load(Ordering::Relaxed) as u16
    }

    pub fn sign_out(&self) {
        self.out.store(true, Ordering::Relaxed);
    }

    fn is_out(&self) -> bool {
        self.out.load(Ordering::Relaxed)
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
    /// Send off those who were signed out of their accounts.
    pub(crate) fn see_out(&mut self) {
        for c in self.clients.iter_mut().filter(|c| !c.gone) {
            if c.line.as_ref().is_some_and(|l| l.is_out()) {
                log::info!("{} was signed out of their account", c.name);
                c.kick(SIGNED_OUT);
            }
        }
    }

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
