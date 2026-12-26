//! What pulling makes (docs/building.md §3): with the button that places held
//! down, the piece just put there goes on as a row, a stair, a wall, a floor
//! or the walls of a room, as far as one looks. And what a brush goes over:
//! one piece, or all that's joined and alike.
//!
//! All of it is worked out from the first piece and where one looks; who does
//! it is the server, as a job (`session/works.rs`).

use std::collections::{HashMap, HashSet};

use brickstead_common::connect;
use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::orientation::Orientation;
use brickstead_common::plan::turn;
use brickstead_common::power;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, ShapeId, ShapeRegistry};
use brickstead_common::world::{Brick, World};
use glam::{DVec3, I64Vec3, IVec3};

/// How the button that places builds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Way {
    /// Piece by piece, wherever one looks, for as long as it's held.
    One,
    #[default]
    Row,
    Stairs,
    Wall,
    Floor,
    Room,
    Paint,
    PaintAll,
    Swap,
    SwapAll,
}

impl Way {
    pub const ALL: [Self; 10] = [
        Self::One,
        Self::Row,
        Self::Stairs,
        Self::Wall,
        Self::Floor,
        Self::Room,
        Self::Paint,
        Self::PaintAll,
        Self::Swap,
        Self::SwapAll,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Way::One => "One by one",
            Way::Row => "Row",
            Way::Stairs => "Stairs",
            Way::Wall => "Wall",
            Way::Floor => "Floor",
            Way::Room => "Room",
            Way::Paint => "Paint",
            Way::PaintAll => "Paint all",
            Way::Swap => "Swap",
            Way::SwapAll => "Swap all",
        }
    }

    /// The same for a small button.
    pub fn short(self) -> &'static str {
        match self {
            Way::One => "Single",
            Way::PaintAll => "Paint+",
            Way::SwapAll => "Swap+",
            _ => self.name(),
        }
    }

    /// What it does, in a line under its name.
    pub fn told(self) -> &'static str {
        match self {
            Way::One => "Held, piece by piece",
            Way::Row => "Pull a line, any way",
            Way::Stairs => "Pull up or down",
            Way::Wall => "Pull it wide and high",
            Way::Floor => "Pull it flat",
            Way::Room => "Pull out four walls",
            Way::Paint => "What you go over",
            Way::PaintAll => "All alike joined to it",
            Way::Swap => "For the piece in hand",
            Way::SwapAll => "All alike joined to it",
        }
    }

    /// Whether it changes what's there.
    pub fn brushes(self) -> bool {
        use Way::*;
        matches!(self, Paint | PaintAll | Swap | SwapAll)
    }

    pub fn swaps(self) -> bool {
        matches!(self, Way::Swap | Way::SwapAll)
    }

    /// Whether it goes for all that's joined and alike.
    pub fn floods(self) -> bool {
        matches!(self, Way::PaintAll | Way::SwapAll)
    }
}

/// Where one looks, and how far that goes (units).
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    pub eye: DVec3,
    pub dir: DVec3,
    pub far: f64,
}

impl Aim {
    /// Which of the lines from `from` one looks along or nearest to, and how
    /// many of its `steps` out. (By the angle, as it's seen: that's right
    /// however far off, and past where a line seems to end.)
    fn along(&self, from: DVec3, steps: &[DVec3]) -> (usize, i64) {
        let out = from - self.eye;
        let mut best = (0, 0, -2.0);
        for (k, &step) in steps.iter().enumerate() {
            let size = step.length();
            let way = step / size;
            let along = out.dot(way);
            let aside = out - way * along;
            let off = aside.length();
            // The furthest that's still within reach.
            let most = (self.far * self.far - off * off).max(0.0).sqrt() - along;
            let t = if off < 1e-6 {
                0.0
            } else {
                let (p, q) = (self.dir.dot(way), self.dir.dot(aside / off));
                match q > 1e-9 {
                    true => off / q * p - along,
                    false if p > 0.0 => most,
                    false => 0.0,
                }
            };
            let t = t.clamp(0.0, most.max(0.0));
            let seen = (out + way * t).normalize_or_zero().dot(self.dir);
            if seen > best.2 + 1e-9 {
                best = (k, (t / size).round() as i64, seen);
            }
        }
        (best.0, best.1)
    }

