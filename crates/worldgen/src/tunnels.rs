//! Tunnels (§10): where a road's way goes through a hill.
//!
//! A road's height follows the land. Where that would take it up and over
//! a hill (or cut deep into one) and a nearly level line from one side to
//! the other stays well under the ground, the road takes that line, and
//! the ground over it is left as it was: `roads::adjust` doesn't see the
//! road there. The way through is a hollow like a mine's
//! (`underground::hollows`), in rings four studs long that each keep one
//! height, lined with walls, a ceiling and a kerb either side, with a
//! built front at each end.
//!
//! No sun gets into a hill, so its lamps are fed from outside (§5.2): a
//! line of copper bricks runs along its ceiling over them from one front
//! to the other, and each front has enough for half of them, batteries in
//! its brow and solar panels on a roof over the road.
//!
//! Caves and mines that would run into one aren't there, nor are tunnels
//! that would run into a river, a sinkhole or another road.

use glam::{I64Vec3, IVec3};

use super::features::{Build, FILL};
use super::roads::Class;
use super::structures::column_top;
use super::underground::Hollow;
use super::{COURSE, PLATE, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::Colour;

/// A ring's length: tunnels are laid on a grid of them fixed in the world.
pub(super) const RING: i64 = 4 * STUD;
/// The steepest it runs: a plate to a ring.
const GENTLE: f64 = PLATE as f64 / RING as f64;
/// Its ceiling: a course of bricks and a layer of plates over them.
const LINING: i64 = COURSE + PLATE;
/// At least this much ground lies over that.
const COVER: i64 = COURSE;
/// Tunnels are this long, in units.
const SHORTEST: i64 = 320;
const LONGEST: i64 = 7200;
/// The furthest a cutting runs up to a tunnel's front.
const CUTTING: i64 = 1000;
/// What a tunnel costs, in units of climbing it has to save: this, and
/// this share of its length.
const COST: f64 = 90.0;
const COST_EACH: f64 = 0.05;
/// How deep a front is, and how far its wings reach past the lining, in
/// studs.
const DEEP: i64 = 2;
const WING: i64 = 4;
/// The front's top over the way through, in courses.
const BROW: i64 = 3;
/// A unit of cutting this deep and long is as bad as one of climbing.
const CUT: f64 = 800.0;
/// Lamps hang this many rings apart.
const LAMPS: i64 = 4;
/// How many lamps a solar panel (3 × 3) keeps going, day and night, and a
/// battery (2 × 2) through the night, with some to spare.
const PER_PANEL: f64 = 2.0;
const PER_BATTERY: f64 = 5.0;

/// How high a tunnel is inside, from the road to the ceiling.
fn clearance(class: Class) -> i64 {
    COURSE
        * match class {
            Class::Freeway | Class::Rail => 11,
            Class::Road => 10,
            Class::Lane => 8,
        }
}

/// How far over the road the ground must be for a tunnel to fit under it.
pub(super) fn needed(class: Class) -> i64 {
    clearance(class) + LINING + COVER
}

/// A tunnel, along x or z.
#[derive(Clone, Debug)]
pub struct Tunnel {
    class: Class,
    pub(super) along_x: bool,
    /// The fixed coordinate of the road's middle line, and the range along
    /// the other, whole rings.
    pub(super) at: i64,
    pub(super) t0: i64,
    pub(super) t1: i64,
    /// The range along the road.
    pub(super) s0: i64,
    pub(super) s1: i64,
    /// Each ring's floor, from `t0` on.
    pub(super) floors: Vec<i64>,
}

/// A stretch of a road's samples that goes straight from one height to
/// another, and those of them that are under the ground.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bore {
    /// From and to where the road leaves its own height.
    from: usize,
    to: usize,
    pub(super) first: usize,
    pub(super) last: usize,
}

impl Bore {
    pub(super) fn covers(&self, k: usize) -> bool {
        (self.first..=self.last).contains(&k)
    }
}

