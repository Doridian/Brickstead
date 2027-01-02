//! What animals are made of: each kind's parts, brick-built in spirit (cut
//! corners, plain colours, studs on their backs), jointed where they move
//! (`super::pose`).
//!
//! All face -Z and stand on y 0. A part is modelled about its joint.

use brickstead_common::colour as c;
use brickstead_common::fauna::{GRADES, Species};
use brickstead_common::shape::Colour;
use glam::{DVec3, Vec3};

use crate::avatar::Model;

mod bath_duck;
mod beasts;
mod birds;
mod cats;
mod foes;
mod grades;
mod lurkers;
mod others;
mod papercut;
mod roamers;
mod skyborn;
mod small;
mod snatchbox;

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
    Bug,
    /// In the air, hanging there.
    Hover,
    /// Upright in the air, on wings: a fairy.
    Sprite,
    /// It rolls, when it's in a hurry: about its middle, `leg` up.
    Ball,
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

pub(crate) type Ring = (f32, f32, f32, f32, f32);

pub(crate) trait Build {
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

pub(crate) fn v(x: f32, y: f32, z: f32) -> Vec3 {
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

/// What foes throw, as many as there are of `BoltKind`.
pub fn bolts() -> Vec<Model> {
    foes::bolts().into_iter().chain(roamers::bolts()).collect()
}

/// How many grades of each look there are.
pub fn grades(species: Species) -> u8 {
    if species.hostile() { GRADES } else { 1 }
}

/// One of grade `grade`.
pub fn graded(species: Species, look: u8, grade: u8) -> Shape {
    grades::graded(species, shape(species, look, false), grade)
}

/// How many looks `species` has.
pub fn looks(species: Species) -> usize {
    if species == Species::Sea {
        // (Drawn with the rest of sea life: `sealife/`.)
        return 1;
    }
    species.variants().len() + own_young(species) as usize
}

/// Which of them one has.
pub fn look(species: Species, variant: u8, young: bool) -> usize {
    if young && own_young(species) {
        return species.variants().len();
    }
    if species == Species::Sea {
        return 0;
    }
    // (Cubs have no manes.)
    if young && species == Species::Lion {
        return 1;
    }
    (variant as usize).min(species.variants().len() - 1)
}

/// What comes off the wings of a fairy with this look.
pub fn dust(look: u8) -> Colour {
    [
        c::CRYSTAL_PINK,
        c::CRYSTAL_EMERALD,
        c::CRYSTAL_BLUE,
        c::CRYSTAL_AMETHYST,
    ][look as usize % 4]
}

/// Whether some of `species` glows from dusk on: it has each look twice then
/// (`shape`'s `lit`).
pub fn glows(species: Species) -> bool {
    matches!(species, Species::Unicorn | Species::Fairy | Species::Moth)
}

pub fn shape(species: Species, look: u8, lit: bool) -> Shape {
    match species {
        Species::Bear => beasts::bear(look),
        Species::Wolf => beasts::wolf(look),
        Species::Coyote => beasts::coyote(look),
        Species::Fox => beasts::fox(look),
        Species::Raccoon => beasts::raccoon(),
        Species::Cat => cats::cat(look),
        Species::Cougar => cats::big_cat(&cats::COUGAR),
        Species::SnowLeopard => cats::big_cat(&cats::SNOW_LEOPARD),
        Species::Cheetah => cats::big_cat(&cats::CHEETAH),
        Species::Lion => cats::big_cat(&[cats::LION, cats::LIONESS][look as usize]),
        Species::Tiger => cats::big_cat(&cats::TIGER),
        Species::Panther => {
            cats::big_cat(&[cats::PANTHER, cats::LEOPARD, cats::JAGUAR][look as usize])
        }
        Species::Squirrel => small::squirrel(look),
        Species::Rabbit => small::rabbit(look),
        Species::Hedgehog => small::hedgehog(),
        Species::Skunk => small::skunk(),
        Species::Deer => beasts::deer(look),
        Species::Duck => birds::duck(look),
        Species::Sea | Species::Flock => others::unseen(),
        Species::Parrot => birds::parrot(look),
        Species::Songbird => birds::songbird(look),
        Species::Crow => birds::crow(),
        Species::Gull => birds::gull(look),
        Species::Bee => others::bee(),
        Species::Hive => others::hive(),
        Species::Butterfly => others::butterfly(look),
        Species::RustHound => foes::rust_hound(),
        Species::Cinder => foes::cinder(),
        Species::Wrecker => foes::wrecker(),
        Species::Witch => foes::witch(look),
        Species::Bramble => roamers::bramble(look),
        Species::Scarecrow => roamers::scarecrow(),
        Species::Snowman => roamers::snowman(),
        Species::Colossus => roamers::colossus(look),
        Species::Grin => lurkers::grin(),
        Species::Wireman => lurkers::wireman(),
        Species::Papercut => papercut::papercut(look),
        Species::BathDuck => bath_duck::bath_duck(),
        Species::Snatchbox => snatchbox::snatchbox(look),
        Species::Unicorn => skyborn::unicorn(look, lit),
        Species::Fairy => skyborn::fairy(look, lit),
        Species::Moth => skyborn::moth(look, lit),
    }
}