    /// Whether one looks at something between `low` and `high`.
    fn is_on(&self, low: DVec3, high: DVec3) -> bool {
        let (a, b) = ((low - self.eye) / self.dir, (high - self.eye) / self.dir);
        let (from, to) = (a.min(b).max_element(), a.max(b).min_element());
        from <= to && to > 0.0
    }

    /// The point one looks at on the plane through `at` that faces along
    /// `axis`: as far as one reaches, if it's further or never comes to it.
    fn on_plane(&self, at: DVec3, axis: usize) -> DVec3 {
        let t = (at[axis] - self.eye[axis]) / self.dir[axis];
        let mut p = if t > 0.0 && t < self.far {
            self.eye + self.dir * t
        } else {
            let mut flat = self.dir;
            flat[axis] = 0.0;
            self.eye + flat.normalize_or_zero() * self.far
        };
        p[axis] = at[axis];
        p
    }
}

/// What pulling makes besides the piece it began with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pulled {
    pub bricks: Vec<Brick>,
    /// It would be more, but for how much may be done at once.
    pub cut: bool,
}

/// How many of a thing go each way, no more than `most` besides the first.
/// The longest way gives first.
fn cut_to<const N: usize>(mut n: [i64; N], most: usize) -> ([i64; N], bool) {
    let all = |n: &[i64; N]| n.iter().map(|k| k.abs() + 1).product::<i64>() - 1;
    let mut cut = false;
    while all(&n) > most as i64 {
        let long = (0..N).max_by_key(|&k| n[k].abs()).unwrap_or(0);
        n[long] -= n[long].signum();
        cut = true;
    }
    (n, cut)
}

/// The next multiple of `of` from `n` up.
fn on(n: i64, of: i64) -> i64 {
    (n + of - 1).div_euclid(of) * of
}

/// From 0 to `n`, whichever way that is.
fn to(n: i64) -> impl Iterator<Item = i64> + Clone {
    (0..=n.abs()).map(move |k| k * n.signum())
}

/// What `first` goes on as when pulled to where one looks, no more than
/// `most` pieces; `more` is how many more layers, up or down (or for a wall
/// and stairs to the sides).
pub fn pull(
    reg: &ShapeRegistry,
    way: Way,
    first: &Brick,
    aim: &Aim,
    more: i64,
    most: usize,
) -> Pulled {
    let Some(shape) = reg.get(first.kind.shape) else {
        return Pulled::default();
    };
    let bounds = shape.placed_bounds(first.orient);
    let own = bounds.size().as_i64vec3();
    let low = first.pos + bounds.min.as_i64vec3();
    let middle = low.as_dvec3() + own.as_dvec3() / 2.0;
    let mut out = Pulled::default();
    // (Not before one looks away from it.)
    if aim.is_on(low.as_dvec3(), (low + own).as_dvec3()) {
        return out;
    }
    let grid = |out: &mut Pulled, steps: [I64Vec3; 3], n: [i64; 3]| {
        let (n, cut) = cut_to(n, most);
        out.cut = cut;
        for c in to(n[2]) {
            for b in to(n[1]) {
                for a in to(n[0]) {
                    if (a, b, c) != (0, 0, 0) {
                        out.bricks.push(Brick {
                            pos: first.pos + steps[0] * a + steps[1] * b + steps[2] * c,
                            state: 0,
                            ..*first
                        });
                    }
                }
            }
        }
    };
    // (What's a bit deeper than its studs, like a bracket, goes on at the
    // next ones that are free.)
    let stud = UNITS_PER_STUD as i64;
    let upright = first.orient.apply(IVec3::Y).y != 0;
    let size = match upright {
        true => I64Vec3::new(on(own.x, stud), own.y, on(own.z, stud)),
        false => own,
    };
    let (x, y, z) = (
        I64Vec3::X * size.x,
        I64Vec3::Y * size.y,
        I64Vec3::Z * size.z,
    );
    let times = |off: f64, size: i64| (off / size as f64).round() as i64;
    match way {
        Way::Row => {
            let steps = [x, -x, z, -z, y, -y];
            let (k, n) = aim.along(middle, &steps.map(|s| s.as_dvec3()));
            let layers = if k < 4 { more } else { 0 };
            grid(&mut out, [steps[k], y, z], [n, layers, 0]);
        }
        Way::Stairs => stairs(first, own, aim, (more, most), &mut out),
        Way::Wall => {
            // Across the way one stands to it.
            let to_it = middle - aim.eye;
            let across_x = to_it.x.abs() < to_it.z.abs();
            let (wide, deep, facing, thick) = match across_x {
                true => (x, size.x, 2, z),
                false => (z, size.z, 0, x),
            };
            let off = aim.on_plane(middle, facing) - middle;
            let n = times(if across_x { off.x } else { off.z }, deep);
            let high = times(off.y, size.y);
            match half(reg, first, wide.abs().signum()).filter(|_| high != 0) {
                Some(half) => bonded(
                    first,
                    half,
                    [wide, y, thick],
                    [n, high, more],
                    most,
                    &mut out,
                ),
                None => grid(&mut out, [wide, y, thick], [n, high, more]),
            }
        }
        Way::Floor => {
            let off = aim.on_plane(middle, 1) - middle;
            grid(
                &mut out,
                [x, z, y],
                [times(off.x, size.x), times(off.z, size.z), more],
            );
        }
        Way::Room => {
            let off = aim.on_plane(middle, 1) - middle;
            room(reg, first, (low, own), off, (more, most), &mut out);
        }
        _ => {}
    }
    out
}

