//! What stands in the menus: small builds of the game's own pieces, and words
//! in raised print on them. Each is meshed once; a frame only says where it
//! is (`Standing`).

use brickstead_common::colour::{
    BLACK, BLUE, DARK_GREY, DARK_RED, GREEN, ORANGE, RED, WHITE, YELLOW,
};
use brickstead_common::lattice::{UNITS_PER_BRICK, UNITS_PER_STUD};
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::shape::{BrickKind, Colour};
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3, IVec3, Quat, Vec2, Vec3};

use super::manual::pictures::{self, Of};
use crate::mesh::{Quad, SectionMesh, pack_pos};
use crate::plans::model::Model;
use crate::plans::shapes;
use crate::ui::font;

const S: i32 = UNITS_PER_STUD;
const B: i32 = UNITS_PER_BRICK;
/// How deep a brick of the stack is, in studs.
const DEEP: i32 = 2;
/// How much higher words are than whole units have them.
const WORDS_UP: f64 = 0.5;
/// From where to where on a brick's front words go, those with tails too.
#[cfg(test)]
pub const WORDS: [f32; 2] = [1.5, 9.5];
/// The colours of the letters of the name, by turns.
const NAME: [Colour; 4] = [RED, YELLOW, BLUE, GREEN];

/// A build, by what it's of.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// A brick so many studs long with words on its front, in `ink`.
    Worded {
        studs: i32,
        colour: Colour,
        words: String,
        ink: Colour,
        /// Whether nothing's on it. The studs of one that's under another
        /// would be before that one's words as it slides out.
        top: bool,
    },
    /// Letters of bricks, in turns of colour, or all in one.
    Letters(&'static str, Option<Colour>),
    /// The plate a stack so many studs long is on, and how far it goes on
    /// at its ends.
    Ground(i32, i32),
    /// What a setting does, as it's set.
    Picture(Of, u16),
}

/// One of them in the window: where its corner (`pos`, units, in a space all
/// of its group share) is put, from `base` in pixels (y down).
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub what: What,
    pub base: Vec2,
    pub pos: Vec3,
    pub scale: f32,
    pub rot: Quat,
}

/// Bricks being put together, by their lowest corners in units.
#[derive(Default)]
pub struct Build(Vec<Brick>);

impl Build {
    /// A piece as it's known, stood up. (One there isn't is left out, which
    /// a test looks for.)
    pub fn put(&mut self, name: &str, colour: Colour, at: [i32; 3]) -> &mut Self {
        self.turned(name, colour, at, Orientation::IDENTITY)
    }

    pub fn turned(
        &mut self,
        name: &str,
        colour: Colour,
        at: [i32; 3],
        orient: Orientation,
    ) -> &mut Self {
        debug_assert!(shapes().by_name(name).is_some(), "no piece {name}");
        if let Some(shape) = shapes().by_name(name) {
            self.0.push(Brick {
                kind: BrickKind { shape, colour },
                pos: I64Vec3::from_array(at.map(i64::from)),
                orient,
                flags: Default::default(),
                state: 0,
            });
        }
        self
    }

    /// A `kind` of piece ("brick", "plate" or "tile") so many studs across
    /// and deep.
    pub fn flat(&mut self, kind: &str, (x, z): (i32, i32), colour: Colour, at: [i32; 3]) {
        let name = format!("{kind}_{}x{}", x.min(z), x.max(z));
        let turn = Orientation::yaw((x > z) as u8);
        self.turned(&name, colour, at, turn);
    }

    /// Lying on its back against something: its top is to the front.
    pub fn facing(&mut self, name: &str, colour: Colour, at: [i32; 3]) {
        let front = Orientation::all().find(|o| o.apply_dir(Dir::PosY) == Dir::PosZ);
        self.turned(name, colour, at, front.unwrap_or_default());
    }

    pub fn model(&self) -> Model {
        Model::of(shapes(), &self.0, &[], I64Vec3::ZERO)
    }

    #[cfg(test)]
    pub fn bricks(&self) -> &[Brick] {
        &self.0
    }
}

/// Pieces there are that together are `studs` long.
fn lengths(mut studs: i32) -> Vec<i32> {
    let mut out = Vec::new();
    while studs > 0 {
        let n = [16, 12, 10, 8, 6, 4, 3, 2, 1]
            .into_iter()
            .find(|&n| n <= studs);
        let n = n.unwrap_or(1);
        out.push(n);
        studs -= n;
    }
    out
}

#[cfg(test)]
pub fn is_one_piece(studs: i32) -> bool {
    lengths(studs).len() == 1
}

/// How wide `words` are in print, in units.
pub fn width(words: &str) -> i32 {
    words.chars().count() as i32 * 6 - 1
}

impl What {
    /// Whether it can be shown for the `other` till that's made: the same
    /// brick with words in another ink, or a picture set otherwise.
    pub fn is_like(&self, other: &What) -> bool {
        match (self, other) {
            (What::Picture(a, _), What::Picture(b, _)) => a == b,
            (
                What::Worded {
                    studs, words: a, ..
                },
                What::Worded {
                    studs: n, words: b, ..
                },
            ) => studs == n && a == b,
            _ => false,
        }
    }

