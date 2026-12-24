//! Those of the islands in the sky: unicorns, fairies and moths. Each has a
//! second look, `lit`, for after dusk, when some of it glows.

use super::others::plate;
use super::*;

/// Hips and shoulders of a fairy, up from its feet (as modelled).
const HIPS: f32 = 15.0;
const SHOULDERS: f32 = 27.0;

pub(super) fn unicorn(look: u8, lit: bool) -> Shape {
    let (coat, muzzle, hair, streak, horn, hoof) = match look {
        1 => (
            c::CREAM,
            c::TAN,
            c::GOLD,
            c::YELLOW,
            c::CRYSTAL_AMBER,
            c::GOLD,
        ),
        2 => (
            c::LAVENDER,
            c::PURPLE,
            c::DARK_BLUE,
            c::MEDIUM_BLUE,
            c::CRYSTAL_SAPPHIRE,
            c::LIGHT_GREY,
        ),
        _ => (
            c::WHITE,
            c::PINK,
            c::PINK,
            c::LAVENDER,
            c::CRYSTAL_PINK,
            c::GOLD,
        ),
    };
    let (horn, hoof, streak) = if lit {
        (horn, horn, horn)
    } else {
        (c::GOLD, hoof, streak)
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-19.0, 4.6, 5.4, 35.0, 2.0),
            (-15.0, 7.0, 8.2, 33.8, 2.8),
            (-5.0, 7.4, 8.0, 32.8, 2.8),
            (6.0, 7.0, 7.4, 33.4, 2.8),
            (14.0, 7.0, 7.6, 34.2, 2.8),
            (19.0, 4.8, 5.4, 34.2, 2.0),
        ],
        coat,
    );
    b.studs(&[(-7.0, 41.1), (1.0, 41.0), (9.0, 41.3)], 0.0, 2.4, coat);
    // Neck and head in one, forward and up.
    let mut h = Model::default();
    let ring = |y: f32, w: f32, d: f32, z: f32| (y, w, d, 0.35 * w, -z);
    h.block(
        0.0,
        &[
            ring(-6.0, 4.8, 6.4, 1.5),
            ring(3.0, 4.2, 5.4, -2.0),
            ring(11.0, 3.4, 4.2, -5.6),
            ring(17.0, 3.1, 3.6, -7.4),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[
            (-3.0, 3.3, 3.6, 18.6, 1.3),
            (-7.5, 4.0, 4.4, 18.8, 1.6),
            (-13.0, 3.4, 3.6, 17.4, 1.4),
            (-19.0, 2.6, 2.6, 15.4, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-18.0, 2.7, 2.6, 15.3, 1.0), (-22.0, 2.4, 2.2, 14.6, 1.0)],
        muzzle,
    );
    for side in [-1.0, 1.0] {
        h.cube(v(side * 1.2, 15.4, -22.0), v(0.4, 0.4, 0.3), c::BLACK);
    }
    h.eyes(v(3.6, 19.8, -10.4), 1.15);
    h.ears(v(2.5, 22.4, -5.0), 1.3, 5.4, coat, muzzle);
    // Its horn, in turns of two golds.
    let (foot, tip) = (v(0.0, 22.6, -10.0), v(0.0, 37.0, -18.0));
    let along = |t: f32| foot.lerp(tip, t);
    for k in 0..5 {
        let (from, to) = (k as f32 / 5.0, (k + 1) as f32 / 5.0);
        let thick = |t: f32| 1.6 * (1.0 - t) + 0.25;
        h.tube(
            &[
                (along(from), 1.12 * thick(from)),
                (along(to), 0.9 * thick(to)),
            ],
            if k % 2 == 0 { horn } else { c::CREAM },
        );
    }
    // Its mane, in locks down the back of its neck, now to one side, now the
    // other; and one between its ears.
    for (k, (y, z)) in [
        (20.5, -1.6),
        (15.5, 0.2),
        (10.5, 2.0),
        (5.5, 4.4),
        (0.5, 7.0),
    ]
    .into_iter()
    .enumerate()
    {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let of = if k % 2 == 0 { hair } else { streak };
        h.tube(
            &[
                (v(0.0, y + 2.6, z - 2.0), 1.5),
                (v(side * 1.8, y, z + 1.2), 2.3),
                (v(side * 3.8, y - 4.5, z + 1.6), 1.9),
                (v(side * 4.6, y - 9.0, z + 0.2), 0.5),
            ],
            of,
        );
        h.cube(v(0.0, y + 0.5, z), v(1.4, 3.4, 1.9), hair);
    }
    h.tube(
        &[
            (v(0.0, 23.0, -5.5), 1.6),
            (v(1.2, 23.4, -9.0), 1.5),
            (v(2.2, 20.4, -12.4), 0.4),
        ],
        hair,
    );
    // Long, and thicker in the middle; straight back, as it streams.
    let mut t = Model::default();
    for (x, y, long, of) in [
        (0.0, 0.0, 22.0, hair),
        (1.6, 0.8, 18.0, streak),
        (-1.6, -0.6, 19.0, streak),
    ] {
        t.tube(
            &[
                (v(0.3 * x, 0.3 * y, -1.5), 1.2),
                (v(x, y + 0.8, 0.3 * long), 2.4),
                (v(1.3 * x, y, 0.7 * long), 2.1),
                (v(x, y - 1.5, long), 0.4),
            ],
            of,
        );
    }
    let l = Legs {
        x: 4.4,
        front: -13.5,
        back: 14.0,
        y: 28.0,
        w: 2.0,
        d: 2.4,
        coat,
        socks: coat,
        sock: 0.5,
        paw: 1.2,
    };
    let mut s = beast(
        l,
        b,
        (v(0.0, 37.0, -15.0), h),
        (v(0.0, 38.0, 18.0), t),
        1.0,
        76.0,
    );
    // Hooves, and the long hair over them.
    for (role, _, m) in &mut s.parts {
        if matches!(role, Role::Leg(_)) {
            m.block(
                0.0,
                &[(-28.05, 2.3, 3.2, 0.7, 0.85), (-25.6, 2.1, 2.95, 0.7, 0.75)],
                hoof,
            );
            m.block(
                0.0,
                &[(-25.7, 2.9, 3.4, 0.9, 0.3), (-21.0, 1.9, 2.2, 0.6, 0.0)],
                hair,
            );
        }
    }
    s
}

