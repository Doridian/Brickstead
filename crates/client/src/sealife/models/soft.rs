//! Jellyfish, and those that live on the bottom.

use std::f32::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::shape::Colour;
use glam::{DVec3, Vec3};

use super::{Shape, blade};
use crate::animals::models::{Build, v};
use crate::avatar::Model;

/// How many arms an octopus has, in how many pieces.
pub const ARMS: usize = 8;
pub const PIECES: usize = 2;
/// How long the first piece of one is.
pub const ARM: f64 = 13.0;

/// A jellyfish: its bell, and what hangs from it.
pub(super) fn jelly(look: usize, lit: bool) -> Shape {
    let (bell, rim, arms) = match (look, lit) {
        (0, false) => (c::PINK, c::MAGENTA, c::PINK),
        (0, true) => (c::CRYSTAL_PINK, c::CRYSTAL_AMETHYST, c::CRYSTAL_PINK),
        (1, false) => (c::WHITE, c::MEDIUM_BLUE, c::WHITE),
        (1, true) => (c::CRYSTAL_BLUE, c::CRYSTAL_SAPPHIRE, c::CRYSTAL_BLUE),
        (_, false) => (c::CREAM, c::ORANGE, c::YELLOW),
        (_, true) => (c::CRYSTAL_CLEAR, c::CRYSTAL_AMBER, c::CRYSTAL_AMBER),
    };
    let mut b = Model::default();
    let levels = [
        (-3.4, 11.6),
        (-1.0, 12.0),
        (3.4, 10.4),
        (6.8, 7.0),
        (8.6, 3.0),
    ];
    b.turned(0.0, &levels, bell);
    // (Hollow underneath, as far as one sees.)
    b.turned(0.0, &[(-4.4, 10.2), (-3.2, 11.0)], rim);
    b.turned(0.0, &[(-4.7, 8.4), (-4.2, 8.4)], c::DARK_GREY);
    for k in 0..4 {
        let (s, c_) = (k as f32 / 4.0 * TAU).sin_cos();
        b.cube(v(4.6 * c_, 7.6, 4.6 * s), v(1.5, 0.7, 1.5), rim);
    }
    let mut t = Model::default();
    for k in 0..8 {
        let (s, c_) = ((k as f32 + 0.5) / 8.0 * TAU).sin_cos();
        let long = 22.0 + 7.0 * ((k * 5) % 3) as f32;
        let to = |out: f32, y: f32| v(out * c_, y, out * s);
        t.tube(
            &[
                (to(9.4, 0.5), 0.55),
                (to(10.2, -0.35 * long), 0.5),
                (to(8.6, -0.7 * long), 0.4),
                (to(9.6, -long), 0.2),
            ],
            rim,
        );
    }
    // Its arms, in frills.
    for k in 0..4 {
        let (s, c_) = (k as f32 / 4.0 * TAU).sin_cos();
        let to = |out: f32, y: f32| v(out * c_, y, out * s);
        t.tube(
            &[
                (to(2.6, 0.5), 1.7),
                (to(3.6, -6.0), 1.2),
                (to(2.2, -11.0), 1.6),
                (to(3.4, -16.5), 0.9),
                (to(2.6, -21.0), 0.4),
            ],
            arms,
        );
    }
    Shape {
        parts: vec![(DVec3::ZERO, b), (DVec3::new(0.0, -4.0, 0.0), t)],
        size: [1.0, 0.75, 1.25][look],
    }
}

