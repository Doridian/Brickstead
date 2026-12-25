//! What foes are made of: hell's of rebar, rust, lumps of concrete and
//! embers; and those over the sky islands, who are dressed for it.

use std::f32::consts::TAU;

use super::*;

/// Rebar, bent through these points.
pub(super) fn bar(m: &mut Model, path: &[Vec3], r: f32, colour: Colour) {
    let path: Vec<_> = path.iter().map(|&p| (p, r)).collect();
    m.tube(&path, colour);
}

/// A bundle of bars along its back that has grown legs, an ember in its
/// ribs. It has no face, only an end that opens.
pub fn rust_hound() -> Shape {
    let mut b = Model::default();
    let rust = [c::REDDISH_BROWN, c::DARK_RED, c::COPPER];
    for k in 0..6 {
        let turn = (k as f32 + 0.5) / 6.0 * TAU;
        let (s, co) = turn.sin_cos();
        let at = |z: f32, r: f32, up: f32| v(r * co, up + r * s, z);
        let path = [
            at(-17.0, 2.4, 22.0),
            at(-9.0, 5.2, 21.0),
            at(2.0, 4.8, 20.0),
            at(11.0, 2.6, 19.5),
            at(16.0, 3.2, 20.0),
        ];
        bar(&mut b, &path, 0.95, rust[k % 3]);
    }
    // Hoops round it, as there are in a pillar.
    for (z, r) in [(-10.0, 5.6), (-3.0, 5.9), (4.0, 5.2), (11.0, 3.8)] {
        let hoop: Vec<Vec3> = (0..=6)
            .map(|k| {
                let (s, co) = (k as f32 / 6.0 * TAU).sin_cos();
                v(r * co, 20.5 + r * s, z + 0.2 * k as f32)
            })
            .collect();
        bar(&mut b, &hoop, 0.7, c::DARK_RED);
    }
    b.cube(v(0.0, 20.5, -4.0), v(2.4, 2.4, 4.0), c::MAGMA);
    // What's left of the wall it was in.
    b.cube(v(1.0, 26.0, -8.0), v(4.0, 2.6, 4.2), c::ASH);
    b.cube(v(-2.2, 24.4, 6.0), v(2.6, 2.0, 2.6), c::ROCK);
    for (z, x, h) in [(-13.0, 0.5, 8.0), (0.0, -0.6, 9.0), (8.0, 1.6, 7.0)] {
        b.cone(
            v(x, 24.0, z),
            v(x * 2.0, 25.0 + h, z + 4.0),
            1.0,
            c::IRON_ORE,
        );
    }

    let mut h = Model::default();
    for side in [-1.0, 1.0] {
        let colour = if side < 0.0 {
            c::COPPER
        } else {
            c::REDDISH_BROWN
        };
        for up in [-1.0, 1.0] {
            let path = [
                v(0.6 * side, 0.4 * up, 2.0),
                v(3.0 * side, 2.8 * up, -5.0),
                v(2.0 * side, 2.2 * up, -11.0),
                v(0.7 * side, 0.7 * up - 0.4, -15.5),
            ];
            bar(&mut h, &path, 0.9, colour);
        }
        h.cone(
            v(2.4 * side, 2.6, -4.0),
            v(4.2 * side, 8.5, 0.0),
            0.8,
            c::DARK_RED,
        );
    }
    h.cube(v(0.0, 0.0, -5.6), v(1.6, 1.6, 1.8), c::FLAME);

    let mut t = Model::default();
    let path = [
        v(0.0, 0.0, 0.0),
        v(0.0, 1.0, 5.0),
        v(0.6, 5.0, 9.0),
        v(-0.4, 9.0, 11.0),
    ];
    bar(&mut t, &path, 0.8, c::REDDISH_BROWN);

    let legs = Legs {
        x: 5.0,
        front: -10.0,
        back: 10.0,
        y: 18.0,
        w: 1.3,
        d: 1.5,
        coat: c::REDDISH_BROWN,
        socks: c::IRON_ORE,
        sock: 0.55,
        paw: 1.7,
    };
    let (head, tail) = ((v(0.0, 22.5, -16.0), h), (v(0.0, 21.0, 15.0), t));
    beast(legs, b, head, tail, 1.0, 34.0)
}

