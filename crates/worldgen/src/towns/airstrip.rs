//! Airstrips: a runway out in the country with room for a jet to get off
//! and down again, a hangar with one in it, ready to fly, and somebody to
//! wave.

use brickstead_common::craft::{Craft, ready};
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::shape::ShapeRegistry;
use glam::DVec3;

use super::*;
use crate::harbour::Berth;

/// How long and wide a strip's square is, in studs, and an airport's, which
/// has two runways: as big as fits in a town's cell with its slopes. (The
/// ready jet is off the ground after 70 and stands 30 after coming down.)
pub(super) const STUDS: i64 = 272;
pub(super) const AIRPORT: i64 = 296;
/// Where the runway is across the square, and how wide.
const RUNWAY: (i64, i64) = (150, 32);
/// Where an airport's other one is.
const OTHER: i64 = 246;
/// Where the taxiway is, along the middle, where roads come in.
const TAXI: (i64, i64) = (116, 8);
/// The hangar: how far before the middle of the square, where across it, how
/// wide and deep, and how many courses high. An airport has another before
/// it, so much further on.
const HANGAR: (i64, i64) = (-64, 56);
const ROOM: (i64, i64) = (48, 32);
const HIGH: i64 = 10;
const NEXT: i64 = 52;

/// How far (studs) into the hangar the middle of its jet is: clear of the
/// spare engine at the back, and all of it under the roof.
const JET: i64 = 17;

/// Whether strip `t` is an airport.
fn airport(t: &Town) -> bool {
    t.size == AIRPORT * STUD
}

/// Where along strip `t` its hangars begin.
fn hangars(t: &Town) -> impl Iterator<Item = i64> {
    let first = t.size / STUD / 2 + HANGAR.0;
    (0..1 + i64::from(airport(t))).map(move |k| first - k * NEXT)
}

/// Where across strip `t` its runways are.
fn runways(t: &Town) -> impl Iterator<Item = i64> {
    [RUNWAY.0, OTHER]
        .into_iter()
        .take(1 + usize::from(airport(t)))
}

/// Whether a strip runs along z, not x.
fn turned(t: &Town) -> bool {
    rnd(t.seed, 30).is_multiple_of(2)
}

/// The jets in strip `t`'s hangars, their noses out of the door. (They aren't
/// in the world's bricks: they're put out as boats are.)
pub(super) fn parked<'a>(reg: &'a ShapeRegistry, t: &'a Town) -> impl Iterator<Item = Berth> + 'a {
    hangars(t).filter_map(|i| jet_in(reg, t, i))
}

/// The jet in the hangar that begins at `i`.
fn jet_in(reg: &ShapeRegistry, t: &Town, i: i64) -> Option<Berth> {
    let turned = turned(t);
    let (i, j) = (i + ROOM.0 / 2, HANGAR.1 + JET);
    let (i, j) = if turned { (j, i) } else { (i, j) };
    let (x, z) = (t.x0 + i * STUD, t.z0 + j * STUD);
    let (_, bricks, cables, _) = ready::jet_at(reg, I64Vec3::ZERO);
    let out = if turned { Dir::PosX } else { Dir::PosZ };
    // (On the floor's tiles.)
    let at = DVec3::new(x as f64, (t.ground + PLATE) as f64, z as f64);
    let jet = Craft::new(&bricks, &cables).set_at(reg, at, ready::facing(out))?;
    Some(Berth {
        at: (x / STUD, z / STUD),
        bricks: jet.bricks.iter().filter_map(|b| b.brick(reg)).collect(),
        cables: jet.cables,
        ropes: Vec::new(),
    })
}

/// What's built along a strip, by studs along the runway and across it: it
/// runs along x, or along z if it's `turned`.
struct Laid<'a, 'b> {
    b: &'a mut Build<'b>,
    plan: Plan,
    t: &'a Town,
    turned: bool,
}

impl Laid<'_, '_> {
    fn turn(&self, a: i64, b: i64) -> (i64, i64) {
        if self.turned { (b, a) } else { (a, b) }
    }

    /// Where studs (i, j) are in the world.
    fn at(&self, i: i64, j: i64) -> (i64, i64) {
        let (x, z) = self.turn(i, j);
        (self.t.x0 + x * STUD, self.t.z0 + z * STUD)
    }

    fn paint(&mut self, (i, j): (i64, i64), (w, d): (i64, i64), c: Option<Colour>) {
        let ((x, z), (w, d)) = (self.turn(i, j), self.turn(w, d));
        self.plan.paint(x, z, w, d, c);
    }

    /// Bricks (or plates) one layer high, `up` units over the ground.
    fn fill(&mut self, (i, j): (i64, i64), up: i64, size: (i64, i64), plate: bool, c: Colour) {
        let ((x, z), size) = (self.at(i, j), self.turn(size.0, size.1));
        self.b.fill((x, self.t.ground + up, z), size, plate, c);
    }
}

