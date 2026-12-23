//! Squirrels, rabbits, hedgehogs and skunks.

use super::*;

/// (Twice as large as life.)
pub(super) fn squirrel(variant: u8) -> Shape {
    let (coat, tail_, pale) = match variant {
        1 => (c::LIGHT_GREY, c::DARK_GREY, c::WHITE),
        _ => (c::REDDISH_BROWN, c::ORANGE, c::CREAM),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-7.0, 2.8, 2.8, 7.6, 1.2),
            (-3.0, 4.0, 4.0, 7.4, 1.6),
            (4.0, 5.2, 5.2, 7.4, 2.2),
            (8.0, 3.8, 4.0, 7.0, 1.8),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.4, 1.9, 2.0, 6.9, 0.7),
            (-3.0, 2.9, 2.0, 4.9, 0.7),
            (4.0, 3.4, 1.8, 3.6, 0.7),
        ],
        pale,
    );
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.0, 2.8, 2.8, -0.8, 1.1),
            (-1.0, 4.2, 4.0, 0.4, 1.6),
            (-5.0, 4.0, 3.6, 0.4, 1.5),
            (-7.6, 2.4, 2.2, -0.4, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-4.5, 3.2, 1.3, -2.2, 0.6), (-8.2, 1.7, 1.2, -1.6, 0.6)],
        pale,
    );
    h.cube(v(0.0, -0.4, -8.0), v(0.7, 0.6, 0.5), c::BLACK);
    h.eyes(v(3.3, 1.2, -5.2), 1.1);
    h.ears(v(2.6, 4.0, -0.8), 1.3, 4.2, coat, tail_);
    // Its tail, up and over at the end, as big as the rest of it.
    let mut t = Model::default();
    let path = [
        (0.0, 0.0, 1.6),
        (1.5, 4.0, 2.7),
        (7.0, 6.8, 3.7),
        (13.5, 6.2, 4.0),
        (18.0, 3.4, 3.6),
        (19.5, 6.6, 2.0),
    ];
    let path: Vec<(Vec3, f32)> = (path.iter()).map(|&(y, z, r)| (v(0.0, y, z), r)).collect();
    t.tube(&path[..5], tail_);
    t.tube(&[(path[4].0, 3.5), (v(0.0, 18.4, 0.8), 1.6)], pale);
    let l = Legs {
        x: 2.8,
        front: -4.0,
        back: 5.0,
        y: 5.0,
        w: 1.3,
        d: 1.5,
        coat,
        socks: coat,
        sock: 0.4,
        paw: 1.9,
    };
    beast(
        l,
        b,
        (v(0.0, 10.6, -6.2), h),
        (v(0.0, 7.6, 7.0), t),
        0.55,
        12.0,
    )
}

pub(super) fn rabbit(variant: u8) -> Shape {
    let (coat, pale) = match variant {
        1 => (c::WHITE, c::WHITE),
        2 => (c::SANDSTONE, c::CREAM),
        _ => (c::DARK_TAN, c::CREAM),
    };
    // Small in front, and all haunches behind.
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-6.5, 2.8, 3.0, 6.6, 1.2),
            (-3.0, 4.2, 4.2, 6.9, 1.7),
            (4.0, 5.6, 5.6, 7.7, 2.3),
            (8.0, 4.0, 4.4, 7.0, 1.8),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-6.9, 2.2, 2.3, 5.9, 0.8),
            (-2.0, 3.0, 2.0, 4.1, 0.7),
            (4.0, 3.4, 1.4, 2.9, 0.6),
        ],
        pale,
    );
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.0, 2.6, 2.8, -0.6, 1.1),
            (-1.0, 3.8, 3.8, 0.5, 1.5),
            (-5.0, 3.6, 3.4, 0.3, 1.4),
            (-7.6, 2.3, 2.2, -0.5, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-5.0, 2.8, 1.3, -2.0, 0.6), (-8.2, 1.6, 1.2, -1.5, 0.6)],
        pale,
    );
    h.cube(v(0.0, -0.4, -8.0), v(0.7, 0.55, 0.5), c::PINK);
    h.eyes(v(3.1, 1.2, -4.8), 1.1);
    let tips = if variant == 1 { c::DARK_GREY } else { c::PINK };
    h.ears(v(1.8, 3.4, 0.2), 1.35, 9.5, coat, tips);
    // A powder puff.
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-0.5, 1.7, 1.7, 0.6, 0.8),
            (1.4, 2.5, 2.5, 1.0, 1.1),
            (3.2, 1.6, 1.6, 1.0, 0.8),
        ],
        c::WHITE,
    );
    let l = Legs {
        x: 2.9,
        front: -4.0,
        back: 5.0,
        y: 4.4,
        w: 1.3,
        d: 1.8,
        coat,
        socks: pale,
        sock: 0.5,
        paw: 2.0,
    };
    beast(
        l,
        b,
        (v(0.0, 10.4, -5.8), h),
        (v(0.0, 8.0, 7.6), t),
        0.7,
        18.0,
    )
}