/// Where a road at `heights` (every `step` units) would better go through
/// the `land` than over it: the stretches to bore, whose heights are
/// changed to go straight. `free` says which samples may be in a tunnel,
/// and `deep(k, h)` whether the ground round sample `k` really covers a
/// lining up to `h` (asked only of the likeliest, as it's slow).
pub(super) fn bore(
    land: &[i64],
    heights: &mut [i64],
    step: i64,
    class: Class,
    free: &[bool],
    mut deep: impl FnMut(usize, i64) -> bool,
) -> Vec<Bore> {
    let n = heights.len();
    let need = needed(class);
    // Ground no tunnel fits under, however it looks.
    let mut barred: Vec<bool> = free.iter().map(|&f| !f).collect();
    let mut taken = vec![false; n];
    let mut out: Vec<Bore> = Vec::new();
    let (shortest, longest) = ((SHORTEST / step) as usize, (LONGEST / step) as usize);
    let cutting = (CUTTING / step) as usize;
    // (Each round finds one or bars some ground, but not for ever.)
    for _ in 0..40 {
        // How much climbing, and cutting, there's been up to each sample.
        let mut spent = vec![0.0; n];
        for k in 1..n {
            let cut = (land[k] - heights[k]).max(0) as f64;
            spent[k] =
                spent[k - 1] + (heights[k] - heights[k - 1]).abs() as f64 + cut * step as f64 / CUT;
        }
        let mut best: Option<(f64, Bore)> = None;
        for from in 0..n {
            // (Nor can any from here be better than all it could save.)
            let end = (from + longest + 2 * cutting).min(n) - 1;
            let most = spent[end] - spent[from] - COST;
            if taken[from] || most <= best.map_or(0.0, |(g, _)| g) {
                continue;
            }
            for to in from + shortest..=end {
                if taken[to] {
                    break;
                }
                let (a, b) = (heights[from], heights[to]);
                let run = (to - from) as f64;
                if (b - a).abs() as f64 > GENTLE * run * step as f64 {
                    continue;
                }
                let gain = spent[to]
                    - spent[from]
                    - (b - a).abs() as f64
                    - COST
                    - COST_EACH * run * step as f64;
                if gain <= best.map_or(0.0, |(g, _)| g) {
                    continue;
                }
                let line = |k: usize| line(a, b, from, to, k);
                let under = |k: usize| !barred[k] && land[k] >= line(k) + need;
                // A short cutting, then under the ground all the way, and
                // a short cutting out.
                let Some(first) = (from + 1..=from + cutting).find(|&k| k < to && under(k)) else {
                    continue;
                };
                let Some(last) = (to.saturating_sub(cutting)..to)
                    .rev()
                    .find(|&k| k > first && under(k))
                else {
                    continue;
                };
                if last - first < shortest || last - first > longest {
                    continue;
                }
                if !(first..=last).all(under) {
                    continue;
                }
                // (The way up to it isn't on a high bank.)
                let level = |k: usize| land[k] > line(k) - 4 * COURSE;
                if !(from..first).chain(last + 1..=to).all(level) {
                    continue;
                }
                let cut = (from..first)
                    .chain(last + 1..=to)
                    .map(|k| (land[k] - line(k)).max(0))
                    .sum::<i64>();
                let gain = gain - (cut * step) as f64 / CUT;
                if gain <= best.map_or(0.0, |(g, _)| g) {
                    continue;
                }
                best = Some((
                    gain,
                    Bore {
                        from,
                        to,
                        first,
                        last,
                    },
                ));
            }
        }
        let Some((_, b)) = best else {
            break;
        };
        let (h0, h1) = (heights[b.from], heights[b.to]);
        let mut sound = true;
        for (k, bar) in barred.iter_mut().enumerate().take(b.last + 1).skip(b.first) {
            if !deep(k, line(h0, h1, b.from, b.to, k) + need - COVER) {
                *bar = true;
                sound = false;
            }
        }
        if !sound {
            continue;
        }
        for k in b.from..=b.to {
            heights[k] = line(h0, h1, b.from, b.to, k);
            taken[k] = true;
        }
        out.push(b);
    }
    out
}

/// The height at `k` of the line from `a` at `from` to `b` at `to`.
fn line(a: i64, b: i64, from: usize, to: usize, k: usize) -> i64 {
    a + (b - a) * (k - from) as i64 / (to - from) as i64
}

impl Tunnel {
    /// The tunnel through samples of a road from `t0` to `t1` along its
    /// line at `at`, if any whole rings are; `place(t)` is how far along
    /// the road that is, and `height(s)` how high the road is there.
    pub(super) fn new(
        class: Class,
        (along_x, at): (bool, i64),
        (t0, t1): (i64, i64),
        place: impl Fn(i64) -> i64,
        height: impl Fn(i64) -> i64,
    ) -> Option<Self> {
        let t0 = (t0 + RING - 1).div_euclid(RING) * RING;
        let t1 = t1.div_euclid(RING) * RING;
        if t1 - t0 < SHORTEST / 2 {
            return None;
        }
        let floors = (t0..t1)
            .step_by(RING as usize)
            .map(|t| height(place(t + RING / 2)))
            .collect();
        let (a, b) = (place(t0), place(t1));
        Some(Self {
            class,
            along_x,
            at,
            t0,
            t1,
            s0: a.min(b),
            s1: a.max(b),
            floors,
        })
    }

    /// Whether `s` units along the road is in it.
    pub(super) fn contains(&self, s: i64) -> bool {
        s > self.s0 && s < self.s1
    }

    fn half(&self) -> i64 {
        self.class.width() * STUD / 2
    }

    /// The top of its lining over a floor.
    fn top(&self, floor: i64) -> i64 {
        floor + clearance(self.class) + LINING
    }

    /// The floor of the ring at `t`, or of the nearest.
    fn floor(&self, t: i64) -> i64 {
        let k = (t - self.t0).div_euclid(RING);
        self.floors[k.clamp(0, self.floors.len() as i64 - 1) as usize]
    }

