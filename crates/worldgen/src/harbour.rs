//! What's built out over the sea (§10): jetties and piers on piles down to
//! the sea bed, the boats moored at them, cranes, and a lighthouse on a
//! pier's end. Cities have such docks along their shores (`city`), and
//! harbour towns theirs (`towns`).
//!
//! A freighter is built with its pier. The smaller boats aren't part of the
//! world's bricks: they're constructs, afloat and tied up (`Berth`), which
//! the server puts out when someone comes near.
//!
//! A stretch of docks is laid out by itself, its front (z = 0) along the
//! shore, in studs, then turned to face the way it should.

use glam::{I64Vec3, IVec3};

use super::features::{Build, Piece, light_tower};
use super::kept::Kept;
use super::noise::mix;
use super::structures::column_top;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen, biome, roads, towns};
use superbrick_common::cable::{self, Cable, CableKind, Mooring};
use superbrick_common::colour;
use superbrick_common::lattice::UnitBox;
use superbrick_common::orientation::Orientation;
use superbrick_common::shape::{BrickKind, Colour, ShapeRegistry};
use superbrick_common::world::Brick;

/// How high a quay stands over the sea: on a sheltered shore, and by a
/// great ocean, whose waves run higher.
const QUAY: f64 = (4 * COURSE) as f64;
const HIGH: f64 = (10 * COURSE) as f64;
/// No pile's longer than this.
const DEEPEST: i64 = 60 * COURSE;
/// A jib crane's tower.
const CRANE: i64 = 16;

/// The lowest that ground's built up to by the sea at (x, z) (units).
pub fn quay(seed: u64, x: f64, z: f64) -> f64 {
    SEA_LEVEL as f64 + QUAY + (HIGH - QUAY) * biome::vastness(seed, x, z)
}

fn rnd(h: u64, k: u64) -> u64 {
    mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

fn chance(h: u64, k: u64, percent: u64) -> bool {
    rnd(h, k) % 100 < percent
}

fn pick<T: Copy>(h: u64, k: u64, list: &[T]) -> T {
    list[(rnd(h, k) % list.len() as u64) as usize]
}

/// An area turned about: its corner in the world and its size as it is by
/// itself (studs), and which way its front faces (0 to low z, 1 to low x,
/// 2 to high z, 3 to high x).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: i64,
    pub z: i64,
    pub w: i64,
    pub d: i64,
    pub turn: u8,
}

impl Frame {
    /// Where the stud at (x, z) in it is in the world.
    pub fn place(&self, x: i64, z: i64) -> (i64, i64) {
        let (i, j) = match self.turn {
            0 => (x, z),
            1 => (z, self.w - 1 - x),
            2 => (self.w - 1 - x, self.d - 1 - z),
            _ => (self.d - 1 - z, x),
        };
        (self.x + i, self.z + j)
    }

    /// Where the world's stud (x, z) is in it.
    fn find(&self, x: i64, z: i64) -> (i64, i64) {
        let (i, j) = (x - self.x, z - self.z);
        match self.turn {
            0 => (i, j),
            1 => (self.w - 1 - j, i),
            2 => (self.w - 1 - i, self.d - 1 - j),
            _ => (j, self.d - 1 - i),
        }
    }

    /// Turn what's been built by itself to where it is in the world.
    pub fn turn(&self, b: &mut Build) {
        let o = Orientation::yaw(self.turn);
        let all = o.apply_box(UnitBox::new(
            IVec3::ZERO,
            IVec3::new((self.w * STUD) as i32, 1, (self.d * STUD) as i32),
        ));
        let to = I64Vec3::new(self.x * STUD, 0, self.z * STUD) - all.min.as_i64vec3();
        for (p, shape, orient, _) in &mut b.out {
            let size = b.s.size(*shape, *orient);
            let (y, at) = (p.y, IVec3::new(p.x as i32, 0, p.z as i32));
            let turned = o.apply_box(UnitBox::new(at, at + size));
            *p = turned.min.as_i64vec3() + to;
            p.y = y;
            *orient = orient.then(o);
        }
    }
}

/// What docks are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trade {
    /// Little boats at wooden jetties.
    Fishing,
    /// Freighters at concrete piers, with cranes.
    Freight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Rowing,
    Sailing,
    Fishing,
    Freighter,
}

impl Kind {
    /// Width, length, and how many courses are under water.
    fn size(self) -> (i64, i64, i64) {
        match self {
            Kind::Rowing => (4, 8, 1),
            Kind::Sailing => (6, 12, 1),
            Kind::Fishing => (6, 16, 1),
            Kind::Freighter => (12, 40, 2),
        }
    }

    /// Whether it's a construct afloat, not built with the docks.
    fn floats(self) -> bool {
        self != Kind::Freighter
    }

    /// How far off a jetty's edge it lies: with room for the fenders, if
    /// it moves.
    fn off(self) -> i64 {
        if self.floats() { 2 } else { 1 }
    }
}

/// A part of a deck: its corner and size.
#[derive(Clone, Copy, Debug)]
struct Deck {
    x: i64,
    z: i64,
    w: i64,
    d: i64,
}