/// Girders and lumps of wall, on arms longer than its legs.
pub fn wrecker() -> Shape {
    let mut b = Model::default();
    // The block it's grown round: narrow at the hips, broad in the shoulder.
    b.hull(
        0.0,
        &[
            (-17.0, 13.0, 12.0, 4.0, 3.0),
            (-12.0, 18.0, 16.0, 4.0, 3.0),
            (2.0, 17.0, 14.0, 1.0, 3.0),
            (10.0, 12.0, 11.0, -6.0, 2.0),
            (19.0, 10.0, 9.0, -12.0, 2.0),
        ],
        c::ASH,
    );
    b.cube(v(0.0, 2.0, -16.0), v(6.0, 7.0, 3.0), c::MAGMA);
    for x in [-5.0, 0.0, 5.0] {
        let cage = [v(x, -8.0, -18.5), v(x, 2.0, -20.4), v(x, 12.0, -18.0)];
        bar(&mut b, &cage, 1.0, c::REDDISH_BROWN);
    }
    // A girder across its shoulders, and bars out of its back.
    b.cube(v(0.0, 18.0, -7.0), v(20.0, 1.2, 5.0), c::METAL);
    b.cube(v(0.0, 21.0, -7.0), v(20.0, 2.6, 1.2), c::METAL);
    b.cube(v(0.0, 24.0, -7.0), v(20.0, 1.2, 5.0), c::METAL);
    b.cube(v(-11.0, 10.0, 4.0), v(6.0, 5.0, 5.0), c::ROCK);
    b.cube(v(9.0, 13.0, 2.0), v(5.0, 4.0, 5.0), c::SCORCHED);
    b.studs(&[(1.0, 18.0)], 9.0, 2.2, c::SCORCHED);
    for (x, z, up, out) in [
        (-12.0, 4.0, 34.0, -17.0),
        (-3.0, 7.0, 30.0, -4.0),
        (5.0, 5.0, 35.0, 9.0),
        (13.0, 3.0, 28.0, 19.0),
    ] {
        let path = [v(x, 10.0, z), v(x, 22.0, z + 2.0), v(out, up, z + 9.0)];
        bar(&mut b, &path, 1.1, c::REDDISH_BROWN);
    }

    let mut h = Model::default();
    h.cube(v(0.0, 2.0, -5.0), v(7.0, 6.0, 7.0), c::ROCK);
    h.cube(v(0.0, 8.6, -4.0), v(8.0, 1.2, 8.0), c::ASH);
    h.cube(v(0.0, -4.0, -6.5), v(6.0, 1.6, 6.5), c::IRON_ORE);
    for x in [-3.2, 3.2] {
        h.cube(v(x, 3.0, -11.8), v(1.4, 1.1, 0.8), c::FLAME);
    }

    let mut parts = vec![
        // (About its middle: it's too tall to be about its feet.)
        (Role::Body, DVec3::Y * 48.0, b),
        (Role::Head, DVec3::new(0.0, 56.0, -20.0), h),
    ];
    for k in 0..4u8 {
        let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
        let mut m = Model::default();
        let y = if k < 2 { 58.0 } else { 30.0 };
        if k < 2 {
            // An arm of girder, with a block of wall for a fist.
            m.cube(v(0.0, -14.0, 0.0), v(3.6, 17.0, 1.2), c::METAL);
            m.cube(v(-3.0, -14.0, 0.0), v(0.9, 17.0, 3.4), c::METAL);
            m.cube(v(3.0, -14.0, 0.0), v(0.9, 17.0, 3.4), c::METAL);
            m.cube(v(0.0, -30.0, 0.0), v(2.6, 3.4, 2.6), c::REDDISH_BROWN);
            let block = [
                (-y, 6.4, 7.0, 1.6, 0.0),
                (-46.0, 7.2, 8.0, 1.6, 0.0),
                (-32.0, 5.6, 6.4, 1.6, 0.0),
            ];
            m.block(0.0, &block, c::ASH);
            for x in [-3.0, 3.0] {
                let path = [v(x, -36.0, -5.0), v(x, -45.0, -10.0), v(x, -53.0, -9.5)];
                bar(&mut m, &path, 0.9, c::DARK_RED);
            }
        } else {
            let leg = [
                (-y, 6.2, 7.0, 1.4, 1.5),
                (-24.0, 5.4, 6.0, 1.4, 1.0),
                (-10.0, 4.4, 4.8, 1.2, 0.0),
                (4.0, 5.6, 6.0, 1.4, 0.0),
            ];
            m.block(0.0, &leg, if k == 2 { c::ROCK } else { c::ASH });
            m.studs(&[(-3.0, -22.0)], 3.0, 1.6, c::ROCK);
        }
        let (x, z) = if k < 2 { (17.0, -10.0) } else { (9.0, 13.0) };
        parts.push((Role::Leg(k), DVec3::new(side * x, y as f64, z), m));
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (-10.0, 13.0),
        leg: 30.0,
        top: 84.0,
    }
}

