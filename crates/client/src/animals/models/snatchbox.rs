//! A snatchbox: a carton as they stand about in the stores, taped shut, but
//! that something looks out of the holes it's carried by; and its legs.

use super::*;

/// `look` 1 has somebody's bricks in it, too many to shut its lid.
pub fn snatchbox(look: u8) -> Shape {
    let (card, edge, tape) = (c::TAN, c::DARK_TAN, c::CREAM);
    let mut b = Model::default();
    // (Its joint is at its hips, a little over its floor.)
    let side = |b: &mut Model, x: f32, z: f32, w: f32, d: f32| {
        b.cube(v(x, 10.5, z), v(w, 11.0, d), card);
    };
    side(&mut b, 0.0, -12.0, 15.0, 1.0);
    side(&mut b, 0.0, 12.0, 15.0, 1.0);
    side(&mut b, -14.0, 0.0, 1.0, 11.2);
    side(&mut b, 14.0, 0.0, 1.0, 11.2);
    b.cube(v(0.0, 0.6, 0.0), v(13.4, 1.0, 11.4), edge);
    // It's dark inside.
    b.cube(v(0.0, 9.0, 0.0), v(13.2, 8.0, 11.2), c::BLACK);
    for z in [-13.1, 13.1] {
        b.cube(v(0.0, 4.0, z), v(2.2, 4.4, 0.3), tape);
        b.cube(v(0.0, 15.0, z), v(6.2, 2.6, 0.3), c::BLACK);
    }
    // This way up, it says; it doesn't.
    for x in [-9.0, -6.2] {
        b.cone(v(x, 9.0, -13.0), v(x, 4.4, -13.0), 1.3, c::DARK_RED);
    }
    for x in [-2.9, 2.9] {
        b.cube(v(x, 15.0, -13.5), v(1.3, 1.5, 0.3), c::TUBE);
        b.cube(v(0.9 * x, 14.8, -13.9), v(0.5, 0.7, 0.2), c::BLACK);
    }
    if look == 1 {
        let bricks = [
            (-7.0, 21.0, -4.0, c::RED),
            (4.0, 22.5, 3.0, c::BLUE),
            (8.0, 20.0, -6.0, c::YELLOW),
            (-3.0, 20.0, 7.0, c::GREEN),
        ];
        for (x, y, z, of) in bricks {
            b.cube(v(x, y, z), v(5.0, 3.6, 4.4), of);
            for s in [-2.4, 2.4] {
                b.cube(v(x + s, y + 4.2, z), v(1.5, 0.8, 1.5), of);
            }
        }
    }
    let mut parts = vec![(Role::Body, DVec3::Y * 9.0, b)];
    for k in 0..4u8 {
        let (right, front) = (k % 2 == 0, k < 2);
        let x = if right { 10.0 } else { -10.0 };
        let z = if front { -7.5 } else { 7.5 };
        let mut leg = Model::default();
        let out = 0.35 * x;
        let path = [
            (v(0.0, 2.0, 0.0), 1.3),
            (v(out, -2.5, 0.0), 1.1),
            (v(out, -8.0, 0.0), 1.0),
        ];
        leg.tube(&path, c::BLACK);
        leg.cube(v(out, -8.2, -1.0), v(1.6, 0.8, 2.4), c::BLACK);
        parts.push((Role::Leg(k), DVec3::new(x as f64, 9.0, z), leg));
    }
    // The two halves of its lid, hinged at its sides.
    for right in [true, false] {
        let s = if right { -1.0 } else { 1.0 };
        let mut lid = Model::default();
        lid.cube(v(7.2 * s, 0.6, 0.0), v(7.3, 0.6, 13.0), card);
        lid.cube(v(13.4 * s, 1.3, 0.0), v(1.1, 0.3, 13.1), tape);
        let at = DVec3::new(if right { 14.6 } else { -14.6 }, 31.0, 0.0);
        parts.push((Role::Claw(right), at, lid));
    }
    Shape {
        gait: Gait::Beast,
        parts,
        size: 1.0,
        hips: (-7.5, 7.5),
        leg: 9.0,
        top: 34.0,
    }
}