    /// A box from `t.0` to `t.1` along it, `out` units either side of its
    /// middle: (x0, x1), (z0, z1).
    fn area(&self, t: (i64, i64), out: i64) -> ((i64, i64), (i64, i64)) {
        let p = (self.at - out, self.at + out);
        if self.along_x { (t, p) } else { (p, t) }
    }

    /// How many studs across it its lamps' middles start.
    fn rows(&self) -> &'static [i64] {
        match self.class {
            Class::Freeway | Class::Rail => &[2, 8],
            Class::Road => &[3],
            Class::Lane => &[1],
        }
    }

    /// Whether lamps hang in the ring at `t`.
    fn lit(t: i64) -> bool {
        t.div_euclid(RING).rem_euclid(LAMPS) == 0
    }

    /// How many lamps each front has to feed: half of them.
    fn load(&self) -> f64 {
        let rings = (self.t0..self.t1).step_by(RING as usize);
        let lit = rings.filter(|&t| Self::lit(t)).count();
        (lit * self.rows().len()) as f64 / 2.0
    }

    /// Solar panels side by side on a front's roof, and one behind the
    /// other.
    fn panels(&self) -> (i64, i64) {
        let across = (self.class.width() + 4) / 3;
        let n = (self.load() / PER_PANEL).ceil() as i64;
        (across, (n + across - 1).div_euclid(across).max(1))
    }

    /// How far a front and its roof reach out from the way in.
    pub(super) fn porch(&self) -> i64 {
        (3 * self.panels().1).max(DEEP) * STUD
    }

    /// All the ground it and its fronts take, and `more` round it.
    pub(super) fn ground(&self, more: i64) -> ((i64, i64), (i64, i64)) {
        let end = self.porch() + more;
        self.area(
            (self.t0 - end, self.t1 + end),
            self.half() + (2 + WING) * STUD + more,
        )
    }

    /// Whether what stands on the ground keeps clear of it in an area: by
    /// its fronts, but not over its middle.
    pub(super) fn bars(&self, x: (i64, i64), z: (i64, i64)) -> bool {
        let out = self.half() + (2 + WING) * STUD;
        let deep = self.porch();
        [
            (self.t0 - deep, self.t0 + STUD),
            (self.t1 - STUD, self.t1 + deep),
        ]
        .into_iter()
        .any(|t| meet(self.area(t, out), (x, z)))
    }

    /// Whether the stretch `t` along it is all under the ground, away from
    /// its fronts.
    pub(super) fn buries(&self, t: (i64, i64)) -> bool {
        t.0 >= self.t0 + STUD && t.1 <= self.t1 - STUD
    }

    /// Whether a road (its middle at (x, z), `half` wide, `h` high) with
    /// its banks comes too near it.
    pub(super) fn clashes(&self, (x, z): (i64, i64), half: i64, h: i64) -> bool {
        let (xs, zs) = self.ground(half + super::roads::BANK);
        if !(xs.0..xs.1).contains(&x) || !(zs.0..zs.1).contains(&z) {
            return false;
        }
        let t = if self.along_x { x } else { z };
        // High over it is fine, but not over its fronts.
        let near = half + super::roads::BANK;
        let over = t > self.t0 + near && t < self.t1 - near;
        !over || h < self.top(self.floor(t)) + PLATE + COVER + COURSE
    }

    /// The hollow of each ring that reaches into an area.
    pub(super) fn hollows(&self, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Hollow)) {
        if !meet(self.ground(0), (x, z)) {
            return;
        }
        let reach = if self.along_x { x } else { z };
        for t in self.rings(reach) {
            let floor = self.floor(t);
            f(self.room((t, t + RING), floor, self.top(floor)));
        }
    }

    /// Longer, rougher boxes round it, for keeping caves off it.
    pub(super) fn shells(&self) -> impl Iterator<Item = Hollow> {
        const LONG: i64 = 10;
        self.floors
            .chunks(LONG as usize)
            .enumerate()
            .map(|(k, floors)| {
                let t = self.t0 + k as i64 * LONG * RING;
                let (lo, hi) = (floors.iter().min(), floors.iter().max());
                let (lo, hi) = (lo.expect("some rings"), hi.expect("some rings"));
                self.room((t, t + floors.len() as i64 * RING), *lo, self.top(*hi))
            })
    }

    fn room(&self, t: (i64, i64), y0: i64, y1: i64) -> Hollow {
        let ((x0, x1), (z0, z1)) = self.area(t, self.half() + 2 * STUD);
        Hollow::room(
            I64Vec3::new(x0, y0, z0),
            I64Vec3::new(x1, y1, z1),
            true,
            None,
        )
    }

    /// The rings with any of `reach` in them.
    fn rings(&self, reach: (i64, i64)) -> impl Iterator<Item = i64> + use<> {
        let first = reach.0.div_euclid(RING) * RING;
        (first.max(self.t0)..reach.1.min(self.t1)).step_by(RING as usize)
    }

    /// Its walls', trimmings' and brows' colours.
    fn colours(&self) -> (Colour, Colour) {
        match self.class {
            Class::Lane => (colour::TAN, colour::DARK_TAN),
            _ => (colour::LIGHT_GREY, colour::DARK_GREY),
        }
    }

    /// Everything built of it whose ring's or front's corner is in an
    /// area; `mark(x, z)` is the road's colour at a point.
    pub(super) fn build(
        &self,
        wg: &WorldGen,
        b: &mut Build,
        x: (i64, i64),
        z: (i64, i64),
        mark: impl Fn(i64, i64) -> Colour,
    ) {
        let (xs, zs) = self.ground(2 * RING);
        if !meet((xs, zs), (x, z)) {
            return;
        }
        // (By the area's edge along it only: a ring is all or nothing.)
        let reach = if self.along_x { x } else { z };
        for t in self.rings((reach.0 - RING, reach.1)) {
            self.ring(b, t, &mark);
        }
        let porch = self.porch();
        for (t, from, out) in [
            (self.t0 - DEEP * STUD, self.t0 - porch, -1),
            (self.t1, self.t1, 1),
        ] {
            if from < reach.1 && from + porch > reach.0 {
                self.front(wg, b, t, out);
            }
        }
    }

    fn ring(&self, b: &mut Build, t: i64, mark: &impl Fn(i64, i64) -> Colour) {
        let w = self.class.width();
        let (wall, trim) = self.colours();
        let floor = self.floor(t);
        let (high, long) = (clearance(self.class), RING / STUD);
        let mut lay = Lay { of: self, b };
        // The road, or what rails are laid on, which need studs.
        let floored = match self.class {
            Class::Rail => "plate",
            _ => "tile",
        };
        for a in (0..w).step_by(4) {
            let mut colours = [[colour::ASPHALT; 4]; 4];
            for (i, row) in colours.iter_mut().enumerate() {
                for (j, c) in row.iter_mut().enumerate() {
                    let (x, z) = self.place(t + i as i64 * STUD, a + j as i64);
                    *c = mark(x + STUD / 2, z + STUD / 2);
                }
            }
            let mut kinds: Vec<Colour> = colours.iter().flatten().copied().collect();
            kinds.sort_by_key(|c| c.0);
            kinds.dedup();
            for c in kinds {
                lay.slab(floored, (t, a), floor, (4, 4), c, |i, j| {
                    colours[i as usize][j as usize] == c
                });
            }
        }
        // A kerb each side, and the walls, leaning in at the top.
        for (kerb, side, inward) in [(-1, -2, 1), (w, w + 1, -1)] {
            lay.slab("plate", (t, kerb), floor, (long, 1), trim, |_, _| true);
            let mut y = floor;
            while y + COURSE < floor + high {
                lay.slab("brick", (t, side), y, (long, 1), wall, |_, _| true);
                y += COURSE;
            }
            for k in [0, 2] {
                lay.lean((t + k * STUD, side), y, inward, wall);
            }
        }
        // The ceiling, in two layers that hold each other, with the copper
        // line in the lower one (from ring to ring its bricks touch, as
        // the floor never steps a whole course), and in some rings lamps
        // on that.
        let y = floor + high;
        let rows = self.rows();
        lay.slab("brick", (t, -2), y, (long, w + 4), wall, |_, j| {
            !rows.contains(&(j - 2))
        });
        let mut a = -2;
        while a < w + 2 {
            let wide = if a == -2 { 2 } else { 4.min(w + 2 - a) };
            lay.slab("plate", (t, a), y + COURSE, (long, wide), trim, |_, _| true);
            a += wide;
        }
        for &a in rows {
            lay.slab("brick", (t, a), y, (long, 1), colour::COPPER, |_, _| true);
            if Self::lit(t) {
                let under = y - PLATE;
                lay.slab("plate", (t, a), under, (long, 2), colour::LAMP, |_, _| true);
            }
        }
    }

    /// The front at `t`: a wall across the cutting with the way through in
    /// it, wings stepping down either side, and a lamp on each. A copper
    /// beam over the way joins the lines along the ceiling to batteries on
    /// it, and those to the solar panels on the roof.
    fn front(&self, wg: &WorldGen, b: &mut Build, t: i64, out: i64) {
        let w = self.class.width();
        let (wall, trim) = self.colours();
        // (The floor of the ring behind it.)
        let floor = self.floor(if out < 0 { self.t0 } else { self.t1 - 1 });
        let arch = floor + clearance(self.class);
        let top = arch + BROW * COURSE;
        let (a0, a1) = (-2 - WING, w + 2 + WING);
        let low = top - 3 * COURSE;
        let mut lay = Lay { of: self, b };
        let ground: Vec<[i64; DEEP as usize]> = (a0..a1)
            .map(|a| {
                std::array::from_fn(|i| {
                    let (x, z) = self.place(t + i as i64 * STUD, a);
                    column_top(wg, x, z)
                })
            })
            .collect();
        // What's on the beam, by pairs of studs from the wall's low side:
        // batteries from the middle out, the second course's middle kept
        // for copper up to the roof.
        let pairs = (w + 4) / 2;
        let middle = pairs / 2;
        let mut order: Vec<i64> = (0..pairs).collect();
        order.sort_by_key(|&k| (k - middle).abs());
        let n = (self.load() / PER_BATTERY).ceil().max(1.0) as usize;
        let second = order.iter().skip(1).map(|&k| (1, k));
        let batteries: Vec<(i64, i64)> = (order.iter().map(|&k| (0, k)))
            .chain(second)
            .take(n)
            .collect();
        let on_beam = |a: i64, y: i64| {
            let at = ((y - arch).div_euclid(COURSE) - 1, (a + 2).div_euclid(2));
            batteries.contains(&at) || at == (1, middle)
        };
        let deepest = ground.iter().flatten().min().copied().unwrap_or(floor);
        let mut y = floor - (floor - deepest + COURSE - 1).div_euclid(COURSE) * COURSE;
        let mut course = 0;
        while y < top {
            // Whether the wall's there: not in the way through, and not
            // over its wings.
            let there = |a: i64| {
                let way = (-1..w + 1).contains(&a) && y < arch;
                let lean = (a == -2 || a == w + 1) && y == arch - COURSE;
                let wing = a < -2 || a >= w + 2;
                !way && !lean && !(wing && y >= low) && !on_beam(a, y)
            };
            let c = if y >= arch && y < arch + COURSE {
                colour::COPPER
            } else {
                wall
            };
            // Joints over the middles of the pieces under them.
            let mut a = a0 - (course % 2) * 4;
            while a < a1 {
                let (from, to) = (a.max(a0), (a + 8).min(a1));
                let foot = |j: i64, i: i64| ground[(from + j - a0) as usize][i as usize];
                lay.slab("brick", (t, from), y, (DEEP, to - from), c, |i, j| {
                    there(from + j) && foot(j, i) <= y
                });
                // Down to ground that comes partway up the course.
                for k in 0..3 {
                    let p = y + k * PLATE;
                    lay.slab("plate", (t, from), p, (DEEP, to - from), c, |i, j| {
                        there(from + j) && foot(j, i) > y && foot(j, i) <= p
                    });
                }
                a += 8;
            }
            y += COURSE;
            course += 1;
        }
        lay.lean((t, -2), arch - COURSE, 1, wall);
        lay.lean((t, w + 1), arch - COURSE, -1, wall);
        // The batteries, their gauges out over the road.
        let facing = if self.along_x {
            IVec3::new(out as i32, 0, 0)
        } else {
            IVec3::new(0, 0, out as i32)
        };
        let yaw = (0..4)
            .find(|&y| Orientation::yaw(y).apply(IVec3::NEG_Z) == facing)
            .expect("a yaw faces each way");
        for (course, k) in batteries {
            let (x, z) = self.place(t, 2 * k - 2);
            let y = arch + (1 + course) * COURSE;
            lay.b.put("battery_2x2", x, y, z, yaw, colour::BLACK);
        }
        let up = 2 * middle - 2;
        let y = arch + 2 * COURSE;
        lay.slab("brick", (t, up), y, (DEEP, 2), colour::COPPER, |_, _| true);
        // The roof: plates out over the road, copper where that comes up,
        // under solar panels edge to edge.
        let (across, behind) = self.panels();
        let porch = self.porch();
        let from = if out < 0 { t + DEEP * STUD - porch } else { t };
        let size = (porch / STUD, w + 4);
        let copper = |i: i64, j: i64| {
            let at = from + i * STUD;
            (t..t + DEEP * STUD).contains(&at) && (up..up + 2).contains(&(j - 2))
        };
        lay.slab("plate", (from, -2), top, size, trim, |i, j| !copper(i, j));
        lay.slab("plate", (from, -2), top, size, colour::COPPER, copper);
        let side = (w + 4 - 3 * across) / 2 - 2;
        for k in 0..across * behind {
            let (x, z) = self.place(from + 3 * (k / across) * STUD, side + 3 * (k % across));
            let panel = "solar_panel_3x3";
            lay.b.put(panel, x, top + PLATE, z, 0, colour::DARK_BLUE);
        }
        // Posts under its far corners.
        if porch > 2 * DEEP * STUD {
            let far = if out < 0 { from } else { from + porch - STUD };
            for a in [-2, w + 1] {
                let (x, z) = self.place(far, a);
                let foot = column_top(wg, x, z);
                super::roads::column(lay.b, "1x1", x, (foot, top), z, wall);
            }
        }
        // Copings.
        for a in [a0, w + 2] {
            lay.slab("plate", (t, a), low, (DEEP, WING), trim, |_, _| true);
        }
        for (x, z) in self.lamps_of(t, out) {
            super::towns::solar_lamp(lay.b, x, low + PLATE, z);
        }
    }

    /// Where the lamps on the front at `t` stand.
    fn lamps_of(&self, t: i64, out: i64) -> [(i64, i64); 2] {
        // On the outer stud: their panels reach a stud round them.
        let t = if out < 0 { t } else { t + STUD };
        let w = self.class.width();
        [-4, w + 3].map(|a| self.place(t, a))
    }

    /// Where the lamps on its fronts shine.
    pub(super) fn lights(&self, mut f: impl FnMut(I64Vec3)) {
        for (t, out) in [(self.t0 - DEEP * STUD, -1), (self.t1, 1)] {
            let floor = self.floor(if out < 0 { self.t0 } else { self.t1 - 1 });
            let low = floor + clearance(self.class) + (BROW - 3) * COURSE;
            for (x, z) in self.lamps_of(t, out) {
                let y = low + PLATE + COURSE + COURSE / 2;
                f(I64Vec3::new(x + STUD / 2, y, z + STUD / 2));
            }
        }
    }

    /// The corner of the stud column at `t`, `a` studs across the road
    /// from its low side.
    fn place(&self, t: i64, a: i64) -> (i64, i64) {
        let p = self.at - self.half() + a * STUD;
        if self.along_x { (t, p) } else { (p, t) }
    }
}

