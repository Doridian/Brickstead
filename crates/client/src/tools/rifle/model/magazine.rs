//! A curved magazine. Distances down it are measured along its centre arc.

use super::*;
use glam::{DQuat, DVec3};

const RADIUS: f64 = 21.;
const TOP: f32 = 1.875;
const BOTTOM: f32 = 8.125;

/// The radial direction is local Z. Above the seat the neck is straight.
fn frame(distance: f64) -> (DVec3, DQuat) {
    let turn = DQuat::from_rotation_x(distance.max(0.) / RADIUS);
    let centre = (turn * DVec3::Z - DVec3::Z) * RADIUS - DVec3::Y * distance.min(0.);
    (centre, turn)
}

fn point(distance: f32, x: f32, z: f32) -> Vec3 {
    // Cut the lower ends of the concentric arcs almost level where
    // they meet the plate. The outside arc ends a little sooner.
    let mut arc = f64::from(distance);
    if distance > BOTTOM {
        let depth = RADIUS * (arc / RADIUS).sin() + 0.125 * f64::from(z);
        let cut = RADIUS * (depth / (RADIUS + f64::from(z))).asin();
        let blend = ((distance - BOTTOM) / (12.75 - BOTTOM)).min(1.);
        arc += f64::from(blend) * (cut - arc);
    }
    let (at, turn) = frame(arc);
    (at + turn * DVec3::new(x.into(), 0., z.into())).as_vec3()
}

pub(in super::super) fn glint(n: u8) -> (DVec3, DQuat) {
    frame(2.75 + f64::from(n) * 1.125)
}

/// Two rounds side on, as much of them as the narrow sight glass shows.
pub(super) fn brass() -> Model {
    let mut m = Model::default();
    for side in [-1.0_f32, 1.] {
        let p = |x: f32, y, z: f32| Vec3::new(side * x, y, side * z);
        for top in [0.5, 0.] {
            let round = [(0., 1.25), (-0.125, 1.5), (-0.375, 1.5), (-0.5, 1.25)];
            for pair in round.windows(2) {
                let [(a, x), (b, w)] = [pair[0], pair[1]];
                m.quad(
                    [
                        p(x, top + a, -0.5),
                        p(x, top + a, 0.5),
                        p(w, top + b, 0.5),
                        p(w, top + b, -0.5),
                    ],
                    c::GOLD,
                );
            }
        }
    }
    m
}

pub(super) fn body() -> Model {
    let mut m = Model::default();
    let sections = [-1.25, 0., TOP, 3.5, 5., 6.5, BOTTOM, 9.75, 11.5, 13.];
    // From the front corner to the back on either cheek. Reverse the
    // second cheek to keep the outside facing out.
    for pair in sections.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        for side in [-1.0_f32, 1.] {
            let mut strip = |(x, z), (w, t), ink| {
                let p = |d, x: f32, z: f32| point(d, x * side, z * side);
                m.quad([p(a, x, z), p(a, w, t), p(b, w, t), p(b, x, z)], ink);
            };
            strip((-1., -3.5), (1., -3.5), POLYMER);
            strip((1., -3.5), (1.5, -3.), POLYMER);
            strip((1.5, 3.), (1., 3.5), POLYMER);
            let window = a >= TOP && b <= BOTTOM;
            if b <= 0. {
                strip((1.5, -3.), (1.5, 3.), POLYMER);
                continue;
            }
            for dir in [-1.0_f32, 1.] {
                let profile = [
                    (0.875, 1.5),
                    (2., 1.5),
                    (2.125, 1.75),
                    (2.5, 1.75),
                    (2.625, 1.5),
                    (3., 1.5),
                ];
                for edge in profile.windows(2) {
                    let [(z, x), (t, w)] = [edge[0], edge[1]];
                    if dir > 0. {
                        strip((x, z), (w, t), POLYMER);
                    } else {
                        strip((w, -t), (x, -z), POLYMER);
                    }
                }
            }
            if window {
                strip((1.5, -0.875), (1.625, -0.75), SATIN);
                strip((1.625, -0.75), (1.125, -0.625), SATIN);
                strip((1.125, -0.625), (1.125, 0.625), c::SMOKED_LENS);
                strip((1.125, 0.625), (1.625, 0.75), SATIN);
                strip((1.625, 0.75), (1.5, 0.875), SATIN);
            } else {
                strip((1.5, -0.875), (1.5, 0.875), POLYMER);
            }
        }
    }
    for side in [-1.0_f32, 1.] {
        // The raised ribs stop where the straight neck begins.
        for z in [-2.3125, 2.3125] {
            let p = |x: f32, offset: f32| point(0., side * x, z + side * offset);
            m.quad(
                [
                    p(1.5, 0.3125),
                    p(1.75, 0.1875),
                    p(1.75, -0.1875),
                    p(1.5, -0.3125),
                ],
                POLYMER,
            );
        }
        for (d, dir) in [(TOP, -1.), (BOTTOM, 1.)] {
            // The end wall and lip join the side rails at their peaks.
            let p = |k: f32, x, z: f32| point(d + dir * k, x * side, z * dir * side);
            let a = p(0., 1.125, -0.625);
            let b = p(0., 1.125, 0.625);
            let c = p(0., 1.625, 0.75);
            let e = p(0., 1.625, -0.75);
            let f = p(0.25, 1.5, -0.875);
            let g = p(0.25, 1.5, 0.875);
            m.quad([a, b, c, e], SATIN);
            m.quad([e, c, g, f], SATIN);
            m.quad([e, f, p(0., 1.5, -0.875), p(0., 1.5, -0.875)], SATIN);
            m.quad([c, p(0., 1.5, 0.875), g, g], SATIN);
        }
        m.block(
            side * 1.125,
            &[
                (1.375, 0.375, 2.875, 0.25, 0.),
                (1.875, 0.375, 2.625, 0.25, 0.),
                (2.125, 0.375, 2.5, 0.25, 0.),
            ],
            SATIN,
        );
    }
    // A dark follower under the feed lips even while the magazine is out.
    m.block(
        0.,
        &[(1.25, 1.5, 3.5, 0.5, 0.), (1.375, 1.375, 3.375, 0.375, 0.)],
        POLYMER,
    );
    let plate = |d, w: f32, h: f32| {
        [
            (w, h - 0.375),
            (w - 0.375, h),
            (0.375 - w, h),
            (-w, h - 0.375),
            (-w, 0.375 - h),
            (0.375 - w, -h),
            (w - 0.375, -h),
            (w, 0.375 - h),
        ]
        .map(|(x, z)| point(d, x, z))
        .to_vec()
    };
    m.loft(
        &[
            plate(12.75, 1.75, 3.75),
            plate(13., 1.875, 3.875),
            plate(13.5, 1.875, 3.875),
            plate(13.75, 1.625, 3.625),
        ],
        POLYMER,
    );
    m
}
