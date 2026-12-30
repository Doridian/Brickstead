//! What sea life is made of: a few parts each on joints, brick-built in
//! spirit as the animals are (`animals/models/`).
//!
//! All face -Z, their middle at 0 (those on the bottom stand on y 0). A part
//! is modelled about its joint. Reds look next to black a little way down, so
//! nobody has much of them.

use std::f32::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::shape::Colour;
use glam::{DVec3, Vec3};

use crate::animals::models::{Build, Ring, v};
use crate::avatar::Model;

mod soft;

pub use soft::{ARM, ARMS, PIECES};
use soft::{crab, eel, jelly, octopus, seahorse, starfish};

/// One look: its parts and where they're jointed, and how big it's drawn, of
/// how it's modelled (small ones are modelled larger, for the detail).
pub struct Shape {
    pub parts: Vec<(DVec3, Model)>,
    pub size: f64,
}

/// How many looks each is drawn with: its own, and what else becomes of it.
pub fn looks(kind: Kind) -> usize {
    match kind {
        // (At ease, and in a fright.)
        Kind::Octopus => 2,
        // (By day, and the same glowing.)
        Kind::Jelly => 6,
        k => k.looks() as usize,
    }
}

pub fn shape(kind: Kind, look: usize) -> Shape {
    let of = |f: &Fish, size| Shape {
        parts: fish(f),
        size,
    };
    match kind {
        Kind::Herring => of(&HERRING, 0.62),
        Kind::Anthias => of(&[ANTHIAS, ANTHIAS_PINK][look], 0.62),
        Kind::Clown => clown(),
        Kind::Tang => of(&[TANG, TANG_PURPLE][look], 0.75),
        Kind::Idol => idol(),
        Kind::Tuna => tuna(),
        Kind::Minnow => of(&MINNOW, 0.4),
        Kind::Perch => perch(),
        Kind::Lantern => lantern(),
        Kind::Jelly => jelly(look % 3, look >= 3),
        Kind::Manta => ray(&MANTA),
        Kind::Stingray => ray(&STINGRAY),
        Kind::Turtle => turtle(),
        Kind::Shark => shark(),
        Kind::Angler => angler(),
        Kind::Octopus => octopus([c::SANDSTONE, c::CORAL][look], [c::TAN, c::WHITE][look]),
        Kind::Seahorse => seahorse(),
        Kind::Eel => eel(),
        Kind::Starfish => starfish(
            [c::ORANGE, c::CORAL, c::LAVENDER][look],
            [c::YELLOW, c::CREAM, c::WHITE][look],
        ),
        Kind::Crab => crab(look),
    }
}

/// A fish: half how long, high and wide it is, its colours, and how high its
/// tail fin is.
struct Fish {
    long: f32,
    tall: f32,
    wide: f32,
    back: Colour,
    belly: Colour,
    fin: Colour,
    tail: f32,
}

const HERRING: Fish = Fish {
    long: 11.0,
    tall: 3.1,
    wide: 1.9,
    back: c::DARK_BLUE,
    belly: c::WHITE,
    fin: c::LIGHT_GREY,
    tail: 3.8,
};
const ANTHIAS: Fish = Fish {
    long: 7.5,
    tall: 3.6,
    wide: 1.9,
    back: c::ORANGE,
    belly: c::YELLOW,
    fin: c::ORANGE,
    tail: 4.4,
};
const ANTHIAS_PINK: Fish = Fish {
    back: c::MAGENTA,
    belly: c::PINK,
    fin: c::PURPLE,
    ..ANTHIAS
};
const TANG: Fish = Fish {
    long: 8.0,
    tall: 6.6,
    wide: 1.9,
    back: c::YELLOW,
    belly: c::YELLOW,
    fin: c::YELLOW,
    tail: 4.4,
};
const TANG_PURPLE: Fish = Fish {
    back: c::PURPLE,
    belly: c::DARK_BLUE,
    ..TANG
};
const MINNOW: Fish = Fish {
    long: 10.0,
    tall: 2.6,
    wide: 1.8,
    back: c::SAND_GREEN,
    belly: c::WHITE,
    fin: c::CREAM,
    tail: 3.2,
};