/// (Three times as large as life.) It faces -Z, upright, its feet on y 0.
pub(super) fn fairy(look: u8, lit: bool) -> Shape {
    let (skin, dress, trim, hair, wing, glow) = match look {
        1 => (
            c::YELLOW,
            c::LIME,
            c::GREEN,
            c::ORANGE,
            c::SAND_GREEN,
            c::CRYSTAL_EMERALD,
        ),
        2 => (
            c::BROWN,
            c::MEDIUM_BLUE,
            c::BLUE,
            c::BLACK,
            c::ICE,
            c::CRYSTAL_BLUE,
        ),
        3 => (
            c::REDDISH_BROWN,
            c::LAVENDER,
            c::PURPLE,
            c::CREAM,
            c::LAVENDER,
            c::CRYSTAL_AMETHYST,
        ),
        _ => (
            c::TAN,
            c::PINK,
            c::MAGENTA,
            c::REDDISH_BROWN,
            c::WHITE,
            c::CRYSTAL_PINK,
        ),
    };
    let (wing, vein, trim) = if lit {
        (glow, c::CRYSTAL_CLEAR, glow)
    } else {
        (wing, glow, trim)
    };
    let mut b = Model::default();
    // A skirt of petals, over one that's longer.
    b.turned(
        0.0,
        &[(HIPS - 6.0, 6.4), (HIPS - 3.0, 5.6), (HIPS + 2.0, 3.6)],
        dress,
    );
    for k in 0..6 {
        let (s, co) = ((k as f32 + 0.5) / 6.0 * std::f32::consts::TAU).sin_cos();
        let out = v(co, 0.0, s);
        b.tube(
            &[
                (out * 2.4 + v(0.0, HIPS + 3.0, 0.0), 1.3),
                (out * 5.6 + v(0.0, HIPS - 1.0, 0.0), 2.3),
                (out * 7.4 + v(0.0, HIPS - 6.0, 0.0), 0.5),
            ],
            trim,
        );
    }
    b.block(
        0.0,
        &[
            (HIPS + 1.0, 3.2, 2.4, 0.9, 0.0),
            (HIPS + 5.0, 2.6, 2.1, 0.8, 0.0),
            (SHOULDERS, 3.9, 2.4, 1.0, 0.0),
            (SHOULDERS + 1.4, 2.4, 1.8, 0.8, 0.0),
        ],
        dress,
    );
    b.turned(0.0, &[(SHOULDERS, 1.4), (SHOULDERS + 3.5, 1.4)], skin);
    // A big head, as toys have, with a stud on it.
    let mut h = Model::default();
    h.turned(0.0, &[(0.0, 3.4), (1.2, 5.0), (7.4, 5.0), (8.8, 3.8)], skin);
    h.eyes(v(2.1, 4.6, -4.7), 1.1);
    h.cube(v(0.0, 2.2, -4.8), v(1.1, 0.35, 0.4), c::DARK_RED);
    for side in [-1.0, 1.0] {
        // Pointed ears.
        h.cone(v(side * 4.6, 4.2, 0.4), v(side * 8.2, 7.2, 1.6), 1.1, skin);
    }
    h.turned(0.7, &[(6.2, 5.6), (8.6, 5.2), (10.6, 3.2)], hair);
    h.block(
        0.0,
        &[(0.4, 4.4, 1.6, 1.0, -4.2), (7.0, 5.2, 2.2, 1.2, -3.8)],
        hair,
    );
    h.turned(1.4, &[(10.4, 2.4), (12.6, 2.6), (14.4, 1.4)], hair);
    // A ring of flowers in it.
    for k in 0..8 {
        let (s, co) = (k as f32 / 8.0 * std::f32::consts::TAU).sin_cos();
        let of = if k % 2 == 0 { glow } else { c::WHITE };
        h.cube(v(5.3 * co, 8.4, 0.7 + 5.3 * s), v(1.0, 1.0, 1.0), of);
    }
    let mut parts = vec![
        (Role::Body, DVec3::ZERO, b),
        (Role::Head, v(0.0, SHOULDERS + 2.6, 0.0).as_dvec3(), h),
    ];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut arm = Model::default();
        arm.tube(&[(v(0.0, 0.6, 0.0), 1.2), (v(0.0, -4.0, 0.0), 1.15)], dress);
        arm.tube(
            &[(v(0.0, -3.6, 0.0), 0.95), (v(0.0, -10.0, -0.6), 0.85)],
            skin,
        );
        let joint = v(side * 4.2, SHOULDERS - 0.6, 0.0);
        parts.push((Role::Claw(right), joint.as_dvec3(), arm));
        let mut leg = Model::default();
        leg.tube(
            &[
                (v(0.0, 0.5, 0.0), 1.4),
                (v(0.0, -7.0, -0.4), 1.15),
                (v(0.0, -13.0, 0.0), 0.95),
            ],
            skin,
        );
        // Slippers.
        leg.tube(
            &[
                (v(0.0, -13.4, 0.9), 1.35),
                (v(0.0, -13.8, -1.6), 1.2),
                (v(0.0, -13.2, -3.6), 0.4),
            ],
            trim,
        );
        let joint = v(side * 1.7, HIPS, 0.0);
        parts.push((Role::Leg(!right as u8), joint.as_dvec3(), leg));
        // Upper and lower wing in one, upright, spread to the side.
        let mut m = Model::default();
        let upper = [
            (0.0, -1.0),
            (4.0, 9.0),
            (13.0, 17.0),
            (19.0, 15.0),
            (15.0, 4.0),
            (5.0, -1.5),
        ];
        let lower = [
            (0.0, 0.0),
            (6.0, -1.5),
            (13.0, -6.0),
            (12.0, -14.0),
            (6.5, -11.5),
            (1.0, -4.0),
        ];
        for outline in [upper, lower] {
            let mid = (outline.iter()).fold((0.0, 0.0), |s, p| (s.0 + p.0 / 6.0, s.1 + p.1 / 6.0));
            for (k, t, of) in [(1.0, 0.25, wing), (0.55, 0.45, vein), (0.3, 0.6, wing)] {
                let at = outline.map(|(x, y)| (mid.0 + (x - mid.0) * k, mid.1 + (y - mid.1) * k));
                let ring = |z: f32| {
                    at.iter()
                        .map(|&(x, y)| v(side * x, y, z))
                        .collect::<Vec<_>>()
                };
                m.loft(&[ring(-t), ring(t)], of);
            }
        }
        let joint = v(side * 1.2, SHOULDERS - 2.0, 2.6);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Sprite,
        parts,
        size: 0.36,
        hips: (0.0, 0.0),
        leg: HIPS as f64,
        top: 16.0,
    }
}

