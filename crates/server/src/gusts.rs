//! The wind on constructs: a tornado drags those near it along, and what
//! flies feels the air rise and sink. The weather is `worldgen`'s, how a body
//! is pushed the physics' (`physics/gusts.rs`).

use brickstead_common::rules::Storms;
use brickstead_worldgen::weather::{self, lift, whirl};
use glam::DVec3;

use crate::{Server, TICK_HZ};

/// Less than this (units a second) moves nothing that stands on the ground.
const MOVES: f64 = 650.0;
/// And air that rises or sinks slower than this, nothing that flies.
const GENTLE: f64 = 120.0;

impl Server {
    /// Blow on the constructs there are for a tick, and on what's built if
    /// the rules have it.
    pub(crate) fn blow(&mut self) {
        if self.constructs.is_empty() && self.rules.storms != Storms::Damage {
            return;
        }
        let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
        // The tornadoes by anyone. (A construct nobody's near waits.)
        let mut twisters: Vec<whirl::Twister> = Vec::new();
        let still = self.rules.storms == Storms::Off;
        for p in (self.clients.iter()).filter_map(|c| c.pos.filter(|_| !still)) {
            for t in whirl::twisters(self.seed, p.x, p.z, secs, forced) {
                if t.down > 0.0 && !twisters.contains(&t) {
                    twisters.push(t);
                }
            }
        }
        self.tear(&twisters);
        let hour = self.day();
        for c in &self.constructs {
            // (What turns on a turntable is held by it.)
            if c.rotor.is_some() || self.physics.is_held(c.body) {
                continue;
            }
            let flies = self.physics.flies(c.body);
            if twisters.is_empty() && !flies {
                continue;
            }
            let (at, _) = self.physics.pose(c.body);
            let mut air: DVec3 = twisters.iter().map(|t| t.wind(at)).sum();
            if flies {
                let look = weather::at(self.seed, at.x, at.z, secs, forced);
                let now = lift::Now {
                    seed: self.seed,
                    secs,
                    forced,
                    hour,
                    look,
                };
                // (One that hovers holds its height and place in what's gentle.)
                let rises = now.at(at);
                air.y += rises - rises.clamp(-GENTLE, GENTLE);
                let gale = 0.25 * (1.0 - 300.0 / look.blows().max(300.0) as f64);
                let [x, z] = look.wind.map(|v| gale * v as f64);
                air += DVec3::new(x, 0.0, z);
            } else if air.length() < MOVES {
                continue;
            }
            self.physics.blow(c.body, air, 1.0 / TICK_HZ as f64);
        }
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::shape::ShapeRegistry;
    use brickstead_common::weather::{Forced, Weather};
    use glam::I64Vec3;

    use super::*;
    use crate::tests::{join, piece};

    /// A tornado going right over them drags off what stands loose, and
    /// leaves what's built as it is.
    #[test]
    fn a_tornado_moves_what_is_loose_and_nothing_that_is_built() {
        let reg = ShapeRegistry::builtin();
        let mut server = Server::new(1, None);
        let _a = join(&mut server, DVec3::ZERO);
        for _ in 0..60 {
            server.tick();
        }
        // Over the ground there, on a floor of our own.
        let up = server.clients[0].pos.map_or(0, |p| p.y as i64).max(0) / 4 * 4 + 1200;
        let id = Orientation::IDENTITY;
        let at = |x: i64, y: i64, z: i64| I64Vec3::new(x * 80, up + y, z * 80);
        let mut built = Vec::new();
        for z in -4..4 {
            for x in -4..4 {
                built.push(piece(&reg, "plate_8x8", c::RED, id, at(x, 0, z)));
            }
        }
        built.push(piece(&reg, "brick_2x4", c::WHITE, id, at(2, 4, 2)));
        for b in &built {
            server.world.place(&reg, *b).unwrap();
        }
        let stands = |s: &Server| {
            let mut n = 0;
            for b in &built {
                n += s.world.find(&reg, b.key()).is_some() as usize;
            }
            n
        };
        assert_eq!(stands(&server), built.len());
        let k = server.lift_out(
            vec![piece(&reg, "brick_2x4", c::BLUE, id, at(0, 8, 0))],
            None,
        );
        let body = server.constructs[k].body;
        for _ in 0..90 {
            server.tick();
        }
        let from = server.physics.pose(body).0;
        // (Where it goes by itself, to have it come by here.)
        let kind = Weather::Tornado;
        let mut forced = Forced::from(kind);
        forced.since = server.weather_secs() - 100.0;
        let there = whirl::twisters(1, 0.0, 0.0, server.weather_secs() + 3.0, Some(forced));
        (forced.x, forced.z) = (from.x + 500.0 - there[0].x, from.z - there[0].z);
        server.forced = Some((forced, u64::MAX));
        let mut highest = from.y;
        let mut far = 0.0f64;
        for _ in 0..TICK_HZ * 6 {
            server.tick();
            let at = server.physics.pose(body).0;
            highest = highest.max(at.y);
            far = far.max((at - from).with_y(0.0).length());
        }
        assert!(far > 40.0, "it only went {far}");
        assert!(highest < from.y + 150.0, "thrown up {}", highest - from.y);
        assert_eq!(stands(&server), built.len());
    }

    /// The clock as worlds saved it before there were tornadoes can still be
    /// read, with whatever weather was forced.
    #[test]
    fn clocks_saved_before_there_were_tornadoes_are_read() {
        // (The kinds there were, in their order.)
        #[derive(bitcode::Encode)]
        #[allow(dead_code)]
        enum Was {
            Clear,
            Cloudy,
            Rain,
            Storm,
            Snowstorm,
            Sandstorm,
            Firestorm,
        }
        #[derive(bitcode::Encode)]
        struct Clock {
            ticks: u64,
            day_shift: f64,
            forced: Option<(Was, u64)>,
        }
        for (was, is) in [
            (None, None),
            (Some(Was::Clear), Some(Weather::Clear)),
            (Some(Was::Storm), Some(Weather::Storm)),
            (Some(Was::Firestorm), Some(Weather::Firestorm)),
        ] {
            let old = bitcode::encode(&Clock {
                ticks: 1234,
                day_shift: 0.25,
                forced: was.map(|w| (w, 77)),
            });
            let read: crate::SavedClock = bitcode::decode(&old).unwrap();
            assert_eq!((read.ticks, read.day_shift), (1234, 0.25));
            assert_eq!(read.forced, is.map(|w| (w, 77)));
        }
    }
}
