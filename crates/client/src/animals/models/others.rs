//! What swims, scuttles or hums: fish, crabs, bees and butterflies.

use super::*;

/// (Twice as large as life.) Its middle's at y 0.
pub(super) fn fish(variant: u8) -> Shape {
    let (coat, belly, fin) = match variant {
        1 => (c::BLUE, c::BLUE, c::YELLOW),
        2 => (c::DARK_TAN, c::CREAM, c::ORANGE),
        3 => (c::MEDIUM_BLUE, c::WHITE, c::LIGHT_GREY),
        _ => (c::ORANGE, c::ORANGE, c::ORANGE),
    };
    // Reef fish are tall, the others long.
    let (tall, long) = if variant < 2 { (6.2, 9.0) } else { (4.2, 12.0) };
    let mut b = Model::default();
    let ring = |t: f32, k: f32| (t * long, 2.9 * k, tall * k, 0.0, 1.6 * k);
    b.hull(
        0.0,
        &[
            ring(-1.0, 0.35),
            ring(-0.75, 0.72),
            ring(-0.25, 1.0),
            ring(0.3, 0.86),
            ring(0.75, 0.45),
        ],
        coat,
    );
    match variant {
        0 => {
            // White bands edged with black.
            for (t, k) in [(-0.52f32, 0.92f32), (0.05, 1.0), (0.55, 0.68)] {
                let band = |half: f32, over: f32| {
                    let (w, h) = (2.9 * k + over, tall * k + over);
                    [
                        (t * long - half, w, h, 0.0, 1.6 * k),
                        (t * long + half, w, h, 0.0, 1.6 * k),
                    ]
                };
                b.hull(0.0, &band(1.45, 0.2), c::BLACK);
                b.hull(0.0, &band(0.95, 0.4), c::WHITE);
            }
        }
        1 => {
            let dark = [ring(-0.45, 0.95), ring(0.3, 0.88), ring(0.7, 0.5)];
            let dark = dark.map(|(z, w, h, _, k)| (z, w + 0.2, 0.42 * h, 0.25 * h, 0.6 * k));
            b.hull(0.0, &dark, c::BLACK);
        }
        _ => {
            let under = [
                ring(-0.9, 0.5),
                ring(-0.25, 0.96),
                ring(0.3, 0.82),
                ring(0.7, 0.45),
            ];
            let under = under.map(|(z, w, h, _, k)| (z, w + 0.15, 0.5 * h, -0.55 * h, 0.7 * k));
            b.hull(0.0, &under, belly);
            if variant == 2 {
                for z in [-4.5f32, -1.0, 2.5, 6.0] {
                    for side in [-1.0, 1.0] {
                        b.cube(v(side * 2.3, 1.7, z), v(0.55, 0.6, 0.6), c::RED);
                    }
                }
            }
        }
    }
    // Fins over and under, and at its sides.
    let flat = |z: f32, y: f32, h: f32, w: f32| (z, w, h, y, 0.1);
    b.hull(
        0.0,
        &[
            flat(-0.35 * long, tall * 0.9, 0.8, 0.45),
            flat(0.0, tall * 1.1, 1.8, 0.45),
            flat(0.45 * long, tall * 0.85, 1.4, 0.35),
        ],
        fin,
    );
    b.hull(
        0.0,
        &[
            flat(0.05 * long, -tall * 1.0, 1.4, 0.4),
            flat(0.45 * long, -tall * 0.85, 1.1, 0.35),
        ],
        fin,
    );
    for side in [-1.0, 1.0] {
        b.tube(
            &[
                (v(side * 2.4, -0.8, -0.25 * long), 0.9),
                (v(side * 5.4, -2.0, 0.05 * long), 0.5),
            ],
            fin,
        );
    }
    b.eyes(v(2.1, 0.25 * tall, -0.72 * long), 0.95);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 0.9, 1.7, 0.0, 0.5),
            (1.5, 0.6, 2.0, 0.0, 0.3),
            (5.0, 0.35, 4.8, 0.0, 0.1),
        ],
        fin,
    );
    Shape {
        gait: Gait::Fish,
        parts: vec![
            (Role::Body, DVec3::ZERO, b),
            (Role::Tail, v(0.0, 0.0, 0.75 * long).as_dvec3(), t),
        ],
        size: 0.6,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 6.0,
    }
}

