//! Furniture, in pieces: what offices left behind in the papered rooms, the
//! hotel's beds and wardrobes, and in the car parks the rooms ([`Core`])
//! where the machines and the janitor's things are.
//!
//! Each thing is built by itself with its back to -z, then turned and set
//! against a wall.

use super::things::{In, Spot};
use super::*;
use crate::features::{Build, Piece};
use crate::harbour::Frame;

/// Something to put against a wall: what it's called in here, and how wide
/// and deep it is (studs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thing {
    Desk,
    Cabinets,
    Sofa,
    Plant,
    Cooler,
    Boxes,
    Chairs,
    Bed,
    Wardrobe,
    Dresser,
    Armchair,
    Vending,
    Shelves,
    Sink,
    Bucket,
    Switchgear,
    Boiler,
    Pump,
}

impl Thing {
    pub(crate) fn size(self) -> (i64, i64) {
        match self {
            Self::Desk => (6, 6),
            Self::Cabinets => (6, 2),
            Self::Sofa => (6, 5),
            Self::Plant | Self::Cooler | Self::Bucket => (2, 2),
            Self::Boxes => (5, 4),
            Self::Chairs => (6, 2),
            Self::Bed => (8, 7),
            Self::Wardrobe | Self::Vending | Self::Sink => (4, 2),
            Self::Dresser => (6, 2),
            Self::Armchair => (5, 2),
            Self::Shelves | Self::Switchgear => (4, 1),
            Self::Boiler => (4, 4),
            Self::Pump => (6, 3),
        }
    }
}

/// Build a thing by itself, its back to -z, on a floor at `floor`.
pub(crate) fn thing(b: &mut Build, t: Thing, (floor, h, lit): (i64, u64, bool)) {
    Bench { b, floor, h, lit }.build(t);
    // What something stands on has studs to hold it by.
    let boxes: Vec<(I64Vec3, I64Vec3)> = (b.out.iter())
        .map(|&(p, shape, o, _)| (p, p + b.s.size(shape, o).as_i64vec3()))
        .collect();
    for (k, (lo, hi)) in boxes.iter().enumerate() {
        let on = |(l, h): &(I64Vec3, I64Vec3)| {
            l.y == hi.y && l.x < hi.x && h.x > lo.x && l.z < hi.z && h.z > lo.z
        };
        if boxes.iter().any(on) {
            let p = &mut b.out[k];
            p.1 = b.s.studded(p.1);
        }
    }
}

/// A thing being built on a floor.
struct Bench<'a, 'b> {
    b: &'b mut Build<'a>,
    floor: i64,
    h: u64,
    /// What glows is lit.
    lit: bool,
}

impl Bench<'_, '_> {
    /// A piece `up` plates over the floor, a quarter turned if `along` x.
    fn put(&mut self, name: &str, (x, up, z): (i64, i64, i64), along: bool, of: Colour) {
        self.turned(name, (x, up, z), along as u8, of);
    }

    fn turned(&mut self, name: &str, (x, up, z): (i64, i64, i64), yaw: u8, of: Colour) {
        let y = self.floor + up * PLATE;
        self.b.put(name, x * STUD, y, z * STUD, yaw, of);
    }

    fn one_of(&self, k: u64, of: &[Colour]) -> Colour {
        of[(rnd(self.h, k) % of.len() as u64) as usize]
    }

    fn chance(&self, k: u64, percent: u64) -> bool {
        rnd(self.h, k) % 100 < percent
    }

    /// Bricks along x, `n` courses of them.
    fn wall(&mut self, name: &str, (x, up, z): (i64, i64, i64), n: i64, of: Colour) {
        for k in 0..n {
            self.put(name, (x, up + 3 * k, z), true, of);
        }
    }

