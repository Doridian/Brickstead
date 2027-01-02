//! Scenes to look at water in: what people might build, each small, with
//! water let into it. `wet_scenes` saves a world of them all and lists where
//! they are, for `tools/wet.py` to take pictures of.

use super::*;
use crate::flow::Cell;
use brickstead_common::colour as c;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{BrickKind, Colour};
use brickstead_common::water::Fluid;

/// How far apart (units) scenes are, and how many are in a row.
const APART: i64 = 2000;
const ROW: i64 = 8;
/// How high up they are, over the land.
const HIGH: i64 = 1600;

/// Where a scene is built: studs along x and z, plates up.
pub struct Site<'a> {
    server: &'a mut Server,
    at: I64Vec3,
    lo: I64Vec3,
    hi: I64Vec3,
}

/// A box of studs and plates, from its corner and so big.
type Cells = ([i64; 3], [i64; 3]);

impl<'a> Site<'a> {
    pub fn new(server: &'a mut Server, at: I64Vec3) -> Self {
        Site {
            server,
            at,
            lo: I64Vec3::MAX,
            hi: I64Vec3::MIN,
        }
    }

    pub fn world(&self, [x, y, z]: [i64; 3]) -> I64Vec3 {
        self.at + I64Vec3::new(10 * x, 4 * y, 10 * z)
    }

    /// Place `name`, turned by `turn` quarters, unless there's no room.
    fn put(&mut self, name: &str, colour: Colour, turn: u8, at: [i64; 3]) -> bool {
        let min = self.world(at);
        let orient = Orientation::yaw(turn);
        let b = piece(&self.server.reg, name, colour, orient, min);
        self.server.load_around(WorldBox {
            min: min - 400,
            max: min + 400,
        });
        let Ok(r) = self.server.world.place(&self.server.reg, b) else {
            return false;
        };
        self.server.touched(r.section);
        self.lo = self.lo.min(min);
        self.hi = self.hi.max(min + I64Vec3::new(20, 12, 20));
        true
    }

    /// Fill a box with bricks as large as fit.
    pub fn fill(&mut self, colour: Colour, ([x, y, z], [w, h, d]): Cells) {
        let mut up = 0;
        while up < h {
            let (kind, tall) = if h - up >= 3 {
                ("brick", 3)
            } else {
                ("plate", 1)
            };
            let two = w % 2 == 0 && d % 2 == 0;
            let n = if two { 2 } else { 1 };
            for (i, k) in (0..d / n).flat_map(|k| (0..w / n).map(move |i| (i * n, k * n))) {
                self.put(
                    &format!("{kind}_{n}x{n}"),
                    colour,
                    0,
                    [x + i, y + up, z + k],
                );
            }
            up += tall;
        }
    }

    /// Walls a stud thick round a box (outside it), from a plate under it.
    pub fn walls(&mut self, colour: Colour, ([x, y, z], [w, h, d]): Cells) {
        for (at, size) in [
            ([x - 1, y - 1, z - 1], [1, h + 1, d + 2]),
            ([x + w, y - 1, z - 1], [1, h + 1, d + 2]),
            ([x, y - 1, z - 1], [w, h + 1, 1]),
            ([x, y - 1, z + d], [w, h + 1, 1]),
        ] {
            self.fill(colour, (at, size));
        }
    }

    /// A floor under a box and walls round it.
    pub fn basin(&mut self, colour: Colour, inside: Cells) {
        let ([x, y, z], [w, _, d]) = inside;
        self.fill(colour, ([x, y - 1, z], [w, 1, d]));
        self.walls(colour, inside);
    }

    fn pour(&mut self, fluid: Fluid, all: Cells) {
        self.pour_as(fluid, false, all);
    }

    /// Water as the land has it, which is its own source.
    fn lake(&mut self, all: Cells) {
        self.pour_as(Fluid::Water, true, all);
    }

    fn pour_as(&mut self, fluid: Fluid, natural: bool, all: Cells) {
        self.hold(Some((natural, fluid)), all);
    }

    /// Take out what water there is.
    pub fn empty(&mut self, all: Cells) {
        self.hold(None, all);
    }

    fn hold(&mut self, what: Option<(bool, Fluid)>, ([x, y, z], [w, h, d]): Cells) {
        let q = brickstead_common::water::Q;
        let (lo, hi) = (self.world([x, y, z]), self.world([x + w, y + h, z + d]));
        let spans = what.map(|(natural, fluid)| (lo.y * q, hi.y * q, natural, fluid));
        for (cx, cz) in (0..d).flat_map(|k| (0..w).map(move |i| (i, k))) {
            let (cx, cz) = (lo.x.div_euclid(10) + cx, lo.z.div_euclid(10) + cz);
            let all = spans.as_slice();
            let changed = (self.server.world).set_fluid(cx, cz, lo.y * q, hi.y * q, all);
            self.server.water_changed(cx, cz, changed);
        }
        self.server.stir(WorldBox { min: lo, max: hi });
    }

    pub fn water(&mut self, all: Cells) {
        self.pour(Fluid::Water, all);
    }

    fn spring(&mut self, at: [i64; 3]) {
        self.put("spring", c::MEDIUM_BLUE, 0, at);
    }

    /// Something that isn't held by anything.
    fn loose(&mut self, name: &str, colour: Colour, at: [i64; 3]) {
        let id = Orientation::IDENTITY;
        let b = piece(&self.server.reg, name, colour, id, self.world(at));
        self.server.lift_out(vec![b], None);
    }

    fn drain(&mut self, at: [i64; 3]) {
        self.put("drain", c::DARK_BLUE, 0, at);
    }

    /// Springs set in a row on `y`, at the head of what runs to +z, with a wall
    /// behind.
    fn head(&mut self, [x, y, z]: [i64; 3], w: i64) {
        self.fill(c::DARK_GREY, ([x, y - 1, z], [w, 1, 2]));
        self.fill(c::DARK_GREY, ([x, y - 1, z - 1], [w, 7, 1]));
        for side in [x - 1, x + w] {
            self.fill(c::DARK_GREY, ([side, y - 1, z - 1], [1, 7, 3]));
        }
        for i in 0..w {
            self.spring([x + i, y, z]);
        }
    }

