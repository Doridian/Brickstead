//! What's round a castle: walls one can walk on, the gates through them,
//! stairs up to them, and bridges over the moat.

use super::look::Look;
use super::mask::Mask;
use super::tower::{HEAD, battlements, flag};
use super::works::{Of, Works};
use super::*;

/// How wide a gate's way through is, and its block with the jambs.
pub const WAY: i64 = 6;
pub const BLOCK: i64 = 10;
/// How wide the stairs up to a wall are.
pub const FLIGHT: i64 = 3;

/// A wall all round a ward.
#[derive(Clone, Debug)]
pub struct Curtain {
    /// The ward and its wall.
    pub outline: Mask,
    pub thick: i64,
    /// How high the ground is inside it, and its top, in courses.
    pub base: i64,
    pub top: i64,
}

impl Curtain {
    /// The studs of its wall one walks on.
    pub fn walk(&self) -> Mask {
        self.wall().without(&self.outline.ring(1))
    }

    pub fn wall(&self) -> Mask {
        self.outline.ring(self.thick)
    }

    /// The ground within.
    pub fn ward(&self) -> Mask {
        self.outline.shrunk(self.thick)
    }

    /// All of it but for where the `towers` are.
    pub fn build(&self, b: &mut Works, towers: &Mask, look: &Look) {
        let wall = self.wall().without(towers);
        let y = b.courses(&wall, 0, 1, look.trim);
        let y = b.courses(&wall, y, self.top - 2, look.stone);
        let y = b.courses(&wall, y, 1, look.trim);
        let edge = self.outline.ring(1).without(towers);
        let ((x, z), (w, d)) = self.outline.bounds();
        let (cx, cz) = (x + w / 2, z + d / 2);
        battlements(b, &edge, y, look, |x, z| {
            // (So that it alternates along slanting walls either way.)
            let same = (x < cx) == (z < cz);
            let k = if same { x - z } else { x + z };
            k.div_euclid(2) % 2 == 0
        });
    }
}

/// A way in through a wall. Along and in from the outside, it's in studs
/// from the middle of its outer face.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    /// Which of the sides it's in (see [`super::mask::SIDES`]).
    pub side: usize,
    pub middle: i64,
    pub edge: i64,
    pub deep: i64,
    /// How high its way is, and its top, in courses.
    pub base: i64,
    pub top: i64,
    /// Whether towers stand at its sides.
    pub towers: bool,
}

type Rect = ((i64, i64), (i64, i64));

impl Gate {
    /// A rectangle by it: from `a` along it, `i` in, so long and so deep.
    pub fn rect(&self, (a, i): (i64, i64), (long, deep): (i64, i64)) -> Rect {
        let a = self.middle + a;
        match self.side {
            0 => ((a, self.edge + i), (long, deep)),
            1 => ((a, self.edge - i - deep + 1), (long, deep)),
            2 => ((self.edge + i, a), (deep, long)),
            _ => ((self.edge - i - deep + 1, a), (deep, long)),
        }
    }

    pub fn block(&self) -> Rect {
        self.rect((-BLOCK / 2, -1), (BLOCK, self.deep))
    }

    /// Whether pieces that are long along z as they come are turned.
    fn yaw(&self) -> u8 {
        (self.side < 2) as u8
    }

