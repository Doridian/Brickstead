//! What animals are made of: each kind's parts, brick-built in spirit (cut
//! corners, plain colours, studs on their backs), jointed where they move
//! (`super::pose`).
//!
//! All face -Z and stand on y 0. A part is modelled about its joint.

use glam::{DVec3, Vec3};
use superbrick_common::colour as c;
use superbrick_common::fauna::Species;
use superbrick_common::shape::Colour;

use crate::avatar::Model;

/// Which part it is, for how it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Body,
    Head,
    /// Front right, front left, back right, back left.
    Leg(u8),
    Tail,
    /// Right and left, spread out sideways.
    Wing(bool),
    Claw(bool),
}

/// How a kind moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gait {
    Beast,
    Bird,
    Fish,
    Crab,
    Bug,
    /// Not at all.
    Still,
}

/// One look: its parts, where they're jointed, and how it's built.
pub struct Shape {
    pub gait: Gait,
    pub parts: Vec<(Role, DVec3, Model)>,
    /// How big it's drawn, of how it's modelled (small ones are modelled
    /// larger, for the detail).
    pub size: f64,
    /// Where its front and back legs are, along z, and how long they are.
    pub hips: (f64, f64),
    pub leg: f64,
    /// How far up its head is, for the tag over it.
    pub top: f64,
}

type Ring = (f32, f32, f32, f32, f32);

trait Build {
    /// A box with its long edges cut, through (z, half width, half height,
    /// middle's height, how much is cut).
    fn hull(&mut self, x: f32, rings: &[Ring], colour: Colour);
    fn cube(&mut self, at: Vec3, half: Vec3, colour: Colour);
    /// Studs along its back, as bricks have: in rows at ±x, r round.
    fn studs(&mut self, at: &[(f32, f32)], x: f32, r: f32, colour: Colour);
    /// Both eyes, with a glint, at ±x on the front of the head.
    fn eyes(&mut self, at: Vec3, r: f32);
    /// Both ears: pointed, from their base's middle up.
    fn ears(&mut self, at: Vec3, w: f32, h: f32, colour: Colour, inside: Colour);
    fn round_ears(&mut self, at: Vec3, r: f32, colour: Colour, inside: Colour);
    fn cone(&mut self, from: Vec3, to: Vec3, r: f32, colour: Colour);
}

impl Build for Model {
    fn hull(&mut self, x: f32, rings: &[Ring], colour: Colour) {
        let rings: Vec<Vec<Vec3>> = (rings.iter())
            .map(|&(z, w, h, y, k)| {
                let k = k.min(w * 0.9).min(h * 0.9);
                [
                    (w, h - k),
                    (w - k, h),
                    (k - w, h),
                    (-w, h - k),
                    (-w, k - h),
                    (k - w, -h),
                    (w - k, -h),
                    (w, k - h),
                ]
                .map(|(px, py)| Vec3::new(x + px, y + py, z))
                .to_vec()
            })
            .collect();
        self.loft(&rings, colour);
    }

    fn cube(&mut self, at: Vec3, half: Vec3, colour: Colour) {
        let k = 0.25 * half.min_element();
        let ring = |z: f32| (at.z + z, half.x, half.y, at.y, k);
        self.hull(at.x, &[ring(-half.z), ring(half.z)], colour);
    }

    fn studs(&mut self, at: &[(f32, f32)], x: f32, r: f32, colour: Colour) {
        for &(z, y) in at {
            for side in if x == 0.0 { &[0.0][..] } else { &[-1.0, 1.0] } {
                let rings: Vec<Vec<Vec3>> = [(-0.5 * r, r), (0.5 * r, r), (0.62 * r, 0.85 * r)]
                    .iter()
                    .map(|&(up, r)| {
                        (0..10)
                            .map(|k| {
                                let (s, c) = (k as f32 / 10.0 * std::f32::consts::TAU).sin_cos();
                                Vec3::new(side * x + r * c, y + up, z - r * s)
                            })
                            .collect()
                    })
                    .collect();
                self.loft(&rings, colour);
            }
        }
    }

    fn eyes(&mut self, at: Vec3, r: f32) {
        for side in [-1.0, 1.0] {
            let at = at * Vec3::new(side, 1.0, 1.0);
            self.cube(at, Vec3::new(0.7 * r, r, 0.7 * r), c::BLACK);
            let glint = at + Vec3::new(side * 0.35 * r, 0.45 * r, -0.6 * r);
            self.cube(glint, Vec3::splat(0.32 * r), c::WHITE);
        }
    }

    fn ears(&mut self, at: Vec3, w: f32, h: f32, colour: Colour, inside: Colour) {
        for side in [-1.0f32, 1.0] {
            let p = |x: f32, y: f32, z: f32| at * Vec3::new(side, 1.0, 1.0) + Vec3::new(x, y, z);
            let ring = |y: f32, w: f32, d: f32, dx: f32| {
                vec![
                    p(dx + w, y, -d),
                    p(dx + w, y, d),
                    p(dx - w, y, d),
                    p(dx - w, y, -d),
                ]
            };
            let lean = side * 0.25 * w;
            self.loft(
                &[
                    ring(-0.2 * h, w, 0.45 * w, 0.0),
                    ring(0.35 * h, 0.85 * w, 0.4 * w, 0.5 * lean),
                    ring(h, 0.2 * w, 0.2 * w, lean),
                ],
                colour,
            );
            // The inside of it, facing front.
            let f = -0.55 * w;
            let mut q = [
                p(-0.6 * w, 0.0, f),
                p(lean - 0.1 * w, 0.72 * h, 0.6 * f),
                p(lean + 0.1 * w, 0.72 * h, 0.6 * f),
                p(0.6 * w, 0.0, f),
            ];
            let n = (q[1] - q[0]).cross(q[2] - q[0]);
            if n.z > 0.0 {
                q.reverse();
            }
            self.quad(q, inside);
        }
    }

    fn round_ears(&mut self, at: Vec3, r: f32, colour: Colour, inside: Colour) {
        for side in [-1.0, 1.0] {
            let at = at * Vec3::new(side, 1.0, 1.0);
            let k = 0.45 * r;
            let ring = |z: f32, r: f32| (at.z + z, r, r, at.y, k);
            self.hull(at.x, &[ring(-0.45 * r, r), ring(0.45 * r, r)], colour);
            let ring = |z: f32, r: f32| (at.z + z, r, r, at.y - 0.1 * r, k);
            self.hull(
                at.x,
                &[ring(-0.6 * r, 0.55 * r), ring(0.0, 0.55 * r)],
                inside,
            );
        }
    }

    fn cone(&mut self, from: Vec3, to: Vec3, r: f32, colour: Colour) {
        self.tube(&[(from, r), (to, 0.25 * r)], colour);
    }
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Four legs: how far out, how thick (x, z), how long, and where they are;
/// the lower part, from `sock` of the way down, in its own colour.
#[derive(Clone, Copy)]
struct Legs {
    x: f32,
    front: f32,
    back: f32,
    y: f32,
    w: f32,
    d: f32,
    coat: Colour,
    socks: Colour,
    sock: f32,
    /// How much longer than wide its foot is.
    paw: f32,
}

fn legs(parts: &mut Vec<(Role, DVec3, Model)>, l: Legs) {
    for k in 0..4u8 {
        let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
        let (z, stout) = if k < 2 {
            (l.front, 1.0)
        } else {
            (l.back, 1.15)
        };
        let mut m = Model::default();
        let cut = |w: f32| 0.35 * w;
        let (w, d, y) = (l.w, l.d, l.y);
        let knee = -y * l.sock;
        m.block(
            0.0,
            &[
                (0.22 * y, w * 0.9, d * 1.1 * stout, cut(w), 0.0),
                (-0.1 * y, w * 1.05, d * 1.2 * stout, cut(w), 0.0),
                (knee, w * 0.85, d * 0.85, cut(w), 0.0),
            ],
            l.coat,
        );
        let foot = -y + 0.9 * w.min(0.25 * y);
        m.block(
            0.0,
            &[
                (-y, w, d * l.paw, cut(w), d * 0.35),
                (foot, w, d * l.paw * 0.95, cut(w), d * 0.3),
                (foot + 0.1 * w, w * 0.82, d * 0.82, cut(w), 0.0),
                (knee, w * 0.86, d * 0.86, cut(w), 0.0),
            ],
            l.socks,
        );
        parts.push((Role::Leg(k), v(side * l.x, l.y, z).as_dvec3(), m));
    }
}

fn beast(
    legs_: Legs,
    body: Model,
    head: (Vec3, Model),
    tail: (Vec3, Model),
    size: f64,
    top: f64,
) -> Shape {
    let mut parts = vec![
        (Role::Body, DVec3::ZERO, body),
        (Role::Head, head.0.as_dvec3(), head.1),
        (Role::Tail, tail.0.as_dvec3(), tail.1),
    ];
    legs(&mut parts, legs_);
    Shape {
        gait: Gait::Beast,
        parts,
        size,
        hips: (legs_.front as f64, legs_.back as f64),
        leg: legs_.y as f64,
        top,
    }
}

fn bear(variant: u8) -> Shape {
    let (coat, dark, muzzle) = match variant {
        1 => (c::BLACK, c::BLACK, c::DARK_TAN),
        2 => (c::WHITE, c::CREAM, c::WHITE),
        _ => (c::BROWN, c::REDDISH_BROWN, c::DARK_TAN),
    };
    // Polar bears are longer in the neck, and brown ones have a hump.
    let long = if variant == 2 { 2.0 } else { 0.0 };
    let hump = if variant == 0 { 2.0 } else { 0.0 };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-21.0, 7.5, 7.5, 21.5, 3.0),
            (-17.0, 10.0, 10.0, 21.5, 4.0),
            (-9.0, 11.5, 11.0 + hump * 0.5, 22.0 + hump * 0.5, 4.0),
            (4.0, 12.0, 11.0, 21.5, 4.0),
            (15.0, 11.5, 11.0, 21.0, 4.5),
            (20.0, 9.0, 8.5, 20.5, 4.0),
            (22.0, 5.0, 5.0, 20.0, 2.5),
        ],
        coat,
    );
    b.studs(
        &[(-9.0, 33.0 + hump), (0.5, 32.6), (10.0, 32.2)],
        5.0,
        3.0,
        coat,
    );
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (6.0, 7.5, 7.5, -1.0, 3.0),
            (0.0, 7.6, 7.5, 0.0, 3.0),
            (-4.0 - long, 8.2, 7.6, 1.0, 3.0),
            (-10.0 - long, 7.6, 7.0, 1.0, 2.8),
            (-12.0 - long, 6.0, 5.4, 0.4, 2.2),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[
            (-10.0 - long, 4.4, 3.8, -2.0, 1.4),
            (-17.0 - long, 3.8, 3.2, -2.3, 1.3),
            (-18.0 - long, 3.0, 2.4, -2.3, 1.0),
        ],
        muzzle,
    );
    h.cube(v(0.0, -0.4, -18.0 - long), v(1.8, 1.3, 0.9), c::BLACK);
    h.eyes(v(4.6, 2.9, -11.9 - long), 1.05);
    h.round_ears(v(6.0, 8.0, -3.5 - long), 2.7, coat, muzzle);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 2.6, 2.6, 0.0, 1.0),
            (3.0, 2.2, 2.2, 0.0, 1.0),
            (4.0, 1.4, 1.4, 0.0, 0.6),
        ],
        coat,
    );
    let l = Legs {
        x: 7.4,
        front: -13.5,
        back: 14.0,
        y: 14.0,
        w: 4.3,
        d: 4.7,
        coat,
        socks: dark,
        sock: 0.35,
        paw: 1.3,
    };
    beast(
        l,
        b,
        (v(0.0, 25.5, -19.0), h),
        (v(0.0, 24.0, 21.5), t),
        1.0,
        44.0,
    )
}