    /// Where what runs to +z ends: a pool with a drain.
    fn end(&mut self, [x, y, z]: [i64; 3], w: i64) {
        self.basin(c::DARK_GREY, ([x - 2, y, z], [w + 4, 3, 6]));
        for (i, k) in (0..w).flat_map(|i| [(i, 3), (i, 5)]) {
            self.drain([x + i, y, z + k]);
        }
    }

    /// Steps down to +z, `deep` studs each and `high` plates, `n` of them.
    fn steps(&mut self, [x, y, z]: [i64; 3], w: i64, (deep, high, n): (i64, i64, i64)) {
        for k in 0..n {
            let y = y - (k + 1) * high;
            self.fill(c::TAN, ([x, y - 1, z + k * deep], [w, 1, deep]));
            self.fill(
                c::TAN,
                ([x, y - high, z + (k + 1) * deep - 1], [w, high - 1, 1]),
            );
            for side in [x - 1, x + w] {
                self.fill(
                    c::DARK_TAN,
                    ([side, y - 1, z + k * deep], [1, high + 4, deep]),
                );
            }
        }
    }
}

/// How what a scene is called, and what builds it.
type Scene = (&'static str, fn(&mut Site));

fn stairs(s: &mut Site, w: i64, (deep, high, n): (i64, i64, i64)) {
    s.head([0, 0, -2], w);
    s.steps([0, 0, 0], w, (deep, high, n));
    s.end([0, -n * high - 6, n * deep], w);
}

/// A flight of `name`, which goes down to +z by `high` plates in `deep` studs.
fn flight(s: &mut Site, name: &str, wide: i64, (deep, high): (i64, i64)) {
    let n = 5;
    s.head([0, 0, -2], 2 * wide);
    for k in 0..n {
        for i in 0..2 {
            s.put(name, c::TAN, 0, [i * wide, -(k + 1) * high, k * deep]);
        }
        for side in [-1, 2 * wide] {
            let low = -(k + 1) * high;
            s.fill(c::DARK_TAN, ([side, low, k * deep], [1, high + 3, deep]));
        }
    }
    s.end([0, -n * high - 6, n * deep], 2 * wide);
}

const SCENES: &[Scene] = &[
    ("steps-plate-1", |s| stairs(s, 4, (1, 1, 20))),
    ("steps-plate-2", |s| stairs(s, 4, (2, 1, 14))),
    ("steps-plate-5", |s| stairs(s, 4, (5, 1, 6))),
    ("steps-2plates-1", |s| stairs(s, 4, (1, 2, 14))),
    ("stairs-brick-1", |s| stairs(s, 4, (1, 3, 10))),
    ("stairs-brick-3", |s| stairs(s, 4, (3, 3, 7))),
    ("stairs-2bricks-4", |s| stairs(s, 4, (4, 6, 5))),
    ("stairs-wide", |s| stairs(s, 14, (2, 3, 7))),
    ("stairs-one-wide", |s| stairs(s, 1, (2, 3, 7))),
    ("slope-2x2", |s| flight(s, "slope_2x2", 2, (2, 3))),
    ("slope-33", |s| flight(s, "slope_33_2x3", 2, (3, 3))),
    ("slope-18", |s| flight(s, "slope_18_2x4", 2, (4, 3))),
    ("slope-65", |s| flight(s, "slope_65_2x2x2", 2, (2, 6))),
    ("slope-75", |s| flight(s, "slope_75_2x2x3", 2, (2, 9))),
    ("slope-curved-2", |s| {
        flight(s, "slope_curved_2x2", 2, (2, 2))
    }),
    ("slope-curved-4", |s| {
        flight(s, "slope_curved_2x4", 2, (4, 3))
    }),
    ("channel-one-wide", |s| {
        // Round corners both ways, a stud wide.
        s.head([0, 0, -2], 1);
        let way = [(0, 0, 1, 9), (0, 8, 8, 1), (7, 8, 1, 8), (-2, 15, 10, 1)];
        for (k, (x, z, w, d)) in way.into_iter().enumerate() {
            s.fill(c::TAN, ([x, -1 - k as i64, z], [w, 1, d]));
        }
        let on = |x, z| {
            way.iter()
                .any(|&(a, b, w, d)| (a..a + w).contains(&x) && (b..b + d).contains(&z))
        };
        for (x, z) in (0..18).flat_map(|z| (-4..10).map(move |x| (x, z))) {
            if !on(x, z) {
                s.fill(c::DARK_TAN, ([x, -4, z], [1, 6, 1]));
            }
        }
    }),
    ("gap-under-wall", |s| {
        s.fill(c::TAN, ([-4, -1, 0], [16, 1, 24]));
        s.walls(c::DARK_GREY, ([0, 1, 0], [8, 8, 8]));
        s.water(([0, 0, 0], [8, 8, 8]));
    }),
    ("t-junction", |s| {
        s.head([0, 0, -2], 4);
        s.fill(c::TAN, ([0, -1, 0], [4, 1, 10]));
        s.fill(c::TAN, ([-10, -2, 10], [24, 1, 4]));
        s.fill(c::DARK_TAN, ([-10, -2, 14], [24, 4, 1]));
        for (x, w) in [(-10, 10), (4, 10)] {
            s.fill(c::DARK_TAN, ([x, -1, 9], [w, 3, 1]));
        }
        for x in [-1, 4] {
            s.fill(c::DARK_TAN, ([x, -1, 0], [1, 4, 9]));
        }
    }),
    ("two-meet", |s| {
        s.head([0, 0, -2], 3);
        s.head([8, 0, -2], 3);
        for x in [0, 8] {
            s.fill(c::TAN, ([x, -1, 0], [3, 1, 8]));
        }
        s.fill(c::TAN, ([0, -2, 8], [11, 1, 4]));
        s.fill(c::TAN, ([4, -3, 12], [3, 1, 12]));
        s.walls(c::DARK_TAN, ([0, -1, 8], [3, 3, 4]));
    }),
    ("basin-over", |s| {
        s.fill(c::TAN, ([-6, -7, -6], [20, 1, 20]));
        s.basin(c::DARK_GREY, ([0, 0, 0], [8, 3, 8]));
        for (x, z) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
            s.spring([x, 0, z]);
        }
    }),
    ("basins-one-under-another", |s| {
        for k in 0..4 {
            let r = 2 + 2 * k;
            s.basin(c::DARK_GREY, ([-r, -9 * k, -r], [2 * r, 2, 2 * r]));
        }
        s.spring([0, 0, 0]);
    }),
    ("bowl-round", |s| {
        // A bowl of steps, round, with a hole in its middle.
        for (x, z) in (-10i64..10).flat_map(|z| (-10i64..10).map(move |x| (x, z))) {
            let r = (((2 * x + 1).pow(2) + (2 * z + 1).pow(2)) as f64).sqrt() / 2.0;
            if r > 1.5 && r < 10.0 {
                s.put("brick_1x1", c::TAN, 0, [x, (r * r / 8.0) as i64, z]);
            } else if (10.0..11.5).contains(&r) {
                s.fill(c::DARK_TAN, ([x, 10, z], [1, 9, 1]));
            }
        }
        s.water(([-7, 16, -1], [3, 3, 2]));
        s.spring([-8, 14, -1]);
    }),
    ("wall-gone", |s| {
        s.fill(c::TAN, ([-4, -1, 0], [16, 1, 30]));
        for at in [([-1, -1, 0], [1, 13, 8]), ([8, -1, 0], [1, 13, 8])] {
            s.fill(c::DARK_GREY, at);
        }
        s.fill(c::DARK_GREY, ([-1, -1, -1], [10, 13, 1]));
        s.water(([0, 0, 0], [8, 12, 8]));
    }),
    ("plug-pulled", |s| {
        // A floor with a hole of two by two.
        for at in [([0, -1, 0], [8, 1, 3]), ([0, -1, 5], [8, 1, 3])] {
            s.fill(c::DARK_GREY, at);
        }
        for x in [0, 5] {
            s.fill(c::DARK_GREY, ([x, -1, 3], [3, 1, 2]));
        }
        s.walls(c::DARK_GREY, ([0, 0, 0], [8, 9, 8]));
        s.fill(c::TAN, ([-4, -30, -4], [16, 1, 16]));
        s.water(([0, 0, 0], [8, 9, 8]));
    }),
    ("spring-and-drain", |s| {
        s.basin(c::LIGHT_GREY, ([0, 0, 0], [12, 6, 12]));
        s.spring([1, 0, 1]);
        s.drain([10, 0, 10]);
    }),
    ("u-bend", |s| {
        // Glass in front, to see in.
        s.fill(c::TAN, ([0, -1, 0], [10, 1, 2]));
        s.fill(c::TAN, ([-1, -1, -1], [12, 31, 1]));
        s.fill(c::GLASS, ([-1, -1, 2], [12, 31, 1]));
        for (x, w) in [(-1, 1), (10, 1)] {
            s.fill(c::TAN, ([x, -1, 0], [w, 31, 2]));
        }
        s.fill(c::TAN, ([4, 3, 0], [2, 27, 2]));
        s.water(([0, 4, 0], [4, 24, 2]));
    }),
    ("fall-high", |s| {
        s.head([0, 0, -2], 4);
        s.fill(c::TAN, ([0, -1, 0], [4, 1, 3]));
        s.end([0, -60, 0], 6);
    }),
    ("fall-one-wide", |s| {
        s.head([0, 0, -2], 1);
        s.fill(c::TAN, ([0, -1, 0], [1, 1, 3]));
        s.fill(c::TAN, ([-6, -40, -6], [14, 1, 20]));
    }),
    ("fall-wide", |s| {
        s.head([0, 0, -2], 16);
        s.fill(c::TAN, ([0, -1, 0], [16, 1, 2]));
        s.end([0, -24, 0], 16);
    }),
    ("fall-on-slope", |s| {
        s.head([0, 0, -2], 4);
        s.fill(c::TAN, ([0, -1, 0], [4, 1, 1]));
        for k in 0..6 {
            for i in 0..3 {
                s.put("slope_2x2", c::RED, 0, [i * 2 - 1, -20 - 3 * k, 2 * k]);
            }
        }
        s.end([0, -39, 12], 4);
    }),
    ("fall-on-posts", |s| {
        s.head([0, 0, -2], 6);
        s.fill(c::TAN, ([0, -1, 0], [6, 1, 1]));
        for (i, name) in ["round_brick_2x2", "cone_2x2", "dome_2x2"]
            .into_iter()
            .enumerate()
        {
            s.put(name, c::RED, 0, [2 * i as i64, -15, 0]);
            s.fill(c::DARK_RED, ([2 * i as i64, -30, 0], [2, 15, 2]));
        }
        s.fill(c::TAN, ([-4, -31, -4], [14, 1, 14]));
    }),
    ("fall-into-pool", |s| {
        s.head([0, 0, -2], 3);
        s.fill(c::TAN, ([0, -1, 0], [3, 1, 1]));
        s.basin(c::DARK_GREY, ([-5, -30, -6], [14, 9, 14]));
        s.water(([-5, -30, -6], [14, 8, 14]));
        s.drain([8, -30, 7]);
    }),
    ("glass-tanks", |s| {
        s.basin(c::GLASS, ([0, 0, 0], [6, 9, 6]));
        s.water(([0, 0, 0], [6, 7, 6]));
        s.basin(c::BLUE_GLASS, ([8, 0, 0], [6, 9, 6]));
        s.water(([8, 0, 0], [6, 4, 6]));
        s.basin(c::GLASS, ([0, 0, -8], [14, 9, 6]));
        s.water(([0, 0, -8], [14, 5, 6]));
        s.fill(c::RED, ([5, -1, -12], [3, 9, 1]));
    }),
    ("glass-channel", |s| {
        s.head([0, 0, -2], 4);
        for k in 0..8 {
            s.fill(c::GLASS, ([0, -1 - k, 2 * k], [4, 1, 2]));
            for x in [-1, 4] {
                s.fill(c::GLASS, ([x, -1 - k, 2 * k], [1, 4, 2]));
            }
        }
        s.end([0, -14, 16], 4);
    }),
    ("under-a-roof", |s| {
        s.head([0, 0, -2], 6);
        s.fill(c::TAN, ([0, -1, 0], [6, 1, 20]));
        for x in [-1, 6] {
            s.fill(c::DARK_TAN, ([x, -1, 0], [1, 4, 20]));
        }
        s.fill(c::RED, ([-1, 1, 6], [8, 1, 8]));
        s.end([0, -6, 20], 6);
    }),
    ("ledges", |s| {
        s.head([0, 0, -2], 4);
        s.fill(c::DARK_GREY, ([-1, -50, -1], [6, 49, 1]));
        for k in 0..7 {
            let x = if k % 2 == 0 { 0 } else { 1 };
            s.fill(c::TAN, ([x, -6 - 6 * k, 0], [3, 1, 1]));
        }
        s.end([0, -54, 0], 4);
    }),
    ("grates", |s| {
        s.head([0, 0, -2], 4);
        s.fill(c::TAN, ([0, -1, 0], [4, 1, 6]));
        for i in 0..4 {
            s.put("tile_grille_1x2", c::DARK_GREY, 0, [i, -1, 6]);
        }
        s.put("fence_1x4", c::WHITE, 1, [0, 0, 4]);
        for x in [-1, 4] {
            s.fill(c::DARK_TAN, ([x, -1, 0], [1, 4, 8]));
        }
        s.fill(c::TAN, ([-4, -20, -2], [12, 1, 16]));
    }),
    ("door-under-water", |s| {
        s.fill(c::TAN, ([-6, -1, 0], [16, 1, 20]));
        for at in [([-3, -1, 0], [1, 22, 8]), ([6, -1, 0], [1, 22, 8])] {
            s.fill(c::DARK_GREY, at);
        }
        s.fill(c::DARK_GREY, ([-3, -1, -1], [10, 22, 1]));
        s.put("door_1x4x6_open", c::WHITE, 0, [0, 0, 8]);
        for at in [([-3, -1, 8], [3, 22, 1]), ([4, -1, 8], [3, 22, 1])] {
            s.fill(c::DARK_GREY, at);
        }
        s.fill(c::DARK_GREY, ([0, 18, 8], [4, 3, 1]));
        s.water(([-2, 0, 0], [8, 20, 8]));
    }),
    ("posts-in-stream", |s| {
        s.head([0, 0, -2], 10);
        for k in 0..6 {
            s.fill(c::TAN, ([0, -1 - k, 3 * k], [10, 1, 3]));
            for x in [-1, 10] {
                s.fill(c::DARK_TAN, ([x, -1 - k, 3 * k], [1, 4, 3]));
            }
        }
        for (x, z) in [(2, 4), (6, 7), (3, 11)] {
            s.put("round_brick_2x2", c::RED, 0, [x, -z / 3, z]);
        }
        s.put("round_brick_1x1", c::RED, 0, [8, -1, 4]);
        s.put("cone_1x1", c::RED, 0, [1, -4, 14]);
        s.end([0, -12, 18], 10);
    }),
    ("diagonal", |s| {
        s.head([0, 0, -2], 4);
        for k in 0..16 {
            s.fill(c::TAN, ([k, -1 - k / 3, k], [4, 1, 1]));
            for x in [k - 1, k + 4] {
                s.fill(c::DARK_TAN, ([x, -1 - k / 3, k], [1, 5, 1]));
            }
        }
        s.end([16, -12, 16], 4);
    }),
    ("sheet-wide", |s| {
        s.head([0, 0, -2], 16);
        for k in 0..6 {
            s.fill(c::TAN, ([0, -1 - k, 4 * k], [16, 1, 4]));
        }
    }),
    ("open-floor", |s| {
        s.fill(c::TAN, ([-12, -1, -12], [24, 1, 24]));
        s.spring([0, 0, 0]);
    }),
    ("stairs-round", |s| {
        // Round and down, two studs wide.
        let ring = [
            (0, 0),
            (2, 0),
            (4, 0),
            (6, 0),
            (6, 2),
            (6, 4),
            (6, 6),
            (4, 6),
            (2, 6),
            (0, 6),
            (0, 4),
            (0, 2),
        ];
        s.fill(c::DARK_TAN, ([2, -60, 2], [4, 66, 4]));
        for k in 0..28i64 {
            let (x, z) = ring[k as usize % ring.len()];
            s.fill(c::TAN, ([x, -2 * k - 2, z], [2, 2, 2]));
        }
        s.spring([0, 0, 0]);
        s.walls(c::DARK_TAN, ([0, 0, 0], [8, 3, 8]));
    }),
    ("over-a-railing", |s| {
        s.basin(c::LIGHT_GREY, ([0, 0, 0], [10, 2, 10]));
        s.water(([0, 0, 0], [10, 6, 10]));
        s.fill(c::TAN, ([-6, -20, -6], [22, 1, 22]));
    }),
    ("blob-in-the-air", |s| {
        s.fill(c::TAN, ([-8, -40, -8], [20, 1, 20]));
        s.water(([0, 0, 0], [4, 9, 4]));
    }),
    ("pool-still", |s| {
        s.basin(c::WHITE, ([0, 0, 0], [20, 6, 20]));
        s.water(([0, 0, 0], [20, 4, 20]));
        for (k, name) in [
            "slope_2x2",
            "round_brick_2x2",
            "dome_2x2",
            "brick_2x2",
            "cone_2x2",
        ]
        .into_iter()
        .enumerate()
        {
            s.put(name, c::YELLOW, 0, [2 + 3 * k as i64, 2, 8]);
        }
    }),
    ("slopes-round-a-pool", |s| {
        s.fill(c::TAN, ([-2, -1, -2], [12, 1, 12]));
        for k in 0..6 {
            s.put("slope_2x2", c::RED, 2, [2 * k - 2, 0, 8]);
            s.put("slope_2x2", c::RED, 0, [2 * k - 2, 0, -2]);
        }
        for k in 0..4 {
            s.put("slope_2x2", c::RED, 1, [-2, 0, 2 * k]);
            s.put("slope_2x2", c::RED, 3, [8, 0, 2 * k]);
        }
        s.water(([0, 0, 0], [8, 2, 8]));
    }),
    ("slopes-into-a-pool", |s| {
        // The other way about, and water on them.
        s.basin(c::LIGHT_GREY, ([0, 0, 0], [12, 6, 12]));
        for k in 0..6 {
            s.put("slope_2x2", c::RED, 0, [2 * k, 0, 0]);
            s.put("slope_curved_2x4", c::ORANGE, 2, [2 * k, 0, 8]);
        }
        s.water(([0, 1, 0], [12, 3, 12]));
    }),
    ("turntable", |s| {
        s.head([0, 0, -2], 8);
        for k in 0..4 {
            s.fill(c::TAN, ([0, -1 - k, 4 * k], [8, 1, 4]));
            for x in [-1, 8] {
                s.fill(c::DARK_TAN, ([x, -1 - k, 4 * k], [1, 4, 4]));
            }
        }
        s.put("turntable", c::RED, 0, [2, -1, 4]);
    }),
    ("lava-channel", |s| {
        for k in 0..8 {
            s.fill(c::BASALT, ([0, -1 - k, 2 * k], [5, 1, 2]));
            for x in [-1, 5] {
                s.fill(c::BASALT, ([x, -1 - k, 2 * k], [1, 6, 2]));
            }
        }
        s.fill(c::BASALT, ([0, -1, -5], [5, 1, 5]));
        s.walls(c::BASALT, ([0, 0, -5], [5, 12, 4]));
        s.pour(Fluid::Lava, ([0, 0, -5], [5, 9, 5]));
        s.fill(c::BASALT, ([-3, -10, 15], [11, 1, 12]));
    }),
    ("lava-meets-water", |s| {
        s.basin(c::BASALT, ([0, 0, 0], [16, 6, 6]));
        s.water(([8, 0, 0], [8, 4, 6]));
        s.pour(Fluid::Lava, ([0, 0, 0], [5, 4, 6]));
    }),
    ("aether-pool", |s| {
        s.fill(c::WHITE, ([-4, 9, -4], [16, 1, 16]));
        for at in [
            ([-1, 3, -1], [1, 6, 10]),
            ([8, 3, -1], [1, 6, 10]),
            ([0, 3, -1], [8, 6, 1]),
            ([0, 3, 8], [8, 6, 1]),
        ] {
            s.fill(c::WHITE, at);
        }
        s.pour(Fluid::Aether, ([0, 4, 0], [8, 5, 8]));
        s.fill(c::TAN, ([-4, -8, -4], [16, 1, 16]));
    }),
    ("aether-meets-water", |s| {
        s.basin(c::WHITE, ([0, 0, 0], [12, 6, 6]));
        s.water(([6, 0, 0], [6, 4, 6]));
        s.pour(Fluid::Aether, ([0, 0, 0], [5, 4, 6]));
    }),
    ("heap-1", |s| heap(s, 1)),
    ("heap-2", |s| heap(s, 2)),
    ("heap-3", |s| heap(s, 3)),
    ("heap-4", |s| heap(s, 4)),
    // (What a drain looks like by itself: dark blue, with a grid in it.)
    // A lake's wall opened, with another lake right below.
    ("lake-opened", |s| {
        s.basin(c::DARK_GREY, ([0, -12, 8], [10, 4, 10]));
        s.lake(([0, -12, 8], [10, 3, 10]));
        s.fill(c::TAN, ([0, -12, 0], [10, 11, 8]));
        s.fill(c::DARK_GREY, ([0, -1, 0], [10, 1, 8]));
        for at in [([-1, -1, -1], [1, 5, 9]), ([10, -1, -1], [1, 5, 9])] {
            s.fill(c::DARK_GREY, at);
        }
        s.fill(c::DARK_GREY, ([0, -1, -1], [10, 5, 1]));
        for at in [([0, 0, 7], [3, 4, 1]), ([7, 0, 7], [3, 4, 1])] {
            s.fill(c::DARK_GREY, at);
        }
        s.lake(([0, 0, 0], [10, 3, 7]));
        s.lake(([3, 0, 7], [4, 3, 1]));
    }),
    // Loose things in a stream and in the pool it ends in.
    ("floats", |s| {
        s.head([0, 0, -2], 6);
        for k in 0..6 {
            s.fill(c::TAN, ([0, -1 - k, 4 * k], [6, 1, 4]));
            for x in [-1, 6] {
                s.fill(c::DARK_TAN, ([x, -1 - k, 4 * k], [1, 6, 4]));
            }
        }
        s.basin(c::DARK_GREY, ([-3, -16, 25], [12, 9, 12]));
        s.water(([-3, -16, 25], [12, 6, 12]));
        for (name, colour, at) in [
            ("plate_2x2", c::RED, [2, 4, 2]),
            ("plate_4x4", c::YELLOW, [0, -6, 27]),
            ("round_brick_2x2", c::BLUE, [5, -6, 30]),
            ("brick_2x4", c::WHITE, [0, -6, 33]),
        ] {
            s.loose(name, colour, at);
        }
    }),
    // A hall with no daylight, lit by what glows: a fall into a pool.
    ("dark-hall", |s| {
        s.basin(c::DARK_GREY, ([0, 0, 0], [20, 30, 24]));
        s.fill(c::DARK_GREY, ([-1, 30, -1], [22, 1, 26]));
        s.water(([0, 0, 0], [20, 5, 24]));
        s.fill(c::DARK_GREY, ([7, 18, 0], [6, 1, 4]));
        for x in 7..13 {
            s.spring([x, 19, 0]);
        }
        s.fill(c::MAGMA, ([2, 14, 0], [1, 3, 1]));
        s.fill(c::MAGMA, ([18, 8, 23], [1, 3, 1]));
        s.drain([19, 5, 0]);
    }),
    ("drains-dry", |s| {
        s.fill(c::TAN, ([-4, -1, -4], [10, 1, 10]));
        (0..4).for_each(|i| s.drain([i, 0, 0]));
    }),
];

