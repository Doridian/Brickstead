//! A section of the backrooms: solid, with its floors hollowed out of it,
//! then what's in them, then the stairs.

use super::furnish::put_furniture;
use super::lobby::Space;
use super::pipes::put_pipes;
use super::pools::put_slides;
use super::things::{Spot, put_cars, spot};
use super::*;

/// What all of it is cut out of.
const SOLID: Colour = colour::DARK_GREY;

/// What the walls of a kind are, `up` plates over the floor at stud `k`
/// along one. `door` where there's one painted on.
pub(super) fn wall(kind: Kind, up: i64, k: i64, dark: bool) -> Colour {
    let course = up / 3;
    match kind {
        Kind::Lobby if up == 0 => colour::DARK_TAN,
        Kind::Lobby => colour::WALLPAPER,
        // A stripe at the height of one's eyes, and lamps over it.
        Kind::Pools if course == 4 => colour::TEAL,
        Kind::Pools if course == 7 && !dark && k.rem_euclid(9) < 2 => colour::TUBE,
        Kind::Pools => colour::POOL_TILE,
        Kind::Garage if course == 1 => colour::YELLOW,
        Kind::Garage if course == 0 => colour::DARK_GREY,
        Kind::Garage => colour::LIGHT_GREY,
        Kind::Pipes => {
            // Old paint, coming off, and rust that has run down.
            let old = cell(0x01d, k.div_euclid(2), course) % 100;
            let run = cell(0x9a1, k, 0) % 100;
            match course {
                0 => colour::ASPHALT,
                4 => colour::YELLOW,
                _ if run < 7 && course > 2 => colour::RUST,
                1..4 if old < 88 => colour::SAND_GREEN,
                1..4 => colour::LIGHT_GREY,
                _ if old < 14 => colour::RUST_DARK,
                _ if old < 28 => colour::DARK_GREY,
                _ => colour::REDDISH_BROWN,
            }
        }
        Kind::Hotel if course < 5 && (3..6).contains(&k.rem_euclid(11)) => {
            if course == 2 && k.rem_euclid(11) == 3 {
                colour::GOLD
            } else {
                colour::REDDISH_BROWN
            }
        }
        Kind::Hotel if course < 2 => colour::PLANKS_DARK,
        Kind::Hotel => colour::CREAM,
        Kind::Stores if course == 0 => colour::ASPHALT,
        Kind::Stores => colour::LIGHT_GREY,
    }
}

/// How high (plates) a doorway is, of a room this high; none for all of it.
fn lintel(kind: Kind) -> Option<i64> {
    match kind {
        Kind::Lobby => Some(18),
        Kind::Pools => Some(24),
        Kind::Hotel | Kind::Pipes => Some(15),
        Kind::Garage => None,
        Kind::Stores => Some(27),
    }
}

/// What's at a stud of a floor.
enum Stud {
    Solid,
    Wall,
    /// Open up to so many plates.
    Doorway(i64),
    Room,
}

/// Whether a post stands at the corner of `m`, if no wall comes to that.
pub(super) fn may_have_post(kind: Kind, m: &Module) -> bool {
    let few = match kind {
        Kind::Garage | Kind::Pools => 100,
        Kind::Stores => 60,
        _ => 45,
    };
    m.at != (1, 1) && rnd(m.hash, 5) % 100 < few
}

impl Plan {
    /// What's at stud (x, z), which is in module `k`.
    fn stud(&self, x: i64, z: i64, k: usize) -> Stud {
        let m = &self.modules[k];
        let (u, v) = (x - m.lo.0, z - m.lo.1);
        if u > 0 && v > 0 {
            // (A post is two studs thick, but for the first of its room.)
            let post = u < 2 && v < 2 && self.has_post(k);
            return match () {
                () if post => Stud::Wall,
                () if m.solid => Stud::Solid,
                () => Stud::Room,
            };
        }
        if u == 0 && v == 0 {
            let open = !self.is_joined(k) && !self.has_post(k);
            return if open { Stud::Room } else { Stud::Wall };
        }
        let (way, at) = if u == 0 { (m.west, v) } else { (m.north, u) };
        match way {
            Way::Wall => Stud::Wall,
            Way::Open if at == 1 && self.has_post(k) => Stud::Wall,
            Way::Open => Stud::Room,
            Way::Door(a, b) if (a..b).contains(&at) => match lintel(self.floor.kind) {
                Some(high) => Stud::Doorway(high),
                None => Stud::Room,
            },
            Way::Door(..) => Stud::Wall,
        }
    }