    fn build(&mut self, t: Thing) {
        match t {
            Thing::Desk => self.desk(),
            Thing::Cabinets => self.cabinets(),
            Thing::Sofa => self.sofa(),
            Thing::Plant => self.plant((0, 0)),
            Thing::Cooler => self.cooler(),
            Thing::Boxes => self.boxes(),
            Thing::Chairs => self.chairs(),
            Thing::Bed => self.bed(),
            Thing::Wardrobe => self.wardrobe(),
            Thing::Dresser => self.dresser(),
            Thing::Armchair => self.armchair(),
            Thing::Vending => self.vending(),
            Thing::Shelves => self.shelves(),
            Thing::Sink => self.sink(),
            Thing::Bucket => self.bucket(),
            Thing::Switchgear => self.switchgear(),
            Thing::Boiler => self.boiler(),
            Thing::Pump => self.pump(),
        }
    }

    /// With an old computer on it, and its chair.
    fn desk(&mut self) {
        let wood = self.one_of(1, &[colour::PLANKS, colour::PLANKS_DARK, colour::TAN]);
        // Drawers at one end, a leg at the other.
        for up in [0, 3] {
            self.put("brick_2x2", (0, up, 0), false, colour::LIGHT_GREY);
            self.put("brick_1x2", (5, up, 0), false, colour::LIGHT_GREY);
        }
        self.put("plate_2x6", (0, 6, 0), true, wood);
        self.put("tile_1x6", (0, 6, 2), true, wood);
        for up in [0, 3] {
            self.put("brick_1x1", (0, up, 2), false, colour::LIGHT_GREY);
        }
        if self.chance(2, 75) {
            self.put("brick_1x2", (2, 7, 0), true, colour::CREAM);
            self.put("brick_1x2", (2, 7, 1), true, colour::BLACK);
            self.put("brick_1x2", (2, 10, 0), true, colour::CREAM);
            self.put("slope_small_2x1", (2, 10, 1), false, colour::CREAM);
        }
        self.put("tile_1x1", (5, 7, 1), false, colour::WHITE);
        if self.chance(3, 60) {
            self.put("round_plate_1x1", (0, 7, 0), false, colour::REDDISH_BROWN);
        } else {
            self.put("tile_1x2", (0, 7, 0), false, colour::WHITE);
        }
        if self.chance(4, 80) {
            // (Pushed back, or turned away.)
            let yaw = [0, 0, 1, 3][(rnd(self.h, 5) % 4) as usize];
            self.chair((2, 4), yaw);
        }
    }

    fn chair(&mut self, (x, z): (i64, i64), yaw: u8) {
        let of = self.one_of(6, &[colour::DARK_BLUE, colour::DARK_RED, colour::BLACK]);
        self.put("round_plate_2x2", (x, 0, z), false, colour::DARK_GREY);
        self.put("round_brick_2x2", (x, 1, z), false, colour::DARK_GREY);
        self.turned("seat_2x2", (x, 4, z), yaw, of);
    }

    /// Filing cabinets, some with a box on them.
    fn cabinets(&mut self) {
        for i in 0..3 {
            if !self.chance(10 + i, 80) {
                continue;
            }
            let x = 2 * i as i64;
            let of = self.one_of(
                20 + i,
                &[colour::SAND_GREEN, colour::LIGHT_GREY, colour::TAN],
            );
            for up in [0, 3, 6, 9] {
                self.put("brick_1x2", (x, up, 0), true, of);
                self.put("brick_grooved_1x2", (x, up, 1), false, of);
            }
            self.put("tile_2x2", (x, 12, 0), false, of);
        }
    }

    /// And a low table before it.
    fn sofa(&mut self) {
        let of = self.one_of(1, &[colour::SAND_GREEN, colour::BROWN, colour::DARK_TAN]);
        self.wall("brick_1x6", (0, 0, 0), 2, of);
        self.put("slope_curved_1x3", (0, 6, 0), true, of);
        self.put("slope_curved_1x3", (3, 6, 0), true, of);
        self.put("brick_2x4", (1, 0, 1), true, of);
        self.put("tile_2x2", (1, 3, 1), false, of);
        self.put("tile_2x2", (3, 3, 1), false, of);
        for x in [0, 5] {
            self.put("brick_1x2", (x, 0, 1), false, of);
            self.put("plate_1x2", (x, 3, 1), false, of);
            self.put("tile_1x2", (x, 4, 1), false, of);
        }
        if self.chance(2, 60) {
            self.put("round_brick_1x1", (2, 0, 4), false, colour::PLANKS_DARK);
            self.put("round_brick_1x1", (3, 0, 4), false, colour::PLANKS_DARK);
            self.put("tile_1x4", (1, 3, 4), true, colour::PLANKS_DARK);
        }
    }