    pub fn model(&self) -> Model {
        match self {
            What::Worded {
                studs,
                colour,
                words,
                ink,
                top,
            } => {
                let mut b = Build::default();
                let mut x = 0;
                for n in lengths(*studs) {
                    for z in 0..DEEP {
                        b.flat("brick", (n, 1), *colour, [x, 0, z * S]);
                    }
                    x += n * S;
                }
                let mut model = b.model();
                if !top {
                    model.parts.iter_mut().for_each(|p| p.1.studs.clear());
                }
                // In the middle of its front, which is half a unit off.
                let at = IVec3::new((studs * S - width(words)).max(0) / 2, 8, DEEP * S);
                let half = DVec3::new(0.0, WORDS_UP, 0.0);
                model.parts.push((half, raised(words, *ink, at)));
                model
            }
            What::Letters(words, colour) => letters(words, *colour).model(),
            What::Ground(studs, out) => ground(*studs, *out).model(),
            What::Picture(of, set) => pictures::build(*of, *set).model(),
        }
    }
}

/// `words` in print standing a unit out of the plane that's `at.z` to the
/// front, a font pixel a unit, the top of them at `at.y`.
fn raised(words: &str, ink: Colour, at: IVec3) -> SectionMesh {
    let mut mesh = SectionMesh::default();
    let mut quad = |p: [i32; 3], (u, v): (i32, i32), face: u32| {
        mesh.quads.push(Quad {
            pos: pack_pos(p),
            size: u as u32 | (v as u32) << 10 | face << 20,
            colour: ink.0 as u32,
        });
    };
    for (k, c) in words.chars().enumerate() {
        for row in 0..8 {
            let mut x = 0;
            while x < 5 {
                if !font::lit(c, x, row) {
                    x += 1;
                    continue;
                }
                let from = x;
                while x < 5 && font::lit(c, x, row) {
                    x += 1;
                }
                let (left, n) = (at.x + k as i32 * 6 + from as i32, (x - from) as i32);
                let y = at.y - row as i32;
                // Its front, its top and its ends.
                quad([left, y, at.z + 1], (n, 1), 4);
                quad([left, y + 1, at.z], (1, n), 2);
                quad([left + n, y, at.z], (1, 1), 0);
                quad([left, y, at.z], (1, 1), 1);
            }
        }
    }
    mesh
}

/// How big letters of bricks are, in units.
pub fn letters_size(words: &str) -> Vec2 {
    Vec2::new((width(words) * S) as f32, (7 * B) as f32)
}

/// A brick for each pixel, or a longer one for some side by side.
fn letters(words: &str, colour: Option<Colour>) -> Build {
    let mut b = Build::default();
    for (k, c) in words.chars().enumerate() {
        let colour = colour.unwrap_or(NAME[k % NAME.len()]);
        // (None that are built go below the line.)
        for row in 0..7 {
            let mut x = 0;
            while x < 5 {
                let n = (x..5).take_while(|&x| font::lit(c, x, row)).count();
                let mut left = (k * 6 + x) as i32 * S;
                for n in lengths(n as i32) {
                    b.flat("brick", (n, 1), colour, [left, (6 - row as i32) * B, 0]);
                    left += n * S;
                }
                x += n.max(1);
            }
        }
    }
    b
}

/// A plate with a little growing on it where there's room, a stud or more out
/// from under the stack.
pub const GROUND_OUT: i32 = 2;
pub const GROUND_DEEP: i32 = 6;
fn ground(studs: i32, out: i32) -> Build {
    let mut b = Build::default();
    let long = studs + 2 * out;
    let mut x = 0;
    for n in lengths(long).into_iter().flat_map(|n| match n {
        16 => vec![8, 8],
        3 => vec![2, 1],
        n => vec![n],
    }) {
        b.flat("plate", (n, GROUND_DEEP), GREEN, [x, 0, 0]);
        x += n * S;
    }
    if out < GROUND_OUT {
        return b;
    }
    let (right, front) = (long * S, GROUND_DEEP * S);
    b.put("flower_tall", RED, [right - S, 4, front - 2 * S]);
    b.put("flower_tall", YELLOW, [right - 2 * S, 4, front - S]);
    b.put("flower_tall", WHITE, [0, 4, front - S]);
    b.put("round_plate_1x1", DARK_GREY, [S, 4, front - S]);
    b
}

/// The colour of words on `brick`, and that on the one that's `picked`.
pub fn ink_on(brick: Colour, picked: bool) -> Colour {
    match (brick, picked) {
        (YELLOW | ORANGE, false) => BLACK,
        (YELLOW | ORANGE, true) => DARK_RED,
        (_, false) => WHITE,
        (_, true) => YELLOW,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_make_up_any_length() {
        for n in 1..40 {
            assert_eq!(lengths(n).iter().sum::<i32>(), n);
        }
    }

    /// As many quads as its pixels take, all in the section's reach.
    #[test]
    fn words_stand_out_of_a_brick() {
        let what = What::Worded {
            studs: 16,
            colour: RED,
            words: "Report a problem".into(),
            ink: WHITE,
            top: true,
        };
        let model = what.model();
        let [bricks, words] = &model.parts[..] else {
            panic!("{} parts", model.parts.len());
        };
        assert!(bricks.1.studs.len() == 32, "studs on both rows");
        assert!(words.1.quads.len() > 300);
        for q in &words.1.quads {
            assert!((q.pos & 0x3ff) < 160 && (q.pos >> 20) >= 20);
        }
    }

    #[test]
    fn the_ground_is_of_plates_there_are() {
        for n in 8..24 {
            assert!(!ground(n, GROUND_OUT).model().parts.is_empty());
        }
    }
}