    /// Whether there's any wall that comes to the corner of module `k`.
    fn is_joined(&self, k: usize) -> bool {
        let m = &self.modules[k];
        let before = |x: i64, z: i64| {
            let has = |m: &&Module| (m.lo.0..m.hi.0).contains(&x) && (m.lo.1..m.hi.1).contains(&z);
            self.modules.iter().find(has)
        };
        let beside = before(m.lo.0 - 1, m.lo.1).is_none_or(|b| b.north != Way::Open);
        let behind = before(m.lo.0, m.lo.1 - 1).is_none_or(|b| b.west != Way::Open);
        m.west != Way::Open || m.north != Way::Open || beside || behind
    }

    /// Whether a post stands in the middle of the open at module `k`'s
    /// corner.
    fn has_post(&self, k: usize) -> bool {
        let m = &self.modules[k];
        may_have_post(self.floor.kind, m) && !self.is_joined(k)
    }
}

/// The section of the backrooms at `origin`.
pub(in super::super) fn rooms(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
    let seed = wg.seed;
    let mut c = Canvas::new(origin);
    let block = (origin.x.div_euclid(SIZE), origin.z.div_euclid(SIZE));
    let (x0, z0) = (origin.x / STUD, origin.z / STUD);
    for (x, z) in (z0..z0 + N).flat_map(|z| (x0..x0 + N).map(move |x| (x, z))) {
        c.column(x, z, origin.y, origin.y + SIZE, |_| SOLID);
    }
    let down = depth(origin.y);
    if down <= 0 {
        crust(&mut c, wg, origin);
        return c.build(wg, reg);
    }
    let mut wells = Vec::new();
    let mut last = None;
    let floors: Vec<Floor> = Floor::all(seed, depth(origin.y)).collect();
    let ride = match &floors[..] {
        [upper, lower] => rides::ride(wg, (upper, lower), block).map(|r| (r, upper, lower)),
        _ => None,
    };
    for &floor in &floors {
        floor_at(&mut c, wg, floor, block, ride.is_some());
        if corner(seed, block.0, block.1) == floor.stairs() {
            wells.push(Well::of(seed, &floor, block));
        }
        last = Some(floor);
    }
    // Those that come in from over this storey.
    let first = Floor::all(seed, depth(origin.y)).next();
    if let Some(first) = first.filter(|f| corner(seed, block.0, block.1) == f.stairs_over()) {
        if first.depth == 1 {
            wells.extend(entry(seed, block.0, block.1));
        } else {
            let over = Floor::all(seed, first.depth - 1).last();
            wells.extend(over.map(|o| Well::of(seed, &o, block)));
        }
    }
    debug_assert!(last.is_some());
    for w in wells
        .iter()
        .filter(|w| w.is_within(origin.y, origin.y + SIZE))
    {
        w.draw(&mut c);
    }
    if let Some((ride, upper, lower)) = ride {
        ride.draw(&mut c, (wg, reg), (upper, lower));
    }
    breakers::put_breakers(&mut c, wg, origin);
    c.build(wg, reg)
}

/// The rock between hell and the first storey, with the stairs through it.
fn crust(c: &mut Canvas, wg: &WorldGen, origin: I64Vec3) {
    let (x0, z0) = (origin.x / STUD, origin.z / STUD);
    let w = entry(wg.seed, x0.div_euclid(BLOCK), z0.div_euclid(BLOCK));
    for (x, z) in (z0..z0 + N).flat_map(|z| (x0..x0 + N).map(move |x| (x, z))) {
        // (Their walls are what they are over it and under it.)
        let by = w.is_some_and(|w| w.has_near(x, z));
        let of = if by { SOLID } else { colour::DEEP_ROCK_DARK };
        c.column(x, z, origin.y, origin.y + SIZE, |_| of);
    }
    if let Some(w) = w {
        w.draw(c);
    }
}

