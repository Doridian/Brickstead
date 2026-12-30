//! The foes of the backrooms, made to be seen in the dark: a grin with next
//! to nothing round it, and a tall man of cables.

use std::f32::consts::TAU;

use super::foes::bar;
use super::*;

/// Black wisps, and out of them two round eyes and far too many teeth.
pub fn grin() -> Shape {
    let mut b = Model::default();
    let trunk = [
        (0.0, 3.0),
        (5.0, 7.5),
        (14.0, 9.6),
        (24.0, 8.4),
        (32.0, 6.0),
    ];
    b.turned(0.0, &trunk, c::BLACK);
    // Rags of it trailing on the ground.
    for k in 0..7 {
        let (s, co) = (k as f32 / 7.0 * TAU).sin_cos();
        let long = 9.4 + 1.3 * (k % 3) as f32;
        let up = 11.0 + 3.0 * (k % 4) as f32;
        let from = v(6.0 * co, up, 6.0 * s);
        b.cone(from, v(long * co, 0.6, long * s), 2.2, c::DARK_GREY);
    }

    let mut h = Model::default();
    let skull = [
        (-9.0, 5.0),
        (-5.0, 9.4),
        (1.0, 11.2),
        (6.0, 9.6),
        (10.0, 5.4),
    ];
    h.turned(0.0, &skull, c::BLACK);
    for k in 0..7 {
        let (s, co) = (k as f32 / 7.0 * TAU + 0.3).sin_cos();
        let foot = v(6.0 * co, 6.0, 6.0 * s);
        h.cone(
            foot,
            v(8.0 * co, 14.0 + (k % 3) as f32, 8.0 * s + 3.0),
            2.2,
            c::DARK_GREY,
        );
    }
    for side in [-1.0, 1.0] {
        h.cube(v(4.2 * side, 3.4, -9.8), v(1.9, 1.9, 1.2), c::TUBE);
        h.cube(v(4.2 * side, 3.2, -11.1), v(0.6, 0.6, 0.3), c::BLACK);
    }
    // Its mouth goes up at the ends, half way round its head.
    for k in -5..=5i32 {
        let turn = k as f32 * 0.19;
        let (s, co) = turn.sin_cos();
        let up = -4.4 + 0.17 * (k * k) as f32;
        let tall = 2.1 - 0.13 * k.abs() as f32;
        let at = v(10.4 * s, up, -10.9 * co + 0.4);
        h.cube(at, v(0.8, tall, 0.8), c::TUBE);
    }

    Shape {
        gait: Gait::Beast,
        parts: vec![
            (Role::Body, DVec3::ZERO, b),
            (Role::Head, DVec3::Y * 36.0, h),
        ],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 14.0,
        top: 50.0,
    }
}

/// Cables torn out of the walls, wound into legs, arms that reach its knees
/// and a head without a face.
pub fn wireman() -> Shape {
    let wires = [c::BLACK, c::DARK_RED, c::DARK_GREY, c::COPPER, c::DARK_BLUE];
    // A bundle along `path`, each strand going round it a little.
    let bundle = |m: &mut Model, path: &[Vec3], r: f32, many: usize| {
        for k in 0..many {
            let own = k as f32 / many as f32 * TAU;
            let strand: Vec<Vec3> = (path.iter().enumerate())
                .map(|(j, &p)| {
                    let (s, co) = (own + 0.9 * j as f32).sin_cos();
                    p + v(r * co, 0.0, r * s)
                })
                .collect();
            bar(m, &strand, 0.62 * r.max(0.9), wires[k % wires.len()]);
        }
    };
    let mut b = Model::default();
    let spine = [
        v(0.0, -4.0, 0.0),
        v(0.0, 4.0, 1.4),
        v(0.0, 11.0, 1.8),
        v(0.0, 18.0, 0.4),
        v(0.0, 23.0, -2.0),
    ];
    bundle(&mut b, &spine, 2.5, 5);
    // Its shoulders, and ends that stick out of its back.
    let across = [v(-9.0, 20.5, -1.0), v(0.0, 22.4, 0.0), v(9.0, 20.5, -1.0)];
    bar(&mut b, &across, 2.0, c::BLACK);
    for (x, y, out) in [(-2.4, 9.0, -6.0), (1.0, 14.0, 3.0), (3.0, 6.0, 7.0)] {
        let path = [
            v(x, y, 2.0),
            v(out, y + 3.0, 7.0),
            v(1.2 * out, y - 2.0, 10.0),
        ];
        bar(&mut b, &path, 0.6, c::COPPER);
    }

    let mut h = Model::default();
    let knot = [(-5.0, 1.8), (-2.0, 3.8), (3.0, 4.4), (7.0, 3.0), (8.6, 1.4)];
    h.turned(0.0, &knot, c::BLACK);
    for k in 0..5 {
        let y = -2.6 + 2.2 * k as f32;
        let r = 4.6 - 0.35 * (k as f32 - 2.0) * (k as f32 - 2.0);
        let round: Vec<Vec3> = (0..=6)
            .map(|j| {
                let (s, co) = (j as f32 / 6.0 * TAU).sin_cos();
                v(r * co, y + 0.8 * s, r * s)
            })
            .collect();
        bar(&mut h, &round, 0.75, wires[k % wires.len()]);
    }
    // All it has is one small lamp that tells it's on.
    h.cube(v(0.0, 2.0, -4.9), v(0.8, 0.8, 0.6), c::CRYSTAL_RUBY);

    let mut parts = vec![
        (Role::Body, DVec3::Y * 30.0, b),
        (Role::Head, DVec3::new(0.0, 55.0, -3.0), h),
    ];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut leg = Model::default();
        let path = [
            v(0.0, 1.0, 0.0),
            v(1.0 * side, -12.0, -1.8),
            v(0.6 * side, -22.0, 0.8),
            v(1.0 * side, -28.6, 0.0),
        ];
        bundle(&mut leg, &path, 1.3, 3);
        bar(
            &mut leg,
            &[v(side, -29.2, 1.0), v(1.6 * side, -29.2, -5.0)],
            0.8,
            c::BLACK,
        );
        let k = if right { 2 } else { 3 };
        parts.push((Role::Leg(k), DVec3::new(4.0 * side as f64, 30.0, 0.0), leg));

        let mut arm = Model::default();
        let path = [
            v(0.0, 0.0, 0.0),
            v(2.4 * side, -10.0, 1.0),
            v(2.0 * side, -21.0, -1.6),
            v(1.4 * side, -30.0, -4.0),
        ];
        bundle(&mut arm, &path, 1.1, 3);
        // Fingers with the copper bare.
        for x in [-1.6, 0.0, 1.6] {
            let tip = v(1.4 * side + 1.7 * x, -38.0, -7.0);
            bar(
                &mut arm,
                &[v(1.4 * side + x, -30.0, -4.0), tip],
                0.5,
                c::COPPER,
            );
        }
        let at = DVec3::new(9.0 * side as f64, 50.0, -1.0);
        parts.push((Role::Claw(right), at, arm));
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 30.0,
        top: 64.0,
    }
}