/// Any bricks anyhow, with a spring on top.
fn heap(s: &mut Site, seed: u64) {
    heap_of(s, seed, true);
}

pub(super) fn heap_of(s: &mut Site, seed: u64, spring: bool) {
    const NAMES: [&str; 22] = [
        "brick_2x2",
        "plate_2x2",
        "slope_2x2",
        "slope_33_2x3",
        "slope_18_2x4",
        "slope_curved_2x4",
        "slope_curved_2x2",
        "round_brick_2x2",
        "cone_2x2",
        "dome_2x2",
        "slope_corner_2x2",
        "slope_corner_inner_2x2",
        "brick_1x1",
        "plate_4x4",
        "round_brick_1x1",
        "tile_2x2",
        "slope_65_2x2x2",
        "slope_small_1x1",
        "dish_4x4",
        "arch_1x4",
        "brick_2x4",
        "plate_1x1",
    ];
    let mut n = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut dice = |of: i64| {
        n = n
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        (n >> 33) as i64 % of
    };
    s.fill(c::TAN, ([-8, -1, -8], [18, 1, 18]));
    for _ in 0..260 {
        let (x, z) = (dice(12) - 6, dice(12) - 6);
        let far = (x.abs()).max(z.abs());
        let name = NAMES[dice(NAMES.len() as i64) as usize];
        let colour = [c::RED, c::YELLOW, c::BLUE, c::LIME, c::WHITE][dice(5) as usize];
        s.put(name, colour, dice(4) as u8, [x, dice(1 + 3 * (7 - far)), z]);
    }
    if spring {
        s.fill(c::DARK_GREY, ([0, 24, 0], [1, 1, 1]));
        s.spring([0, 25, 0]);
    }
}

