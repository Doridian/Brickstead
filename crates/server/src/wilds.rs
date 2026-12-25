//! Harder further out (docs/progression.md §1): how dangerous it is where
//! each player is, and what's worth going there for. Which foes there are
//! is in `fauna/foes/coming.rs`.

use std::time::Duration;

use glam::DVec3;
use superbrick_common::goals::Feat;
use superbrick_common::layer::Layer;
use superbrick_common::protocol::ServerMsg;
use superbrick_common::section::BrickFlags;
use superbrick_common::survival::bag::Bag;
use superbrick_common::world::Brick;
use superbrick_worldgen::danger::{self, MOST};
use superbrick_worldgen::noise::hash2;
// (The standard one there's none of in a browser, where this runs too.)
use web_time::Instant;

use crate::fauna::layer_of;
use crate::{Server, TICK_HZ};

/// Each player's is looked at every so many ticks.
const EVERY: u64 = TICK_HZ as u64;
/// Once it's taken so long the others wait for the next time: where a town
/// has to be planned for it one look can cost 10 ms, and many may come to
/// new places at once.
const ENOUGH: Duration = Duration::from_millis(1);
/// How many more there are of a coin and a gold bar where it's so
/// dangerous, and in how many of a hundred bars there's a heartstone.
const COINS: [u32; MOST as usize + 1] = [0, 1, 1, 2, 3, 5];
const BARS: [u32; MOST as usize + 1] = [0, 0, 1, 1, 2, 3];
const HEARTS: [u64; MOST as usize + 1] = [0, 0, 0, 25, 40, 60];

impl Server {
    /// How dangerous it is where client `i` is, from 0 to [`MOST`], as of
    /// about a second ago. It's 0 wherever the rules (`Rules::wilds`)
    /// don't have it so.
    pub fn danger_of(&self, i: usize) -> u8 {
        self.clients[i].at_work.danger
    }

    /// Look at that again for those whose turn it is.
    pub(crate) fn mind_danger(&mut self) {
        let now = self.ticks;
        let seen = |c: &crate::players::Client| c.at_work.danger_seen;
        let mut due: Vec<usize> = (0..self.clients.len())
            .filter(|&i| seen(&self.clients[i]).is_none_or(|t| now >= t + EVERY))
            .collect();
        // (Who's waited longest first.)
        due.sort_by_key(|&i| seen(&self.clients[i]));
        let start = Instant::now();
        for i in due {
            if start.elapsed() > ENOUGH {
                break;
            }
            self.clients[i].at_work.danger_seen = Some(now);
            let c = &self.clients[i];
            let there = c.pos.filter(|_| self.rules_for(i).wilds());
            let danger = there.map_or(0, |p| danger::danger(self.seed, p));
            if danger != c.at_work.danger {
                self.clients[i].at_work.danger = danger;
                self.did(i, Feat::Danger(danger));
            }
        }
    }

    /// Whether no foe goes after client `i` at `feet`: in a heavenly city,
    /// and on calm land where the rest isn't.
    pub(crate) fn is_haven(&self, i: usize, feet: DVec3) -> bool {
        let calm =
            self.rules_for(i).wilds() && self.danger_of(i) == 0 && layer_of(feet) == Layer::Ground;
        calm || self.fauna.is_haven(feet)
    }

    /// Client `i` has taken `b`: where it's dangerous there's more to a
    /// treasure the land had than one sees. (What's been built has none, so
    /// that nobody gets it twice.)
    pub(crate) fn finds_more(&mut self, i: usize, b: &Brick) {
        if !b.flags.contains(BrickFlags::NATURAL) || !self.rules_for(i).wilds() {
            return;
        }
        let bar = match self.reg.get(b.kind.shape).map(|s| s.name.as_str()) {
            Some("gold_bar") => true,
            Some("coin") => false,
            _ => return,
        };
        let at = b.pos;
        let how = danger::country(self.seed, at.as_dvec3()).min(MOST) as usize;
        let mut got = Bag::default();
        let more = if bar { BARS[how] } else { COINS[how] };
        let name = if bar { "gold_bar" } else { "coin" };
        if more > 0 {
            got.parts.insert(name.into(), more);
        }
        if bar && hash2(self.seed ^ at.y as u64, at.x, at.z) % 100 < HEARTS[how] {
            got.parts.insert("heartstone".into(), 1);
        }
        if got.parts.is_empty() {
            return;
        }
        let said = listed(&got);
        self.put_in_bag(i, &mut got);
        self.clients[i].send(ServerMsg::Chat(format!("there's more under it: {said}")));
    }
}

/// What parts are in `bag`, for the chat.
fn listed(bag: &Bag) -> String {
    let one = |(p, n): (&String, &u32)| format!("{n} {}", p.replace('_', " "));
    let all: Vec<String> = bag.parts.iter().map(one).collect();
    all.join(", ")
}