/// Lays pieces of a tunnel by how far along and across it they are.
struct Lay<'a, 'b> {
    of: &'a Tunnel,
    b: &'a mut Build<'b>,
}

impl Lay<'_, '_> {
    /// Cover the studs (i along, j across) from (t, a) on that `there` says
    /// with pieces at `y`.
    fn slab(
        &mut self,
        kind: &str,
        (t, a): (i64, i64),
        y: i64,
        (long, wide): (i64, i64),
        c: Colour,
        there: impl Fn(i64, i64) -> bool,
    ) {
        let along_x = self.of.along_x;
        let (w, d) = if along_x { (long, wide) } else { (wide, long) };
        let mut mask: Vec<bool> = (0..w * d)
            .map(|k| {
                let (x, z) = (k % w, k / w);
                if along_x { there(x, z) } else { there(z, x) }
            })
            .collect();
        if !mask.contains(&true) {
            return;
        }
        let (x, z) = self.of.place(t, a);
        let sizes = if kind == "tile" {
            super::roads::TILES
        } else {
            FILL
        };
        self.b.cover((x, y, z), (w, d), &mut mask, (kind, sizes), c);
    }

    /// An upside-down slope two studs along, its foot at (t, a), leaning
    /// over the stud beside that (`inward` across).
    fn lean(&mut self, (t, a): (i64, i64), y: i64, inward: i64, c: Colour) {
        let to = if self.of.along_x {
            IVec3::new(0, 0, inward as i32)
        } else {
            IVec3::new(inward as i32, 0, 0)
        };
        let yaw = (0..4)
            .find(|&y| Orientation::yaw(y).apply(IVec3::Z) == to)
            .expect("a yaw faces each way");
        let (x, z) = self.of.place(t, a.min(a + inward));
        self.b.put("slope_inverted_2x2", x, y, z, yaw, c);
    }
}