    fn plant(&mut self, (x, z): (i64, i64)) {
        let pot = self.one_of(30, &[colour::RUST, colour::WHITE, colour::DARK_GREY]);
        self.put("round_brick_2x2", (x, 0, z), false, pot);
        self.put("round_plate_2x2", (x, 3, z), false, colour::SOIL);
        self.put("fern", (x, 4, z), false, colour::LEAF_DARK);
    }

    fn cooler(&mut self) {
        for up in [0, 3, 6] {
            self.put("brick_2x2", (0, up, 0), false, colour::WHITE);
        }
        self.put("round_plate_2x2", (0, 9, 0), false, colour::LIGHT_GREY);
        for up in [10, 13] {
            self.put("round_brick_2x2", (0, up, 0), false, colour::BLUE_GLASS);
        }
    }

    /// Cartons, taped shut.
    fn boxes(&mut self) {
        let tan = |b: &Self, k| b.one_of(k, &[colour::TAN, colour::DARK_TAN, colour::PLANKS]);
        let mut carton = |x: i64, up: i64, z: i64, k: u64| {
            let of = tan(self, k);
            self.put("brick_2x2", (x, up, z), false, of);
            self.put("tile_1x2", (x, up + 3, z), false, of);
            self.put("tile_1x2", (x + 1, up + 3, z), false, colour::CREAM);
        };
        carton(3, 0, 0, 2);
        carton(0, 0, 2, 3);
        let of = tan(self, 4);
        self.put("brick_2x3", (0, 0, 0), true, of);
        self.put("tile_2x3", (0, 3, 0), true, of);
        if self.chance(5, 50) {
            let of = tan(self, 6);
            self.put("brick_2x2", (0, 4, 0), false, of);
            self.put("tile_2x2", (0, 7, 0), false, of);
        }
    }

    /// Three to wait on, along the wall.
    fn chairs(&mut self) {
        let of = self.one_of(1, &[colour::ORANGE, colour::TEAL, colour::DARK_BLUE]);
        for (k, x) in [0, 2, 4].into_iter().enumerate() {
            if self.chance(10 + k as u64, 85) {
                self.put("plate_1x2", (x, 0, 1), true, colour::DARK_GREY);
                self.put("plate_1x2", (x, 0, 0), true, colour::DARK_GREY);
                self.put("round_plate_2x2", (x, 1, 0), false, colour::DARK_GREY);
                self.turned("seat_2x2", (x, 2, 0), 2, of);
            }
        }
    }

    /// A wide one, with a table and a lamp at each side.
    fn bed(&mut self) {
        let wood = colour::PLANKS_DARK;
        self.wall("brick_1x4", (2, 0, 0), 2, wood);
        self.put("slope_curved_1x4", (2, 6, 0), true, wood);
        for x in [2, 4] {
            self.turned("bed_2x6", (x, 0, 1), 2, colour::DARK_RED);
        }
        for x in [0, 6] {
            self.put("brick_grooved_1x2", (x, 0, 1), false, wood);
            self.put("brick_1x2", (x, 0, 0), true, wood);
            self.put("tile_2x2", (x, 3, 0), false, wood);
            if self.chance(10 + x as u64, 80) {
                let shade = if self.lit {
                    colour::TUBE
                } else {
                    colour::CREAM
                };
                self.put("round_plate_1x1", (x, 4, 0), false, colour::GOLD);
                self.put("cone_1x1", (x, 5, 0), false, shade);
            }
        }
    }

    fn wardrobe(&mut self) {
        let wood = self.one_of(1, &[colour::PLANKS_DARK, colour::REDDISH_BROWN]);
        self.wall("brick_1x4", (0, 0, 0), 5, wood);
        // Two doors, with a knob each.
        for up in [0, 3, 6, 9, 12] {
            for x in [0, 2] {
                self.put("brick_grooved_1x2", (x, up, 1), false, wood);
            }
        }
        self.put("tile_2x4", (0, 15, 0), true, wood);
    }