/// (Twice as large as life.)
pub(super) fn crab(variant: u8) -> Shape {
    let (shell, under) = match variant {
        1 => (c::BLUE, c::MEDIUM_BLUE),
        _ => (c::RED, c::ORANGE),
    };
    let mut b = Model::default();
    b.block(
        0.0,
        &[
            (3.0, 7.0, 5.0, 2.0, 0.0),
            (5.0, 9.5, 6.6, 2.6, 0.0),
            (7.6, 9.0, 6.0, 2.6, 0.0),
            (9.2, 6.4, 4.0, 2.0, -0.2),
        ],
        shell,
    );
    b.block(
        0.0,
        &[(2.2, 6.0, 4.2, 1.6, 0.0), (4.4, 8.6, 6.2, 2.2, 0.3)],
        under,
    );
    b.studs(&[(0.4, 9.4)], 3.2, 1.9, shell);
    for side in [-1.0, 1.0] {
        b.tube(
            &[
                (v(side * 2.6, 7.6, -5.0), 0.7),
                (v(side * 3.0, 10.6, -6.2), 0.7),
            ],
            under,
        );
        b.cube(v(side * 3.0, 11.6, -6.3), v(1.4, 1.5, 1.3), c::WHITE);
        b.cube(v(side * 3.0, 11.7, -7.4), v(0.75, 0.95, 0.4), c::BLACK);
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    // Legs in four lots, so that they go by turns.
    for k in 0..4u8 {
        let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
        let mut m = Model::default();
        let zs: &[f32] = if k < 2 { &[-2.6, 2.4] } else { &[-0.1, 4.8] };
        for &z in zs {
            let out = z * 0.35;
            m.tube(
                &[
                    (v(0.0, 0.0, z), 1.0),
                    (v(side * 4.6, 2.2, z + out), 1.0),
                    (v(side * 7.6, -3.9, z + 1.6 * out), 0.45),
                ],
                shell,
            );
        }
        parts.push((Role::Leg(k), v(side * 7.0, 4.4, 0.0).as_dvec3(), m));
    }
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        m.tube(
            &[
                (v(0.0, 0.0, 0.0), 1.3),
                (v(side * 3.4, 0.8, -2.6), 1.3),
                (v(side * 2.6, 1.0, -5.6), 1.6),
            ],
            shell,
        );
        // Its claw: a big half and a small one, a little open.
        let at = |x: f32, y: f32, z: f32| v(side * x, y, z);
        m.tube(
            &[
                (at(2.6, 1.0, -5.4), 2.3),
                (at(2.4, 1.4, -8.4), 2.8),
                (at(0.8, 2.4, -12.2), 0.7),
            ],
            shell,
        );
        m.tube(
            &[
                (at(3.6, 0.4, -7.6), 1.2),
                (at(4.0, 0.2, -10.4), 1.1),
                (at(2.6, 0.4, -12.4), 0.4),
            ],
            under,
        );
        parts.push((Role::Claw(right), v(side * 6.6, 5.6, -4.6).as_dvec3(), m));
    }
    Shape {
        gait: Gait::Crab,
        parts,
        size: 0.55,
        hips: (0.0, 0.0),
        leg: 4.4,
        top: 8.0,
    }
}

/// (Four times as large as life, and that's larger than it ought to be:
/// else nobody'd see it.) Its middle's at y 0.
pub(super) fn bee() -> Shape {
    let mut b = Model::default();
    let ring = |z: f32, r: f32| (z, r, r, 0.0, 0.45 * r);
    for (rings, colour) in [
        (
            &[ring(-8.0, 3.0), ring(-6.0, 4.0), ring(-4.0, 4.0)][..],
            c::BLACK,
        ),
        (&[ring(-4.0, 4.4), ring(-1.5, 5.4)], c::YELLOW),
        (&[ring(-1.5, 5.4), ring(1.2, 5.6)], c::BLACK),
        (&[ring(1.2, 5.6), ring(3.8, 5.2)], c::YELLOW),
        (&[ring(3.8, 5.2), ring(6.2, 4.0)], c::BLACK),
        (&[ring(6.2, 4.0), ring(8.0, 2.0)], c::YELLOW),
    ] {
        b.hull(0.0, rings, colour);
    }
    b.cone(v(0.0, 0.0, 7.6), v(0.0, -0.4, 10.6), 0.8, c::BLACK);
    for side in [-1.0, 1.0] {
        b.cube(v(side * 2.3, 0.8, -8.0), v(1.1, 1.5, 0.8), c::WHITE);
        b.cube(v(side * 2.3, 0.8, -8.8), v(0.55, 0.8, 0.3), c::BLACK);
        b.cone(
            v(side * 1.2, 3.2, -7.0),
            v(side * 2.4, 6.4, -9.4),
            0.5,
            c::BLACK,
        );
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        plate(
            &mut m,
            &[
                (0.0, -1.0),
                (6.0, -3.4),
                (10.5, -1.6),
                (10.0, 2.6),
                (4.5, 3.4),
                (0.0, 1.2),
            ],
            side,
            0.3,
            0.0,
            c::WHITE,
        );
        let joint = v(side * 1.8, 5.0, -1.0);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Bug,
        parts,
        size: 0.26,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 3.0,
    }
}

