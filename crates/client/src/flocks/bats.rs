//! Bats in caves: they hang from the ceiling where it's dark, all fly up
//! when somebody comes near, and go back when it's quiet again.
//!
//! As with the other flocks each player's are their own. They're put where
//! nobody can see them come: far off, in the dark.

use std::f64::consts::TAU;

use glam::{DQuat, DVec3};
use superbrick_common::layer::Layer;
use superbrick_common::orientation::Dir;

use super::Random;
use crate::lit_air::LitAir;
use crate::sound::Sound;
use crate::terrain::Terrain;

/// Roosts at once, and how far off (units) they come to be and are
/// forgotten.
const ROOSTS: usize = 3;
const FROM: std::ops::Range<f64> = 340.0..900.0;
const GONE: f64 = 1300.0;
/// The least room (units) under a ceiling they hang from.
const HIGH: f64 = 110.0;
/// How near one can come, and how long they're about after that (seconds).
const SHY: f64 = 190.0;
const UP_FOR: f64 = 11.0;
const SPEED: f64 = 190.0;
/// Of the grid of places there may be a roost in (units).
const PLACE: f64 = 800.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    Hang,
    /// Till it lets go (seconds).
    Stir(f64),
    Fly,
    Home,
}

struct Bat {
    /// Where it hangs.
    spot: DVec3,
    at: DVec3,
    vel: DVec3,
    doing: Doing,
    /// Seconds till it looks where it's going.
    look: f64,
    beat: f64,
    own: f64,
}

struct Roost {
    bats: Vec<Bat>,
    /// Seconds since somebody was near.
    quiet: f64,
}

#[derive(Default)]
pub(super) struct Bats {
    all: Vec<Roost>,
    next: f64,
    /// Dev aid: in every place, near by and more of them.
    pub everywhere: bool,
}

/// One to be drawn: where, how it's turned, and how far its wings are up.
pub(super) struct Pose {
    pub at: DVec3,
    pub rot: DQuat,
    pub wings: f64,
}

/// What bats need to know of the cave: how far it is to rock from a point
/// that way, if it's less than so far, and whether that's a ceiling.
type Rock<'a> = &'a dyn Fn(DVec3, DVec3, f64) -> Option<(f64, bool)>;

impl Bats {
    pub fn clear(&mut self) {
        self.all.clear();
    }

    /// `dt` seconds on, with somebody at `eye`.
    pub fn step(
        &mut self,
        dt: f64,
        eye: DVec3,
        terrain: &Terrain,
        rng: &mut Random,
        heard: &mut Vec<(Sound, DVec3)>,
    ) {
        let rock = |from: DVec3, dir: DVec3, far: f64| {
            let (_, face, t) = terrain.raycast_firm(from, dir, far)?;
            Some((t, face == Dir::NegY))
        };
        self.next -= dt;
        if self.next < 0.0 {
            self.next = 0.4;
            let layer = Layer::of((eye.y / superbrick_common::lattice::SECTION_SIZE as f64) as i32);
            let air = LitAir::new(terrain);
            let dark = |p: DVec3| air.at(p).is_some_and(|l| l.iter().all(|&l| l < 0.1));
            let most = if self.everywhere { 12 } else { ROOSTS };
            let shut_in = air.at(eye).is_none_or(|l| l[0] < 0.4);
            if layer == Layer::Ground && shut_in && self.all.len() < most {
                self.settle(eye, &rock, &dark, rng);
            }
        }
        for r in &mut self.all {
            if r.step(dt, eye, &rock, rng) {
                heard.push((Sound::GullFlap, r.bats[0].at));
            }
        }
        self.all.retain(|r| {
            let near = |p: DVec3| p.distance(eye) < GONE;
            !r.bats.is_empty() && near(r.bats[0].spot)
        });
    }

