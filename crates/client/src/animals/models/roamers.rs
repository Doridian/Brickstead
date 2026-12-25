//! The foes of the land: what stands about there anyway, a bush, a
//! scarecrow, a snowman, a hill of boulders, but with eyes in it.

use std::f32::consts::TAU;

use super::foes::bar;
use super::*;

/// The middle of a bramble, and how far round that it is.
const BUSH: f32 = 17.0;
const ROUND: f32 = 14.8;

/// Thorny twigs wound into a ball, or dry weeds, with something in it.
pub fn bramble(look: u8) -> Shape {
    let dry = look == 1;
    let twigs = if dry {
        [c::DARK_TAN, c::TAN, c::BROWN]
    } else {
        [c::BARK, c::DARK_GREEN, c::BARK_DARK]
    };
    let mut b = Model::default();
    let dark = if dry { c::BROWN } else { c::BARK_DARK };
    b.cube(Vec3::ZERO, Vec3::splat(6.5), dark);
    // Round and round, each loop another way.
    for k in 0..8 {
        let turn = k as f32 * 0.79;
        let tip = 0.35 + 0.33 * (k % 4) as f32;
        let (u, w) = (
            v(turn.cos(), 0.0, turn.sin()),
            v(-turn.sin() * tip.cos(), tip.sin(), turn.cos() * tip.cos()),
        );
        let r = ROUND - 0.9 * (k % 3) as f32;
        let path: Vec<Vec3> = (0..=10)
            .map(|j| {
                let (s, co) = (j as f32 / 10.0 * TAU).sin_cos();
                (u * co + w * s) * r
            })
            .collect();
        bar(&mut b, &path, if dry { 0.8 } else { 1.05 }, twigs[k % 3]);
    }
    // Thorns and leaves, all round but where it looks from.
    for k in 0..22 {
        let up = 1.0 - 2.0 * (k as f32 + 0.5) / 22.0;
        let (s, co) = (k as f32 * 2.4).sin_cos();
        let flat = (1.0 - up * up).sqrt();
        let out = v(flat * co, up, flat * s);
        if out.z < -0.75 {
            continue;
        }
        match k % 3 {
            0 => b.cone(out * 13.0, out * 17.6, 1.2, twigs[0]),
            _ if dry => bar(&mut b, &[out * 8.0, out * 15.5], 0.6, c::TAN),
            1 => b.cube(out * 12.4, Vec3::splat(2.6), c::LEAF_DARK),
            _ if k % 4 == 2 => b.cube(out * 13.6, Vec3::splat(1.5), c::RED),
            _ => b.cube(out * 12.8, Vec3::splat(2.3), c::LEAF),
        }
    }
    for x in [-3.3, 3.3] {
        b.cube(v(x, 1.6, -7.6), v(1.5, 1.9, 1.8), c::FLAME);
    }
    Shape {
        gait: Gait::Ball,
        parts: vec![(Role::Body, DVec3::Y * BUSH as f64, b)],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: BUSH as f64,
        top: 35.0,
    }
}

