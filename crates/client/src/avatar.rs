//! How players look: a small jointed figure, brick-built in spirit but
//! modelled finer than bricks are, and moved here, from nothing but where
//! its player is and looks: it strides as far as it goes, swings its arms,
//! turns its head before its body, leans into flight and sits in seats.
//!
//! Its parts are meshed once for each look (`parts`), at eight times their
//! size (as meshes hold whole units), and placed each frame ([`Figure`]).

use std::f64::consts::{PI, TAU};

use glam::{DQuat, DVec3, Vec3};
use superbrick_common::colour as c;
use superbrick_common::protocol::{Holding, Posture};
use superbrick_common::shape::Colour;

use crate::mesh::{FreeQuad, SectionMesh};

/// How big parts are drawn, of the size they're meshed.
pub const SCALE: f32 = 1.0 / FINE;
const FINE: f32 = 8.0;
/// Where a part's joint is in its mesh, in its units (all three axes).
const MIDDLE: f32 = 512.0;
/// The same in world units, for a part drawn at its own size.
pub const MIDDLE_AT: f64 = (MIDDLE / FINE) as f64;

/// The parts of a figure, each turning about its joint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Head,
    Torso,
    Hips,
    Arm,
    Leg,
}

/// Where each part is jointed, standing at rest: from between its feet, it
/// facing -Z. Arms and legs come right (+X) then left.
const JOINTS: [(Part, f32, DVec3); 7] = [
    (Part::Head, 1.0, DVec3::new(0.0, 41.0, 0.0)),
    (Part::Torso, 1.0, DVec3::new(0.0, 22.0, 0.0)),
    (Part::Hips, 1.0, DVec3::new(0.0, 19.5, 0.0)),
    (Part::Arm, 1.0, DVec3::new(8.2, 37.0, 0.0)),
    (Part::Arm, -1.0, DVec3::new(-8.2, 37.0, 0.0)),
    (Part::Leg, 1.0, DVec3::new(4.1, 19.5, 0.0)),
    (Part::Leg, -1.0, DVec3::new(-4.1, 19.5, 0.0)),
];

/// Its arms among them, right then left, and where the right one's palm is
/// from its joint.
pub const ARMS: [usize; 2] = [3, 4];
pub const PALM: DVec3 = DVec3::new(2.3, -15.3, -4.3);

/// What one wears.
struct Look {
    skin: Colour,
    shirt: Colour,
    /// Its collar, its zip and the straps of its pack.
    trim: Colour,
    trousers: Colour,
    shoes: Colour,
    pack: Colour,
    hair: Colour,
    hat: Hat,
}

enum Hat {
    /// Hair, cut short.
    Short,
    /// Down to its shoulders.
    Long,
    /// A cap, of this colour, over its hair.
    Cap(Colour),
    /// A builder's helmet.
    Helmet(Colour),
}

const LOOKS: [Look; 8] = [
    Look {
        skin: c::YELLOW,
        shirt: c::RED,
        trim: c::WHITE,
        trousers: c::BLUE,
        shoes: c::BLACK,
        pack: c::DARK_TAN,
        hair: c::REDDISH_BROWN,
        hat: Hat::Short,
    },
    Look {
        skin: c::TAN,
        shirt: c::TEAL,
        trim: c::YELLOW,
        trousers: c::DARK_GREY,
        shoes: c::REDDISH_BROWN,
        pack: c::ORANGE,
        hair: c::BLACK,
        hat: Hat::Long,
    },
    Look {
        skin: c::BROWN,
        shirt: c::ORANGE,
        trim: c::DARK_BLUE,
        trousers: c::DARK_BLUE,
        shoes: c::WHITE,
        pack: c::BLUE,
        hair: c::BLACK,
        hat: Hat::Cap(c::DARK_BLUE),
    },
    Look {
        skin: c::YELLOW,
        shirt: c::GREEN,
        trim: c::CREAM,
        trousers: c::TAN,
        shoes: c::BROWN,
        pack: c::RED,
        hair: c::ORANGE,
        hat: Hat::Long,
    },
    Look {
        skin: c::REDDISH_BROWN,
        shirt: c::YELLOW,
        trim: c::BLACK,
        trousers: c::DARK_GREEN,
        shoes: c::BLACK,
        pack: c::DARK_GREY,
        hair: c::BLACK,
        hat: Hat::Short,
    },
    Look {
        skin: c::TAN,
        shirt: c::PURPLE,
        trim: c::PINK,
        trousers: c::BLACK,
        shoes: c::MAGENTA,
        pack: c::TEAL,
        hair: c::YELLOW,
        hat: Hat::Cap(c::PINK),
    },
    Look {
        skin: c::YELLOW,
        shirt: c::MEDIUM_BLUE,
        trim: c::ORANGE,
        trousers: c::REDDISH_BROWN,
        shoes: c::DARK_GREY,
        pack: c::YELLOW,
        hair: c::BROWN,
        hat: Hat::Helmet(c::YELLOW),
    },
    Look {
        skin: c::BROWN,
        shirt: c::WHITE,
        trim: c::RED,
        trousers: c::RED,
        shoes: c::WHITE,
        pack: c::DARK_GREEN,
        hair: c::LIGHT_GREY,
        hat: Hat::Short,
    },
];

/// A part being modelled, about its joint, in world units.
#[derive(Default)]
pub(crate) struct Model(pub(crate) SectionMesh);