    pub fn build(&self, b: &mut Works, look: &Look) {
        let y = self.base * COURSE;
        let put = |b: &mut Works, name: &str, a: i64, i: i64, long: i64, y: i64, c| {
            let ((x, z), _) = self.rect((a, i), (long, 1));
            b.put(name, (x, y, z), self.yaw(), c);
        };
        let arch = self.arch();
        let ((x, z), (w, d)) = self.block();
        let all = Mask::of((x, z), (w, d), |_, _| true);
        b.courses(&all, 0, self.base, look.stone);
        // What hangs in it, or stands: a portcullis, pulled up.
        let up = self.base + arch;
        for i in -1..self.deep - 1 {
            if i == 1 {
                // Two beams, and its bars under them.
                put(
                    b,
                    "brick_1x8",
                    -4,
                    i,
                    8,
                    (up + 1) * COURSE,
                    colour::PLANKS_DARK,
                );
                for a in [-4, 3] {
                    put(b, "brick_1x1", a, i, 1, up * COURSE, look.trim);
                }
                for a in -3..3 {
                    put(b, "round_brick_1x1", a, i, 1, up * COURSE, colour::BLACK);
                }
            } else {
                put(b, "arch_1x8x2", -4, i, 8, up * COURSE, look.trim);
            }
        }
        let ((x, z), (w, d)) = self.rect((-WAY / 2, -1), (WAY, self.deep));
        b.keep((x, y + PLATE, z), (w, arch * COURSE - PLATE, d));
        let way = Mask::of((x, z), (w, d), |_, _| true);
        b.lay(&way, y, (Of::Tile, false), |_, _| Some(look.path));
        // Its colours, either side of the way.
        for a in [-5, 4] {
            for k in 1..arch.min(6) {
                let c = if k % 2 == 0 { look.second } else { look.banner };
                put(b, "brick_1x1", a, -1, 1, y + k * COURSE, c);
            }
        }
        b.courses(&all, y, self.top - self.base, look.stone);
        // Battlements to the front, higher than the wall's.
        let y = self.top * COURSE;
        let ((x, z), (w, d)) = self.rect((-BLOCK / 2, -1), (BLOCK, 1));
        let front = Mask::of((x, z), (w, d), |_, _| true);
        let y = b.courses(&front, y, 1, look.stone);
        battlements(b, &front, y, look, |x, z| {
            let a = if self.side < 2 { x } else { z } - self.middle;
            a.div_euclid(2) % 2 == 0
        });
        for a in [-5, 4] {
            let ((x, z), _) = self.rect((a, -1), (1, 1));
            b.try_put(TORCH, (x, y + COURSE, z), 0, colour::FLAME);
        }
        if !self.towers {
            let ((x, z), _) = self.rect((-1, -1), (1, 1));
            flag(b, (x, y + COURSE, z), look);
        }
    }

    /// How high the way through is before the arch, in courses.
    pub fn arch(&self) -> i64 {
        (self.top - self.base - 2).clamp(HEAD, 8)
    }

    /// The doors, folded back against what's behind it.
    pub fn doors(&self, b: &mut Works) {
        for a in [-4, 3] {
            let ((x, z), (w, d)) = self.rect((a, self.deep - 1), (1, 3));
            let leaf = Mask::of((x, z), (w, d), |_, _| true);
            if b.all_free((x, self.base * COURSE, z), (w, HEAD * COURSE, d)) {
                b.courses(&leaf, self.base * COURSE, HEAD, colour::PLANKS_DARK);
            }
        }
    }

    /// Steps down from it to the ground outside.
    pub fn steps(&self) -> Rect {
        self.rect((-WAY / 2, -1 - 2 * self.base), (WAY, 2 * self.base))
    }

    pub fn build_steps(&self, b: &mut Works, look: &Look) {
        for k in 0..self.base {
            // (From the bottom up, each course a step shorter.)
            let ((x, z), (w, d)) = self.rect(
                (-WAY / 2, -1 - 2 * (self.base - k)),
                (WAY, 2 * (self.base - k)),
            );
            let m = Mask::of((x, z), (w, d), |_, _| true);
            b.courses(&m, k * COURSE, 1, look.trim);
        }
        let ((x, z), (w, d)) = self.steps();
        b.keep((x, self.base * COURSE, z), (w, HEAD * COURSE, d));
    }
}

/// Stairs `long` studs long up along a wall behind them, to its top `up`
/// courses up, from low x.
pub fn stairs(b: &mut Works, long: i64, up: i64, look: &Look) {
    for k in 0..up {
        let step = Mask::of((2 * k, 0), (long - 2 * k, FLIGHT), |_, _| true);
        let c = if k + 1 == up { look.trim } else { look.stone };
        b.courses(&step, k * COURSE, 1, c);
    }
}

/// A bridge of planks on `at`, its rails along the way it goes.
pub fn bridge(b: &mut Works, ((x, z), (w, d)): Rect, along_z: bool, look: &Look) {
    let all = Mask::of((x, z), (w, d), |_, _| true);
    // (Two layers across each other, so that it holds over the water.)
    for (k, c) in [(0, colour::PLANKS_DARK), (1, colour::PLANKS)] {
        b.lay(&all, k * PLATE, (Of::Plate, along_z ^ (k == 1)), |_, _| {
            Some(c)
        });
    }
    let (long, across) = if along_z { (d, w) } else { (w, d) };
    for side in [0, across - 1] {
        for k in (0..long - 3).step_by(4) {
            let (at, yaw) = if along_z {
                ((x + side, 2 * PLATE, z + k), 1)
            } else {
                ((x + k, 2 * PLATE, z + side), 0)
            };
            b.try_put("fence_1x4", at, yaw, look.timber);
        }
    }
}