    /// Drawers with a television on them.
    fn dresser(&mut self) {
        let wood = colour::PLANKS_DARK;
        for up in [0, 3] {
            self.put("brick_1x6", (0, up, 0), true, wood);
            for x in [0, 2, 4] {
                self.put("brick_grooved_1x2", (x, up, 1), false, wood);
            }
        }
        self.put("tile_2x6", (0, 6, 0), true, wood);
        if self.chance(1, 70) {
            for up in [7, 10] {
                self.put("brick_1x3", (1, up, 0), true, colour::BLACK);
                self.put("brick_1x2", (1, up, 1), true, colour::OBSIDIAN);
                self.put("brick_1x1", (3, up, 1), false, colour::DARK_GREY);
            }
        }
        self.put("round_plate_1x1", (5, 7, 0), false, colour::GOLD);
        self.put("flower", (5, 8, 0), false, colour::RED);
    }

    /// And a round table with a vase.
    fn armchair(&mut self) {
        let of = self.one_of(1, &[colour::DARK_GREEN, colour::DARK_RED, colour::TAN]);
        self.put("plate_2x2", (0, 0, 0), false, colour::PLANKS_DARK);
        self.put("plate_2x2", (0, 1, 0), false, of);
        self.turned("seat_2x2", (0, 2, 0), 2, of);
        self.put("round_brick_2x2", (3, 0, 0), false, colour::PLANKS_DARK);
        self.put("round_plate_2x2", (3, 3, 0), false, colour::PLANKS_DARK);
        self.put("tile_round_2x2", (3, 4, 0), false, colour::PLANKS);
    }

    fn vending(&mut self) {
        let of = self.one_of(1, &[colour::RED, colour::DARK_BLUE, colour::TEAL]);
        self.wall("brick_1x4", (0, 0, 0), 5, of);
        self.put("brick_1x4", (0, 0, 1), true, of);
        // Its window, with cans behind, and its name.
        let cans = [colour::RED, colour::YELLOW, colour::LIME, colour::ORANGE];
        for (row, up) in [3, 6, 9].into_iter().enumerate() {
            for x in 0..3 {
                let of = self.one_of(10 + (row as i64 * 4 + x) as u64, &cans);
                self.put("round_brick_1x1", (x, up, 1), false, of);
            }
            self.put("brick_1x1", (3, up, 1), false, colour::DARK_GREY);
        }
        let name = if self.lit {
            colour::TUBE
        } else {
            colour::WHITE
        };
        self.put("brick_1x4", (0, 12, 1), true, name);
        self.put("tile_2x4", (0, 15, 0), true, of);
    }

    /// What a janitor needs: bottles, rolls and tins.
    fn shelves(&mut self) {
        const OF: [Colour; 6] = [
            colour::BLUE,
            colour::LIME,
            colour::WHITE,
            colour::ORANGE,
            colour::PINK,
            colour::YELLOW,
        ];
        self.put("plate_1x4", (0, 0, 0), true, colour::LIGHT_GREY);
        for s in 0..4 {
            let up = 1 + 4 * s;
            for x in 0..4 {
                let k = (10 + s * 4 + x) as u64;
                // (The ends hold up the next.)
                if x == 0 || x == 3 || self.chance(k + 40, 65) {
                    let of = self.one_of(k, &OF);
                    let what = ["round_brick_1x1", "brick_1x1"][(rnd(self.h, k + 80) % 2) as usize];
                    self.put(what, (x, up, 0), false, of);
                }
            }
            self.put("plate_1x4", (0, up + 3, 0), true, colour::LIGHT_GREY);
        }
    }

    fn sink(&mut self) {
        self.wall("brick_1x4", (0, 0, 0), 3, colour::WHITE);
        for up in [0, 3] {
            self.put("brick_1x4", (0, up, 1), true, colour::WHITE);
        }
        self.put("panel_1x4x1", (0, 6, 1), false, colour::WHITE);
        self.put("round_plate_1x1", (1, 9, 0), false, colour::METAL);
        self.put("round_plate_1x1", (2, 9, 0), false, colour::METAL);
    }

