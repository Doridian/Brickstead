//! What hums and flutters: bees and butterflies.

use super::*;

/// Those drawn elsewhere have one all the same, as every kind has.
pub(super) fn unseen() -> Shape {
    let mut b = Model::default();
    b.cube(v(0.0, 2.0, 0.0), v(2.0, 2.0, 2.0), c::WHITE);
    Shape {
        gait: Gait::Still,
        parts: vec![(Role::Body, DVec3::ZERO, b)],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 4.0,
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