/// An airstrip, with a way in from the middle of every side a road comes in
/// at (`sides`: low z, high z, low x, high x).
pub(super) fn airstrip(b: &mut Build, t: &Town, sides: [bool; 4]) {
    let h = t.seed;
    let mut s = Laid {
        b,
        plan: Plan::new(t.size / STUD),
        t,
        turned: turned(t),
    };
    let [z0, z1, x0, x1] = sides;
    let sides = if s.turned {
        [z0, z1, x0, x1]
    } else {
        [x0, x1, z0, z1]
    };
    ways(&mut s, sides);
    let trim = pick(h, 31, &[colour::RED, colour::ORANGE, colour::BLUE]);
    for i in hangars(t) {
        hangar(&mut s, i, trim);
    }
    let half = t.size / STUD / 2;
    tower(&mut s, trim);
    let mut fuel = half + 36;
    if airport(t) {
        terminal(&mut s, half + 34, trim);
        fuel = half + 102;
    }
    lights(&mut s);
    windsock(&mut s);
    // Fuel, by the apron.
    for k in 0..3 {
        let at = (fuel + 4 * k, 80);
        s.paint(at, (2, 2), None);
        for c in 0..4 {
            let colour = if c == 2 { trim } else { colour::WHITE };
            let (x, z) = s.at(at.0, at.1);
            s.b.put("round_brick_2x2", x, t.ground + c * COURSE, z, 0, colour);
        }
    }
    s.plan.tile(s.b, t);
}

/// The runways with their markings, the taxiway, the apron, and the ways in
/// where a road ends: at either end of the taxiway, behind the hangar, and
/// across the runway.
fn ways(s: &mut Laid, [low, high, behind, over]: [bool; 4]) {
    let (grey, dark, white) = (colour::LIGHT_GREY, colour::DARK_GREY, colour::WHITE);
    let long = s.t.size / STUD;
    let (half, (taxi, wide)) = (long / 2, TAXI);
    let from = if low { 0 } else { 4 };
    let to = if high { long } else { long - 4 };
    s.paint((from, taxi), (to - from, wide), Some(grey));
    let from = if behind { 0 } else { taxi };
    let to = if over { long } else { RUNWAY.0 };
    s.paint((half - 4, from), (8, to - from), Some(grey));
    // Before all that's built.
    let doors = HANGAR.1 + ROOM.1;
    let first = hangars(s.t).last().unwrap_or(half) - 4;
    let last = if airport(s.t) { half + 114 } else { half + 52 };
    s.paint((first, doors), (last - first, taxi - doors), Some(grey));
    let far = runways(s.t).last().unwrap_or(RUNWAY.0);
    for i in [4, long - 20] {
        s.paint((i, taxi + wide), (16, far - taxi - wide), Some(grey));
    }
    let broad = RUNWAY.1;
    for run in runways(s.t) {
        s.paint((0, run), (long, broad), Some(dark));
        // Stripes over both ends, and dashes along the middle.
        for i in [4, long - 16] {
            for k in 0..8 {
                s.paint((i, run + 1 + 4 * k), (12, 2), Some(white));
            }
        }
        for i in (24..long - 24).step_by(16) {
            s.paint((i, run + broad / 2 - 1), (8, 2), Some(white));
        }
    }
}

/// Three walls and a low vault of a roof, open to the apron, from `i` on.
fn hangar(s: &mut Laid, i: i64, trim: Colour) {
    let (j, (w, d)) = (HANGAR.1, ROOM);
    s.paint((i, j), (w, d), None);
    s.paint((i + 1, j + 1), (w - 2, d - 1), Some(colour::LIGHT_GREY));
    for c in 0..HIGH {
        let colour = if c == HIGH - 2 { trim } else { colour::WHITE };
        let up = c * COURSE;
        // The corners belong to the back and to the sides in turn.
        let k = c % 2;
        s.fill((i + k, j), up, (w - 2 * k, 1), false, colour);
        for side in [i, i + w - 1] {
            s.fill((side, j + 1 - k), up, (1, d - 1 + k), false, colour);
        }
    }
    let mut up = HIGH * COURSE;
    // (Over the open side it's held by the roof.)
    s.fill((i + 1, j + d - 1), up - COURSE, (w - 2, 1), false, trim);
    let ((x, z), (dx, dz)) = (s.at(i, j), s.turn(w, d));
    deck(s.b, x, s.t.ground + up, z, dx, dz, colour::LIGHT_GREY);
    up += 2 * PLATE;
    for k in 1..=4 {
        s.fill((i, j + 2 * k), up, (w, d - 4 * k), true, colour::LIGHT_GREY);
        up += PLATE;
    }
    // A spare engine on its cradle, in the corner.
    let at = (i + 4, j + 3);
    s.paint(at, (6, 6), None);
    s.fill(at, 0, (6, 6), true, colour::BLACK);
    s.fill((at.0 + 1, at.1), PLATE, (4, 6), false, colour::ORANGE);
    let (x, z) = s.at(at.0 + 1, at.1);
    let yaw = u8::from(s.turned);
    let y = s.t.ground + PLATE + COURSE;
    s.b.put("jet_engine", x, y, z, yaw, colour::LIGHT_GREY);
}