fn wolf(variant: u8) -> Shape {
    let (coat, back, pale) = match variant {
        1 => (c::WHITE, c::LIGHT_GREY, c::WHITE),
        _ => (c::LIGHT_GREY, c::DARK_GREY, c::CREAM),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-16.0, 5.0, 6.0, 19.5, 2.0),
            (-12.0, 7.2, 8.0, 18.5, 2.6),
            (-4.0, 6.8, 7.4, 18.5, 2.6),
            (6.0, 5.4, 5.8, 19.0, 2.2),
            (13.0, 5.9, 6.0, 18.6, 2.2),
            (16.5, 4.0, 4.2, 18.6, 1.8),
        ],
        coat,
    );
    // Its darker back, like a saddle, and its pale chest.
    b.hull(
        0.0,
        &[
            (-14.0, 5.0, 1.6, 25.6, 1.0),
            (-4.0, 5.2, 1.6, 25.2, 1.0),
            (6.0, 4.2, 1.6, 24.2, 1.0),
            (15.0, 4.0, 1.4, 23.6, 1.0),
        ],
        back,
    );
    b.hull(
        0.0,
        &[
            (-17.3, 3.4, 4.6, 17.5, 1.2),
            (-14.0, 4.8, 5.4, 15.5, 1.4),
            (-8.0, 4.6, 3.0, 12.8, 1.2),
        ],
        pale,
    );
    b.studs(&[(-9.0, 26.9), (-1.0, 26.5), (7.0, 25.6)], 0.0, 2.3, back);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (5.0, 5.2, 5.6, -2.5, 2.0),
            (0.0, 6.0, 6.0, 0.0, 2.2),
            (-5.0, 6.0, 5.4, 1.6, 2.0),
            (-9.5, 5.2, 4.4, 1.6, 1.8),
        ],
        coat,
    );
    // Cheeks, muzzle and nose; a dark brow down to it.
    h.hull(
        0.0,
        &[(-5.0, 6.5, 2.8, -1.4, 1.0), (-9.8, 5.0, 2.8, -1.4, 1.0)],
        pale,
    );
    h.hull(
        0.0,
        &[(-9.0, 3.0, 2.8, -0.6, 1.0), (-16.5, 2.3, 2.1, -0.9, 0.8)],
        pale,
    );
    h.hull(
        0.0,
        &[
            (-3.0, 2.8, 1.0, 6.4, 0.5),
            (-10.0, 1.9, 1.0, 5.2, 0.5),
            (-15.5, 1.3, 0.8, 1.0, 0.4),
        ],
        back,
    );
    h.cube(v(0.0, 0.7, -16.7), v(1.4, 1.1, 0.8), c::BLACK);
    h.eyes(v(3.7, 2.9, -9.5), 0.85);
    h.ears(v(3.9, 6.6, -2.0), 2.1, 6.0, back, pale);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 1.6, 1.6, 0.0, 0.7),
            (4.0, 2.7, 2.7, 0.0, 1.2),
            (12.0, 3.0, 3.0, 0.0, 1.3),
        ],
        coat,
    );
    t.hull(
        0.0,
        &[(12.0, 2.9, 2.9, 0.0, 1.3), (17.0, 1.2, 1.2, 0.0, 0.5)],
        back,
    );
    let l = Legs {
        x: 4.2,
        front: -11.0,
        back: 12.0,
        y: 14.5,
        w: 2.3,
        d: 2.7,
        coat,
        socks: pale,
        sock: 0.5,
        paw: 1.45,
    };
    beast(
        l,
        b,
        (v(0.0, 24.0, -15.5), h),
        (v(0.0, 21.5, 16.0), t),
        1.0,
        38.0,
    )
}

/// Leaner than a wolf, all legs, ears and tail; 1 is the desert's, paler.
fn coyote(variant: u8) -> Shape {
    let (coat, back, legs) = match variant {
        1 => (c::TAN, c::DARK_TAN, c::TAN),
        _ => (c::DARK_TAN, c::DARK_GREY, c::TAN),
    };
    let (pale, rust) = (c::CREAM, c::REDDISH_BROWN);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-13.0, 3.8, 4.4, 17.2, 1.6),
            (-9.5, 5.2, 6.2, 16.4, 2.0),
            (-3.0, 4.9, 5.5, 16.6, 2.0),
            (4.0, 3.9, 4.2, 17.4, 1.7),
            (10.0, 4.5, 4.8, 17.0, 1.8),
            (13.0, 3.0, 3.4, 17.0, 1.4),
        ],
        coat,
    );
    // The dark along its back, from its mane to its tail.
    b.hull(
        0.0,
        &[
            (-11.5, 3.9, 1.4, 21.8, 0.8),
            (-3.0, 3.9, 1.3, 21.5, 0.8),
            (4.0, 3.0, 1.2, 21.0, 0.7),
            (12.5, 2.7, 1.2, 20.6, 0.7),
        ],
        back,
    );
    b.hull(
        0.0,
        &[
            (-14.0, 2.7, 3.7, 15.4, 1.0),
            (-11.0, 3.8, 4.4, 13.5, 1.2),
            (-5.0, 3.5, 2.0, 11.7, 0.9),
        ],
        pale,
    );
    b.studs(&[(-7.5, 22.9), (-0.5, 22.7), (6.5, 22.0)], 0.0, 1.9, back);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (4.0, 4.0, 4.4, -2.2, 1.6),
            (0.0, 4.8, 4.8, 0.0, 1.8),
            (-4.5, 4.7, 4.2, 1.1, 1.6),
            (-7.5, 3.8, 3.3, 1.0, 1.4),
        ],
        coat,
    );
    // Pale cheeks and chin, and a long rusty muzzle.
    h.hull(
        0.0,
        &[(-3.5, 5.1, 2.0, -1.5, 0.8), (-7.9, 3.7, 2.0, -1.5, 0.8)],
        pale,
    );
    h.hull(
        0.0,
        &[(-7.0, 2.2, 1.2, -1.7, 0.5), (-14.4, 1.4, 0.9, -1.6, 0.4)],
        pale,
    );
    h.hull(
        0.0,
        &[
            (-6.0, 2.4, 1.6, 0.8, 0.7),
            (-11.0, 1.6, 1.2, 0.0, 0.5),
            (-14.6, 1.25, 0.9, -0.4, 0.4),
        ],
        rust,
    );
    h.cube(v(0.0, -0.1, -14.8), v(1.05, 0.85, 0.65), c::BLACK);
    h.eyes(v(2.8, 2.0, -7.5), 0.78);
    h.ears(v(3.2, 4.8, -1.6), 2.1, 7.0, rust, pale);
    // A brush of a tail, black at the tip.
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 1.3, 1.3, 0.0, 0.6),
            (3.0, 2.3, 2.3, 0.0, 1.0),
            (9.0, 3.1, 3.1, 0.0, 1.3),
            (13.0, 2.8, 2.8, 0.0, 1.2),
        ],
        coat,
    );
    t.hull(
        0.0,
        &[(13.0, 2.75, 2.75, 0.0, 1.2), (17.5, 0.9, 0.9, 0.0, 0.4)],
        c::BLACK,
    );
    let l = Legs {
        x: 3.1,
        front: -9.0,
        back: 9.5,
        y: 13.5,
        w: 1.65,
        d: 1.95,
        coat,
        socks: legs,
        sock: 0.45,
        paw: 1.45,
    };
    beast(
        l,
        b,
        (v(0.0, 21.2, -12.5), h),
        (v(0.0, 18.8, 12.5), t),
        1.0,
        35.0,
    )
}

fn fox(variant: u8) -> Shape {
    let (coat, socks, pale) = match variant {
        1 => (c::WHITE, c::WHITE, c::WHITE),
        2 => (c::TAN, c::TAN, c::CREAM),
        _ => (c::ORANGE, c::BLACK, c::WHITE),
    };
    // Desert foxes are mostly ears.
    let (ear_w, ear_h) = match variant {
        1 => (1.7, 2.8),
        2 => (2.6, 8.0),
        _ => (2.0, 5.0),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-11.0, 3.4, 3.8, 11.6, 1.4),
            (-8.0, 4.7, 4.9, 11.0, 1.8),
            (0.0, 4.4, 4.5, 11.2, 1.8),
            (7.0, 4.6, 4.6, 11.3, 1.8),
            (10.5, 3.2, 3.4, 11.3, 1.4),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-11.8, 2.4, 3.0, 10.4, 0.9),
            (-9.0, 3.4, 3.4, 8.8, 1.0),
            (-4.0, 3.0, 1.4, 7.3, 0.7),
        ],
        pale,
    );
    b.studs(&[(-5.0, 15.7), (1.5, 15.6), (7.5, 15.6)], 0.0, 1.7, coat);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (3.0, 3.8, 3.8, -1.5, 1.4),
            (-1.0, 5.2, 4.6, 0.5, 1.7),
            (-5.5, 5.0, 4.2, 0.7, 1.6),
            (-7.5, 3.9, 3.4, 0.5, 1.4),
        ],
        coat,
    );
    // White cheeks, and a pointed face.
    h.hull(
        0.0,
        &[
            (-2.5, 5.7, 1.9, -1.8, 0.8),
            (-7.9, 4.0, 1.9, -1.8, 0.8),
            (-12.0, 1.5, 1.1, -1.5, 0.5),
        ],
        pale,
    );
    h.hull(
        0.0,
        &[(-7.0, 2.2, 1.6, 0.8, 0.7), (-12.0, 1.2, 0.8, -0.2, 0.4)],
        coat,
    );
    h.cube(v(0.0, -0.4, -12.2), v(0.95, 0.8, 0.6), c::BLACK);
    h.eyes(v(2.9, 1.5, -7.4), 0.8);
    let back = if variant == 0 { c::BLACK } else { coat };
    h.ears(v(3.3, 4.7, -2.5), ear_w, ear_h, back, pale);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 1.1, 1.1, 0.0, 0.5),
            (3.0, 2.4, 2.4, 0.0, 1.0),
            (9.0, 3.4, 3.4, 0.0, 1.4),
            (13.0, 3.0, 3.0, 0.0, 1.3),
        ],
        coat,
    );
    let tip = if variant == 2 { c::BLACK } else { pale };
    t.hull(
        0.0,
        &[(13.0, 2.95, 2.95, 0.0, 1.3), (17.5, 0.9, 0.9, 0.0, 0.4)],
        tip,
    );
    let l = Legs {
        x: 2.8,
        front: -7.5,
        back: 7.5,
        y: 9.0,
        w: 1.5,
        d: 1.7,
        coat,
        socks,
        sock: 0.4,
        paw: 1.45,
    };
    beast(
        l,
        b,
        (v(0.0, 15.0, -10.0), h),
        (v(0.0, 12.5, 10.0), t),
        1.0,
        26.0,
    )
}