/// Something that burns, and what it's burnt going round it.
pub fn cinder() -> Shape {
    let mut core = Model::default();
    core.cube(v(0.0, 0.0, 0.0), v(4.6, 4.6, 4.6), c::MAGMA);
    core.cone(v(0.0, 2.0, 0.0), v(0.0, 11.0, 0.0), 3.4, c::FLAME);
    core.cone(v(2.6, 2.0, 1.0), v(3.6, 8.0, 1.6), 2.0, c::FLAME);
    core.cone(v(-2.4, 2.0, -1.0), v(-3.6, 7.4, -1.4), 2.0, c::ORANGE);
    // (Where it looks from.)
    for x in [-1.9, 1.9] {
        core.cube(v(x, 0.8, -4.7), v(0.9, 1.5, 0.5), c::BLACK);
    }
    let mut parts = vec![(Role::Body, DVec3::new(0.0, 13.0, 0.0), core)];
    let burnt = [c::CINDER, c::SCORCHED, c::BASALT];
    for k in 0..6u8 {
        let (s, co) = (k as f64 / 6.0 * std::f64::consts::TAU).sin_cos();
        let up = [4.0, -3.5, 1.0][k as usize % 3];
        let half = [v(3.4, 2.0, 2.6), v(2.4, 2.6, 2.2), v(2.8, 1.6, 3.4)][k as usize % 3];
        let mut m = Model::default();
        m.cube(Vec3::ZERO, half, burnt[k as usize % 3]);
        if k.is_multiple_of(2) {
            m.studs(&[(0.0, half.y)], 0.0, 1.3, burnt[k as usize % 3]);
        } else {
            m.cube(v(0.0, -half.y, 0.0), v(1.2, 0.5, 1.2), c::MAGMA);
        }
        let at = DVec3::new(9.0 * co, 13.0 + up, 9.0 * s);
        parts.push((Role::Leg(k), at, m));
    }
    Shape {
        gait: Gait::Hover,
        parts,
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 1.0,
        top: 27.0,
    }
}