impl Deck {
    /// Where along it there are bollards, one at each edge.
    fn bollards(&self) -> impl Iterator<Item = i64> + use<> {
        (self.z + 5..self.z + self.d - 4).step_by(8)
    }
}

#[derive(Clone, Copy, Debug)]
struct Boat {
    x: i64,
    z: i64,
    kind: Kind,
    hash: u64,
}

/// Docks as they're laid out.
#[derive(Clone, Debug)]
pub struct Docks {
    at: Frame,
    /// The top of the decks.
    y: i64,
    trade: Trade,
    hash: u64,
    decks: Vec<Deck>,
    boats: Vec<Boat>,
    /// Cranes' corners, and whether the jib's out to high x.
    cranes: Vec<(i64, i64, bool)>,
    /// A lighthouse's corner.
    light: Option<(i64, i64)>,
}

/// A boat tied up at a jetty: a construct, not part of the world's bricks.
#[derive(Clone, Debug)]
pub struct Berth {
    /// Which it is: the stud its corner's at, in the world.
    pub at: (i64, i64),
    /// Its bricks, where they float in a calm.
    pub bricks: Vec<Brick>,
    /// Its ropes, from bollards (`a`) to studs of its own (`b`).
    pub ropes: Vec<Mooring>,
}

/// How far down (units) a boat's ropes let it go in a sheltered harbour,
/// and how much further by a great ocean, whose troughs are deeper.
const DIPS: f64 = 28.0;
const DIPS_FAR: f64 = 70.0;

/// A box of docks as seen from afar: its corners, its sides' colour and its
/// top's.
pub type Seen = (I64Vec3, I64Vec3, Colour, Colour);

impl Docks {
    /// Lay out docks in `at` with decks `y` high.
    pub fn plan(seed: u64, at: Frame, y: i64, trade: Trade, light: bool, hash: u64) -> Self {
        let mut out = Self {
            at,
            y,
            trade,
            hash,
            decks: Vec::new(),
            boats: Vec::new(),
            cranes: Vec::new(),
            light: None,
        };
        // The sea bed, before anything's built.
        let bed = |x: i64, z: i64| {
            let (x, z) = at.place(x, z);
            biome::natural_height(seed, (x * STUD) as f64, (z * STUD) as f64) as i64
        };
        // (No boats where the sea's frozen.)
        let frozen = [(0, 0), (at.w, 0), (0, at.d), (at.w, at.d)]
            .into_iter()
            .any(|(x, z)| {
                let (x, z) = at.place(x, z);
                biome::biome(seed, (x * STUD) as f64, (z * STUD) as f64).frozen()
            });
        if frozen {
            return out;
        }
        let freight = trade == Trade::Freight;
        let wide = if freight { 12 } else { 4 };
        let mut x = if freight { 2 } else { 8 };
        let mut n = 0;
        while x + wide + 2 <= at.w {
            n += 1;
            let h = rnd(hash, n);
            // As far out as the sea's neither too shallow (there may be
            // beach at first) nor too deep.
            let most = if freight {
                at.d - 4
            } else {
                (at.d - 4).min(20 + (rnd(h, 1) % 6) as i64 * 4)
            };
            let long = (0..most / 4)
                .take_while(|k| {
                    [x, x + wide - 1].into_iter().all(|x| {
                        [4 * k, 4 * k + 3].into_iter().all(|z| {
                            let b = bed(x, z);
                            b < y - 3 * PLATE && b > y - DEEPEST
                        })
                    })
                })
                .count() as i64
                * 4;
            let floats = |x: i64, z: i64, kind: Kind| {
                let (w, l, deep) = kind.size();
                x >= 0
                    && x + w <= at.w
                    && z + l <= at.d
                    && [x, x + w - 1].into_iter().all(|x| {
                        (0..=4).all(|k| bed(x, z + k * (l - 1) / 4) < SEA_LEVEL - deep * COURSE)
                    })
            };
            if long < 12 || bed(x + wide / 2, long - 2) > SEA_LEVEL - COURSE {
                x += 4;
                continue;
            }
            out.decks.push(Deck {
                x,
                z: 0,
                w: wide,
                d: long,
            });
            let mut end = long;
            if light && out.light.is_none() && long >= 20 && x >= 2 && x + 10 <= at.w {
                let head = x + wide / 2 - 4;
                let deck = Deck {
                    x: head,
                    z: long - 8,
                    w: 8,
                    d: 8,
                };
                if freight {
                    out.light = Some((head, long - 8));
                } else if [head, head + 7]
                    .into_iter()
                    .all(|x| bed(x, long - 8) < y - 3 * PLATE)
                {
                    out.decks.last_mut().expect("just put").d = long - 8;
                    out.decks.push(deck);
                    out.light = Some((head, long - 8));
                }
                end = long - 8;
            }
            if freight {
                // A ship along it, or fishing boats if there's no room, and
                // a crane to load it.
                let side = |kind: Kind| x + wide + kind.off();
                let berth = |kind: Kind| {
                    let far = (at.d - kind.size().1).min(end + 4);
                    (2..=far)
                        .rev()
                        .step_by(2)
                        .find(|&z| floats(side(kind), z, kind))
                };
                let mut there = false;
                for (k, kind) in [Kind::Freighter, Kind::Fishing].into_iter().enumerate() {
                    if let Some(z) = berth(kind)
                        && !there
                        && (k > 0 || long >= 28)
                    {
                        out.boats.push(Boat {
                            x: side(kind),
                            z,
                            kind,
                            hash: h,
                        });
                        there = true;
                    }
                }
                if end >= 20 {
                    out.cranes.push((x + 7, end / 2 - 2, true));
                }
                x += wide + if there { 18 } else { 8 };
                continue;
            }
            // Boats either side, from the end in.
            let mut room = 0;
            for side in 0..2 {
                let mut z = end;
                for k in 0..4 {
                    let hb = rnd(h, 10 + side * 8 + k);
                    let kind = pick(
                        hb,
                        0,
                        &[Kind::Rowing, Kind::Sailing, Kind::Fishing, Kind::Fishing],
                    );
                    let (w, l, _) = kind.size();
                    z -= l + 2;
                    let bx = if side == 0 {
                        x - w - kind.off()
                    } else {
                        x + wide + kind.off()
                    };
                    if z < 1 {
                        break;
                    }
                    // (Clear of the last jetty's.)
                    let free = out.boats.iter().all(|b| {
                        let (bw, bl, _) = b.kind.size();
                        b.x + bw < bx || b.x > bx + w || b.z + bl < z || b.z > z + l
                    }) && out.decks.iter().all(|d| {
                        d.x + d.w <= bx || d.x >= bx + w || d.z + d.d <= z || d.z >= z + l
                    });
                    if free && chance(hb, 1, 75) && floats(bx, z, kind) {
                        out.boats.push(Boat {
                            x: bx,
                            z,
                            kind,
                            hash: hb,
                        });
                        room = room.max(if side == 1 { w + kind.off() } else { 0 });
                    }
                }
            }
            x += wide + room + 9;
        }
        out
    }

