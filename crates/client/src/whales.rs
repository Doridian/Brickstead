//! Sky whales, far off between the islands: where they are follows from the
//! seed and the world's clock (`brickstead_worldgen::realms::whales`), so
//! everybody sees the same ones. Drawn as figures' parts, only larger.

use std::f64::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::layer::SKY_NEAR;
use brickstead_worldgen::realms::{self, Swims, Whale};
use glam::{DQuat, DVec3, Vec3};

use crate::avatar::{MIDDLE_AT, Model};
use crate::mesh::SectionMesh;
use crate::renderer::Placed;

/// How far off (units) they're drawn.
const SEEN: f64 = 11_000.0;
/// How large they are, of how they're modelled; and calves.
const SIZE: f64 = 6.5;
const CALF: f64 = 0.42;
/// How far down (units) somebody still sees them.
const BELOW: f64 = 4000.0;
/// Seconds one stroke of its tail takes.
const STROKE: f64 = 7.5;
/// Where its parts are jointed.
const LOIN: f32 = 26.0;
const FLUKES: f32 = 40.0;
const FINS: Vec3 = Vec3::new(13.0, -7.0, -22.0);
const PARTS: usize = 5;

#[derive(Default)]
pub struct Whales {
    /// Its first part among the figures'.
    first: usize,
    now: Vec<(Whale, Swims)>,
    secs: f64,
    /// Who has just begun to sing.
    heard: Vec<DVec3>,
}

/// Seconds from one of a whale's songs to its next.
const SINGS: f64 = 75.0;

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// An outline round about (0, y, z): eight points, `w` and `h` half across.
fn ring(z: f32, w: f32, h: f32, y: f32) -> Vec<Vec3> {
    [
        (1.0, 0.45),
        (0.5, 1.0),
        (-0.5, 1.0),
        (-1.0, 0.45),
        (-0.9, -0.45),
        (-0.45, -1.0),
        (0.45, -1.0),
        (0.9, -0.45),
    ]
    .map(|(a, b)| v(a * w, y + b * h, z))
    .to_vec()
}

