//! The time of day and the weather, and telling players of them.

use brickstead_common::protocol::{self, START_OF_DAY, ServerMsg};
use brickstead_common::season::{self, Year};
use brickstead_worldgen::weather;

use crate::{Server, TICK_HZ};

impl Server {
    /// The weather clock, in seconds: it starts somewhere of the seed's
    /// choosing and runs with the ticks.
    pub(crate) fn weather_secs(&self) -> f64 {
        weather::clock_start(self.seed) + self.ticks as f64 / TICK_HZ as f64
    }

    pub(crate) fn weather(&self) -> ServerMsg {
        ServerMsg::Weather {
            secs: self.weather_secs(),
            forced: self.forced.map(|f| f.0),
        }
    }

    /// Tell everyone the weather.
    pub(crate) fn send_weather(&mut self) {
        let msg = self.weather();
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
    }

    /// Set the time of day, from which it goes on (no one is told: for
    /// before anyone joins).
    pub fn set_day(&mut self, to: f64) {
        self.day_shift += to - self.day();
    }

    /// Time of day, as a fraction: a server starts in the morning.
    pub fn day(&self) -> f64 {
        self.days().rem_euclid(1.0)
    }

    /// What the time of year does, by the world's rules.
    pub(crate) fn year(&self) -> Year {
        season::year(self.days(), self.rules.seasons)
    }

    /// Tell everyone the time.
    pub(crate) fn send_day(&mut self) {
        let day = self.days();
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(ServerMsg::Day(day));
            }
        }
    }

    /// The same with the days gone by (the moon goes by them).
    pub fn days(&self) -> f64 {
        let elapsed = self.ticks as f64 / TICK_HZ as f64;
        START_OF_DAY + self.day_shift + elapsed / protocol::DAY_SECONDS
    }
}
