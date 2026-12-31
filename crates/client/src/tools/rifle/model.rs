//! The bore points along -Z. The small parts are separate meshes with
//! their origins at the pivots, so moving them never remeshes the rifle.

use std::f32::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::protocol::RifleSkin;
use brickstead_common::shape::Colour;
use glam::Vec3;

use crate::avatar::Model;
use crate::ui::font;

pub(super) const MAG: usize = 2;
pub(super) const BRASS: usize = 3;
pub(super) const BOLT: usize = 4;
pub(super) const LEVER: usize = 5;
pub(super) const TRIGGER: usize = 6;
pub(super) const FLASH: usize = 7;
/// What's seen of the optic with the eye behind it.
pub(super) const SIGHT: usize = 8;
pub(crate) const PARTS: usize = 9;
/// Lighter than the black, and without plain dark grey's plaster.
const GREY: Colour = c::ASPHALT;
pub(super) const AXIS: f32 = 8.5;
pub(super) const BORE: f32 = 3.0;
/// How far before its middle the eyepiece ends.
pub(super) const SIGHT_FRONT: f32 = 1.5;

pub(crate) fn parts() -> [Model; PARTS] {
    let mut bolt = Model::default();
    block(&mut bolt, [0., 0., 0.], [3.5, 0.75, 5.], c::METAL);
    block(&mut bolt, [0., 0., 2.5], [6., 1., 1.25], GREY);
    for i in -2..=2 {
        block(
            &mut bolt,
            [i as f32, 0., 3.125],
            [0.375, 1., 0.25],
            c::BLACK,
        );
    }
    let mut lever = Model::default();
    for side in [-1., 1.] {
        pin(&mut lever, side * 2.125, 0., 0., 0.625, c::METAL);
        block(
            &mut lever,
            [side * 2.5, 0., -0.875],
            [0.5, 0.625, 2.25],
            c::BLACK,
        );
        block(
            &mut lever,
            [side * 2.75, 0., -1.75],
            [0.25, 0.375, 0.5],
            c::WHITE,
        );
    }
    let mut trigger = Model::default();
    trigger.tube(
        &[
            (Vec3::ZERO, 0.25),
            (Vec3::new(0., -1.5, -0.125), 0.25),
            (Vec3::new(0., -2.5, -0.75), 0.2),
        ],
        c::METAL,
    );
    let mut brass = Model::default();
    for x in [-1.5, 1.5] {
        block(&mut brass, [x, 0., 0.], [0.25, 0.75, 0.875], c::GOLD);
    }
    let mut flash = Model::default();
    flash.tube(
        &[
            (Vec3::ZERO, 0.5),
            (Vec3::NEG_Z * 2., 1.4),
            (Vec3::NEG_Z * 6., 0.2),
        ],
        c::LAMP,
    );
    for v in [Vec3::Y, Vec3::X, Vec3::NEG_X, Vec3::NEG_Y] {
        flash.tube(
            &[(Vec3::NEG_Z, 0.625), (v * 2.5 - Vec3::Z * 3.0, 0.125)],
            c::YELLOW,
        );
    }
    [
        rifle(RifleSkin::Superbrick),
        rifle(RifleSkin::BrickedUp),
        magazine(),
        brass,
        bolt,
        lever,
        trigger,
        flash,
        sight(),
    ]
}

fn block(m: &mut Model, [x, y, z]: [f32; 3], [w, h, d]: [f32; 3], ink: Colour) {
    let level = |y| (y, w * 0.5, d * 0.5, 0., -z);
    m.block(x, &[level(y - h * 0.5), level(y + h * 0.5)], ink);
}

fn pin(m: &mut Model, x: f32, y: f32, z: f32, radius: f32, ink: Colour) {
    m.tube(
        &[
            (Vec3::new(x - 0.25, y, z), radius),
            (Vec3::new(x + 0.25, y, z), radius),
        ],
        ink,
    );
}

/// A line on each cheek, reading from the muzzle on the left and from
/// the stock on the right. One pixel is one or two mesh units.
fn letters(m: &mut Model, text: &str, [width, top, z]: [f32; 3], px: f32, ink: Colour) {
    for side in [-1., 1.] {
        for (col, ch) in text.chars().enumerate() {
            for y in 0..8 {
                let mut x = 0;
                while x < 5 {
                    if !font::lit(ch, x, y) {
                        x += 1;
                        continue;
                    }
                    let begin = x;
                    while font::lit(ch, x, y) {
                        x += 1
                    }
                    let at = |k: usize, j: usize| {
                        Vec3::new(
                            side * width,
                            top - j as f32 * px,
                            z - side * ((col * 6 + k) as f32 - text.len() as f32 * 3.) * px,
                        )
                    };
                    m.quad(
                        [at(begin, y + 1), at(x, y + 1), at(x, y), at(begin, y)],
                        ink,
                    );
                }
            }
        }
    }
}

