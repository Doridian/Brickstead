//! The two halves of the receiver, controls and raised markings.

use super::*;

pub(super) fn receiver(m: &mut Model, skin: RifleSkin) {
    // The flat between the shoulders carries the lettering.
    m.block(
        0.,
        &[
            (-2.25, 1.625, 13.25, 0.375, 0.),
            (-2., 2., 13.5, 0.375, 0.),
            (1.375, 2., 13.5, 0.375, 0.),
            (2.375, 1.5, 13.375, 0.375, 0.),
            (2.625, 1.375, 13.25, 0.375, 0.),
        ],
        SATIN,
    );
    m.block(
        0.,
        &[
            (-4.875, 1.5, 12., 0.5, 0.75),
            (-4.625, 1.875, 12.25, 0.5, 0.5),
            (-3.875, 1.875, 12.75, 0.5, 0.),
            (-2.375, 1.875, 12.75, 0.5, 0.),
            (-2.25, 1.625, 12.5, 0.5, 0.),
        ],
        SATIN,
    );
    // A narrow land along the join and a boss for the rear plate.
    block(m, [0., -2.25, 0.], [3.625, 0.25, 26.], POLYMER);
    m.block(
        0.,
        &[
            (-3.75, 1.5, 0.625, 0.25, -12.625),
            (-2., 1.75, 0.875, 0.25, -12.625),
        ],
        SATIN,
    );
    port(m);
    magwell(m);
    controls(m);
    let ink = match skin {
        RifleSkin::Superbrick => c::WHITE,
        RifleSkin::BrickedUp => c::GOLD,
    };
    // On the right the same stamp sits on the raised dust cover.
    letters(m, super::super::brand(skin), [2.125, 2.375], 1.25, -5., ink);
    letters(
        m,
        "AR-15 CAL 5.56 BRICK",
        [2.125, 2.375],
        -0.5,
        -4.75,
        c::WHITE,
    );
    letters(m, "NO. 0043", [2.125; 2], -3.25, -8.5, c::WHITE);
    letters(m, "SAFE", [2.; 2], -2.875, 3.25, c::WHITE);
    // (On the right it would be under the deflector.)
    letters(m, "SEMI", [2.125, 1.], -1., 5.875, c::WHITE);
    letters(m, "GIGGLE", [2.; 2], -3.625, 9.5, c::RED);

    // The guard curves down from the well, then up into the grip.
    m.block(
        0.,
        &[
            (-8.25, 0.875, 0.375, 0.125, -4.),
            (-4.625, 0.875, 0.5, 0.125, -4.),
        ],
        SATIN,
    );
    let bow = [
        (-3.25, -7.75),
        (-2.5, -8.125),
        (-1.25, -8.375),
        (2.75, -8.375),
        (3.5, -8.125),
        (4., -7.625),
    ];
    let rings = bow.map(|(z, y)| {
        [
            (-0.875, -0.25),
            (0.875, -0.25),
            (0.875, 0.125),
            (-0.875, 0.125),
        ]
        .map(|(x, h)| Vec3::new(x, y + h, z))
        .to_vec()
    });
    m.loft(&rings, SATIN);
}

fn port(m: &mut Model) {
    block(m, [2., -0.125, -4.75], [0.25, 3.125, 16.25], POLYMER);
    block(m, [2.125, -0.125, -4.75], [0.25, 2.875, 15.875], SATIN);
    for z in [-10., -4.75, 0.5] {
        m.tube(
            &[
                (Vec3::new(2.25, -1.75, z - 2.125), 0.25),
                (Vec3::new(2.25, -1.75, z + 2.125), 0.25),
            ],
            EDGE,
        );
    }
    // Deflector tapers into the shoulder behind the cover.
    let outline = |y, reach| {
        vec![
            Vec3::new(1.875, y, 3.5),
            Vec3::new(reach, y, 4.),
            Vec3::new(reach, y, 4.625),
            Vec3::new(1.875, y, 6.875),
        ]
    };
    m.loft(
        &[
            outline(-1.625, 2.625),
            outline(0.875, 3.375),
            outline(1.5, 2.125),
        ],
        SATIN,
    );
    let from = Vec3::new(1.625, -0.375, 7.375);
    let along = Vec3::new(0.5, 0., 0.875);
    m.tube(
        &[
            (from, 1.),
            (from + along * 3.25, 1.),
            (from + along * 3.5, 0.75),
        ],
        SATIN,
    );
    m.tube(
        &[
            (from + along * 3.375, 0.625),
            (from + along * 4., 0.625),
            (from + along * 4.25, 0.875),
            (from + along * 4.625, 0.875),
        ],
        EDGE,
    );
}

fn magwell(m: &mut Model) {
    m.block(
        0.,
        &[
            (-8.5, 2., 4.75, 0.375, 7.75),
            (-4.75, 2., 4.75, 0.375, 7.75),
            (-4.375, 2., 4.5, 0.375, 7.875),
            (-2.375, 2., 4.5, 0.375, 7.875),
            (-2.25, 1.75, 4.375, 0.375, 7.875),
        ],
        SATIN,
    );
    m.block(
        0.,
        &[
            (-9., 2., 4.875, 0.375, 7.75),
            (-8.875, 2.375, 5., 0.375, 7.75),
            (-8.375, 2.375, 5., 0.375, 7.75),
            (-8., 2., 4.75, 0.375, 7.75),
        ],
        SATIN,
    );
    for x in [-2.125, 2.125] {
        block(m, [x, -6.5, -7.75], [0.25, 2., 4.5], c::RED);
        for z in [-9., -6.5] {
            block(m, [x, -5.25, z], [0.25, 0.5, 1.25], c::RED);
        }
    }
}

fn controls(m: &mut Model) {
    for side in [-1., 1.] {
        for (y, z, r) in [
            (-3., -12., 0.5),
            (-3., 11., 0.5),
            (-4., 0., 0.375),
            (-4.25, 2.5, 0.25),
        ] {
            let x = if z < 0. { 2.125 } else { 2. };
            pin(m, side * x, y, z, r, STEEL);
            if r > 0.375 {
                block(m, [side * (x + 0.25), y, z], [0.25, 0.625, 0.125], POLYMER);
            }
        }
    }
    // Paddle and serrated bolt catch on the left.
    block(m, [-2., -3.25, -3.25], [0.5, 1.75, 1.125], EDGE);
    block(m, [-2.25, -2.625, -3.25], [0.5, 1.125, 1.5], SATIN);
    for y in [-3., -2.625, -2.25] {
        block(m, [-2.625, y, -3.25], [0.25, 0.125, 1.25], EDGE);
    }
    // Release button inside its fence.
    for y in [-4.375, -2.625] {
        block(m, [2., y, -1.875], [0.5, 0.25, 2.5], SATIN);
    }
    block(m, [2., -3.5, -0.75], [0.5, 1.5, 0.25], SATIN);
    pin(m, 2.125, -3.5, -2., 0.625, EDGE);
    for y in [-3.75, -3.5, -3.25] {
        block(m, [2.5, y, -2.], [0.25, 0.125, 0.75], SATIN);
    }
}