/// The house whoever minds the strip lives in, a glass room on its roof.
fn tower(s: &mut Laid, trim: Colour) {
    const W: i64 = 12;
    let at = (s.t.size / STUD / 2 + 16, HANGAR.1 + ROOM.1 - W);
    // (An airport's sees over its terminal.)
    let storeys = if airport(s.t) { 4 } else { 2 };
    s.paint(at, (W, W), None);
    let ((x, z), y) = (s.at(at.0, at.1), s.t.ground);
    let style = (colour::WHITE, colour::BLUE_GLASS, trim);
    building(
        s.b,
        (x, y, z),
        (W, W),
        storeys,
        style,
        Some(colour::LIGHT_GREY),
    );
    let (x, z, mut y) = (x + 2 * STUD, z + 2 * STUD, y + storeys * STOREY);
    for c in [colour::WHITE, colour::GLASS, colour::GLASS] {
        s.b.ring((x, y, z), (W - 4, W - 4), 1, 0, c);
        y += COURSE;
    }
    deck(s.b, x, y, z, W - 4, W - 4, trim);
    y += 2 * PLATE;
    for k in 0..5 {
        let c = [colour::RED, colour::WHITE][k as usize % 2];
        s.b.put(
            "round_brick_1x1",
            x + 3 * STUD,
            y + k * COURSE,
            z + 3 * STUD,
            0,
            c,
        );
    }
}

/// An airport's terminal: a long hall of glass from `i` on, one side to the
/// apron, with a door at either end and rows of seats to wait on.
fn terminal(s: &mut Laid, i: i64, trim: Colour) {
    const LONG: i64 = 60;
    const DEEP: i64 = 16;
    let j = HANGAR.1 + ROOM.1 - DEEP;
    s.paint((i, j), (LONG, DEEP), None);
    s.paint(
        (i + 1, j + 1),
        (LONG - 2, DEEP - 2),
        Some(colour::LIGHT_GREY),
    );
    for c in 0..8 {
        let up = c * COURSE;
        let window = (1..=5).contains(&c);
        let colour = match c {
            _ if window => colour::BLUE_GLASS,
            7 => trim,
            _ => colour::WHITE,
        };
        // The corners belong to the long walls and to the ends in turn.
        let k = c % 2;
        for side in [j, j + DEEP - 1] {
            s.fill((i + k, side), up, (LONG - 2 * k, 1), false, colour);
        }
        for end in [i, i + LONG - 1] {
            let (from, to) = (j + 1 - k, j + DEEP - 1 + k);
            if c < 5 {
                let door = j + DEEP / 2 - 2;
                s.fill((end, from), up, (1, door - from), false, colour);
                s.fill((end, door + 4), up, (1, to - door - 4), false, colour);
            } else {
                s.fill((end, from), up, (1, to - from), false, colour);
            }
        }
        // Pillars, for the roof.
        for k in 1..4 {
            let at = (i + LONG * k / 4 - 1, j + DEEP / 2 - 1);
            s.paint(at, (2, 2), None);
            s.fill(at, up, (2, 2), false, colour::WHITE);
        }
    }
    let ((x, z), (dx, dz)) = (s.at(i, j), s.turn(LONG, DEEP));
    let y = s.t.ground;
    deck(s.b, x, y + 8 * COURSE, z, dx, dz, colour::WHITE);
    // (Looking out over the apron.)
    let out = if s.turned { Dir::PosX } else { Dir::PosZ };
    let yaw = (0..4).find(|&y| Orientation::yaw(y).apply_dir(Dir::NegZ) == out);
    let yaw = yaw.unwrap_or(0);
    for k in 0..4 {
        for side in [j + 3, j + DEEP - 5] {
            for n in 0..4 {
                let at = (i + 4 + 14 * k + 2 * n, side);
                s.paint(at, (2, 2), None);
                let (x, z) = s.at(at.0, at.1);
                s.b.put("seat_2x2", x, y, z, yaw, trim);
            }
        }
    }
}

/// Lamps down both sides of the runways, clear of wing tips and the ways
/// across.
fn lights(s: &mut Laid) {
    let (long, broad) = (s.t.size / STUD, RUNWAY.1);
    for run in runways(s.t) {
        for i in (24..long / 2 - 19).rev().step_by(24) {
            for i in [i, long - 1 - i] {
                for j in [run - 7, run + broad + 6] {
                    let (x, z) = s.at(i, j);
                    solar_lamp(s.b, x, s.t.ground, z);
                }
            }
        }
    }
}

/// A striped sock on a mast, across the runway from the hangar.
fn windsock(s: &mut Laid) {
    let (i, j) = (s.t.size / STUD / 2 - 60, RUNWAY.0 + RUNWAY.1 + 20);
    let (x, z) = s.at(i, j);
    for c in 0..7 {
        let y = s.t.ground + c * COURSE;
        s.b.put("round_brick_1x1", x, y, z, 0, colour::WHITE);
    }
    for (k, c) in [colour::ORANGE, colour::WHITE, colour::ORANGE]
        .into_iter()
        .enumerate()
    {
        let k = k as i64;
        s.fill((i + 2 * k, j), 7 * COURSE + k * PLATE, (3, 1), true, c);
    }
}