fn raccoon() -> Shape {
    let (coat, dark, pale) = (c::LIGHT_GREY, c::BLACK, c::WHITE);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-8.5, 3.6, 3.8, 9.6, 1.4),
            (-5.5, 5.0, 5.0, 9.6, 1.9),
            (2.0, 6.0, 5.8, 10.0, 2.2),
            (7.0, 5.6, 5.4, 9.6, 2.2),
            (9.8, 3.6, 3.6, 9.2, 1.6),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.0, 3.4, 1.1, 14.2, 0.6),
            (2.0, 4.0, 1.1, 15.5, 0.6),
            (9.0, 3.2, 1.1, 13.8, 0.6),
        ],
        c::DARK_GREY,
    );
    b.studs(&[(-3.0, 16.1), (3.5, 16.4)], 0.0, 1.8, c::DARK_GREY);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.5, 3.8, 3.8, -1.0, 1.4),
            (-1.0, 5.4, 4.6, 0.5, 1.8),
            (-5.0, 5.2, 4.2, 0.6, 1.7),
            (-7.0, 4.0, 3.4, 0.3, 1.4),
        ],
        coat,
    );
    // The mask, between a white brow and a white muzzle.
    h.hull(
        0.0,
        &[(-3.0, 5.75, 1.6, 0.7, 0.6), (-7.4, 4.3, 1.6, 0.5, 0.6)],
        dark,
    );
    h.hull(
        0.0,
        &[(-4.0, 5.4, 0.7, 3.0, 0.3), (-7.2, 3.9, 0.7, 2.7, 0.3)],
        pale,
    );
    h.hull(
        0.0,
        &[
            (-5.0, 4.6, 1.5, -2.2, 0.6),
            (-7.6, 3.3, 1.5, -2.0, 0.6),
            (-10.8, 1.5, 1.1, -1.7, 0.5),
        ],
        pale,
    );
    h.cube(v(0.0, -0.9, -10.9), v(0.95, 0.75, 0.6), c::BLACK);
    // (Black on black: they need a rim.)
    for side in [-1.0, 1.0] {
        h.cube(v(side * 2.75, 0.7, -7.2), v(0.95, 0.95, 0.5), pale);
    }
    h.eyes(v(2.75, 0.7, -7.6), 0.72);
    h.round_ears(v(4.1, 5.2, -1.5), 1.7, coat, dark);
    let mut t = Model::default();
    for (k, z) in [0.0f32, 3.0, 6.0, 9.0, 12.0].into_iter().enumerate() {
        let r = [1.9, 2.5, 2.7, 2.6, 2.1][k];
        let next = [2.4, 2.7, 2.6, 2.1, 1.1][k];
        t.hull(
            0.0,
            &[(z, r, r, 0.0, 0.9), (z + 3.0, next, next, 0.0, 0.6)],
            if k % 2 == 0 { coat } else { dark },
        );
    }
    let l = Legs {
        x: 3.3,
        front: -5.0,
        back: 5.5,
        y: 6.5,
        w: 1.6,
        d: 1.8,
        coat: c::DARK_GREY,
        socks: dark,
        sock: 0.4,
        paw: 1.5,
    };
    beast(
        l,
        b,
        (v(0.0, 12.0, -8.0), h),
        (v(0.0, 10.5, 9.0), t),
        1.0,
        22.0,
    )
}

fn cat(variant: u8) -> Shape {
    let (coat, marks, pale) = match variant {
        1 => (c::GOLD, c::BLACK, c::CREAM),
        2 => (c::SANDSTONE, c::DARK_TAN, c::CREAM),
        _ => (c::DARK_TAN, c::BROWN, c::TAN),
    };
    let coat = if variant == 1 { c::TAN } else { coat };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-9.5, 2.8, 3.2, 11.0, 1.2),
            (-7.0, 3.8, 4.1, 10.8, 1.6),
            (0.0, 3.6, 3.8, 10.8, 1.6),
            (6.0, 3.8, 4.0, 10.8, 1.6),
            (9.0, 2.6, 2.9, 10.8, 1.2),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[(-9.9, 2.0, 2.4, 10.2, 0.8), (-7.0, 2.8, 2.6, 8.7, 0.8)],
        pale,
    );
    if variant == 1 {
        // Spots, in rows down its sides and along its back.
        for z in [-6.0f32, -2.5, 1.0, 4.5] {
            for side in [-1.0, 1.0] {
                b.cube(v(side * 3.45, 12.4, z), v(0.45, 0.9, 1.0), marks);
                b.cube(v(side * 3.45, 9.6, z + 1.7), v(0.45, 0.8, 0.9), marks);
                b.cube(v(side * 1.3, 14.5, z + 1.6), v(0.6, 0.35, 0.9), marks);
            }
        }
    } else {
        for z in [-5.5f32, -1.8, 1.9, 5.6] {
            b.hull(
                0.0,
                &[
                    (z - 0.65, 4.05, 2.9, 12.2, 1.4),
                    (z + 0.65, 4.05, 2.9, 12.2, 1.4),
                ],
                marks,
            );
        }
    }
    b.studs(&[(-3.6, 14.7), (3.7, 14.7)], 0.0, 1.4, coat);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.5, 3.0, 3.2, -1.2, 1.2),
            (-0.5, 4.7, 4.2, 0.6, 1.7),
            (-5.0, 4.7, 4.0, 0.7, 1.7),
            (-6.8, 3.6, 3.0, 0.5, 1.4),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-5.5, 2.5, 1.5, -1.3, 0.7), (-8.0, 1.9, 1.2, -1.2, 0.6)],
        pale,
    );
    h.cube(v(0.0, -0.3, -8.0), v(0.7, 0.5, 0.4), c::PINK);
    // Green eyes with a slit.
    for side in [-1.0, 1.0] {
        h.cube(v(side * 2.45, 1.3, -6.5), v(1.0, 0.95, 0.5), c::LIME);
        h.cube(v(side * 2.45, 1.3, -6.9), v(0.35, 0.85, 0.35), c::BLACK);
    }
    for x in [-1.4f32, 0.0, 1.4] {
        h.cube(v(x, 4.6, -3.4), v(0.4, 0.35, 1.7), marks);
    }
    h.ears(v(2.9, 4.6, -1.4), 1.7, 3.6, coat, c::PINK);
    let mut t = Model::default();
    let tip = 9.0;
    t.tube(
        &[
            (v(0.0, 0.0, -0.8), 1.0),
            (v(0.0, 0.2, 4.0), 1.15),
            (v(0.0, 1.2, tip), 1.15),
        ],
        coat,
    );
    t.tube(&[(v(0.0, 1.2, tip), 1.17), (v(0.0, 2.8, 12.0), 0.9)], marks);
    let l = Legs {
        x: 2.3,
        front: -6.6,
        back: 6.4,
        y: 8.6,
        w: 1.25,
        d: 1.4,
        coat,
        socks: coat,
        sock: 0.5,
        paw: 1.5,
    };
    beast(
        l,
        b,
        (v(0.0, 14.0, -8.6), h),
        (v(0.0, 13.0, 8.6), t),
        1.0,
        24.0,
    )
}

/// What's on a big cat's coat.
#[derive(Clone, Copy, PartialEq)]
enum Marks {
    None,
    Stripes,
    /// Small, and all over.
    Spots,
    /// Rings with this colour in the middle.
    Rosettes(Colour),
}

/// A big cat's build and coat: all are one model, the size of a leopard.
struct Cat {
    coat: Colour,
    pale: Colour,
    marks: Marks,
    dark: Colour,
    /// How stout its body and legs are, how long its legs, how large its
    /// head, all of a leopard's.
    stout: f32,
    legs: f32,
    head: f32,
    /// How long and how thick its tail is, and the end of it.
    tail: (f32, f32),
    tip: Colour,
    mane: Option<(Colour, Colour)>,
    /// Black from its eyes down to its mouth.
    tears: bool,
    /// How large it's drawn.
    size: f64,
}

const LEOPARD: Cat = Cat {
    coat: c::TAN,
    pale: c::CREAM,
    marks: Marks::Rosettes(c::GOLD),
    dark: c::BLACK,
    stout: 1.0,
    legs: 1.0,
    head: 1.0,
    tail: (22.0, 1.5),
    tip: c::BLACK,
    mane: None,
    tears: false,
    size: 1.0,
};
/// Stockier than a leopard, with larger rosettes.
const JAGUAR: Cat = Cat {
    coat: c::GOLD,
    marks: Marks::Rosettes(c::ORANGE),
    stout: 1.18,
    legs: 0.9,
    head: 1.12,
    tail: (17.0, 1.6),
    ..LEOPARD
};
/// One of those, black, and its rosettes only just there.
const PANTHER: Cat = Cat {
    coat: c::BLACK,
    pale: c::BLACK,
    marks: Marks::Rosettes(c::BLACK),
    dark: c::OBSIDIAN,
    ..LEOPARD
};
const COUGAR: Cat = Cat {
    coat: c::TAN,
    pale: c::CREAM,
    marks: Marks::None,
    dark: c::BROWN,
    head: 0.92,
    tail: (22.0, 1.7),
    tip: c::BROWN,
    ..LEOPARD
};
/// Short in the leg, and a tail as long as the rest of it.
const SNOW_LEOPARD: Cat = Cat {
    coat: c::LIGHT_GREY,
    pale: c::WHITE,
    marks: Marks::Rosettes(c::LIGHT_GREY),
    dark: c::DARK_GREY,
    stout: 1.05,
    legs: 0.84,
    tail: (29.0, 2.7),
    tip: c::DARK_GREY,
    size: 0.95,
    ..LEOPARD
};
const CHEETAH: Cat = Cat {
    coat: c::GOLD,
    marks: Marks::Spots,
    stout: 0.78,
    legs: 1.3,
    head: 0.78,
    tail: (21.0, 1.4),
    tears: true,
    ..LEOPARD
};
const LIONESS: Cat = Cat {
    coat: c::TAN,
    pale: c::CREAM,
    marks: Marks::None,
    dark: c::BROWN,
    stout: 1.05,
    legs: 1.05,
    head: 1.08,
    tail: (19.0, 1.2),
    tip: c::BROWN,
    size: 1.2,
    ..LEOPARD
};
const LION: Cat = Cat {
    stout: 1.12,
    mane: Some((c::REDDISH_BROWN, c::BROWN)),
    size: 1.25,
    ..LIONESS
};
const TIGER: Cat = Cat {
    coat: c::ORANGE,
    pale: c::WHITE,
    marks: Marks::Stripes,
    stout: 1.14,
    head: 1.14,
    tail: (20.0, 1.8),
    size: 1.25,
    ..LEOPARD
};