    #[cfg(test)]
    pub fn trade(&self) -> Trade {
        self.trade
    }

    /// How many piers and jetties there are.
    pub fn jetties(&self) -> usize {
        self.decks.iter().filter(|d| d.z == 0).count()
    }

    /// Whether there's nothing to them.
    pub fn is_empty(&self) -> bool {
        self.decks.is_empty()
    }

    /// Whether there's a deck over the stud (x, z), and how high.
    pub fn deck(&self, x: i64, z: i64) -> Option<(i64, Colour)> {
        let (x, z) = self.at.find(x, z);
        self.decks
            .iter()
            .any(|d| (d.x..d.x + d.w).contains(&x) && (d.z..d.z + d.d).contains(&z))
            .then(|| (self.y, self.planks()))
    }

    fn planks(&self) -> Colour {
        match self.trade {
            Trade::Fishing => colour::PLANKS,
            Trade::Freight => colour::LIGHT_GREY,
        }
    }

    /// The jetties' lamps: on the side away from the sea's end.
    fn posts(&self) -> impl Iterator<Item = (i64, i64)> {
        let lit = self.light;
        self.decks
            .iter()
            .filter(move |d| d.d >= 12 && Some((d.x, d.z)) != lit)
            .map(move |d| (d.x + 1, d.z + if d.w > 8 { 3 } else { d.d - 3 }))
    }

    /// Where its lamps are, and how strong: the lighthouse's is stronger.
    pub fn lamps(&self, mut f: impl FnMut(I64Vec3, f32)) {
        for (x, z) in self.posts() {
            let (x, z) = self.at.place(x, z);
            let at = I64Vec3::new(x * STUD, self.y + towns::LAMP_UP, z * STUD);
            f(at + I64Vec3::new(STUD, COURSE, STUD) / 2, 1.0);
        }
        if let Some((x, z)) = self.light {
            let (x, z) = self.at.place(x + 4, z + 4);
            let up = light_tower_top(self.hash);
            f(
                I64Vec3::new(x * STUD, self.y + up - 3 * COURSE, z * STUD),
                3.0,
            );
        }
    }

