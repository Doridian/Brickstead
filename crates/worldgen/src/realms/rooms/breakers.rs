//! Which circuit each lamp down here is on, and where the box is that has
//! its breaker: in a wall or a post, but seldom where one would look for it. It may be
//! in the next room or a block away, behind a wall or on another floor.
//!
//! A floor's circuits go by plots of four by four blocks: a plot is all one,
//! or one for each quarter of it. Boxes are few, and never side by side: each
//! has a quarter to itself, and keeps off its edges.

use brickstead_common::circuit::{BREAKERS, Circuit, PLOT};

use super::*;

/// How many places are tried for a box, till there's a wall to put it in.
const TRIES: u64 = 96;
/// How big a box is: studs along its wall, and courses.
const WIDE: i64 = 2;
const HIGH: i64 = 2;
/// How much over a lamp its floor is looked for (plates): some are in the
/// floors of pools.
const OVER: i64 = 2;

/// How many blocks wide a quarter of a plot is.
const QUARTER: i64 = PLOT as i64 / 2;
/// How far (studs) a box keeps off the edges of its quarter: the next one's
/// at least twice that away.
const APART: i64 = 24;

/// How a plot is cut into circuits.
#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Whole,
    Quarters,
}

/// A box: the corner of it (units), and which way it faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breaker {
    pub at: I64Vec3,
    pub orient: Orientation,
    /// The wall's, which its back and sides are painted as.
    pub colour: Colour,
}

impl Breaker {
    /// The corner across from `at`.
    fn end(&self) -> I64Vec3 {
        let along_x = self.orient != Orientation::yaw(1);
        let (x, z) = if along_x { (WIDE, 1) } else { (1, WIDE) };
        self.at + I64Vec3::new(x * STUD, HIGH * COURSE, z * STUD)
    }

    fn put(&self, c: &mut Canvas, wg: &WorldGen) {
        let shape = wg.structures.get(BREAKERS[0]);
        // (What's in a wall already stays.)
        if c.is_whole(self.at, self.end()) {
            c.set(wg, (self.at, shape, self.orient, self.colour));
        }
    }
}

fn plot_hash(f: &Floor, plot: [i32; 2]) -> u64 {
    cell(f.seed ^ 0xb4ea, plot[0] as i64, plot[1] as i64)
}

fn cut(f: &Floor, plot: [i32; 2]) -> Cut {
    match rnd(plot_hash(f, plot), 0) % 100 {
        0..35 => Cut::Whole,
        _ => Cut::Quarters,
    }
}

/// The circuits of a plot of a floor: part 0 is all of it, 1 to 4 are its
/// quarters.
fn of_plot(f: &Floor, plot: [i32; 2]) -> impl Iterator<Item = Circuit> + use<> {
    let (storey, floor) = (section_of(f.depth) as i32, f.nth as u8);
    let parts = match cut(f, plot) {
        Cut::Whole => 0..1,
        Cut::Quarters => 1..5,
    };
    parts.map(move |part| Circuit {
        storey,
        floor,
        plot,
        part,
    })
}

/// The circuit a lamp at `p` is on, or somebody who stands there would say
/// the lamps are. None out of the backrooms.
pub fn circuit(seed: u64, p: I64Vec3) -> Option<Circuit> {
    // (The highest are right under the next storey.)
    let top = (p.y.div_euclid(SIZE) + 1) * SIZE - 1;
    let f = Floor::at(seed, (p.y + OVER * PLATE).min(top))?;
    // The module it's in: a block's first line isn't quite at its edge.
    let module = |axis: u64, v: i64| {
        let stud = v.div_euclid(STUD);
        let b = stud.div_euclid(BLOCK);
        let nth = |b: i64| {
            let lines = lines(f.seed, axis, b);
            let k = lines.iter().take(4).rposition(|&l| l <= stud)?;
            Some(4 * b + k as i64)
        };
        nth(b).unwrap_or(4 * b - 1)
    };
    let (x, z) = (module(0, p.x), module(1, p.z));
    let b = (x.div_euclid(4), z.div_euclid(4));
    let plot = [b.0, b.1].map(|v| v.div_euclid(PLOT as i64) as i32);
    let quarter = |v: i64| v.rem_euclid(PLOT as i64) / QUARTER;
    let part = match cut(&f, plot) {
        Cut::Whole => 0,
        Cut::Quarters => 1 + (quarter(b.0) + 2 * quarter(b.1)) as u8,
    };
    Some(Circuit {
        storey: section_of(f.depth) as i32,
        floor: f.nth as u8,
        plot,
        part,
    })
}

/// Which floor of `many` and which quarter of its plot the box of circuit `c`
/// is in: half are in a quarter that's not their own, and some on another
/// floor. No two are ever in the same: which go where is changed about for
/// all of a plot at once.
fn whereabouts(seed: u64, c: &Circuit, many: u64) -> (usize, i64) {
    let plot = c.plot.map(i64::from);
    let h = mix(cell(seed ^ 0xb0c5, plot[0], plot[1]) ^ c.storey as u64);
    let own = match c.part {
        0 => rnd(h, c.floor as u64) % 4,
        k => k as u64 - 1,
    };
    let swap = match rnd(h, 20) % 6 {
        k @ 1..4 => k,
        _ => 0,
    };
    let quarter = own ^ swap;
    let down = match rnd(h, 30 + quarter) % 100 {
        0..15 => rnd(h, 40 + quarter) % many,
        _ => 0,
    };
    (((c.floor as u64 + down) % many) as usize, quarter as i64)
}

