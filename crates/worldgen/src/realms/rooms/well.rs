//! Stairs from one floor to the next, round and round a square pillar with
//! lamps in it, and those that come down from hell.

use super::*;
use crate::kept::Kept;

/// How wide it is inside (studs), and its stairs.
const WIDE: i64 = WELL.1 - WELL.0 - 1;
const STEPS: i64 = 4;
/// Once round is so many studs, and goes down so many plates.
const ROUND: i64 = 4 * (WIDE - STEPS);
const TURN: i64 = 32;
/// How thick a step is, and how much room there is to be over one (plates).
const THICK: i64 = 3;
const HEAD: i64 = 16;

/// A stairwell. One comes in at its corner towards -x and -z, from -x.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Well {
    /// Its corner, inside its walls (studs).
    pub x: i64,
    pub z: i64,
    /// Where one steps in, the ceiling there, and where one comes out
    /// (units).
    pub top: i64,
    pub ceiling: i64,
    pub bottom: i64,
}

/// How far along the stairs (u, v) is, once round, in studs from the
/// corner; none in the pillar.
fn along(u: i64, v: i64) -> Option<i64> {
    let far = WIDE - STEPS;
    match (u, v) {
        _ if v < STEPS && u < far => Some(u),
        _ if u >= far && v < far => Some(far + v),
        _ if v >= far && u >= STEPS => Some(2 * far + WIDE - 1 - u),
        _ if u < STEPS && v >= STEPS => Some(3 * far + WIDE - 1 - v),
        _ => None,
    }
}

impl Well {
    /// The one down from `floor` in block (bx, bz).
    pub(super) fn of(seed: u64, floor: &Floor, (bx, bz): (i64, i64)) -> Self {
        Self {
            x: bx * BLOCK + WELL.0 + 1,
            z: bz * BLOCK + WELL.0 + 1,
            top: floor.floor,
            ceiling: floor.ceiling,
            bottom: floor.under(seed).floor,
        }
    }

    /// Whether any of it's between two heights.
    pub(in super::super) fn is_within(&self, lo: i64, hi: i64) -> bool {
        self.bottom < hi && self.ceiling + HOOD > lo
    }

    /// Whether stud (x, z) is in it or one of its walls.
    pub(super) fn has_near(&self, x: i64, z: i64) -> bool {
        let (u, v) = (x - self.x, z - self.z);
        (-1..=WIDE).contains(&u) && (-1..=WIDE).contains(&v)
    }

    /// The top of its steps over (u, v), the highest first: those over its
    /// bottom.
    fn steps(&self, along: i64) -> impl Iterator<Item = i64> + use<> {
        let (top, bottom) = (self.top, self.bottom);
        (0..)
            .map(move |k| (along + k * ROUND - STEPS + 1).max(0) * TURN / ROUND)
            .map(move |down| top - down * PLATE)
            .take_while(move |&y| y > bottom)
    }

    /// Whether (x, z) (units) is too near its hut in hell for anything to
    /// grow there.
    pub(in super::super) fn is_by(&self, x: i64, z: i64) -> bool {
        let (u, v) = (x.div_euclid(STUD) - self.x, z.div_euclid(STUD) - self.z);
        (-PORCH - 14..WIDE + 8).contains(&u) && (-9..WIDE + 8).contains(&v)
    }

    /// Where the door of its hut in hell is (x and z, in units).
    pub fn door(&self) -> (f64, f64) {
        (((self.x - 2) * STUD) as f64, ((self.z + 2) * STUD) as f64)
    }

    /// The hut in hell it's in, from afar: from, to and colour.
    pub fn boxes(&self) -> [(DVec3, DVec3, Colour); 2] {
        let at = |u: i64, y: i64, v: i64| I64Vec3::new((self.x + u) * STUD, y, (self.z + v) * STUD);
        let of = |a: I64Vec3, b: I64Vec3, c| (a.as_dvec3(), b.as_dvec3(), c);
        let roof = self.ceiling + HOOD;
        let end = WIDE + 1;
        [
            of(
                at(-1, self.top - COURSE, -1),
                at(end, roof, end),
                colour::DARK_GREY,
            ),
            of(
                at(-2, self.top + DOOR, 0),
                at(-1, self.ceiling, STEPS),
                colour::TUBE,
            ),
        ]
    }

    /// Hollow it out of what's there and put the stairs in.
    pub(super) fn draw(&self, c: &mut Canvas) {
        for (u, v) in (0..WIDE).flat_map(|v| (0..WIDE).map(move |u| (u, v))) {
            let (x, z) = (self.x + u, self.z + v);
            let Some(s) = along(u, v) else {
                // The pillar, and lamps in the middle of its sides.
                let lamp = u == WIDE / 2 || v == WIDE / 2;
                c.column(x, z, self.bottom, self.ceiling, |y| {
                    let up = (y - self.bottom) / PLATE % TURN;
                    if lamp && (12..18).contains(&up) {
                        colour::TUBE
                    } else {
                        colour::LIGHT_GREY
                    }
                });
                continue;
            };
            c.clear(x, z, self.bottom, self.ceiling);
            let mut lowest = None;
            for y in self.steps(s) {
                c.column(x, z, y - THICK * PLATE, y, |_| colour::DARK_GREY);
                lowest = Some(y);
            }
            // (Nobody gets under the last few.)
            if let Some(y) = lowest.filter(|y| y - (THICK + HEAD) * PLATE < self.bottom) {
                c.column(x, z, self.bottom, y, |_| colour::DARK_GREY);
            }
        }
    }
}