    /// What of it is seen from afar over its decks.
    pub fn seen(&self, mut f: impl FnMut(Seen)) {
        let mut put = |(x, z): (i64, i64), (w, d): (i64, i64), y: (i64, i64), side, top| {
            let (a, b) = (self.at.place(x, z), self.at.place(x + w - 1, z + d - 1));
            f((
                I64Vec3::new(a.0.min(b.0) * STUD, y.0, a.1.min(b.1) * STUD),
                I64Vec3::new((a.0.max(b.0) + 1) * STUD, y.1, (a.1.max(b.1) + 1) * STUD),
                side,
                top,
            ));
        };
        let sea = SEA_LEVEL - COURSE;
        // (Not the boats afloat: whether they're there isn't known here.)
        for b in self.boats.iter().filter(|b| !b.kind.floats()) {
            let (w, l, _) = b.kind.size();
            put(
                (b.x, b.z),
                (w, l),
                (sea, sea + 3 * COURSE),
                b.colour(),
                colour::DARK_GREY,
            );
            let box_ = pick(b.hash, 3, CRATES);
            put(
                (b.x + 2, b.z + 4),
                (8, 20),
                (sea, sea + 7 * COURSE),
                box_,
                box_,
            );
            let white = colour::WHITE;
            put(
                (b.x + 1, b.z + 30),
                (10, 6),
                (sea, sea + 9 * COURSE),
                white,
                white,
            );
        }
        for &(x, z, _) in &self.cranes {
            let top = self.y + (CRANE + 4) * COURSE;
            put(
                (x, z),
                (4, 4),
                (self.y, top),
                colour::YELLOW,
                colour::YELLOW,
            );
        }
        if let Some((x, z)) = self.light {
            let top = self.y + light_tower_top(self.hash);
            put(
                (x + 1, z + 1),
                (6, 6),
                (self.y, top),
                colour::WHITE,
                colour::RED,
            );
        }
    }

    /// How high anything on it reaches, at most.
    pub fn top(&self) -> i64 {
        self.y + 30 * COURSE
    }

    /// Everything of it.
    pub fn build(&self, wg: &WorldGen) -> Vec<Piece> {
        let mut b = Build::new(&wg.structures);
        let under = self.y - 2 * PLATE;
        // A pile two studs across from the sea bed up to `top`.
        let pile = |b: &mut Build, x: i64, z: i64, top: i64, c: Colour| {
            // (Turned to the world later, with the rest.)
            let beds: Vec<i64> = (0..4)
                .map(|k| {
                    let (x, z) = self.at.place(x + k % 2, z + k / 2);
                    column_top(wg, x * STUD, z * STUD)
                })
                .collect();
            let bed = beds.iter().copied().max().expect("four");
            let at = (x * STUD, z * STUD);
            roads::column(b, "2x2", at.0, (bed, top), at.1, c);
            super::footing::fill_on(b, &beds, at, (2, 2), bed, c);
        };
        let freight = self.trade == Trade::Freight;
        let wood = if freight {
            colour::LIGHT_GREY
        } else {
            colour::PLANKS_DARK
        };
        for d in &self.decks {
            towns::deck(
                &mut b,
                d.x * STUD,
                under,
                d.z * STUD,
                d.w,
                d.d,
                self.planks(),
            );
            let mut z = 1;
            while z + 2 <= d.d {
                let across: &[i64] = if d.w > 4 { &[0, d.w - 2] } else { &[1] };
                for x in across {
                    pile(&mut b, d.x + x, d.z + z, under, wood);
                }
                z = if z + 10 > d.d && z + 3 < d.d {
                    d.d - 2
                } else {
                    z + 8
                };
            }
            if Some((d.x, d.z)) == self.light {
                continue;
            }
            // Bollards along the edges, and something left lying about.
            for z in d.bollards() {
                for x in [d.x, d.x + d.w - 1] {
                    let c = if freight { colour::BLACK } else { wood };
                    b.put("round_brick_1x1", x * STUD, self.y, z * STUD, 0, c);
                }
                let h = rnd(self.hash, (d.x * 512 + z) as u64);
                if !freight && chance(h, 0, 45) {
                    let (name, c) = pick(
                        h,
                        1,
                        &[
                            ("round_brick_2x2", colour::BROWN),
                            ("brick_2x2", colour::PLANKS_DARK),
                            ("round_plate_2x2", colour::DARK_GREEN),
                        ],
                    );
                    b.put(name, (d.x + 1) * STUD, self.y, z * STUD, 0, c);
                }
            }
            if d.w > 8 {
                // Containers waiting along the side with no crane.
                for z in (d.z + 8..d.z + d.d - 17).step_by(10) {
                    let h = rnd(self.hash, (d.x * 512 + z) as u64);
                    let c = pick(h, 2, CRATES);
                    if chance(h, 3, 60) {
                        for k in 0..2 {
                            let y = self.y + k * COURSE;
                            b.put("brick_4x8", (d.x + 1) * STUD, y, z * STUD, 0, c);
                        }
                    }
                }
            }
        }
        for (x, z) in self.posts() {
            towns::street_lamp(&mut b, x * STUD, self.y, z * STUD);
        }
        for &(x, z, out) in &self.cranes {
            crane(&mut b, (x, z), self.y, out);
        }
        if let Some((x, z)) = self.light {
            light_tower(&mut b, (x * STUD, self.y, z * STUD), self.hash);
        }
        // Fenders beside the boats afloat: posts that keep them from under
        // the deck, where the swell would catch them.
        for (x, z) in self.fenders() {
            let (px, pz) = self.at.place(x, z);
            let mut at = column_top(wg, px * STUD, pz * STUD);
            while at < self.y {
                let (name, up) = if (self.y - at) % COURSE == 0 {
                    ("round_brick_1x1", COURSE)
                } else {
                    ("round_plate_1x1", PLATE)
                };
                b.put(name, x * STUD, at, z * STUD, 0, colour::BROWN);
                at += up;
            }
        }
        for boat in self.boats.iter().filter(|b| !b.kind.floats()) {
            let (w, l, deep) = boat.kind.size();
            // (A ship rests on posts under water: it's only to look at.)
            for z in [2, l - 4] {
                let to = SEA_LEVEL - deep * COURSE;
                pile(
                    &mut b,
                    boat.x + w / 2 - 1,
                    boat.z + z,
                    to,
                    colour::DARK_GREY,
                );
            }
            boat.build(&mut b);
        }
        self.at.turn(&mut b);
        b.out
    }

