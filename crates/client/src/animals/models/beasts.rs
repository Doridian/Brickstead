//! Bears, dogs, raccoons and deer.

use super::*;

pub(super) fn bear(variant: u8) -> Shape {
    let (coat, dark, muzzle) = match variant {
        1 => (c::BLACK, c::BLACK, c::DARK_TAN),
        2 => (c::WHITE, c::CREAM, c::WHITE),
        _ => (c::BROWN, c::REDDISH_BROWN, c::DARK_TAN),
    };
    // Polar bears are longer in the neck, and brown ones have a hump.
    let long = if variant == 2 { 2.0 } else { 0.0 };
    let hump = if variant == 0 { 2.0 } else { 0.0 };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-21.0, 7.5, 7.5, 21.5, 3.0),
            (-17.0, 10.0, 10.0, 21.5, 4.0),
            (-9.0, 11.5, 11.0 + hump * 0.5, 22.0 + hump * 0.5, 4.0),
            (4.0, 12.0, 11.0, 21.5, 4.0),
            (15.0, 11.5, 11.0, 21.0, 4.5),
            (20.0, 9.0, 8.5, 20.5, 4.0),
            (22.0, 5.0, 5.0, 20.0, 2.5),
        ],
        coat,
    );
    b.studs(
        &[(-9.0, 33.0 + hump), (0.5, 32.6), (10.0, 32.2)],
        5.0,
        3.0,
        coat,
    );
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (6.0, 7.5, 7.5, -1.0, 3.0),
            (0.0, 7.6, 7.5, 0.0, 3.0),
            (-4.0 - long, 8.2, 7.6, 1.0, 3.0),
            (-10.0 - long, 7.6, 7.0, 1.0, 2.8),
            (-12.0 - long, 6.0, 5.4, 0.4, 2.2),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[
            (-10.0 - long, 4.4, 3.8, -2.0, 1.4),
            (-17.0 - long, 3.8, 3.2, -2.3, 1.3),
            (-18.0 - long, 3.0, 2.4, -2.3, 1.0),
        ],
        muzzle,
    );
    h.cube(v(0.0, -0.4, -18.0 - long), v(1.8, 1.3, 0.9), c::BLACK);
    h.eyes(v(4.6, 2.9, -11.9 - long), 1.05);
    h.round_ears(v(6.0, 8.0, -3.5 - long), 2.7, coat, muzzle);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 2.6, 2.6, 0.0, 1.0),
            (3.0, 2.2, 2.2, 0.0, 1.0),
            (4.0, 1.4, 1.4, 0.0, 0.6),
        ],
        coat,
    );
    let l = Legs {
        x: 7.4,
        front: -13.5,
        back: 14.0,
        y: 14.0,
        w: 4.3,
        d: 4.7,
        coat,
        socks: dark,
        sock: 0.35,
        paw: 1.3,
    };
    beast(
        l,
        b,
        (v(0.0, 25.5, -19.0), h),
        (v(0.0, 24.0, 21.5), t),
        1.0,
        44.0,
    )
}

