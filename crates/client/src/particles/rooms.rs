//! What's in the air of the backrooms: steam let off in the boiler rooms, by
//! the metal cones there (`Terrain::steaming`), and drops that fall from the
//! ceiling over the pools.

use brickstead_worldgen::realms::rooms::{Floor, Kind as Room};

use super::*;
use crate::sound::Sound;
use crate::terrain::Terrain;

/// How long a bit of steam lasts (seconds).
pub(super) const STEAM_LIFE: f64 = 1.5;
/// How near (units) steam and drops are.
const NEAR: f64 = 420.0;
/// How many bits a second there are of a burst, and of what leaks in between.
const BURST: f64 = 55.0;
const LEAK: f64 = 2.5;
/// How many drops a second fall round about, and how far off (units) most
/// ceilings are at most.
const DROPS: f64 = 14.0;
const HIGH: f64 = 260.0;

/// Somewhere steam comes out.
pub(super) struct Jet {
    at: DVec3,
    way: DVec3,
    /// Seconds till it lets off, and it still does.
    wait: f64,
    left: f64,
}

#[derive(Default)]
pub(super) struct Rooms {
    jets: Vec<Jet>,
    /// Seconds till they're looked for again.
    look: f64,
    pub(super) heard: Vec<(Sound, DVec3)>,
}

impl Particles {
    /// Steam and drops round the camera at `cam`, for `dt` seconds.
    pub fn rooms(&mut self, cam: DVec3, terrain: &Terrain, dt: f64) {
        let Some(floor) = Floor::at(terrain.seed(), cam.y as i64) else {
            self.rooms.jets.clear();
            return;
        };
        if floor.kind == Room::Pools {
            self.ceiling_drops(cam, terrain, dt);
        }
        self.steam(cam, terrain, dt);
    }

    /// A breaker's box blows up at `at`: sparks, and what's left of it.
    pub fn blows_up(&mut self, at: DVec3) {
        let (none, up) = (DVec3::ZERO, DVec3::Y * 40.0);
        self.flash(16, at, 330.0, None, [colour::WHITE.0, colour::YELLOW.0]);
        self.bits(34, at, (none, 260.0), colour::FLAME.0);
        self.bits(14, at, (none, 170.0), colour::DARK_GREY.0);
        self.dust(16, at, (up, 70.0), colour::DARK_GREY.0);
        self.rooms.heard.push((Sound::Blast, at));
    }

    /// What's been heard of it since last asked, and where.
    pub fn take_heard(&mut self) -> Vec<(Sound, DVec3)> {
        std::mem::take(&mut self.rooms.heard)
    }

    fn steam(&mut self, cam: DVec3, terrain: &Terrain, dt: f64) {
        self.rooms.look -= dt;
        if self.rooms.look < 0.0 {
            self.rooms.look = 1.5;
            let was = std::mem::take(&mut self.rooms.jets);
            for (at, way) in terrain.steaming(cam, NEAR) {
                let old = was.iter().find(|j| j.at == at);
                let (wait, left) = match old {
                    Some(j) => (j.wait, j.left),
                    None => (14.0 * self.next(), 0.0),
                };
                #[rustfmt::skip]
                self.rooms.jets.push(Jet { at, way, wait, left });
            }
        }
        let mut jets = std::mem::take(&mut self.rooms.jets);
        for j in &mut jets {
            j.wait -= dt;
            j.left -= dt;
            if j.wait < 0.0 {
                j.left = 1.2 + 1.2 * self.next();
                j.wait = 6.0 + 12.0 * self.next();
                self.rooms.heard.push((Sound::Steam, j.at));
            }
            let (many, fast) = if j.left > 0.0 {
                (BURST, 300.0)
            } else {
                (LEAK, 50.0)
            };
            let n = many * dt;
            for _ in 0..n as usize + (self.next() < n.fract()) as usize {
                if self.list.len() >= MAX {
                    break;
                }
                let off = DVec3::new(self.next(), self.next(), self.next()) - 0.5;
                let vel = j.way * fast * (0.7 + 0.3 * self.next()) + off * 0.3 * fast;
                let age = 0.2 * self.next();
                self.list.push(Particle {
                    pos: j.at + 3.0 * off,
                    vel,
                    age,
                    colour: colour::WHITE.0,
                    kind: Kind::Steam,
                });
            }
        }
        self.rooms.jets = jets;
    }

    /// Drops off the ceiling, wherever there's one over open floor or water.
    fn ceiling_drops(&mut self, cam: DVec3, terrain: &Terrain, dt: f64) {
        let n = DROPS * dt;
        for _ in 0..(n as usize + (self.next() < n.fract()) as usize).min(4) {
            let (dx, dz) = (2.0 * self.next() - 1.0, 2.0 * self.next() - 1.0);
            let from = cam + DVec3::new(dx, 0.0, dz) * NEAR;
            // (Not from in a wall.)
            let up = terrain.raycast_firm(from, DVec3::Y, HIGH).map(|h| h.2);
            let down = terrain.raycast_firm(from, DVec3::NEG_Y, HIGH).map(|h| h.2);
            let (Some(up), Some(down)) = (up, down) else {
                continue;
            };
            if up < 2.0 || down < 2.0 || self.list.len() >= MAX {
                continue;
            }
            let floor = from.y - down;
            let floor = terrain.water_top(from.with_y(floor)).unwrap_or(floor);
            self.list.push(Particle {
                pos: from + DVec3::Y * (up - 1.0),
                vel: DVec3::ZERO,
                age: 0.0,
                colour: colour::GLASS.0,
                kind: Kind::Drop(floor),
            });
        }
    }

    /// What a drop does that has come down at `at`: it splashes, and some are
    /// heard.
    pub(super) fn dropped(&mut self, at: DVec3) {
        if self.focus.is_some_and(|f| f.distance(at) < 220.0) && self.next() < 0.35 {
            self.rooms.heard.push((Sound::Drip, at));
        }
        for _ in 0..4 {
            let out = DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5) * 70.0;
            let up = DVec3::Y * (70.0 + 60.0 * self.next());
            self.list.push(Particle {
                pos: at + DVec3::Y,
                vel: out + up,
                age: 0.5 * SPRAY_LIFE,
                colour: colour::GLASS.0,
                kind: Kind::Spray,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_that_lands_splashes() {
        let mut p = Particles::default();
        p.list.push(Particle {
            pos: DVec3::Y * 20.0,
            vel: DVec3::ZERO,
            age: 0.0,
            colour: colour::GLASS.0,
            kind: Kind::Drop(0.0),
        });
        for _ in 0..12 {
            p.update(1.0 / 60.0);
        }
        assert!(p.list.iter().all(|p| p.kind == Kind::Spray) && !p.list.is_empty());
    }

    #[test]
    fn steam_spreads_as_it_goes_and_is_gone() {
        let mut p = Particle {
            pos: DVec3::ZERO,
            vel: DVec3::X * 300.0,
            age: 0.0,
            colour: colour::WHITE.0,
            kind: Kind::Steam,
        };
        let small = p.size();
        (0..30).for_each(|_| p.go_on(DVec3::ZERO, 1.0 / 60.0));
        assert!(p.size() > 2.0 * small && p.vel.x < 150.0 && p.pos.y > 0.0);
        p.age = STEAM_LIFE;
        assert!(p.size() < 0.5);
    }
}