/// A part of a fish's outline, `t` of the way from its nose (-1) to its tail,
/// `k` as large as its middle.
fn at(f: &Fish, t: f32, k: f32) -> Ring {
    let (w, h) = (f.wide * k, f.tall * k);
    (t * f.long, w, h, 0.0, 0.8 * w)
}

/// How large the outline is along it.
const OUTLINE: [(f32, f32); 6] = [
    (-1.0, 0.28),
    (-0.8, 0.62),
    (-0.45, 0.93),
    (-0.1, 1.0),
    (0.4, 0.72),
    (0.8, 0.3),
];

/// The same between those.
fn outline(t: f32) -> f32 {
    let pair = OUTLINE.windows(2).find(|w| t <= w[1].0);
    let [a, b] = pair.map_or([OUTLINE[4], OUTLINE[5]], |w| [w[0], w[1]]);
    a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0)
}

/// Something flat standing upright at `x`, with its corners at (z, y).
fn blade(m: &mut Model, x: f32, thick: f32, corners: &[(f32, f32)], colour: Colour) {
    let side = |x: f32| corners.iter().map(|&(z, y)| v(x, y, z)).collect();
    m.loft(&[side(x - thick), side(x + thick)], colour);
}

/// Something flat lying on its side, with its corners at (x, z).
fn sheet(m: &mut Model, (lo, hi): (f32, f32), corners: &[(f32, f32)], colour: Colour) {
    let side = |y: f32| corners.iter().map(|&(x, z)| v(x, y, z)).collect();
    m.loft(&[side(lo), side(hi)], colour);
}

/// A band round a fish, about `t`, `half` as wide.
fn band(m: &mut Model, f: &Fish, t: f32, half: f32, over: f32, colour: Colour) {
    let ring = |t: f32| {
        let (z, w, h, y, k) = at(f, t, outline(t));
        (z, w + over, h + over, y, k)
    };
    m.hull(0.0, &[ring(t - half), ring(t + half)], colour);
}

fn body(f: &Fish) -> Model {
    let mut b = Model::default();
    b.hull(0.0, &OUTLINE.map(|(t, k)| at(f, t, k)), f.back);
    if f.belly != f.back {
        let low = [-0.96, -0.75, -0.42, -0.1, 0.4, 0.78].map(|t| {
            let (z, w, h, _, k) = at(f, t, outline(t));
            (z, w + 0.15, 0.62 * h, -0.42 * h, 0.8 * k)
        });
        b.hull(0.0, &low, f.belly);
    }
    let eye = v(0.62 * f.wide, 0.2 * f.tall, -0.74 * f.long);
    b.eyes(eye, (0.24 * f.tall).clamp(0.75, 1.25));
    b
}

/// Its fins over and under, and at its sides.
fn fins(b: &mut Model, f: &Fish) {
    let (l, h) = (f.long, f.tall);
    blade(
        b,
        0.0,
        0.35,
        &[
            (-0.3 * l, 0.85 * h),
            (0.0, 1.5 * h),
            (0.5 * l, 1.05 * h),
            (0.55 * l, 0.5 * h),
        ],
        f.fin,
    );
    blade(
        b,
        0.0,
        0.3,
        &[
            (0.1 * l, -0.85 * h),
            (0.35 * l, -1.3 * h),
            (0.58 * l, -0.9 * h),
            (0.5 * l, -0.5 * h),
        ],
        f.fin,
    );
    for side in [-1.0, 1.0] {
        let x = side * 0.9 * f.wide;
        b.tube(
            &[
                (v(x, -0.15 * h, -0.32 * l), 0.8),
                (v(x + side * 1.8, -0.4 * h, -0.02 * l), 0.4),
            ],
            f.fin,
        );
    }
}