type Area = ((i64, i64), (i64, i64));

fn meet(a: Area, b: Area) -> bool {
    a.0.0 < b.0.1 && a.0.1 > b.0.0 && a.1.0 < b.1.1 && a.1.1 > b.1.0
}

#[cfg(test)]
mod tests {
    use super::super::underground;
    use super::super::*;
    use super::*;
    use brickstead_common::lattice::WorldBox;
    use brickstead_common::power;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::shape::BrickKind;
    use brickstead_common::sunlight::{self, Point};
    use brickstead_common::world::{Brick, World};

    /// All the sections a tunnel and what's just outside it is in, laid
    /// together (failing if two pieces are in each other's way there), and
    /// what's built of it.
    fn dig(reg: &ShapeRegistry, wg: &WorldGen, t: &Tunnel) -> (World, Vec<Brick>) {
        let ((x0, x1), (z0, z1)) = t.ground(150);
        let (lo, hi) = (t.floors.iter().min(), t.floors.iter().max());
        let (y0, y1) = (lo.unwrap() - 30, t.top(*hi.unwrap()) + 60);
        let from = SectionPos::containing(I64Vec3::new(x0, y0, z0)).0;
        let to = SectionPos::containing(I64Vec3::new(x1, y1, z1)).0;
        let mut world = World::new();
        let mut built = Vec::new();
        let (xs, zs) = t.ground(0);
        for y in from.y - 1..=to.y {
            for z in from.z - 1..=to.z {
                for x in from.x - 1..=to.x {
                    let pos = SectionPos(IVec3::new(x, y, z));
                    let section = wg.generate(reg, pos);
                    for (_, b) in section.iter() {
                        let brick = Brick {
                            kind: b.kind,
                            pos: pos.origin() + b.pos.get().as_i64vec3(),
                            orient: b.orient,
                            flags: b.flags,
                            state: b.state,
                        };
                        let p = brick.pos;
                        let in_it = (xs.0..xs.1).contains(&p.x)
                            && (zs.0..zs.1).contains(&p.z)
                            && (y0..y1).contains(&p.y);
                        // (What clashes far under it is no matter of its.)
                        let laid = world.place(reg, brick).is_ok();
                        assert!(laid || !in_it, "{brick:?} is in the way of {t:?}");
                        if in_it && !b.flags.contains(BrickFlags::NATURAL) {
                            built.push(brick);
                        }
                    }
                }
            }
        }
        (world, built)
    }