/// The piece that's half of `b`, along `way`, in the same place: of plain
/// bricks and plates, where there's one.
fn half(reg: &ShapeRegistry, b: &Brick, way: I64Vec3) -> Option<Brick> {
    let shape = reg.get(b.kind.shape)?;
    let (what, _) = (shape.name.rsplit_once('_')).filter(|n| matches!(n.0, "brick" | "plate"))?;
    let bounds = shape.placed_bounds(b.orient);
    let size = bounds.size().as_i64vec3();
    let small = size - size * way / 2;
    let stud = UNITS_PER_STUD as i64;
    let (p, q) = (small.x.min(small.z), small.x.max(small.z));
    if p % stud != 0 || q % stud != 0 {
        return None;
    }
    let shape = reg.by_name(&format!("{what}_{}x{}", p / stud, q / stud))?;
    let new = reg.get(shape)?;
    let orient = [b.orient, b.orient.then(Orientation::yaw(1))]
        .into_iter()
        .find(|o| new.placed_bounds(*o).size().as_i64vec3() == small)?;
    let kind = BrickKind { shape, ..b.kind };
    let low = b.pos + bounds.min.as_i64vec3();
    Some(put(reg, &Brick { kind, ..*b }, orient, low))
}

/// A wall whose every other course is half a piece on, so that it's bonded,
/// with halves at both its ends. `half` is that where the first one is.
fn bonded(
    first: &Brick,
    half: Brick,
    [wide, high, thick]: [I64Vec3; 3],
    mut n: [i64; 3],
    most: usize,
    out: &mut Pulled,
) {
    let all = |[a, b, c]: &[i64; 3]| {
        let (courses, odd) = (b.abs() + 1, (b.abs() + 1) / 2);
        (courses * (a.abs() + 1) + odd) * (c.abs() + 1) - 1
    };
    while all(&n) > most as i64 {
        let long = (0..3).max_by_key(|&k| n[k].abs()).unwrap_or(0);
        if n[long] == 0 {
            // (Not even two courses.)
            return;
        }
        n[long] -= n[long].signum();
        out.cut = true;
    }
    // From the wall's low end, whichever way it's pulled.
    let from = wide * n[0].min(0);
    let pieces = n[0].abs() + 1;
    for c in to(n[2]) {
        for b in to(n[1]) {
            let at = from + high * b + thick * c;
            let mut lay = |piece: &Brick, by: I64Vec3| {
                let pos = piece.pos + at + by;
                if pos != first.pos || piece.kind != first.kind {
                    out.bricks.push(Brick {
                        pos,
                        state: 0,
                        ..*piece
                    });
                }
            };
            if b % 2 == 0 {
                (0..pieces).for_each(|a| lay(first, wide * a));
            } else {
                lay(&half, I64Vec3::ZERO);
                (1..pieces).for_each(|a| lay(first, wide * a - wide / 2));
                lay(&half, wide * pieces - wide / 2);
            }
        }
    }
}