/// Its tail, forked, about where it's jointed.
fn tail(f: &Fish) -> (DVec3, Model) {
    let mut t = Model::default();
    let (h, l) = (f.tail, 0.42 * f.long);
    t.hull(
        0.0,
        &[
            (-0.6, 0.28 * f.wide, 0.28 * f.tall, 0.0, 0.2),
            (0.35 * l, 0.35, 0.3 * f.tall, 0.0, 0.1),
        ],
        f.back,
    );
    for up in [-1.0, 1.0] {
        let corners = [
            (0.1 * l, 0.0),
            (0.75 * l, up * h),
            (1.15 * l, up * 1.12 * h),
            (0.62 * l, up * 0.1 * h),
        ];
        blade(&mut t, 0.0, 0.32, &corners, f.fin);
    }
    (v(0.0, 0.0, 0.8 * f.long).as_dvec3(), t)
}

fn fish(f: &Fish) -> Vec<(DVec3, Model)> {
    let mut b = body(f);
    fins(&mut b, f);
    vec![(DVec3::ZERO, b), tail(f)]
}

/// A moorish idol: as high as it's long, in bands, with a streamer.
fn idol() -> Shape {
    let f = Fish {
        long: 7.5,
        tall: 7.0,
        wide: 1.9,
        back: c::WHITE,
        belly: c::WHITE,
        fin: c::BLACK,
        tail: 3.8,
    };
    let mut b = body(&f);
    band(&mut b, &f, -0.5, 0.13, 0.2, c::BLACK);
    band(&mut b, &f, 0.02, 0.17, 0.2, c::YELLOW);
    band(&mut b, &f, 0.42, 0.13, 0.2, c::BLACK);
    // Its snout, and the streamer over its back.
    b.cone(v(0.0, -0.4, -7.0), v(0.0, -0.9, -10.0), 1.2, c::ORANGE);
    let streamer = [
        (-2.4, 6.2),
        (-1.0, 11.5),
        (6.0, 15.0),
        (14.0, 14.4),
        (5.0, 12.4),
        (2.6, 5.6),
    ];
    // (In two, as neither may have a dent.)
    blade(
        &mut b,
        0.0,
        0.3,
        &[streamer[0], streamer[1], streamer[4], streamer[5]],
        c::WHITE,
    );
    blade(
        &mut b,
        0.0,
        0.3,
        &[streamer[1], streamer[2], streamer[3], streamer[4]],
        c::WHITE,
    );
    blade(
        &mut b,
        0.0,
        0.3,
        &[(-0.5, -6.4), (3.6, -11.0), (4.6, -4.8)],
        c::BLACK,
    );
    Shape {
        parts: vec![(DVec3::ZERO, b), tail(&f)],
        size: 0.8,
    }
}

/// A clownfish: orange, with three white bands.
fn clown() -> Shape {
    let f = Fish {
        long: 7.0,
        tall: 3.9,
        wide: 2.1,
        back: c::ORANGE,
        belly: c::ORANGE,
        fin: c::ORANGE,
        tail: 3.4,
    };
    let mut parts = fish(&f);
    for t in [-0.52, 0.02, 0.56] {
        band(&mut parts[0].1, &f, t, 0.1, 0.2, c::WHITE);
    }
    Shape { parts, size: 0.68 }
}

fn perch() -> Shape {
    let f = Fish {
        long: 11.0,
        tall: 4.6,
        wide: 2.7,
        back: c::DARK_GREEN,
        belly: c::CREAM,
        fin: c::ORANGE,
        tail: 4.6,
    };
    let mut parts = fish(&f);
    let bands = &mut parts[0].1;
    for t in [-0.4, -0.12, 0.16, 0.44] {
        // Down to its belly only.
        let (z, w, h, _, k) = at(&f, t, outline(t));
        let ring = |z: f32| (z, w + 0.2, 0.62 * h, 0.44 * h, 0.8 * k);
        bands.hull(0.0, &[ring(z - 0.75), ring(z + 0.75)], c::BLACK);
    }
    Shape { parts, size: 0.7 }
}

