//! The open handguard, its barrel and the two rows of studs.

use super::*;

pub(super) fn front(m: &mut Model) {
    lathe(
        m,
        0.,
        12,
        &[
            (-49.75, 0.75),
            (-47.75, 0.75),
            (-47.5, 0.875),
            (-39., 0.875),
            (-38.75, 1.),
            (-30., 1.),
            (-29.75, 1.125),
            (-14., 1.125),
        ],
        STEEL,
    );
    // Gas block and the thin tube above the barrel, visible through the slots.
    lathe(
        m,
        0.,
        12,
        &[(-40., 1.), (-39.75, 1.375), (-38., 1.375), (-37.75, 1.)],
        SATIN,
    );
    block(m, [0., 1.375, -38.875], [1.375, 1.125, 1.75], SATIN);
    lathe(m, 1.625, 8, &[(-38.5, 0.25), (-14., 0.25)], EDGE);
    lathe(
        m,
        0.,
        16,
        &[
            (-15.25, 1.125),
            (-15.25, 2.375),
            (-14.875, 2.5),
            (-13.75, 2.5),
            (-13.5, 2.125),
            (-13.5, 0.),
        ],
        STEEL,
    );
    knurl(m, Vec3::NEG_Z * 14.875, Vec3::Z, 1., 2.75, 12, STEEL);
    cage(m);
    guard(m);
    rail(m);
}

/// The front and rear rims join the six bars of the cage.
fn cage(m: &mut Model) {
    lathe(
        m,
        0.,
        12,
        &[
            (-53.625, 0.75),
            (-54.25, 0.75),
            (-54.25, 1.125),
            (-54., 1.375),
            (-53.625, 1.375),
            (-53.625, 0.75),
        ],
        SATIN,
    );
    lathe(
        m,
        0.,
        12,
        &[
            (-49., 0.),
            (-49., 0.75),
            (-50.5, 0.75),
            (-50.5, 1.375),
            (-49.375, 1.375),
            (-49., 1.),
        ],
        SATIN,
    );
    for k in 0..6 {
        let ring = |z| {
            let p = |i, r| {
                let (s, c) = (TAU * (2 * k + i) as f32 / 12.).sin_cos();
                Vec3::new(c * r, s * r, z)
            };
            vec![p(0, 0.75), p(0, 1.375), p(1, 1.375), p(1, 0.75)]
        };
        m.loft(&[ring(-53.625), ring(-50.5)], SATIN);
    }
}

fn guard(m: &mut Model) {
    // Each flat has local coordinates across it, along the bore, and
    // inwards. Neighbouring flats share both outer and inner corners.
    for i in 0..8 {
        let (s, c) = (TAU * i as f32 / 8.).sin_cos();
        let n = Vec3::new(c, s, 0.);
        let across = Vec3::new(-s, c, 0.);
        let at = |u: f32, z: f32, d: f32| {
            let half = if i % 2 == 0 {
                1. - d * 0.5
            } else {
                (0.75 - d * 0.25) * std::f32::consts::SQRT_2
            };
            let radius = if i % 2 == 0 {
                2.5 - d
            } else {
                (1.75 - d * 0.75) * std::f32::consts::SQRT_2
            };
            n * radius + across * (u * half) + Vec3::Z * z
        };
        let start = -40.5;
        let end = -15.;
        for z in [start, end] {
            let mut q = [
                at(-1., z, 0.),
                at(1., z, 0.),
                at(1., z, 0.5),
                at(-1., z, 0.5),
            ];
            if z == start {
                q.reverse();
            }
            m.quad(q, EDGE);
        }
        let panel = |m: &mut Model, l, r, a, b| {
            m.quad(
                [at(l, a, 0.), at(r, a, 0.), at(r, b, 0.), at(l, b, 0.)],
                SATIN,
            );
            m.quad(
                [at(l, b, 0.5), at(r, b, 0.5), at(r, a, 0.5), at(l, a, 0.5)],
                POLYMER,
            );
        };
        if i == 2 || i == 6 {
            panel(m, -1., 1., start, end);
            continue;
        }
        panel(m, -1., -0.625, start, end);
        panel(m, 0.625, 1., start, end);
        let mut last = start;
        for slot in 0..5 {
            let z = -37.75 + slot as f32 * 5.;
            panel(m, -0.625, 0.625, last, z - 1.875);
            last = z + 1.875;
            let rim = |w: f32, h: f32, d: f32| {
                [
                    at(-w, z - h, d),
                    at(w, z - h, d),
                    at(w, z + h, d),
                    at(-w, z + h, d),
                ]
            };
            let outside = rim(0.625, 1.875, 0.);
            let lip = rim(0.5, 1.625, 0.25);
            let inside = rim(0.625, 1.875, 0.5);
            for j in 0..4 {
                let k = (j + 1) % 4;
                m.quad([outside[j], outside[k], lip[k], lip[j]], EDGE);
                m.quad([lip[j], lip[k], inside[k], inside[j]], SATIN);
            }
        }
        panel(m, -0.625, 0.625, last, end);
    }
    for side in [-1., 1.] {
        pin(m, side * 2.625, 0., -15.5, 0.5, STEEL);
        pin(m, side * 2.75, 0., -15.5, 0.25, POLYMER);
    }
}