/// Its head; then each arm's pieces, all right arms being as the left.
pub(super) fn octopus(skin: Colour, pale: Colour) -> Shape {
    let mut b = Model::default();
    b.turned(
        0.0,
        &[
            (2.0, 5.0),
            (4.0, 6.6),
            (8.0, 5.6),
            (10.0, 6.4),
            (15.0, 8.0),
            (20.0, 6.6),
            (22.6, 3.4),
        ],
        skin,
    );
    b.eyes(v(4.6, 9.4, -4.4), 1.7);
    for (x, y, z) in [(3.6, 21.0, 2.0), (-2.0, 22.2, -1.0), (0.6, 19.6, 6.0)] {
        b.cube(v(x, y, z), v(1.3, 0.8, 1.3), pale);
    }
    let mut parts = vec![(DVec3::ZERO, b)];
    for k in 0..ARMS {
        let turn = (k as f64 + 0.5) / ARMS as f64 * std::f64::consts::TAU;
        let joint = DVec3::new(4.4 * turn.sin(), 3.4, 4.4 * turn.cos());
        // (Each pointing the way it goes, +Z of its own.)
        let mut m = Model::default();
        m.tube(
            &[
                (v(0.0, 0.0, -1.0), 2.5),
                (v(0.0, 0.6, 6.0), 2.2),
                (v(0.0, 0.0, ARM as f32), 1.6),
            ],
            skin,
        );
        for z in [4.0, 7.0, 10.0] {
            m.cube(v(0.0, -1.5, z), v(0.9, 0.6, 0.9), pale);
        }
        parts.push((joint, m));
        let mut m = Model::default();
        m.tube(
            &[
                (v(0.0, 0.0, -0.4), 1.6),
                (v(1.0, 0.2, 5.0), 1.2),
                (v(3.6, 0.6, 9.4), 0.8),
                (v(7.2, 1.2, 10.0), 0.35),
            ],
            skin,
        );
        for (x, z) in [(0.8, 3.4), (2.0, 6.8)] {
            m.cube(v(x, -0.7, z), v(0.6, 0.5, 0.6), pale);
        }
        parts.push((DVec3::ZERO, m));
    }
    Shape { parts, size: 0.8 }
}

/// Upright, its tail curled: its body, and the fin on its back.
pub(super) fn seahorse() -> Shape {
    let (skin, pale) = (c::YELLOW, c::CREAM);
    let mut b = Model::default();
    let part = |m: &mut Model, at: &[(f32, f32, f32)]| {
        let path: Vec<_> = at.iter().map(|&(y, z, r)| (v(0.0, y, z), r)).collect();
        m.tube(&path, skin);
    };
    // Neck, belly and tail, curling forward.
    part(
        &mut b,
        &[
            (12.0, -1.6, 2.0),
            (9.0, 1.0, 2.6),
            (4.0, 0.0, 4.2),
            (-1.0, 0.4, 3.6),
            (-5.5, 1.6, 2.2),
        ],
    );
    part(
        &mut b,
        &[
            (-5.0, 1.5, 2.2),
            (-10.0, 1.8, 1.6),
            (-14.0, -0.4, 1.3),
            (-15.0, -4.0, 1.1),
            (-12.4, -6.0, 0.9),
        ],
    );
    part(
        &mut b,
        &[(-12.6, -6.0, 0.9), (-10.2, -4.4, 0.7), (-11.0, -2.6, 0.4)],
    );
    for (y, r) in [(7.0, 3.3), (4.0, 4.0), (1.0, 3.6), (-2.0, 2.8)] {
        b.cube(v(0.0, y, -r + 0.2), v(1.7, 0.7, 1.0), pale);
        b.cube(v(0.0, y + 0.6, r + 0.7), v(0.6, 0.6, 0.8), c::ORANGE);
    }
    // Its head, looking down its snout, and its crown.
    b.hull(
        0.0,
        &[
            (-5.0, 2.0, 2.0, 13.6, 0.9),
            (-1.5, 2.8, 2.9, 14.0, 1.3),
            (1.8, 1.8, 2.0, 13.6, 0.9),
        ],
        skin,
    );
    b.tube(
        &[
            (v(0.0, 13.2, -4.0), 1.2),
            (v(0.0, 12.0, -9.4), 0.9),
            (v(0.0, 11.8, -10.6), 1.2),
        ],
        skin,
    );
    b.eyes(v(2.4, 14.4, -2.6), 1.0);
    for (z, y) in [(-1.6, 19.4), (0.4, 19.8), (2.4, 18.6)] {
        b.cone(v(0.0, 16.0, z), v(0.0, y, z + 0.6), 0.8, c::ORANGE);
    }
    let mut f = Model::default();
    blade(
        &mut f,
        0.0,
        0.3,
        &[(0.0, -2.6), (4.4, -3.4), (5.4, 0.0), (4.4, 3.0), (0.0, 2.4)],
        c::ORANGE,
    );
    Shape {
        parts: vec![(DVec3::ZERO, b), (DVec3::new(0.0, 3.6, 3.8), f)],
        size: 0.62,
    }
}