pub(super) fn wolf(variant: u8) -> Shape {
    let (coat, back, pale) = match variant {
        1 => (c::WHITE, c::LIGHT_GREY, c::WHITE),
        _ => (c::LIGHT_GREY, c::DARK_GREY, c::CREAM),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-16.0, 5.0, 6.0, 19.5, 2.0),
            (-12.0, 7.2, 8.0, 18.5, 2.6),
            (-4.0, 6.8, 7.4, 18.5, 2.6),
            (6.0, 5.4, 5.8, 19.0, 2.2),
            (13.0, 5.9, 6.0, 18.6, 2.2),
            (16.5, 4.0, 4.2, 18.6, 1.8),
        ],
        coat,
    );
    // Its darker back, like a saddle, and its pale chest.
    b.hull(
        0.0,
        &[
            (-14.0, 5.0, 1.6, 25.6, 1.0),
            (-4.0, 5.2, 1.6, 25.2, 1.0),
            (6.0, 4.2, 1.6, 24.2, 1.0),
            (15.0, 4.0, 1.4, 23.6, 1.0),
        ],
        back,
    );
    b.hull(
        0.0,
        &[
            (-17.3, 3.4, 4.6, 17.5, 1.2),
            (-14.0, 4.8, 5.4, 15.5, 1.4),
            (-8.0, 4.6, 3.0, 12.8, 1.2),
        ],
        pale,
    );
    b.studs(&[(-9.0, 26.9), (-1.0, 26.5), (7.0, 25.6)], 0.0, 2.3, back);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (5.0, 5.2, 5.6, -2.5, 2.0),
            (0.0, 6.0, 6.0, 0.0, 2.2),
            (-5.0, 6.0, 5.4, 1.6, 2.0),
            (-9.5, 5.2, 4.4, 1.6, 1.8),
        ],
        coat,
    );
    // Cheeks, muzzle and nose; a dark brow down to it.
    h.hull(
        0.0,
        &[(-5.0, 6.5, 2.8, -1.4, 1.0), (-9.8, 5.0, 2.8, -1.4, 1.0)],
        pale,
    );
    h.hull(
        0.0,
        &[(-9.0, 3.0, 2.8, -0.6, 1.0), (-16.5, 2.3, 2.1, -0.9, 0.8)],
        pale,
    );
    h.hull(
        0.0,
        &[
            (-3.0, 2.8, 1.0, 6.4, 0.5),
            (-10.0, 1.9, 1.0, 5.2, 0.5),
            (-15.5, 1.3, 0.8, 1.0, 0.4),
        ],
        back,
    );
    h.cube(v(0.0, 0.7, -16.7), v(1.4, 1.1, 0.8), c::BLACK);
    h.eyes(v(3.7, 2.9, -9.5), 0.85);
    h.ears(v(3.9, 6.6, -2.0), 2.1, 6.0, back, pale);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 1.6, 1.6, 0.0, 0.7),
            (4.0, 2.7, 2.7, 0.0, 1.2),
            (12.0, 3.0, 3.0, 0.0, 1.3),
        ],
        coat,
    );
    t.hull(
        0.0,
        &[(12.0, 2.9, 2.9, 0.0, 1.3), (17.0, 1.2, 1.2, 0.0, 0.5)],
        back,
    );
    let l = Legs {
        x: 4.2,
        front: -11.0,
        back: 12.0,
        y: 14.5,
        w: 2.3,
        d: 2.7,
        coat,
        socks: pale,
        sock: 0.5,
        paw: 1.45,
    };
    beast(
        l,
        b,
        (v(0.0, 24.0, -15.5), h),
        (v(0.0, 21.5, 16.0), t),
        1.0,
        38.0,
    )
}

/// Leaner than a wolf, all legs, ears and tail; 1 is the desert's, paler.
pub(super) fn coyote(variant: u8) -> Shape {
    let (coat, back, legs) = match variant {
        1 => (c::TAN, c::DARK_TAN, c::TAN),
        _ => (c::DARK_TAN, c::DARK_GREY, c::TAN),
    };
    let (pale, rust) = (c::CREAM, c::REDDISH_BROWN);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-13.0, 3.8, 4.4, 17.2, 1.6),
            (-9.5, 5.2, 6.2, 16.4, 2.0),
            (-3.0, 4.9, 5.5, 16.6, 2.0),
            (4.0, 3.9, 4.2, 17.4, 1.7),
            (10.0, 4.5, 4.8, 17.0, 1.8),
            (13.0, 3.0, 3.4, 17.0, 1.4),
        ],
        coat,
    );
    // The dark along its back, from its mane to its tail.
    b.hull(
        0.0,
        &[
            (-11.5, 3.9, 1.4, 21.8, 0.8),
            (-3.0, 3.9, 1.3, 21.5, 0.8),
            (4.0, 3.0, 1.2, 21.0, 0.7),
            (12.5, 2.7, 1.2, 20.6, 0.7),
        ],
        back,
    );
    b.hull(
        0.0,
        &[
            (-14.0, 2.7, 3.7, 15.4, 1.0),
            (-11.0, 3.8, 4.4, 13.5, 1.2),
            (-5.0, 3.5, 2.0, 11.7, 0.9),
        ],
        pale,
    );
    b.studs(&[(-7.5, 22.9), (-0.5, 22.7), (6.5, 22.0)], 0.0, 1.9, back);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (4.0, 4.0, 4.4, -2.2, 1.6),
            (0.0, 4.8, 4.8, 0.0, 1.8),
            (-4.5, 4.7, 4.2, 1.1, 1.6),
            (-7.5, 3.8, 3.3, 1.0, 1.4),
        ],
        coat,
    );
    // Pale cheeks and chin, and a long rusty muzzle.
    h.hull(
        0.0,
        &[(-3.5, 5.1, 2.0, -1.5, 0.8), (-7.9, 3.7, 2.0, -1.5, 0.8)],
        pale,
    );
    h.hull(
        0.0,
        &[(-7.0, 2.2, 1.2, -1.7, 0.5), (-14.4, 1.4, 0.9, -1.6, 0.4)],
        pale,
    );
    h.hull(
        0.0,
        &[
            (-6.0, 2.4, 1.6, 0.8, 0.7),
            (-11.0, 1.6, 1.2, 0.0, 0.5),
            (-14.6, 1.25, 0.9, -0.4, 0.4),
        ],
        rust,
    );
    h.cube(v(0.0, -0.1, -14.8), v(1.05, 0.85, 0.65), c::BLACK);
    h.eyes(v(2.8, 2.0, -7.5), 0.78);
    h.ears(v(3.2, 4.8, -1.6), 2.1, 7.0, rust, pale);
    // A brush of a tail, black at the tip.
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 1.3, 1.3, 0.0, 0.6),
            (3.0, 2.3, 2.3, 0.0, 1.0),
            (9.0, 3.1, 3.1, 0.0, 1.3),
            (13.0, 2.8, 2.8, 0.0, 1.2),
        ],
        coat,
    );
    t.hull(
        0.0,
        &[(13.0, 2.75, 2.75, 0.0, 1.2), (17.5, 0.9, 0.9, 0.0, 0.4)],
        c::BLACK,
    );
    let l = Legs {
        x: 3.1,
        front: -9.0,
        back: 9.5,
        y: 13.5,
        w: 1.65,
        d: 1.95,
        coat,
        socks: legs,
        sock: 0.45,
        paw: 1.45,
    };
    beast(
        l,
        b,
        (v(0.0, 21.2, -12.5), h),
        (v(0.0, 18.8, 12.5), t),
        1.0,
        35.0,
    )
}