/// On its pole, a sack for a head, its rake in one hand.
pub fn scarecrow() -> Shape {
    let mut b = Model::default();
    b.block(
        0.0,
        &[
            (0.0, 7.6, 5.4, 2.0, 0.0),
            (6.0, 6.4, 4.6, 1.8, 0.0),
            (20.0, 7.4, 4.8, 1.8, 0.0),
            (24.0, 5.0, 3.6, 1.6, 0.0),
        ],
        c::DARK_BLUE,
    );
    b.block(
        0.0,
        &[(6.0, 6.8, 5.0, 1.8, 0.0), (8.0, 6.9, 5.0, 1.8, 0.0)],
        c::DARK_TAN,
    );
    b.cube(v(-3.0, 13.5, -4.9), v(2.0, 2.2, 0.6), c::DARK_RED);
    b.cube(v(3.6, 4.0, -5.2), v(1.6, 1.6, 0.6), c::ORANGE);
    // Straw, out of it below.
    for (x, z) in [(-5.0, 2.0), (-1.5, -3.6), (2.5, 3.4), (5.4, -1.6)] {
        b.cone(v(x, 2.0, z), v(1.3 * x, -1.0, 1.4 * z), 1.4, c::YELLOW);
    }

    let mut h = Model::default();
    h.turned(
        0.0,
        &[
            (-3.0, 2.6),
            (-0.6, 4.4),
            (4.0, 5.8),
            (9.0, 5.4),
            (11.0, 4.2),
        ],
        c::TAN,
    );
    h.turned(0.0, &[(-1.6, 3.9), (-0.4, 4.7)], c::DARK_TAN);
    for x in [-2.3, 2.3] {
        h.cube(v(x, 5.4, -5.3), v(1.2, 1.2, 0.8), c::FLAME);
    }
    // A mouth sewn up.
    h.cube(v(0.0, 1.8, -5.3), v(3.0, 0.45, 0.6), c::BLACK);
    for x in [-2.0, 0.0, 2.0] {
        h.cube(v(x, 1.8, -5.5), v(0.4, 1.2, 0.5), c::BLACK);
    }
    h.turned(0.0, &[(9.6, 10.4), (10.8, 10.4)], c::BROWN);
    h.turned(0.0, &[(10.8, 6.0), (12.2, 5.8)], c::DARK_RED);
    let hat = [(v(0.0, 12.2, 0.0), 5.4), (v(0.0, 18.0, 1.6), 1.6)];
    h.tube(&hat, c::BROWN);

    let mut pole = Model::default();
    pole.tube(
        &[(v(0.0, -22.0, 0.0), 1.5), (v(0.0, 2.0, 0.0), 1.5)],
        c::BARK,
    );

    let mut parts = vec![
        (Role::Body, DVec3::Y * 22.0, b),
        (Role::Head, DVec3::Y * 48.0, h),
        (Role::Leg(2), DVec3::Y * 22.0, pole),
    ];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut arm = Model::default();
        arm.tube(
            &[
                (v(-2.0 * side, 0.0, 0.0), 2.4),
                (v(12.0 * side, 0.0, 0.0), 2.9),
            ],
            c::DARK_BLUE,
        );
        arm.cone(
            v(11.0 * side, 0.0, 0.0),
            v(18.0 * side, -0.6, 0.0),
            2.2,
            c::YELLOW,
        );
        if right {
            let x = 15.4;
            bar(&mut arm, &[v(x, -20.0, 0.0), v(x, 17.0, 0.0)], 0.8, c::BARK);
            arm.cube(v(x, 17.0, 0.0), v(4.6, 0.9, 0.9), c::METAL);
            for k in -2..=2 {
                let x = x + 2.0 * k as f32;
                arm.cone(v(x, 17.0, 0.0), v(x, 16.0, -5.6), 0.8, c::METAL);
            }
        }
        let at = DVec3::new(6.0 * side as f64, 42.0, 0.0);
        parts.push((Role::Claw(right), at, arm));
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 22.0,
        top: 67.0,
    }
}

/// As children build them, but nobody has.
pub fn snowman() -> Shape {
    let mut b = Model::default();
    let low = [
        (0.0, 11.0),
        (4.0, 15.6),
        (11.0, 17.4),
        (18.0, 15.6),
        (23.0, 11.0),
    ];
    b.turned(0.0, &low, c::SNOW);
    let high = [
        (21.0, 10.6),
        (25.0, 12.8),
        (31.0, 13.4),
        (37.0, 11.4),
        (41.0, 8.0),
    ];
    b.turned(0.0, &high, c::WHITE);
    for (y, z) in [(26.0, -13.0), (31.0, -13.4), (36.0, -11.8)] {
        b.cube(v(0.0, y, z), v(1.3, 1.3, 0.8), c::BLACK);
    }
    b.turned(0.0, &[(39.4, 9.4), (42.6, 9.2)], c::DARK_RED);
    b.cube(v(4.5, 35.0, -11.6), v(2.0, 5.0, 0.9), c::DARK_RED);

    let mut h = Model::default();
    let ball = [
        (-1.0, 6.0),
        (2.5, 9.2),
        (7.0, 9.8),
        (11.5, 8.0),
        (14.0, 5.6),
    ];
    h.turned(0.0, &ball, c::WHITE);
    h.cone(v(0.0, 5.6, -8.6), v(0.0, 4.8, -17.0), 1.8, c::ORANGE);
    for side in [-1.0, 1.0] {
        h.cube(v(3.4 * side, 8.2, -9.0), v(1.3, 1.4, 0.8), c::BLACK);
        // Frowning.
        let brow = [v(1.4 * side, 9.8, -9.6), v(5.6 * side, 12.4, -8.0)];
        bar(&mut h, &brow, 0.75, c::BLACK);
        h.cube(v(2.4 * side, 2.6, -8.9), v(0.9, 0.9, 0.7), c::BLACK);
    }
    h.cube(v(0.0, 3.2, -9.2), v(0.9, 0.9, 0.7), c::BLACK);
    h.turned(0.0, &[(12.4, 9.8), (13.6, 9.8)], c::BLACK);
    h.turned(0.0, &[(13.6, 6.6), (22.0, 6.9)], c::BLACK);
    h.turned(0.0, &[(13.7, 7.0), (15.8, 7.0)], c::DARK_RED);

    let mut parts = vec![
        (Role::Body, DVec3::ZERO, b),
        (Role::Head, DVec3::Y * 42.0, h),
    ];
    for k in 0..2u8 {
        let side = if k == 0 { 1.0 } else { -1.0 };
        let mut arm = Model::default();
        let path = [
            v(-2.0 * side, 1.0, 0.0),
            v(5.0 * side, -6.0, -2.0),
            v(7.0 * side, -13.0, -6.0),
        ];
        bar(&mut arm, &path, 1.1, c::BARK);
        for to in [
            v(4.6, -17.0, -6.0),
            v(8.4, -17.4, -8.0),
            v(7.6, -14.0, -11.0),
        ] {
            let to = v(side * to.x, to.y, to.z);
            bar(&mut arm, &[path[2], to], 0.7, c::BARK);
        }
        let at = DVec3::new(11.0 * side as f64, 33.0, 0.0);
        parts.push((Role::Leg(k), at, arm));
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 14.0,
        top: 66.0,
    }
}