fn big_cat(cat: &Cat) -> Shape {
    let (coat, pale, dark) = (cat.coat, cat.pale, cat.dark);
    let leg = 13.0 * cat.legs;
    let w = cat.stout;
    // Its body: deep in the chest, slim behind it, on legs `leg` long.
    let mid = leg + 3.0;
    let ring = |z: f32, x: f32, h: f32, y: f32| (z, x * w, h * w, mid + y, 0.42 * x * w);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            ring(-16.0, 4.0, 4.4, 1.2),
            ring(-12.0, 5.7, 6.1, 0.7),
            ring(-4.0, 5.4, 5.5, 0.6),
            ring(5.0, 4.9, 4.9, 1.2),
            ring(11.0, 5.6, 5.6, 1.0),
            ring(15.5, 3.7, 4.0, 1.0),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            ring(-16.6, 2.8, 3.2, 0.4),
            ring(-12.0, 4.0, 2.2, -4.1),
            ring(-3.0, 3.8, 1.6, -3.6),
            ring(8.0, 3.2, 1.6, -2.8),
        ],
        pale,
    );
    // How far out its side is, and how high its back, at `z`.
    let side = |z: f32| {
        let (a, b) = if z < -4.0 { (5.7, 5.4) } else { (5.4, 4.9) };
        let t = if z < -4.0 {
            (z + 12.0) / 8.0
        } else {
            (z + 4.0) / 9.0
        };
        let end = if z > 5.0 {
            4.9 + 0.7 * ((z - 5.0) / 6.0).min(1.0)
        } else {
            a + (b - a) * t.clamp(0.0, 1.0)
        };
        end * w
    };
    let back = |z: f32| mid + if z < 0.0 { 0.7 } else { 1.1 } + 1.02 * side(z);
    match cat.marks {
        Marks::None => {}
        Marks::Stripes => {
            // Over its back and down its sides, thinner lower down.
            for (k, z) in [-12.0f32, -8.0, -4.0, 0.0, 4.0, 8.0, 12.0]
                .into_iter()
                .enumerate()
            {
                let (x, y) = (side(z), back(z));
                b.cube(v(0.0, y - 0.1, z), v(0.55 * x, 0.45, 0.85), dark);
                for s in [-1.0, 1.0] {
                    let low = if k % 2 == 0 { 3.4 } else { 2.3 } * w;
                    b.hull(
                        s * x,
                        &[
                            (z - 0.8, 0.35, low, mid + 2.4 * w - 0.5 * low + 0.6, 0.15),
                            (z + 0.8, 0.35, low, mid + 2.4 * w - 0.5 * low + 0.6, 0.15),
                        ],
                        dark,
                    );
                }
            }
        }
        Marks::Spots | Marks::Rosettes(_) => {
            // In rows, each half a step on from the one over it.
            let (step, r) = match cat.marks {
                Marks::Spots => (3.0, 0.62),
                _ => (4.6, 1.25),
            };
            // (Flat on it, each as wide as its body is there: as blocks
            // they'd be more than all the rest of it.)
            let mut spot = |s: f32, y: f32, z: f32, r: f32, out: f32, colour: Colour| {
                let p = |y: f32, z: f32| v(s * (side(z) + out), y, z);
                let mut q = [
                    p(y - r, z + r),
                    p(y - r, z - r),
                    p(y + r, z - r),
                    p(y + r, z + r),
                ];
                if s < 0.0 {
                    q.reverse();
                }
                b.quad(q, colour);
            };
            for k in 0..(25.5 / step) as usize {
                let z = -12.0 + step * k as f32;
                for (row, up) in [2.4f32, -0.4, -2.8].into_iter().enumerate() {
                    let z = z + if row % 2 == 1 { 0.5 * step } else { 0.0 };
                    for s in [-1.0, 1.0] {
                        let y = mid + 0.8 + up * w;
                        spot(s, y, z, r, 0.2, dark);
                        if let Marks::Rosettes(inside) = cat.marks {
                            spot(s, y, z, 0.5 * r, 0.32, inside);
                        }
                    }
                }
            }
            for k in 0..(25.5 / step) as usize {
                for s in [-1.0, 1.0] {
                    let z = -12.0 + step * (k as f32 + 0.2 + 0.2 * s);
                    b.cube(
                        v(s * 0.36 * side(z), back(z) - 0.15, z),
                        v(0.8 * r, 0.4, 0.8 * r),
                        dark,
                    );
                }
            }
        }
    }
    b.studs(
        &[
            (-8.0, back(-8.0) + 0.6),
            (0.0, back(0.0) + 0.6),
            (8.0, back(8.0) + 0.6),
        ],
        0.0,
        1.9,
        coat,
    );

    // Its head: round, with a short broad muzzle.
    let q = cat.head;
    let ring = |z: f32, x: f32, h: f32, y: f32| (z * q, x * q, h * q, y * q, 0.4 * x * q);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            ring(5.0, 4.2, 4.6, -2.0),
            ring(0.0, 5.4, 5.2, 0.2),
            ring(-5.0, 5.3, 4.8, 0.9),
            ring(-8.0, 4.2, 3.8, 0.6),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[
            ring(-6.5, 3.4, 2.3, -1.7),
            ring(-11.0, 2.7, 1.9, -1.6),
            ring(-11.8, 2.0, 1.3, -1.6),
        ],
        pale,
    );
    h.hull(
        0.0,
        &[ring(-7.0, 1.7, 1.3, 0.9), ring(-11.4, 1.2, 0.8, 0.1)],
        coat,
    );
    let nose = if pale == c::BLACK {
        c::DARK_GREY
    } else {
        c::PINK
    };
    h.cube(v(0.0, -0.3, -11.8) * q, v(1.2, 0.75, 0.5) * q, nose);
    for s in [-1.0, 1.0] {
        let eye = v(s * 2.7, 1.9, -7.9) * q;
        h.cube(eye, v(1.05, 0.95, 0.5) * q, c::YELLOW);
        h.cube(eye - v(0.0, 0.0, 0.45) * q, v(0.45, 0.7, 0.3) * q, c::BLACK);
        if cat.tears {
            h.cube(v(s * 2.0, -0.4, -8.5) * q, v(0.35, 1.9, 0.9) * q, c::BLACK);
        }
        match cat.marks {
            Marks::Stripes => {
                for (y, z) in [(3.2f32, -2.0f32), (0.4, -3.0)] {
                    h.cube(v(s * 5.25, y, z) * q, v(0.35, 0.6, 2.0) * q, dark);
                }
                h.cube(v(s * 1.5, 5.3, -4.5) * q, v(0.45, 0.45, 2.0) * q, dark);
            }
            Marks::Spots | Marks::Rosettes(_) => {
                for (x, z) in [(1.2f32, -6.0f32), (2.4, -3.6)] {
                    h.cube(v(s * x, 5.2, z) * q, v(0.5, 0.5, 0.5) * q, dark);
                }
            }
            Marks::None => {}
        }
    }
    if let Some((mane, deep)) = cat.mane {
        // A great ruff round its face, darker behind and below.
        let ring = |z: f32, r: f32, y: f32| (z, r, r, y, 0.42 * r);
        h.hull(
            0.0,
            &[
                ring(-3.4, 6.9, 0.3),
                ring(-1.2, 8.8, 0.0),
                ring(2.0, 9.0, -0.6),
            ],
            mane,
        );
        h.hull(
            0.0,
            &[
                ring(1.8, 9.2, -1.3),
                ring(6.0, 8.2, -2.4),
                ring(9.5, 5.6, -3.0),
            ],
            deep,
        );
        h.hull(
            0.0,
            &[(-4.0, 3.4, 3.2, -6.6, 1.2), (3.0, 4.4, 4.2, -8.4, 1.6)],
            deep,
        );
        h.round_ears(v(5.0, 7.0, -3.0), 1.9, coat, pale);
    } else {
        h.round_ears(v(3.9, 5.3, -2.0) * q, 2.0 * q, coat, pale);
    }

    // Its tail curls up at the end.
    let (long, thick) = cat.tail;
    let at = |t: f32| {
        v(
            0.0,
            7.5 * (t - 0.45).max(0.0).powi(2) * 0.3 * long / 6.0,
            long * t,
        )
    };
    let mut t = Model::default();
    t.tube(
        &[
            (at(-0.05), 0.9 * thick),
            (at(0.3), thick),
            (at(0.6), 1.05 * thick),
            (at(0.85), thick),
        ],
        coat,
    );
    let tuft = if cat.size > 1.1 && cat.marks == Marks::None {
        2.0
    } else {
        1.02
    };
    t.tube(
        &[(at(0.84), tuft * thick), (at(1.0), 0.6 * tuft * thick)],
        cat.tip,
    );
    if cat.marks != Marks::None {
        for k in 1..5 {
            let p = 0.17 * k as f32;
            t.tube(&[(at(p), 1.12 * thick), (at(p + 0.05), 1.12 * thick)], dark);
        }
    }
    let l = Legs {
        x: 3.4 * w,
        front: -10.5,
        back: 10.5,
        y: leg,
        w: 1.95 * w.max(0.85),
        d: 2.3 * w.max(0.85),
        coat,
        socks: if cat.marks == Marks::Stripes {
            coat
        } else {
            pale
        },
        sock: 0.55,
        paw: 1.4,
    };
    beast(
        l,
        b,
        (v(0.0, mid + 5.4 * w.max(0.9), -14.5), h),
        (v(0.0, mid + 2.6, 14.5), t),
        cat.size,
        (mid + 5.4 + 9.0 * q) as f64 * cat.size,
    )
}

/// (Twice as large as life.)
fn squirrel(variant: u8) -> Shape {
    let (coat, tail_, pale) = match variant {
        1 => (c::LIGHT_GREY, c::DARK_GREY, c::WHITE),
        _ => (c::REDDISH_BROWN, c::ORANGE, c::CREAM),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-7.0, 2.8, 2.8, 7.6, 1.2),
            (-3.0, 4.0, 4.0, 7.4, 1.6),
            (4.0, 5.2, 5.2, 7.4, 2.2),
            (8.0, 3.8, 4.0, 7.0, 1.8),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.4, 1.9, 2.0, 6.9, 0.7),
            (-3.0, 2.9, 2.0, 4.9, 0.7),
            (4.0, 3.4, 1.8, 3.6, 0.7),
        ],
        pale,
    );
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.0, 2.8, 2.8, -0.8, 1.1),
            (-1.0, 4.2, 4.0, 0.4, 1.6),
            (-5.0, 4.0, 3.6, 0.4, 1.5),
            (-7.6, 2.4, 2.2, -0.4, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-4.5, 3.2, 1.3, -2.2, 0.6), (-8.2, 1.7, 1.2, -1.6, 0.6)],
        pale,
    );
    h.cube(v(0.0, -0.4, -8.0), v(0.7, 0.6, 0.5), c::BLACK);
    h.eyes(v(3.3, 1.2, -5.2), 1.1);
    h.ears(v(2.6, 4.0, -0.8), 1.3, 4.2, coat, tail_);
    // Its tail, up and over at the end, as big as the rest of it.
    let mut t = Model::default();
    let path = [
        (0.0, 0.0, 1.6),
        (1.5, 4.0, 2.7),
        (7.0, 6.8, 3.7),
        (13.5, 6.2, 4.0),
        (18.0, 3.4, 3.6),
        (19.5, 6.6, 2.0),
    ];
    let path: Vec<(Vec3, f32)> = (path.iter()).map(|&(y, z, r)| (v(0.0, y, z), r)).collect();
    t.tube(&path[..5], tail_);
    t.tube(&[(path[4].0, 3.5), (v(0.0, 18.4, 0.8), 1.6)], pale);
    let l = Legs {
        x: 2.8,
        front: -4.0,
        back: 5.0,
        y: 5.0,
        w: 1.3,
        d: 1.5,
        coat,
        socks: coat,
        sock: 0.4,
        paw: 1.9,
    };
    beast(
        l,
        b,
        (v(0.0, 10.6, -6.2), h),
        (v(0.0, 7.6, 7.0), t),
        0.55,
        12.0,
    )
}