pub(super) fn fox(variant: u8) -> Shape {
    let (coat, socks, pale) = match variant {
        1 => (c::WHITE, c::WHITE, c::WHITE),
        2 => (c::TAN, c::TAN, c::CREAM),
        _ => (c::ORANGE, c::BLACK, c::WHITE),
    };
    // Desert foxes are mostly ears.
    let (ear_w, ear_h) = match variant {
        1 => (1.7, 2.8),
        2 => (2.6, 8.0),
        _ => (2.0, 5.0),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-11.0, 3.4, 3.8, 11.6, 1.4),
            (-8.0, 4.7, 4.9, 11.0, 1.8),
            (0.0, 4.4, 4.5, 11.2, 1.8),
            (7.0, 4.6, 4.6, 11.3, 1.8),
            (10.5, 3.2, 3.4, 11.3, 1.4),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-11.8, 2.4, 3.0, 10.4, 0.9),
            (-9.0, 3.4, 3.4, 8.8, 1.0),
            (-4.0, 3.0, 1.4, 7.3, 0.7),
        ],
        pale,
    );
    b.studs(&[(-5.0, 15.7), (1.5, 15.6), (7.5, 15.6)], 0.0, 1.7, coat);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (3.0, 3.8, 3.8, -1.5, 1.4),
            (-1.0, 5.2, 4.6, 0.5, 1.7),
            (-5.5, 5.0, 4.2, 0.7, 1.6),
            (-7.5, 3.9, 3.4, 0.5, 1.4),
        ],
        coat,
    );
    // White cheeks, and a pointed face.
    h.hull(
        0.0,
        &[
            (-2.5, 5.7, 1.9, -1.8, 0.8),
            (-7.9, 4.0, 1.9, -1.8, 0.8),
            (-12.0, 1.5, 1.1, -1.5, 0.5),
        ],
        pale,
    );
    h.hull(
        0.0,
        &[(-7.0, 2.2, 1.6, 0.8, 0.7), (-12.0, 1.2, 0.8, -0.2, 0.4)],
        coat,
    );
    h.cube(v(0.0, -0.4, -12.2), v(0.95, 0.8, 0.6), c::BLACK);
    h.eyes(v(2.9, 1.5, -7.4), 0.8);
    let back = if variant == 0 { c::BLACK } else { coat };
    h.ears(v(3.3, 4.7, -2.5), ear_w, ear_h, back, pale);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 1.1, 1.1, 0.0, 0.5),
            (3.0, 2.4, 2.4, 0.0, 1.0),
            (9.0, 3.4, 3.4, 0.0, 1.4),
            (13.0, 3.0, 3.0, 0.0, 1.3),
        ],
        coat,
    );
    let tip = if variant == 2 { c::BLACK } else { pale };
    t.hull(
        0.0,
        &[(13.0, 2.95, 2.95, 0.0, 1.3), (17.5, 0.9, 0.9, 0.0, 0.4)],
        tip,
    );
    let l = Legs {
        x: 2.8,
        front: -7.5,
        back: 7.5,
        y: 9.0,
        w: 1.5,
        d: 1.7,
        coat,
        socks,
        sock: 0.4,
        paw: 1.45,
    };
    beast(
        l,
        b,
        (v(0.0, 15.0, -10.0), h),
        (v(0.0, 12.5, 10.0), t),
        1.0,
        26.0,
    )
}