    /// A mop in its bucket.
    fn bucket(&mut self) {
        self.put("round_plate_2x2", (0, 0, 0), false, colour::BLACK);
        self.put("round_brick_2x2", (0, 1, 0), false, colour::YELLOW);
        for up in [4, 7, 10] {
            self.put("round_brick_1x1", (0, up, 0), false, colour::PLANKS);
        }
    }

    /// Grey cabinets with lamps on them, and conduits up from there.
    fn switchgear(&mut self) {
        let of = self.one_of(1, &[colour::LIGHT_GREY, colour::SAND_GREEN]);
        for up in [0, 3, 9] {
            for x in [0, 2] {
                self.put("brick_grooved_1x2", (x, up, 0), false, of);
            }
        }
        for x in 0..4 {
            let lamp = self.one_of(10 + x as u64, &[colour::RED, colour::LIME, colour::YELLOW]);
            let there = if x % 2 == 0 { lamp } else { colour::DARK_GREY };
            self.put("brick_1x1", (x, 6, 0), false, there);
        }
        self.put("tile_1x4", (0, 12, 0), true, of);
        self.put("round_brick_1x1", (1, 13, 0), false, colour::DARK_GREY);
    }

    fn boiler(&mut self) {
        let of = self.one_of(1, &[colour::RUST, colour::SAND_GREEN, colour::DARK_RED]);
        self.put("round_plate_4x4", (0, 0, 0), false, colour::DARK_GREY);
        for (k, up) in [1, 4, 7].into_iter().enumerate() {
            let of = if k == 1 { colour::DARK_GREY } else { of };
            self.put("round_brick_4x4", (0, up, 0), false, of);
        }
        self.put("dome_4x4", (0, 10, 0), false, of);
    }

    fn pump(&mut self) {
        self.put("plate_2x6", (0, 0, 0), true, colour::DARK_GREY);
        self.put("plate_1x6", (0, 0, 2), true, colour::DARK_GREY);
        self.put("brick_2x3", (0, 1, 0), true, colour::DARK_BLUE);
        self.put("brick_2x3", (0, 4, 0), true, colour::DARK_BLUE);
        self.put("tile_grille_1x2", (0, 7, 0), false, colour::BLACK);
        self.put("tile_2x2", (1, 7, 0), false, colour::DARK_BLUE);
        self.put("round_brick_2x2", (4, 1, 0), false, colour::RED);
        self.put("round_plate_2x2", (4, 4, 0), false, colour::RED);
        // Up along the wall, and off through the ceiling.
        for up in [5, 8, 11, 14] {
            self.put("round_brick_1x1", (4, up, 0), false, colour::RUST);
        }
    }
}

/// Which wall a thing's against: -z, -x, +z or +x (in quarter turns).
#[derive(Clone, Copy)]
struct Place {
    side: u8,
    /// The room it's in: from and to (studs), inside its walls.
    lo: (i64, i64),
    hi: (i64, i64),
}

impl Place {
    /// How long the wall is, and how far the room goes from it.
    fn size(&self) -> (i64, i64) {
        let (wide, long) = (self.hi.0 - self.lo.0, self.hi.1 - self.lo.1);
        if self.side.is_multiple_of(2) {
            (wide, long)
        } else {
            (long, wide)
        }
    }

    /// A stud further back, where its wall is.
    fn sink_in_wall(&mut self) {
        match self.side {
            0 => self.lo.1 -= 1,
            1 => self.lo.0 -= 1,
            2 => self.hi.1 += 1,
            _ => self.hi.0 += 1,
        }
    }

    /// Where something `w` × `d` is that's `from` studs along it.
    fn frame(&self, from: i64, (w, d): (i64, i64)) -> Frame {
        let (x, z) = match self.side {
            0 => (self.lo.0 + from, self.lo.1),
            1 => (self.lo.0, self.lo.1 + from),
            2 => (self.lo.0 + from, self.hi.1 - d),
            _ => (self.hi.0 - d, self.lo.1 + from),
        };
        #[rustfmt::skip]
        let frame = Frame { x, z, w, d, turn: self.side };
        frame
    }
}

/// What's wrong with a thing, as if whoever put it there hadn't known what
/// it's for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glitch {
    /// It's sunk into the floor, or halfway in the wall.
    Sunk(i64),
    InWall,
    /// It's up in the ceiling.
    Aloft,
    /// There's another on it, and another on that.
    Stacked,
}