/// What a colossus is made of: its rock, dark and light, what lies on it,
/// and what it lives by.
struct Stone {
    rock: Colour,
    dark: Colour,
    light: Colour,
    cover: Colour,
    heart: Colour,
}

const STONES: [Stone; 3] = [
    Stone {
        rock: c::ROCK,
        dark: c::DARK_GREY,
        light: c::ROCK_LIGHT,
        cover: c::TURF,
        heart: c::CRYSTAL_EMERALD,
    },
    Stone {
        rock: c::SANDSTONE,
        dark: c::DARK_TAN,
        light: c::TAN,
        cover: c::RED_SAND,
        heart: c::CRYSTAL_AMBER,
    },
    Stone {
        rock: c::LIGHT_GREY,
        dark: c::DARK_GREY,
        light: c::ICE,
        cover: c::SNOW,
        heart: c::CRYSTAL_BLUE,
    },
];

/// Boulders on boulders, with what has grown on them; in its chest, behind
/// two slabs, its heart.
pub fn colossus(look: u8) -> Shape {
    let s = &STONES[look as usize % 3];
    let mut b = Model::default();
    b.block(
        0.0,
        &[
            (-38.0, 20.0, 17.0, 6.0, 0.0),
            (-22.0, 27.0, 22.0, 8.0, 0.0),
            (6.0, 34.0, 26.0, 10.0, 0.0),
            (24.0, 33.0, 25.0, 10.0, 2.0),
            (33.0, 24.0, 18.0, 8.0, 2.0),
        ],
        s.rock,
    );
    b.cube(v(0.0, 8.0, 24.0), v(20.0, 17.0, 15.0), s.dark);
    b.cube(v(-22.0, -14.0, 8.0), v(9.0, 10.0, 12.0), s.light);
    b.cube(v(20.0, -20.0, 12.0), v(9.0, 9.0, 10.0), s.dark);
    // Its shoulders, and what's settled there.
    for side in [-1.0, 1.0] {
        b.cube(v(30.0 * side, 24.0, 0.0), v(13.0, 11.0, 15.0), s.dark);
        b.cube(v(30.0 * side, 36.0, 0.0), v(12.0, 2.6, 14.0), s.cover);
    }
    b.cube(v(0.0, 34.0, 4.0), v(20.0, 2.6, 15.0), s.cover);
    b.cube(v(0.0, 26.4, 26.0), v(16.0, 2.4, 11.0), s.cover);
    b.studs(&[(3.0, 38.4)], 27.0, 5.0, s.cover);
    b.cube(v(0.0, -2.0, -23.0), v(12.0, 13.0, 5.0), s.heart);

    let mut h = Model::default();
    h.cube(v(0.0, 4.0, -4.0), v(13.0, 11.0, 13.0), s.rock);
    h.cube(v(0.0, -7.0, -6.0), v(11.0, 4.0, 14.0), s.dark);
    h.cube(v(0.0, 11.0, -14.0), v(12.0, 3.0, 5.0), s.light);
    h.cube(v(0.0, 16.0, -2.0), v(12.0, 2.2, 12.0), s.cover);
    for x in [-5.6, 5.6] {
        h.cube(v(x, 4.6, -16.8), v(2.6, 2.4, 1.2), s.heart);
    }

    let mut parts = vec![
        (Role::Body, DVec3::Y * 88.0, b),
        (Role::Head, DVec3::new(0.0, 114.0, -30.0), h),
        (Role::Tail, DVec3::new(-8.0, 122.0, 10.0), grown_on(look)),
    ];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut slab = Model::default();
        slab.cube(v(-7.2 * side, 0.0, -1.0), v(7.4, 15.0, 2.6), s.light);
        slab.cube(v(-5.0 * side, 3.0, -3.8), v(3.4, 6.0, 1.4), s.rock);
        let at = DVec3::new(14.6 * side as f64, 86.0, -28.0);
        parts.push((Role::Claw(right), at, slab));
    }
    for k in 0..4u8 {
        let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
        let mut m = Model::default();
        if k < 2 {
            m.cube(v(0.0, -12.0, 0.0), v(8.0, 17.0, 9.0), s.rock);
            m.cube(v(0.0, -31.0, -1.0), v(6.4, 6.0, 7.0), s.dark);
            m.cube(v(0.0, -48.0, -3.0), v(10.0, 13.5, 12.0), s.light);
            m.cube(v(0.0, -47.0, -15.0), v(8.0, 5.0, 2.0), s.dark);
            let at = DVec3::new(38.0 * side, 108.0, -6.0);
            parts.push((Role::Leg(k), at, m));
        } else {
            m.cube(v(0.0, -10.0, 0.0), v(11.0, 15.0, 12.0), s.dark);
            m.cube(v(0.0, -28.0, 0.0), v(9.0, 7.0, 10.0), s.rock);
            m.block(
                0.0,
                &[
                    (-50.0, 14.0, 13.0, 4.0, 2.0),
                    (-40.0, 13.0, 13.0, 4.0, 2.0),
                    (-33.0, 10.0, 11.0, 3.0, 0.0),
                ],
                s.light,
            );
            let at = DVec3::new(19.0 * side, 50.0, 4.0);
            parts.push((Role::Leg(k), at, m));
        }
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (-6.0, 8.0),
        leg: 50.0,
        top: 152.0,
    }
}

