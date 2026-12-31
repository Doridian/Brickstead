//! The bore points along -Z. The small parts are separate meshes with
//! their origins at the pivots, so moving them never remeshes the rifle.

mod front;
mod furniture;
mod magazine;
mod optic;
mod receiver;

use std::f32::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::protocol::RifleSkin;
use brickstead_common::shape::Colour;
use c::{ANODISED as SATIN, FLAT_EARTH, METAL as STEEL, POLYMER, WORN_ANODISED as EDGE};
use glam::Vec3;

pub(super) use magazine::glint;

use crate::avatar::Model;
use crate::ui::font;

pub(super) const MAG: usize = 2;
pub(super) const BRASS: usize = 3;
pub(super) const BOLT: usize = 4;
pub(super) const LEVER: usize = 5;
pub(super) const TRIGGER: usize = 6;
pub(super) const FLASH: usize = 7;
pub(crate) const PARTS: usize = 8;
pub(super) const AXIS: f32 = 6.75;
/// The scope's eyepiece: how wide its glass is, and where it ends.
pub(super) const BORE: f32 = 1.875;
pub(super) const REAR: f32 = 2.875;

pub(crate) fn parts() -> [Model; PARTS] {
    let mut bolt = Model::default();
    block(&mut bolt, [0., 0., 0.], [2.75, 0.75, 5.], STEEL);
    block(&mut bolt, [0., 0., 2.5], [6., 1., 1.25], SATIN);
    for i in -2..=2 {
        block(&mut bolt, [i as f32, 0., 3.25], [0.375, 0.875, 0.25], EDGE);
    }
    let mut lever = Model::default();
    for side in [-1., 1.] {
        pin(&mut lever, side * 2., 0., 0., 0.625, STEEL);
        block(
            &mut lever,
            [side * 2.375, 0., -0.375],
            [0.5, 0.625, 1.25],
            SATIN,
        );
        block(
            &mut lever,
            [side * 2.75, 0., -0.8125],
            [0.25, 0.375, 0.375],
            c::WHITE,
        );
    }
    let mut trigger = Model::default();
    trigger.tube(
        &[
            (Vec3::ZERO, 0.25),
            (Vec3::new(0., -1.25, 0.125), 0.25),
            (Vec3::new(0., -2., -0.125), 0.2),
            (Vec3::new(0., -2.5, -0.75), 0.2),
        ],
        STEEL,
    );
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
        magazine::body(),
        magazine::brass(),
        bolt,
        lever,
        trigger,
        flash,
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

/// Letters on each cheek read from the muzzle on the left and from the
/// stock on the right. Merge solid runs downwards as well as across.
fn letters(m: &mut Model, text: &str, [left, right]: [f32; 2], top: f32, z: f32, ink: Colour) {
    for (col, ch) in text.chars().enumerate() {
        let mut rows: [[bool; 5]; 8] =
            std::array::from_fn(|y| std::array::from_fn(|x| font::lit(ch, x, y)));
        for y in 0..8 {
            for x in 0..5 {
                if !rows[y][x] {
                    continue;
                }
                let end = (x + 1..5).find(|&i| !rows[y][i]).unwrap_or(5);
                let mut bottom = y;
                while bottom < 8 && rows[bottom][x..end].iter().all(|&lit| lit) {
                    rows[bottom][x..end].fill(false);
                    bottom += 1;
                }
                for width in [-left, right] {
                    let at = |k: usize, j: usize| {
                        Vec3::new(
                            width,
                            top - j as f32 * 0.125,
                            z - width.signum()
                                * ((col * 6 + k) as f32 - text.len() as f32 * 3.)
                                * 0.125,
                        )
                    };
                    m.quad([at(x, bottom), at(end, bottom), at(end, y), at(x, y)], ink);
                }
            }
        }
    }
}

/// Follow a turned profile along Z. Going back towards the muzzle draws
/// the inside wall. A profile can end at the axis to close off a tube.
fn lathe(m: &mut Model, y: f32, steps: usize, profile: &[(f32, f32)], ink: Colour) {
    for i in 0..steps {
        let point = |j: usize, (z, r): (f32, f32)| {
            let (s, c) = (TAU * j as f32 / steps as f32).sin_cos();
            Vec3::new(c * r, y + s * r, z)
        };
        for pair in profile.windows(2) {
            m.quad(
                [
                    point(i, pair[0]),
                    point(i + 1, pair[0]),
                    point(i + 1, pair[1]),
                    point(i, pair[1]),
                ],
                ink,
            );
        }
    }
}

/// A knurled sleeve about an axis. Small flats between the grooves keep
/// the outline round seen end on.
fn knurl(
    m: &mut Model,
    centre: Vec3,
    axis: Vec3,
    length: f32,
    radius: f32,
    teeth: usize,
    ink: Colour,
) {
    let u = axis.cross(Vec3::X).normalize_or(Vec3::Z);
    let v = axis.cross(u);
    let point = |i: usize, r: f32| {
        let (s, c) = (TAU * i as f32 / (4 * teeth) as f32).sin_cos();
        centre + (u * c + v * s) * r
    };
    let d = axis * length;
    for k in 0..teeth {
        let i = 4 * k;
        let a = point(i, radius - 0.375);
        let b = point(i + 1, radius);
        let c = point(i + 2, radius);
        let e = point(i + 3, radius - 0.375);
        for [p, q] in [[a, b], [b, c], [c, e]] {
            m.quad([p, q, q + d, p + d], ink);
        }
        m.quad([a, e, c, b], ink);
        m.quad([a + d, b + d, c + d, e + d], ink);
    }
}

fn rifle(skin: RifleSkin) -> Model {
    let mut m = Model::default();
    receiver::receiver(&mut m, skin);
    furniture::grip(&mut m);
    furniture::stock(&mut m);
    front::front(&mut m);
    optic::optic(&mut m);
    m
}
