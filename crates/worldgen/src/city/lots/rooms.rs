//! What's in a city's buildings: stairs from storey to storey, and what
//! people who live and work there have about them.
//!
//! All is in the lot's own studs, like its bodies (`look.rs`). What's on
//! the ground stands in gaps in its tiles, and on what's over that on the
//! deck's studs.

use super::*;
use crate::realms::rooms::{Thing, thing};

/// How many steps there are from storey to storey, each a course high.
const STEPS: i64 = 6;
/// How wide they are, and how much floor there is where they come up.
const WIDE: i64 = 2;

/// A box of studs: from, and how many each way.
#[derive(Clone, Copy, Debug)]
pub(super) struct Area {
    pub(super) x: i64,
    pub(super) z: i64,
    pub(super) w: i64,
    pub(super) d: i64,
}

impl Area {
    pub(super) fn holds(&self, x: i64, z: i64) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.z..self.z + self.d).contains(&z)
    }

    fn inside(b: &Body) -> Self {
        Self {
            x: b.x + 1,
            z: b.z + 1,
            w: b.w - 2,
            d: b.d - 2,
        }
    }

    fn meets(&self, o: &Self) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.z < o.z + o.d && o.z < self.z + self.d
    }

    fn grown(&self, by: i64) -> Self {
        Self {
            x: self.x - by,
            z: self.z - by,
            w: self.w + 2 * by,
            d: self.d + 2 * by,
        }
    }
}

/// Where a building's stairs are, in the same place on all its storeys: two
/// flights beside each other, up one and up the other in turns, each the other
/// way, so that one begins where the last ends.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    x: i64,
    z: i64,
    along_x: bool,
    /// How deep the first step is, to get onto it from beside it, and how
    /// deep the others are.
    tread: (i64, i64),
}

impl Core {
    /// In what's the highest of `bodies`, whose storeys all stand over each
    /// other, if there's room in it, and more than one storey.
    pub(super) fn of(bodies: &[Body]) -> Option<Self> {
        let top = bodies.last()?;
        let Make::Storeys(n) = top.make else {
            return None;
        };
        if top.up / STOREY + n < 2 {
            return None;
        }
        let room = Area::inside(top);
        // (With floor before it, to walk about on.)
        let fits = |tread: (i64, i64), along_x: bool| {
            let (long, deep) = if along_x {
                (room.w, room.d)
            } else {
                (room.d, room.w)
            };
            long >= Self::long(tread) && deep >= 2 * WIDE + 2
        };
        // The easiest that fits.
        let ways = [(2, 2), (2, 1), (1, 1)];
        let (tread, along_x) = (ways.into_iter())
            .flat_map(|t| [(t, true), (t, false)])
            .find(|&(t, x)| fits(t, x))?;
        // At the back, clear of the door.
        let z = room.z + room.d;
        let long = Self::long(tread);
        Some(if along_x {
            Self {
                x: room.x,
                z: z - 2 * WIDE,
                along_x,
                tread,
            }
        } else {
            Self {
                x: room.x + room.w - 2 * WIDE,
                z: z - long,
                along_x,
                tread,
            }
        })
    }

    fn long(tread: (i64, i64)) -> i64 {
        Self::from(tread, STEPS + 1) + WIDE
    }

    /// Where step `k` begins, along the flight.
    fn from(tread: (i64, i64), k: i64) -> i64 {
        if k == 0 {
            0
        } else {
            tread.0 + (k - 1) * tread.1
        }
    }

    /// What's from `i`, `n` studs along the flight up from storey `g`.
    fn part(&self, g: i64, i: i64, n: i64) -> Area {
        let back = g.rem_euclid(2);
        let i = if back == 1 {
            Self::long(self.tread) - i - n
        } else {
            i
        };
        let j = back * WIDE;
        let (x, z, w, d) = if self.along_x {
            (self.x + i, self.z + j, n, WIDE)
        } else {
            (self.x + j, self.z + i, WIDE, n)
        };
        Area { x, z, w, d }
    }

    /// All it takes up of a storey.
    pub(super) fn area(&self) -> Area {
        let long = Self::long(self.tread);
        let (w, d) = if self.along_x {
            (long, 2 * WIDE)
        } else {
            (2 * WIDE, long)
        };
        Area {
            x: self.x,
            z: self.z,
            w,
            d,
        }
    }

    /// What's open over the flight up from storey `g`, for heads.
    pub(super) fn hole(&self, g: i64) -> Area {
        let from = Self::from(self.tread, 1) - 1;
        self.part(g, from, Self::from(self.tread, STEPS + 1) - from)
    }