pub(super) fn raccoon() -> Shape {
    let (coat, dark, pale) = (c::LIGHT_GREY, c::BLACK, c::WHITE);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-8.5, 3.6, 3.8, 9.6, 1.4),
            (-5.5, 5.0, 5.0, 9.6, 1.9),
            (2.0, 6.0, 5.8, 10.0, 2.2),
            (7.0, 5.6, 5.4, 9.6, 2.2),
            (9.8, 3.6, 3.6, 9.2, 1.6),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.0, 3.4, 1.1, 14.2, 0.6),
            (2.0, 4.0, 1.1, 15.5, 0.6),
            (9.0, 3.2, 1.1, 13.8, 0.6),
        ],
        c::DARK_GREY,
    );
    b.studs(&[(-3.0, 16.1), (3.5, 16.4)], 0.0, 1.8, c::DARK_GREY);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.5, 3.8, 3.8, -1.0, 1.4),
            (-1.0, 5.4, 4.6, 0.5, 1.8),
            (-5.0, 5.2, 4.2, 0.6, 1.7),
            (-7.0, 4.0, 3.4, 0.3, 1.4),
        ],
        coat,
    );
    // The mask, between a white brow and a white muzzle.
    h.hull(
        0.0,
        &[(-3.0, 5.75, 1.6, 0.7, 0.6), (-7.4, 4.3, 1.6, 0.5, 0.6)],
        dark,
    );
    h.hull(
        0.0,
        &[(-4.0, 5.4, 0.7, 3.0, 0.3), (-7.2, 3.9, 0.7, 2.7, 0.3)],
        pale,
    );
    h.hull(
        0.0,
        &[
            (-5.0, 4.6, 1.5, -2.2, 0.6),
            (-7.6, 3.3, 1.5, -2.0, 0.6),
            (-10.8, 1.5, 1.1, -1.7, 0.5),
        ],
        pale,
    );
    h.cube(v(0.0, -0.9, -10.9), v(0.95, 0.75, 0.6), c::BLACK);
    // (Black on black: they need a rim.)
    for side in [-1.0, 1.0] {
        h.cube(v(side * 2.75, 0.7, -7.2), v(0.95, 0.95, 0.5), pale);
    }
    h.eyes(v(2.75, 0.7, -7.6), 0.72);
    h.round_ears(v(4.1, 5.2, -1.5), 1.7, coat, dark);
    let mut t = Model::default();
    for (k, z) in [0.0f32, 3.0, 6.0, 9.0, 12.0].into_iter().enumerate() {
        let r = [1.9, 2.5, 2.7, 2.6, 2.1][k];
        let next = [2.4, 2.7, 2.6, 2.1, 1.1][k];
        t.hull(
            0.0,
            &[(z, r, r, 0.0, 0.9), (z + 3.0, next, next, 0.0, 0.6)],
            if k % 2 == 0 { coat } else { dark },
        );
    }
    let l = Legs {
        x: 3.3,
        front: -5.0,
        back: 5.5,
        y: 6.5,
        w: 1.6,
        d: 1.8,
        coat: c::DARK_GREY,
        socks: dark,
        sock: 0.4,
        paw: 1.5,
    };
    beast(
        l,
        b,
        (v(0.0, 12.0, -8.0), h),
        (v(0.0, 10.5, 9.0), t),
        1.0,
        22.0,
    )
}