impl Glitch {
    fn of(h: u64) -> Option<Self> {
        match rnd(h, 4) % 100 {
            0..3 => Some(Self::Sunk(3)),
            3..6 => Some(Self::Sunk(6)),
            6..11 => Some(Self::InWall),
            11..15 => Some(Self::Aloft),
            15..20 => Some(Self::Stacked),
            _ => None,
        }
    }

    /// Do that to a thing's `pieces`, on a floor whose ceiling's `high`
    /// (units, both).
    fn befall(self, pieces: &mut Vec<Piece>, wg: &WorldGen, (floor, high): (i64, i64)) {
        let end = |p: &Piece| p.0.y + wg.structures.size(p.1, p.2).y as i64;
        let tall = pieces.iter().map(end).max().unwrap_or(floor) - floor;
        let up = match self {
            Self::Sunk(by) => -by * PLATE,
            Self::InWall => return,
            // (Its top's in there.)
            Self::Aloft => (high - floor + 2 * PLATE - tall).max(0),
            Self::Stacked => {
                let one = pieces.clone();
                let most = ((high - floor) / tall.max(PLATE)).min(3);
                for k in 1..most {
                    let up = |p: &Piece| (p.0 + I64Vec3::Y * k * tall, p.1, p.2, p.3);
                    pieces.extend(one.iter().map(up));
                }
                return;
            }
        };
        pieces.iter_mut().for_each(|p| p.0.y += up);
    }
}

/// Put some of `things` along a wall one after the other, but not before a
/// door from and to so many studs along it. If the ceiling's said (`high`),
/// something's wrong with a few of them.
fn line_up(
    c: &mut Canvas,
    wg: &WorldGen,
    (place, door): (Place, Option<(i64, i64)>),
    things: &[Thing],
    (floor, h, lit): (i64, u64, bool),
    high: Option<i64>,
) {
    let (long, deep) = place.size();
    let mut at = (rnd(h, 1) % 3) as i64;
    for k in 0..9 {
        let h = mix(h ^ k);
        let thing = things[(rnd(h, 2) % things.len() as u64) as usize];
        let (w, d) = thing.size();
        if let Some((a, b)) = door.filter(|&(a, b)| at < b + 1 && at + w > a - 1) {
            debug_assert!(a < b);
            at = b + 1;
        }
        // (With room to get by.)
        if at + w > long || d + 3 > deep {
            continue;
        }
        let mut b = Build::new(&wg.structures);
        #[rustfmt::skip]
        Bench { b: &mut b, floor, h, lit }.build(thing);
        let glitch = high.and_then(|high| Glitch::of(h).map(|g| (g, high)));
        // (A pot on a plant would only look like a mistake.)
        let glitch = glitch.filter(|g| thing != Thing::Plant || g.0 != Glitch::Stacked);
        let mut place = place;
        if let Some((Glitch::InWall, _)) = glitch {
            place.sink_in_wall();
        }
        place.frame(at, (w, d)).turn(&mut b);
        if let Some((g, high)) = glitch {
            g.befall(&mut b.out, wg, (floor, high));
        }
        for p in b.out {
            c.set(wg, p);
        }
        at += w + 1 + (rnd(h, 3) % 4) as i64;
    }
}

/// Whether there's furniture in a room of a floor.
pub(super) fn is_furnished(floor: &Floor, m: &Module) -> bool {
    let few = match floor.kind {
        Kind::Lobby if lobby::is_odd(m) || m.space == Space::Gallery => 0,
        Kind::Lobby => 75,
        Kind::Hotel => 90,
        _ => 0,
    };
    !m.is_way() && !m.by_stairs && !m.solid && rnd(m.hash, 120) % 100 < few
}