/// How far (units) the roof of the hut in hell is over its ceiling.
const HOOD: i64 = 3 * COURSE;
/// How much room there is in it, and how high its door is.
const HUT: i64 = 7 * COURSE;
const DOOR: i64 = 6 * COURSE;
/// How far (studs) it's clear before the door.
const PORCH: i64 = 13;

/// Hell's in cells of so many blocks a side, with one way down in each
/// where there's a place for it.
const SPREAD: i64 = 10;

/// The stairs down from hell in block (bx, bz), if they're there.
pub fn entry(seed: u64, bx: i64, bz: i64) -> Option<Well> {
    if corner(seed, bx, bz) != 3 {
        return None;
    }
    entry_of(seed, bx.div_euclid(SPREAD), bz.div_euclid(SPREAD))
        .filter(|w| (w.x.div_euclid(BLOCK), w.z.div_euclid(BLOCK)) == (bx, bz))
}

/// Those with any of their hut or shaft in a box (units).
pub fn entries(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Well> {
    let cell = |v: i64| v.div_euclid(SPREAD * BLOCK * STUD);
    let reach = (WIDE + PORCH + 2) * STUD;
    let cells = |(lo, hi): (i64, i64)| cell(lo - reach)..=cell(hi + reach);
    cells(z)
        .flat_map(|j| cells(x).map(move |i| (i, j)))
        .filter_map(|(i, j)| entry_of(seed, i, j))
        .filter(|w| {
            let by =
                |at: i64, (lo, hi): (i64, i64)| at * STUD < hi + reach && at * STUD > lo - reach;
            by(w.x, x) && by(w.z, z)
        })
        .collect()
}

/// The nearest to a place (units), within a few cells of it.
pub fn entry_near(seed: u64, x: f64, z: f64) -> Option<Well> {
    let cell = |v: f64| (v / (SPREAD * BLOCK * STUD) as f64).floor() as i64;
    let far = |w: &Well| {
        let (dx, dz) = ((w.x * STUD) as f64 - x, (w.z * STUD) as f64 - z);
        (dx * dx + dz * dz) as i64
    };
    (-3..=3)
        .flat_map(|j| (-3..=3).map(move |i| (i, j)))
        .filter_map(|(i, j)| entry_of(seed, cell(x) + i, cell(z) + j))
        .min_by_key(far)
}

fn entry_of(seed: u64, i: i64, j: i64) -> Option<Well> {
    static KEPT: Kept<Option<Well>> = Kept::new(4096);
    KEPT.get((seed, i, j), || planned(seed, i, j))
}

/// Where in cell (i, j) of hell there's a place for one: on dry land that's
/// level and in one piece, with room over it.
fn planned(seed: u64, i: i64, j: i64) -> Option<Well> {
    let h = cell(seed ^ ROOMS_SALT ^ 5, i, j);
    let first = Floor::all(seed, 1).next()?;
    let from = rnd(h, 1) % (SPREAD * SPREAD) as u64;
    (0..SPREAD * SPREAD)
        .map(|k| (from as i64 + k * 37) % (SPREAD * SPREAD))
        .map(|k| (i * SPREAD + k % SPREAD, j * SPREAD + k / SPREAD))
        .filter(|&(bx, bz)| corner(seed, bx, bz) == 3)
        .find_map(|(bx, bz)| {
            let (x, z) = (bx * BLOCK + WELL.0 + 1, bz * BLOCK + WELL.0 + 1);
            let (mut low, mut high) = (i64::MAX, i64::MIN);
            for (u, v) in [
                (7, 7),
                (-8, 2),
                (-1, 0),
                (15, 0),
                (0, 15),
                (15, 15),
                (-8, 15),
            ] {
                let r = hell_ground(seed, (x + u) * STUD, (z + v) * STUD);
                let whole = r.lid < r.land && r.land > LAVA_LEVEL + 40;
                if !whole || r.ruin.is_some() || r.roof < r.land + 300 {
                    return None;
                }
                (low, high) = (low.min(r.land), high.max(r.land));
            }
            let top = (high + PLATE).div_euclid(PLATE) * PLATE;
            (high - low < 70).then_some(Well {
                x,
                z,
                top,
                ceiling: top + HUT,
                bottom: first.floor,
            })
        })
}

/// Draw the hut in hell that `w`'s in, and its shaft down through all that's
/// open under it.
pub(in crate::realms) fn hut(w: &Well, c: &mut Canvas) {
    let roof = w.ceiling + HOOD;
    // The way to the door, level by it and then down in steps, as the land
    // may be lower.
    for (u, v) in (-3..8).flat_map(|v| (-1 - PORCH..-1).map(move |u| (u, v))) {
        let (x, z) = (w.x + u, w.z + v);
        c.dry(x, z);
        let down = (-3 - u).max(0) / 2 * COURSE;
        c.column(x, z, w.top - 7 * COURSE, w.top - down, |_| {
            colour::DARK_GREY
        });
        c.clear(x, z, w.top, roof + COURSE);
    }
    for (u, v) in (-1..=WIDE).flat_map(|v| (-1..=WIDE).map(move |u| (u, v))) {
        let (x, z) = (w.x + u, w.z + v);
        c.dry(x, z);
        c.column(x, z, ABYSS, roof, |y| {
            if y >= w.ceiling || y < w.top - COURSE {
                colour::DARK_GREY
            } else if y < w.top {
                colour::DARK_TAN
            } else {
                colour::WALLPAPER
            }
        });
        c.clear(x, z, roof, roof + COURSE);
    }
    w.draw(c);
    for v in 0..STEPS {
        let (x, z) = (w.x - 1, w.z + v);
        c.clear(x, z, w.top, w.top + DOOR);
        // A lamp over the door, to be seen from far off.
        c.column(x, z, w.top + DOOR, w.ceiling, |_| colour::TUBE);
    }
}