impl Model {
    /// One face, its corners counter-clockwise from outside.
    pub(crate) fn quad(&mut self, at: [Vec3; 4], colour: Colour) {
        let corners = at.map(|p| {
            let p = (p * FINE + MIDDLE).round().as_ivec3();
            debug_assert!(p.min_element() >= 0 && p.max_element() < 1024, "{p}");
            (p.x | p.y << 10 | p.z << 20) as u32
        });
        // The first three have to be apart (the shader takes the way it
        // faces from them).
        let [a, b, d, e] = corners;
        let corners = match () {
            _ if a == b => [b, d, e, e],
            _ if b == d => [a, b, e, e],
            _ if a == e => [a, b, d, d],
            _ => corners,
        };
        if corners[0] != corners[1] && corners[1] != corners[2] && corners[0] != corners[2] {
            self.0.free.push(FreeQuad {
                corners,
                colour_edges: colour.0 as u32,
            });
        }
    }

    /// A solid through `rings` (outlines with as many points each, all
    /// going round the same way, from one end to the other), closed at both
    /// ends.
    pub(crate) fn loft(&mut self, rings: &[Vec<Vec3>], colour: Colour) {
        let middle = |r: &[Vec3]| r.iter().sum::<Vec3>() / r.len() as f32;
        let axis = middle(&rings[rings.len() - 1]) - middle(&rings[0]);
        // Whether the outlines go round so the sides face out as they are.
        let r = &rings[rings.len() / 2];
        let m = middle(r);
        let round: Vec3 = (0..r.len())
            .map(|k| (r[k] - m).cross(r[(k + 1) % r.len()] - m))
            .sum();
        let out = round.dot(axis) > 0.0;
        let mut face = |mut q: [Vec3; 4]| {
            if !out {
                q.reverse();
            }
            self.quad(q, colour);
        };
        for pair in rings.windows(2) {
            let n = pair[0].len();
            for k in 0..n {
                let l = (k + 1) % n;
                face([pair[0][k], pair[0][l], pair[1][l], pair[1][k]]);
            }
        }
        for (r, top) in [(&rings[0], false), (&rings[rings.len() - 1], true)] {
            for k in (1..r.len() - 1).step_by(2) {
                let last = r[(k + 2).min(r.len() - 1)];
                let mut q = [r[0], r[k], r[k + 1], last];
                if !top {
                    q.reverse();
                }
                face(q);
            }
        }
    }

    /// A box with its corners cut, through levels of (y, half width, half
    /// depth, corner, how far forward its middle is).
    pub(crate) fn block(&mut self, x: f32, levels: &[(f32, f32, f32, f32, f32)], colour: Colour) {
        let rings: Vec<_> = levels
            .iter()
            .map(|&(y, w, d, k, fore)| {
                [
                    (w, d - k),
                    (w - k, d),
                    (k - w, d),
                    (-w, d - k),
                    (-w, k - d),
                    (k - w, -d),
                    (w - k, -d),
                    (w, k - d),
                ]
                .map(|(px, pz)| Vec3::new(x + px, y, pz - fore))
                .to_vec()
            })
            .collect();
        self.loft(&rings, colour);
    }

    /// A tube along `path`, `r` round at each point of it.
    pub(crate) fn tube(&mut self, path: &[(Vec3, f32)], colour: Colour) {
        let rings: Vec<_> = (0..path.len())
            .map(|i| {
                let (a, b) = (
                    path[i.saturating_sub(1)].0,
                    path[(i + 1).min(path.len() - 1)].0,
                );
                let along = (b - a).normalize();
                let u = along.cross(Vec3::X).normalize_or(Vec3::Z);
                let u = u.cross(along).normalize();
                let v = along.cross(u);
                (0..8)
                    .map(|k| {
                        let (s, c) = ((k as f32 + 0.5) / 8.0 * TAU as f32).sin_cos();
                        path[i].0 + (u * c + v * s) * path[i].1
                    })
                    .collect()
            })
            .collect();
        self.loft(&rings, colour);
    }

    /// Something round about the upright through (0, z), through levels of
    /// (y, radius).
    pub(crate) fn turned(&mut self, z: f32, levels: &[(f32, f32)], colour: Colour) {
        let rings: Vec<_> = levels
            .iter()
            .map(|&(y, r)| {
                (0..16)
                    .map(|k| {
                        let (s, c) = ((k as f32 + 0.5) / 16.0 * TAU as f32).sin_cos();
                        Vec3::new(r * c, y, z - r * s)
                    })
                    .collect()
            })
            .collect();
        self.loft(&rings, colour);
    }
}

/// The head's radius.
const HEAD: f32 = 5.6;

/// A spot on the face, `turn` round from straight ahead (radians, to its
/// left) and `y` up, `lift` off its skin.
fn on_face(turn: f32, y: f32, lift: f32) -> Vec3 {
    let (s, c) = turn.sin_cos();
    // (Its flats lie a little inside its corners.)
    Vec3::new(s, 0.0, -c) * (HEAD + lift) + Vec3::Y * y
}

