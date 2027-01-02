//! Long slides in the pools, which go straight on from hall to hall: steeply
//! through the floor, then a long way along under the ceiling of the one below,
//! through whatever walls are there, and down into a pool or a funnel. They're
//! let in lengthwise into three blocks in a row ([`RUN`]), one in a row at
//! most; two or three may go side by side.

use std::cell::OnceCell;
use std::sync::Arc;

use brickstead_common::slide::Slide;

use super::rides::{Lane, PAINTS, Patch, Ride, boxes, is_by, lay, over};
use super::*;
use crate::kept::Kept;

/// How many blocks one may go through.
const RUN: i64 = 3;
/// How many of a hundred rows are to have one. How many ways are tried for it,
/// and how many places for each. From the last on only one goes there, not a
/// few.
const OFTEN: u64 = 90;
const WAYS: u64 = 16;
const PLACES: u64 = 120;
const ALONE: u64 = 8;
/// From the middle of one to that of the next beside it (studs), and if they
/// sway: aslant they're wider.
const BESIDE: i64 = 7;
const SWAYING: i64 = 8;
/// How many studs of a row are other things: where one gets in, and out.
const DOOR: i64 = 6;
const POOL: i64 = 16;
/// How many studs a level piece is long, and how few of those there are.
const LEVEL: i64 = 8;
const FEWEST: i64 = 4;

/// What goes down through the floor, and how far (units): then it's right
/// under the ceiling of the lower one.
const HEADS: [(&[Slide], i64); 5] = {
    use Slide::{Slope as S, Steep as D, Tube as T};
    [
        (&[D, S], 168),
        (&[S, D], 168),
        (&[S, S, S, S], 192),
        (&[S, T, S, S, S], 192),
        (&[S, S, S, T, S], 192),
    ]
};
/// What goes down to the lower floor at its end.
const TAILS: [(&[Slide], i64); 2] = [(&[Slide::Slope, Slide::Slope], 96), (&[Slide::Steep], 120)];
/// How far a slide goes down in all: to the floor below, and to where it comes
/// into a funnel.
const DOWN: i64 = 312;
const DOWN_IN: i64 = 192;

/// How many studs `way` goes on for.
fn long(way: &[Slide]) -> i64 {
    way.iter().map(|s| s.long() as i64 / STUD).sum()
}

/// A way for one, by `h`, with a funnel at its end or not, and which of its
/// pieces are see-through.
fn way(h: u64, funnel: bool) -> (Vec<Slide>, std::ops::Range<usize>) {
    let of = |k: u64, n: usize| (rnd(h, k) % n as u64) as usize;
    let (head, by) = HEADS[of(0, HEADS.len())];
    let (tail, last) = TAILS[of(1, TAILS.len())];
    let (tail, left) = match funnel {
        true => (&[Slide::Funnel][..], DOWN_IN - by),
        false => (tail, DOWN - by - last),
    };
    let sway = |k: u64| match of(k, 2) {
        0 => Slide::SwayLeft,
        _ => Slide::SwayRight,
    };
    let down = match left {
        0 => Vec::new(),
        24 => vec![sway(2)],
        _ if of(3, 2) == 0 => vec![Slide::Long],
        _ => vec![sway(2), sway(4)],
    };
    let ends = if funnel { 0 } else { LEVEL + POOL };
    let taken = DOOR + LEVEL + long(head) + long(&down) + long(tail) + ends;
    let taken = taken + if funnel { 24 - 4 } else { 0 };
    let most = (RUN * BLOCK - 2 - taken) / LEVEL;
    let level = FEWEST + (rnd(h, 5) % (most - FEWEST + 1).max(1) as u64) as i64;
    // Under the ceiling: level, but for what goes down somewhere.
    let mut along = vec![Slide::Tube; level as usize];
    if of(6, 100) < 35 {
        // (Open above for a stretch: not where it comes out of the floor.)
        let from = 1 + of(7, along.len() - 2);
        let to = (from + 1 + of(8, 2)).min(along.len() - 1);
        along[from..to].fill(Slide::Chute);
    }
    for (k, piece) in down.into_iter().enumerate() {
        along.insert(of(9 + k as u64, along.len() + 1), piece);
    }
    let first = 1 + head.len();
    let clear = match of(12, 100) < 45 {
        true => {
            let from = first + of(13, along.len() - 1);
            from..(from + 2 + of(14, 2)).min(first + along.len())
        }
        false => 0..0,
    };
    let mut all = vec![Slide::Chute];
    all.extend_from_slice(head);
    all.extend(along);
    all.extend_from_slice(tail);
    if !funnel {
        all.push(Slide::Chute);
    }
    (all, clear)
}