/// Furnish the rooms of a plan.
pub(super) fn put_furniture(c: &mut Canvas, wg: &WorldGen, plan: &Plan) {
    const OFFICE: [Thing; 8] = [
        Thing::Desk,
        Thing::Desk,
        Thing::Cabinets,
        Thing::Sofa,
        Thing::Plant,
        Thing::Cooler,
        Thing::Boxes,
        Thing::Chairs,
    ];
    const HOTEL: [Thing; 5] = [
        Thing::Wardrobe,
        Thing::Dresser,
        Thing::Armchair,
        Thing::Plant,
        Thing::Dresser,
    ];
    let floor = &plan.floor;
    for m in plan.modules.iter().filter(|m| !m.is_way() && !m.by_stairs) {
        if let Some(core) = Core::of(m).filter(|_| floor.kind == Kind::Garage) {
            core.furnish(c, wg, m, floor.floor);
            continue;
        }
        if !is_furnished(floor, m) {
            continue;
        }
        let (lo, hi) = ((m.lo.0 + 1, m.lo.1 + 1), m.hi);
        let mut bed = floor.kind == Kind::Hotel;
        for (side, way) in [(0, m.north), (1, m.west)] {
            let door = match way {
                Way::Open => continue,
                Way::Wall => None,
                Way::Door(a, b) => Some((a - 1, b - 1)),
            };
            let place = Place { side, lo, hi };
            let h = mix(m.hash ^ (130 + side as u64));
            // (Not into the corner that the wall before has its own in.)
            let to = (floor.floor, h, !m.dark);
            let things: &[Thing] = match floor.kind {
                _ if std::mem::take(&mut bed) => &[Thing::Bed],
                Kind::Hotel => &HOTEL,
                _ => &OFFICE,
            };
            let place = match side {
                1 => Place {
                    lo: (lo.0, lo.1 + 7),
                    ..place
                },
                _ => place,
            };
            let door = door.map(|(a, b)| if side == 1 { (a - 7, b - 7) } else { (a, b) });
            let high = (floor.kind == Kind::Lobby).then_some(floor.ceiling);
            line_up(c, wg, (place, door), things, to, high);
        }
    }
}

/// A room of concrete in the middle of a car park.
#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    what: What,
    /// From and to in its module (studs), with its walls; and where along
    /// its side towards +z its door is.
    lo: (i64, i64),
    hi: (i64, i64),
    door: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Janitor,
    Plant,
    Power,
    Break,
}

/// How wide (studs) and high (plates) its door is.
const DOOR: (i64, i64) = (4, 18);

impl Core {
    pub fn of(m: &Module) -> Option<Self> {
        let (wide, long) = m.size();
        let there = !m.is_way() && !m.by_stairs && wide >= 14 && long >= 13;
        if !there || rnd(m.hash, 140) % 100 >= 45 {
            return None;
        }
        // (Three studs or more all round to walk by.)
        let (w, d) = ((wide - 6).min(16), (long - 6).min(12));
        let what = [What::Janitor, What::Plant, What::Power, What::Break];
        Some(Self {
            what: what[(rnd(m.hash, 141) % 4) as usize],
            lo: (3, 3),
            hi: (3 + w, 3 + d),
            door: 1 + (rnd(m.hash, 142) % (w - 1 - DOOR.0).max(1) as u64) as i64,
        })
    }

    /// What it is, and the stud two before its door.
    #[cfg(test)]
    pub fn door(&self, m: &Module) -> (String, (i64, i64)) {
        let (x, z) = (
            m.lo.0 + 1 + self.lo.0 + self.door + 2,
            m.lo.1 + 1 + self.hi.1,
        );
        (format!("{:?}", self.what), (x, z + 6))
    }

    /// What of it is at a stud.
    pub fn draw(&self, m: &Module, at: In, s: &mut Spot) {
        let (u, v) = (at.u - self.lo.0, at.v - self.lo.1);
        let (w, d) = (self.hi.0 - self.lo.0, self.hi.1 - self.lo.1);
        if !(0..w).contains(&u) || !(0..d).contains(&v) {
            return;
        }
        s.floor = colour::LIGHT_GREY;
        s.ceiling = colour::LIGHT_GREY;
        if u > 0 && v > 0 && u < w - 1 && v < d - 1 {
            let lamp = (u - w / 2).abs() < 2 && v == d / 2;
            if lamp && !m.dark {
                s.ceiling = colour::TUBE;
            }
            return;
        }
        let stripe = match self.what {
            What::Janitor => colour::TEAL,
            What::Plant => colour::DARK_RED,
            What::Power => colour::YELLOW,
            What::Break => colour::DARK_BLUE,
        };
        if v == d - 1 && (self.door..self.door + DOOR.0).contains(&u) {
            s.stands[0] = Some((DOOR.1, 1000, stripe));
            return;
        }
        s.stands = [
            Some((0, 1000, colour::LIGHT_GREY)),
            Some((0, 3, colour::DARK_GREY)),
            Some((3, 6, stripe)),
        ];
    }

