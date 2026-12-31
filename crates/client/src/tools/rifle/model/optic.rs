//! The scope. Aiming, the eye's right behind it, and what's magnified is laid
//! over its glass (`renderer/lens.rs`).

use super::*;

/// Where its middle is along the rifle.
const Z: f32 = -2.;

pub(super) fn optic(m: &mut Model) {
    // A clamp on the rail, and a saddle narrower than the tube.
    m.block(
        0.,
        &[
            (2.875, 2., 3., 0.25, -Z),
            (3.125, 2.25, 3., 0.25, -Z),
            (3.5, 2.25, 3., 0.25, -Z),
            (3.75, 1.875, 2.875, 0.25, -Z),
            (3.875, 1.125, 2.5, 0.25, -Z),
            (4.875, 1.375, 2.25, 0.25, -Z),
        ],
        SATIN,
    );
    // Its lever along the left, and the cross bolts' heads.
    block(m, [-2.375, 3.375, Z + 0.25], [0.25, 0.375, 4.5], EDGE);
    for z in [Z - 1.75, Z + 1.75] {
        pin(m, 2.25, 3.375, z, 0.375, EDGE);
        pin(m, 2.375, 3.375, z, 0.25, POLYMER);
    }
    lathe(
        m,
        AXIS,
        20,
        &[
            // Sunshade, flared bell, straight tube, eyepiece.
            (-6.75, 2.),
            (-6.75, 2.25),
            (-6.625, 2.375),
            (-5.125, 2.375),
            (-4.875, 2.25),
            (-3.875, 1.875),
            (-0.375, 1.875),
            (0.25, 2.),
            (0.375, 2.125),
            (1.75, 2.125),
        ],
        SATIN,
    );
    // The eyepiece, rounder, as it's seen from close by.
    lathe(
        m,
        AXIS,
        26,
        &[
            (1.75, 2.125),
            (1.875, 2.25),
            (2.75, 2.25),
            (REAR, 2.125),
            (REAR, BORE),
        ],
        SATIN,
    );
    lathe(
        m,
        AXIS,
        20,
        &[(REAR, BORE), (2.25, 1.75), (2.25, 0.)],
        POLYMER,
    );
    // The glass at both ends, sunk in and domed.
    lathe(
        m,
        AXIS,
        20,
        &[(-6.5, 0.), (-6.375, 1.25), (-6.125, 2.)],
        c::SMOKED_LENS,
    );
    lathe(
        m,
        AXIS,
        20,
        &[(2.375, 1.75), (2.5, 1.), (2.5, 0.)],
        c::SMOKED_LENS,
    );
    knurl(m, Vec3::new(0., AXIS, 0.75), Vec3::Z, 1., 2.375, 18, SATIN);
    // Mounting rings with their screws.
    for z in [Z - 1.375, Z + 0.625] {
        lathe(
            m,
            AXIS,
            20,
            &[(z, 1.875), (z, 2.125), (z + 0.75, 2.125), (z + 0.75, 1.875)],
            SATIN,
        );
        for side in [-1., 1.] {
            pin(m, side * 2., AXIS, z + 0.375, 0.25, EDGE);
        }
    }
    turrets(m, Z - 0.125);
}

/// Low capped knobs, on top and to the right.
fn turrets(m: &mut Model, z: f32) {
    for axis in [Vec3::Y, Vec3::X] {
        let at = |h| Vec3::new(0., AXIS, z) + axis * h;
        m.tube(&[(at(1.75), 0.875), (at(2.25), 0.875)], SATIN);
        knurl(m, at(2.25), axis, 0.5, 0.875, 8, SATIN);
        m.tube(
            &[(at(2.25), 0.625), (at(2.875), 0.625), (at(3.), 0.5)],
            SATIN,
        );
        let size = if axis == Vec3::Y {
            [0.75, 0.125, 0.125]
        } else {
            [0.125, 0.125, 0.75]
        };
        block(m, at(3.).to_array(), size, EDGE);
    }
}