fn rabbit(variant: u8) -> Shape {
    let (coat, pale) = match variant {
        1 => (c::WHITE, c::WHITE),
        2 => (c::SANDSTONE, c::CREAM),
        _ => (c::DARK_TAN, c::CREAM),
    };
    // Small in front, and all haunches behind.
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-6.5, 2.8, 3.0, 6.6, 1.2),
            (-3.0, 4.2, 4.2, 6.9, 1.7),
            (4.0, 5.6, 5.6, 7.7, 2.3),
            (8.0, 4.0, 4.4, 7.0, 1.8),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-6.9, 2.2, 2.3, 5.9, 0.8),
            (-2.0, 3.0, 2.0, 4.1, 0.7),
            (4.0, 3.4, 1.4, 2.9, 0.6),
        ],
        pale,
    );
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.0, 2.6, 2.8, -0.6, 1.1),
            (-1.0, 3.8, 3.8, 0.5, 1.5),
            (-5.0, 3.6, 3.4, 0.3, 1.4),
            (-7.6, 2.3, 2.2, -0.5, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-5.0, 2.8, 1.3, -2.0, 0.6), (-8.2, 1.6, 1.2, -1.5, 0.6)],
        pale,
    );
    h.cube(v(0.0, -0.4, -8.0), v(0.7, 0.55, 0.5), c::PINK);
    h.eyes(v(3.1, 1.2, -4.8), 1.1);
    let tips = if variant == 1 { c::DARK_GREY } else { c::PINK };
    h.ears(v(1.8, 3.4, 0.2), 1.35, 9.5, coat, tips);
    // A powder puff.
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-0.5, 1.7, 1.7, 0.6, 0.8),
            (1.4, 2.5, 2.5, 1.0, 1.1),
            (3.2, 1.6, 1.6, 1.0, 0.8),
        ],
        c::WHITE,
    );
    let l = Legs {
        x: 2.9,
        front: -4.0,
        back: 5.0,
        y: 4.4,
        w: 1.3,
        d: 1.8,
        coat,
        socks: pale,
        sock: 0.5,
        paw: 2.0,
    };
    beast(
        l,
        b,
        (v(0.0, 10.4, -5.8), h),
        (v(0.0, 8.0, 7.6), t),
        0.7,
        18.0,
    )
}

fn hedgehog() -> Shape {
    let (spines, tips, face) = (c::BROWN, c::DARK_TAN, c::TAN);
    let rings = [
        (-6.0f32, 3.8f32, 3.4f32, 6.4f32),
        (-2.5, 5.8, 5.2, 7.2),
        (3.0, 6.2, 5.6, 7.4),
        (8.0, 3.6, 3.4, 6.2),
    ];
    let mut b = Model::default();
    b.hull(
        0.0,
        &rings.map(|(z, w, h, y)| (z, w, h, y, 0.42 * w)),
        spines,
    );
    b.hull(
        0.0,
        &[
            (-4.6, 3.0, 1.6, 3.6, 0.7),
            (0.0, 4.6, 1.8, 3.4, 0.8),
            (7.0, 3.0, 1.6, 4.0, 0.7),
        ],
        face,
    );
    // All over but for its belly, each pointing out and back.
    for (row, (z, w, h, y)) in rings.into_iter().enumerate() {
        let next = rings.get(row + 1).copied().unwrap_or((9.0, 2.0, 2.0, 6.0));
        for half in 0..2 {
            let mix = |a: f32, b: f32| if half == 0 { a } else { 0.5 * (a + b) };
            let (z, w, h, y) = (
                mix(z, next.0),
                mix(w, next.1),
                mix(h, next.2),
                mix(y, next.3),
            );
            for k in 0..6 {
                let turn = -1.65 + 3.3 * (k as f32 + 0.5 * half as f32) / 5.5;
                let out = v(turn.sin(), turn.cos(), 0.0);
                let on = v(0.0, y, z) + out * v(w, h, 0.0) * 0.86;
                let to = on + (out + v(0.0, 0.0, 0.75)) * 2.5;
                b.cone(on, to, 0.75, if k % 2 == half { tips } else { spines });
            }
        }
    }
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.0, 2.8, 2.6, 0.0, 1.1),
            (-1.5, 3.2, 2.9, 0.0, 1.2),
            (-4.5, 1.8, 1.6, -0.8, 0.7),
            (-6.8, 0.9, 0.9, -0.7, 0.4),
        ],
        face,
    );
    // (The back of it's spines, too: that's what shows of it rolled up.)
    h.hull(
        0.0,
        &[(0.6, 3.5, 3.2, 0.1, 1.3), (2.6, 2.9, 2.7, 0.1, 1.1)],
        spines,
    );
    h.cube(v(0.0, -0.5, -7.2), v(0.9, 0.8, 0.7), c::BLACK);
    h.eyes(v(2.0, 0.7, -3.4), 0.8);
    h.round_ears(v(2.6, 2.6, -0.6), 1.1, face, c::PINK);
    let mut t = Model::default();
    t.cube(v(0.0, 0.0, 0.6), v(0.6, 0.6, 0.9), face);
    let l = Legs {
        x: 2.7,
        front: -3.4,
        back: 4.0,
        y: 3.2,
        w: 1.1,
        d: 1.2,
        coat: face,
        socks: face,
        sock: 0.5,
        paw: 1.6,
    };
    beast(
        l,
        b,
        (v(0.0, 5.6, -6.2), h),
        (v(0.0, 5.0, 8.0), t),
        0.62,
        14.0,
    )
}

fn skunk() -> Shape {
    let (coat, pale) = (c::BLACK, c::WHITE);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-8.0, 3.2, 3.4, 8.2, 1.3),
            (-5.0, 4.4, 4.4, 8.2, 1.7),
            (2.0, 5.4, 5.2, 8.7, 2.1),
            (7.0, 5.0, 5.0, 8.6, 2.0),
            (9.6, 3.2, 3.4, 8.4, 1.4),
        ],
        coat,
    );
    // From the back of its neck, in two, to its tail.
    for s in [-1.0, 1.0] {
        b.hull(
            s * 2.5,
            &[
                (-7.6, 1.0, 1.0, 11.0, 0.4),
                (-4.0, 1.3, 1.2, 12.1, 0.5),
                (2.0, 1.5, 1.3, 13.2, 0.5),
                (7.0, 1.4, 1.2, 12.8, 0.5),
                (9.7, 1.0, 1.0, 11.2, 0.4),
            ],
            pale,
        );
    }
    b.studs(&[(-2.0, 13.4), (4.0, 14.1)], 0.0, 1.4, coat);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (2.5, 3.0, 3.2, -0.6, 1.2),
            (-1.0, 4.0, 3.7, 0.4, 1.5),
            (-4.5, 3.4, 3.0, 0.0, 1.3),
            (-8.6, 1.5, 1.4, -0.9, 0.6),
        ],
        coat,
    );
    // The stripe down its nose.
    h.hull(
        0.0,
        &[
            (1.5, 1.9, 0.6, 3.6, 0.25),
            (-1.5, 1.5, 0.6, 3.9, 0.25),
            (-4.8, 0.8, 0.6, 2.8, 0.25),
            (-7.6, 0.5, 0.5, 1.0, 0.2),
        ],
        pale,
    );
    h.cube(v(0.0, -0.8, -8.9), v(0.85, 0.7, 0.5), c::PINK);
    for s in [-1.0, 1.0] {
        h.cube(v(s * 2.5, 0.9, -5.4), v(0.75, 0.75, 0.5), pale);
    }
    h.eyes(v(2.5, 0.9, -5.8), 0.6);
    h.round_ears(v(3.0, 3.6, -0.4), 1.3, coat, c::DARK_GREY);
    // A plume, as big as the rest of it.
    let mut t = Model::default();
    let ring = |z: f32, r: f32, y: f32| (z, r, 0.8 * r, y, 0.4 * r);
    t.hull(
        0.0,
        &[
            ring(0.0, 1.6, 0.0),
            ring(4.0, 3.2, 0.3),
            ring(10.0, 4.4, 0.5),
            ring(15.0, 3.4, 0.3),
        ],
        coat,
    );
    t.hull(0.0, &[ring(14.6, 3.3, 0.3), ring(18.5, 1.4, 0.0)], pale);
    t.hull(
        0.0,
        &[
            (1.0, 1.2, 0.8, 1.6, 0.3),
            (5.0, 1.8, 0.9, 2.7, 0.3),
            (10.0, 2.4, 0.9, 3.7, 0.3),
            (15.0, 2.2, 0.9, 2.6, 0.3),
        ],
        pale,
    );
    let l = Legs {
        x: 3.0,
        front: -4.6,
        back: 5.4,
        y: 5.2,
        w: 1.5,
        d: 1.7,
        coat,
        socks: coat,
        sock: 0.4,
        paw: 1.6,
    };
    beast(
        l,
        b,
        (v(0.0, 9.8, -7.4), h),
        (v(0.0, 9.6, 8.8), t),
        0.9,
        19.0,
    )
}

fn deer(variant: u8) -> Shape {
    let rein = variant >= 2;
    let (coat, pale, dark) = if rein {
        (c::DARK_GREY, c::WHITE, c::BLACK)
    } else {
        (c::DARK_TAN, c::CREAM, c::BROWN)
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-16.0, 4.6, 5.0, 29.0, 1.8),
            (-12.0, 6.6, 7.2, 28.0, 2.6),
            (-2.0, 6.8, 7.0, 27.6, 2.6),
            (9.0, 6.4, 6.6, 28.2, 2.6),
            (15.0, 5.6, 5.6, 28.6, 2.2),
            (17.0, 3.6, 3.8, 28.6, 1.6),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[(-11.0, 4.6, 1.6, 21.6, 0.8), (8.0, 4.4, 1.6, 22.4, 0.8)],
        pale,
    );
    // Its rump.
    b.hull(
        0.0,
        &[(14.4, 4.6, 4.4, 28.2, 1.6), (17.5, 3.4, 3.5, 28.2, 1.4)],
        pale,
    );
    if !rein {
        for (z, x, y) in [
            (-7.0f32, 5.6f32, 32.4f32),
            (-1.0, 5.7, 31.6),
            (5.0, 5.5, 32.2),
            (-4.0, 6.3, 29.3),
            (2.5, 6.2, 29.3),
        ] {
            for side in [-1.0, 1.0] {
                b.cube(v(side * x, y, z), v(0.7, 0.8, 0.8), pale);
            }
        }
    }
    b.studs(&[(-7.5, 35.3), (0.0, 34.9), (7.5, 35.0)], 0.0, 2.3, coat);
    // Neck and head in one, forward and up.
    let mut h = Model::default();
    let neck = if rein { pale } else { coat };
    let ring = |y: f32, w: f32, d: f32, z: f32| {
        let k = 0.35 * w;
        (y, w, d, k, -z)
    };
    h.block(
        0.0,
        &[
            ring(-4.0, 4.2, 4.6, 1.5),
            ring(3.0, 3.8, 4.2, -1.0),
            ring(10.0, 3.2, 3.4, -3.6),
            ring(14.0, 3.0, 3.2, -4.6),
        ],
        neck,
    );
    h.hull(
        0.0,
        &[
            (-0.5, 3.2, 3.2, 15.5, 1.2),
            (-4.0, 4.0, 3.9, 15.8, 1.5),
            (-9.0, 3.6, 3.4, 15.4, 1.4),
            (-15.0, 2.5, 2.3, 14.2, 1.0),
        ],
        coat,
    );
    h.hull(
        0.0,
        &[(-14.0, 2.5, 2.2, 13.9, 0.9), (-17.0, 2.2, 1.9, 13.8, 0.9)],
        if rein { pale } else { dark },
    );
    h.cube(v(0.0, 14.7, -17.0), v(1.3, 0.9, 0.7), c::BLACK);
    h.eyes(v(3.5, 16.6, -8.2), 0.95);
    // Ears, out to the sides.
    for side in [-1.0, 1.0] {
        h.tube(
            &[
                (v(side * 3.0, 18.0, -2.6), 1.0),
                (v(side * 5.6, 19.6, -2.2), 1.6),
                (v(side * 8.4, 20.6, -1.6), 0.4),
            ],
            coat,
        );
    }
    if variant != 0 {
        // Antlers: a hind of the reindeer has some, too.
        let k = if variant == 2 { 0.62 } else { 1.0 };
        for side in [-1.0, 1.0] {
            let p = |x: f32, y: f32, z: f32| v(side * (1.8 + x * k), 18.6 + y * k, -3.6 + z * k);
            let horn = c::TAN;
            h.tube(
                &[
                    (p(0.0, 0.0, 0.0), 0.95),
                    (p(3.0, 5.0, 2.5), 0.95),
                    (p(6.5, 10.0, 3.0), 0.85),
                    (p(7.0, 16.0, 0.5), 0.5),
                ],
                horn,
            );
            for (from, to) in [
                (p(0.8, 1.6, 0.6), p(2.0, 5.5, -5.5)),
                (p(3.4, 5.8, 2.6), p(3.2, 11.0, -3.0)),
                (p(6.4, 9.8, 3.0), p(9.5, 13.5, 6.0)),
            ] {
                h.cone(from, to, 0.75, horn);
            }
        }
    }
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-0.5, 1.4, 1.6, 0.0, 0.6),
            (2.5, 1.8, 2.2, -0.8, 0.8),
            (4.5, 1.0, 1.3, -1.6, 0.5),
        ],
        if rein { pale } else { c::WHITE },
    );
    let l = Legs {
        x: 4.0,
        front: -11.5,
        back: 12.0,
        y: 24.0,
        w: 1.8,
        d: 2.1,
        coat,
        socks: if rein { pale } else { coat },
        sock: 0.5,
        paw: 1.25,
    };
    let mut s = beast(
        l,
        b,
        (v(0.0, 31.0, -14.0), h),
        (v(0.0, 31.0, 17.0), t),
        1.0,
        60.0,
    );
    // Hooves.
    for (role, _, m) in &mut s.parts {
        if matches!(role, Role::Leg(_)) {
            m.block(
                0.0,
                &[
                    (-24.05, 1.95, 2.85, 0.6, 0.75),
                    (-22.4, 1.95, 2.75, 0.6, 0.65),
                ],
                c::BLACK,
            );
        }
    }
    s
}