    /// Look for a ceiling to hang from, in one place that can be seen from
    /// `eye`.
    fn settle(&mut self, eye: DVec3, rock: Rock, dark: &dyn Fn(DVec3) -> bool, rng: &mut Random) {
        // Over somewhere along a line of sight.
        let turn = rng.chance() * TAU;
        let dir = DVec3::new(turn.sin(), 0.3 * (rng.chance() - 0.3), turn.cos()).normalize();
        let least = if self.everywhere { 200.0 } else { FROM.start };
        let sight = rock(eye, dir, FROM.end).map_or(FROM.end, |r| r.0) - 20.0;
        if sight < least {
            return;
        }
        let under = eye + dir * (least + (sight - least) * rng.chance());
        let Some((up, true)) = rock(under, DVec3::Y, 400.0) else {
            return;
        };
        let at = under + DVec3::Y * (up - 2.0);
        // Only some places have any.
        let of = (at / PLACE).floor().as_i64vec3();
        let some = superbrick_worldgen::noise::hash3(0xba7, of.x, of.y, of.z).is_multiple_of(2)
            || self.everywhere;
        let apart = if self.everywhere { 150.0 } else { PLACE / 2.0 };
        let taken = self.all.iter().any(|r| r.bats[0].spot.distance(at) < apart);
        if !some || taken || !dark(at - DVec3::Y * 20.0) {
            return;
        }
        if rock(at, DVec3::NEG_Y, HIGH).is_some() {
            return;
        }
        let below = at - DVec3::Y * 24.0;
        let bats: Vec<Bat> = (0..6 + (12.0 * rng.chance()) as usize)
            .filter_map(|_| {
                let (a, far) = (rng.chance() * TAU, 70.0 * rng.chance().sqrt());
                let off = DVec3::new(a.sin(), 0.0, a.cos());
                if rock(below, off, far + 6.0).is_some() {
                    return None;
                }
                let under = below + off * far;
                let (up, true) = rock(under, DVec3::Y, 60.0)? else {
                    return None;
                };
                let spot = under + DVec3::Y * up;
                Some(Bat {
                    spot,
                    at: spot,
                    vel: DVec3::ZERO,
                    doing: Doing::Hang,
                    look: 0.0,
                    beat: rng.chance(),
                    own: rng.chance(),
                })
            })
            .collect();
        if bats.len() > 3 {
            self.all.push(Roost {
                bats,
                quiet: UP_FOR,
            });
        }
    }

    pub fn poses(&self) -> impl Iterator<Item = Pose> {
        self.all.iter().flat_map(|r| &r.bats).map(Bat::pose)
    }
}

impl Roost {
    /// Whether they've just been stirred up.
    fn step(&mut self, dt: f64, eye: DVec3, rock: Rock, rng: &mut Random) -> bool {
        let near = self.bats.iter().any(|b| b.spot.distance(eye) < SHY);
        let was = self.quiet;
        self.quiet = if near { 0.0 } else { self.quiet + dt };
        for b in &mut self.bats {
            b.doing = match b.doing {
                Doing::Hang if near => Doing::Stir(0.9 * rng.chance()),
                Doing::Stir(t) if t < 0.0 => {
                    let a = rng.chance() * TAU;
                    b.vel = DVec3::new(a.sin(), -0.9, a.cos()) * 0.6 * SPEED;
                    b.at -= DVec3::Y * 9.0;
                    Doing::Fly
                }
                Doing::Stir(t) => Doing::Stir(t - dt),
                Doing::Fly if self.quiet > UP_FOR * (0.7 + 0.6 * b.own) => Doing::Home,
                Doing::Home if near => Doing::Fly,
                d => d,
            };
            if matches!(b.doing, Doing::Fly | Doing::Home) {
                b.fly(dt.min(0.1), rock, rng);
            }
        }
        near && was >= UP_FOR
    }
}