fn rifle(skin: RifleSkin) -> Model {
    let mut m = Model::default();
    // Upper and lower receiver and the lip round the magazine.
    block(&mut m, [0., 0., 0.], [4., 5., 27.], c::BLACK);
    block(&mut m, [0., 2.25, 0.], [4.125, 1.0, 27.], GREY);
    block(&mut m, [0., -3.625, -0.5], [3.75, 2.25, 25.], c::BLACK);
    block(&mut m, [0., -5.625, -7.75], [4., 6.25, 9.5], GREY);
    block(&mut m, [0., -8.5, -7.75], [4.5, 1., 10.], c::BLACK);
    let ink = match skin {
        RifleSkin::Superbrick => c::WHITE,
        RifleSkin::BrickedUp => c::GOLD,
    };
    letters(&mut m, super::brand(skin), [2.125, 1.625, -1.], 0.25, ink);
    letters(
        &mut m,
        "AR-15 CAL 5.56 BRICK",
        [2.125, -0.5, -4.75],
        0.125,
        c::WHITE,
    );
    letters(&mut m, "NO. 0043", [2.125, -3.25, -8.5], 0.125, c::WHITE);
    letters(&mut m, "SEMI", [2., -2.875, 3.25], 0.125, c::WHITE);
    letters(&mut m, "GIGGLE", [2., -3.625, 9.5], 0.125, c::RED);
    for x in [-2.125, 2.125] {
        block(&mut m, [x, -6.5, -7.75], [0.25, 2., 4.5], c::RED);
        for z in [-9., -6.5] {
            block(&mut m, [x, -5.375, z], [0.25, 0.625, 1.25], c::RED);
        }
        for (y, z) in [(-3., -12.), (-3., 11.), (-4., 0.), (0., 12.5)] {
            pin(&mut m, x, y, z, 0.375, c::METAL);
        }
    }
    // Trigger guard, sloping grip and its raised dots.
    block(&mut m, [0., -8.25, 0.5], [1.75, 0.5, 7.5], GREY);
    block(&mut m, [0., -6.5, 4.], [1.75, 4., 0.625], c::BLACK);
    m.block(
        0.,
        &[
            (-20., 1.625, 2.5, 0.625, -11.),
            (-19., 1.875, 3., 0.5, -11.),
            (-4.5, 1.625, 2.5, 0.5, -6.25),
        ],
        c::BLACK,
    );
    for i in 0..9 {
        let y = -9. - i as f32;
        for j in 0..4 {
            let z = 6.25 - (y + 4.5) * 0.32 + j as f32 - 1.5;
            for x in [-1.75, 1.75] {
                block(&mut m, [x, y, z], [0.375, 0.5, 0.5], GREY);
            }
        }
    }
    stock(&mut m);
    front(&mut m);
    optic(&mut m);
    m
}

fn stock(m: &mut Model) {
    let at = |z| Vec3::new(0., 0., z);
    m.tube(&[(at(13.), 1.5), (at(31.), 1.5)], GREY);
    for z in [14., 15., 27.] {
        m.tube(&[(at(z), 2.), (at(z + 0.625), 2.)], c::METAL);
    }
    letters(m, "1 3 5 6 0 1", [1.5, 0.5, 21.], 0.125, c::WHITE);
    block(m, [0., 0., 35.5], [4., 4.5, 18.], c::BLACK);
    block(m, [0., 1.75, 35.5], [4.25, 1.625, 18.], GREY);
    block(m, [0., -5.25, 44.], [4., 15., 2.], c::BLACK);
    block(m, [0., -5.25, 45.], [4.25, 15.5, 1.], GREY);
    m.block(
        0.,
        &[
            (-12., 1.5, 1.75, 0.25, -42.),
            (-1.5, 1.5, 2.75, 0.25, -29.5),
        ],
        c::BLACK,
    );
    for x in [-2., 2.] {
        for z in [29., 37., 41.] {
            pin(m, x, -0.5, z, 0.5, c::METAL);
        }
        for i in 0..5 {
            block(m, [x, -0.5, 31. + i as f32], [0.25, 1.75, 0.375], GREY);
        }
    }
}