/// A bird's legs, wings, head and all, put together.
struct Bird {
    body: Model,
    head: (Vec3, Model),
    tail: (Vec3, Model),
    /// Where the right wing's jointed, its length and width, and its
    /// colours from the shoulder out.
    wing: (Vec3, f32, f32, [Colour; 3]),
    /// Where the right leg is, how thick, and its foot.
    leg: (Vec3, f32, Colour, bool),
    size: f64,
    top: f64,
}

fn bird(b: Bird) -> Shape {
    let mut parts = vec![
        (Role::Body, DVec3::ZERO, b.body),
        (Role::Head, b.head.0.as_dvec3(), b.head.1),
        (Role::Tail, b.tail.0.as_dvec3(), b.tail.1),
    ];
    let (at, long, wide, colours) = b.wing;
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        // Feathers in three bands, each a little shorter behind.
        for (k, colour) in colours.into_iter().enumerate() {
            let (a, z) = (k as f32 / 3.0, (k + 1) as f32 / 3.0);
            let ring = |t: f32| {
                let x = side * long * t;
                let half = 0.5 * wide * (1.0 - 0.55 * t * t);
                let mid = 0.15 * wide + 0.25 * wide * t;
                let thick = 0.09 * wide * (1.0 - 0.5 * t);
                vec![
                    v(x, thick, mid - half),
                    v(x, thick, mid + half),
                    v(x, -thick, mid + half),
                    v(x, -thick, mid - half),
                ]
            };
            m.loft(&[ring(a), ring(z)], colour);
        }
        let joint = at * v(side, 1.0, 1.0);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    let (at, r, colour, webbed) = b.leg;
    for k in 2..4u8 {
        let side = if k == 2 { 1.0 } else { -1.0 };
        let mut m = Model::default();
        m.tube(
            &[(v(0.0, 0.4 * at.y, 0.0), r), (v(0.0, 0.3 - at.y, 0.0), r)],
            colour,
        );
        let y = 0.35 - at.y;
        let w = if webbed { 1.9 * r } else { 1.2 * r };
        m.hull(
            0.0,
            &[
                (1.5 * r, 0.7 * r, 0.35, y, 0.1),
                (-1.5 * r, w, 0.35, y, 0.1),
                (-3.6 * r, 1.25 * w, 0.35, y, 0.1),
            ],
            colour,
        );
        let joint = at * v(side, 1.0, 1.0);
        parts.push((Role::Leg(k), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Bird,
        parts,
        size: b.size,
        hips: (at.z as f64, at.z as f64),
        leg: at.y as f64,
        top: b.top,
    }
}

/// (One and a half times as large as life.) `variant` 0 a duck, 1 a drake,
/// 2 a duckling.
fn duck(variant: u8) -> Shape {
    let (coat, chest, head, wing) = match variant {
        1 => (c::LIGHT_GREY, c::REDDISH_BROWN, c::DARK_GREEN, c::DARK_GREY),
        2 => (c::YELLOW, c::YELLOW, c::YELLOW, c::YELLOW),
        _ => (c::DARK_TAN, c::DARK_TAN, c::DARK_TAN, c::BROWN),
    };
    let beak = if variant == 1 { c::YELLOW } else { c::ORANGE };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-9.5, 3.4, 3.2, 8.6, 1.3),
            (-6.5, 5.4, 4.6, 7.9, 2.0),
            (-3.0, 6.1, 4.9, 7.7, 2.2),
        ],
        chest,
    );
    b.hull(
        0.0,
        &[
            (-3.0, 6.1, 4.9, 7.7, 2.2),
            (4.0, 5.7, 4.6, 8.0, 2.2),
            (9.0, 3.8, 3.2, 9.3, 1.6),
            (12.0, 1.8, 1.6, 11.0, 0.8),
        ],
        coat,
    );
    if variant != 2 {
        b.studs(&[(0.0, 12.7)], 0.0, 2.2, coat);
    }
    if variant == 0 {
        for z in [-6.0f32, -2.5] {
            for side in [-1.0, 1.0] {
                b.cube(v(side * 5.6, 7.6, z), v(0.6, 0.9, 0.9), c::BROWN);
            }
        }
    }
    let mut h = Model::default();
    // Neck, a drake's white ring round it, and a round head.
    let (r, y) = if variant == 2 { (4.6, 4.6) } else { (3.9, 8.4) };
    h.turned(0.0, &[(-3.0, 2.9), (0.3 * y, 2.6)], chest);
    if variant == 1 {
        h.turned(0.0, &[(0.28 * y, 2.75), (0.42 * y, 2.75)], c::WHITE);
    }
    h.turned(0.0, &[(0.36 * y, 2.5), (y - r * 0.6, 2.6)], head);
    h.turned(
        -0.6,
        &[
            (y - 0.85 * r, 0.6 * r),
            (y - 0.4 * r, 0.95 * r),
            (y + 0.35 * r, r),
            (y + 0.85 * r, 0.62 * r),
        ],
        head,
    );
    h.hull(
        0.0,
        &[
            (-r, 1.7, 1.1, y - 0.4, 0.4),
            (-r - 2.4, 1.9, 0.6, y - 0.9, 0.25),
            (-r - 4.4, 1.7, 0.45, y - 1.0, 0.2),
        ],
        beak,
    );
    h.eyes(v(0.72 * r, y + 0.35 * r, -0.62 * r - 0.6), 0.8);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[(-1.0, 2.0, 1.0, 0.0, 0.4), (4.0, 2.6, 0.5, 1.4, 0.2)],
        if variant == 1 { c::BLACK } else { coat },
    );
    let wing_long = if variant == 2 { 6.0 } else { 14.0 };
    let blue = if variant == 2 { c::YELLOW } else { c::BLUE };
    bird(Bird {
        body: b,
        head: (v(0.0, 9.5, -8.0), h),
        tail: (v(0.0, 10.8, 10.0), t),
        wing: (v(5.6, 10.4, -3.0), wing_long, 7.5, [wing, blue, wing]),
        leg: (v(2.7, 4.0, 1.0), 0.8, c::ORANGE, true),
        size: 0.7,
        top: 17.0,
    })
}

/// (Twice as large as life.)
fn parrot(variant: u8) -> Shape {
    let (coat, wing, belly) = match variant {
        1 => (c::BLUE, [c::BLUE, c::MEDIUM_BLUE, c::DARK_BLUE], c::YELLOW),
        2 => (c::GREEN, [c::GREEN, c::LIME, c::BLUE], c::LIME),
        _ => (c::RED, [c::RED, c::YELLOW, c::BLUE], c::RED),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-7.5, 3.2, 3.0, 8.4, 1.3),
            (-4.0, 4.9, 4.6, 7.8, 2.0),
            (3.0, 4.7, 4.3, 7.6, 2.0),
            (8.0, 2.8, 2.6, 7.6, 1.2),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.8, 2.2, 2.2, 7.4, 0.8),
            (-4.0, 3.6, 2.2, 5.0, 0.8),
            (3.0, 3.2, 2.0, 5.0, 0.8),
        ],
        belly,
    );
    b.studs(&[(0.0, 12.1)], 0.0, 1.8, coat);
    let mut h = Model::default();
    h.turned(
        0.0,
        &[(-2.5, 3.0), (0.6, 3.9), (4.6, 4.2), (6.8, 3.2), (7.4, 2.0)],
        coat,
    );
    // A bare white face, and a beak that comes round and down.
    for side in [-1.0, 1.0] {
        h.cube(v(side * 2.7, 3.2, -2.2), v(1.4, 1.8, 1.7), c::WHITE);
    }
    h.eyes(v(3.75, 3.9, -2.7), 0.8);
    let bill = if variant == 2 { c::ORANGE } else { c::BLACK };
    h.hull(
        0.0,
        &[
            (-3.0, 1.9, 2.3, 3.0, 0.8),
            (-5.6, 1.6, 1.9, 2.8, 0.7),
            (-7.2, 1.1, 1.8, 1.4, 0.5),
            (-7.7, 0.5, 1.0, 0.0, 0.3),
        ],
        bill,
    );
    let mut t = Model::default();
    let long = if variant == 2 { 9.0 } else { 20.0 };
    t.hull(
        0.0,
        &[(-1.5, 2.2, 1.0, 0.0, 0.4), (0.5 * long, 2.0, 0.7, 0.0, 0.3)],
        coat,
    );
    t.hull(
        0.0,
        &[
            (0.5 * long, 1.95, 0.65, 0.0, 0.3),
            (long, 0.7, 0.4, 0.0, 0.2),
        ],
        wing[2],
    );
    bird(Bird {
        body: b,
        head: (v(0.0, 10.4, -7.4), h),
        tail: (v(0.0, 7.6, 8.0), t),
        wing: (v(4.4, 9.8, -3.6), 17.0, 9.0, wing),
        leg: (v(2.0, 4.0, 0.0), 0.8, c::DARK_GREY, false),
        size: 0.62,
        top: 14.0,
    })
}