pub(super) fn hedgehog() -> Shape {
    let (spines, tips, face) = (c::BROWN, c::DARK_TAN, c::TAN);
    let rings = [
        (-6.0f32, 3.8f32, 3.4f32, 6.4f32),
        (-2.5, 5.8, 5.2, 7.2),
        (3.0, 6.2, 5.6, 7.4),
        (8.0, 3.6, 3.4, 6.2),
    ];
    let mut b = Model::default();
    b.hull(
        0.0,
        &rings.map(|(z, w, h, y)| (z, w, h, y, 0.42 * w)),
        spines,
    );
    b.hull(
        0.0,
        &[
            (-4.6, 3.0, 1.6, 3.6, 0.7),
            (0.0, 4.6, 1.8, 3.4, 0.8),
            (7.0, 3.0, 1.6, 4.0, 0.7),
        ],
        face,
    );
    // All over but for its belly, each pointing out and back.
    for (row, (z, w, h, y)) in rings.into_iter().enumerate() {
        let next = rings.get(row + 1).copied().unwrap_or((9.0, 2.0, 2.0, 6.0));
        for half in 0..2 {
            let mix = |a: f32, b: f32| if half == 0 { a } else { 0.5 * (a + b) };
            let (z, w, h, y) = (
                mix(z, next.0),
                mix(w, next.1),
                mix(h, next.2),
                mix(y, next.3),
            );
            for k in 0..6 {
                let turn = -1.65 + 3.3 * (k as f32 + 0.5 * half as f32) / 5.5;
                let out = v(turn.sin(), turn.cos(), 0.0);
                let on = v(0.0, y, z) + out * v(w, h, 0.0) * 0.86;
                let to = on + (out + v(0.0, 0.0, 0.75)) * 2.5;
                b.cone(on, to, 0.75, if k % 2 == half { tips } else { spines });
            }
        }
    }
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.0, 2.8, 2.6, 0.0, 1.1),
            (-1.5, 3.2, 2.9, 0.0, 1.2),
            (-4.5, 1.8, 1.6, -0.8, 0.7),
            (-6.8, 0.9, 0.9, -0.7, 0.4),
        ],
        face,
    );
    // (The back of it's spines, too: that's what shows of it rolled up.)
    h.hull(
        0.0,
        &[(0.6, 3.5, 3.2, 0.1, 1.3), (2.6, 2.9, 2.7, 0.1, 1.1)],
        spines,
    );
    h.cube(v(0.0, -0.5, -7.2), v(0.9, 0.8, 0.7), c::BLACK);
    h.eyes(v(2.0, 0.7, -3.4), 0.8);
    h.round_ears(v(2.6, 2.6, -0.6), 1.1, face, c::PINK);
    let mut t = Model::default();
    t.cube(v(0.0, 0.0, 0.6), v(0.6, 0.6, 0.9), face);
    let l = Legs {
        x: 2.7,
        front: -3.4,
        back: 4.0,
        y: 3.2,
        w: 1.1,
        d: 1.2,
        coat: face,
        socks: face,
        sock: 0.5,
        paw: 1.6,
    };
    beast(
        l,
        b,
        (v(0.0, 5.6, -6.2), h),
        (v(0.0, 5.0, 8.0), t),
        0.62,
        14.0,
    )
}