    fn climb(&self, b: &mut Build, y: i64, g: i64) {
        for k in 0..STEPS {
            // (Each reaches under the next, which it holds.)
            let from = Self::from(self.tread, k);
            let at = self.part(g, from, Self::from(self.tread, k + 2) - from);
            b.fill(
                (at.x * STUD, y + k * COURSE, at.z * STUD),
                (at.w, at.d),
                false,
                colour::LIGHT_GREY,
            );
        }
    }
}

/// What a storey is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    Entrance,
    Work,
    Trade,
    Living,
    Sleeping,
    /// A flat or two, all on one storey.
    Flat,
    Making,
    Church,
}

impl For {
    fn of(lot: &Lot, body: &Body, g: i64) -> Self {
        // (Some towers are lived in.)
        let homes = lot.what == What::Tower && chance(lot.hash, 80, 35);
        match lot.what {
            _ if matches!(body.door, Door::Shop(_)) && g == 0 => Self::Trade,
            What::Works => Self::Making,
            What::Church => Self::Church,
            What::Tower | What::Offices if g == 0 => Self::Entrance,
            What::Tower if homes => Self::Flat,
            What::Tower | What::Offices => Self::Work,
            What::Flats => Self::Flat,
            _ if g == 0 => Self::Living,
            _ => Self::Sleeping,
        }
    }

    fn things(self) -> &'static [Thing] {
        use Thing::*;
        match self {
            Self::Entrance => &[Sofa, Plant, Desk, Chairs, Vending, Cooler],
            Self::Work => &[Desk, Cabinets, Desk, Plant, Desk, Cooler, Chairs, Boxes],
            Self::Trade => &[Shelves, Shelves, Vending, Shelves, Boxes, Cabinets],
            Self::Living => &[Sofa, Sink, Armchair, Dresser, Plant],
            Self::Sleeping => &[Bed, Wardrobe, Dresser, Desk, Plant],
            Self::Flat => &[Bed, Sofa, Sink, Wardrobe, Dresser, Armchair, Plant],
            Self::Making => &[Boiler, Pump, Switchgear, Boxes, Shelves, Boxes],
            Self::Church => &[],
        }
    }
}

/// A storey as it's furnished: which of its studs are free still.
struct Room {
    at: Area,
    free: Vec<bool>,
}

impl Room {
    fn new(at: Area) -> Self {
        let free = vec![true; (at.w * at.d).max(0) as usize];
        Self { at, free }
    }

    fn index(&self, x: i64, z: i64) -> Option<usize> {
        let at = &self.at;
        (at.holds(x, z)).then(|| ((z - at.z) * at.w + x - at.x) as usize)
    }

    fn studs(a: Area) -> impl Iterator<Item = (i64, i64)> {
        (a.z..a.z + a.d).flat_map(move |z| (a.x..a.x + a.w).map(move |x| (x, z)))
    }

    fn take(&mut self, a: Area) {
        for (x, z) in Self::studs(a) {
            if let Some(k) = self.index(x, z) {
                self.free[k] = false;
            }
        }
    }

    fn is_free(&self, a: Area) -> bool {
        Self::studs(a).all(|(x, z)| self.index(x, z).is_some_and(|k| self.free[k]))
    }

    /// Something against wall `side` (by quarter turns from low z), `from` studs
    /// along that.
    fn by_wall(&self, side: u8, from: i64, (w, d): (i64, i64)) -> Area {
        let a = &self.at;
        match side {
            0 => Area {
                x: a.x + from,
                z: a.z,
                w,
                d,
            },
            1 => Area {
                x: a.x,
                z: a.z + from,
                w: d,
                d: w,
            },
            2 => Area {
                x: a.x + from,
                z: a.z + a.d - d,
                w,
                d,
            },
            _ => Area {
                x: a.x + a.w - d,
                z: a.z + from,
                w: d,
                d: w,
            },
        }
    }
}

/// What a building is inside.
pub(super) struct Inside<'a> {
    pub(super) wg: &'a WorldGen,
    pub(super) lot: &'a Lot,
    /// None in ruins: what was in them is gone (`gut`).
    pub(super) core: Option<Core>,
    /// Where skybridges come in: which storey, and the floor by them.
    pub(super) gaps: Vec<(i64, Area)>,
}

