//! What wheels throw up: water out of puddles, spray off wet ground, clods of
//! mud, and dust off what's dry and loose.

use brickstead_common::colour as c;
use brickstead_common::footing::Ground;
use brickstead_common::world::Brick;
use glam::DVec3;

use super::{DRAWN, Kind, MAX, Particle, Particles};
use crate::terrain::Terrain;

/// How fast one goes (units a second) that throws up anything, and no more
/// than which it counts for.
const FROM: f64 = 50.0;
const TO: f64 = 500.0;
/// So many a second for each hundred units a second, at most.
const MANY: f64 = 7.0;
/// Wheels looked at in a frame at most: one takes a look at the ground.
const LOOKS: usize = 24;

/// What a wheel at `p` throws up, if anything: what it is, its colour, and how
/// much of it. The ground is `wet` (0 to 1).
fn thrown(t: &Terrain, p: DVec3, wet: f64) -> Option<(Kind, u16, f64)> {
    let (world, reg) = (t.world(), t.registry());
    if world.wet_at(p + DVec3::Y) {
        return Some((Kind::Spray, c::WHITE.0, 4.0));
    }
    let firm = |b: &Brick| reg.get(b.kind.shape).is_some_and(|s| !s.is_soft());
    let from = p + DVec3::Y * 3.0;
    let hit = world.raycast_by(reg, from, DVec3::NEG_Y, 10.0, firm)?;
    let on = world.get(hit.brick)?;
    let own = on.kind.colour.0;
    match Ground::of(&on) {
        Ground::Earth if wet > 0.4 => Some((Kind::Blob, own, 3.0 * wet)),
        Ground::Snow => Some((Kind::Dust, own, 0.8)),
        Ground::Earth | Ground::Sand if wet < 0.3 => Some((Kind::Dust, own, 0.7)),
        _ if wet > 0.2 => Some((Kind::Spray, c::WHITE.0, 3.0 * wet)),
        _ => None,
    }
}

impl Particles {
    /// What the wheels rolling near the camera at `cam` throw up in `dt`
    /// seconds.
    pub fn wheels(&mut self, cam: DVec3, t: &Terrain, wet: f64, dt: f64) {
        let was = std::mem::take(&mut self.rolled);
        let near = t.wheels().filter(|w| w.1.distance(cam) < DRAWN);
        self.rolled = near.collect();
        if dt <= 0.0 {
            return;
        }
        let mut looks = 0;
        for k in 0..self.rolled.len() {
            let (which, at, radius) = self.rolled[k];
            // (They come in the same order each frame, but for those that come
            // and go.)
            let same = |w: &&(_, DVec3, f64)| w.0 == which;
            let before = was.get(k).filter(same).or_else(|| was.iter().find(same));
            let Some(way) = before.map(|w| (at - w.1).with_y(0.0) / dt) else {
                continue;
            };
            let fast = way.length();
            if fast < FROM || self.list.len() >= MAX || looks >= LOOKS {
                continue;
            }
            looks += 1;
            let foot = at - DVec3::Y * radius;
            let Some((kind, colour, much)) = thrown(t, foot, wet) else {
                continue;
            };
            let (fast, back) = (fast.min(TO), -way / fast);
            let n = MANY * much * fast / 100.0 * dt;
            for _ in 0..n.floor() as usize + (self.next() < n.fract()) as usize {
                let mut some = || 2.0 * self.next() - 1.0;
                let off = DVec3::new(some(), 0.0, some());
                // (Clods are heavy: any slower they'd be down at once.)
                let least = if kind == Kind::Blob { 200.0 } else { 0.0 };
                let up = (0.25 * fast).max(least) * (0.6 + 0.4 * self.next());
                let vel = back * 0.15 * fast + off * 0.2 * fast + DVec3::Y * up;
                let age = 0.2 * self.next();
                self.list.push(Particle {
                    pos: foot + back * 0.5 * radius + off * 8.0 + DVec3::Y * 3.0,
                    vel,
                    age,
                    colour,
                    kind,
                });
            }
        }
    }
}