/// Each piece on by all of it but a stud, and up or down by its height, so
/// that it holds on the last one. What's only a stud wide can't: that's
/// columns, side by side.
fn stairs(first: &Brick, size: I64Vec3, aim: &Aim, (more, most): (i64, usize), out: &mut Pulled) {
    let stud = UNITS_PER_STUD as i64;
    let middle = first.pos.as_dvec3() + size.as_dvec3() / 2.0;
    let mut steps = Vec::new();
    for way in [I64Vec3::X, I64Vec3::NEG_X, I64Vec3::Z, I64Vec3::NEG_Z] {
        let long = (size * way.abs()).element_sum();
        for up in [size.y, -size.y] {
            steps.push(way * (long - stud).max(stud) + I64Vec3::Y * up);
        }
    }
    let seen: Vec<DVec3> = steps.iter().map(|s| s.as_dvec3()).collect();
    let (k, n) = aim.along(middle, &seen);
    let step = steps[k];
    let flat = step.with_y(0);
    let solid = (size * flat.signum().abs()).element_sum() <= stud && step.y > 0;
    // To the right of the way it goes.
    let side = I64Vec3::new(-flat.z, 0, flat.x).signum() * size;
    let in_step = |k: i64| if solid { k + 1 } else { 1 };
    let mut n = n;
    let all = |n: i64| (0..=n).map(in_step).sum::<i64>() * (more.abs() + 1) - 1;
    while n > 0 && all(n) > most as i64 {
        n -= 1;
        out.cut = true;
    }
    for k in 0..=n {
        for w in to(if n > 0 { more } else { 0 }) {
            for down in (0..in_step(k)).rev() {
                if (k, w) != (0, 0) {
                    out.bricks.push(Brick {
                        pos: first.pos + step * k + side * w - I64Vec3::Y * size.y * down,
                        state: 0,
                        ..*first
                    });
                }
            }
        }
    }
}

/// Four walls round a room, the first piece in one of its corners: each wall
/// runs from one corner to just short of the next one's, and every other
/// course the other way round, so that they're bonded.
fn room(
    reg: &ShapeRegistry,
    first: &Brick,
    (low, size): (I64Vec3, I64Vec3),
    off: DVec3,
    (more, most): (i64, usize),
    out: &mut Pulled,
) {
    // `a` is along the piece, `b` across it.
    let along_x = size.x >= size.z;
    let (long, wide) = match along_x {
        true => (size.x, size.z),
        false => (size.z, size.x),
    };
    let (off_a, off_b) = if along_x {
        (off.x, off.z)
    } else {
        (off.z, off.x)
    };
    if off_a.abs().max(off_b.abs()) < long as f64 / 2.0 {
        return;
    }
    let pieces = |off: f64, own: i64| {
        let to = off.abs() + own as f64 / 2.0;
        (((to - wide as f64) / long as f64).round() as i64).max(1)
    };
    let (mut n, mut m) = (pieces(off_a, long), pieces(off_b, wide));
    let courses = more.abs() + 1;
    while 2 * (n + m) * courses - 1 > most as i64 {
        if n.max(m) == 1 {
            out.cut = true;
            return;
        }
        if n >= m {
            n -= 1
        } else {
            m -= 1
        }
        out.cut = true;
    }
    let (sa, sb) = (sign(off_a), sign(off_b));
    let ways = match along_x {
        true => (IVec3::X * sa as i32, IVec3::Z * sb as i32),
        false => (IVec3::Z * sa as i32, IVec3::X * sb as i32),
    };
    // The quarter turn that takes one wall to the next.
    let turn = (1..4)
        .step_by(2)
        .map(Orientation::yaw)
        .find(|o| o.apply(ways.0) == ways.1)
        .unwrap_or(Orientation::IDENTITY);
    let (len_a, len_b) = (n * long + wide, m * long + wide);
    let mut orient = first.orient;
    // Of each wall: how it's turned, and which piece goes where on odd and
    // even courses, as (a, b) of its low corner if both go up.
    for side in 0..4 {
        let (count, turned) = if side % 2 == 0 { (n, false) } else { (m, true) };
        for course in to(more) {
            let late = (course % 2 != 0) != (side >= 2);
            for k in 0..count {
                let from = k * long + if late { wide } else { 0 };
                let (a, b) = match side {
                    0 => (from, 0),
                    1 => (len_a - wide, from),
                    2 => (from, len_b - wide),
                    _ => (0, from),
                };
                if (a, b, course) == (0, 0, 0) && side == 0 {
                    continue;
                }
                let (la, lb) = if turned { (wide, long) } else { (long, wide) };
                // (Pulled the other way it's all the other way round, from the
                // first one's other end.)
                let a = if sa > 0 { a } else { long - a - la };
                let b = if sb > 0 { b } else { wide - b - lb };
                let at = match along_x {
                    true => I64Vec3::new(a, course * size.y, b),
                    false => I64Vec3::new(b, course * size.y, a),
                };
                out.bricks.push(put(reg, first, orient, low + at));
            }
        }
        orient = orient.then(turn);
    }
}