/// Hollow a floor out of what's there, and put in all that's on it. `ridden`
/// if there's to be a closed slide.
fn floor_at(c: &mut Canvas, wg: &WorldGen, floor: Floor, block: (i64, i64), ridden: bool) {
    let plan = Plan::of(wg.seed, floor, block);
    let (x0, z0) = (block.0 * BLOCK, block.1 * BLOCK);
    let (lo, hi) = (floor.floor, floor.ceiling);
    let kind = floor.kind;
    let pools = kind == Kind::Pools;
    let above = floor.above(wg.seed);
    // (The one before's likely the one again.)
    let mut k = plan.at(x0, z0);
    for (x, z) in (z0..z0 + N).flat_map(|z| (x0..x0 + N).map(move |x| (x, z))) {
        let m = &plan.modules[k];
        if !((m.lo.0..m.hi.0).contains(&x) && (m.lo.1..m.hi.1).contains(&z)) {
            k = plan.at(x, z);
        }
        let m = &plan.modules[k];
        let along = if x == m.lo.0 { z } else { x };
        let paint = |y: i64| wall(kind, (y - lo) / PLATE, along, m.dark);
        let mut s = spot(&plan, k, x, z);
        let by_shaft = pools && floor.in_shaft(wg.seed, (x, z), 1);
        if by_shaft && above.is_some() {
            continue;
        }
        if pools {
            // (The sides of the pools, and what stands in them.)
            let deep = if by_shaft { SHAFT } else { DEEPEST };
            c.column(x, z, lo - (deep + 1) * PLATE, lo, |_| colour::POOL_TILE);
        }
        match plan.stud(x, z, k) {
            Stud::Solid => continue,
            Stud::Wall => {
                let hi = match above {
                    // (Posts go all the way up.)
                    Some(a) if m.space == Space::Tall && lobby::in_well(x, z) => a.ceiling,
                    Some(_) if kind == Kind::Lobby => hi + lobby::UP * PLATE,
                    _ => hi,
                };
                c.column(x, z, lo, hi, paint);
                continue;
            }
            Stud::Doorway(high) => {
                // (A higher ceiling on one side shows what's over it.)
                let up = match above {
                    Some(_) if kind == Kind::Lobby => lobby::UP * PLATE,
                    _ => 0,
                };
                c.column(x, z, lo, hi + up, paint);
                c.clear(x, z, lo, lo + high * PLATE);
                s = Spot::bare(&s);
                put(c, (x, z), &floor, &s, false);
            }
            Stud::Room => {
                if m.space == Space::Tall && lobby::in_well(x, z) {
                    let tall = above.expect("it's under another");
                    lobby::open_up(c, (x, z), &floor, &tall);
                    if lobby::is_rim(x, z) {
                        put(c, (x, z), &floor, &s, true);
                    } else {
                        let ceiling = tall.ceiling;
                        put(c, (x, z), &Floor { ceiling, ..floor }, &s, true);
                    }
                    continue;
                }
                c.clear(x, z, lo, hi);
                if !pools && (x == m.lo.0 || z == m.lo.1) {
                    s = Spot::bare(&s);
                }
                put(c, (x, z), &floor, &s, true);
            }
        }
    }
    match kind {
        // (One kind of slide's enough, and they'd be in each other's way.)
        Kind::Pools if ridden => {}
        Kind::Pools => {
            let stairs = floor.has_stairs(wg.seed, block) != (false, false);
            put_slides(c, wg, &floor, block, stairs);
        }
        Kind::Garage => {
            put_cars(c, wg, &plan);
            put_furniture(c, wg, &plan);
        }
        Kind::Pipes => put_pipes(c, wg, &plan, block),
        Kind::Lobby | Kind::Hotel => put_furniture(c, wg, &plan),
        Kind::Stores => {}
    }
}

/// Put what's at a stud of a floor there: `whole` if it's open to the
/// ceiling.
fn put(c: &mut Canvas, (x, z): (i64, i64), floor: &Floor, s: &Spot, whole: bool) {
    let (lo, hi) = (floor.floor, floor.ceiling);
    let down = lo - s.sunk * PLATE;
    c.clear(x, z, down, lo);
    c.column(x, z, down - PLATE, down, |_| s.floor);
    if s.smooth {
        c.smooth(x, z, down - PLATE);
    }
    for &(a, b, of) in s.stands.iter().flatten() {
        c.column(x, z, lo + a * PLATE, (lo + b * PLATE).min(hi), |_| of);
    }
    if s.sunk > 0 {
        c.pour(x, z, down, lo - PLATE, Fluid::Water);
    }
    if let Some((name, up, of)) = s.lies {
        let at = I64Vec3::new(x * STUD, lo + up * PLATE, z * STUD);
        c.loose.push((name, at, of));
    }
    // (A step in the floor is carpeted like the rest.)
    if let Some((_, b, colour::CARPET)) = s.stands[0] {
        c.smooth(x, z, lo + (b - 1) * PLATE);
    }
    if whole {
        // What shows of the sides where the ceiling next to it is higher.
        let over = hi + lobby::UP * PLATE;
        if floor.kind == Kind::Lobby && floor.nth > 0 {
            c.column(x, z, hi, over, |_| colour::WALLPAPER);
        }
        let hi = hi + s.up * PLATE;
        if s.up > 0 {
            c.clear(x, z, floor.ceiling, hi);
        }
        c.column(x, z, hi, hi + PLATE, |_| s.ceiling);
        if let Some((up, of)) = s.lid {
            c.column(x, z, lo + up * PLATE, hi, |_| of);
            if s.glows {
                c.column(x, z, lo + up * PLATE, lo + (up + 1) * PLATE, |_| {
                    colour::TUBE
                });
            }
        }
        for &(a, b, of) in s.hangs.iter().flatten() {
            c.column(x, z, hi - b * PLATE, hi - a * PLATE, |_| of);
        }
    }
}
