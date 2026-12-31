//! Moulded grip, buffer tube and open triangular stock.

use super::*;

pub(super) fn grip(m: &mut Model) {
    m.block(
        0.,
        &[
            (-20., 1.625, 2.5, 0.625, -11.),
            (-19.5, 1.875, 3., 0.625, -11.),
            (-18., 1.75, 2.75, 0.625, -10.75),
            (-14., 2., 3., 0.75, -9.5),
            (-9., 1.75, 2.75, 0.625, -8.),
            (-6., 1.5, 2.375, 0.5, -6.875),
            (-5.125, 1.625, 2.75, 0.5, -6.875),
            (-4.625, 1.625, 3.375, 0.5, -7.25),
        ],
        POLYMER,
    );
    // Stagger the stipple, following the palm swell. Each pip is just
    // four little triangular facets, based on the flat of the grip.
    for row in 0..11 {
        let y = -9.5 - row as f32 * 0.875;
        let w = 2. - (y + 14.).abs() * if y < -14. { 0.0625 } else { 0.05 };
        let z = 8. - (y + 9.) * 0.3125;
        for col in 0..4 {
            let centre =
                z + (col as f32 - 1.5) * 0.875 + if row % 2 == 0 { 0.1875 } else { -0.1875 };
            for side in [-1., 1.] {
                let tip = Vec3::new(side * (w + 0.25), y, centre);
                let base = [(0., -0.375), (0.375, 0.), (0., 0.375), (-0.375, 0.)]
                    .map(|(dy, dz)| Vec3::new(side * (w - 0.125), y + dy, centre + side * dz));
                for i in 0..4 {
                    m.quad([base[i], base[(i + 1) % 4], tip, tip], POLYMER);
                }
            }
        }
    }
    // Backstrap and transverse ridges.
    m.block(
        0.,
        &[
            (-18.75, 1., 0.375, 0.25, -13.5),
            (-14., 1.25, 0.5, 0.25, -12.375),
            (-8., 1., 0.375, 0.25, -10.25),
        ],
        POLYMER,
    );
    for i in 0..9 {
        let y = -9. - i as f32;
        let z = if y >= -14. {
            10.75 - (y + 8.) * 0.375
        } else {
            13. - (y + 14.) * 0.25
        };
        block(m, [0., y, z], [2.25, 0.375, 0.5], POLYMER);
    }
}

pub(super) fn stock(m: &mut Model) {
    // Buffer tube, its end plate and castellations.
    lathe(m, 0., 12, &[(13., 1.5), (27.5, 1.5)], SATIN);
    lathe(
        m,
        0.,
        16,
        &[
            (13.5, 1.5),
            (13.5, 2.125),
            (13.875, 2.125),
            (14., 1.875),
            (14., 1.5),
        ],
        STEEL,
    );
    m.block(
        0.,
        &[
            (-3.25, 1., 0.25, 0.125, -13.75),
            (-1., 1.625, 0.25, 0.125, -13.75),
        ],
        STEEL,
    );
    lathe(
        m,
        0.,
        16,
        &[
            (14.125, 1.5),
            (14.125, 1.875),
            (15.625, 1.875),
            (15.75, 1.75),
            (15.75, 1.5),
        ],
        STEEL,
    );
    knurl(m, Vec3::Z * 14.5, Vec3::Z, 0.875, 2.125, 8, STEEL);
    block(m, [0., -1.5, 22.], [1.5, 0.625, 13.], POLYMER);
    block(m, [0., 0., 21.], [3., 1.125, 10.], SATIN);
    letters(m, "1 3 5 6 0 1", [1.625; 2], 0.5, 21., c::WHITE);

    m.block(
        0.,
        &[
            (-2.5, 1.625, 8.625, 0.375, -35.5),
            (-2., 2., 9., 0.375, -35.5),
            (1., 2., 9., 0.375, -35.5),
            (1.75, 2.125, 9., 0.5, -35.5),
            (2.5, 1.625, 8.75, 0.375, -35.5),
        ],
        POLYMER,
    );
    m.block(
        0.,
        &[
            (-12., 1.25, 1.375, 0.25, -42.375),
            (-11.5, 1.625, 1.625, 0.375, -42.25),
            (-2.25, 1.625, 2.625, 0.375, -29.25),
            (-1.5, 1.5, 2.625, 0.25, -29.25),
        ],
        POLYMER,
    );
    m.block(
        0.,
        &[
            (-12.875, 1.75, 1.25, 0.375, -43.25),
            (-12.375, 2., 1.75, 0.375, -43.),
            (-2., 2., 1.375, 0.375, -43.125),
        ],
        POLYMER,
    );
    m.block(
        0.,
        &[
            (-13., 1.875, 0.625, 0.25, -45.),
            (-12.625, 2.25, 0.875, 0.25, -45.),
            (2.25, 2.25, 0.875, 0.25, -45.),
            (2.625, 1.875, 0.625, 0.25, -45.),
        ],
        POLYMER,
    );
    for i in 0..14 {
        block(m, [0., 1.5 - i as f32, 45.875], [3.75, 0.375, 0.5], POLYMER);
    }
    for side in [-1., 1.] {
        for z in [29., 37., 41.] {
            let r = if z == 37. { 0.75 } else { 0.375 };
            pin(
                m,
                side * 2.125,
                -0.625,
                z,
                r,
                if z == 37. { EDGE } else { STEEL },
            );
            pin(m, side * 2.25, -0.625, z, r * 0.6, POLYMER);
        }
        for i in 0..5 {
            block(
                m,
                [side * 2., -0.5, 31. + i as f32],
                [0.5, 1.75, 0.375],
                SATIN,
            );
        }
    }
}