fn tuna() -> Shape {
    let f = Fish {
        long: 24.0,
        tall: 7.0,
        wide: 5.0,
        back: c::DARK_BLUE,
        belly: c::LIGHT_GREY,
        fin: c::DARK_BLUE,
        tail: 9.5,
    };
    let mut parts = fish(&f);
    let b = &mut parts[0].1;
    // The small yellow fins before its tail, and long ones at its sides.
    for k in 0..4 {
        let z = 13.0 + 2.2 * k as f32;
        let h = 4.4 - 0.75 * k as f32;
        for up in [-1.0, 1.0] {
            let corners = [
                (z, up * (h - 0.8)),
                (z + 1.9, up * (h + 1.7)),
                (z + 1.6, up * (h - 1.4)),
            ];
            blade(b, 0.0, 0.3, &corners, c::YELLOW);
        }
    }
    for side in [-1.0, 1.0] {
        let far = [
            (side * 4.4, -9.0),
            (side * 11.0, 1.5),
            (side * 10.0, 2.6),
            (side * 4.4, -4.5),
        ];
        sheet(b, (-1.6, -1.0), &far, c::DARK_BLUE);
    }
    Shape { parts, size: 0.95 }
}

fn lantern() -> Shape {
    let f = Fish {
        long: 8.0,
        tall: 2.9,
        wide: 1.9,
        back: c::BLACK,
        belly: c::DARK_GREY,
        fin: c::DARK_GREY,
        tail: 3.2,
    };
    let mut parts = fish(&f);
    let b = &mut parts[0].1;
    // Lights along its belly, and one over its eye.
    for side in [-1.0, 1.0] {
        for (k, t) in [-0.45f32, -0.15, 0.15, 0.45].into_iter().enumerate() {
            let k_at = outline(t);
            let y = -(0.5 + 0.12 * (k % 2) as f32) * f.tall * k_at;
            let x = side * (0.95 * f.wide * k_at);
            b.cube(v(x, y, t * f.long), Vec3::splat(0.6), c::CRYSTAL_BLUE);
        }
        b.cube(
            v(side * 1.3, 1.6, -5.2),
            v(0.45, 0.45, 0.8),
            c::CRYSTAL_CLEAR,
        );
    }
    Shape { parts, size: 0.62 }
}

/// An anglerfish: all mouth, with a light before it.
fn angler() -> Shape {
    let f = Fish {
        long: 15.0,
        tall: 9.5,
        wide: 7.5,
        back: c::REDDISH_BROWN,
        belly: c::REDDISH_BROWN,
        fin: c::BROWN,
        tail: 7.0,
    };
    let mut b = Model::default();
    let ring = |t: f32, w: f32, h: f32, y: f32| (t * 15.0, w, h, y, 2.6);
    b.hull(
        0.0,
        &[
            ring(-0.72, 6.0, 5.4, 3.6),
            ring(-0.35, 7.8, 8.8, 0.6),
            ring(0.1, 7.0, 8.0, 0.0),
            ring(0.5, 4.2, 5.0, 0.0),
            ring(0.82, 1.9, 2.4, 0.0),
        ],
        f.back,
    );
    // Its mouth: dark, open, the jaw far out and up, full of teeth.
    b.hull(
        0.0,
        &[ring(-0.78, 5.0, 2.8, -1.4), ring(-0.3, 5.6, 4.6, -2.0)],
        c::BLACK,
    );
    let jaw = [
        ring(-1.0, 4.4, 1.3, -5.2),
        ring(-0.8, 6.3, 2.0, -6.4),
        ring(-0.35, 7.0, 3.0, -6.2),
        ring(0.1, 5.0, 2.8, -4.6),
    ];
    b.hull(0.0, &jaw, c::BROWN);
    for (k, x) in [-4.6f32, -2.8, -1.0, 1.0, 2.8, 4.6].into_iter().enumerate() {
        let long = 3.0 + 1.2 * ((k * 2 + k / 3) % 3) as f32;
        let z = -14.2 + 0.32 * x.abs();
        b.cone(
            v(x, -4.6, z),
            v(0.96 * x, -4.6 + long, z + 0.8),
            0.55,
            c::WHITE,
        );
        b.cone(
            v(x, -0.4, -11.4),
            v(x, -0.4 - 0.75 * long, -11.9),
            0.5,
            c::WHITE,
        );
    }
    b.eyes(v(5.4, 5.6, -9.6), 1.15);
    // The rod on its forehead.
    b.tube(
        &[
            (v(0.0, 8.0, -7.0), 0.7),
            (v(0.0, 14.5, -9.5), 0.55),
            (v(0.0, 17.0, -14.5), 0.5),
            (v(0.0, 14.8, -18.6), 0.45),
        ],
        c::BROWN,
    );
    let glow = [(-1.0, 0.8), (-0.5, 1.9), (0.5, 1.9), (1.0, 0.8)]
        .map(|(z, r): (f32, f32)| (-19.2 + 1.9 * z, r, r, 13.6, 0.45 * r));
    b.hull(0.0, &glow, c::CRYSTAL_AMBER);
    fins(&mut b, &f);
    Shape {
        parts: vec![(DVec3::ZERO, b), tail(&f)],
        size: 0.95,
    }
}