    /// The deck `boat` lies by, and the edge (its outermost stud) it's at.
    fn beside(&self, boat: &Boat) -> Option<(i64, &Deck)> {
        let (w, ..) = boat.kind.size();
        (self.decks.iter())
            .filter(|d| Some((d.x, d.z)) != self.light && d.bollards().next().is_some())
            .flat_map(|d| [(d.x, d), (d.x + d.w - 1, d)])
            .map(|(x, d)| ((boat.x - x).max(x - (boat.x + w - 1)), (x, d)))
            .filter(|&(off, _)| off > 0)
            .min_by_key(|&(off, _)| off)
            .map(|(_, at)| at)
    }

    /// Where the fenders are: two by each boat afloat.
    fn fenders(&self) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        for boat in self.boats.iter().filter(|b| b.kind.floats()) {
            let Some((x, d)) = self.beside(boat) else {
                continue;
            };
            let x = x + (boat.x - x).signum();
            let (_, l, _) = boat.kind.size();
            for z in [boat.z + l / 4, boat.z + l - 1 - l / 4] {
                // (Not where a rope comes down.)
                let z = z + d.bollards().any(|b| b == z) as i64;
                if z < d.z + d.d {
                    out.push((x, z));
                }
            }
        }
        out
    }

    /// The boats afloat at its jetties, tied to their bollards.
    pub fn berths(&self, wg: &WorldGen, reg: &ShapeRegistry) -> Vec<Berth> {
        (self.boats.iter())
            .filter(|b| b.kind.floats())
            .filter_map(|b| self.berth(wg, reg, b))
            .collect()
    }

    fn berth(&self, wg: &WorldGen, reg: &ShapeRegistry, boat: &Boat) -> Option<Berth> {
        let mut b = Build::new(&wg.structures);
        boat.build(&mut b);
        let own = b.out.len();
        // The bollards nearest its bow and its stern, on the edge it's at.
        let (w, l, _) = boat.kind.size();
        let (x, d) = self.beside(boat)?;
        for end in [boat.z, boat.z + l - 1] {
            let z = d.bollards().min_by_key(|z| (z - end).abs())?;
            let at = (x * STUD, self.y, z * STUD);
            b.put("round_brick_1x1", at.0, at.1, at.2, 0, colour::BLACK);
        }
        self.at.turn(&mut b);
        let bricks: Vec<Brick> = (b.out.iter())
            .map(|&(pos, shape, orient, colour)| Brick {
                kind: BrickKind { shape, colour },
                pos,
                orient,
                flags: Default::default(),
                state: 0,
            })
            .collect();
        let (hull, bollards) = bricks.split_at(own);
        // Down to where it floats, to the plate.
        let low = hull.iter().map(|b| b.pos.y).min()?;
        let down = low + (draught(reg, hull) / PLATE as f64).round() as i64 * PLATE - SEA_LEVEL;
        let hull: Vec<Brick> = (hull.iter())
            .map(|b| Brick {
                pos: b.pos - I64Vec3::Y * down,
                ..*b
            })
            .collect();
        // Each tied to a stud near that end of it, low enough to be on its
        // side, not its roof, with nothing on it.
        let top = low - down + 3 * COURSE;
        let boxes: Vec<_> = (hull.iter())
            .filter_map(|b| Some((b, reg.get(b.kind.shape)?)))
            .flat_map(|(b, s)| s.placed_boxes(b.orient).map(|x| x.to_world(b.pos)))
            .collect();
        let studs: Vec<_> = (hull.iter())
            .filter_map(|b| cable::exits_of(reg, b, CableKind::Rope))
            .flatten()
            .filter(|&(p, d)| {
                p.y <= top
                    && d.vec() == IVec3::Y
                    && !(boxes.iter()).any(|b| b.min.cmple(p).all() && b.max.cmpgt(p).all())
            })
            .collect();
        let (x, z) = (boat.x * STUD + w * STUD / 2, boat.z * STUD + l * STUD / 2);
        let vast = biome::vastness(wg.seed, x as f64, z as f64);
        let middle = |pick: fn(I64Vec3) -> i64| {
            let all = studs.iter().map(|s| pick(s.0));
            (all.clone().min().unwrap_or(0) + all.max().unwrap_or(0)) / 2
        };
        let middle = I64Vec3::new(middle(|p| p.x), 0, middle(|p| p.z));
        let along_x = self.at.turn % 2 == 1;
        let along = |p: I64Vec3| (p - middle).dot(if along_x { I64Vec3::X } else { I64Vec3::Z });
        let ends = if self.at.turn == 0 || self.at.turn == 1 {
            [-1, 1]
        } else {
            [1, -1]
        };
        let ropes = (bollards.iter().zip(ends))
            .filter_map(|(bollard, end)| {
                let a = *cable::exits_of(reg, bollard, CableKind::Rope)?.first()?;
                let quarter = l * STUD / 4;
                let b = (studs.iter())
                    .filter(|s| along(s.0) * end >= quarter)
                    .min_by_key(|s| (s.0 - a.0).length_squared())?;
                let dips = DIPS + DIPS_FAR * vast;
                Some(Mooring {
                    rope: Cable::new(a, *b, CableKind::Rope, colour::TAN),
                    length: (a.0.as_dvec3() - b.0.as_dvec3() + dips * glam::DVec3::Y).length()
                        as f32,
                })
            })
            .collect();
        Some(Berth {
            at: self.at.place(boat.x, boat.z),
            bricks: hull,
            ropes,
        })
    }
}