pub(super) fn skunk() -> Shape {
    let (coat, pale) = (c::BLACK, c::WHITE);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-8.0, 3.2, 3.4, 8.2, 1.3),
            (-5.0, 4.4, 4.4, 8.2, 1.7),
            (2.0, 5.4, 5.2, 8.7, 2.1),
            (7.0, 5.0, 5.0, 8.6, 2.0),
            (9.6, 3.2, 3.4, 8.4, 1.4),
        ],
        coat,
    );
    // From the back of its neck, in two, to its tail.
    for s in [-1.0, 1.0] {
        b.hull(
            s * 2.5,
            &[
                (-7.6, 1.0, 1.0, 11.0, 0.4),
                (-4.0, 1.3, 1.2, 12.1, 0.5),
                (2.0, 1.5, 1.3, 13.2, 0.5),
                (7.0, 1.4, 1.2, 12.8, 0.5),
                (9.7, 1.0, 1.0, 11.2, 0.4),
            ],
            pale,
        );
    }
    b.studs(&[(-2.0, 13.4), (4.0, 14.1)], 0.0, 1.4, coat);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.5, 3.0, 3.2, -0.6, 1.2),
            (-1.0, 4.0, 3.7, 0.4, 1.5),
            (-4.5, 3.4, 3.0, 0.0, 1.3),
            (-8.6, 1.5, 1.4, -0.9, 0.6),
        ],
        coat,
    );
    // The stripe down its nose.
    h.hull(
        0.0,
        &[
            (1.5, 1.9, 0.6, 3.6, 0.25),
            (-1.5, 1.5, 0.6, 3.9, 0.25),
            (-4.8, 0.8, 0.6, 2.8, 0.25),
            (-7.6, 0.5, 0.5, 1.0, 0.2),
        ],
        pale,
    );
    h.cube(v(0.0, -0.8, -8.9), v(0.85, 0.7, 0.5), c::PINK);
    for s in [-1.0, 1.0] {
        h.cube(v(s * 2.5, 0.9, -5.4), v(0.75, 0.75, 0.5), pale);
    }
    h.eyes(v(2.5, 0.9, -5.8), 0.6);
    h.round_ears(v(3.0, 3.6, -0.4), 1.3, coat, c::DARK_GREY);
    // A plume, as big as the rest of it.
    let mut t = Model::default();
    let ring = |z: f32, r: f32, y: f32| (z, r, 0.8 * r, y, 0.4 * r);
    t.hull(
        0.0,
        &[
            ring(0.0, 1.6, 0.0),
            ring(4.0, 3.2, 0.3),
            ring(10.0, 4.4, 0.5),
            ring(15.0, 3.4, 0.3),
        ],
        coat,
    );
    t.hull(0.0, &[ring(14.6, 3.3, 0.3), ring(18.5, 1.4, 0.0)], pale);
    t.hull(
        0.0,
        &[
            (1.0, 1.2, 0.8, 1.6, 0.3),
            (5.0, 1.8, 0.9, 2.7, 0.3),
            (10.0, 2.4, 0.9, 3.7, 0.3),
            (15.0, 2.2, 0.9, 2.6, 0.3),
        ],
        pale,
    );
    let l = Legs {
        x: 3.0,
        front: -4.6,
        back: 5.4,
        y: 5.2,
        w: 1.5,
        d: 1.7,
        coat,
        socks: coat,
        sock: 0.4,
        paw: 1.6,
    };
    beast(
        l,
        b,
        (v(0.0, 9.8, -7.4), h),
        (v(0.0, 9.6, 8.8), t),
        0.9,
        19.0,
    )
}
