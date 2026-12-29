//! Towers, and keeps, which are big ones: storeys on any outline with
//! stairs between them, and a roof or battlements on top.

use super::look::Look;
use super::mask::{Form, Mask, SIDES};
use super::works::{Of, Over, Works};
use super::*;
use crate::harbour::Frame;

/// A storey, but for a ground floor that has to come up to a wall's top.
pub const LIFT: i64 = 7;
/// The headroom kept in doorways, in courses, and over stairs, where one
/// goes up before one goes on.
pub const HEAD: i64 = 5;
pub const STAIR_HEAD: i64 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roof {
    /// Battlements, with the stairs coming out among them.
    Open,
    /// Pointed, so many courses up for each stud in.
    Cone(i64),
    /// Slopes from every side.
    Slopes,
}

/// A way through a tower's wall, on one of its floors.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    pub at: (i64, i64),
    pub size: (i64, i64),
    /// Which way one goes out through it (see [`SIDES`]).
    pub side: usize,
    pub floor: usize,
}

/// How one gets up it.
#[derive(Clone, Debug)]
pub enum Stairs {
    /// Steep ones along the sides of a square eight studs wide, from its
    /// corner: one flight for each storey that has any.
    Steep((i64, i64), Vec<Flight>),
    /// To and fro in two flights side by side, sixteen studs by four.
    Flights((i64, i64)),
}

/// How wide the square is that steep stairs go up in.
const BOX: i64 = 8;

/// A flight of steep stairs, a stud for each step, by one side of its
/// square, so far along it and maybe the other way.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    side: usize,
    back: bool,
    from: i64,
}