/// The slides of a row, side by side, turned by `turn` quarters: where the
/// first begins is about the origin.
fn lanes(wg: &WorldGen, h: u64, many: i64, turn: u8) -> Vec<Lane> {
    let funnel = many == 1 && rnd(h, 1) % 100 < 30;
    let (way, clear) = way(rnd(h, 2), funnel);
    let paint = rnd(h, 3) as usize;
    let sways = (way.iter()).any(|s| matches!(s, Slide::SwayLeft | Slide::SwayRight));
    let far = if sways { SWAYING } else { BESIDE };
    let aside = Orientation::yaw(turn).apply(IVec3::X).as_i64vec3() * far * STUD;
    (0..many)
        .map(|k| {
            let colour = PAINTS[(paint + k as usize) % PAINTS.len()];
            let mut lane = lay(wg, &way, turn, colour);
            for (i, (_, p)) in lane.iter_mut().enumerate() {
                p.0 += aside * k;
                if clear.contains(&i) {
                    p.3 = colour::GLASS;
                }
            }
            lane
        })
        .collect()
}

/// A row of blocks: its first, and whether it goes along x.
#[derive(Clone, Copy)]
struct Row {
    first: (i64, i64),
    along_x: bool,
}

impl Row {
    /// The one block `b` is in.
    fn of(seed: u64, b: (i64, i64)) -> Self {
        let tile = (b.0.div_euclid(RUN), b.1.div_euclid(RUN));
        let along_x = cell(seed ^ 0x7a11, tile.0, tile.1).is_multiple_of(2);
        let first = match along_x {
            true => (tile.0 * RUN, b.1),
            false => (b.0, tile.1 * RUN),
        };
        Self { first, along_x }
    }

    fn blocks(self) -> [(i64, i64); RUN as usize] {
        std::array::from_fn(|k| match self.along_x {
            true => (self.first.0 + k as i64, self.first.1),
            false => (self.first.0, self.first.1 + k as i64),
        })
    }
}

/// What of the two floors in a row of blocks a slide has to keep clear of.
struct Site<'a> {
    wg: &'a WorldGen,
    floors: [&'a Floor; 2],
    blocks: [(i64, i64); RUN as usize],
    /// Where stairs or a shaft are, and where a canal is, by floor.
    taken: Vec<Patch>,
    canals: [Vec<Patch>; 2],
    boxes: Vec<breakers::Breaker>,
    plans: [[OnceCell<Plan>; RUN as usize]; 2],
}