/// On its back: a tree, a cactus, or spikes of ice.
fn grown_on(look: u8) -> Model {
    let mut m = Model::default();
    match look {
        0 => {
            m.tube(
                &[(v(0.0, -3.0, 0.0), 4.0), (v(1.0, 18.0, 0.0), 3.0)],
                c::BARK,
            );
            m.cube(v(0.0, 24.0, 0.0), v(17.0, 8.0, 16.0), c::LEAF);
            m.cube(v(-6.0, 34.0, 3.0), v(12.0, 6.0, 11.0), c::LEAF_DARK);
            m.cube(v(6.0, 39.0, -2.0), v(8.0, 5.0, 8.0), c::LEAF_LIGHT);
            m.studs(&[(3.0, 41.0)], 0.0, 3.4, c::LEAF_DARK);
        }
        1 => {
            m.tube(
                &[(v(0.0, -3.0, 0.0), 4.4), (v(0.0, 32.0, 0.0), 4.0)],
                c::CACTUS,
            );
            for (side, up) in [(-1.0, 12.0), (1.0, 17.0)] {
                let path = [
                    (v(0.0, up, 0.0), 2.8),
                    (v(10.0 * side, up + 1.0, 0.0), 2.8),
                    (v(11.0 * side, up + 12.0, 0.0), 2.6),
                ];
                m.tube(&path, c::CACTUS);
            }
            m.cube(v(0.0, 33.0, 0.0), v(2.4, 1.6, 2.4), c::MAGENTA);
        }
        _ => {
            for (x, z, up, r) in [
                (0.0, 0.0, 38.0, 7.0),
                (-11.0, 4.0, 24.0, 5.0),
                (10.0, 5.0, 28.0, 5.4),
                (3.0, -9.0, 20.0, 4.4),
            ] {
                m.cone(v(x, -3.0, z), v(1.25 * x, up, 1.25 * z), r, c::ICE);
            }
        }
    }
    m
}

/// What they throw: a snowball, and a boulder; about their middles.
pub fn bolts() -> [Model; 2] {
    let mut ball = Model::default();
    let rings = [(-4.4, 2.4), (-2.0, 4.6), (2.0, 4.6), (4.4, 2.4)];
    ball.turned(0.0, &rings, c::SNOW);
    let mut boulder = Model::default();
    boulder.cube(Vec3::ZERO, v(17.0, 15.0, 16.0), c::ROCK);
    boulder.cube(v(6.0, 6.0, 5.0), v(13.0, 13.0, 13.0), c::DARK_GREY);
    boulder.cube(v(-7.0, -4.0, -6.0), v(13.0, 12.0, 13.0), c::ROCK_LIGHT);
    boulder.cube(v(0.0, 15.0, 0.0), v(10.0, 2.0, 10.0), c::TURF);
    [ball, boulder]
}