/// Save a world of them all, and list them (`BRICKSTEAD_DEMO`: where).
#[test]
#[ignore = "a world to look at (tools/wet.py)"]
fn wet_scenes() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let dir = root.join("wet");
    let _ = std::fs::remove_dir_all(&dir);
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let spawn = server.spawn().floor().as_i64vec3();
    let first = I64Vec3::new(
        spawn.x / 10 * 10,
        (spawn.y + HIGH) / 4 * 4,
        spawn.z / 10 * 10,
    );
    let mut list = String::new();
    for (k, (name, build)) in SCENES.iter().enumerate() {
        let k = k as i64;
        let at = first + I64Vec3::new(k % ROW * APART, 0, k / ROW * APART);
        let mut site = Site::new(&mut server, at);
        build(&mut site);
        let (lo, hi) = (site.lo.as_dvec3(), site.hi.as_dvec3());
        let (mid, r) = ((lo + hi) / 2.0, (hi - lo).length() / 2.0);
        list += &format!("{name} {} {} {} {r:.0}\n", mid.x, mid.y, mid.z);
    }
    server.save();
    std::fs::write(dir.join("world.txt"), "name=Wet\nseed=1\n").unwrap();
    std::fs::write(root.join("scenes.txt"), list).unwrap();
}

/// All the water there is in a box, by cell.
pub(super) fn held_in(server: &Server, lo: I64Vec3, hi: I64Vec3) -> HashMap<(i64, i64, i64), i64> {
    use brickstead_common::water::CELL;
    let q = brickstead_common::water::Q;
    let mut out = HashMap::new();
    for x in lo.x.div_euclid(10)..hi.x.div_euclid(10) {
        for z in lo.z.div_euclid(10)..hi.z.div_euclid(10) {
            for (a, b, ..) in server.world.water_spans(x, z, lo.y * q, hi.y * q) {
                for y in a.div_euclid(CELL)..=(b - 1).div_euclid(CELL) {
                    let much = b.min((y + 1) * CELL) - a.max(y * CELL);
                    *out.entry((x, y, z)).or_insert(0) += much;
                }
            }
        }
    }
    out
}