impl Bat {
    fn fly(&mut self, dt: f64, rock: Rock, rng: &mut Random) {
        self.beat = (self.beat + 8.0 * (0.9 + 0.2 * self.own) * dt).fract();
        let home = self.spot - DVec3::Y * 9.0 - self.at;
        if self.doing == Doing::Home && home.length() < 14.0 {
            (self.at, self.vel, self.doing) = (self.spot, DVec3::ZERO, Doing::Hang);
            return;
        }
        self.look -= dt;
        if self.look < 0.0 {
            self.look = 0.1 + 0.08 * rng.chance();
            // Never straight for long.
            let mut some = || rng.chance() - 0.5;
            let whim = DVec3::new(some(), 0.6 * some(), some()) * 1.6;
            // Not too far from where they hang, and back there in the end.
            let back = match self.doing {
                Doing::Home => home.normalize_or_zero() * 1.6,
                _ => home / 420.0,
            };
            let mut way = (self.vel.normalize_or(DVec3::X) + whim + back).normalize_or(DVec3::X);
            // Whichever way of a few has the most room.
            let mut best = 0.0;
            for k in 0..5 {
                let to = if k == 0 {
                    way
                } else {
                    let a = rng.chance() * TAU;
                    DVec3::new(a.sin(), rng.chance() - 0.5, a.cos()).normalize()
                };
                let room = rock(self.at, to, 70.0).map_or(70.0, |r| r.0);
                if room > best {
                    (best, way) = (room, to);
                }
                if room >= 60.0 {
                    break;
                }
            }
            let fast = if best < 30.0 { 0.35 } else { 1.0 };
            self.vel = 0.35 * self.vel + 0.65 * way * SPEED * fast;
        }
        let step = self.vel * dt;
        let far = step.length();
        // Never into the rock, however late it's looked.
        if far > 1e-6 && rock(self.at, step / far, far + 5.0).is_some() {
            self.vel *= -0.5;
            self.look = 0.0;
        } else {
            self.at += step;
        }
    }

    fn pose(&self) -> Pose {
        let v = self.vel.normalize_or(DVec3::NEG_Z);
        match self.doing {
            // Head down, its wings round it.
            Doing::Hang | Doing::Stir(_) => {
                let stirs = matches!(self.doing, Doing::Stir(_)) as u8 as f64;
                Pose {
                    at: self.at - DVec3::Y * 7.0,
                    rot: DQuat::from_rotation_y(self.own * TAU)
                        * DQuat::from_rotation_x(-TAU / 4.0),
                    wings: -1.35 + 0.5 * stirs,
                }
            }
            Doing::Fly | Doing::Home => Pose {
                at: self.at,
                rot: DQuat::from_rotation_y((-v.x).atan2(-v.z))
                    * DQuat::from_rotation_x(0.6 * v.y.clamp(-1.0, 1.0).asin()),
                wings: 0.1 + 0.85 * (self.beat * TAU).sin(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cave: a box this far each way from the middle.
    const HALF: DVec3 = DVec3::new(700.0, 120.0, 160.0);

    fn rock(from: DVec3, dir: DVec3, far: f64) -> Option<(f64, bool)> {
        let hit = |k: usize| {
            let side = HALF[k] * dir[k].signum();
            (dir[k].abs() > 1e-9).then(|| ((side - from[k]) / dir[k], k == 1 && dir.y > 0.0))
        };
        (0..3)
            .filter_map(hit)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|h| h.0 < far)
    }

    #[test]
    fn bats_fly_up_when_one_comes_and_hang_again_when_its_quiet() {
        let mut rng = Random(7);
        let mut bats = Bats::default();
        let far = DVec3::new(-600.0, -60.0, 0.0);
        for _ in 0..4000 {
            bats.settle(far, &rock, &|_| true, &mut rng);
        }
        assert!(!bats.all.is_empty(), "nowhere to hang");
        bats.all.truncate(1);
        let r = &mut bats.all[0];
        let hang = |r: &Roost| r.bats.iter().filter(|b| b.doing == Doing::Hang).count();
        assert!(r.bats.iter().all(|b| (b.at.y - HALF.y).abs() < 1.0));
        r.step(0.02, far, &rock, &mut rng);
        assert_eq!(hang(r), r.bats.len(), "stirred by nobody");
        let near = r.bats[0].spot - DVec3::Y * 100.0;
        for k in 0..400 {
            assert_eq!(r.step(0.02, near, &rock, &mut rng), k == 0);
            let inside = |b: &Bat| b.at.abs().cmple(HALF + 0.1).all();
            assert!(r.bats.iter().all(inside), "one's in the rock");
        }
        assert_eq!(hang(r), 0);
        for _ in 0..6000 {
            r.step(0.02, far, &rock, &mut rng);
        }
        assert!(hang(r) * 10 >= r.bats.len() * 8, "{} hang", hang(r));
    }
}