impl Flight {
    /// The two studs of its step `k`, in its square.
    fn step(&self, k: i64) -> [(i64, i64); 2] {
        let a = self.from
            + if self.back {
                BOX - 1 - 2 * self.from - k
            } else {
                k
            };
        [0, 1].map(|n| match self.side {
            0 => (a, n),
            1 => (a, BOX - 1 - n),
            2 => (n, a),
            _ => (BOX - 1 - n, a),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Tower {
    pub at: (i64, i64),
    pub size: (i64, i64),
    pub form: Form,
    /// How thick its walls are.
    pub thick: i64,
    /// How high the ground is that its floor's on, in courses: it's solid
    /// up to there.
    pub base: i64,
    /// Each storey's height, floor and all.
    pub lifts: Vec<i64>,
    pub roof: Roof,
    pub openings: Vec<Opening>,
    pub stairs: Option<Stairs>,
    pub keep: bool,
    pub h: u64,
}

impl Tower {
    pub fn mask(&self) -> Mask {
        Mask::form(self.form, self.at, self.size)
    }

    pub fn inside(&self) -> Mask {
        self.mask().shrunk(self.thick)
    }

    /// How high floor `f` is, in courses.
    pub fn floor_at(&self, f: usize) -> i64 {
        self.base + self.lifts[..f].iter().sum::<i64>()
    }

    /// The floors one gets to by its stairs (the top's one if it's open).
    fn climbs(&self) -> usize {
        match (&self.stairs, self.roof) {
            (None, _) => 0,
            (_, Roof::Open) => self.lifts.len(),
            _ => self.lifts.len() - 1,
        }
    }

    /// A way out of it onto what's in `onto`, on one side: two studs wide
    /// if it can be, as near its middle as there's one, and clear of those
    /// it has on that floor.
    pub fn way(&self, (side, floor): (usize, usize), onto: &Mask) -> Option<Opening> {
        let (all, inside) = (self.mask(), self.inside());
        let (dx, dz) = SIDES[side];
        let along_x = dx == 0;
        let (long, deep) = if along_x {
            self.size
        } else {
            (self.size.1, self.size.0)
        };
        let cell = |a: i64, i: i64| {
            let i = if dx + dz < 0 { i } else { deep - 1 - i };
            let (x, z) = if along_x { (a, i) } else { (i, a) };
            (self.at.0 + x, self.at.1 + z)
        };
        // Where the wall starts and ends along a line in.
        let through = |a: i64| {
            let from = (0..deep / 2).find(|&i| all.has(cell(a, i).0, cell(a, i).1))?;
            let to = (from..deep / 2).find(|&i| inside.has(cell(a, i).0, cell(a, i).1))?;
            let out = cell(a, from - 1);
            (to - from <= self.thick + 1 && onto.has(out.0, out.1)).then_some((from, to))
        };
        let of = |a: i64, n: i64, (from, to): (i64, i64)| {
            let (p, q) = (cell(a, from), cell(a + n - 1, to - 1));
            Opening {
                at: (p.0.min(q.0), p.1.min(q.1)),
                size: ((p.0 - q.0).abs() + 1, (p.1 - q.1).abs() + 1),
                side,
                floor,
            }
        };
        // (With the lintels over them, a stud longer either way.)
        let clear = |o: &Opening| {
            self.openings.iter().filter(|p| p.floor == floor).all(|p| {
                let by = |a: i64, n: i64, b: i64, m: i64| a - 1 < b + m + 1 && b - 1 < a + n + 1;
                !by(o.at.0, o.size.0, p.at.0, p.size.0) || !by(o.at.1, o.size.1, p.at.1, p.size.1)
            })
        };
        // At how many ends its lintels have wall to lie on.
        let borne = |a: i64, n: i64, (from, to): (i64, i64)| {
            let wall = |a: i64, i: i64| {
                let (x, z) = cell(a, i);
                all.has(x, z) && !inside.has(x, z)
            };
            let ends = |i: i64| wall(a - 1, i) as i64 + wall(a + n, i) as i64;
            (from..to).map(ends).min().unwrap_or(0)
        };
        // (Where a tower's round there may be no such place.)
        let wanted = [(2, 2), (1, 2), (2, 1), (1, 1), (2, 0), (1, 0)];
        wanted.into_iter().find_map(|(n, ends)| {
            (1..long - n)
                .filter_map(|a| {
                    let t = through(a)?;
                    let same = n == 1 || through(a + 1) == Some(t);
                    (same && borne(a, n, t) >= ends).then(|| (a, of(a, n, t)))
                })
                .filter(|(_, o)| clear(o))
                .min_by_key(|&(a, _)| (2 * a + n - long).abs())
                .map(|(_, o)| o)
        })
    }

    /// Give it stairs that leave its doors clear, if it's wide enough.
    pub fn climb(&mut self) {
        let inside = self.inside();
        let (w, d) = self.size;
        if self.keep {
            // As far back as there's room.
            let x = self.at.0 + (w - 16) / 2;
            let all = |z: i64| (z..z + 4).all(|j| (x..x + 16).all(|i| inside.has(i, j)));
            let back = (self.at.1..self.at.1 + d).rev().find(|&z| all(z));
            self.stairs = back.map(|z| Stairs::Flights((x, z)));
            return;
        }
        let corner = (self.at.0 + (w - BOX) / 2, self.at.1 + (d - BOX) / 2);
        let mut flights = Vec::new();
        if self.climb_from(corner, &inside, &mut flights) {
            self.stairs = Some(Stairs::Steep(corner, flights));
        }
    }

    /// Find flights for the storeys from the last of `flights` on, that
    /// leave a way on every floor between its doors and its stairs.
    fn climb_from(&self, corner: (i64, i64), inside: &Mask, flights: &mut Vec<Flight>) -> bool {
        let f = flights.len();
        let most = self.lifts.len() - (self.roof != Roof::Open) as usize;
        if f == most {
            return self.passable(corner, inside, flights, f, None);
        }
        let long = self.lifts[f] - 1;
        if long > BOX {
            return false;
        }
        let turn = rnd(self.h, 7 + f as u64) as usize;
        for k in (0..16).map(|k| (k + turn) % 16) {
            let flight = Flight {
                side: k % 4,
                back: k & 4 != 0,
                from: if k & 8 != 0 { BOX - long } else { 0 },
            };
            let fits = (0..long).all(|k| {
                let on = |(x, z): (i64, i64)| inside.has(corner.0 + x, corner.1 + z);
                flight.step(k).into_iter().all(on)
            });
            if !fits || !self.passable(corner, inside, flights, f, Some(flight)) {
                continue;
            }
            flights.push(flight);
            if self.climb_from(corner, inside, flights) {
                return true;
            }
            flights.pop();
        }
        false
    }

    /// Whether something put on `size` studs at `at` on floor `f` leaves the
    /// way clear.
    pub fn leaves_way(&self, f: usize, at: (i64, i64), size: (i64, i64)) -> bool {
        let mut inside = self.inside();
        inside.rect(at, size, false);
        match &self.stairs {
            Some(Stairs::Steep(corner, all)) => {
                self.passable(*corner, &inside, all, f, all.get(f).copied())
            }
            _ => true,
        }
    }

    /// Whether one can walk between all doors of floor `f`, where the
    /// stairs come up and where the `next` start.
    fn passable(
        &self,
        corner: (i64, i64),
        inside: &Mask,
        flights: &[Flight],
        f: usize,
        next: Option<Flight>,
    ) -> bool {
        let world = |(x, z): (i64, i64)| (corner.0 + x, corner.1 + z);
        let mut floor = inside.clone();
        let mut meet = Vec::new();
        let steps = |flight: &Flight, f: usize| {
            let long = self.lifts[f] - 1;
            let all: Vec<_> = (0..long).flat_map(|k| flight.step(k)).map(world).collect();
            all
        };
        if f > 0 {
            let hole = steps(&flights[f - 1], f - 1);
            for &(x, z) in &hole {
                floor.set(x, z, false);
            }
            // Off its last step, any way there is.
            meet.push(hole[hole.len() - 2..].to_vec());
        }
        if let Some(next) = next {
            let up = steps(&next, f);
            if up.iter().any(|&(x, z)| !floor.has(x, z)) {
                return false;
            }
            for &(x, z) in &up {
                floor.set(x, z, false);
            }
            meet.push(up[..2].to_vec());
        }
        for o in self.openings.iter().filter(|o| o.floor == f) {
            let all =
                (0..o.size.0 * o.size.1).map(|c| (o.at.0 + c % o.size.0, o.at.1 + c / o.size.0));
            // Its inner side.
            let (dx, dz) = SIDES[o.side];
            meet.push(all.filter(|&(x, z)| inside.has(x - dx, z - dz)).collect());
        }
        // (What's to be reached is next to where one walks.)
        let by = |ends: &[(i64, i64)], floor: &Mask| -> Vec<(i64, i64)> {
            let near = |&(x, z): &(i64, i64)| SIDES.map(|(i, j)| (x + i, z + j));
            let on = |p: &(i64, i64)| floor.has(p.0, p.1);
            ends.iter().flat_map(near).filter(on).collect()
        };
        let Some(first) = meet.first() else {
            return true;
        };
        let mut next = by(first, &floor);
        let mut been = Mask::of((inside.x, inside.z), (inside.w, inside.d), |_, _| false);
        while let Some((x, z)) = next.pop() {
            if !been.has(x, z) {
                been.set(x, z, true);
                next.extend(by(&[(x, z)], &floor));
            }
        }
        meet.iter().all(|m| !by(m, &been).is_empty())
    }

    /// Stairs from floor `f` to the next.
    fn flight(&self, b: &mut Works, f: usize, c: Colour) {
        let (n, y) = (self.lifts[f] - 1, self.floor_at(f) * COURSE);
        let at = match &self.stairs {
            Some(Stairs::Steep(corner, flights)) => {
                return steep(b, (*corner, y), &flights[f], n, c);
            }
            Some(Stairs::Flights((x, z))) if f.is_multiple_of(2) => (*x, z + 2, 2),
            Some(Stairs::Flights((x, z))) => (x + 12, *z, -2),
            None => return,
        };
        let at = |k: i64| (at.0 + at.2 * k, at.1);
        for k in 0..n {
            let (p, y) = (at(k), y + k * COURSE);
            // Each lies half on the one before.
            let q = if k + 1 < n { at(k + 1) } else { p };
            let (x, z) = (p.0.min(q.0), p.1.min(q.1));
            if p == q {
                b.put("brick_2x2", (x, y, z), 0, c);
            } else {
                b.put("brick_2x4", (x, y, z), (p.1 == q.1) as u8, c);
            }
        }
        for k in 0..n {
            let (x, z) = at(k);
            b.keep((x, y + (k + 1) * COURSE, z), (2, STAIR_HEAD * COURSE, 2));
        }
        // And where they come out.
        let (x, z) = at(n);
        b.keep((x, y + (n + 1) * COURSE, z), (2, HEAD * COURSE, 2));
    }

    fn doorways(&self, b: &mut Works, look: &Look) {
        for o in &self.openings {
            let y = self.floor_at(o.floor) * COURSE;
            // (The ground floor's plates are laid through it.)
            let sill = if o.floor == 0 { PLATE } else { 0 };
            let ((x, z), (w, d)) = (o.at, o.size);
            b.keep((x, y + sill, z), (w, HEAD * COURSE - sill, d));
            let (dx, dz) = SIDES[o.side];
            // (And two studs further in.)
            let inner = match (dx, dz) {
                (0, -1) => ((x, z + d), (w, 2)),
                (0, _) => ((x, z - 2), (w, 2)),
                (-1, _) => ((x + w, z), (2, d)),
                _ => ((x - 2, z), (2, d)),
            };
            let at = (inner.0.0, y + sill, inner.0.1);
            b.keep(at, (inner.1.0, HEAD * COURSE - sill, inner.1.1));
            // A lintel over each row of it.
            let y = y + HEAD * COURSE;
            let wide = if dx == 0 { w } else { d };
            let name = if wide == 2 { "arch_1x4" } else { "brick_1x3" };
            for k in 0..if dx == 0 { d } else { w } {
                let (at, yaw) = if dx == 0 {
                    ((x - 1, y, z + k), 1)
                } else {
                    ((x + k, y, z - 1), 0)
                };
                if b.try_put(name, at, yaw, look.trim) {
                    continue;
                }
                // Where the wall's round there may be stairs behind it: from
                // one side or the other, then.
                for by in [0, wide] {
                    let (x, y, z) = at;
                    let at = if dx == 0 {
                        (x + by, y, z)
                    } else {
                        (x, y, z + by)
                    };
                    b.try_put("brick_1x2", at, yaw, look.trim);
                }
            }
        }
    }

    /// Panes two courses high in the middle of each side of a storey, and
    /// on a keep all along it.
    fn windows(&self, b: &mut Works, f: usize) {
        let (all, inside) = (self.mask(), self.inside());
        let (w, d) = self.size;
        let y = (self.floor_at(f) + 2) * COURSE;
        let mut pane = |x: i64, z: i64, side: usize| {
            // Through the whole wall, but not through anything in the way.
            let (dx, dz) = SIDES[side];
            let row: Vec<_> = (0..w.max(d) / 2)
                .map(|n| (x - dx * n, z - dz * n))
                .skip_while(|&(x, z)| !all.has(x, z))
                .take_while(|&(x, z)| !inside.has(x, z))
                .collect();
            let clear = |&(x, z): &(i64, i64)| b.free((x, z), (y, y + 2 * COURSE));
            if row.len() as i64 > self.thick + 1 || !row.iter().all(clear) {
                return;
            }
            for &(x, z) in &row {
                for k in 0..2 {
                    b.put("brick_1x1", (x, y + k * COURSE, z), 0, colour::GLASS);
                }
            }
        };
        let every = if self.keep { 5 } else { 100 };
        for (side, long) in [(0, w), (1, w), (2, d), (3, d)] {
            let mid = long / 2 - (f as i64 % 2);
            for a in (3..long - 3).filter(|a| (a - mid) % every == 0) {
                let (x, z) = match side {
                    0 => (a, 0),
                    1 => (a, d - 1),
                    2 => (0, a),
                    _ => (w - 1, a),
                };
                pane(self.at.0 + x, self.at.1 + z, side);
            }
        }
    }

    /// All of it but what's inside.
    pub fn build(&self, b: &mut Works, look: &Look) {
        let (all, inside) = (self.mask(), self.inside());
        let ring = all.without(&inside);
        if self.stairs.is_some() {
            for f in 0..self.climbs() {
                self.flight(b, f, look.stone);
            }
        }
        self.doorways(b, look);
        b.courses(&all, 0, self.base, look.stone);
        let y = self.base * COURSE;
        let mut ground = inside.clone();
        for o in self.openings.iter().filter(|o| o.floor == 0) {
            ground.rect(o.at, o.size, true);
        }
        let boards = |f: usize| match (self.keep, f % 3) {
            (_, 0) => look.paving,
            (true, 1) => colour::PLANKS,
            _ => colour::PLANKS_DARK,
        };
        b.lay(&ground, y, (Of::Plate, false), |_, _| Some(boards(0)));
        for f in 0..self.lifts.len() {
            let (y, n) = (self.floor_at(f) * COURSE, self.lifts[f] - 1);
            self.windows(b, f);
            // The first courses are of a darker stone.
            if f == 0 && self.keep {
                let y = b.courses(&ring, y, 1, look.trim);
                b.courses(&ring, y, n - 1, look.stone);
            } else {
                b.courses(&ring, y, n, look.stone);
            }
            let over = boards(f + 1);
            let last = f + 1 == self.lifts.len();
            // (A pointed roof's eaves stand out by a stud.)
            let (x, z) = (self.at.0 - 1, self.at.1 - 1);
            let deck = match self.roof {
                Roof::Cone(_) if last => {
                    Mask::form(self.form, (x, z), (self.size.0 + 2, self.size.1 + 2))
                }
                _ => all.clone(),
            };
            b.floor(&deck, y + n * COURSE, look.stone, |x, z| {
                if !all.has(x, z) {
                    look.roof
                } else if !inside.has(x, z) {
                    look.trim
                } else if last {
                    look.stone
                } else {
                    over
                }
            });
        }
        self.top(b, look);
    }

    fn top(&self, b: &mut Works, look: &Look) {
        let y = self.floor_at(self.lifts.len()) * COURSE;
        let ((x, z), (w, d)) = (self.at, self.size);
        match self.roof {
            Roof::Open => {
                let ring = self.mask().ring(1);
                battlements(b, &ring, y, look, |i, j| {
                    ((i - x) / 2 + (j - z) / 2) % 2 == 0
                });
                if self.keep && self.form == Form::Square {
                    for (i, j) in [(0, 0), (w - 4, 0), (0, d - 4), (w - 4, d - 4)] {
                        let at = |up: i64| (x + i, y + up * COURSE, z + j);
                        // (The battlements leave its corners to these.)
                        for k in 0..3 {
                            b.try_put("round_brick_4x4", at(k), 0, look.stone);
                        }
                        b.try_put("cone_4x4", at(3), 0, look.roof);
                    }
                }
            }
            Roof::Cone(steep) => {
                // How its bricks fall in a round isn't always so that all
                // hold on to those under them: laid another way they do.
                const WAYS: usize = 16;
                let (cone, up) = (0..WAYS)
                    .find_map(|way| {
                        let mut on = b.part((x, z), (w, w));
                        on.over = if way < WAYS / 2 {
                            Over::None
                        } else {
                            Over::All
                        };
                        let up = cone(&mut on, (self.form, w), steep, way, look);
                        if way + 1 == WAYS {
                            on.settle(0, 0);
                        }
                        on.holds().then_some((on, up))
                    })
                    .expect("what's loose is gone at last");
                let at = Frame {
                    x,
                    z,
                    w,
                    d: w,
                    turn: 0,
                };
                let from = b.b.out.len();
                b.adopt(cone, at, y);
                // (By another tower its eaves may have had no room.)
                b.settle(from, y);
                let mid = w / 2 - 1;
                // (Its point isn't joined to all it's on: it holds nothing.)
                b.try_put(
                    "cone_4x4x2",
                    (x + mid - 1, y + up, z + mid - 1),
                    0,
                    look.roof,
                );
                flag(b, (x + mid, y + up + 2 * COURSE, z + mid), look);
            }
            Roof::Slopes => pyramid(b, (x, y, z), (w, d), look),
        }
    }
}

/// A roof of rings, `n` studs wide at first and `steep` courses each, laid in
/// one of some ways, but for its point; returns how high it is. It's hollow, so that light
/// comes right up to all of it (see [`Over`]).
fn cone(b: &mut Works, (form, w): (Form, i64), steep: i64, way: usize, look: &Look) -> i64 {
    let mut y = 0;
    let (mut n, mut i) = (w, 0);
    while n > 4 {
        let part = |k: i64| Mask::form(form, (i + k, i + k), (n - 2 * k, n - 2 * k));
        let ring = match way / 4 % 2 {
            0 => part(0).without(&part(2)),
            _ if n > 6 => part(0).without(&part(3)),
            _ => part(0),
        };
        // Those of its straight sides first in some, across all of it.
        let straight = Mask::of((i, i), (n, n), |a, c| {
            let (p, q) = ((a - i).min(i + n - 1 - a), (c - i).min(i + n - 1 - c));
            ring.has(a, c) && (p < 2 && q >= n / 2 - 2 || q < 2 && p >= n / 2 - 2)
        });
        for k in 0..steep {
            if way & 2 != 0 && (k + i) % 2 == 0 {
                b.courses(&straight, y, 1, look.roof);
            }
            let turn = (y / COURSE + way as i64) % 2 == 1;
            b.lay(&ring, y, (Of::Brick, turn), |_, _| Some(look.roof));
            y += COURSE;
        }
        (n, i) = (n - 2, i + 1);
    }
    y
}

/// The `n` steps of a steep flight, each half on the one before, and the
/// room to go up them.
fn steep(b: &mut Works, (corner, y): ((i64, i64), i64), flight: &Flight, n: i64, c: Colour) {
    let cells = |k: i64| {
        let [p, q] = flight.step(k).map(|(x, z)| (corner.0 + x, corner.1 + z));
        ((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1)))
    };
    for k in 0..n {
        let (lo, hi) = cells(k);
        let (lo2, hi2) = cells((k + 1).min(n - 1));
        let (x, z) = (lo.0.min(lo2.0), lo.1.min(lo2.1));
        let at = (x, y + k * COURSE, z);
        if k + 1 < n {
            debug_assert!(hi.0.max(hi2.0) == x + 1 && hi.1.max(hi2.1) == z + 1);
            b.put("brick_2x2", at, 0, c);
        } else {
            b.put("brick_1x2", at, (hi.0 > lo.0) as u8, c);
        }
    }
    for k in 0..n {
        let ((x, z), (x1, z1)) = cells(k);
        let at = (x, y + (k + 1) * COURSE, z);
        b.keep(at, (x1 - x + 1, STAIR_HEAD * COURSE, z1 - z + 1));
    }
}

/// A course of wall and the merlons on it, where `up` says, on `ring`.
pub fn battlements(b: &mut Works, ring: &Mask, y: i64, look: &Look, up: impl Fn(i64, i64) -> bool) {
    b.courses(ring, y, 1, look.stone);
    let turn = (y / COURSE) % 2 == 0;
    b.lay(ring, y + COURSE, (Of::Brick, turn), |x, z| {
        up(x, z).then_some(look.trim)
    });
}

/// A pole with a flag on it.
pub fn flag(b: &mut Works, (x, y, z): (i64, i64, i64), look: &Look) {
    for k in 0..3 {
        b.try_put("round_brick_1x1", (x, y + k * COURSE, z), 0, colour::METAL);
    }
    for (k, long, c) in [(3, "brick_1x3", look.second), (4, "brick_1x3", look.banner)] {
        b.try_put(long, (x, y + k * COURSE, z), 1, c);
    }
    b.try_put("cone_1x1", (x, y + 5 * COURSE, z), 0, colour::GOLD);
}

/// Slopes from all four sides over `w` × `d` studs, up to a point or a
/// ridge.
pub fn pyramid(b: &mut Works, (x, y, z): (i64, i64, i64), (w, d): (i64, i64), look: &Look) {
    let c = look.roof;
    let (mut i, mut y) = (0, y);
    while w.min(d) - 2 * i >= 4 {
        let (x0, z0, w, d) = (x + i, z + i, w - 2 * i, d - 2 * i);
        // (As it comes a corner's low towards high x and high z.)
        for (p, q, yaw) in [
            (x0 + w - 2, z0 + d - 2, 0),
            (x0 + w - 2, z0, 1),
            (x0, z0, 2),
            (x0, z0 + d - 2, 3),
        ] {
            b.put("slope_corner_2x2", (p, y, q), yaw, c);
        }
        for (long, side) in [(w - 4, 0), (w - 4, 2), (d - 4, 1), (d - 4, 3)] {
            let mut k = 0;
            while k < long {
                let n = [4, 2, 1].into_iter().find(|&n| n <= long - k);
                let n = n.expect("1 fits");
                let at = match side {
                    0 => (x0 + 2 + k, y, z0 + d - 2),
                    2 => (x0 + 2 + k, y, z0),
                    1 => (x0 + w - 2, y, z0 + 2 + k),
                    _ => (x0, y, z0 + 2 + k),
                };
                b.put(&format!("slope_{n}x2"), at, side, c);
                k += n;
            }
        }
        (i, y) = (i + 1, y + COURSE);
    }
    let ridge = Mask::of((x + i, z + i), (w - 2 * i, d - 2 * i), |_, _| true);
    b.lay(&ridge, y, (Of::Brick, false), |_, _| Some(c));
    flag(b, (x + w / 2 - 1, y + COURSE, z + d / 2 - 1), look);
}