fn rail(m: &mut Model) {
    m.block(
        0.,
        &[
            (2.375, 1.25, 27., 0.25, 13.5),
            (2.75, 1.875, 27., 0.25, 13.5),
            (2.875, 1.875, 27., 0.25, 13.5),
        ],
        SATIN,
    );
    for i in 0..42 {
        let z = -39.625 + i as f32 * 1.25;
        if (-38.5..=-31.5).contains(&z) || (-5.25..=1.25).contains(&z) {
            continue;
        }
        for x in [-0.75, 0.75] {
            // Octagonal studs, open where they meet the rail.
            let top = std::array::from_fn::<_, 8, _>(|k| {
                let (s, c) = (TAU * (k as f32 + 0.5) / 8.).sin_cos();
                Vec3::new(x + 0.45 * c, 3.125, z - 0.45 * s)
            });
            let h = Vec3::Y * 0.25;
            for i in 0..8 {
                let (a, b) = (top[i], top[(i + 1) % 8]);
                m.quad([a - h, b - h, b, a], SATIN);
            }
            for i in [1, 3, 5] {
                m.quad([top[0], top[i], top[i + 1], top[i + 2]], SATIN);
            }
        }
    }
    illuminator(m);
}

/// The laser and lamp in their tan housing, clamped over the studs.
fn illuminator(m: &mut Model) {
    // Clamp and its thumb screw.
    m.block(
        0.,
        &[
            (2.5, 2.125, 3.25, 0.25, 35.),
            (3.125, 2.125, 3.25, 0.25, 35.),
            (3.375, 1.625, 3.25, 0.25, 35.),
        ],
        SATIN,
    );
    pin(m, 2.375, 2.875, -35., 0.625, EDGE);
    pin(m, 2.625, 2.875, -35., 0.375, SATIN);
    // A low body, stepped down towards the muzzle, with bevelled shoulders.
    m.block(
        0.,
        &[
            (3.375, 2., 4., 0.375, 34.75),
            (3.625, 2.125, 4.125, 0.375, 34.75),
            (4.75, 2.125, 4.125, 0.375, 34.75),
            (5.125, 1.75, 3.75, 0.375, 34.75),
        ],
        FLAT_EARTH,
    );
    // Lamp and laser side by side at the front, each in its tube.
    for (x, r) in [(-1., 0.875), (1.125, 0.625)] {
        let at = |z| Vec3::new(x, 4.25, z);
        m.tube(&[(at(-38.5), r), (at(-39.875), r)], FLAT_EARTH);
        m.tube(&[(at(-39.75), r - 0.125), (at(-40.125), r - 0.125)], SATIN);
        m.tube(
            &[(at(-40.), r - 0.25), (at(-40.25), r - 0.25)],
            c::SMOKED_LENS,
        );
    }
    // Battery cap behind, with its slot, and the socket for a switch.
    let cap = |z| Vec3::new(-1., 4.25, z);
    m.tube(
        &[
            (cap(-30.75), 0.875),
            (cap(-30.125), 0.875),
            (cap(-30.), 0.75),
        ],
        SATIN,
    );
    block(m, [-1., 4.25, -30.], [1., 0.25, 0.25], EDGE);
    let socket = |z| Vec3::new(1.125, 4., z);
    m.tube(&[(socket(-30.75), 0.5), (socket(-30.25), 0.5)], EDGE);
    m.tube(&[(socket(-30.5), 0.25), (socket(-30.125), 0.25)], POLYMER);
    // Rubber button in a raised ring, mode knob, and the zeroing screws.
    m.turned(-33., &[(5., 0.875), (5.25, 0.75)], FLAT_EARTH);
    m.turned(-33., &[(5.125, 0.5), (5.375, 0.375)], POLYMER);
    m.turned(-36.5, &[(5., 0.75), (5.5, 0.625)], SATIN);
    block(m, [0., 5.5, -36.5], [0.25, 0.25, 1.125], EDGE);
    for side in [-1., 1.] {
        pin(m, side * 2., 4.25, -37.75, 0.375, SATIN);
        pin(m, side * 2., 4.25, -31.625, 0.25, EDGE);
    }
    letters(m, "DO NOT LICK", [2.25; 2], 4.75, -34.75, c::BLACK);
}