/// A witch on her broom, or a wizard on his carpet.
pub fn witch(look: u8) -> Shape {
    let wizard = look == 1;
    let (cloth, trim, skin) = if wizard {
        (c::DARK_BLUE, c::GOLD, c::TAN)
    } else {
        (c::PURPLE, c::LIME, c::SAND_GREEN)
    };
    let mut b = Model::default();
    if wizard {
        b.cube(v(0.0, 5.0, 0.0), v(12.0, 0.9, 19.0), c::DARK_RED);
        b.cube(v(0.0, 5.3, 0.0), v(9.6, 0.9, 16.0), c::GOLD);
        b.cube(v(0.0, 5.7, 0.0), v(8.4, 0.9, 14.6), c::DARK_RED);
        for x in [-9.0, -3.0, 3.0, 9.0] {
            for z in [-20.0, 20.0] {
                b.cube(v(x, 4.8, z), v(1.0, 0.5, 1.6), c::GOLD);
            }
        }
    } else {
        let stick = [v(0.0, 8.0, -25.0), v(0.0, 7.0, 0.0), v(0.0, 7.5, 12.0)];
        bar(&mut b, &stick, 1.1, c::BROWN);
        let brush = [
            (v(0.0, 7.4, 11.0), 1.4),
            (v(0.0, 7.6, 15.0), 3.6),
            (v(0.0, 8.0, 26.0), 4.8),
        ];
        b.tube(&brush, c::DARK_TAN);
        b.tube(&[(v(0.0, 7.4, 13.0), 2.9), (v(0.0, 7.5, 15.0), 3.8)], trim);
    }
    // A cloak, spread behind.
    b.block(
        0.0,
        &[
            (6.0, 7.4, 8.6, 2.6, -1.6),
            (12.0, 6.4, 6.4, 2.2, -0.6),
            (22.0, 4.8, 4.0, 1.6, 0.0),
            (26.5, 3.6, 3.0, 1.2, 0.0),
        ],
        cloth,
    );
    b.block(
        0.0,
        &[(13.6, 6.5, 6.4, 2.2, -0.5), (15.6, 6.2, 6.0, 2.2, -0.4)],
        trim,
    );
    // The hand that holds on.
    let sleeve = [(v(-4.6, 23.0, 0.0), 2.0), (v(-6.0, 15.0, -6.0), 2.4)];
    b.tube(&sleeve, cloth);
    b.cube(v(-6.0, 13.6, -7.4), v(1.4, 1.4, 1.6), skin);

    let mut h = Model::default();
    h.turned(
        0.0,
        &[(-0.6, 3.6), (1.0, 4.8), (6.6, 4.8), (8.0, 3.8)],
        skin,
    );
    h.eyes(v(1.9, 4.4, -4.7), 0.9);
    if wizard {
        h.block(
            0.0,
            &[
                (-9.0, 0.7, 0.6, 0.2, 4.6),
                (-3.0, 3.0, 1.6, 0.6, 4.4),
                (2.6, 4.2, 1.8, 0.6, 3.8),
            ],
            c::WHITE,
        );
    } else {
        h.cone(v(0.0, 3.2, -4.4), v(0.0, 2.2, -8.4), 1.1, skin);
        // Long hair, down behind.
        h.cube(v(0.0, 0.6, 3.6), v(4.6, 5.6, 1.8), c::ORANGE);
    }
    h.turned(0.0, &[(7.0, 8.6), (8.0, 8.6)], cloth);
    h.turned(0.0, &[(8.0, 5.3), (9.8, 4.9)], trim);
    let hat = [
        (v(0.0, 9.6, 0.0), 4.8),
        (v(0.0, 15.0, 0.6), 3.0),
        (v(0.0, 19.0, 2.4), 1.7),
        (v(0.0, 21.0, 5.4), 0.6),
    ];
    h.tube(&hat, cloth);

    // The other has the wand, and what's at the end of it.
    let mut arm = Model::default();
    let sleeve = [(v(0.0, 0.0, 0.0), 1.9), (v(0.6, -3.6, -5.4), 2.7)];
    arm.tube(&sleeve, cloth);
    arm.cube(v(0.7, -4.0, -6.8), v(1.4, 1.4, 1.5), skin);
    let wand = [v(0.7, -4.0, -6.0), v(0.7, -4.0, -15.0)];
    bar(&mut arm, &wand, 0.6, c::BROWN);
    let star = if wizard {
        c::CRYSTAL_BLUE
    } else {
        c::CRYSTAL_PINK
    };
    arm.cube(v(0.7, -4.0, -16.4), v(1.8, 1.8, 1.8), star);

    Shape {
        gait: Gait::Hover,
        parts: vec![
            (Role::Body, DVec3::ZERO, b),
            (Role::Head, DVec3::new(0.0, 26.0, 0.0), h),
            (Role::Claw(true), DVec3::new(4.6, 23.6, 0.0), arm),
        ],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 1.0,
        top: 47.0,
    }
}

/// What they throw: an ember, and a star; about their middles.
pub fn bolts() -> [Model; 2] {
    let mut ember = Model::default();
    ember.cube(Vec3::ZERO, Vec3::splat(4.6), c::MAGMA);
    ember.cube(v(2.0, 2.4, 1.0), Vec3::splat(3.0), c::CINDER);
    ember.cube(v(-2.4, -1.0, -2.0), Vec3::splat(3.0), c::FLAME);
    let mut star = Model::default();
    let ends = [Vec3::X, Vec3::Y, Vec3::Z];
    for end in ends.into_iter().flat_map(|e| [e, -e]) {
        star.cone(1.5 * end, 9.0 * end, 2.6, c::CRYSTAL_PINK);
    }
    star.cube(Vec3::ZERO, Vec3::splat(2.6), c::LAMP);
    [ember, star]
}