fn head(look: &Look) -> Model {
    let mut m = Model::default();
    m.turned(
        0.0,
        &[
            (0.0, 3.2),
            (1.2, 3.2),
            (1.4, 4.6),
            (2.6, HEAD),
            (10.2, HEAD),
            (11.6, 4.7),
            (12.2, 3.4),
        ],
        look.skin,
    );
    // Eyes, with a glint in each, brows and a smile.
    for side in [-1.0f32, 1.0] {
        let spot = |turn: f32, y: f32, w: f32, h: f32, lift: f32| {
            let at = |dx: f32, dy: f32| on_face(turn + dx, y + dy, lift);
            [
                [at(w * 0.5, -h), at(-w * 0.5, -h), at(-w, 0.0), at(w, 0.0)],
                [at(w, 0.0), at(-w, 0.0), at(-w * 0.5, h), at(w * 0.5, h)],
            ]
        };
        let turn = side * 0.4;
        for q in spot(turn, 7.4, 0.16, 1.15, 0.12) {
            m.quad(q, c::BLACK);
        }
        for q in spot(turn - 0.05, 7.9, 0.05, 0.35, 0.25) {
            m.quad(q, c::WHITE);
        }
        let brow = |t: f32, y: f32| on_face(side * t, y, 0.14);
        let mut q = [
            brow(0.22, 9.3),
            brow(0.6, 9.3),
            brow(0.58, 9.8),
            brow(0.24, 9.9),
        ];
        if side > 0.0 {
            q.reverse();
        }
        m.quad(q, look.hair);
    }
    let lip = |k: i32, low: f32| {
        let t = k as f32 / 3.0;
        on_face(-t * 0.42, 4.1 + 1.0 * t * t - low * (1.0 - t * t), 0.12)
    };
    for k in -3..3 {
        m.quad(
            [lip(k, 0.75), lip(k + 1, 0.75), lip(k + 1, 0.0), lip(k, 0.0)],
            c::BLACK,
        );
    }
    // Hair, set back so the face shows.
    let hair = |m: &mut Model, down: f32, top: f32| {
        // Round the back and sides, from beside one eye to the other.
        let around: Vec<Vec3> = (0..=12)
            .map(|k| {
                let a = 1.0 + (TAU as f32 - 2.0) * k as f32 / 12.0;
                Vec3::new(a.sin(), 0.0, -a.cos())
            })
            .collect();
        let shell = |r: f32, y: f32| {
            around
                .iter()
                .map(|&d| d * r + Vec3::Y * y)
                .collect::<Vec<_>>()
        };
        let levels = [
            (down, HEAD + 0.7),
            (down + 1.5, HEAD + 1.1),
            (top, HEAD + 0.9),
        ];
        let outer: Vec<_> = levels.iter().map(|&(y, r)| shell(r, y)).collect();
        for pair in outer.windows(2) {
            for k in 0..12 {
                m.quad(
                    [pair[0][k + 1], pair[0][k], pair[1][k], pair[1][k + 1]],
                    look.hair,
                );
            }
        }
        // Its edges: under it, and in front of the ears.
        let inner = [shell(HEAD - 0.3, down), shell(HEAD - 0.3, top)];
        for k in 0..12 {
            m.quad(
                [inner[0][k + 1], inner[0][k], outer[0][k], outer[0][k + 1]],
                look.hair,
            );
        }
        for (k, flip) in [(0, false), (12, true)] {
            for i in 0..2 {
                let y = |v: Vec3| inner[0][k].with_y(v.y);
                let (a, b) = (outer[i][k], outer[i + 1][k]);
                let mut q = [y(a), a, b, y(b)];
                if flip {
                    q.reverse();
                }
                m.quad(q, look.hair);
            }
        }
    };
    let stud = |m: &mut Model, y: f32, colour| {
        m.turned(
            0.0,
            &[(y - 0.5, 3.0), (y + 1.7, 3.0), (y + 2.0, 2.7)],
            colour,
        );
    };
    let mop = |m: &mut Model| {
        m.turned(
            0.25,
            &[
                (9.9, HEAD + 0.55),
                (10.6, HEAD + 1.0),
                (12.4, HEAD + 0.3),
                (13.6, 3.9),
            ],
            look.hair,
        );
        // A fringe swept to one side.
        m.tube(
            &[
                (Vec3::new(4.6, 9.7, -3.6), 0.9),
                (Vec3::new(1.5, 10.5, -5.3), 1.5),
                (Vec3::new(-3.2, 10.9, -4.6), 1.3),
            ],
            look.hair,
        );
    };
    match look.hat {
        Hat::Short => {
            hair(&mut m, 5.5, 10.6);
            mop(&mut m);
            stud(&mut m, 13.6, look.hair);
        }
        Hat::Long => {
            hair(&mut m, 0.4, 10.6);
            mop(&mut m);
            stud(&mut m, 13.6, look.hair);
        }
        Hat::Cap(colour) => {
            hair(&mut m, 6.0, 9.8);
            m.turned(
                0.0,
                &[(9.6, HEAD + 1.2), (11.6, HEAD + 1.0), (13.4, 4.0)],
                colour,
            );
            // Its peak.
            m.block(
                0.0,
                &[(9.6, 4.4, 2.6, 1.8, 7.4), (10.4, 4.6, 2.8, 1.8, 7.2)],
                colour,
            );
            stud(&mut m, 13.4, colour);
        }
        Hat::Helmet(colour) => {
            hair(&mut m, 6.0, 9.8);
            m.turned(
                0.0,
                &[
                    (9.4, HEAD + 2.0),
                    (10.1, HEAD + 2.0),
                    (10.3, HEAD + 1.0),
                    (12.4, HEAD + 0.3),
                    (14.0, 3.6),
                ],
                colour,
            );
            // The ridge along it.
            m.tube(
                &[
                    (Vec3::new(0.0, 10.6, -6.2), 0.8),
                    (Vec3::new(0.0, 13.4, -3.4), 1.0),
                    (Vec3::new(0.0, 14.2, 0.0), 1.0),
                    (Vec3::new(0.0, 13.4, 3.4), 1.0),
                    (Vec3::new(0.0, 10.6, 6.2), 0.8),
                ],
                colour,
            );
        }
    }
    m
}