/// Water let into any heap of any bricks in a tight box: none is lost or made
/// while it runs, none gets out or into a brick, none rises over where it was
/// let in, and it comes to rest.
#[test]
fn water_in_any_heap_of_bricks_stays_as_much_and_inside() {
    let mut told = Vec::new();
    for seed in 0..12 {
        let mut server = Server::new(1, None);
        let at = I64Vec3::new(40 * seed, 4000 + 4 * seed, 30 * seed);
        let _a = join(&mut server, at.as_dvec3());
        let mut site = Site::new(&mut server, at);
        site.walls(c::DARK_GREY, ([-8, 0, -8], [18, 42, 18]));
        heap_of(&mut site, seed as u64, false);
        for (x, z) in [(-7, -7), (6, 6), (-7, 6)] {
            site.water(([x, 30, z], [3, 6, 3]));
        }
        let (lo, hi) = (site.world([-14, -10, -14]), site.world([16, 60, 16]));
        let whole = |s: &Server| held_in(s, lo, hi).values().sum::<i64>();
        let begun = whole(&server);
        let mut quiet = 0;
        for t in 0..1500 {
            let sent = server.flow.sent;
            server.flow();
            // (What's left as a film dries after two seconds.)
            if t < 55 && whole(&server) != begun {
                told.push(format!("{seed}: {begun} became {} by {t}", whole(&server)));
                break;
            }
            quiet = if server.flow.sent == sent {
                quiet + 1
            } else {
                0
            };
        }
        for ((x, y, z), _) in held_in(&server, lo, hi) {
            let own = ((x - at.x / 10), (y - at.y / 4), (z - at.z / 10));
            let inside = (-8..10).contains(&own.0) && (-8..10).contains(&own.2);
            if !inside || own.1 < 0 || own.1 > 38 {
                told.push(format!("{seed}: some at {own:?}"));
                break;
            }
            let mut solid = Default::default();
            if server.blocked(&mut solid, (x, y, z)) {
                told.push(format!("{seed}: in a brick at {own:?}"));
                break;
            }
        }
        if quiet < 30 {
            told.push(format!("{seed}: still runs, {quiet}"));
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// Where the land's own water could run out as it's made, if something stirred
/// it: a cell of it, and the one beside or under it that's open and dry.
fn leaks(server: &Server, lo: I64Vec3, hi: I64Vec3) -> Vec<[(i64, i64, i64); 2]> {
    use brickstead_common::water::CELL;
    let mut solid = Default::default();
    let mut out = Vec::new();
    for &c in held_in(server, lo, hi).keys() {
        let (a, natural, fluid) = server.held(c);
        let under = (c.0, c.1 - 1, c.2);
        if !natural || fluid != Fluid::Water {
            continue;
        }
        if server.held(under).0 < CELL && !server.blocked(&mut solid, under) {
            out.push([c, under]);
            continue;
        }
        for (dx, dz) in crate::flow::BESIDE {
            let to = (c.0 + dx, c.1, c.2 + dz);
            let (h, ..) = server.held(to);
            let (b, sea, _) = server.held((to.0, to.1 - 1, to.2));
            let sinks = h == 0 && b >= CELL && sea;
            if h + 1 < a && !sinks && !server.blocked(&mut solid, to) {
                out.push([c, to]);
            }
        }
    }
    out.sort_unstable();
    out
}

/// The land's own water coming down a step stays as it was made, whoever stirs
/// it, and nothing runs out there. Into what's dug beside it, it runs.
#[test]
fn a_brook_keeps_to_its_steps_but_fills_what_is_dug() {
    use brickstead_common::water::{CELL, Q};
    // How many plates down, whether it's dug beside it, and whether the upper water
    // goes all the way down, as in the land's falls.
    let steps = [(1, false), (2, false), (8, false), (14, false), (8, true)];
    let all = (steps.into_iter().map(|(drop, dug)| (drop, dug, false))).chain([(40, false, true)]);
    for (drop, dug, tall) in all {
        let mut server = Server::new(1, None);
        let at = I64Vec3::new(0, 4000, 0);
        let _a = join(&mut server, at.as_dvec3());
        let mut site = Site::new(&mut server, at);
        let bed = if tall { 1 } else { drop + 1 };
        site.fill(c::DARK_GREY, ([0, -drop - 1, 0], [4, bed, 4]));
        site.fill(c::DARK_GREY, ([4, -drop - 1, 0], [4, 1, 4]));
        // (Walls all round, but for what's dug on the upper one's other side.)
        for z in [-1, 4] {
            site.fill(c::TAN, ([-6, -drop - 1, z], [15, drop + 4, 1]));
        }
        site.fill(c::TAN, ([8, -drop - 1, 0], [1, drop + 4, 4]));
        site.fill(c::TAN, ([-6, -drop - 1, 0], [1, drop + 4, 4]));
        site.fill(c::TAN, ([-5, -drop - 1, 0], [5, 1, 4]));
        if !dug {
            site.fill(c::TAN, ([-1, -drop, 0], [1, drop + 3, 4]));
        }
        for (x, z) in (0..8).flat_map(|x| (0..4).map(move |z| (x, z))) {
            let y = (at.y / 4 - if x < 4 { 0 } else { drop }) * CELL;
            let low = y - if tall && x < 4 { drop * CELL } else { 0 };
            (server.world).set_water(x, z, low, y + CELL, &[(low, y + CELL, true)]);
        }
        let all = WorldBox {
            min: at + I64Vec3::new(-60, -4 * drop - 8, -10),
            max: at + I64Vec3::new(90, 20, 50),
        };
        server.stir(all);
        (0..600).for_each(|_| server.tick());
        let loose = |from: i64, to: i64| {
            (from..to)
                .flat_map(|x| (0..4).map(move |z| (x, z)))
                .flat_map(|(x, z)| server.world.water_spans(x, z, all.min.y * Q, all.max.y * Q))
                .filter(|s| !s.2)
                .map(|s| s.1 - s.0)
                .sum::<i64>()
        };
        assert_eq!(loose(0, 8), 0, "{drop} plates down, dug: {dug}");
        // (Up to the brook's own height.)
        let pit = loose(-5, 0);
        let full = 5 * 4 * (drop - 1) * CELL;
        assert!(if dug { pit >= full } else { pit == 0 }, "{pit} of {full}");
    }
}

/// A lake let out at the top of a cliff pours down it, into the land's own water
/// at its foot.
#[test]
fn a_lake_let_out_over_a_cliff_falls_into_the_sea() {
    use brickstead_common::water::{CELL, Q};
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 4000, 0);
    let _a = join(&mut server, at.as_dvec3());
    let mut site = Site::new(&mut server, at);
    site.fill(c::DARK_GREY, ([0, -41, 0], [4, 41, 4]));
    site.fill(c::DARK_GREY, ([4, -41, 0], [4, 1, 4]));
    for x in 0..8 {
        for z in 0..4 {
            let y = (at.y / 4 - if x < 4 { 0 } else { 40 }) * CELL;
            (server.world).set_water(x, z, y, y + CELL, &[(y, y + CELL, true)]);
        }
    }
    let all = WorldBox {
        min: at + I64Vec3::new(0, -160, 0),
        max: at + I64Vec3::new(80, 20, 40),
    };
    server.stir(all);
    (0..300).for_each(|_| server.tick());
    let falls = (0..4).any(|z| {
        let spans = (server.world).water_spans(4, z, (at.y - 120) * Q, (at.y - 40) * Q);
        spans.iter().any(|s| !s.2)
    });
    assert!(falls);
}

/// What a player does in a brook: a plate put down in the first of `wet` that
/// lies on its bed, and taken up again. Returns where, if there's such a one.
fn plate_in(server: &mut Server, a: &mut ClientEnd, wet: &[Cell]) -> Option<Cell> {
    let mut solid = Default::default();
    let on_bed = |c: &&Cell| server.blocked(&mut solid, (c.0, c.1 - 1, c.2));
    let &(x, y, z) = wet.iter().find(on_bed)?;
    let brick = WireBrick::new(&Brick {
        kind: BrickKind {
            shape: server.reg.by_name("plate_1x1")?,
            colour: c::RED,
        },
        pos: I64Vec3::new(x * 10, y * 4, z * 10),
        orient: Orientation::IDENTITY,
        flags: BrickFlags::default(),
        state: 0,
    });
    for (k, op) in [EditOp::Place(brick), EditOp::Remove(brick)]
        .into_iter()
        .enumerate()
    {
        a.send(ClientMsg::Edit(k as u32, op)).unwrap();
        (0..5).for_each(|_| server.tick());
        let there = server.blocked(&mut Default::default(), (x, y, z));
        assert_eq!(there, k == 0, "the edit wasn't taken");
    }
    Some((x, y, z))
}

/// What the land's own water does when somebody builds by it: one plate put
/// down and taken up again in every place of `wet_places` (`BRICKSTEAD_DEMO`).
#[test]
#[ignore = "a survey (reads places.txt)"]
fn what_the_lands_water_does_after_one_plate() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let list = std::fs::read_to_string(root.join("places.txt")).unwrap();
    for line in list.lines().filter(|l| l.contains("river")) {
        let v: Vec<f64> = (line.split(' ').skip(1))
            .map(|v| v.parse().unwrap())
            .collect();
        let at = DVec3::new(v[0], v[1], v[2]);
        let mut server = Server::new(v[4] as u64, None);
        let mut a = join(&mut server, at);
        let (yaw, pitch) = (v[5].to_radians(), v[6].to_radians());
        let way = DVec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let mid = (at + way * 100.0).as_i64vec3();
        let (lo, hi) = (mid - 320, mid + 320);
        server.load_around(WorldBox {
            min: lo - 640,
            max: hi + 640,
        });
        (0..30).for_each(|_| server.tick());
        let before = held_in(&server, lo, hi);
        // (The nearest first, as that's where somebody builds.)
        let mut wet: Vec<Cell> = before.keys().copied().collect();
        wet.sort_by_key(|&(x, y, z)| {
            let d = I64Vec3::new(x * 10, y * 4, z * 10) - mid;
            (d.length_squared(), x, y, z)
        });
        let put = plate_in(&mut server, &mut a, &wet);
        let mut sent = 0;
        for t in 0..900 {
            let was = server.flow.sent;
            server.tick();
            sent += if t >= 600 { server.flow.sent - was } else { 0 };
        }
        let after = held_in(&server, lo, hi);
        let new = after.keys().filter(|c| !before.contains_key(c)).count();
        let name = line.split(' ').next().unwrap();
        println!(
            "{name}: {} cells, put at {put:?}, {new} new, sent late {sent}",
            before.len()
        );
        // Where it ran out from the land's own, and how far down it goes there.
        let mut solid = Default::default();
        let mut out: Vec<Cell> = after.keys().copied().collect();
        out.retain(|c| !before.contains_key(c));
        // (The highest first.)
        out.sort_unstable_by_key(|c| (-c.1, c.0, c.2));
        let mut told = 0;
        for &(x, y, z) in &out {
            let from = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .map(|(dx, dz)| (x + dx, y, z + dz))
                .into_iter()
                .find(|c| before.contains_key(c));
            let Some(from) = from.filter(|_| told < 6) else {
                continue;
            };
            told += 1;
            let down = (1..200).find(|d| {
                before.contains_key(&(x, y - d, z)) || server.blocked(&mut solid, (x, y - d, z))
            });
            let onto = down.is_some_and(|d| before.contains_key(&(x, y - d, z)));
            println!(
                "  from {from:?} to {:?}: {down:?} down, onto water: {onto}",
                (x, y, z)
            );
        }
    }
}

/// What the land's own water does when something stirs it: how much of it runs
/// off, in all the places of `wet_places` (`BRICKSTEAD_DEMO`).
#[test]
#[ignore = "a survey (reads places.txt)"]
fn what_the_lands_water_does_when_stirred() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let list = std::fs::read_to_string(root.join("places.txt")).unwrap();
    let all: Vec<(String, Vec<f64>)> = (list.lines())
        .map(|l| {
            let mut w = l.split(' ');
            let name = w.next().unwrap().to_string();
            (name, w.map(|v| v.parse().unwrap()).collect())
        })
        .collect();
    let survey = |(name, v): &(String, Vec<f64>)| {
        let at = DVec3::new(v[0], v[1], v[2]);
        let (yaw, pitch) = (v[5].to_radians(), v[6].to_radians());
        let way = DVec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let mid = (at + way * 100.0).as_i64vec3();
        let mut server = Server::new(v[4] as u64, None);
        let _a = join(&mut server, at);
        let (lo, hi) = (mid - 320, mid + 320);
        server.load_around(WorldBox {
            min: lo - 640,
            max: hi + 640,
        });
        server.flow();
        let before = held_in(&server, lo, hi);
        let leaks = leaks(&server, lo, hi);
        for &c in before.keys() {
            server.flow.wake(c);
        }
        let (mut worst, mut sent) = (0.0f64, 0);
        for t in 0..600 {
            let (began, was) = (std::time::Instant::now(), server.flow.sent);
            server.flow();
            worst = worst.max(began.elapsed().as_secs_f64() * 1e3);
            sent += if t >= 400 { server.flow.sent - was } else { 0 };
        }
        let after = held_in(&server, lo, hi);
        let new: Vec<_> = after.keys().filter(|c| !before.contains_key(c)).collect();
        let gone = before.keys().filter(|c| !after.contains_key(c)).count();
        let at = new
            .iter()
            .max_by_key(|c| c.1)
            .map(|c| (c.0 * 10, c.1 * 4, c.2 * 10));
        format!(
            "{name}: {} cells, {} leaks as {:?}, {} new (the highest at {at:?}), {gone} gone, worst {worst:.1} ms, sent late {sent}",
            before.len(),
            leaks.len(),
            leaks.iter().take(3).collect::<Vec<_>>(),
            new.len(),
        )
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some(one) =
                    all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    println!("{}", survey(one));
                }
            });
        }
    });
}