impl Inside<'_> {
    /// Whether there's an opening in the wall at (x, z) on storey `g`.
    pub(super) fn is_open(&self, g: i64, x: i64, z: i64) -> bool {
        self.gaps.iter().any(|(s, a)| *s == g && a.holds(x, z))
    }

    /// What's on storey `g`, which is in `body`, on a floor at `y`.
    pub(super) fn furnish(&self, body: &Body, g: i64, y: i64) -> Vec<Piece> {
        let mut b = Build::new(&self.wg.structures);
        if self.lot.below {
            return b.out;
        }
        let at = Area::inside(body);
        let mut room = Room::new(at);
        if let Some(core) = &self.core {
            let last = self.storeys();
            if g + 1 < last {
                core.climb(&mut b, y, g);
            }
            room.take(core.area().grown(2));
        }
        let h = rnd(self.lot.hash, (600 + g) as u64);
        if g == 0 {
            // The way in.
            let wide = if matches!(body.make, Make::Hall(_)) {
                8
            } else {
                4
            };
            room.take(Area {
                x: body.x + (body.w - wide) / 2,
                z: at.z,
                w: wide,
                d: 4,
            });
        }
        for (_, a) in self.gaps.iter().filter(|(s, _)| *s == g) {
            room.take(a.grown(3));
        }
        let what = For::of(self.lot, body, g);
        if what == For::Church {
            pews(&mut b, at, y);
            return b.out;
        }
        if what == For::Flat {
            self.divide(&mut b, &mut room, y);
        }
        self.fill(&mut b, &mut room, what, (y, h));
        b.out
    }

    fn storeys(&self) -> i64 {
        let of = |b: &Body| match b.make {
            Make::Storeys(n) => b.up / STOREY + n,
            _ => 1,
        };
        self.lot.bodies().last().map_or(1, of)
    }

    /// Walls between flats, with a way through each.
    fn divide(&self, b: &mut Build, room: &mut Room, y: i64) {
        let at = room.at;
        for x in (at.x + 11..at.x + at.w - 8).step_by(12) {
            let wall = Area { x, w: 1, ..at };
            if !room.is_free(wall) {
                continue;
            }
            let (door, n) = (at.d / 2 - 1, 3);
            for c in 0..STEPS {
                let mut run = |from: i64, n: i64| {
                    let at = (x * STUD, y + c * COURSE, (at.z + from) * STUD);
                    b.fill(at, (1, n), false, colour::CREAM);
                };
                if c < STEPS - 1 {
                    run(0, door);
                    run(door + n, at.d - door - n);
                } else {
                    run(0, at.d);
                }
            }
            room.take(wall);
            room.take(Area {
                x: x - 2,
                z: at.z + door,
                w: 5,
                d: n,
            });
        }
    }

    /// Things along the walls, and desks in the middle of large offices.
    fn fill(&self, b: &mut Build, room: &mut Room, what: For, (y, h): (i64, u64)) {
        let things = what.things();
        // (No more than gives the look of it: there are many storeys.)
        let most = (room.at.w * room.at.d / 45).clamp(2, 7);
        let mut n = 0;
        let mut set = |room: &mut Room, t: Thing, a: Area, turn: u8, k: u64| {
            if n == most || !room.is_free(a) {
                return false;
            }
            n += 1;
            // (With room to get by.)
            room.take(a.grown(2));
            let (w, d) = t.size();
            let (x, z) = (a.x, a.z);
            let mut own = Build::new(&self.wg.structures);
            let h = rnd(h, 700 + k);
            thing(&mut own, t, (y, h, chance(h, 1, 40)));
            Frame { x, z, w, d, turn }.turn(&mut own);
            b.out.append(&mut own.out);
            true
        };
        if what == For::Work {
            let at = room.at;
            for z in (at.z + 4..at.z + at.d - 8).step_by(9) {
                for x in (at.x + 4..at.x + at.w - 8).step_by(9) {
                    let k = ((z - at.z) * 64 + x - at.x) as u64;
                    let turn = (rnd(h, k) % 2 * 2) as u8;
                    let (w, d) = Thing::Desk.size();
                    set(room, Thing::Desk, Area { x, z, w, d }, turn, k);
                }
            }
        }
        // One of each in turn, where it first fits from somewhere on.
        for k in 0..2 * things.len() as u64 {
            let t = things[((k + h % things.len() as u64) % things.len() as u64) as usize];
            let side = (rnd(h, k) % 4) as u8;
            for side in (0..4).map(|s| (side + s) % 4) {
                let (w, d) = t.size();
                let long = if side.is_multiple_of(2) {
                    room.at.w
                } else {
                    room.at.d
                };
                let spots = long - w + 1;
                if spots <= 0 {
                    continue;
                }
                let from = range(h, 40 + k, 0, spots);
                let mut all = (0..spots).map(|i| (from + i) % spots);
                if all.any(|i| {
                    let a = room.by_wall(side, i, (w, d));
                    set(room, t, a, side, 2000 + k)
                }) {
                    break;
                }
            }
        }
    }
}