fn torso(look: &Look) -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[
            (0.0, 7.6, 4.0, 1.4, 0.0),
            (1.0, 8.0, 4.3, 1.4, 0.0),
            (12.0, 7.4, 4.4, 1.4, 0.0),
            (16.6, 6.6, 3.9, 1.4, 0.0),
            (18.0, 4.4, 2.9, 1.2, 0.0),
        ],
        look.shirt,
    );
    // Its collar, zip and pocket.
    m.turned(0.0, &[(17.2, 4.2), (18.6, 4.0), (19.2, 3.7)], look.trim);
    m.block(
        0.0,
        &[(1.0, 0.45, 0.5, 0.1, 4.2), (16.0, 0.45, 0.5, 0.1, 3.9)],
        look.trim,
    );
    m.block(
        3.9,
        &[(9.6, 1.7, 0.4, 0.2, 4.4), (12.2, 1.7, 0.4, 0.2, 4.35)],
        look.trim,
    );
    // A pack on its back, a roll of bedding under its flap, and its straps.
    m.block(
        0.0,
        &[
            (2.0, 4.8, 2.0, 0.9, -5.8),
            (3.0, 5.3, 2.5, 0.9, -6.2),
            (12.0, 5.3, 2.5, 0.9, -6.2),
            (14.6, 4.6, 1.8, 0.9, -5.6),
        ],
        look.pack,
    );
    m.block(
        0.0,
        &[(4.0, 3.6, 0.9, 0.5, -8.8), (8.6, 3.6, 0.9, 0.5, -8.8)],
        look.pack,
    );
    m.tube(
        &[
            (Vec3::new(-5.6, 15.6, 6.0), 1.7),
            (Vec3::new(5.6, 15.6, 6.0), 1.7),
        ],
        look.trim,
    );
    for side in [-1.0, 1.0] {
        m.tube(
            &[
                (Vec3::new(side * 4.9, 5.0, -3.9), 0.75),
                (Vec3::new(side * 4.7, 12.0, -4.25), 0.8),
                (Vec3::new(side * 4.4, 16.9, -2.6), 0.8),
                (Vec3::new(side * 4.3, 17.2, 1.5), 0.8),
                (Vec3::new(side * 4.3, 14.6, 4.6), 0.75),
            ],
            look.pack,
        );
    }
    m
}

fn hips(look: &Look) -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[
            (-3.0, 3.0, 3.4, 0.8, 0.0),
            (-0.5, 7.4, 3.8, 1.2, 0.0),
            (1.2, 7.6, 3.9, 1.2, 0.0),
        ],
        look.trousers,
    );
    // Its belt and buckle.
    m.block(
        0.0,
        &[(1.2, 7.8, 4.2, 1.3, 0.0), (2.7, 7.8, 4.2, 1.3, 0.0)],
        c::BLACK,
    );
    m.block(
        0.0,
        &[(1.0, 1.4, 0.4, 0.2, 4.4), (2.9, 1.4, 0.4, 0.2, 4.4)],
        c::GOLD,
    );
    m
}

/// Its right arm (`side` 1) or left (-1), hanging a little bent.
fn arm(look: &Look, side: f32) -> Model {
    let mut m = Model::default();
    let x = |v: f32| v * side;
    m.tube(
        &[
            (Vec3::new(x(-1.2), 1.2, 0.0), 1.9),
            (Vec3::new(x(0.6), 0.4, 0.0), 2.9),
            (Vec3::new(x(1.6), -3.0, 0.0), 2.8),
            (Vec3::new(x(2.2), -7.4, -0.5), 2.5),
            (Vec3::new(x(2.3), -11.4, -2.4), 2.3),
        ],
        look.shirt,
    );
    // A cuff, then its hand: a grip open to the front, as made for holding
    // bars.
    let (wrist, down) = (
        Vec3::new(x(2.3), -11.3, -2.4),
        Vec3::new(0.0, -0.9, -0.43).normalize(),
    );
    m.tube(&[(wrist, 2.6), (wrist + down * 1.1, 2.6)], look.trim);
    m.tube(&[(wrist + down, 1.4), (wrist + down * 2.8, 1.4)], look.skin);
    let palm = wrist + down * 4.4;
    let ahead = Vec3::X.cross(down).normalize();
    let ahead = if ahead.z < 0.0 { ahead } else { -ahead };
    let ring: Vec<_> = (0..=8)
        .map(|k| {
            // Open towards the front and down.
            let a = 0.9 + (TAU as f32 - 1.8) * k as f32 / 8.0;
            let open = (down * 0.8 + ahead * 0.6).normalize();
            let across = Vec3::X.cross(open);
            (palm + (open * a.cos() + across * a.sin()) * 1.7, 0.95)
        })
        .collect();
    m.tube(&ring, look.skin);
    m
}

fn leg(look: &Look, side: f32) -> Model {
    let mut m = Model::default();
    m.block(
        0.0,
        &[
            (-16.6, 3.3, 3.2, 0.9, 0.0),
            (-9.0, 3.5, 3.5, 0.9, 0.1),
            (-1.0, 3.8, 3.8, 1.0, 0.0),
            (1.4, 3.6, 2.8, 1.0, 0.0),
        ],
        look.trousers,
    );
    // A pocket on the outside, a turned-up hem, and a shoe on its sole.
    m.block(
        side * 3.4,
        &[(-8.6, 0.5, 1.9, 0.2, 0.0), (-4.8, 0.6, 1.9, 0.2, 0.0)],
        look.trousers,
    );
    m.block(
        0.0,
        &[(-16.8, 3.6, 3.5, 0.9, 0.0), (-15.4, 3.6, 3.5, 0.9, 0.0)],
        look.trim,
    );
    m.block(
        0.0,
        &[(-19.5, 3.8, 5.1, 1.5, 1.2), (-18.6, 3.8, 5.1, 1.5, 1.2)],
        if look.shoes == c::WHITE {
            c::LIGHT_GREY
        } else {
            c::WHITE
        },
    );
    m.block(
        0.0,
        &[
            (-18.6, 3.6, 4.9, 1.4, 1.2),
            (-17.4, 3.5, 4.5, 1.4, 0.9),
            (-16.0, 3.2, 3.2, 1.0, 0.0),
        ],
        look.shoes,
    );
    m
}