impl<'a> Site<'a> {
    fn new(wg: &'a WorldGen, floors: [&'a Floor; 2], row: Row) -> Self {
        let blocks = row.blocks();
        let square = |b: (i64, i64), from: i64, to: i64| {
            let (x, z) = (b.0 * BLOCK, b.1 * BLOCK);
            ((x + from, z + from), (x + to, z + to))
        };
        let mut taken = Vec::new();
        for b in blocks {
            if floors
                .iter()
                .any(|f| f.has_stairs(wg.seed, b) != (false, false))
            {
                taken.push(square(b, WELL.0, WELL.1 + 1));
            }
            if floors[0].has_shaft(wg.seed, b) {
                taken.push(square(b, SHAFT_AT.start, SHAFT_AT.end));
            }
        }
        let canals = floors.map(|f| {
            (blocks
                .iter()
                .filter(|b| f.bath(wg.seed, **b) == Bath::Canals))
            .map(|b| square(*b, 0, BLOCK))
            .collect()
        });
        Self {
            wg,
            floors,
            blocks,
            taken,
            canals,
            boxes: (blocks.iter())
                .flat_map(|b| boxes(wg.seed, floors[1], *b))
                .collect(),
            plans: Default::default(),
        }
    }

    /// Whether on floor `n` there are rooms all over `p`, and if it `stands`
    /// there, whether that's off the ways through.
    fn is_free(&self, n: usize, p: Patch, stands: bool) -> bool {
        let (lo, hi) = (p.0, (p.1.0 - 1, p.1.1 - 1));
        let mid = ((lo.0 + hi.0) / 2, (lo.1 + hi.1) / 2);
        let corners = [mid, lo, hi, (lo.0, hi.1), (hi.0, lo.1)];
        !self.canals[n].iter().any(|c| meets(*c, p))
            && corners.into_iter().all(|(x, z)| {
                let b = (x.div_euclid(BLOCK), z.div_euclid(BLOCK));
                let Some(k) = self.blocks.iter().position(|o| *o == b) else {
                    return false;
                };
                let plan =
                    self.plans[n][k].get_or_init(|| Plan::of(self.wg.seed, *self.floors[n], b));
                let m = &plan.modules[plan.at(x, z)];
                !m.solid && !(stands && m.is_way())
            })
    }

    /// Whether what's of such an outline can be there, moved by so much: with
    /// nothing in its way that has to stay, and nobody's way shut by it.
    fn has_room_for(&self, o: &Outline, (x, z): (i64, i64)) -> bool {
        let moved = |p: Patch| ((p.0.0 + x, p.0.1 + z), (p.1.0 + x, p.1.1 + z));
        let wide = |p: Patch| ((p.0.0 - 2, p.0.1 - 2), (p.1.0 + 2, p.1.1 + 2));
        let clear = |p: &Patch| {
            let p = moved(*p);
            !self.taken.iter().any(|t| meets(*t, wide(p)))
                && !self.boxes.iter().any(|b| is_by(p, b))
        };
        o.all.iter().all(clear)
            && (0..2).all(|n| {
                self.is_free(n, moved(o.ends[n]), false)
                    && o.stands[n].iter().all(|p| self.is_free(n, moved(*p), true))
            })
    }
}

/// What a slide is over: all of it, where one gets in and where out, and what
/// stands on each floor, or so low over it that nobody gets under that.
struct Outline {
    all: Vec<Patch>,
    ends: [Patch; 2],
    stands: [Vec<Patch>; 2],
}

impl Outline {
    fn of(wg: &WorldGen, ride: &Ride, [upper, lower]: [&Floor; 2]) -> Self {
        let mut stands = [Vec::new(), Vec::new()];
        let mut all = vec![ride.door, ride.pool];
        for (slide, p) in ride.pieces() {
            let at = over(wg, p);
            all.push(at);
            if p.0.y + wg.structures.size(p.1, p.2).y as i64 > upper.floor {
                stands[0].push(at);
            } else if p.0.y < lower.floor + HEAD && *slide != Slide::Funnel {
                stands[1].push(at);
            }
        }
        Self {
            all,
            ends: [ride.door, ride.pool],
            stands,
        }
    }
}

/// How much room (units) there has to be under one for people to get by.
const HEAD: i64 = 60;

fn meets(a: Patch, b: Patch) -> bool {
    a.0.0 < b.1.0 && a.1.0 > b.0.0 && a.0.1 < b.1.1 && a.1.1 > b.0.1
}