/// (Three times as large as life.) Its middle's at y 0.
pub(super) fn moth(look: u8, lit: bool) -> Shape {
    let (wing, edge, glow) = match look {
        1 => (c::PINK, c::CREAM, c::CRYSTAL_PINK),
        2 => (c::CREAM, c::DARK_TAN, c::CRYSTAL_AMBER),
        _ => (c::SAND_GREEN, c::WHITE, c::CRYSTAL_BLUE),
    };
    let wing = if lit { glow } else { wing };
    let mut b = Model::default();
    // Thick, and furry round the neck.
    b.tube(
        &[
            (v(0.0, 0.0, -5.0), 1.3),
            (v(0.0, 0.2, -3.0), 2.4),
            (v(0.0, 0.2, 0.0), 2.2),
            (v(0.0, -0.2, 5.0), 1.6),
            (v(0.0, -0.4, 8.0), 0.6),
        ],
        edge,
    );
    b.tube(
        &[(v(0.0, 0.2, -3.6), 2.8), (v(0.0, 0.2, -1.8), 2.8)],
        c::WHITE,
    );
    for side in [-1.0, 1.0] {
        // Feelers like feathers.
        let (from, to) = (v(side * 0.6, 0.8, -5.0), v(side * 5.0, 2.6, -9.5));
        b.cone(from, to, 0.45, edge);
        for t in [0.35f32, 0.55, 0.75] {
            let at = from.lerp(to, t);
            b.cone(at, at + v(side * 1.6, 0.0, 1.6), 0.3, edge);
        }
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        let front = [
            (0.0, -2.0),
            (8.0, -7.5),
            (17.0, -8.0),
            (16.0, -3.0),
            (9.0, 2.0),
            (0.0, 1.5),
        ];
        // (Drawn out into tails.)
        let back = [
            (0.0, 0.0),
            (9.0, 1.0),
            (11.0, 6.0),
            (8.0, 11.0),
            (8.5, 18.0),
            (4.0, 8.0),
        ];
        for outline in [front, back] {
            let mid = (outline.iter()).fold((0.0, 0.0), |s, p| (s.0 + p.0 / 6.0, s.1 + p.1 / 6.0));
            let within =
                |k: f32| outline.map(|(x, z)| (mid.0 + (x - mid.0) * k, mid.1 + (z - mid.1) * k));
            plate(&mut m, &outline, side, 0.2, 0.0, edge);
            plate(&mut m, &within(0.8), side, 0.36, 0.0, wing);
            plate(&mut m, &within(0.3), side, 0.5, 0.0, c::PURPLE);
            plate(&mut m, &within(0.16), side, 0.62, 0.0, c::CRYSTAL_CLEAR);
        }
        let joint = v(side * 1.2, 0.8, -0.5);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Bug,
        parts,
        size: 0.36,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 5.0,
    }
}
