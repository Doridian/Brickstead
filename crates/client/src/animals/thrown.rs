//! What foes have thrown, on its way: told of once, it goes where
//! `Bolt::at` says, and bursts on whatever's in its way here as it does for
//! the server, who alone says whom it hit.

use brickstead_common::colour;
use brickstead_common::fauna::{Bolt, BoltKind};
use glam::{DQuat, DVec3};

use crate::renderer::Placed;
use crate::sound::Sound;
use crate::terrain::Terrain;
use crate::tools::Struck;

/// As many at once, whatever a server says.
const MOST: usize = 128;
/// Bits off it, so many a second.
const TRAILS: f64 = 18.0;
/// How far off (units) that's to be seen.
const SEEN: f64 = 2500.0;
/// As near (units) as that, one that bursts there and here is the same.
const SAME: f64 = 160.0;

struct One {
    bolt: Bolt,
    age: f64,
}

/// What a step of theirs is to be seen and heard by.
#[derive(Default)]
pub struct Shown {
    /// Bits come off there, of that colour.
    pub trails: Vec<(DVec3, u16)>,
    /// They burst there.
    pub bursts: Vec<(DVec3, BoltKind)>,
    /// They leave there, going that way.
    pub leave: Vec<(DVec3, DVec3, BoltKind)>,
    pub heard: Vec<(Sound, DVec3)>,
}

#[derive(Default)]
pub struct Thrown {
    all: Vec<One>,
    /// What's burst here just before (seconds), which the server may yet say.
    burst: Vec<(DVec3, BoltKind, f64)>,
    /// Which of the figures' meshes theirs are.
    pub meshes: Vec<usize>,
}

fn colour_of(kind: BoltKind) -> u16 {
    match kind {
        BoltKind::Ember => colour::MAGMA.0,
        BoltKind::Star => colour::CRYSTAL_PINK.0,
        BoltKind::Snowball => colour::SNOW.0,
        BoltKind::Boulder => colour::ROCK.0,
    }
}

/// How one of `kind` sounds as it bursts.
pub fn burst_of(kind: BoltKind) -> Sound {
    match kind {
        BoltKind::Ember => Sound::EmberBurst,
        BoltKind::Star => Sound::StarBurst,
        BoltKind::Snowball => Sound::Pick(Struck::Snow),
        BoltKind::Boulder => Sound::Rockfall,
    }
}

impl Thrown {
    pub fn add(&mut self, bolt: Bolt) {
        if bolt.sane() && self.all.len() < MOST {
            self.all.push(One { bolt, age: 0.0 });
        }
    }

    pub fn clear(&mut self) {
        self.all.clear();
        self.burst.clear();
    }

    /// The server says one's burst at `at`. Whether it hadn't here yet: who
    /// it met may be seen elsewhere here, or not at all.
    pub fn burst(&mut self, kind: BoltKind, at: DVec3) -> bool {
        if self
            .burst
            .iter()
            .any(|b| b.1 == kind && b.0.distance(at) < SAME)
        {
            return false;
        }
        let far = |b: &One| b.bolt.at(b.age).distance(at);
        let near = (0..self.all.len())
            .filter(|&k| self.all[k].bolt.kind == kind && far(&self.all[k]) < SAME)
            .min_by(|&a, &b| far(&self.all[a]).total_cmp(&far(&self.all[b])));
        if let Some(k) = near {
            self.all.swap_remove(k);
        }
        true
    }

    /// `dt` seconds on, the player's middle being at `me`.
    pub fn step(&mut self, dt: f64, me: DVec3, terrain: Option<&Terrain>) -> Shown {
        let mut shown = Shown::default();
        self.burst.retain_mut(|b| {
            b.2 += dt;
            b.2 < 1.0
        });
        let burst = &mut self.burst;
        self.all.retain_mut(|b| {
            let kind = b.bolt.kind;
            let was = b.bolt.at(b.age);
            if b.age == 0.0 {
                let sound = match kind {
                    BoltKind::Ember | BoltKind::Snowball | BoltKind::Boulder => Sound::Throw,
                    BoltKind::Star => Sound::Chime,
                };
                shown.heard.push((sound, was));
                let way = (b.bolt.at(0.05) - was).normalize_or_zero();
                shown.leave.push((was, way, kind));
            }
            let beat = |age: f64| (age * TRAILS) as u64;
            let trails = beat(b.age + dt) > beat(b.age);
            b.age += dt;
            let at = b.bolt.at(b.age);
            let d = at - was;
            let hit = terrain.is_some_and(|t| {
                let ahead = d.normalize_or(DVec3::NEG_Y);
                d.length() > 0.0 && t.raycast(was, ahead, d.length()).is_some()
            });
            if hit || at.distance(me) < 30.0 {
                shown.bursts.push((at, kind));
                burst.push((at, kind, 0.0));
                return false;
            }
            if trails && at.distance(me) < SEEN {
                shown.trails.push((at, colour_of(kind)));
            }
            b.age < kind.lasts()
        });
        shown
    }

    pub fn placed(&self) -> impl Iterator<Item = Placed> {
        self.all.iter().map(|b| {
            let part = self.meshes[b.bolt.kind as usize];
            let turn = DQuat::from_rotation_y(7.0 * b.age) * DQuat::from_rotation_x(4.0 * b.age);
            let size = 1.0 + 0.12 * (b.age * 20.0).sin();
            let middle = turn * DVec3::splat(crate::avatar::MIDDLE_AT) * size;
            (part, b.bolt.at(b.age) - middle, size as f32, turn)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thrown() -> Thrown {
        Thrown {
            meshes: vec![0; 4],
            ..Thrown::default()
        }
    }

    #[test]
    fn it_flies_till_it_is_burnt_out_and_is_seen_to() {
        let mut all = thrown();
        let far = DVec3::new(9000.0, 0.0, 0.0);
        all.add(Bolt::new(BoltKind::Star, DVec3::ZERO, DVec3::X * 300.0));
        let shown = all.step(0.03, far, None);
        assert_eq!((shown.heard.len(), all.placed().count()), (1, 1));
        let mut trails = 0;
        for _ in 0..400 {
            trails += all.step(0.03, -far.with_x(-1000.0), None).trails.len();
        }
        assert!(trails > 20 && all.placed().count() == 0);
    }

    #[test]
    fn it_bursts_on_whoever_it_reaches() {
        let mut all = thrown();
        let me = DVec3::X * 300.0;
        all.add(Bolt::new(BoltKind::Star, DVec3::ZERO, me));
        let bursts: usize = (0..40).map(|_| all.step(0.03, me, None).bursts.len()).sum();
        assert_eq!(bursts, 1);
        // (And the server saying so changes nothing.)
        assert!(!all.burst(BoltKind::Star, me));
    }

    #[test]
    fn it_bursts_on_others_when_the_server_says_so() {
        let mut all = thrown();
        let (me, them) = (DVec3::Y * 5000.0, DVec3::X * 300.0);
        all.add(Bolt::new(BoltKind::Star, DVec3::ZERO, 3.0 * them));
        (0..26).for_each(|_| drop(all.step(0.03, me, None)));
        assert!(!all.burst.iter().any(|_| true) && all.placed().count() == 1);
        assert!(all.burst(BoltKind::Star, them));
        assert_eq!(all.placed().count(), 0);
    }
}