fn sign(v: f64) -> i64 {
    if v < 0.0 { -1 } else { 1 }
}

/// `b` turned to `orient`, with its lowest corner at `low`.
fn put(reg: &ShapeRegistry, b: &Brick, orient: Orientation, low: I64Vec3) -> Brick {
    let min = (reg.get(b.kind.shape)).map_or(IVec3::ZERO, |s| s.placed_bounds(orient).min);
    Brick {
        pos: low - min.as_i64vec3(),
        orient,
        state: 0,
        ..*b
    }
}

/// Whether a piece can be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Yes,
    /// Something's in its way.
    Blocked,
    /// Nothing would hold it.
    Hangs,
}

/// Which of `bricks` can be built, one holding the other: those that have
/// room, and something in `world` or among them to hold on to. (`first` is
/// on its way there.)
pub fn fitting(
    reg: &ShapeRegistry,
    world: &World,
    first: Option<&Brick>,
    bricks: &[Brick],
) -> Vec<Fit> {
    let mut fits = vec![Fit::Blocked; bricks.len()];
    let mut ours = World::new();
    if let Some(b) = first {
        // (There's nothing of ours in its way yet.)
        let _ = ours.place(reg, *b);
    }
    let mut left: Vec<usize> = (0..bricks.len()).collect();
    left.retain(|&k| {
        let way = world.overlapping(reg, &bricks[k]);
        let there = way.len() == 1 && power::there(reg, world, &bricks[k]).is_some();
        there || connect::gives_way(reg, &bricks[k], &way)
    });
    left.iter().for_each(|&k| fits[k] = Fit::Hangs);
    loop {
        let before = left.len();
        left.retain(|&k| {
            let b = &bricks[k];
            let holds = connect::connects(reg, &ours, b) || connect::connects(reg, world, b);
            if holds && ours.place(reg, *b).is_ok() {
                fits[k] = Fit::Yes;
            }
            fits[k] != Fit::Yes
        });
        if left.is_empty() || left.len() == before {
            return fits;
        }
    }
}

/// `start` and all that's joined to it by others like it: of its colour, and
/// if `shape` of its shape. No more than `most`, and whether that's all. Of
/// the land it's only the one.
pub fn alike(
    reg: &ShapeRegistry,
    world: &World,
    start: Brick,
    shape: bool,
    most: usize,
) -> (Vec<Brick>, bool) {
    let mut all = vec![start];
    if start.flags.contains(BrickFlags::NATURAL) {
        return (all, true);
    }
    let mut seen = HashSet::from([start.key()]);
    let mut k = 0;
    while let Some(&b) = all.get(k) {
        k += 1;
        for n in connect::connected(reg, world, &b) {
            let same = n.kind.colour == start.kind.colour
                && (!shape || n.kind.shape == start.kind.shape)
                && !n.flags.contains(BrickFlags::NATURAL);
            if same && seen.insert(n.key()) {
                if all.len() >= most {
                    return (all, false);
                }
                all.push(n);
            }
        }
    }
    (all, true)
}