/// Every look's parts, each look's in the order of `JOINTS`.
pub fn parts() -> Vec<SectionMesh> {
    LOOKS
        .iter()
        .flat_map(|look| {
            JOINTS.map(|(part, side, _)| {
                match part {
                    Part::Head => head(look),
                    Part::Torso => torso(look),
                    Part::Hips => hips(look),
                    Part::Arm => arm(look, side),
                    Part::Leg => leg(look, side),
                }
                .0
            })
        })
        .collect()
}

/// Where a player is, and how it holds itself.
#[derive(Clone, Copy, Debug)]
pub struct Stance {
    /// Its eye.
    pub eye: DVec3,
    /// Where it looks: about +Y, 0 along -Z, and up.
    pub yaw: f64,
    pub pitch: f64,
    /// Driving from a seat.
    pub seated: bool,
    /// The tool in its hand.
    pub holding: Holding,
    pub posture: Posture,
}

/// How far (units) it goes in two steps.
const STRIDE: f64 = 62.0;
/// Its usual walking pace (units a second).
const PACE: f64 = 140.0;
/// Going faster than this it isn't on its feet.
const FLYING: f64 = 260.0;
/// How far its head turns before its body does (radians).
const NECK: f64 = 0.75;

/// One player's figure, as it moves.
#[derive(Clone, Debug)]
pub struct Figure {
    at: Stance,
    /// Its velocity, smoothed.
    velocity: DVec3,
    /// Which way its body faces.
    body: f64,
    /// How far through its stride it is, in turns, and how wide that is.
    phase: f64,
    stride: f64,
    /// How far it's into flight, off its feet, and sat down, 0 to 1.
    swoop: f64,
    airborne: f64,
    sat: f64,
    /// How far it's on a wall by its picks, and hanging from a glider.
    climbing: f64,
    gliding: f64,
    /// How far it's tipped over to the left there, turning.
    bank: f64,
    /// How far it's crouched, and lying down, and its eye over its feet.
    crouched: f64,
    prone: f64,
    over: f64,
    /// How far its chest is turned from a wall it hangs on, that arm out:
    /// to the left, or less than nothing to the right.
    aside: f64,
    /// Seconds, for breathing.
    time: f64,
    /// Where it was a moment ago, for the grass behind it.
    wake: DVec3,
}