fn shark() -> Shape {
    let (back, belly) = (c::DARK_GREY, c::WHITE);
    let mut b = Model::default();
    let hull = [
        (-46.0, 2.6, 1.8, 1.2),
        (-40.0, 6.4, 4.8, 0.8),
        (-28.0, 9.6, 8.6, 0.0),
        (-10.0, 10.6, 10.6, 0.0),
        (10.0, 8.0, 8.4, 0.4),
        (27.0, 4.8, 5.4, 0.8),
    ];
    b.hull(0.0, &hull.map(|(z, w, h, y)| (z, w, h, y, 0.6 * w)), back);
    let low = hull.map(|(z, w, h, y)| (z, w + 0.25, 0.5 * h, y - 0.58 * h, 0.5 * w));
    b.hull(0.0, &low, belly);
    // Its mouth, with teeth, and its gills.
    b.cube(v(0.0, -4.4, -36.0), v(4.4, 0.9, 1.9), c::BLACK);
    for x in [-3.3f32, -1.1, 1.1, 3.3] {
        b.cone(v(x, -3.4, -38.1), v(x, -5.2, -38.1), 0.6, c::WHITE);
    }
    b.eyes(v(6.6, 2.4, -36.0), 1.15);
    for side in [-1.0, 1.0] {
        for k in 0..4 {
            let z = -22.0 + 2.3 * k as f32;
            b.cube(v(side * 10.1, 1.0, z), v(0.45, 3.2, 0.4), c::BLACK);
        }
        let fin = [
            (8.0, -13.0),
            (27.0, 3.0),
            (26.0, 6.0),
            (17.0, 2.0),
            (8.0, -1.0),
        ];
        sheet(&mut b, (-4.4, -3.2), &fin.map(|(x, z)| (side * x, z)), back);
        let fin = [(3.6, 15.0), (10.0, 23.0), (3.6, 22.0)];
        sheet(&mut b, (-4.4, -3.6), &fin.map(|(x, z)| (side * x, z)), back);
    }
    blade(
        &mut b,
        0.0,
        0.9,
        &[(-12.0, 9.0), (1.0, 23.5), (4.0, 23.0), (3.5, 8.0)],
        back,
    );
    blade(
        &mut b,
        0.0,
        0.6,
        &[(17.0, 6.0), (23.0, 10.4), (23.0, 5.2)],
        back,
    );
    b.studs(&[(-19.0, 9.6)], 3.4, 2.0, back);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-3.0, 4.4, 5.0, 0.0, 2.4),
            (9.0, 2.4, 2.8, 0.3, 1.2),
            (16.0, 1.2, 2.0, 0.6, 0.6),
        ],
        back,
    );
    blade(
        &mut t,
        0.0,
        0.7,
        &[(9.0, 1.0), (25.0, 20.0), (28.5, 20.4), (18.5, 1.0)],
        back,
    );
    blade(
        &mut t,
        0.0,
        0.7,
        &[(10.0, 0.6), (18.0, 0.6), (21.5, -10.5), (19.0, -10.5)],
        back,
    );
    Shape {
        parts: vec![(DVec3::ZERO, b), (DVec3::new(0.0, 0.4, 25.0), t)],
        size: 1.15,
    }
}

/// A ray: its colours, and how it's built.
struct Ray {
    back: Colour,
    belly: Colour,
    spots: Option<Colour>,
    /// How far its wings reach, and how pointed they are.
    span: f32,
    tip: f32,
    tail: f32,
    /// The lobes before a manta's mouth.
    horns: bool,
    size: f64,
}