    /// One tunnel of each class, not the longest, for each of some seeds.
    fn some(seed: u64) -> Vec<Tunnel> {
        let all = roads::tunnel_sample(seed, 14);
        assert!(all.len() > 5, "only {} tunnels", all.len());
        [Class::Freeway, Class::Road, Class::Lane]
            .into_iter()
            .filter_map(|c| {
                let of = all.iter().filter(|t| t.class == c && t.t1 - t.t0 < 2000);
                of.max_by_key(|t| t.t1 - t.t0).cloned()
            })
            .collect()
    }

    /// The way through is open from one end to the other as wide as the
    /// road and as high as it's meant to be, dry, and closed in all round;
    /// and all of it hangs together.
    #[test]
    fn tunnels_are_open_from_end_to_end() {
        let reg = ShapeRegistry::builtin();
        let (mut freeways, mut lamps) = (0, 0);
        for seed in [54, 1, 8] {
            let wg = WorldGen::new(seed, &reg);
            for t in some(seed) {
                let (world, built) = dig(&reg, &wg, &t);
                let w = t.class.width();
                freeways += (t.class == Class::Freeway) as usize;
                let filled = |at: i64, a: i64, y: i64| {
                    let (x, z) = t.place(at, a);
                    let min = I64Vec3::new(x + 4, y + 1, z + 4);
                    let max = min + I64Vec3::new(2, 2, 2);
                    let mut hit = false;
                    world.query(&reg, WorldBox { min, max }, |_, _| hit = true);
                    assert!(!world.wet_at(min.as_dvec3()), "wet at {min}");
                    hit
                };
                // Out into the open past each end, too.
                for at in (t.t0 - 100..t.t1 + 100).step_by(STUD as usize) {
                    let inside = (t.t0..t.t1).contains(&at);
                    let (floor, high) = (t.floor(at), clearance(t.class));
                    // (Outside it the road may already climb a little.)
                    let from = if inside { PLATE } else { 3 * COURSE };
                    for a in 0..w {
                        for y in (floor + from..floor + high - PLATE).step_by(PLATE as usize) {
                            assert!(!filled(at, a, y), "{seed}: shut at {at}, {a}, {y} of {t:?}");
                        }
                    }
                    if !inside {
                        continue;
                    }
                    for y in (floor..floor + high).step_by(PLATE as usize) {
                        let walls = filled(at, -2, y) && filled(at, w + 1, y);
                        assert!(walls, "{seed}: no wall at {at}, {y} of {t:?}");
                    }
                    for a in -2..w + 2 {
                        let shut = filled(at, a, floor) && filled(at, a, floor + high);
                        assert!(shut, "{seed}: no floor or ceiling at {at}, {a} of {t:?}");
                    }
                }
                let loose = brickstead_common::connect::unsupported(&reg, &world, &built);
                assert!(loose.is_empty(), "{} loose groups of {t:?}", loose.len());
                // (What keeps its lamps lit is tested below.)
                let lit = |b: &&Brick| b.kind.colour == colour::LAMP;
                lamps += built.iter().filter(lit).count();
            }
        }
        assert!(
            freeways > 0 && lamps > 40,
            "{freeways} freeways, {lamps} lamps"
        );
    }