pub(super) fn deer(variant: u8) -> Shape {
    let rein = variant >= 2;
    let (coat, pale, dark) = if rein {
        (c::DARK_GREY, c::WHITE, c::BLACK)
    } else {
        (c::DARK_TAN, c::CREAM, c::BROWN)
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-16.0, 4.6, 5.0, 29.0, 1.8),
            (-12.0, 6.6, 7.2, 28.0, 2.6),
            (-2.0, 6.8, 7.0, 27.6, 2.6),
            (9.0, 6.4, 6.6, 28.2, 2.6),
            (15.0, 5.6, 5.6, 28.6, 2.2),
            (17.0, 3.6, 3.8, 28.6, 1.6),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[(-11.0, 4.6, 1.6, 21.6, 0.8), (8.0, 4.4, 1.6, 22.4, 0.8)],
        pale,
    );
    // Its rump.
    b.hull(
        0.0,
        &[(14.4, 4.6, 4.4, 28.2, 1.6), (17.5, 3.4, 3.5, 28.2, 1.4)],
        pale,
    );
    if !rein {
        for (z, x, y) in [
            (-7.0f32, 5.6f32, 32.4f32),
            (-1.0, 5.7, 31.6),
            (5.0, 5.5, 32.2),
            (-4.0, 6.3, 29.3),
            (2.5, 6.2, 29.3),
        ] {
            for side in [-1.0, 1.0] {
                b.cube(v(side * x, y, z), v(0.7, 0.8, 0.8), pale);
            }
        }
    }
    b.studs(&[(-7.5, 35.3), (0.0, 34.9), (7.5, 35.0)], 0.0, 2.3, coat);
    // Neck and head in one, forward and up.
    let mut h = Model::default();
    let neck = if rein { pale } else { coat };
    let ring = |y: f32, w: f32, d: f32, z: f32| {
        let k = 0.35 * w;
        (y, w, d, k, -z)
    };
    h.block(
        0.0,
        &[
            ring(-4.0, 4.2, 4.6, 1.5),
            ring(3.0, 3.8, 4.2, -1.0),
            ring(10.0, 3.2, 3.4, -3.6),
            ring(14.0, 3.0, 3.2, -4.6),
        ],
        neck,
    );
    h.hull(
        0.0,
        &[
            (-0.5, 3.2, 3.2, 15.5, 1.2),
            (-4.0, 4.0, 3.9, 15.8, 1.5),
            (-9.0, 3.6, 3.4, 15.4, 1.4),
            (-15.0, 2.5, 2.3, 14.2, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-14.0, 2.5, 2.2, 13.9, 0.9), (-17.0, 2.2, 1.9, 13.8, 0.9)],
        if rein { pale } else { dark },
    );
    h.cube(v(0.0, 14.7, -17.0), v(1.3, 0.9, 0.7), c::BLACK);
    h.eyes(v(3.5, 16.6, -8.2), 0.95);
    // Ears, out to the sides.
    for side in [-1.0, 1.0] {
        h.tube(
            &[
                (v(side * 3.0, 18.0, -2.6), 1.0),
                (v(side * 5.6, 19.6, -2.2), 1.6),
                (v(side * 8.4, 20.6, -1.6), 0.4),
            ],
            coat,
        );
    }
    if variant != 0 {
        // Antlers: a hind of the reindeer has some, too.
        let k = if variant == 2 { 0.62 } else { 1.0 };
        for side in [-1.0, 1.0] {
            let p = |x: f32, y: f32, z: f32| v(side * (1.8 + x * k), 18.6 + y * k, -3.6 + z * k);
            let horn = c::TAN;
            h.tube(
                &[
                    (p(0.0, 0.0, 0.0), 0.95),
                    (p(3.0, 5.0, 2.5), 0.95),
                    (p(6.5, 10.0, 3.0), 0.85),
                    (p(7.0, 16.0, 0.5), 0.5),
                ],
                horn,
            );
            for (from, to) in [
                (p(0.8, 1.6, 0.6), p(2.0, 5.5, -5.5)),
                (p(3.4, 5.8, 2.6), p(3.2, 11.0, -3.0)),
                (p(6.4, 9.8, 3.0), p(9.5, 13.5, 6.0)),
            ] {
                h.cone(from, to, 0.75, horn);
            }
        }
    }
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-0.5, 1.4, 1.6, 0.0, 0.6),
            (2.5, 1.8, 2.2, -0.8, 0.8),
            (4.5, 1.0, 1.3, -1.6, 0.5),
        ],
        if rein { pale } else { c::WHITE },
    );
    let l = Legs {
        x: 4.0,
        front: -11.5,
        back: 12.0,
        y: 24.0,
        w: 1.8,
        d: 2.1,
        coat,
        socks: if rein { pale } else { coat },
        sock: 0.5,
        paw: 1.25,
    };
    let mut s = beast(
        l,
        b,
        (v(0.0, 31.0, -14.0), h),
        (v(0.0, 31.0, 17.0), t),
        1.0,
        60.0,
    );
    // Hooves.
    for (role, _, m) in &mut s.parts {
        if matches!(role, Role::Leg(_)) {
            m.block(
                0.0,
                &[
                    (-24.05, 1.95, 2.85, 0.6, 0.75),
                    (-22.4, 1.95, 2.75, 0.6, 0.65),
                ],
                c::BLACK,
            );
        }
    }
    s
}
