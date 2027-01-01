//! A railway's stations: a platform beside the track with a roof over some
//! of it, lamps and a bench, a buffer where the track ends, and a minecart
//! waiting.

use brickstead_common::craft::{Craft, ready};
use brickstead_common::orientation::Dir;
use glam::{DVec3, IVec3};

use super::*;
use crate::towns::solar_lamp;

/// How many long pieces of track are level and on the ground for one.
pub(super) const PARTS: usize = 5;
/// In studs from the end of the track: the platform's ends, the roof's, and
/// where the lamps and the minecart's middle are.
const PLATFORM: Range = (4, 68);
const ROOF: Range = (24, 48);
const LAMPS: [i64; 2] = [10, 60];
const CART: i64 = 20;
/// Studs across from the middle of the track: the platform, and the row its
/// posts stand in.
const ACROSS: Range = (6, 14);
const POSTS: i64 = 12;
/// How high its top is over the ground, the roof over that, and the lamps.
const HIGH: i64 = 2 * COURSE;
const ROOFED: i64 = 8 * COURSE;
const LAMP_UP: i64 = 5 * COURSE;

/// A station at an end of a line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Station {
    /// Where the track ends, and the way it goes from there.
    at: (i64, i64),
    dir: u8,
    /// The track's bottom.
    y: i64,
}

impl Station {
    pub fn new(at: (i64, i64), dir: u8, y: i64) -> Self {
        Self { at, dir, y }
    }

    /// The rectangle from `along.0` to `along.1` studs along the track, and
    /// `across` to the right of its middle.
    fn part(&self, along: Range, across: Range) -> Rect {
        let studs = |r: Range| (r.0 * STUD, r.1 * STUD);
        Rect::of(self.at, self.dir, studs(along), studs(across))
    }

    pub fn ground(&self) -> Rect {
        self.part((-5, 72), (-8, ACROSS.1 + 2))
    }

    /// How high its ground is.
    pub fn land(&self) -> i64 {
        self.y - PLATE
    }

    pub fn top(&self) -> i64 {
        self.land() + HIGH + ROOFED + 2 * COURSE
    }

    /// Every piece of it.
    pub fn build(&self, b: &mut Build) {
        let y = self.land();
        let fill = |b: &mut Build, along: Range, across: Range, y: i64, plate, c| {
            let r = self.part(along, across);
            let size = ((r.x.1 - r.x.0) / STUD, (r.z.1 - r.z.0) / STUD);
            b.fill((r.x.0, y, r.z.0), size, plate, c);
        };
        // The platform, a yellow line along its edge, and a step all along
        // its back and at its ends.
        fill(b, PLATFORM, ACROSS, y, false, colour::LIGHT_GREY);
        let edge = (ACROSS.0, ACROSS.0 + 1);
        let rest = (edge.1, ACROSS.1);
        fill(b, PLATFORM, edge, y + COURSE, false, colour::YELLOW);
        fill(b, PLATFORM, rest, y + COURSE, false, colour::TAN);
        let back = (ACROSS.1, ACROSS.1 + 2);
        fill(b, PLATFORM, back, y, false, colour::DARK_GREY);
        for end in [PLATFORM.0 - 2, PLATFORM.1] {
            fill(b, (end, end + 2), ACROSS, y, false, colour::DARK_GREY);
        }
        // The roof: each piece of its lower layer on a post.
        let (floor, eaves) = (y + HIGH, y + HIGH + ROOFED);
        for from in (ROOF.0..ROOF.1).step_by(8) {
            let post = self.part((from + 3, from + 4), (POSTS, POSTS + 1));
            crate::roads::column(
                b,
                "1x1",
                post.x.0,
                (floor, eaves),
                post.z.0,
                colour::DARK_GREEN,
            );
            fill(b, (from, from + 8), ACROSS, eaves, true, colour::DARK_GREEN);
        }
        let over = (ACROSS.0 + 1, ACROSS.1 - 1);
        fill(
            b,
            (ROOF.0 + 2, ROOF.1 - 2),
            over,
            eaves + PLATE,
            true,
            colour::SAND_GREEN,
        );
        // A bench, and the lamps.
        let bench = (ROOF.0 + 12, ROOF.0 + 18);
        fill(b, bench, (POSTS, POSTS + 1), floor, false, colour::PLANKS);
        for t in LAMPS {
            let post = self.part((t, t + 1), (POSTS, POSTS + 1));
            let (x, z) = (post.x.0, post.z.0);
            crate::roads::column(b, "1x1", x, (floor, floor + LAMP_UP), z, colour::DARK_GREEN);
            solar_lamp(b, x, floor + LAMP_UP, z);
        }
        // The buffer.
        for (k, c) in [colour::RED, colour::WHITE, colour::RED]
            .into_iter()
            .enumerate()
        {
            fill(b, (-2, 0), (-5, 5), y + k as i64 * COURSE, false, c);
        }
    }

    /// What of it is seen from afar: rectangles, from how high to how high,
    /// and the colour.
    pub fn seen(&self, f: &mut impl FnMut(Rect, Range, Colour)) {
        let y = self.land();
        f(self.part(PLATFORM, ACROSS), (y, y + HIGH), colour::TAN);
        let eaves = y + HIGH + ROOFED;
        let roof = self.part(ROOF, ACROSS);
        f(roof, (eaves, eaves + 2 * PLATE), colour::DARK_GREEN);
        for from in (ROOF.0..ROOF.1).step_by(8) {
            let post = self.part((from + 3, from + 4), (POSTS, POSTS + 1));
            f(post, (y + HIGH, eaves), colour::DARK_GREEN);
        }
        f(
            self.part((-2, 0), (-5, 5)),
            (y, y + 3 * COURSE),
            colour::RED,
        );
    }

    /// Where its lamps shine.
    pub fn lights(&self, f: &mut impl FnMut(I64Vec3)) {
        for t in LAMPS {
            let post = self.part((t, t + 1), (POSTS, POSTS + 1));
            let y = self.land() + HIGH + LAMP_UP + COURSE + COURSE / 2;
            f(I64Vec3::new(post.x.0 + STUD / 2, y, post.z.0 + STUD / 2));
        }
    }

    /// The minecart that waits at it, ready to go: its motors drive it away
    /// from the buffer.
    pub fn cart(&self, reg: &ShapeRegistry) -> Option<Berth> {
        let mut all = ready::vehicles(reg, I64Vec3::ZERO);
        let k = all.iter().position(|v| v.0 == "minecart")?;
        let (_, bricks, cables, _) = all.swap_remove(k);
        let on = self.part((CART, CART), (0, 0));
        let top = self.y + brickstead_common::rail::TOP as i64;
        let at = DVec3::new(on.x.0 as f64, top as f64, on.z.0 as f64);
        let u = step(self.dir);
        let dir = Dir::from_vec(IVec3::new(u.0 as i32, 0, u.1 as i32))?;
        let cart = Craft::new(&bricks, &cables).set_at(reg, at, ready::facing(dir))?;
        Some(Berth {
            at: (on.x.0.div_euclid(STUD), on.z.0.div_euclid(STUD)),
            bricks: cart.bricks.iter().filter_map(|b| b.brick(reg)).collect(),
            cables: cart.cables,
            ropes: Vec::new(),
        })
    }
}