    /// Every lamp in a tunnel is on one line with the batteries and panels
    /// on its fronts, which see the sky, and they keep them all lit day and
    /// night, in the longest too, with some charge left in the morning.
    #[test]
    fn tunnels_stay_lit_from_their_fronts() {
        let reg = ShapeRegistry::builtin();
        let roles = power::Roles::new(&reg);
        let (mut longest, mut most) = (0, 0);
        for seed in [54, 55] {
            let wg = WorldGen::new(seed, &reg);
            for t in roads::tunnel_sample(seed, 14) {
                longest = longest.max(t.t1 - t.t0);
                let (xs, zs) = t.ground(0);
                let mut world = World::new();
                for (pos, shape, orient, colour) in roads::pieces_in(&wg, xs, zs) {
                    let brick = Brick {
                        kind: BrickKind { shape, colour },
                        pos,
                        orient,
                        flags: BrickFlags::default(),
                        state: 0,
                    };
                    let laid = world.place(&reg, brick);
                    assert!(laid.is_ok(), "{seed}: {brick:?} is in the way of {t:?}");
                }
                let parts: Vec<power::Part> = (world.sections())
                    .flat_map(|(pos, s)| {
                        power::parts(&reg, &roles, pos.origin(), s.iter().map(|(_, b)| b))
                    })
                    .collect();
                // (Not the lamps along the road it's on.)
                let inside = |p: &power::Part| {
                    let at = if t.along_x { p.pos.x } else { p.pos.z };
                    p.role == power::Role::Lamp && (t.t0..t.t1).contains(&at)
                };
                let (of, nets) = power::networks(&parts, |_| true);
                let lamps: Vec<usize> = (0..parts.len()).filter(|&i| inside(&parts[i])).collect();
                most = most.max(lamps.len());
                let net = of[lamps[0]];
                assert!(lamps.iter().all(|&i| of[i] == net), "{seed}: cut: {t:?}");
                // As the server sees them.
                let mut points: Vec<Point> = (parts.iter().zip(&of))
                    .filter(|(p, n)| **n == net && matches!(p.role, power::Role::Panel(_)))
                    .flat_map(|(p, _)| sunlight::points(p))
                    .collect();
                let (a, b): (Vec<Point>, Vec<Point>) = points.drain(..).partition(|p| {
                    let at = if t.along_x { p.at.x } else { p.at.z };
                    at < (t.t0 + t.t1) / 2
                });
                assert_eq!(a.len(), b.len(), "as many at each end");
                for mut end in [a, b] {
                    wg.shade(&reg, &mut end, &Default::default());
                    let open = sunlight::open_share(&end);
                    assert_eq!(open, 1.0, "{seed}: panels in the shade at {t:?}");
                }
                let drawn = (0..parts.len())
                    .filter(|&i| of[i] == net && parts[i].role == power::Role::Lamp)
                    .count() as f32;
                let mut flow = power::Flow::new(&nets[net], nets[net].capacity / 2.0);
                let mut least = f32::MAX;
                for k in 0..3 * power::SLOTS {
                    let at = |k: usize| k as f64 / power::SLOTS as f64;
                    flow.advance(at(k), at(k + 1), drawn, power::sun);
                    if k > power::SLOTS {
                        assert!(flow.on, "{seed}: dark at {} in {t:?}", at(k));
                        least = least.min(flow.fill());
                    }
                }
                assert!(least > 0.05, "{seed}: down to {least} in {t:?}");
            }
        }
        eprintln!("the longest {longest}, the most lamps {most}");
        assert!(longest > 2000, "{longest}");
    }

