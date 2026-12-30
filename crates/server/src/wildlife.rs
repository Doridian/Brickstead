//! The animals' tick (`fauna/`): what they're told of players, the land and
//! the weather, and what players are told of them.

use brickstead_common::layer::Slab;
use brickstead_common::protocol::{self, ServerMsg};
use brickstead_common::survival::health::Harm;
use brickstead_worldgen::realms;
use brickstead_worldgen::weather;
use glam::DVec3;

use crate::constructs::Construct;
use crate::{PLAYERS_INTERVAL, Server, TICK_HZ};
use crate::{fauna, ground};

impl Server {
    pub(crate) fn fauna_now(&self) -> fauna::Now {
        fauna::Now {
            tick: self.ticks,
            seed: self.seed,
            day: self.day(),
            year: self.year(),
        }
    }

    /// The animals' tick: look after their map, let them do what they do,
    /// and tell players about it.
    pub(crate) fn animals(&mut self) {
        let tell = self.ticks.is_multiple_of(PLAYERS_INTERVAL);
        if tell {
            self.mind_danger();
        }
        if !self.fauna.on {
            return;
        }
        if tell {
            let clients = &self.clients;
            (self.fauna).keep_clients(|id| clients.iter().any(|c| c.id == id && c.pos.is_some()));
            // (They're told of the animals there are, but none notices them,
            // or comes for them.)
            let ids = self.clients.iter().enumerate();
            let looking_on: Vec<u32> = (ids.filter(|(i, _)| self.spectates(*i)))
                .map(|(_, c)| c.id)
                .collect();
            (self.fauna.watchers).retain(|w| !looking_on.contains(&w.client));
            let dt = PLAYERS_INTERVAL as f64 / TICK_HZ as f64;
            for (i, c) in self.clients.iter().enumerate() {
                if let (Some(pos), Some(player)) = (c.pos, c.player)
                    && !looking_on.contains(&c.id)
                {
                    let feet = pos - DVec3::Y * c.posture.eye();
                    let mut w = fauna::Fauna::watcher(c.id, player, feet, c.yaw as f64);
                    let rides = |k: &Construct| k.ride.as_ref().is_some_and(|r| r.client == c.id);
                    // (In survival nobody flies, whatever they say.)
                    let walks = self.kept.get(&player).is_none_or(|k| k.walking);
                    w.afoot = (walks || self.survives(i)) && !self.constructs.iter().any(rides);
                    (w.posture, w.light) = (c.posture, c.light);
                    w.danger = c.at_work.danger;
                    w.prey = self.is_prey(i) && !self.is_haven(i, w.feet);
                    w.built_at = c.at_work.built_at;
                    self.fauna.see(w, dt, self.ticks);
                }
            }
            if self.ticks.is_multiple_of(5 * PLAYERS_INTERVAL) {
                let lit = self.grid.lit_lamps();
                let (breakers, seed) = (&self.breakers, self.seed);
                self.fauna.mind_lamps(|l| breakers.shines(seed, l, lit));
            }
            for slab in self.fauna.wants(self.ticks) {
                self.look_over(slab);
            }
        }
        // Whether it's raining on them, now and then.
        if self.ticks.is_multiple_of(60) {
            let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
            for c in &self.clients {
                if let Some(p) = c.pos {
                    let look = weather::at(self.seed, p.x, p.z, secs, forced);
                    let wet = look.rain > 0.3 && realms::weather(p.y) > 0.5;
                    self.fauna.set_rain(c.id, wet);
                }
            }
        }
        if tell {
            self.show_hulls();
        }
        self.fauna.days = self.days();
        let now = self.fauna_now();
        self.brief_foes();
        self.stage();
        self.fauna.tick(now);
        self.see_to_foes();
        for (client, push) in self.fauna.take_shoves() {
            if let Some(i) = self.clients.iter().position(|c| c.id == client) {
                self.clients[i].send(ServerMsg::Shove(push.as_vec3().to_array()));
                self.hurt(
                    i,
                    Harm::Animal,
                    (push.length() / 120.0).clamp(1.0, 6.0) as u8,
                );
            }
        }
        self.see_to_sea();
        // (Not all of them in the same tick.)
        for c in &mut self.clients {
            if (self.ticks + c.id as u64).is_multiple_of(PLAYERS_INTERVAL)
                && let (Some(pos), Some(player)) = (c.pos, c.player)
            {
                let bands = self.fauna.tell_bands(c.id, pos, self.ticks);
                let news = self.fauna.tell(c.id, player, pos, self.ticks);
                bands.into_iter().chain(news).for_each(|msg| c.send(msg));
            }
        }
    }

    /// Have the animals' map of `slab` made (again), with what's changed
    /// there since it was generated.
    pub(crate) fn look_over(&mut self, slab: Slab) {
        if !(self.ahead.as_ref()).is_some_and(|a| a.has_room_for_ground()) {
            return;
        }
        let parts = ground::FROM.map(|d| {
            let of = (slab.0, slab.1 + d);
            let mut given = Vec::new();
            if let Some((lo, hi)) = self.built(of) {
                for y in lo..=hi {
                    let pos = protocol::section_in(of.1.x, y, of.1.y);
                    if self.modified.contains(&pos)
                        && let Some(s) = self.world.section_arc(pos)
                    {
                        given.push((y, ground::Given::Whole(s.clone())));
                    } else if let Some(Ok(Some(blob))) = self.saves.as_mut().map(|s| s.load(pos)) {
                        given.push((y, ground::Given::Saved(blob)));
                    }
                }
            }
            (self.changes.get(&of).copied().unwrap_or(0), given)
        });
        let level = self.fauna.level(slab);
        let ahead = self.ahead.as_mut().expect("just looked");
        if ahead.ask_ground(slab, || ground::Changed { parts, level }) {
            self.fauna.asked(slab);
        }
    }
}