/// A garden eel, as it stands out of the sand: that's at 0, and most of it's
/// under that.
pub(super) fn eel() -> Shape {
    let mut b = Model::default();
    let path = [
        (v(0.0, -30.0, 0.0), 1.5),
        (v(0.0, 0.0, 0.0), 1.6),
        (v(0.0, 13.0, 1.6), 1.6),
        (v(0.0, 22.0, 1.4), 1.6),
        (v(0.0, 27.0, -1.0), 1.7),
        (v(0.0, 28.6, -3.4), 1.8),
        (v(0.0, 28.2, -6.6), 0.9),
    ];
    b.tube(&path, c::WHITE);
    for y in [3.0, 9.0, 15.0, 21.0f32] {
        let z = 0.13 * y.min(13.0);
        b.cube(v(0.0, y, z), v(1.75, 1.1, 1.75), c::ORANGE);
    }
    b.eyes(v(1.5, 29.2, -4.2), 0.75);
    Shape {
        parts: vec![(DVec3::ZERO, b)],
        size: 0.6,
    }
}

pub(super) fn starfish(skin: Colour, knobs: Colour) -> Shape {
    let mut b = Model::default();
    b.turned(0.0, &[(0.0, 5.0), (2.2, 4.8), (3.6, 2.8)], skin);
    b.studs(&[(0.0, 3.6)], 0.0, 1.7, knobs);
    for k in 0..5 {
        let (s, c_) = (k as f32 / 5.0 * TAU).sin_cos();
        let to = |out: f32, y: f32| v(out * s, y, -out * c_);
        b.tube(
            &[
                (to(2.0, 1.3), 2.4),
                (to(8.0, 1.0), 1.8),
                (to(14.0, 0.7), 0.7),
            ],
            skin,
        );
        for out in [6.0, 9.4] {
            b.cube(to(out, 2.7 - 0.07 * out), Vec3::splat(0.75), knobs);
        }
    }
    Shape {
        parts: vec![(DVec3::ZERO, b)],
        size: 0.75,
    }
}

/// Its shell; its legs, right and left; its claws, right and left.
pub(super) fn crab(look: usize) -> Shape {
    let (shell, under) = [(c::ORANGE, c::CREAM), (c::BLUE, c::MEDIUM_BLUE)][look];
    let mut b = Model::default();
    b.block(
        0.0,
        &[
            (3.0, 7.0, 5.0, 2.0, 0.0),
            (5.0, 10.0, 6.8, 2.6, 0.0),
            (7.8, 9.2, 6.0, 2.6, 0.0),
            (9.4, 6.4, 4.0, 2.0, -0.2),
        ],
        shell,
    );
    b.block(
        0.0,
        &[(2.2, 6.0, 4.2, 1.6, 0.0), (4.4, 8.8, 6.3, 2.2, 0.3)],
        under,
    );
    b.studs(&[(0.4, 9.6)], 3.2, 1.9, shell);
    for side in [-1.0, 1.0] {
        b.tube(
            &[
                (v(side * 2.6, 7.6, -5.0), 0.7),
                (v(side * 3.0, 10.4, -6.2), 0.7),
            ],
            under,
        );
    }
    b.eyes(v(3.0, 11.2, -6.4), 1.3);
    let mut parts = vec![(DVec3::ZERO, b)];
    for side in [1.0, -1.0] {
        let mut m = Model::default();
        for z in [-3.0f32, 0.0, 3.0] {
            let out = z * 0.5;
            m.tube(
                &[
                    (v(0.0, 0.0, z), 1.0),
                    (v(side * 5.0, 2.6, z + out), 1.0),
                    (v(side * 8.8, -4.2, z + 1.8 * out), 0.45),
                ],
                shell,
            );
        }
        parts.push((DVec3::new(side as f64 * 7.4, 4.6, 1.4), m));
    }
    for side in [1.0f32, -1.0] {
        let mut m = Model::default();
        let to = |x: f32, y: f32, z: f32| v(side * x, y, z);
        m.tube(
            &[
                (to(0.0, 0.0, 0.0), 1.3),
                (to(3.6, 0.6, -2.4), 1.3),
                (to(3.0, 0.6, -5.4), 1.6),
            ],
            shell,
        );
        m.tube(
            &[
                (to(3.0, 0.6, -5.2), 2.4),
                (to(2.6, 1.0, -8.6), 2.9),
                (to(0.9, 2.0, -12.6), 0.7),
            ],
            shell,
        );
        m.tube(
            &[
                (to(4.0, 0.0, -7.6), 1.2),
                (to(4.4, -0.2, -10.6), 1.1),
                (to(2.8, 0.0, -12.8), 0.4),
            ],
            under,
        );
        parts.push((DVec3::new(side as f64 * 7.0, 5.4, -4.8), m));
    }
    Shape { parts, size: 0.6 }
}