/// Rows of benches either side of the way up the middle.
fn pews(b: &mut Build, at: Area, y: i64) {
    let n = (at.w - 4) / 2;
    for z in (at.z + 4..at.z + at.d - 1).step_by(3) {
        for x in [at.x, at.x + at.w - n] {
            let wood = colour::REDDISH_BROWN;
            b.fill((x * STUD, y, z * STUD), (n, 1), false, wood);
        }
    }
}

/// Lay a ground floor's tiles, but for where `things` stand.
pub(super) fn tiles(b: &mut Build, body: &Body, y: i64, things: &[Piece], c: Colour) {
    let at = Area::inside(body);
    let mut room = Room::new(at);
    for &(p, shape, o, _) in things.iter().filter(|p| p.0.y == y) {
        let size = b.s.size(shape, o).as_i64vec3();
        let up = |v: i64| (v + STUD - 1).div_euclid(STUD);
        let (x, z) = (p.x.div_euclid(STUD), p.z.div_euclid(STUD));
        room.take(Area {
            x,
            z,
            w: up(p.x + size.x) - x,
            d: up(p.z + size.z) - z,
        });
    }
    let corner = (at.x * STUD, y, at.z * STUD);
    b.cover(corner, (at.w, at.d), &mut room.free, ("tile", TILES), c);
}

/// A way from one building to the next, high over what's between them.
#[derive(Clone, Copy, Debug)]
pub struct Bridge {
    /// What's between the two walls, in the world's studs.
    at: Rect,
    along_x: bool,
    /// Its floor.
    y: i64,
    storey: i64,
    /// Which of the block's lots it joins.
    lots: [usize; 2],
    look: Look,
}

/// How wide they are, with their glass.
const BRIDGE: i64 = 6;

/// The skybridges between a block's buildings.
pub fn bridges(lots: &[Lot]) -> Vec<Bridge> {
    let mut out = Vec::new();
    for (i, a) in lots.iter().enumerate() {
        for (j, b) in lots.iter().enumerate().skip(i + 1) {
            let high = |l: &Lot| matches!(l.what, What::Tower | What::Offices) && !l.below;
            let joined = |k: usize| out.iter().any(|o: &Bridge| o.lots.contains(&k));
            if !high(a) || !high(b) || a.y != b.y || joined(i) || joined(j) {
                continue;
            }
            let h = mix(a.hash ^ b.hash.rotate_left(17));
            if !chance(h, 0, 85) {
                continue;
            }
            // (With no other building in its way.)
            let free = |bridge: &Bridge| {
                let others = lots.iter().enumerate().filter(|&(k, _)| k != i && k != j);
                let Rect { x, z, w, d } = bridge.at;
                !others
                    .into_iter()
                    .any(|(_, l)| l.at.meets((x, x + w), (z, z + d)))
            };
            out.extend(Bridge::between((i, a), (j, b), h).filter(free));
        }
    }
    out
}