/// (Three times as large as life.)
fn songbird(variant: u8) -> Shape {
    let (coat, breast, cap, wing) = match variant {
        1 => (c::MEDIUM_BLUE, c::YELLOW, c::BLUE, c::BLUE),
        2 => (c::YELLOW, c::YELLOW, c::BLACK, c::BLACK),
        _ => (c::BROWN, c::ORANGE, c::BROWN, c::BROWN),
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-6.5, 3.6, 3.6, 8.2, 1.5),
            (-3.0, 5.6, 5.3, 7.8, 2.3),
            (3.0, 5.2, 4.7, 8.0, 2.2),
            (7.5, 2.6, 2.4, 8.8, 1.2),
        ],
        coat,
    );
    b.hull(
        0.0,
        &[
            (-7.2, 3.3, 3.4, 7.4, 1.2),
            (-3.2, 4.8, 3.4, 5.6, 1.4),
            (2.0, 4.0, 2.4, 4.9, 1.0),
        ],
        breast,
    );
    let mut h = Model::default();
    h.turned(
        0.0,
        &[(-2.0, 3.8), (0.8, 4.8), (4.2, 4.8), (6.4, 3.4), (6.8, 2.0)],
        cap,
    );
    if variant == 1 {
        h.turned(-0.25, &[(0.4, 4.85), (3.2, 5.0)], c::WHITE);
    } else {
        h.hull(
            0.0,
            &[(-2.0, 4.2, 2.6, 1.0, 1.2), (-5.0, 3.1, 2.3, 0.9, 1.0)],
            if variant == 2 { c::RED } else { breast },
        );
    }
    h.eyes(v(3.4, 2.9, -3.7), 0.95);
    h.cone(v(0.0, 1.4, -4.4), v(0.0, 1.0, -8.0), 1.2, c::DARK_GREY);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[(-1.0, 1.8, 0.8, 0.0, 0.3), (8.5, 2.3, 0.45, 0.0, 0.2)],
        wing,
    );
    let mid = if variant == 2 { c::GOLD } else { wing };
    bird(Bird {
        body: b,
        head: (v(0.0, 11.0, -4.6), h),
        tail: (v(0.0, 9.2, 7.0), t),
        wing: (v(4.8, 9.6, -2.6), 13.0, 8.0, [coat, mid, wing]),
        leg: (v(2.0, 3.6, 0.5), 0.55, c::DARK_TAN, false),
        size: 0.42,
        top: 8.0,
    })
}

/// Black all over, with a big bill, and blue on its wings. (Modelled as
/// the songbirds are, only sleeker.)
fn crow() -> Shape {
    // (Two blacks, or it's too flat to see its shape by.)
    let (coat, sheen) = (c::BLACK, c::OBSIDIAN);
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-8.0, 3.0, 3.2, 9.8, 1.3),
            (-4.5, 4.7, 4.8, 9.0, 2.0),
            (2.5, 4.7, 4.4, 8.6, 2.0),
            (8.0, 2.9, 2.7, 8.8, 1.2),
            (10.5, 1.9, 1.4, 9.2, 0.6),
        ],
        coat,
    );
    // Shaggy at the throat.
    b.hull(
        0.0,
        &[
            (-8.6, 2.3, 2.6, 9.0, 0.9),
            (-5.0, 3.5, 2.4, 6.4, 0.9),
            (0.0, 3.0, 1.6, 5.2, 0.7),
        ],
        sheen,
    );
    b.studs(&[(-1.5, 13.6)], 0.0, 1.7, sheen);
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (3.0, 2.6, 2.8, 0.4, 1.1),
            (0.5, 3.9, 3.9, 2.0, 1.6),
            (-3.0, 3.9, 3.7, 2.4, 1.6),
            (-5.2, 2.8, 2.7, 2.0, 1.2),
        ],
        coat,
    );
    // Its bill: thick, and bent down at the end.
    h.hull(
        0.0,
        &[
            (-4.6, 1.7, 1.8, 1.7, 0.6),
            (-8.0, 1.25, 1.4, 1.5, 0.5),
            (-10.6, 0.5, 0.6, 0.7, 0.2),
        ],
        c::DARK_GREY,
    );
    // (Black on black: its eyes want a rim.)
    for side in [-1.0, 1.0] {
        h.cube(v(side * 3.45, 3.1, -3.2), v(0.6, 1.15, 1.15), c::LIGHT_GREY);
    }
    h.eyes(v(3.75, 3.1, -3.3), 0.85);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.5, 1.8, 0.8, 0.0, 0.3),
            (5.0, 2.7, 0.55, 0.0, 0.25),
            (9.0, 2.3, 0.4, 0.0, 0.2),
        ],
        sheen,
    );
    bird(Bird {
        body: b,
        head: (v(0.0, 12.4, -7.0), h),
        tail: (v(0.0, 9.4, 9.5), t),
        wing: (v(4.3, 11.2, -4.0), 18.0, 9.5, [coat, c::DARK_BLUE, sheen]),
        leg: (v(1.9, 4.8, 0.0), 0.75, c::DARK_GREY, false),
        size: 0.62,
        top: 12.0,
    })
}

/// White, with long grey wings black at the tips; `variant` 1 a young one,
/// speckled brown all over.
fn gull(variant: u8) -> Shape {
    let young = variant == 1;
    let (coat, back, tip) = if young {
        (c::TAN, c::DARK_TAN, c::BROWN)
    } else {
        (c::WHITE, c::LIGHT_GREY, c::BLACK)
    };
    let mut b = Model::default();
    b.hull(
        0.0,
        &[
            (-9.0, 3.2, 3.2, 10.0, 1.3),
            (-5.0, 4.9, 4.7, 9.2, 2.0),
            (2.0, 4.9, 4.4, 9.0, 2.0),
            (8.0, 3.1, 2.7, 9.8, 1.2),
            (11.0, 1.9, 1.4, 10.4, 0.6),
        ],
        coat,
    );
    // Grey between its wings.
    b.hull(
        0.0,
        &[
            (-4.5, 3.0, 0.9, 13.2, 0.4),
            (2.0, 3.3, 0.9, 12.9, 0.4),
            (7.5, 2.0, 0.8, 12.0, 0.4),
        ],
        back,
    );
    b.studs(&[(-1.0, 13.9)], 0.0, 1.7, back);
    if young {
        for (k, z) in [-7.0f32, -4.0, -1.0, 2.0, 5.0].into_iter().enumerate() {
            for side in [-1.0, 1.0] {
                let y = 7.6 + 1.5 * (k % 2) as f32;
                b.cube(v(side * 4.4, y, z), v(0.8, 0.8, 0.9), c::BROWN);
            }
        }
    }
    let mut h = Model::default();
    h.hull(
        0.0,
        &[
            (3.2, 2.6, 3.0, 0.2, 1.1),
            (0.5, 3.6, 3.9, 2.4, 1.6),
            (-3.0, 3.6, 3.5, 3.2, 1.6),
            (-5.4, 2.4, 2.4, 2.8, 1.1),
        ],
        coat,
    );
    // Its beak, hooked at the end, with a red spot under it.
    let beak = if young { c::DARK_GREY } else { c::YELLOW };
    h.hull(
        0.0,
        &[
            (-4.8, 1.3, 1.3, 2.4, 0.5),
            (-8.6, 1.05, 1.15, 2.2, 0.4),
            (-10.6, 0.5, 0.8, 1.4, 0.2),
        ],
        beak,
    );
    if young {
        for side in [-1.0, 1.0] {
            h.cube(v(side * 3.2, 1.6, -0.5), v(0.6, 0.8, 0.9), c::BROWN);
        }
    } else {
        h.cube(v(0.0, 1.2, -8.8), v(0.95, 0.5, 0.7), c::RED);
    }
    h.eyes(v(3.3, 4.1, -3.4), 0.8);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.5, 1.8, 0.8, 0.0, 0.3),
            (4.0, 2.8, 0.55, 0.0, 0.25),
            (7.0, 2.6, 0.4, 0.0, 0.2),
        ],
        if young { c::BROWN } else { coat },
    );
    let legs = if young { c::DARK_TAN } else { c::YELLOW };
    bird(Bird {
        body: b,
        head: (v(0.0, 13.0, -7.6), h),
        tail: (v(0.0, 10.4, 10.0), t),
        wing: (v(4.5, 12.0, -4.5), 25.0, 9.0, [back, back, tip]),
        leg: (v(2.0, 5.4, 0.0), 0.7, legs, true),
        size: 0.72,
        top: 15.0,
    })
}

/// (Twice as large as life.) Its middle's at y 0.
fn fish(variant: u8) -> Shape {
    let (coat, belly, fin) = match variant {
        1 => (c::BLUE, c::BLUE, c::YELLOW),
        2 => (c::DARK_TAN, c::CREAM, c::ORANGE),
        3 => (c::MEDIUM_BLUE, c::WHITE, c::LIGHT_GREY),
        _ => (c::ORANGE, c::ORANGE, c::ORANGE),
    };
    // Reef fish are tall, the others long.
    let (tall, long) = if variant < 2 { (6.2, 9.0) } else { (4.2, 12.0) };
    let mut b = Model::default();
    let ring = |t: f32, k: f32| (t * long, 2.9 * k, tall * k, 0.0, 1.6 * k);
    b.hull(
        0.0,
        &[
            ring(-1.0, 0.35),
            ring(-0.75, 0.72),
            ring(-0.25, 1.0),
            ring(0.3, 0.86),
            ring(0.75, 0.45),
        ],
        coat,
    );
    match variant {
        0 => {
            // White bands edged with black.
            for (t, k) in [(-0.52f32, 0.92f32), (0.05, 1.0), (0.55, 0.68)] {
                let band = |half: f32, over: f32| {
                    let (w, h) = (2.9 * k + over, tall * k + over);
                    [
                        (t * long - half, w, h, 0.0, 1.6 * k),
                        (t * long + half, w, h, 0.0, 1.6 * k),
                    ]
                };
                b.hull(0.0, &band(1.45, 0.2), c::BLACK);
                b.hull(0.0, &band(0.95, 0.4), c::WHITE);
            }
        }
        1 => {
            let dark = [ring(-0.45, 0.95), ring(0.3, 0.88), ring(0.7, 0.5)];
            let dark = dark.map(|(z, w, h, _, k)| (z, w + 0.2, 0.42 * h, 0.25 * h, 0.6 * k));
            b.hull(0.0, &dark, c::BLACK);
        }
        _ => {
            let under = [
                ring(-0.9, 0.5),
                ring(-0.25, 0.96),
                ring(0.3, 0.82),
                ring(0.7, 0.45),
            ];
            let under = under.map(|(z, w, h, _, k)| (z, w + 0.15, 0.5 * h, -0.55 * h, 0.7 * k));
            b.hull(0.0, &under, belly);
            if variant == 2 {
                for z in [-4.5f32, -1.0, 2.5, 6.0] {
                    for side in [-1.0, 1.0] {
                        b.cube(v(side * 2.3, 1.7, z), v(0.55, 0.6, 0.6), c::RED);
                    }
                }
            }
        }
    }
    // Fins over and under, and at its sides.
    let flat = |z: f32, y: f32, h: f32, w: f32| (z, w, h, y, 0.1);
    b.hull(
        0.0,
        &[
            flat(-0.35 * long, tall * 0.9, 0.8, 0.45),
            flat(0.0, tall * 1.1, 1.8, 0.45),
            flat(0.45 * long, tall * 0.85, 1.4, 0.35),
        ],
        fin,
    );
    b.hull(
        0.0,
        &[
            flat(0.05 * long, -tall * 1.0, 1.4, 0.4),
            flat(0.45 * long, -tall * 0.85, 1.1, 0.35),
        ],
        fin,
    );
    for side in [-1.0, 1.0] {
        b.tube(
            &[
                (v(side * 2.4, -0.8, -0.25 * long), 0.9),
                (v(side * 5.4, -2.0, 0.05 * long), 0.5),
            ],
            fin,
        );
    }
    b.eyes(v(2.1, 0.25 * tall, -0.72 * long), 0.95);
    let mut t = Model::default();
    t.hull(
        0.0,
        &[
            (-1.0, 0.9, 1.7, 0.0, 0.5),
            (1.5, 0.6, 2.0, 0.0, 0.3),
            (5.0, 0.35, 4.8, 0.0, 0.1),
        ],
        fin,
    );
    Shape {
        gait: Gait::Fish,
        parts: vec![
            (Role::Body, DVec3::ZERO, b),
            (Role::Tail, v(0.0, 0.0, 0.75 * long).as_dvec3(), t),
        ],
        size: 0.6,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 6.0,
    }
}