    /// Its door and what's in it.
    fn furnish(&self, c: &mut Canvas, wg: &WorldGen, m: &Module, floor: i64) {
        let at = |(u, v): (i64, i64)| (m.lo.0 + 1 + u, m.lo.1 + 1 + v);
        let (lo, hi) = (at(self.lo), at(self.hi));
        let mut b = Build::new(&wg.structures);
        let (x, z) = ((lo.0 + self.door) * STUD, (hi.1 - 1) * STUD);
        b.put("door_1x4x6", x, floor, z, 0, colour::DARK_GREY);
        for p in b.out {
            c.set(wg, p);
        }
        let (back, side): (&[Thing], &[Thing]) = match self.what {
            What::Janitor => (
                &[Thing::Shelves, Thing::Sink, Thing::Bucket, Thing::Shelves],
                &[Thing::Bucket, Thing::Boxes],
            ),
            What::Plant => (&[Thing::Boiler, Thing::Pump], &[Thing::Switchgear]),
            What::Power => (&[Thing::Switchgear], &[Thing::Switchgear, Thing::Bucket]),
            What::Break => (
                &[Thing::Vending, Thing::Chairs, Thing::Cooler],
                &[Thing::Chairs],
            ),
        };
        let (lo, hi) = ((lo.0 + 1, lo.1 + 1), (hi.0 - 1, hi.1 - 1));
        let h = mix(m.hash ^ 150);
        let to = |h: u64| (floor, h, !m.dark);
        let place = Place { side: 0, lo, hi };
        line_up(c, wg, (place, None), back, to(h), None);
        // (Past what's along the back.)
        let lo = (lo.0, lo.1 + 5);
        line_up(
            c,
            wg,
            (Place { side: 1, lo, hi }, None),
            side,
            to(mix(h)),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::world::{Brick, World};

    use super::*;

    const ALL: [Thing; 18] = [
        Thing::Desk,
        Thing::Cabinets,
        Thing::Sofa,
        Thing::Plant,
        Thing::Cooler,
        Thing::Boxes,
        Thing::Chairs,
        Thing::Bed,
        Thing::Wardrobe,
        Thing::Dresser,
        Thing::Armchair,
        Thing::Vending,
        Thing::Shelves,
        Thing::Sink,
        Thing::Bucket,
        Thing::Switchgear,
        Thing::Boiler,
        Thing::Pump,
    ];

    #[test]
    fn furniture_fits_together_in_the_room_it_says_it_takes() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(1, &reg);
        for (thing, h) in ALL
            .into_iter()
            .flat_map(|t| (0..40).map(move |h| (t, mix(h))))
        {
            let mut b = Build::new(&wg.structures);
            #[rustfmt::skip]
            Bench { b: &mut b, floor: 0, h, lit: true }.build(thing);
            let (w, d) = thing.size();
            let most = I64Vec3::new(w * STUD, 18 * PLATE, d * STUD);
            let mut world = World::new();
            for (pos, shape, orient, colour) in b.out {
                let name = &reg.get(shape).unwrap().name;
                let end = pos + wg.structures.size(shape, orient).as_i64vec3();
                assert!(
                    pos.min_element() >= 0 && end.cmple(most).all(),
                    "{thing:?}: {name} from {pos} to {end}"
                );
                let kind = BrickKind { shape, colour };
                let flags = BrickFlags::NATURAL;
                #[rustfmt::skip]
                let brick = Brick { kind, pos, orient, flags, state: 0 };
                let there = world.place(&reg, brick);
                assert!(there.is_ok(), "{thing:?}: {name} at {pos} is in another");
            }
        }
    }
}