impl Bridge {
    fn between((i, a): (usize, &Lot), (j, b): (usize, &Lot), h: u64) -> Option<Self> {
        // From the fourth storey up, and not off a roof's edge.
        let on = |l: &Lot, s: i64| {
            let all = l.bodies();
            let b = all.iter().find(|b| {
                let Make::Storeys(n) = b.make else {
                    return false;
                };
                let from = b.up / STOREY;
                (from + (from > 0) as i64..from + n).contains(&s)
            })?;
            Some(l.placed((b.x, b.z), (b.w, b.d)))
        };
        let pairs: Vec<(i64, Rect, Rect)> = (3..a.storeys.min(b.storeys))
            .filter_map(|s| Some((s, on(a, s)?, on(b, s)?)))
            .collect();
        if pairs.is_empty() {
            return None;
        }
        let (storey, p, q) = pairs[(rnd(h, 1) % pairs.len() as u64) as usize];
        // What's between two stretches, and what they've in common.
        let gap = |p: (i64, i64), q: (i64, i64)| (p.1.min(q.1), p.0.max(q.0));
        let common = |p: (i64, i64), q: (i64, i64)| (p.0.max(q.0) + 2, p.1.min(q.1) - 2);
        let (xs, zs) = (|r: &Rect| (r.x, r.x + r.w), |r: &Rect| (r.z, r.z + r.d));
        for along_x in [true, false] {
            let (g, c) = if along_x {
                (gap(xs(&p), xs(&q)), common(zs(&p), zs(&q)))
            } else {
                (gap(zs(&p), zs(&q)), common(xs(&p), xs(&q)))
            };
            let (long, room) = (g.1 - g.0, c.1 - c.0);
            if !(3..=32).contains(&long) || room < BRIDGE {
                continue;
            }
            let by = |side: i64| {
                let (x, z, w, d) = if along_x {
                    (g.0, side, long, BRIDGE)
                } else {
                    (side, g.0, BRIDGE, long)
                };
                Self {
                    at: Rect { x, z, w, d },
                    along_x,
                    y: a.y + storey * STOREY,
                    storey,
                    lots: [i, j],
                    look: a.look,
                }
            };
            // As near the middle as it's clear of both buildings' stairs.
            let clear = |bridge: &Self| {
                [(i, a), (j, b)].into_iter().all(|(k, l)| {
                    let stairs = Core::of(&l.bodies()).map(|c| c.area().grown(2));
                    let (_, way) = bridge.gap(k, l).expect("it joins them");
                    !stairs.is_some_and(|s| s.meets(&way))
                })
            };
            let mut sides: Vec<i64> = (c.0..=c.1 - BRIDGE).collect();
            sides.sort_by_key(|s| (2 * s + BRIDGE - c.0 - c.1).abs());
            if let Some(bridge) = sides.into_iter().map(by).find(clear) {
                return Some(bridge);
            }
        }
        None
    }

    /// Whether it leads to lot `k` of its block.
    pub fn joins(&self, k: usize) -> bool {
        self.lots.contains(&k)
    }

    /// The walk, with the thickness of a wall at both ends.
    fn walk(&self) -> Rect {
        let Rect { x, z, w, d } = self.at;
        if self.along_x {
            Rect {
                x: x - 1,
                z: z + 1,
                w: w + 2,
                d: d - 2,
            }
        } else {
            Rect {
                x: x + 1,
                z: z - 1,
                w: w - 2,
                d: d + 2,
            }
        }
    }

    /// Where it comes into lot `k` of its block, as `Inside::gaps` has it.
    pub(super) fn gap(&self, k: usize, lot: &Lot) -> Option<(i64, Area)> {
        self.joins(k).then(|| {
            let (w, d) = lot.size();
            let (x, z, turn) = (lot.at.x, lot.at.z, lot.turn);
            let f = Frame { x, z, w, d, turn };
            let r = self.walk();
            let (a, b) = (f.find(r.x, r.z), f.find(r.x + r.w - 1, r.z + r.d - 1));
            let (x, z) = (a.0.min(b.0), a.1.min(b.1));
            let (w, d) = ((a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1);
            (self.storey, Area { x, z, w, d })
        })
    }

    /// Its bricks: a floor of two layers, the upper one lying on both
    /// buildings' own, glass either side, and a roof.
    pub fn build(&self, b: &mut Build) {
        let Rect { x, z, w, d } = self.at;
        let Look { glass, trim, .. } = self.look;
        b.fill((x * STUD, self.y - PLATE, z * STUD), (w, d), true, trim);
        let r = self.walk();
        b.fill((r.x * STUD, self.y, r.z * STUD), (r.w, r.d), true, trim);
        for c in 0..5 {
            let y = self.y + c * COURSE;
            // (The lowest of trim, to see where one walks.)
            let of = if c == 0 { trim } else { glass };
            for side in [0, BRIDGE - 1] {
                let (x, z, w, d) = if self.along_x {
                    (x, z + side, w, 1)
                } else {
                    (x + side, z, 1, d)
                };
                b.fill((x * STUD, y, z * STUD), (w, d), false, of);
            }
        }
        let y = self.y + 5 * COURSE;
        towns::deck(b, x * STUD, y, z * STUD, w, d, trim);
    }

    /// From, to and the colour of what's seen of it from afar.
    pub fn boxes(&self) -> [(I64Vec3, I64Vec3, Colour); 3] {
        let Rect { x, z, w, d } = self.at;
        let part = |from: i64, to: i64, c: Colour| {
            (
                I64Vec3::new(x * STUD, self.y + from, z * STUD),
                I64Vec3::new((x + w) * STUD, self.y + to, (z + d) * STUD),
                c,
            )
        };
        let Look { glass, trim, .. } = self.look;
        let top = 5 * COURSE;
        [
            part(-PLATE, COURSE, trim),
            part(COURSE, top, glass),
            part(top, top + 2 * PLATE, trim),
        ]
    }
}