const MANTA: Ray = Ray {
    back: c::DARK_BLUE,
    belly: c::WHITE,
    spots: None,
    span: 34.0,
    tip: 2.0,
    tail: 34.0,
    horns: true,
    size: 1.45,
};
const STINGRAY: Ray = Ray {
    back: c::DARK_TAN,
    belly: c::CREAM,
    spots: Some(c::MEDIUM_BLUE),
    span: 17.0,
    tip: 7.0,
    tail: 32.0,
    horns: false,
    size: 0.85,
};

/// Its body; its wings, right and left.
fn ray(r: &Ray) -> Shape {
    let mut b = Model::default();
    let hull: [Ring; 5] = [
        (-17.0, 5.0, 1.4, 0.2, 0.8),
        (-10.0, 8.0, 3.2, 0.4, 1.8),
        (0.0, 8.0, 4.0, 0.4, 2.2),
        (10.0, 6.0, 2.6, 0.2, 1.4),
        (18.0, 2.0, 1.2, 0.0, 0.6),
    ];
    b.hull(0.0, &hull, r.back);
    b.hull(
        0.0,
        &hull.map(|(z, w, h, y, k)| (z, 0.94 * w, 0.5 * h, y - 0.6 * h, 0.5 * k)),
        r.belly,
    );
    b.tube(
        &[(v(0.0, 0.2, 16.0), 1.0), (v(0.0, 0.6, 16.0 + r.tail), 0.3)],
        r.back,
    );
    b.eyes(
        v(
            if r.horns { 7.4 } else { 4.2 },
            if r.horns { 1.4 } else { 3.4 },
            -11.0,
        ),
        1.1,
    );
    b.studs(&[(-4.0, 4.4), (4.0, 3.9)], 3.0, 1.7, r.back);
    if r.horns {
        for side in [-1.0, 1.0] {
            b.tube(
                &[
                    (v(side * 5.0, 0.0, -15.5), 1.5),
                    (v(side * 5.6, -0.6, -20.0), 1.3),
                    (v(side * 4.4, -1.6, -24.0), 0.6),
                ],
                r.back,
            );
        }
        // Its mouth, and pale patches on its shoulders.
        b.cube(v(0.0, -0.2, -17.3), v(3.6, 0.7, 0.5), c::BLACK);
        for side in [-1.0, 1.0] {
            b.cube(v(side * 5.0, 3.5, -8.0), v(1.6, 0.5, 2.6), c::LIGHT_GREY);
        }
    }
    let wing = |side: f32| {
        let mut m = Model::default();
        // Rings from the body out: how far, from where to where along it,
        // and how thick.
        let s = r.span;
        let rings = [
            (-1.0, -14.0, 14.0, 1.9),
            (0.4 * s, -10.0, 9.5, 1.3),
            (0.75 * s, -3.0 - 0.2 * r.tip, 6.0 + 0.2 * r.tip, 0.8),
            (s, 5.0 - 0.8 * r.tip, 6.0 + 0.4 * r.tip, 0.35),
        ];
        let half = |lo: f32, hi: f32| {
            rings.map(|(x, from, to, h)| {
                let x = side * x;
                vec![
                    v(x, lo * h, from),
                    v(x, hi * h, from + 1.0),
                    v(x, hi * h, to - 1.0),
                    v(x, lo * h, to),
                ]
            })
        };
        m.loft(&half(0.0, 1.0), r.back);
        m.loft(&half(0.0, -0.9), r.belly);
        if let Some(spot) = r.spots {
            for (x, z, h) in [
                (3.0, -6.0, 1.8),
                (3.5, 4.0, 1.7),
                (8.0, -1.0, 1.3),
                (12.0, 2.5, 0.9),
            ] {
                m.cube(v(side * x, h, z), v(1.1, 0.35, 1.1), spot);
            }
        }
        m
    };
    Shape {
        parts: vec![
            (DVec3::ZERO, b),
            (DVec3::new(6.4, 0.2, 0.0), wing(1.0)),
            (DVec3::new(-6.4, 0.2, 0.0), wing(-1.0)),
        ],
        size: r.size,
    }
}