/// Facing -Z, its middle at 0; each part about its joint.
fn parts() -> [Model; PARTS] {
    let (back, belly, glow) = (c::MEDIUM_BLUE, c::WHITE, c::CRYSTAL_BLUE);
    let mut body = Model::default();
    let hull = [
        (-56.0, 5.0, 4.0, 1.0),
        (-50.0, 10.5, 8.0, 0.5),
        (-36.0, 15.5, 12.5, 0.0),
        (-14.0, 17.0, 14.5, 0.0),
        (8.0, 14.5, 12.5, 0.5),
        (LOIN + 3.0, 9.5, 8.5, 1.5),
    ];
    body.loft(&hull.map(|(z, w, h, y)| ring(z, w, h, y)), back);
    // Its belly and jaw, in long folds.
    body.loft(
        &hull.map(|(z, w, h, y)| ring(z, 0.86 * w, 0.62 * h, y - 0.46 * h)),
        belly,
    );
    for x in [-6.0f32, -2.0, 2.0, 6.0] {
        let fold = |z: f32, y: f32| (v(x, y, z), 0.7);
        body.tube(
            &[fold(-48.0, -7.6), fold(-30.0, -13.4), fold(-8.0, -15.4)],
            c::LIGHT_GREY,
        );
    }
    for side in [-1.0f32, 1.0] {
        // Small eyes, low down; and lights along its flank.
        let eye = v(side * 14.4, -1.5, -38.0);
        body.tube(
            &[(eye - v(0.0, 0.0, 1.5), 1.6), (eye + v(0.0, 0.0, 1.5), 1.6)],
            c::BLACK,
        );
        for (k, z) in [-28.0f32, -18.0, -8.0, 2.0, 11.0, 19.0]
            .into_iter()
            .enumerate()
        {
            let w = 16.9 - 0.012 * (z + 14.0) * (z + 14.0);
            let y = 3.4 + 1.2 * (k % 2) as f32;
            let r = 1.5 - 0.12 * k as f32;
            body.tube(
                &[(v(side * w, y, z - r), r), (v(side * w, y, z + r), r)],
                glow,
            );
        }
    }
    // Studs along its back, and a garden: moss, and a small tree in blossom.
    for (z, y) in [(-40.0, 11.8), (6.0, 13.2), (17.0, 11.6)] {
        for x in [-4.0f32, 4.0] {
            let stud = [(y - 1.0, 2.2), (y + 1.4, 2.2)];
            let rings = stud.map(|(y, r)| {
                (0..8)
                    .map(|k| {
                        let (s, c) = (k as f32 / 8.0 * TAU as f32).sin_cos();
                        v(x + r * c, y, z - r * s)
                    })
                    .collect()
            });
            body.loft(&rings, back);
        }
    }
    let moss = [(13.6, 9.5, 14.0), (15.4, 8.5, 12.5), (16.2, 5.0, 8.0)];
    body.loft(
        &moss.map(|(y, w, d)| {
            [
                (1.0, 0.5),
                (0.5, 1.0),
                (-0.5, 1.0),
                (-1.0, 0.5),
                (-1.0, -0.5),
                (-0.5, -1.0),
                (0.5, -1.0),
                (1.0, -0.5),
            ]
            .map(|(a, b): (f32, f32)| v(a * w, y, -17.0 - b * d))
            .to_vec()
        }),
        c::TURF,
    );
    body.tube(
        &[
            (v(1.0, 15.0, -19.0), 1.1),
            (v(0.4, 21.0, -18.6), 0.9),
            (v(1.4, 25.0, -18.0), 0.6),
        ],
        c::BARK,
    );
    for (at, r) in [
        (v(1.4, 26.0, -18.0), 4.6),
        (v(-2.6, 23.6, -16.0), 3.0),
        (v(4.4, 23.4, -21.0), 2.8),
    ] {
        body.loft(
            &[(-0.8, 0.6), (-0.3, 1.0), (0.4, 0.9), (0.9, 0.4)].map(|(y, k): (f32, f32)| {
                (0..8)
                    .map(|n| {
                        let (s, c) = ((n as f32 + 0.5) / 8.0 * TAU as f32).sin_cos();
                        at + v(k * r * c, y * r, -k * r * s)
                    })
                    .collect()
            }),
            c::PINK,
        );
    }
    let mut loin = Model::default();
    let taper = [
        (-2.0, 9.6, 8.6, 1.5),
        (16.0, 6.2, 6.4, 2.0),
        (30.0, 3.4, 4.4, 2.4),
        (FLUKES + 2.0, 2.2, 2.6, 2.4),
    ];
    loin.loft(&taper.map(|(z, w, h, y)| ring(z, w, h, y)), back);
    loin.loft(
        &taper.map(|(z, w, h, y)| ring(z, 0.8 * w, 0.6 * h, y - 0.48 * h)),
        belly,
    );
    // A low fin.
    loin.loft(
        &[(7.0, 1.2, 1.0), (11.0, 1.0, 4.5), (17.0, 0.7, 2.0)].map(|(z, w, h)| ring(z, w, h, 8.6)),
        back,
    );
    let flat = |side: f32, y: f32, at: &[(f32, f32)]| -> Vec<Vec3> {
        at.iter().map(|&(x, z)| v(side * x, y, z)).collect()
    };
    let mut flukes = Model::default();
    for side in [-1.0, 1.0] {
        let at = [
            (0.0, -3.0),
            (8.0, 0.0),
            (20.0, 9.0),
            (24.0, 15.0),
            (12.0, 12.0),
            (0.0, 9.0),
        ];
        flukes.loft(&[flat(side, 1.4, &at), flat(side, 3.2, &at)], back);
    }
    let fin = |side: f32| {
        let mut m = Model::default();
        let at = [
            (-2.0, -5.0),
            (12.0, -2.0),
            (30.0, 8.0),
            (37.0, 15.0),
            (22.0, 13.0),
            (-2.0, 6.0),
        ];
        m.loft(&[flat(side, 0.0, &at), flat(side, 1.8, &at)], back);
        m.loft(&[flat(side, -1.2, &at), flat(side, 0.0, &at)], belly);
        m
    };
    [body, loin, flukes, fin(1.0), fin(-1.0)]
}

impl Whales {
    /// Their parts, to be drawn as figures' parts from `first` on.
    pub fn new(first: usize) -> (Self, Vec<SectionMesh>) {
        let whales = Self {
            first,
            ..Self::default()
        };
        (whales, parts().map(|m| m.0).into())
    }

    pub fn clear(&mut self) {
        self.now.clear();
    }

    /// Where those are that somebody at `eye` may see, the world's clock
    /// being at `secs`.
    pub fn step(&mut self, seed: u64, eye: DVec3, secs: f64) {
        self.now.clear();
        let was = std::mem::replace(&mut self.secs, secs);
        if eye.y < SKY_NEAR - BELOW {
            return;
        }
        for w in realms::whales(seed, (eye.x, eye.z), SEEN) {
            let at = w.at(secs);
            if at.at.distance(eye) < SEEN {
                // Each in its own time, by the world's clock. (Not all at
                // once when that's set.)
                let own = (w.middle.x + w.middle.z).rem_euclid(SINGS);
                let song = |secs: f64| ((secs + own) / SINGS).floor();
                if song(secs) != song(was) && (0.0..1.0).contains(&(secs - was)) {
                    self.heard.push(at.at);
                }
                self.now.push((w, at));
            }
        }
    }