/// Where the box of circuit `c` is, if there was a wall for it.
pub fn breaker(seed: u64, c: &Circuit) -> Option<Breaker> {
    let floors: Vec<Floor> = Floor::all(seed, depth(c.storey as i64 * SIZE)).collect();
    let own = floors.get(c.floor as usize)?;
    let (nth, quarter) = whereabouts(seed, c, floors.len() as u64);
    let first = [quarter % 2, quarter / 2];
    let first: [i64; 2] =
        std::array::from_fn(|k| c.plot[k] as i64 * PLOT as i64 + first[k] * QUARTER);
    let amid = |at: i64, first: i64| {
        let off = at.div_euclid(STUD) - first * BLOCK;
        (APART..QUARTER * BLOCK - APART).contains(&off)
    };
    let h = mix(plot_hash(own, c.plot) ^ mix(c.part as u64 + 1));
    (0..TRIES).find_map(|k| {
        let h = rnd(h, 10 + k);
        let of = rnd(h, 0) as i64 & 3;
        let b = (first[0] + of % QUARTER, first[1] + of / QUARTER);
        in_wall(seed, &floors[nth], b, h)
            .filter(|b| amid(b.at.x, first[0]) && amid(b.at.z, first[1]))
    })
}

/// A box in some wall of block `b`, or in a post, if where `h` says there's
/// one.
fn in_wall(seed: u64, f: &Floor, b: (i64, i64), h: u64) -> Option<Breaker> {
    let (i, j) = ((rnd(h, 1) % 4) as i64, (rnd(h, 2) % 4) as i64);
    let (xs, zs) = (lines(f.seed, 0, b.0), lines(f.seed, 1, b.1));
    let at = |i: i64, j: i64| {
        let lo = (xs[i as usize], zs[j as usize]);
        let hi = (xs[i as usize + 1], zs[j as usize + 1]);
        module(seed, f, b, (i, j), (lo, hi))
    };
    let m = at(i, j);
    let (lo, hi) = (m.lo, m.hi);
    let west = rnd(h, 3).is_multiple_of(2);
    let way = if west { m.west } else { m.north };
    // (Upstairs in a tall hall there may be no floor to stand on.)
    if m.solid || m.by_stairs || m.space == Space::Gallery {
        return None;
    }
    let most = f.high() / 3 - HIGH;
    let course = match rnd(h, 5) % 100 {
        0..55 => 2,
        // Down by the floor, or up where nobody gets to it.
        55..75 => 0,
        75..90 => 4,
        _ => 7,
    };
    let y = f.floor + course.min(most) * COURSE;
    let open = |way: Way| way == Way::Open;
    // (As its upper half: right by the floor walls have a skirting.)
    let up = (course.min(most) + 1) * COURSE / PLATE;
    let colour = |along: i64| draw::wall(f.kind, up, along, m.dark);
    if i > 0 && j > 0 && open(m.west) && open(m.north) {
        // The side of a post towards -z, if no wall comes to it.
        let post =
            draw::may_have_post(f.kind, &m) && open(at(i - 1, j).north) && open(at(i, j - 1).west);
        return post.then(|| Breaker {
            at: I64Vec3::new(lo.0 * STUD, y, lo.1 * STUD),
            orient: Orientation::yaw(2),
            colour: colour(lo.0),
        });
    }
    if way != Way::Wall {
        return None;
    }
    let (from, to, edge) = if west {
        (lo.1, hi.1, (b.1 + 1) * BLOCK)
    } else {
        (lo.0, hi.0, (b.0 + 1) * BLOCK)
    };
    // (All of it in the one section.)
    let room = (to - 1).min(edge) - WIDE - (from + 2);
    if room < 0 {
        return None;
    }
    let along = from + 2 + (rnd(h, 4) % (room as u64 + 1)) as i64;
    let (x, z, turn) = if west {
        (lo.0, along, 1)
    } else {
        (along, lo.1, 0)
    };
    Some(Breaker {
        at: I64Vec3::new(x * STUD, y, z * STUD),
        orient: Orientation::yaw(turn),
        colour: colour(along),
    })
}

/// All circuits whose boxes may be in section `pos`, and their boxes.
pub(super) fn near(seed: u64, pos: SectionPos) -> impl Iterator<Item = (Circuit, Breaker)> {
    let plot = [pos.0.x, pos.0.z].map(|v| v.div_euclid(PLOT));
    let down = depth(pos.origin().y);
    let floors = (down > 0).then(|| Floor::all(seed, down));
    let all = floors.into_iter().flatten();
    all.flat_map(move |f| of_plot(&f, plot))
        .filter_map(move |c| Some((c, breaker(seed, &c)?)))
}

/// The circuits whose box is the one at `at`.
pub fn wired_to(seed: u64, at: I64Vec3) -> Vec<Circuit> {
    let here = near(seed, SectionPos::containing(at)).filter(|(_, b)| b.at == at);
    here.map(|(c, _)| c).collect()
}

/// Put those of the section at `origin` there.
pub(super) fn put_breakers(c: &mut Canvas, wg: &WorldGen, origin: I64Vec3) {
    let pos = SectionPos::containing(origin);
    for (_, b) in near(wg.seed, pos) {
        if SectionPos::containing(b.at) == pos {
            b.put(c, wg);
        }
    }
}
