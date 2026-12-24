//! Edits that wait for the land they're in. An edit needs all the sections
//! round it, and one that's dug out of a shaft faster than they're made
//! ahead would have the tick make them: 5 to 10 ms each, and up to eight.
//! It waits instead, and what the player does after it waits behind it.

use std::collections::VecDeque;

use superbrick_common::protocol::EditOp;

use crate::Server;

/// How long an edit waits at most (ticks); then the tick makes the land.
const PATIENCE: u64 = 45;
/// How many of a player's wait at most; one more and the first is made.
const MOST: usize = 64;

/// A player's edits that wait: since which tick, their numbers and what they
/// are, the first asked for first.
#[derive(Default)]
pub(crate) struct Waiting(VecDeque<(u64, u32, EditOp)>);

impl Waiting {
    /// The numbers of all that wait, which don't any more.
    pub(crate) fn drain(&mut self) -> Vec<u32> {
        self.0.drain(..).map(|w| w.1).collect()
    }
}

impl Server {
    /// Client `i` asks for an edit: it's made once its land is loaded.
    pub(crate) fn asks(&mut self, i: usize, seq: u32, op: EditOp) {
        if self.clients[i].waiting.0.is_empty() && self.is_land_there(i, op) {
            self.asks_now(i, seq, op);
            return;
        }
        let waiting = &mut self.clients[i].waiting.0;
        if waiting.len() >= MOST
            && let Some((_, seq, op)) = waiting.pop_front()
        {
            self.asks_now(i, seq, op);
        }
        let waiting = &mut self.clients[i].waiting.0;
        waiting.push_back((self.ticks, seq, op));
    }

    /// Make the edits whose land has come.
    pub(crate) fn make_waiting(&mut self) {
        for i in 0..self.clients.len() {
            while let Some(&(since, seq, op)) = self.clients[i].waiting.0.front() {
                if self.ticks < since + PATIENCE && !self.is_land_there(i, op) {
                    break;
                }
                self.clients[i].waiting.0.pop_front();
                self.asks_now(i, seq, op);
            }
        }
    }

    /// Whether all that `op` of client `i` looks at is loaded; if it isn't
    /// it's being made. (Not for what they can't reach: it's refused.)
    fn is_land_there(&mut self, i: usize, op: EditOp) -> bool {
        let (EditOp::Place(w) | EditOp::Remove(w)) = op else {
            return true;
        };
        if self.ahead.is_none() || !self.may_use(i, w.position()) {
            return true;
        }
        let Some(brick) = w.brick(&self.reg) else {
            return true;
        };
        self.make_ahead(self.reach(&brick))
    }
}
