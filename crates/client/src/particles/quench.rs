//! Steam where water puts out lava, or fluids meet otherwise.

use super::*;
use crate::sound::Sound;

/// How near (units) it's seen.
const NEAR: f64 = 500.0;
/// How many bits each lets off, and how many there are of all together in a
/// frame.
const EACH: usize = 9;
const A_FRAME: usize = 90;
/// Seconds from one hiss to the next at least: a whole front goes at once.
const HISSES: f64 = 0.25;

impl Particles {
    /// Fluids have met at `steam` since the last frame, `dt` seconds ago.
    pub fn quenched(&mut self, mut steam: Vec<DVec3>, cam: DVec3, dt: f64) {
        self.hissed -= dt;
        let far = |p: &DVec3| p.distance_squared(cam);
        steam.sort_by(|a, b| far(a).total_cmp(&far(b)));
        if let Some(&at) = steam.first().filter(|_| self.hissed <= 0.0) {
            self.hissed = HISSES;
            self.rooms.heard.push((Sound::Steam, at));
        }
        let seen = steam.iter().filter(|p| far(p) < NEAR * NEAR);
        for &at in seen.take(A_FRAME / EACH) {
            for _ in 0..EACH {
                if self.list.len() >= MAX {
                    return;
                }
                let off = DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5);
                let up = DVec3::Y * (90.0 + 130.0 * self.next());
                let age = 0.3 * self.next();
                self.list.push(Particle {
                    pos: at + 18.0 * off,
                    vel: 70.0 * off + up,
                    age,
                    colour: colour::WHITE.0,
                    kind: Kind::Steam,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_front_hisses_once_and_steams_only_so_much() {
        let mut p = Particles::default();
        let front: Vec<DVec3> = (0..200).map(|k| DVec3::X * k as f64).collect();
        p.quenched(front.clone(), DVec3::ZERO, 0.01);
        assert_eq!(p.take_heard(), [(Sound::Steam, DVec3::ZERO)]);
        assert_eq!(p.list.len(), A_FRAME);
        p.quenched(front, DVec3::ZERO, 0.01);
        assert!(p.take_heard().is_empty());
        p.quenched(vec![DVec3::X * 4000.0], DVec3::ZERO, 1.0);
        assert_eq!((p.take_heard().len(), p.list.len()), (1, 2 * A_FRAME));
    }
}
