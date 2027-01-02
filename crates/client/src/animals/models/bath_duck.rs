//! The bath duck: a toy, as large as a bath, moulded in two halves and with a
//! valve at the back. It looks straight ahead.

use super::*;

pub fn bath_duck() -> Shape {
    let (rubber, bill) = (c::YELLOW, c::ORANGE);
    let mut b = Model::default();
    // Round and wide, its breast out before it, flat underneath.
    b.hull(
        0.0,
        &[
            (-23.0, 9.0, 6.0, 15.0, 4.0),
            (-19.0, 15.0, 10.5, 12.5, 6.0),
            (-8.0, 20.0, 12.5, 12.5, 7.0),
            (6.0, 20.5, 12.0, 12.0, 7.0),
            (17.0, 15.0, 9.5, 13.5, 5.5),
            (23.0, 8.0, 5.0, 17.0, 3.0),
        ],
        rubber,
    );
    // The seam all round it.
    b.hull(
        0.0,
        &[
            (-20.0, 15.4, 0.6, 11.0, 0.3),
            (-8.0, 21.0, 0.6, 11.0, 0.3),
            (6.0, 21.5, 0.6, 11.0, 0.3),
            (18.0, 14.6, 0.6, 11.0, 0.3),
        ],
        c::GOLD,
    );
    // Its wings, moulded on, and studs down its back.
    for side in [-1.0, 1.0] {
        b.hull(
            19.0 * side,
            &[
                (-7.0, 2.4, 3.0, 15.0, 1.0),
                (2.0, 3.4, 5.6, 15.5, 1.6),
                (12.0, 2.6, 3.4, 18.0, 1.0),
                (17.0, 1.4, 1.4, 20.5, 0.5),
            ],
            rubber,
        );
    }
    b.studs(&[(1.0, 25.0), (9.0, 24.4)], 5.0, 2.6, rubber);
    // Its tail up, and the valve under it.
    b.cone(v(0.0, 19.0, 19.0), v(0.0, 29.0, 29.0), 5.0, rubber);
    b.cube(v(0.0, 12.0, 23.6), v(2.2, 2.2, 1.4), c::WHITE);

    let mut h = Model::default();
    let skull = [
        (-4.0, 8.0),
        (0.0, 11.4),
        (6.0, 12.8),
        (12.0, 11.6),
        (17.0, 7.4),
        (19.0, 3.0),
    ];
    h.turned(0.0, &skull, rubber);
    // A bill that's always smiling a little.
    h.hull(
        0.0,
        &[
            (-20.5, 4.2, 1.0, 5.0, 0.5),
            (-16.0, 6.4, 1.7, 4.6, 0.8),
            (-10.0, 6.8, 2.6, 4.8, 1.0),
        ],
        bill,
    );
    h.hull(
        0.0,
        &[
            (-18.0, 3.4, 0.9, 2.2, 0.4),
            (-14.0, 5.2, 1.2, 2.0, 0.5),
            (-9.0, 5.6, 1.6, 2.2, 0.6),
        ],
        c::CORAL,
    );
    // Painted eyes, wide open, and a little too far apart.
    for side in [-1.0, 1.0] {
        h.cube(v(6.2 * side, 10.6, -10.6), v(2.7, 3.3, 1.2), c::WHITE);
        h.cube(v(6.0 * side, 10.2, -11.9), v(1.6, 2.2, 0.5), c::BLACK);
        h.cube(v(5.5 * side, 11.4, -12.5), v(0.5, 0.6, 0.3), c::WHITE);
    }
    Shape {
        gait: Gait::Still,
        parts: vec![
            (Role::Body, DVec3::ZERO, b),
            (Role::Head, DVec3::new(0.0, 24.0, -9.0), h),
        ],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 12.0,
        top: 43.0,
    }
}