/// `a` as an angle from -π to π.
fn wrapped(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

impl Figure {
    pub fn new(at: Stance) -> Self {
        Self {
            at,
            velocity: DVec3::ZERO,
            body: at.yaw,
            phase: 0.0,
            stride: 0.0,
            swoop: 0.0,
            airborne: 0.0,
            sat: at.seated as u8 as f64,
            climbing: 0.0,
            gliding: 0.0,
            bank: 0.0,
            crouched: (at.posture == Posture::Crouched) as u8 as f64,
            prone: (at.posture == Posture::Prone) as u8 as f64,
            over: at.posture.eye(),
            aside: 0.0,
            time: 0.0,
            wake: at.eye,
        }
    }

    /// It's now `at`, `dt` seconds on.
    pub fn step(&mut self, at: Stance, dt: f64) {
        let moved = at.eye - self.at.eye;
        let turned = wrapped(at.yaw - self.at.yaw);
        self.at = at;
        self.time = (self.time + dt) % 1000.0;
        if dt <= 0.0 {
            return;
        }
        // (Not when put somewhere else altogether.)
        if moved.length() > 400.0 {
            (self.velocity, self.wake) = (DVec3::ZERO, at.eye);
        } else {
            let ease = 1.0 - (-dt * 12.0).exp();
            self.velocity += (moved / dt - self.velocity) * ease;
        }
        let wall = match at.holding {
            _ if at.seated => None,
            holding => holding.climbs().map(|p| (p - at.eye).with_y(0.0)),
        };
        let v = if at.seated || wall.is_some() {
            DVec3::ZERO
        } else {
            self.velocity
        };
        let towards =
            |x: &mut f64, to: f64, rate: f64| *x += (to - *x) * (1.0 - (-dt * rate).exp());
        let pace = v.with_y(0.0).length();
        let is = |p: Posture| (at.posture == p && !at.seated) as u8 as f64;
        towards(
            &mut self.crouched,
            is(Posture::Crouched),
            crate::camera::BEND,
        );
        towards(&mut self.prone, is(Posture::Prone), crate::camera::BEND);
        towards(&mut self.over, at.posture.eye(), crate::camera::BEND);
        towards(
            &mut self.swoop,
            ((v.length() - FLYING) / 500.0).clamp(0.0, 1.0),
            6.0,
        );
        towards(
            &mut self.airborne,
            ((v.y.abs() - 45.0) / 60.0).clamp(0.0, 1.0),
            10.0,
        );
        towards(&mut self.sat, at.seated as u8 as f64, 12.0);
        towards(&mut self.climbing, wall.is_some() as u8 as f64, 12.0);
        let gliding = at.holding == Holding::Glider(true) && !at.seated;
        towards(&mut self.gliding, gliding as u8 as f64, 8.0);
        let bank = (turned / dt * 0.6).clamp(-0.8, 0.8) * self.gliding;
        towards(&mut self.bank, bank, 3.0);
        let aside = if wall.is_some() && self.velocity.length() < 15.0 {
            crate::tools::turned_aside(wrapped(at.yaw - self.body), self.aside)
        } else {
            0.0
        };
        towards(&mut self.aside, aside, 7.0);
        if let Some(wall) = wall {
            // To the wall, wherever it looks, and hand over hand as far as
            // it goes.
            let to = (-wall.x).atan2(-wall.z);
            self.body += wrapped(to - self.body) * (1.0 - (-dt * 10.0).exp());
            self.phase = (self.phase + self.velocity.length() * dt / STRIDE).fract();
            self.wake = at.eye;
            return;
        }

        // Forwards, or back.
        let ahead = DVec3::new(-at.yaw.sin(), 0.0, -at.yaw.cos());
        let right = DVec3::new(at.yaw.cos(), 0.0, -at.yaw.sin());
        let (fore, side) = (v.dot(ahead), v.dot(right));
        let back = fore < -0.35 * pace;
        self.phase = (self.phase + if back { -1.0 } else { 1.0 } * pace * dt / STRIDE).fract();
        let afoot = (1.0 - self.swoop) * (1.0 - 0.8 * self.airborne);
        towards(&mut self.stride, (pace / PACE).min(1.25) * afoot, 10.0);

        // Its body turns the way it goes, partly; standing, only when its
        // head has turned too far for its neck.
        if at.seated {
            self.body = at.yaw;
        } else if pace > 15.0 {
            let along = if back { -fore } else { fore };
            let turn = (if back { side } else { -side }).atan2(along.max(1.0));
            let to = at.yaw + turn.clamp(-0.8, 0.8);
            self.body += wrapped(to - self.body) * (1.0 - (-dt * 10.0).exp());
        }
        let twist = wrapped(at.yaw - self.body);
        self.body = at.yaw - twist.clamp(-NECK, NECK);
        let ease = 1.0 - (-dt * 3.5).exp();
        self.wake += (at.eye - self.wake) * ease;
    }

    /// Its parts (`parts`' numbers, for a player numbered `look`): where
    /// to draw each, and turned how.
    pub fn pose(&self, look: u32) -> [crate::renderer::Placed; 7] {
        let first = (look as usize % LOOKS.len()) * JOINTS.len();
        let (s, stand) = (self.sat, 1.0 - self.sat);
        let swing = (self.phase * TAU).sin() * self.stride * stand;
        let breath = (self.time * 1.7).sin();
        let (fly, air) = (self.swoop * stand, self.airborne * stand);

        // All of it about its eye, which stays where it is; up a little on
        // each step, and sat on a seat rather than in it.
        let rise = 3.0 * s + (self.phase * 2.0 * TAU).cos() * 0.7 * self.stride * stand;
        let sprint = ((self.stride - 1.0) * 0.5).max(0.0);
        let x = DQuat::from_rotation_x;
        let z = DQuat::from_rotation_z;
        let (low, flat) = (self.crouched * stand, self.prone * stand);
        let root = DQuat::from_rotation_y(self.body)
            * z(self.bank * stand)
            * x(-(1.15 * fly + sprint) * stand);
        // Crouched, it's down in a lunge, and bent forward from the hips;
        // lying down, it's bent all the way. Its head stays where it is.
        let lean = 0.85 * low + 1.45 * flat;
        let waist = JOINTS[2].2;
        let hip = DVec3::new(
            0.0,
            waist.y - 8.0 * low - 14.0 * flat,
            (JOINTS[0].2.y - waist.y) * lean.sin(),
        );
        // (Looking to the side from a wall, its chest goes round too.)
        let chest = DQuat::from_rotation_y(0.7 * self.aside * self.climbing * stand);
        let place = |p: DVec3| {
            let p = if p.y > waist.y { chest * p } else { p };
            let bent = if p.y > waist.y {
                hip + x(-lean) * (p - waist)
            } else {
                hip + (p - waist)
            };
            self.at.eye + root * (bent - DVec3::Y * (self.over - rise))
        };
        std::array::from_fn(|i| {
            let (part, side, joint) = JOINTS[i];
            let side = side as f64;
            let mut at = place(joint);
            let turn = match part {
                Part::Head => {
                    // Where it looks, whatever the rest of it does, as far
                    // as its neck goes.
                    let pitch = self.at.pitch.clamp(-1.0, 1.0) * 0.85;
                    at = place(joint + DVec3::Y * 0.12 * breath * stand);
                    // (No further round than that from a wall.)
                    let off = wrapped(self.at.yaw - self.body);
                    let most = PI + (1.7 - PI) * self.climbing;
                    let look =
                        DQuat::from_rotation_y(self.body + off.clamp(-most, most)) * x(pitch);
                    return (first + i, at, look);
                }
                Part::Torso => {
                    let twist = -0.12 * swing;
                    chest * DQuat::from_rotation_y(twist) * x(-0.05 * self.stride * stand - lean)
                }
                Part::Hips => DQuat::from_rotation_y(0.1 * swing) * x(-0.6 * lean),
                Part::Arm => {
                    // Against its legs; out to its sides in the air, and to
                    // the wheel in a seat.
                    let ahead = -swing * side * 0.75 + 0.95 * s - 0.35 * fly;
                    let out = 0.05 + 0.02 * breath + 0.75 * air * (1.0 - fly) + 0.1 * fly;
                    let inward = 0.16 * s;
                    let free = z(side * (out * stand - inward)) * x(ahead);
                    // Crawling, one before the other.
                    let crawl = 1.75 - 0.5 * swing.clamp(-1.0, 1.0) * side;
                    let free = free.slerp(x(0.35 - swing * side * 0.4), low);
                    let free = free.slerp(z(side * 0.25) * x(crawl), flat);
                    // Up the wall by turns, or up to the glider's bar.
                    let reach = 2.45 + 0.4 * side * (self.phase * TAU).sin();
                    let out = (-side * self.aside).max(0.0);
                    let up = x(reach).slerp(chest * z(side * 0.9) * x(1.25), 0.9 * out);
                    let free = free.slerp(up, self.climbing * stand);
                    // Looking at the compass in its hand.
                    let looks = self.at.holding == Holding::Compass && side > 0.0;
                    let free = if looks && !self.at.seated {
                        free.slerp(z(-0.3) * x(1.05), 1.0 - flat)
                    } else {
                        free
                    };
                    let free = if matches!(self.at.holding, Holding::Tool(_)) && side > 0.0 {
                        let down = crate::tools::show::stroke(self.time);
                        free.slerp(z(-0.15) * x(2.3 - 1.5 * down), 1.0 - flat)
                    } else {
                        free
                    };
                    let free = free.slerp(z(side * -0.1) * x(1.9), self.gliding * stand);
                    if let Holding::Hook(Some(to)) = self.at.holding
                        && side > 0.0
                        && self.sat < 0.5
                    {
                        // Along its rope.
                        let along = (to - at).normalize_or(DVec3::Y);
                        let turned = DQuat::from_rotation_arc(DVec3::NEG_Y, along);
                        return (first + i, at, turned * DQuat::from_rotation_y(self.body));
                    }
                    free
                }
                Part::Leg => {
                    let ahead = swing * side * 0.72 + 1.45 * s;
                    // One bent more than the other off the ground.
                    let hang = air * (1.0 - fly) * if side > 0.0 { 0.5 } else { -0.25 };
                    let free = z(side * (0.02 + 0.12 * s)) * x(ahead + hang - 0.12 * fly);
                    // One foot before it, one behind; or both behind.
                    let lunge = if side > 0.0 { 1.15 } else { -1.35 } + 0.1 * swing * side;
                    let free = free.slerp(z(side * 0.1) * x(lunge), low);
                    let kick = 0.16 + 0.35 * (swing * side).max(0.0);
                    let free = free.slerp(z(side * kick) * x(-1.5), flat);
                    // Feet against the wall, by turns too; trailing behind
                    // under a glider.
                    let step = 0.55 - 0.35 * side * (self.phase * TAU).sin();
                    let free = free.slerp(z(side * 0.12) * x(step), self.climbing * stand);
                    free.slerp(x(-0.45 + 0.1 * side * breath), self.gliding * stand)
                }
            };
            (first + i, at, root * turn)
        })
        .map(|(i, at, rot)| {
            // Meshed about their joints, in the middle of the mesh.
            let middle = DVec3::splat((MIDDLE * SCALE) as f64);
            (i, at - rot * middle, 1.0, rot)
        })
    }

    /// The tool in its hands, as part of it: the tools' meshes start at
    /// `first`.
    pub fn tool(&self, first: usize) -> Vec<crate::renderer::Placed> {
        if self.at.holding == Holding::Nothing || self.at.seated {
            return Vec::new();
        }
        let pose = self.pose(0);
        let hands = [0, 1].map(|k| {
            let (_, at, _, turned) = pose[ARMS[k]];
            let side = if k == 0 { 1.0 } else { -1.0 };
            let palm = DVec3::splat(MIDDLE_AT) + PALM * DVec3::new(side, 1.0, 1.0);
            (at + turned * palm, turned)
        });
        crate::tools::show::in_hands(
            first,
            self.at.holding,
            hands,
            (self.body, self.bank),
            self.climbing,
        )
    }

    /// Where it pushes grass aside, and how hard: at its feet, and where
    /// it's just been, the grass not yet standing up again.
    pub fn treads(&self) -> [(DVec3, f32); 2] {
        let feet = |eye: DVec3| eye - DVec3::Y * self.over;
        let left = (self.wake.distance(self.at.eye) / 12.0).min(1.0) as f32;
        [(feet(self.at.eye), 1.0), (feet(self.wake), 0.75 * left)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing(eye: DVec3, yaw: f64) -> Stance {
        Stance {
            eye,
            yaw,
            pitch: 0.0,
            seated: false,
            holding: Holding::Nothing,
            posture: Posture::Standing,
        }
    }

    /// The joint of part `i` of a pose.
    fn joint(p: &[crate::renderer::Placed; 7], i: usize) -> DVec3 {
        p[i].1 + p[i].3 * DVec3::splat((MIDDLE * SCALE) as f64)
    }

    fn corner(p: u32) -> Vec3 {
        let at = |s: u32| (p >> s & 1023) as f32;
        (Vec3::new(at(0), at(10), at(20)) - MIDDLE) * SCALE
    }

    #[test]
    fn every_look_has_its_parts_the_right_way_out() {
        let all = parts();
        assert_eq!(all.len(), LOOKS.len() * JOINTS.len());
        for (i, m) in all.iter().enumerate() {
            assert!(m.free.len() > 10, "part {i}");
            // Closed solids facing out hold more than nothing.
            let volume: f32 = m
                .free
                .iter()
                .map(|q| {
                    let [a, b, c, d] = q.corners.map(corner);
                    a.dot(b.cross(c)) + a.dot(c.cross(d))
                })
                .sum();
            assert!(volume > 0.0, "part {i}: {volume}");
        }
    }

    #[test]
    fn it_stands_as_tall_as_its_player() {
        let legs = &parts()[5];
        let sole = legs
            .free
            .iter()
            .flat_map(|q| q.corners.map(|c| corner(c).y))
            .fold(f32::MAX, f32::min);
        assert!((sole as f64 + JOINTS[5].2.y).abs() < 0.1, "{sole}");
    }

    #[test]
    fn it_faces_where_its_player_does() {
        let eye = DVec3::new(1000.0, 50.0, -300.0);
        for yaw in [0.0, 1.0, PI, -2.0] {
            let f = Figure::new(standing(eye, yaw));
            let p = f.pose(3);
            let neck = joint(&p, 0);
            assert!((neck.with_y(eye.y) - eye).length() < 1e-6, "{yaw}: {neck}");
            let ahead = p[0].3 * DVec3::NEG_Z;
            let want = DVec3::new(-yaw.sin(), 0.0, -yaw.cos());
            assert!((ahead - want).length() < 1e-6, "{yaw}: {ahead}");
            assert_eq!(p[0].0, 3 * JOINTS.len());
        }
    }

    #[test]
    fn it_strides_when_walking_and_comes_to_rest() {
        let mut f = Figure::new(standing(DVec3::ZERO, 0.0));
        let mut widest = 0.0f64;
        let dt = 1.0 / 60.0;
        let mut eye = DVec3::ZERO;
        for _ in 0..120 {
            eye.z -= PACE * dt;
            f.step(standing(eye, 0.0), dt);
            let p = f.pose(0);
            // Its legs go opposite ways.
            let foot = |i: usize| (p[i].3 * DVec3::NEG_Y).z;
            assert!(foot(5) * foot(6) < 1e-3);
            widest = widest.max(foot(5).abs());
        }
        assert!(widest > 0.4, "{widest}");
        for _ in 0..120 {
            f.step(standing(eye, 0.0), dt);
        }
        let p = f.pose(0);
        assert!((p[5].3 * DVec3::NEG_Y).z.abs() < 0.05);
        // And the grass behind it has stood up.
        assert!(f.treads()[1].1 < 0.05);
    }

    #[test]
    fn its_head_turns_before_its_body() {
        let mut f = Figure::new(standing(DVec3::ZERO, 0.0));
        f.step(standing(DVec3::ZERO, 0.5), 0.016);
        assert_eq!(f.body, 0.0);
        f.step(standing(DVec3::ZERO, 2.0), 0.016);
        assert!((f.body - (2.0 - NECK)).abs() < 1e-9);
    }

    #[test]
    fn its_hands_are_up_the_wall_it_climbs() {
        // Looking along the wall, which is to the north.
        let on = |y: f64| Stance {
            holding: Holding::Picks(Some(DVec3::new(0.0, y + 2.0, -14.0))),
            ..standing(DVec3::Y * y, 1.2)
        };
        let mut f = Figure::new(standing(DVec3::ZERO, 1.2));
        for k in 0..90 {
            f.step(on(k as f64), 1.0 / 60.0);
        }
        assert!(f.body.abs() < 0.05, "{}", f.body);
        let held = f.tool(100);
        assert_eq!(held.len(), 2);
        for p in held {
            let at = p.1 + p.3 * DVec3::splat(MIDDLE_AT);
            // (Nearly straight up at the top of its reach.)
            assert!(at.y > 89.0 - 12.0 && at.z < -1.0, "{at}");
        }
    }

    /// Its feet and hands stay on the ground, more or less, and nothing of
    /// it is higher than its player's box.
    #[test]
    fn crouched_or_crawling_its_all_down_there() {
        let all = parts();
        for posture in [Posture::Crouched, Posture::Prone] {
            let mut f = Figure::new(standing(DVec3::Y * 50.0, 0.4));
            let mut at = Stance {
                posture,
                ..standing(DVec3::Y * posture.eye(), 0.4)
            };
            for k in 0..120 {
                at.eye.z -= 0.8;
                f.step(at, 1.0 / 60.0);
                if k < 60 {
                    continue;
                }
                let (mut low, mut high) = (f64::MAX, f64::MIN);
                for (part, p, scale, rot) in f.pose(0) {
                    for c in all[part].free.iter().flat_map(|q| q.corners) {
                        let c = (corner(c) + MIDDLE * SCALE).as_dvec3() * scale as f64;
                        let y = (p + rot * c).y;
                        (low, high) = (low.min(y), high.max(y));
                    }
                }
                assert!((-5.0..4.0).contains(&low), "{posture:?}: down to {low}");
                assert!(high < posture.height() + 6.0, "{posture:?}: up to {high}");
            }
            assert!((f.treads()[0].0.y).abs() < 0.1);
        }
    }

    #[test]
    fn it_turns_from_the_wall_with_the_arm_on_that_side() {
        for (yaw, k) in [(1.3, 1), (-1.3, 0)] {
            let at = Stance {
                holding: Holding::Claws(Some(DVec3::new(0.0, 2.0, -14.0))),
                ..standing(DVec3::ZERO, yaw)
            };
            let mut f = Figure::new(standing(DVec3::ZERO, 0.0));
            for _ in 0..90 {
                f.step(at, 1.0 / 60.0);
            }
            let held = f.tool(100);
            let held: Vec<_> = held
                .iter()
                .map(|p| p.1 + p.3 * DVec3::splat(MIDDLE_AT))
                .collect();
            // That one's out to its side; the other's still up the wall.
            let side = if k == 0 { 1.0 } else { -1.0 };
            assert!(held[k].x * side > 15.0, "{yaw}: {held:?}");
            assert!(held[1 - k].y > held[k].y + 3.0, "{yaw}: {held:?}");
            assert!(held[1 - k].z < -1.0, "{yaw}: {held:?}");
        }
    }

    #[test]
    fn it_sits_with_its_legs_out() {
        let at = Stance {
            seated: true,
            ..standing(DVec3::ZERO, 0.0)
        };
        let p = Figure::new(at).pose(0);
        assert!((p[5].3 * DVec3::NEG_Y).z < -0.9);
    }
}