/// How deep (units) `bricks` sit in the water, upright: half their volume
/// is under it at rest (`FLOAT_DEPTH` in the server's physics).
fn draught(reg: &ShapeRegistry, bricks: &[Brick]) -> f64 {
    let boxes: Vec<_> = (bricks.iter())
        .filter_map(|b| Some((b, reg.get(b.kind.shape)?)))
        .flat_map(|(b, s)| s.placed_boxes(b.orient).map(|x| x.to_world(b.pos)))
        .collect();
    let under = |y: i64| -> i64 {
        (boxes.iter())
            .map(|b| {
                let size = b.max - b.min;
                size.x * size.z * (y - b.min.y).clamp(0, size.y)
            })
            .sum()
    };
    let low = boxes.iter().map(|b| b.min.y).min().unwrap_or(0);
    let all = under(i64::MAX / 2);
    let mut y = low;
    while 2 * under(y) < all {
        y += 1;
    }
    (y - low) as f64
}

/// How high over its foot a lighthouse's top is.
fn light_tower_top(h: u64) -> i64 {
    (1 + 14 + (h >> 20) as i64 % 5 + 3) * COURSE + 2 * PLATE
}

const CRATES: &[Colour] = &[
    colour::RED,
    colour::BLUE,
    colour::ORANGE,
    colour::TEAL,
    colour::YELLOW,
    colour::DARK_GREEN,
];

/// A harbour crane: a tower four studs across, a cabin, and a jib out over
/// the ship with a weight behind.
fn crane(b: &mut Build, (x, z): (i64, i64), y: i64, out: bool) {
    let c = colour::YELLOW;
    let mut put = |name: &str, i: i64, up: i64, j: i64, yaw: u8, c: Colour| {
        b.put(name, (x + i) * STUD, y + up, (z + j) * STUD, yaw, c);
    };
    for k in 0..CRANE {
        // (Every other course turned, so they hold together.)
        for j in 0..2 {
            let band = if k % 4 == 3 { colour::DARK_GREY } else { c };
            if k % 2 == 0 {
                put("brick_2x4", 2 * j, k * COURSE, 0, 0, band);
            } else {
                put("brick_2x4", 0, k * COURSE, 2 * j, 1, band);
            }
        }
    }
    let up = CRANE * COURSE;
    put("brick_4x4", 0, up, 0, 0, colour::BLUE_GLASS);
    // Which way along x it goes.
    let at = |i: i64, long: i64| if out { i } else { 4 - i - long };
    let jib = up + COURSE;
    put("brick_2x8", at(-4, 8), jib, 1, 1, c);
    put("brick_2x8", at(4, 8), jib, 1, 1, c);
    put("brick_2x8", at(0, 8), jib + COURSE, 1, 1, c);
    put("brick_2x4", at(8, 4), jib + COURSE, 1, 1, c);
    put("brick_2x4", at(-4, 4), jib + COURSE, 1, 1, colour::BLACK);
    for k in 1..6 {
        let name = if k < 5 {
            "round_brick_1x1"
        } else {
            "brick_1x1"
        };
        put(name, at(10, 1), jib - k * COURSE, 1, 0, colour::BLACK);
    }
}

impl Boat {
    fn colour(&self) -> Colour {
        let list: &[Colour] = match self.kind {
            Kind::Freighter => &[colour::DARK_RED, colour::DARK_BLUE, colour::BLACK],
            _ => &[
                colour::RED,
                colour::BLUE,
                colour::DARK_GREEN,
                colour::WHITE,
                colour::TEAL,
                colour::BROWN,
            ],
        };
        pick(self.hash, 2, list)
    }

