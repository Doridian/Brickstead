//! Armour, worn over a figure: a helmet, a breastplate, and plates on its
//! shoulders, arms and legs, jointed as what they cover.

use brickstead_common::shape::Colour;
use glam::Vec3;

use super::{HEAD, JOINTS, Model, Part};

/// Its parts, in the order of a figure's: of `main`, set off by `trim`.
pub fn armour(main: Colour, trim: Colour) -> [Model; 7] {
    JOINTS.map(|(part, side, _)| match part {
        Part::Head => helmet(main, trim),
        Part::Torso => breastplate(main, trim),
        Part::Hips => belt(main, trim),
        Part::Arm => arm(side, main, trim),
        Part::Leg => leg(main, trim),
    })
}

/// Over any hat, open at the face.
fn helmet(main: Colour, trim: Colour) -> Model {
    let mut m = Model::default();
    m.turned(0.0, &[(9.8, HEAD + 2.5), (11.0, HEAD + 2.5)], trim);
    m.turned(
        0.0,
        &[
            (11.0, HEAD + 2.0),
            (13.0, HEAD + 1.6),
            (15.2, 5.0),
            (16.4, 2.4),
        ],
        main,
    );
    // Its cheeks, and a crest.
    for side in [-1.0, 1.0] {
        m.block(
            side * (HEAD + 1.5),
            &[(2.6, 0.5, 1.6, 0.3, 0.6), (10.0, 0.6, 3.0, 0.3, 0.0)],
            main,
        );
    }
    m.tube(
        &[
            (Vec3::new(0.0, 11.4, -7.6), 0.7),
            (Vec3::new(0.0, 15.6, -4.6), 1.0),
            (Vec3::new(0.0, 17.2, 0.0), 1.2),
            (Vec3::new(0.0, 15.6, 4.6), 1.0),
            (Vec3::new(0.0, 11.4, 7.6), 0.7),
        ],
        trim,
    );
    m
}

/// In front of the straps of its pack, which stays outside at the back.
fn breastplate(main: Colour, trim: Colour) -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[
            (2.4, 8.5, 5.1, 1.6, 0.2),
            (9.0, 8.5, 5.7, 1.8, 0.3),
            (13.0, 8.2, 5.6, 1.8, 0.2),
            (16.8, 6.8, 4.7, 1.6, 0.0),
        ],
        main,
    );
    m.block(
        0.0,
        &[(2.0, 8.7, 5.3, 1.6, 0.2), (3.2, 8.7, 5.3, 1.6, 0.2)],
        trim,
    );
    // The ridge down its front.
    m.tube(
        &[
            (Vec3::new(0.0, 3.0, -5.2), 0.7),
            (Vec3::new(0.0, 9.0, -6.0), 0.9),
            (Vec3::new(0.0, 14.8, -5.2), 0.7),
        ],
        trim,
    );
    m
}

fn belt(main: Colour, trim: Colour) -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[(-2.4, 8.0, 4.5, 1.3, 0.0), (1.0, 8.1, 4.5, 1.3, 0.0)],
        main,
    );
    m.block(
        0.0,
        &[(-1.6, 2.0, 0.5, 0.3, 4.6), (1.0, 2.0, 0.5, 0.3, 4.6)],
        trim,
    );
    m
}

fn arm(side: f32, main: Colour, trim: Colour) -> Model {
    let mut m = Model::default();
    let v = |x: f32, y: f32, z: f32| Vec3::new(x * side, y, z);
    // A plate over its shoulder, and one round its forearm.
    let x = side * 1.0;
    m.block(
        x,
        &[(-3.4, 4.1, 4.2, 1.3, 0.0), (-2.4, 4.1, 4.2, 1.3, 0.0)],
        trim,
    );
    m.block(
        x,
        &[
            (-2.4, 3.8, 3.9, 1.3, 0.0),
            (1.6, 3.8, 3.9, 1.3, 0.0),
            (4.0, 2.2, 2.4, 0.9, 0.0),
        ],
        main,
    );
    m.tube(
        &[(v(2.2, -7.2, -0.4), 3.3), (v(2.3, -10.8, -2.1), 3.0)],
        main,
    );
    m
}

fn leg(main: Colour, trim: Colour) -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[(-15.6, 3.9, 3.9, 1.1, 0.0), (-10.2, 4.1, 4.2, 1.1, 0.1)],
        main,
    );
    m.block(
        0.0,
        &[(-10.4, 2.6, 1.2, 0.8, 3.7), (-7.0, 2.4, 1.0, 0.8, 3.6)],
        trim,
    );
    m
}