/// The piece `kind` in the place of `old`, turned by `orient` if it fills the
/// same box that way, or else some way that does.
pub fn instead(
    reg: &ShapeRegistry,
    old: &Brick,
    kind: BrickKind,
    orient: Orientation,
) -> Option<Brick> {
    let bounds = reg.get(old.kind.shape)?.placed_bounds(old.orient);
    let new = reg.get(kind.shape)?;
    let turned = [orient, old.orient]
        .into_iter()
        .chain((0..4).map(Orientation::yaw))
        .find(|o| new.placed_bounds(*o).size() == bounds.size())?;
    let b = Brick {
        kind,
        flags: BrickFlags::default(),
        ..*old
    };
    Some(put(reg, &b, turned, old.pos + bounds.min.as_i64vec3()))
}

/// A mirror stood up in the world: what's built on one side of it is built on
/// the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mirror {
    /// Which way it faces: x (0) or z (2).
    pub axis: usize,
    /// Twice where it stands along that: on a stud, or between two.
    pub twice: i64,
}

impl Mirror {
    /// Through `at`, or as near to that as the studs have it, along the way
    /// one looks.
    pub fn at(at: DVec3, dir: DVec3) -> Self {
        let axis = if dir.x.abs() > dir.z.abs() { 2 } else { 0 };
        let stud = UNITS_PER_STUD as f64;
        let twice = (at[axis] * 2.0 / stud).round() as i64 * UNITS_PER_STUD as i64;
        Self { axis, twice }
    }

    /// The other one of `b`: none if it stands in the mirror, or is a piece
    /// that has no mirror image.
    pub fn image(&self, reg: &ShapeRegistry, b: &Brick) -> Option<Brick> {
        self.image_as(reg, b, turn::image(reg, b.kind.shape))
    }

    /// The same, `like` being its shape's mirror image and how that's turned:
    /// that takes a while to find.
    fn image_as(
        &self,
        reg: &ShapeRegistry,
        b: &Brick,
        like: Option<(ShapeId, Orientation)>,
    ) -> Option<Brick> {
        let shape = reg.get(b.kind.shape)?;
        let bounds = shape.placed_bounds(b.orient);
        let mut low = b.pos + bounds.min.as_i64vec3();
        let high = low + bounds.size().as_i64vec3();
        let there = self.twice - high[self.axis];
        let apart = there >= high[self.axis] || self.twice - low[self.axis] <= low[self.axis];
        if !apart {
            return None;
        }
        low[self.axis] = there;
        let (shape, turned) = like?;
        let kind = BrickKind { shape, ..b.kind };
        let mut orient = turn::mirrored(b.orient, turned);
        if self.axis == 2 {
            // (Left for right and half a turn is front for back.)
            orient = orient.then(Orientation::yaw(2));
        }
        Some(put(reg, &Brick { kind, ..*b }, orient, low))
    }

    /// `bricks` with their other ones.
    pub fn both(&self, reg: &ShapeRegistry, bricks: &mut Vec<Brick>) {
        let mut like = HashMap::new();
        let mut other = |b: &Brick| {
            let shape = b.kind.shape;
            let like = *(like.entry(shape)).or_insert_with(|| turn::image(reg, shape));
            self.image_as(reg, b, like)
        };
        let others: Vec<Brick> = bricks.iter().filter_map(&mut other).collect();
        // (Pulled through the mirror, one may be the other's image.)
        let mut there: HashSet<_> = bricks.iter().map(|b| b.key()).collect();
        bricks.extend(others.into_iter().filter(|b| there.insert(b.key())));
    }
}

#[cfg(test)]
mod tests;