    fn build(&self, b: &mut Build) {
        let (w, l, deep) = self.kind.size();
        let y = SEA_LEVEL - deep * COURSE;
        let c = self.colour();
        let put = |b: &mut Build, (x, k, z): (i64, i64, i64), size: (i64, i64), plate, c| {
            let (x, z) = ((self.x + x) * STUD, (self.z + z) * STUD);
            b.fill(x, y + k * COURSE, z, size.0, size.1, plate, c);
        };
        let floor = |b: &mut Build, at, size| put(b, at, size, true, colour::PLANKS_DARK);
        let mut fill = |at, size, c: Colour| put(&mut *b, at, size, false, c);
        match self.kind {
            // (Each floats with half of its bricks' volume under water, so
            // it's broad and heavy low down, and its floor's a plate up:
            // the sea is drawn through whatever's below its surface.)
            Kind::Rowing => {
                fill((0, 0, 1), (4, 6), c);
                // Bow and stern, held by the sides over them.
                fill((1, 0, 0), (2, 1), c);
                fill((1, 0, 7), (2, 1), c);
                fill((1, 1, 0), (2, 2), c);
                fill((1, 1, 6), (2, 2), c);
                fill((0, 1, 1), (1, 6), c);
                fill((3, 1, 1), (1, 6), c);
                fill((1, 1, 4), (2, 1), colour::PLANKS);
                floor(b, (1, 1, 2), (2, 2));
                floor(b, (1, 1, 5), (2, 1));
            }
            Kind::Sailing => {
                // (Its seams are under the sides' long bricks, not theirs.)
                fill((0, 0, 2), (6, 3), c);
                fill((0, 0, 5), (6, 6), c);
                fill((1, 0, 0), (4, 2), c);
                fill((1, 0, 11), (4, 1), c);
                let wood = colour::PLANKS;
                fill((2, 1, 0), (2, 1), wood);
                fill((1, 1, 1), (4, 2), wood);
                fill((1, 1, 10), (4, 2), wood);
                fill((0, 1, 2), (1, 9), wood);
                fill((5, 1, 2), (1, 9), wood);
                // The mast and the sail behind it, narrower the higher.
                let sail = pick(self.hash, 4, &[colour::WHITE, colour::CREAM, colour::RED]);
                fill((2, 1, 3), (1, 7), colour::PLANKS_DARK);
                for k in 2..8 {
                    fill((2, k, 3), (1, 1 + (8 - k)), sail);
                }
                floor(b, (1, 1, 3), (1, 7));
                floor(b, (3, 1, 3), (2, 7));
            }
            Kind::Fishing => {
                fill((1, 0, 1), (4, 1), colour::DARK_RED);
                fill((0, 0, 2), (6, 13), colour::DARK_RED);
                fill((0, 1, 2), (6, 14), c);
                fill((2, 1, 0), (2, 2), c);
                // The sides, the bow's on both of it and the hull.
                fill((2, 2, 1), (2, 2), colour::WHITE);
                fill((0, 2, 2), (2, 1), colour::WHITE);
                fill((4, 2, 2), (2, 1), colour::WHITE);
                fill((0, 2, 3), (1, 13), colour::WHITE);
                fill((5, 2, 3), (1, 13), colour::WHITE);
                fill((1, 2, 15), (4, 1), colour::WHITE);
                // The wheelhouse, and the mast before it.
                for (k, c) in [colour::WHITE, colour::GLASS, colour::WHITE]
                    .into_iter()
                    .enumerate()
                {
                    let k = 2 + k as i64;
                    fill((1, k, 8), (4, 1), c);
                    fill((1, k, 11), (4, 1), c);
                    fill((1, k, 9), (1, 2), c);
                    fill((4, k, 9), (1, 2), c);
                }
                let (x, z) = (self.x * STUD, self.z * STUD);
                let roof = (x + STUD, y + 5 * COURSE, z + 8 * STUD);
                b.fill(roof.0, roof.1, roof.2, 4, 4, true, colour::DARK_BLUE);
                for k in 2..6 {
                    let at = (x + 2 * STUD, y + k * COURSE, z + 5 * STUD);
                    b.put("round_brick_2x2", at.0, at.1, at.2, 0, colour::PLANKS);
                }
                let at = (x + 2 * STUD, y + 6 * COURSE, z + 5 * STUD);
                b.put("cone_2x2", at.0, at.1, at.2, 0, colour::RED);
                floor(b, (1, 2, 3), (4, 2));
                floor(b, (1, 2, 5), (1, 2));
                floor(b, (4, 2, 5), (1, 2));
                floor(b, (1, 2, 7), (4, 1));
                floor(b, (2, 2, 9), (2, 2));
                floor(b, (1, 2, 12), (4, 3));
            }
            Kind::Freighter => {
                fill((1, 0, 1), (10, 38), colour::DARK_RED);
                for k in 1..4 {
                    // (Every other course in from the other end.)
                    fill((0, k, 2 + k % 2 * 2), (w, l - 6), c);
                    if k % 2 == 1 {
                        fill((0, k, 2), (w, 2), c);
                    } else {
                        fill((0, k, l - 4), (w, 2), c);
                    }
                    fill((2, k, 0), (w - 4, 2), c);
                }
                // Its rail, on the bow and the hull both.
                fill((2, 4, 0), (w - 4, 4), c);
                // Containers in two rows, and the bridge at the stern.
                for j in 0..3 {
                    for i in 0..2 {
                        let h = rnd(self.hash, (20 + j * 2 + i) as u64);
                        for k in 0..2 * (1 + (rnd(h, 0) % 2) as i64) {
                            let c = pick(h, 1 + k as u64 / 2, CRATES);
                            fill((2 + 4 * i, 4 + k, 5 + 8 * j), (4, 8), c);
                        }
                    }
                }
                for k in 4..9 {
                    let c = if k == 7 {
                        colour::BLUE_GLASS
                    } else {
                        colour::WHITE
                    };
                    fill((1, k, 30), (10, 1), c);
                    fill((1, k, 35), (10, 1), c);
                    fill((1, k, 31), (1, 4), c);
                    fill((10, k, 31), (1, 4), c);
                }
                fill((1, 9, 30), (10, 6), colour::WHITE);
                let (x, z) = ((self.x + 5) * STUD, (self.z + 32) * STUD);
                for k in 10..13 {
                    let c = if k == 11 { colour::WHITE } else { c };
                    b.put("round_brick_2x2", x, y + k * COURSE, z, 0, c);
                }
            }
        }
    }
}