fn front(m: &mut Model) {
    let at = |z| Vec3::new(0., 0., z);
    m.tube(&[(at(-51.), 0.875), (at(-13.), 0.875)], c::METAL);
    m.tube(&[(at(-15.), 2.5), (at(-13.5), 2.5)], c::METAL);
    m.tube(&[(at(-54.), 1.25), (at(-49.), 1.25)], c::BLACK);
    m.tube(&[(at(-54.25), 0.75), (at(-54.), 0.75)], GREY);
    for x in [-1.125, 1.125] {
        for z in [-53., -51.75, -50.5] {
            block(m, [x, 0., z], [0.25, 1.25, 0.5], GREY);
        }
    }
    // Leave slots right through to the metal barrel.
    for y in [-1.875, 1.875] {
        block(m, [0., y, -27.5], [4.25, 1.5, 26.], c::BLACK);
    }
    for x in [-2., 2.] {
        for y in [-0.875, 0.875] {
            block(m, [x, y, -27.5], [0.75, 0.625, 26.], GREY);
        }
        for i in 0..=5 {
            block(
                m,
                [x, 0., -39.75 + i as f32 * 4.875],
                [0.75, 2.5, 1.5],
                GREY,
            );
        }
    }
    // Twin rows, including under the mounts.
    block(m, [0., 2.625, -13.5], [3.75, 0.5, 54.], c::BLACK);
    for i in 0..27 {
        for x in [-1., 1.] {
            let at = |y| Vec3::new(x, y, -39.5 + i as f32 * 2.);
            m.tube(&[(at(2.875), 0.75), (at(3.5), 0.75)], GREY);
        }
    }
    block(m, [0., 4.375, -35.], [4., 1.75, 9.], c::TAN);
    letters(m, "DO NOT LICK", [2.125, 4.875, -35.], 0.125, c::BLACK);
    for z in [-38., -32.] {
        m.turned(z, &[(5.25, 0.625), (5.625, 0.625)], c::BLACK);
    }
}

/// Rings round the open bore: from, to, how far out, and the colour. Both
/// rims and the inside wall can be seen.
fn rings(m: &mut Model, all: &[(f32, f32, f32, Colour)]) {
    for &(a, b, r, ink) in all {
        for i in 0..32 {
            let p = |j, radius: f32, z| {
                let (s, c) = (TAU * j as f32 / 32.).sin_cos();
                Vec3::new(c * radius, AXIS + s * radius, z)
            };
            let j = i + 1;
            m.quad([p(i, r, a), p(j, r, a), p(j, r, b), p(i, r, b)], ink);
            m.quad(
                [p(i, BORE, b), p(j, BORE, b), p(j, BORE, a), p(i, BORE, a)],
                c::BLACK,
            );
            m.quad([p(i, r, b), p(j, r, b), p(j, BORE, b), p(i, BORE, b)], ink);
            m.quad([p(i, r, a), p(i, BORE, a), p(j, BORE, a), p(j, r, a)], ink);
        }
    }
}

fn optic(m: &mut Model) {
    block(m, [0., 3.875, -2.], [4.75, 0.75, 8.], GREY);
    block(m, [0., 4.875, -2.], [3., 1.5, 6.], c::BLACK);
    rings(
        m,
        &[
            (-8., -6., 3.625, c::BLACK),
            (-6., 1.5, 3.375, GREY),
            (1.5, 4., 3.625, c::BLACK),
            (4., 4.5, 3.75, GREY),
        ],
    );
    m.turned(-2., &[(11.75, 1.), (13., 1.)], c::BLACK);
    m.turned(-2., &[(13., 0.75), (13.25, 0.75)], c::METAL);
    for x in [-3.625, 3.625] {
        pin(m, x, AXIS, -2., 1.125, c::BLACK);
        pin(m, x * 1.125, AXIS, -2., 0.625, c::METAL);
    }
}

/// The whole tube would leave only a small hole to look through, so with
/// the eye behind it there's a short piece of it, and none of the barrel.
fn sight() -> Model {
    let mut m = Model::default();
    rings(
        &mut m,
        &[
            (-SIGHT_FRONT, 1., 3.375, c::BLACK),
            (1., 1.5, 3.5, c::BLACK),
        ],
    );
    block(&mut m, [0., 4.5, 0.], [3., 1.5, 2.5], c::BLACK);
    m.turned(0., &[(11.75, 0.75), (12.5, 0.75)], c::BLACK);
    for x in [-3.5, 3.5] {
        pin(&mut m, x, AXIS, 0., 0.75, c::BLACK);
    }
    m
}

fn magazine() -> Model {
    let mut m = Model::default();
    m.block(
        0.,
        &[
            (-13., 1.5, 3.625, 0.5, 4.),
            (-10., 1.5, 3.5, 0.5, 2.),
            (-6., 1.5, 3.5, 0.5, 0.75),
            (-2., 1.5, 3.5, 0.5, 0.),
            (1., 1.5, 3.5, 0.5, 0.),
        ],
        c::BLACK,
    );
    block(&mut m, [0., -13., -4.], [3.5, 1., 7.75], GREY);
    for x in [-1.5_f32, 1.5] {
        // A narrow recessed window between the ribs.
        let edge = x + x.signum() * 0.125;
        for z in [-1.375, -0.125] {
            block(&mut m, [edge, -5., z], [0.25, 6.25, 0.25], GREY);
        }
        for y in [-2., -8.] {
            block(&mut m, [edge, y, -0.75], [0.25, 0.25, 1.], GREY);
        }
        for z in [-2.625, 2.625] {
            m.block(
                x,
                &[
                    (-12.5, 0.25, 0.25, 0., 3.75 - z),
                    (-10., 0.25, 0.25, 0., 2. - z),
                    (-6., 0.25, 0.25, 0., 0.75 - z),
                    (-1., 0.25, 0.25, 0., -z),
                ],
                GREY,
            );
        }
    }
    m
}