/// Its shell with its head and tail; its flippers, front right and left, back
/// right and left.
fn turtle() -> Shape {
    let (shell, plate, skin) = (c::REDDISH_BROWN, c::DARK_GREEN, c::SAND_GREEN);
    let mut b = Model::default();
    let round = |y: f32, k: f32, w: f32, d: f32| -> Vec<Vec3> {
        (0..10)
            .map(|n| {
                let (s, c) = ((n as f32 + 0.5) / 10.0 * TAU).sin_cos();
                // (Narrower behind.)
                let narrow = 1.0 - 0.16 * s.max(0.0);
                v(k * w * c * narrow, y, k * d * s)
            })
            .collect()
    };
    let level = |y: f32, k: f32| round(y, k, 14.0, 17.0);
    b.loft(&[level(-3.6, 0.72), level(-1.4, 0.94)], c::CREAM);
    b.loft(
        &[level(-1.6, 0.96), level(0.2, 1.0), level(1.4, 0.94)],
        shell,
    );
    b.loft(
        &[
            level(1.2, 0.88),
            level(4.4, 0.72),
            level(6.8, 0.42),
            level(7.2, 0.3),
        ],
        plate,
    );
    // Plates on it, as studs.
    b.studs(&[(-6.6, 5.6), (0.0, 7.1), (6.6, 5.6)], 0.0, 2.3, shell);
    b.studs(&[(-3.6, 4.9), (3.6, 4.9)], 6.6, 2.0, shell);
    let head: [Ring; 4] = [
        (-15.0, 2.6, 2.4, 0.2, 1.1),
        (-20.0, 3.6, 3.4, 0.9, 1.6),
        (-24.5, 3.2, 3.0, 0.9, 1.5),
        (-27.4, 1.6, 1.5, 0.1, 0.8),
    ];
    b.hull(0.0, &head, skin);
    b.eyes(v(3.0, 1.8, -23.6), 0.95);
    b.cone(v(0.0, -1.0, 15.0), v(0.0, -1.4, 20.0), 1.4, skin);
    let front = |side: f32| {
        let mut m = Model::default();
        let at = [
            (0.0, -3.0),
            (9.0, -4.4),
            (20.0, 2.0),
            (24.0, 9.0),
            (15.0, 6.0),
            (0.0, 3.4),
        ];
        sheet(&mut m, (-0.7, 0.7), &at.map(|(x, z)| (side * x, z)), skin);
        m.cube(v(side * 10.0, 0.7, -0.4), v(2.0, 0.35, 1.5), plate);
        m
    };
    let back = |side: f32| {
        let mut m = Model::default();
        let at = [(0.0, -2.2), (5.0, 0.0), (9.4, 7.0), (6.0, 8.6), (0.0, 2.6)];
        sheet(&mut m, (-0.6, 0.6), &at.map(|(x, z)| (side * x, z)), skin);
        m
    };
    Shape {
        parts: vec![
            (DVec3::ZERO, b),
            (DVec3::new(9.4, -0.8, -10.0), front(1.0)),
            (DVec3::new(-9.4, -0.8, -10.0), front(-1.0)),
            (DVec3::new(7.4, -1.2, 12.0), back(1.0)),
            (DVec3::new(-7.4, -1.2, 12.0), back(-1.0)),
        ],
        size: 0.95,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn their_models_are_small_and_whole() {
        for kind in Kind::ALL {
            let parts: Vec<usize> = (0..looks(kind))
                .map(|look| {
                    let s = shape(kind, look);
                    let faces: usize = s.parts.iter().map(|p| p.1.0.free.len()).sum();
                    // (Fewer the more of them there are.)
                    let most = match kind.swims() {
                        Some(t) if t.many.1 > 12 => 360,
                        _ => 1300,
                    };
                    assert!((20..most).contains(&faces), "{kind:?}: {faces} faces");
                    s.parts.len()
                })
                .collect();
            assert!(parts.iter().all(|&n| n == parts[0]), "{kind:?}: {parts:?}");
        }
    }
}