/// Docks as they're laid out, once each: by their corner.
pub static KEPT: Kept<Option<std::sync::Arc<Docks>>> = Kept::new(512);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city::hangs_together;
    use superbrick_common::shape::ShapeRegistry;

    /// Harbour towns turn up on coasts, their quays over the waves and low
    /// enough for boats, and all that's built, out to the jetties' ends,
    /// hangs together.
    #[test]
    fn harbour_towns_stand() {
        let reg = ShapeRegistry::builtin();
        for seed in [1, 7, 54] {
            let wg = WorldGen::new(seed, &reg);
            let mut n = 0;
            for k in 0..31 * 31 {
                let t = towns::town(seed, k % 31 - 15, k / 31 - 15);
                let Some(t) = t.as_ref() else { continue };
                if t.kind != towns::Kind::Harbour {
                    continue;
                }
                n += 1;
                if n > 3 {
                    continue;
                }
                let up = t.ground - SEA_LEVEL;
                assert!((4 * COURSE..=14 * COURSE).contains(&up), "{up}");
                let (cx, cz) = (t.x0 + t.size / 2, t.z0 + t.size / 2);
                let out = t.size / 2 + 200;
                let sea = [(0, out), (out, 0), (0, -out), (-out, 0)]
                    .map(|(i, j)| (cx + i, cz + j))
                    .into_iter()
                    .find(|&(x, z)| t.at_sea(x, z))
                    .expect("one side's the sea");
                for (x, z) in [(cx, cz), sea] {
                    hangs_together(&reg, &wg, "a harbour", x, z);
                }
            }
            assert!(n > 0, "{seed}: no harbours");
        }
    }

    /// Every small boat holds together by itself, touches nothing of what's
    /// built round it, and has a rope at each end, slack, from a bollard to
    /// a stud of its own; and it's the same boat whoever asks.
    #[test]
    fn harbour_boats_hang_together_and_are_tied_at_both_ends() {
        use superbrick_common::world::World;
        let reg = ShapeRegistry::builtin();
        let mut n = 0;
        for seed in [1, 7, 54] {
            let wg = WorldGen::new(seed, &reg);
            for k in 0..31 * 31 {
                let t = towns::town(seed, k % 31 - 15, k / 31 - 15);
                let Some(t) = t.as_ref() else { continue };
                if t.kind != towns::Kind::Harbour {
                    continue;
                }
                let span = |lo: i64| ((lo - 60) * STUD, (lo + t.size + 60) * STUD);
                let berths = wg.berths(&reg, span(t.x0), span(t.z0));
                let again = wg.berths(&reg, span(t.x0), span(t.z0));
                let all = |b: &[Berth]| -> Vec<_> {
                    b.iter()
                        .map(|b| (b.at, b.bricks.clone(), b.ropes.clone()))
                        .collect()
                };
                assert_eq!(all(&berths), all(&again));
                for b in &berths {
                    n += 1;
                    let mut world = World::new();
                    for &brick in &b.bricks {
                        world.place(&reg, brick).expect("room for it");
                    }
                    let whole = superbrick_common::connect::unsupported(&reg, &world, &b.bricks);
                    assert_eq!(whole.len(), 1, "in one piece");
                    assert_eq!(whole[0].len(), b.bricks.len());
                    assert_eq!(b.ropes.len(), 2);
                    for m in &b.ropes {
                        let studs = (b.bricks.iter())
                            .filter_map(|b| cable::exits_of(&reg, b, CableKind::Rope));
                        let end = (m.rope.b(), m.rope.dir_b());
                        assert!(studs.flatten().any(|e| e == end));
                        let taut = m.rope.a().as_dvec3().distance(m.rope.b().as_dvec3());
                        assert!(taut < m.length as f64, "slack");
                    }
                }
            }
        }
        assert!(n > 20, "{n} boats");
    }
}