fn planned(wg: &WorldGen, floors: [&Floor; 2], row: Row) -> Option<Ride> {
    let h = cell(floors[0].seed ^ 0x7a12, row.first.0, row.first.1);
    if rnd(h, 0) % 100 >= OFTEN {
        return None;
    }
    let many = match rnd(h, 1) % 100 {
        0..50 => 1,
        50..80 => 2,
        _ => 3,
    };
    let site = Site::new(wg, floors, row);
    let corner = (row.first.0 * BLOCK + 1, row.first.1 * BLOCK + 1);
    let (long, wide) = (RUN * BLOCK - 2, BLOCK - 2);
    let (long, wide) = if row.along_x {
        (long, wide)
    } else {
        (wide, long)
    };
    (0..WAYS).find_map(|k| {
        let h = rnd(h, 10 + k);
        let turn = 2 * (rnd(h, 6) % 2) as u8 + u8::from(row.along_x);
        let lanes = lanes(wg, h, if k < ALONE { many } else { 1 }, turn);
        let mut ride = Ride::new(wg, lanes, floors[0].floor)?;
        let (from, to) = ride.bounds(wg);
        let spare = |all: i64, size: i64| (all - size).try_into().ok().map(|s: u64| s + 1);
        let (x, z) = (spare(long, to.0 - from.0)?, spare(wide, to.1 - from.1)?);
        let outline = Outline::of(wg, &ride, floors);
        let off = (0..PLACES).find_map(|n| {
            let off = (
                corner.0 + (rnd(h, 100 + 2 * n) % x) as i64 - from.0,
                corner.1 + (rnd(h, 101 + 2 * n) % z) as i64 - from.1,
            );
            site.has_room_for(&outline, off).then_some(off)
        })?;
        ride.go(off.0, off.1);
        Some(ride)
    })
}

/// The long slide that goes through block `b`, if one does.
pub(super) fn through(
    wg: &WorldGen,
    (upper, lower): (&Floor, &Floor),
    b: (i64, i64),
) -> Option<Arc<Ride>> {
    static KEPT: Kept<Option<Arc<Ride>>> = Kept::new(2048);
    if upper.kind != Kind::Pools {
        return None;
    }
    let row = Row::of(upper.seed, b);
    let key = (upper.seed ^ wg.seed, row.first.0, row.first.1);
    KEPT.get(key, || planned(wg, [upper, lower], row).map(Arc::new))
        .filter(|r| r.is_in(wg, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::slide::{self, Placed};
    use brickstead_common::world::{Brick, World};

    /// Whatever way one goes, it comes down just as far as the floor below, its
    /// pieces go on into each other, and none's in another or in one beside it.
    #[test]
    fn long_ones_reach_the_floor_below_side_by_side() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        for k in 0..400u64 {
            let (many, turn) = (1 + k as i64 % 3, (k / 3 % 4) as u8);
            let mut world = World::new();
            for lane in lanes(&wg, mix(k), many, turn) {
                let way: Vec<Slide> = lane.iter().map(|p| p.0).collect();
                let last = &lane[lane.len() - 1];
                let foot = if last.0 == Slide::Funnel { 48 } else { 0 };
                assert_eq!(lane[0].1.0.y - last.1.0.y, DOWN - foot, "{way:?}");
                let all: Vec<Placed> = (lane.iter())
                    .map(|(_, p)| {
                        let brick = Brick {
                            kind: BrickKind {
                                shape: p.1,
                                colour: p.3,
                            },
                            pos: p.0,
                            orient: p.2,
                            flags: BrickFlags::NATURAL,
                            state: 0,
                        };
                        assert!(world.place(&reg, brick).is_ok(), "{way:?}, {many} of them");
                        Placed::of(&reg, &brick).unwrap()
                    })
                    .collect();
                for w in all.windows(2) {
                    let on = slide::next(&reg, &world, &w[0], false);
                    assert_eq!(on, Some((w[1], true)), "{way:?}");
                }
            }
        }
    }
}