    /// The hill over a tunnel is as it was, no cave or mine runs into one,
    /// and none is too steep or leads under water.
    #[test]
    fn tunnels_leave_the_hill_alone() {
        let reg = ShapeRegistry::builtin();
        for seed in [54, 1, 55, 4] {
            let wg = WorldGen::new(seed, &reg);
            for t in roads::tunnel_sample(seed, 14) {
                assert!(
                    t.floors
                        .windows(2)
                        .all(|w| (w[0] - w[1]).abs() <= 2 * PLATE),
                    "{t:?}"
                );
                for at in (t.t0 + STUD..t.t1 - STUD).step_by(70) {
                    let (x, z) = t.place(at, t.class.width() / 2);
                    let (xf, zf) = (x as f64, z as f64);
                    let land = biome::natural_height(seed, xf, zf).floor() as i64;
                    let h = wg.surface_height(x, z);
                    assert!(h == land || wg.river(x, z).is_some(), "{x}, {z} of {t:?}");
                    assert!(h >= t.top(t.floor(at)), "in the open at {x}, {z} of {t:?}");
                    assert!(roads::paving(seed, x, z).is_none());
                }
                let (xs, zs) = t.ground(0);
                let caves = underground::hollows(&wg, xs, zs);
                let shells: Vec<Hollow> = t.shells().collect();
                for c in caves.iter().filter(|c| !c.is_room()) {
                    let into = shells.iter().any(|s| c.meets(s, i64::MAX));
                    assert!(!into, "{seed}: a cave runs into {t:?}");
                }
            }
        }
    }

    /// Whatever area is asked about, the same pieces are there.
    #[test]
    fn tunnels_are_laid_alike_for_any_area() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(54, &reg);
        for t in some(54) {
            let (xs, zs) = t.ground(200);
            let key = |p: &super::super::features::Piece| (p.0.to_array(), p.1.0, p.3.0);
            let within = |p: &super::super::features::Piece, x: (i64, i64), z: (i64, i64)| {
                (x.0..x.1).contains(&p.0.x) && (z.0..z.1).contains(&p.0.z)
            };
            // (As sections do: from a little further out.)
            let out = |(a, b): (i64, i64)| (a - 160, b + 160);
            let mut whole: Vec<_> = roads::pieces_in(&wg, out(xs), out(zs))
                .iter()
                .filter(|p| within(p, xs, zs))
                .map(key)
                .collect();
            let mut parts = Vec::new();
            for x in (xs.0..xs.1).step_by(230) {
                for z in (zs.0..zs.1).step_by(170) {
                    let (x, z) = ((x, (x + 230).min(xs.1)), (z, (z + 170).min(zs.1)));
                    let pieces = roads::pieces_in(&wg, out(x), out(z));
                    parts.extend(pieces.iter().filter(|p| within(p, x, z)).map(key));
                }
            }
            whole.sort();
            parts.sort();
            assert_eq!(whole.len(), parts.len());
            assert!(whole == parts, "{t:?}");
        }
    }
}
