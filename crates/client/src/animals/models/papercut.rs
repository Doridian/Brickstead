//! A papercut: somebody cut out of the wall's paper, skirting board and all,
//! and as thick as that.

use super::*;

/// Half as thick as it is.
const THIN: f32 = 0.45;

/// A piece of a sheet with this outline, printed on the front and bare on the
/// back.
fn sheet(m: &mut Model, outline: &[(f32, f32)], print: Colour) {
    let at = |z: f32| outline.iter().map(|&(x, y)| v(x, y, z)).collect::<Vec<_>>();
    m.loft(&[at(-THIN), at(0.0)], print);
    m.loft(&[at(0.0), at(THIN)], c::WHITE);
}

/// What's printed on it, or cut out of it, so that it shows on both sides.
fn through(m: &mut Model, outline: &[(f32, f32)], colour: Colour) {
    let at = |z: f32| outline.iter().map(|&(x, y)| v(x, y, z)).collect::<Vec<_>>();
    m.loft(&[at(-THIN - 0.3), at(THIN + 0.3)], colour);
}

fn oblong(x: f32, y: f32, w: f32, h: f32) -> [(f32, f32); 4] {
    [
        (x + w, y + h),
        (x - w, y + h),
        (x - w, y - h),
        (x + w, y - h),
    ]
}

/// `look` 1 is out of the hotel: cream, with its panelling up to the hips.
pub fn papercut(look: u8) -> Shape {
    let hotel = look == 1;
    let (paper, print, low) = if hotel {
        (c::CREAM, c::DARK_RED, c::PLANKS_DARK)
    } else {
        (c::WALLPAPER, c::DARK_TAN, c::WALLPAPER)
    };
    let mut b = Model::default();
    let trunk = [
        (5.2, -1.0),
        (5.8, 8.0),
        (8.6, 17.0),
        (7.2, 20.4),
        (-7.2, 20.4),
        (-8.6, 17.0),
        (-5.8, 8.0),
        (-5.2, -1.0),
    ];
    sheet(&mut b, &trunk, paper);
    // The paper's pattern goes on over it: little sprigs in rows.
    for (x, y) in [
        (-4.0, 16.0),
        (4.0, 16.0),
        (0.0, 11.0),
        (-3.0, 5.0),
        (3.4, 4.0),
    ] {
        through(
            &mut b,
            &[(x + 1.1, y), (x, y + 1.9), (x - 1.1, y), (x, y - 1.9)],
            print,
        );
    }

    let mut h = Model::default();
    sheet(&mut h, &oblong(0.0, -0.6, 2.0, 2.0), paper);
    let round: Vec<(f32, f32)> = (0..10)
        .map(|k| {
            let (s, co) = (k as f32 / 10.0 * std::f32::consts::TAU).sin_cos();
            (5.9 * co, 6.0 + 6.2 * s)
        })
        .collect();
    sheet(&mut h, &round, paper);
    // Two holes to look through, one larger, and a smile cut a bit askew.
    through(&mut h, &oblong(-2.4, 7.2, 1.0, 1.5), c::BLACK);
    through(&mut h, &oblong(2.4, 7.6, 1.3, 1.3), c::BLACK);
    for (x, y) in [(-3.4, 3.5), (-1.8, 2.6), (0.0, 2.4), (1.8, 2.8), (3.4, 4.0)] {
        through(&mut h, &oblong(x, y, 1.0, 0.55), c::BLACK);
    }

    let mut parts = vec![
        (Role::Body, DVec3::Y * 26.0, b),
        (Role::Head, DVec3::Y * 45.0, h),
    ];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let to = |all: &[(f32, f32)]| -> Vec<(f32, f32)> {
            all.iter().map(|&(x, y)| (side * x, y)).collect()
        };
        let mut leg = Model::default();
        sheet(
            &mut leg,
            &to(&[(2.2, 1.0), (-2.4, 1.0), (-1.8, -22.0), (1.8, -22.0)]),
            low,
        );
        let foot = to(&[
            (1.9, -22.0),
            (-1.9, -22.0),
            (-1.9, -26.0),
            (5.4, -26.0),
            (4.8, -24.0),
        ]);
        sheet(&mut leg, &foot, c::DARK_TAN);
        let k = if right { 2 } else { 3 };
        parts.push((Role::Leg(k), DVec3::new(2.8 * side as f64, 26.0, 0.0), leg));
        // Arms that end in a point: that's what cuts.
        let mut arm = Model::default();
        sheet(
            &mut arm,
            &to(&[(2.0, 1.4), (-1.6, 1.4), (-1.5, -14.0), (1.9, -14.0)]),
            paper,
        );
        sheet(
            &mut arm,
            &to(&[(2.3, -14.0), (-2.0, -14.0), (-0.4, -25.0)]),
            paper,
        );
        let at = DVec3::new(7.4 * side as f64, 44.6, 0.0);
        parts.push((Role::Claw(right), at, arm));
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 26.0,
        top: 58.0,
    }
}