    /// Where songs have begun since last asked.
    pub fn take_songs(&mut self) -> Vec<DVec3> {
        std::mem::take(&mut self.heard)
    }

    /// Their parts, to be drawn.
    pub fn placed(&self) -> impl Iterator<Item = Placed> {
        self.now.iter().flat_map(move |(w, s)| {
            let calf = w.calf.then(|| {
                // By its mother's side, a little under her and behind.
                let side = s.ahead.cross(DVec3::Y).normalize_or(DVec3::X);
                let bob = 40.0 * (self.secs * 0.23).sin();
                let at = s.at + side * 260.0 - s.ahead * 130.0 + DVec3::Y * (bob - 60.0);
                self.one(Swims { at, ..*s }, CALF, 0.37)
            });
            (self.one(*s, 1.0, 0.0).into_iter()).chain(calf.into_iter().flatten())
        })
    }

    /// One `size` large, its strokes `off` (turns) from the clock's.
    fn one(&self, s: Swims, size: f64, off: f64) -> [Placed; PARTS] {
        let x = DQuat::from_rotation_x;
        let stroke = |late: f64| {
            // (Little ones have to hurry.)
            let every = STROKE * size.sqrt();
            ((self.secs / every + off - late).fract() * TAU).sin()
        };
        let level = DQuat::from_rotation_y((-s.ahead.x).atan2(-s.ahead.z))
            * x(s.ahead.y.clamp(-1.0, 1.0).asin());
        let body = level * x(0.05 * stroke(0.0));
        let loin = body * x(0.17 * stroke(0.16));
        let flukes = loin * x(0.32 * stroke(0.32));
        let k = SIZE * size;
        let from = |at: DVec3, rot: DQuat, z: f32| at + rot * DVec3::new(0.0, 0.0, z as f64) * k;
        let hip = from(s.at, body, LOIN);
        let fin = |side: f64| {
            let joint = s.at + body * (FINS.as_dvec3() * DVec3::new(side, 1.0, 1.0)) * k;
            let down = 0.28 - 0.2 * stroke(0.4);
            (joint, body * DQuat::from_rotation_z(-side * down))
        };
        let (right, left) = (fin(1.0), fin(-1.0));
        let all = [
            (s.at, body),
            (hip, loin),
            (from(hip, loin, FLUKES), flukes),
            right,
            left,
        ];
        let mut n = self.first;
        all.map(|(at, rot)| {
            n += 1;
            // Meshed about their joints, in the middle of the mesh.
            (n - 1, at - rot * DVec3::splat(MIDDLE_AT) * k, k as f32, rot)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whale_is_drawn_whole_with_its_calf() {
        let (mut whales, meshes) = Whales::new(7);
        assert_eq!(meshes.len(), PARTS);
        assert!(meshes.iter().map(|m| m.free.len()).sum::<usize>() < 1500);
        // Somewhere up there is one with a calf.
        let high = SKY_NEAR + 8000.0;
        let found = (0..40).any(|k| {
            whales.step(55, DVec3::new(k as f64 * 13_000.0, high, 0.0), 900.0);
            whales.now.iter().any(|w| w.0.calf)
        });
        assert!(found);
        let many = whales.now.len() + whales.now.iter().filter(|w| w.0.calf).count();
        let drawn: Vec<Placed> = whales.placed().collect();
        assert_eq!(drawn.len(), many * PARTS);
        assert!(drawn.iter().all(|p| (7..7 + PARTS).contains(&p.0)));
    }

    #[test]
    fn a_whale_sings_now_and_then() {
        let (mut whales, _) = Whales::new(0);
        let high = SKY_NEAR + 8000.0;
        let near = (0..40).map(|k| DVec3::new(k as f64 * 13_000.0, high, 0.0));
        let eye = (near.into_iter())
            .find(|&eye| {
                whales.step(55, eye, 900.0);
                !whales.now.is_empty()
            })
            .expect("a whale");
        whales.take_songs();
        let mut songs = 0;
        for k in 0..(SINGS * 10.0) as usize {
            whales.step(55, eye, 900.0 + 0.1 * k as f64);
            songs += whales.take_songs().len();
        }
        assert!((1..12).contains(&songs), "{songs}");
    }

    #[test]
    fn whales_are_only_up_there() {
        let (mut whales, _) = Whales::new(0);
        whales.step(55, DVec3::ZERO, 10.0);
        assert_eq!(whales.placed().count(), 0);
    }
}