/// A flat piece with corners at (x out, z), `t` thick either way.
pub(super) fn plate(m: &mut Model, at: &[(f32, f32)], side: f32, t: f32, y: f32, colour: Colour) {
    let ring = |y: f32| {
        at.iter()
            .map(|&(x, z)| v(side * x, y, z))
            .collect::<Vec<_>>()
    };
    m.loft(&[ring(y - t), ring(y + t)], colour);
}

/// (Three times as large as life.) Its middle's at y 0.
pub(super) fn butterfly(variant: u8) -> Shape {
    let (wing, spot) = match variant {
        1 => (c::MEDIUM_BLUE, c::WHITE),
        2 => (c::WHITE, c::YELLOW),
        _ => (c::ORANGE, c::YELLOW),
    };
    let edge = if variant == 2 {
        c::LIGHT_GREY
    } else {
        c::BLACK
    };
    let mut b = Model::default();
    b.tube(
        &[
            (v(0.0, 0.0, -5.5), 0.9),
            (v(0.0, 0.0, -3.5), 1.4),
            (v(0.0, 0.0, 0.0), 1.2),
            (v(0.0, 0.0, 5.5), 0.6),
        ],
        c::BLACK,
    );
    for side in [-1.0, 1.0] {
        b.cone(
            v(side * 0.5, 0.6, -5.0),
            v(side * 2.8, 3.4, -9.0),
            0.35,
            c::BLACK,
        );
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        // Front and back wing: the dark rim, the colour on it, and a spot.
        let front = [
            (0.0, -1.5),
            (5.0, -8.5),
            (12.5, -9.5),
            (13.0, -4.0),
            (7.0, 0.5),
            (0.0, 0.5),
        ];
        let back = [
            (0.0, -0.5),
            (7.0, 0.5),
            (10.0, 4.5),
            (7.5, 9.5),
            (3.5, 8.0),
            (0.0, 3.0),
        ];
        for outline in [front, back] {
            let mid = outline
                .iter()
                .fold((0.0, 0.0), |s, p| (s.0 + p.0 / 6.0, s.1 + p.1 / 6.0));
            let within =
                |k: f32| outline.map(|(x, z)| (mid.0 + (x - mid.0) * k, mid.1 + (z - mid.1) * k));
            plate(&mut m, &outline, side, 0.2, 0.0, edge);
            plate(&mut m, &within(0.78), side, 0.36, 0.0, wing);
            plate(&mut m, &within(0.24), side, 0.5, 0.0, spot);
        }
        let joint = v(side * 0.8, 0.6, -0.5);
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

/// It hangs from y 8, its doorway to the front.
pub(super) fn hive() -> Shape {
    let mut b = Model::default();
    let mut y = -9.0;
    for (r, colour) in [
        (3.6, c::GOLD),
        (5.4, c::TAN),
        (6.4, c::GOLD),
        (6.4, c::TAN),
        (5.4, c::GOLD),
        (3.6, c::TAN),
    ] {
        b.turned(
            0.0,
            &[(y, r - 0.6), (y + 0.5, r), (y + 2.3, r), (y + 2.8, r - 0.6)],
            colour,
        );
        y += 2.8;
    }
    b.turned(0.0, &[(y - 0.4, 1.6), (y + 2.6, 1.6)], c::BROWN);
    b.cube(v(0.0, -2.2, -6.2), v(1.9, 1.9, 0.6), c::BLACK);
    b.cube(v(0.0, -4.7, -7.0), v(2.8, 0.5, 1.4), c::BROWN);
    Shape {
        gait: Gait::Still,
        parts: vec![(Role::Body, DVec3::ZERO, b)],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 14.0,
    }
}