/// (Twice as large as life.)
fn crab(variant: u8) -> Shape {
    let (shell, under) = match variant {
        1 => (c::BLUE, c::MEDIUM_BLUE),
        _ => (c::RED, c::ORANGE),
    };
    let mut b = Model::default();
    b.block(
        0.0,
        &[
            (3.0, 7.0, 5.0, 2.0, 0.0),
            (5.0, 9.5, 6.6, 2.6, 0.0),
            (7.6, 9.0, 6.0, 2.6, 0.0),
            (9.2, 6.4, 4.0, 2.0, -0.2),
        ],
        shell,
    );
    b.block(
        0.0,
        &[(2.2, 6.0, 4.2, 1.6, 0.0), (4.4, 8.6, 6.2, 2.2, 0.3)],
        under,
    );
    b.studs(&[(0.4, 9.4)], 3.2, 1.9, shell);
    for side in [-1.0, 1.0] {
        b.tube(
            &[
                (v(side * 2.6, 7.6, -5.0), 0.7),
                (v(side * 3.0, 10.6, -6.2), 0.7),
            ],
            under,
        );
        b.cube(v(side * 3.0, 11.6, -6.3), v(1.4, 1.5, 1.3), c::WHITE);
        b.cube(v(side * 3.0, 11.7, -7.4), v(0.75, 0.95, 0.4), c::BLACK);
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    // Legs in four lots, so that they go by turns.
    for k in 0..4u8 {
        let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
        let mut m = Model::default();
        let zs: &[f32] = if k < 2 { &[-2.6, 2.4] } else { &[-0.1, 4.8] };
        for &z in zs {
            let out = z * 0.35;
            m.tube(
                &[
                    (v(0.0, 0.0, z), 1.0),
                    (v(side * 4.6, 2.2, z + out), 1.0),
                    (v(side * 7.6, -3.9, z + 1.6 * out), 0.45),
                ],
                shell,
            );
        }
        parts.push((Role::Leg(k), v(side * 7.0, 4.4, 0.0).as_dvec3(), m));
    }
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        m.tube(
            &[
                (v(0.0, 0.0, 0.0), 1.3),
                (v(side * 3.4, 0.8, -2.6), 1.3),
                (v(side * 2.6, 1.0, -5.6), 1.6),
            ],
            shell,
        );
        // Its claw: a big half and a small one, a little open.
        let at = |x: f32, y: f32, z: f32| v(side * x, y, z);
        m.tube(
            &[
                (at(2.6, 1.0, -5.4), 2.3),
                (at(2.4, 1.4, -8.4), 2.8),
                (at(0.8, 2.4, -12.2), 0.7),
            ],
            shell,
        );
        m.tube(
            &[
                (at(3.6, 0.4, -7.6), 1.2),
                (at(4.0, 0.2, -10.4), 1.1),
                (at(2.6, 0.4, -12.4), 0.4),
            ],
            under,
        );
        parts.push((Role::Claw(right), v(side * 6.6, 5.6, -4.6).as_dvec3(), m));
    }
    Shape {
        gait: Gait::Crab,
        parts,
        size: 0.55,
        hips: (0.0, 0.0),
        leg: 4.4,
        top: 8.0,
    }
}

/// (Four times as large as life, and that's larger than it ought to be:
/// else nobody'd see it.) Its middle's at y 0.
fn bee() -> Shape {
    let mut b = Model::default();
    let ring = |z: f32, r: f32| (z, r, r, 0.0, 0.45 * r);
    for (rings, colour) in [
        (
            &[ring(-8.0, 3.0), ring(-6.0, 4.0), ring(-4.0, 4.0)][..],
            c::BLACK,
        ),
        (&[ring(-4.0, 4.4), ring(-1.5, 5.4)], c::YELLOW),
        (&[ring(-1.5, 5.4), ring(1.2, 5.6)], c::BLACK),
        (&[ring(1.2, 5.6), ring(3.8, 5.2)], c::YELLOW),
        (&[ring(3.8, 5.2), ring(6.2, 4.0)], c::BLACK),
        (&[ring(6.2, 4.0), ring(8.0, 2.0)], c::YELLOW),
    ] {
        b.hull(0.0, rings, colour);
    }
    b.cone(v(0.0, 0.0, 7.6), v(0.0, -0.4, 10.6), 0.8, c::BLACK);
    for side in [-1.0, 1.0] {
        b.cube(v(side * 2.3, 0.8, -8.0), v(1.1, 1.5, 0.8), c::WHITE);
        b.cube(v(side * 2.3, 0.8, -8.8), v(0.55, 0.8, 0.3), c::BLACK);
        b.cone(
            v(side * 1.2, 3.2, -7.0),
            v(side * 2.4, 6.4, -9.4),
            0.5,
            c::BLACK,
        );
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        plate(
            &mut m,
            &[
                (0.0, -1.0),
                (6.0, -3.4),
                (10.5, -1.6),
                (10.0, 2.6),
                (4.5, 3.4),
                (0.0, 1.2),
            ],
            side,
            0.3,
            0.0,
            c::WHITE,
        );
        let joint = v(side * 1.8, 5.0, -1.0);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Bug,
        parts,
        size: 0.26,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 3.0,
    }
}

/// A flat piece with corners at (x out, z), `t` thick either way.
fn plate(m: &mut Model, at: &[(f32, f32)], side: f32, t: f32, y: f32, colour: Colour) {
    let ring = |y: f32| {
        at.iter()
            .map(|&(x, z)| v(side * x, y, z))
            .collect::<Vec<_>>()
    };
    m.loft(&[ring(y - t), ring(y + t)], colour);
}

/// (Three times as large as life.) Its middle's at y 0.
fn butterfly(variant: u8) -> Shape {
    let (wing, spot) = match variant {
        1 => (c::MEDIUM_BLUE, c::WHITE),
        2 => (c::WHITE, c::YELLOW),
        _ => (c::ORANGE, c::YELLOW),
    };
    let edge = if variant == 2 {
        c::LIGHT_GREY
    } else {
        c::BLACK
    };
    let mut b = Model::default();
    b.tube(
        &[
            (v(0.0, 0.0, -5.5), 0.9),
            (v(0.0, 0.0, -3.5), 1.4),
            (v(0.0, 0.0, 0.0), 1.2),
            (v(0.0, 0.0, 5.5), 0.6),
        ],
        c::BLACK,
    );
    for side in [-1.0, 1.0] {
        b.cone(
            v(side * 0.5, 0.6, -5.0),
            v(side * 2.8, 3.4, -9.0),
            0.35,
            c::BLACK,
        );
    }
    let mut parts = vec![(Role::Body, DVec3::ZERO, b)];
    for right in [true, false] {
        let side = if right { 1.0 } else { -1.0 };
        let mut m = Model::default();
        // Front and back wing: the dark rim, the colour on it, and a spot.
        let front = [
            (0.0, -1.5),
            (5.0, -8.5),
            (12.5, -9.5),
            (13.0, -4.0),
            (7.0, 0.5),
            (0.0, 0.5),
        ];
        let back = [
            (0.0, -0.5),
            (7.0, 0.5),
            (10.0, 4.5),
            (7.5, 9.5),
            (3.5, 8.0),
            (0.0, 3.0),
        ];
        for outline in [front, back] {
            let mid = outline
                .iter()
                .fold((0.0, 0.0), |s, p| (s.0 + p.0 / 6.0, s.1 + p.1 / 6.0));
            let within =
                |k: f32| outline.map(|(x, z)| (mid.0 + (x - mid.0) * k, mid.1 + (z - mid.1) * k));
            plate(&mut m, &outline, side, 0.2, 0.0, edge);
            plate(&mut m, &within(0.78), side, 0.36, 0.0, wing);
            plate(&mut m, &within(0.24), side, 0.5, 0.0, spot);
        }
        let joint = v(side * 0.8, 0.6, -0.5);
        parts.push((Role::Wing(right), joint.as_dvec3(), m));
    }
    Shape {
        gait: Gait::Bug,
        parts,
        size: 0.36,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 5.0,
    }
}

/// It hangs from y 8, its doorway to the front.
fn hive() -> Shape {
    let mut b = Model::default();
    let mut y = -9.0;
    for (r, colour) in [
        (3.6, c::GOLD),
        (5.4, c::TAN),
        (6.4, c::GOLD),
        (6.4, c::TAN),
        (5.4, c::GOLD),
        (3.6, c::TAN),
    ] {
        b.turned(
            0.0,
            &[(y, r - 0.6), (y + 0.5, r), (y + 2.3, r), (y + 2.8, r - 0.6)],
            colour,
        );
        y += 2.8;
    }
    b.turned(0.0, &[(y - 0.4, 1.6), (y + 2.6, 1.6)], c::BROWN);
    b.cube(v(0.0, -2.2, -6.2), v(1.9, 1.9, 0.6), c::BLACK);
    b.cube(v(0.0, -4.7, -7.0), v(2.8, 0.5, 1.4), c::BROWN);
    Shape {
        gait: Gait::Still,
        parts: vec![(Role::Body, DVec3::ZERO, b)],
        size: 1.0,
        hips: (0.0, 0.0),
        leg: 0.0,
        top: 14.0,
    }
}

/// How high (units) `part` reaches, over its joint.
pub fn height(part: &Model) -> f64 {
    let corners = part.0.free.iter().flat_map(|q| q.corners);
    let top = corners.map(|c| c >> 10 & 1023).max().unwrap_or(0);
    top as f64 * crate::avatar::SCALE as f64 - crate::avatar::MIDDLE_AT
}

/// Whether `species` has young that look like something else altogether.
fn own_young(species: Species) -> bool {
    matches!(species, Species::Duck | Species::Gull)
}

/// How many looks `species` has.
pub fn looks(species: Species) -> usize {
    species.variants().len() + own_young(species) as usize
}

/// Which of them one has.
pub fn look(species: Species, variant: u8, young: bool) -> usize {
    if young && own_young(species) {
        return species.variants().len();
    }
    // (Cubs have no manes.)
    if young && species == Species::Lion {
        return 1;
    }
    (variant as usize).min(species.variants().len() - 1)
}

pub fn shape(species: Species, look: u8) -> Shape {
    match species {
        Species::Bear => bear(look),
        Species::Wolf => wolf(look),
        Species::Coyote => coyote(look),
        Species::Fox => fox(look),
        Species::Raccoon => raccoon(),
        Species::Cat => cat(look),
        Species::Cougar => big_cat(&COUGAR),
        Species::SnowLeopard => big_cat(&SNOW_LEOPARD),
        Species::Cheetah => big_cat(&CHEETAH),
        Species::Lion => big_cat(&[LION, LIONESS][look as usize]),
        Species::Tiger => big_cat(&TIGER),
        Species::Panther => big_cat(&[PANTHER, LEOPARD, JAGUAR][look as usize]),
        Species::Squirrel => squirrel(look),
        Species::Rabbit => rabbit(look),
        Species::Hedgehog => hedgehog(),
        Species::Skunk => skunk(),
        Species::Deer => deer(look),
        Species::Duck => duck(look),
        Species::Fish => fish(look),
        Species::Crab => crab(look),
        Species::Parrot => parrot(look),
        Species::Songbird => songbird(look),
        Species::Crow => crow(),
        Species::Gull => gull(look),
        Species::Bee => bee(),
        Species::Hive => hive(),
        Species::Butterfly => butterfly(look),
    }
}
