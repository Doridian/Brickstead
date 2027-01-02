//! Closed slides in the pools: in by a chute upstairs, through the floor,
//! round and round, and out into a pool on the floor under it, or into a
//! funnel one goes round in till it drops one into the water. Each keeps to
//! its own block, and only to one without stairs or canals. Those that go
//! straight on through a few blocks are in `tunnels.rs`.

use brickstead_common::lattice::{UnitBox, WorldBox};
use brickstead_common::slide::{FUNNEL, MID, Slide, TURN};

use std::sync::Arc;

use super::*;
use crate::features::Piece;

/// How many of a hundred blocks with room for one have one.
const OFTEN: u64 = 85;
/// How many places are tried.
const TRIES: u64 = 12;
/// How deep (plates) it is where one comes out, and where a funnel's foot is
/// over the floor.
const DEEP: i64 = 18;
const FOOT: i64 = 48;
/// A pillar's in the middle of what goes round so many quarters.
const ROUND: usize = 4;
/// How high (plates) the basin is that it's fed from: as the chute's sides.
/// (Lower, now and then a little would slop over.)
const HIGH: i32 = 6;
/// What's no higher than this (units) over the lower floor isn't hung up.
const LOW: i64 = 100;

/// The ways they go. All come down as far as it's from one floor of the
/// pools to the next ([`they_reach_the_floor_below`]).
const WAYS: [&[Slide]; 7] = {
    use Slide::{Chute as C, Funnel as F, Left as L, Right as R, Slope as S, Tube as T};
    [
        &[C, L, L, L, L, L, L, L, L, L, L, L, L, L, T, C],
        &[C, S, S, R, R, R, R, R, R, R, R, R, C],
        &[C, S, L, S, R, R, R, R, R, R, R, R, C],
        &[C, T, R, R, R, R, R, R, R, R, R, R, R, R, R, C],
        &[C, L, L, L, L, L, L, L, L, F],
        &[C, S, S, L, L, L, L, F],
        &[C, R, R, R, R, L, L, L, L, F],
    ]
};
/// From which on they're funnels: there's one now and then.
const FUNNELS: usize = 4;

/// What they're painted.
pub(super) const PAINTS: [Colour; 7] = [
    colour::YELLOW,
    colour::RED,
    colour::MEDIUM_BLUE,
    colour::ORANGE,
    colour::TEAL_GLASS,
    colour::BLUE_GLASS,
    colour::LIME,
];

/// Something level: from and to (studs, x and z).
pub(super) type Patch = ((i64, i64), (i64, i64));

/// The pieces of one from the top down, where they are.
pub(super) type Lane = Vec<(Slide, Piece)>;

/// Whether box `b` is in `p` or right by it.
pub(super) fn is_by(p: Patch, b: &breakers::Breaker) -> bool {
    near(p, 3, (b.at.x.div_euclid(STUD), b.at.z.div_euclid(STUD)))
}

/// A slide, or a few side by side.
pub(super) struct Ride {
    pub lanes: Vec<Lane>,
    /// Where one gets in, and where one comes out.
    pub door: Patch,
    pub pool: Patch,
}

pub(super) fn patch(b: WorldBox) -> Patch {
    let of = |v: I64Vec3| (v.x.div_euclid(STUD), v.z.div_euclid(STUD));
    (of(b.min), of(b.max))
}

/// Whether stud (x, z) is in `p` or no further than `by` from it.
fn near((lo, hi): Patch, by: i64, (x, z): (i64, i64)) -> bool {
    (lo.0 - by..hi.0 + by).contains(&x) && (lo.1 - by..hi.1 + by).contains(&z)
}

/// From where to where both are.
fn both(a: Patch, b: Patch) -> Patch {
    let lo = (a.0.0.min(b.0.0), a.0.1.min(b.0.1));
    (lo, (a.1.0.max(b.1.0), a.1.1.max(b.1.1)))
}

/// What the box of a piece is over.
pub(super) fn over(wg: &WorldGen, p: &Piece) -> Patch {
    let size = wg.structures.size(p.1, p.2).as_i64vec3();
    patch(WorldBox {
        min: p.0,
        max: p.0 + size,
    })
}

pub(super) fn studs((lo, hi): Patch) -> impl Iterator<Item = (i64, i64)> {
    (lo.1..hi.1).flat_map(move |z| (lo.0..hi.0).map(move |x| (x, z)))
}

/// Where a piece's own frame has its origin.
fn origin_of(wg: &WorldGen, &(at, shape, orient, _): &Piece) -> I64Vec3 {
    let size = wg.structures.size(shape, Orientation::yaw(0));
    let corner = orient.apply_box(UnitBox::new(IVec3::ZERO, size)).min;
    at - corner.as_i64vec3()
}

/// `b` of a piece's own frame in the world.
fn of_piece(wg: &WorldGen, p: &Piece, b: UnitBox) -> WorldBox {
    p.2.apply_box(b).to_world(origin_of(wg, p))
}

/// The pieces of `way`, the first with its corner about the origin and
/// turned by `turn` quarters.
pub(super) fn lay(wg: &WorldGen, way: &[Slide], turn: u8, paint: Colour) -> Lane {
    let mut out: Lane = Vec::new();
    let mut at = I64Vec3::ZERO;
    let mut q = turn;
    for &slide in way {
        let shape = wg.structures.get(slide.name());
        let mut piece = (I64Vec3::ZERO, shape, Orientation::yaw(q), paint);
        let (begin, end) = slide.ends();
        let place = |piece: &Piece, p: DVec3| {
            origin_of(wg, piece) + piece.2.apply(p.round().as_ivec3()).as_i64vec3()
        };
        piece.0 = at - place(&piece, begin.at);
        if let Some(end) = end {
            at = place(&piece, end.at);
        }
        // (A quarter turn by yaw is from +z to +x: to the left.)
        q = (q as i32 + slide.turns() as i32).rem_euclid(4) as u8;
        out.push((slide, piece));
    }
    out
}

/// A block's own number, for its slide.
fn number(upper: &Floor, b: (i64, i64)) -> u64 {
    cell(upper.seed ^ 0x51d3, b.0, b.1)
}

/// Whether block `b` has a slide from `upper` down to `lower`, if it has room
/// for one.
pub(super) fn is_for(seed: u64, upper: &Floor, lower: &Floor, b: (i64, i64)) -> bool {
    let free =
        |f: &Floor| f.has_stairs(seed, b) == (false, false) && f.bath(seed, b) != Bath::Canals;
    upper.kind == Kind::Pools
        && rnd(number(upper, b), 0) % 100 < OFTEN
        && free(upper)
        && free(lower)
}

impl Ride {
    /// That of block `b`, from `upper` down to `lower`, if it has one.
    /// `boxes` are in walls that have to stay.
    pub fn of(
        wg: &WorldGen,
        (upper, lower): (&Floor, &Floor),
        b: (i64, i64),
        boxes: &[breakers::Breaker],
    ) -> Option<Self> {
        if !is_for(wg.seed, upper, lower, b) {
            return None;
        }
        let h = number(upper, b);
        let paint = PAINTS[(rnd(h, 1) % PAINTS.len() as u64) as usize];
        let plans = [upper, lower].map(|f| Plan::of(wg.seed, *f, b));
        (0..TRIES).find_map(|k| {
            let h = rnd(h, 10 + k);
            let funnel = rnd(h, 1) % 100 < 30;
            let ways = if funnel {
                &WAYS[FUNNELS..]
            } else {
                &WAYS[..FUNNELS]
            };
            let way = ways[(rnd(h, 2) % ways.len() as u64) as usize];
            let pieces = lay(wg, way, (rnd(h, 3) % 4) as u8, paint);
            let mut ride = Self::new(wg, vec![pieces], upper.floor)?;
            let (from, to) = ride.bounds(wg);
            let spare = |size: i64| (BLOCK - 2 - size).try_into().ok().map(|s: u64| s + 1);
            let (x, z) = (spare(to.0 - from.0)?, spare(to.1 - from.1)?);
            ride.go(
                b.0 * BLOCK + 1 + (rnd(h, 4) % x) as i64 - from.0,
                b.1 * BLOCK + 1 + (rnd(h, 5) % z) as i64 - from.1,
            );
            Some(ride).filter(|r| r.is_open(&plans) && !boxes.iter().any(|b| r.cuts(wg, b)))
        })
    }

    /// Of such pieces, moved so that one gets in at height `floor`.
    pub fn new(wg: &WorldGen, mut lanes: Vec<Lane>, floor: i64) -> Option<Self> {
        let up = floor - lanes.first()?.first()?.1.0.y;
        lanes.iter_mut().flatten().for_each(|p| p.1.0.y += up);
        let s = STUD as i32;
        // (A few side by side have no more than their own.)
        let side = i32::from(lanes.len() == 1);
        let flat = |x0: i32, z0: i32, x1: i32, z1: i32| {
            UnitBox::new(IVec3::new(x0, 0, z0) * s, IVec3::new(x1, 1, z1) * s)
        };
        let door = |p: &Lane| patch(of_piece(wg, &p[0].1, flat(-side, -6, 6 + side, 8)));
        let pool = |p: &Lane| {
            let (slide, last) = p.last().expect("it has an end");
            let b = match slide {
                Slide::Funnel => flat(0, 0, FUNNEL / s, FUNNEL / s),
                _ => flat(-3 * side, 8, 6 + 3 * side, 24),
            };
            patch(of_piece(wg, last, b))
        };
        Some(Self {
            door: lanes.iter().map(door).reduce(both)?,
            pool: lanes.iter().map(pool).reduce(both)?,
            lanes,
        })
    }

    /// From where to where it is.
    pub fn bounds(&self, wg: &WorldGen) -> Patch {
        let ends = both(self.door, self.pool);
        self.pieces().map(|p| over(wg, &p.1)).fold(ends, both)
    }

    /// Move it by so many studs.
    pub fn go(&mut self, x: i64, z: i64) {
        for p in self.lanes.iter_mut().flatten() {
            p.1.0 += I64Vec3::new(x, 0, z) * STUD;
        }
        for (lo, hi) in [&mut self.door, &mut self.pool] {
            (*lo, *hi) = ((lo.0 + x, lo.1 + z), (hi.0 + x, hi.1 + z));
        }
    }

    /// All of its pieces.
    pub fn pieces(&self) -> impl Iterator<Item = &(Slide, Piece)> {
        self.lanes.iter().flatten()
    }

    /// Whether any of it is in block `b`.
    pub fn is_in(&self, wg: &WorldGen, b: (i64, i64)) -> bool {
        let of = |(lo, hi): Patch| {
            let (x, z) = (b.0 * BLOCK, b.1 * BLOCK);
            lo.0 < x + BLOCK && hi.0 > x && lo.1 < z + BLOCK && hi.1 > z
        };
        of(self.door) || of(self.pool) || self.pieces().any(|p| of(over(wg, &p.1)))
    }

    /// Whether one can get to where it begins, and away from where it ends.
    fn is_open(&self, [upper, lower]: &[Plan; 2]) -> bool {
        let mid = |(lo, hi): Patch| ((lo.0 + hi.0) / 2, (lo.1 + hi.1) / 2);
        let room = |plan: &Plan, (x, z): (i64, i64)| !plan.modules[plan.at(x, z)].solid;
        let out = self.pool;
        room(upper, mid(self.door))
            && room(lower, mid(out))
            && (room(lower, out.0) || room(lower, (out.1.0 - 1, out.1.1 - 1)))
    }

    /// Whether any of it's where box `b` is.
    fn cuts(&self, wg: &WorldGen, b: &breakers::Breaker) -> bool {
        let at = [self.door, self.pool].into_iter();
        at.chain(self.pieces().map(|p| over(wg, &p.1)))
            .any(|p| is_by(p, b))
    }

    /// Put it there, in place of what of the floors is in its way.
    pub fn draw(
        &self,
        c: &mut Canvas,
        (wg, reg): (&WorldGen, &ShapeRegistry),
        (upper, lower): (&Floor, &Floor),
    ) {
        let under = |f: &Floor| f.floor - (DEEPEST + 1) * PLATE;
        let firm = |c: &mut Canvas, f: &Floor, (x, z): (i64, i64)| {
            c.dry_between(x, z, under(f), f.floor);
            c.column(x, z, under(f), f.floor, |_| colour::POOL_TILE);
            c.smooth(x, z, f.floor - PLATE);
        };
        // Level ground to get in from, and none of the water next to where
        // it goes through the floor.
        for at in studs(self.door) {
            firm(c, upper, at);
            c.clear(at.0, at.1, upper.floor, upper.ceiling);
        }
        for (_, p) in self.pieces() {
            for (x, z, lo, hi) in spans(reg, p) {
                let round = (-1..=1).flat_map(|v| (-1..=1).map(move |u| (x + u, z + v)));
                if lo < upper.floor && hi > under(upper) {
                    round.for_each(|at| firm(c, upper, at));
                }
            }
        }
        // Where one comes out: shallower towards the sides, for getting out
        // of it.
        let (lo, hi) = self.pool;
        let ends = || self.lanes.iter().filter_map(|l| l.last());
        let is_funnel = ends().any(|(last, _)| *last == Slide::Funnel);
        for (x, z) in studs(self.pool) {
            let aside = (x - lo.0).min(hi.0 - 1 - x).min(z - lo.1).min(hi.1 - 1 - z);
            let deep = DEEP.min(3 * (aside + 1));
            c.clear(x, z, lower.floor - deep * PLATE, lower.ceiling);
            c.dry_between(x, z, under(lower), lower.floor);
            c.pour(x, z, under(lower), lower.floor - PLATE, Fluid::Water);
        }
        for (_, foot) in ends() {
            if is_funnel {
                // (Its legs are the only thing of it that's down there.)
                let legs = [(4, 4), (18, 4), (4, 18), (18, 18)].map(|(x, z)| {
                    let (lo, s) = (IVec3::new(x, 0, z), STUD as i32);
                    let b = UnitBox::new(lo * s, (lo + IVec3::new(2, 1, 2)) * s);
                    patch(of_piece(wg, foot, b))
                });
                for (x, z) in legs.into_iter().flat_map(studs) {
                    firm(c, lower, (x, z));
                    c.column(x, z, lower.floor, foot.0.y, |_| colour::POOL_TILE);
                }
            } else {
                for (x, z, ..) in spans(reg, foot) {
                    firm(c, lower, (x, z));
                }
            }
        }
        for (x, z) in self
            .middles(wg)
            .into_iter()
            // (Not in the bowl, or where one drops.)
            .filter(|&(x, z)| !is_funnel || !near(self.pool, 2, (x, z)))
            .flat_map(|(x, z)| studs(((x - 2, z - 2), (x + 2, z + 2))))
        {
            c.column(x, z, under(lower), lower.ceiling, |_| colour::POOL_TILE);
        }
        for (slide, p) in self.pieces() {
            let mut all = spans(reg, p);
            if *slide == Slide::Funnel {
                // (Nothing's in its bowl.)
                all.iter_mut().for_each(|s| s.3 = s.3.max(p.0.y + 2 * FOOT));
            }
            if *slide == Slide::Chute {
                // (Room over it, for who's in it.)
                for &(x, z, lo, _) in &all {
                    c.clear(x, z, lo, lo + 2 * MID as i64);
                }
            }
            if !matches!(slide, Slide::Chute | Slide::Tube | Slide::Funnel) {
                // (It's rounder than its boxes, whose corners would show in
                // it.)
                for &(x, z, lo, hi) in &all {
                    c.clear(x, z, lo - 2 * PLATE, hi + 2 * PLATE);
                }
            }
            c.set_hollow(p, &all);
        }
        self.hang(c, wg, lower);
        for lane in &self.lanes {
            feed(c, wg, &lane[0].1);
        }
        self.springs(wg).for_each(|p| c.set(wg, p));
    }

    /// What holds up what goes along under the lower floor's ceiling.
    fn hang(&self, c: &mut Canvas, wg: &WorldGen, lower: &Floor) {
        let (s, mid) = (STUD as i32, MID / STUD as i32);
        for (_, p) in self.pieces().filter(|p| p.0 == Slide::Tube) {
            let top = p.0.y + 2 * MID as i64;
            let on = UnitBox::new(IVec3::new(mid - 1, 0, 3) * s, IVec3::new(mid + 1, 1, 5) * s);
            if (lower.floor + LOW..lower.ceiling).contains(&top) {
                for (x, z) in studs(patch(of_piece(wg, p, on))) {
                    c.column(x, z, top, lower.ceiling, |_| colour::WHITE);
                }
            }
        }
    }

    /// The springs at its top: four for each slide.
    fn springs(&self, wg: &WorldGen) -> impl Iterator<Item = Piece> {
        let (s, p) = (STUD as i32, PLATE as i32);
        let spring = wg.structures.get("spring");
        let all = self.lanes.iter().filter_map(|l| l.first());
        all.flat_map(move |(_, top)| {
            (MID / s - 2..MID / s + 2).map(move |x| {
                let (lo, hi) = (
                    IVec3::new(x * s, 2 * p, -s),
                    IVec3::new((x + 1) * s, 3 * p, 0),
                );
                let at = of_piece(wg, top, UnitBox::new(lo, hi)).min;
                (at, spring, Orientation::yaw(0), colour::POOL_TILE)
            })
        })
    }

    /// What it goes round often enough for a pillar to be there (studs).
    fn middles(&self, wg: &WorldGen) -> Vec<(i64, i64)> {
        let middle = |(slide, p): &(Slide, Piece)| {
            let x = match slide {
                Slide::Left => TURN as i32 + MID,
                Slide::Right => 0,
                _ => return None,
            };
            let at = origin_of(wg, p) + p.2.apply(IVec3::X * x).as_i64vec3();
            Some((at.x.div_euclid(STUD), at.z.div_euclid(STUD)))
        };
        let all: Vec<_> = self.pieces().filter_map(middle).collect();
        let often = |at: &(i64, i64)| all.iter().filter(|o| *o == at).count() > ROUND;
        let mut out: Vec<_> = all.iter().copied().filter(often).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// What gives the slide that begins with `top` its water: a basin for four
/// springs behind where one gets in, as anybody could build. From there on it's
/// water like any other.
fn feed(c: &mut Canvas, wg: &WorldGen, top: &Piece) {
    let (s, p) = (STUD as i32, PLATE as i32);
    let (from, to) = (MID / s - 2, MID / s + 2);
    let part = |x: (i32, i32), y: (i32, i32), z: (i32, i32)| {
        let (lo, hi) = (IVec3::new(x.0, 0, z.0), IVec3::new(x.1, 0, z.1));
        let (lo, hi) = ((lo * s).with_y(y.0 * p), (hi * s).with_y(y.1 * p));
        of_piece(wg, top, UnitBox::new(lo, hi))
    };
    for b in [
        part((from - 1, to + 1), (0, HIGH), (-2, -1)),
        part((from - 1, from), (0, HIGH), (-1, 0)),
        part((to, to + 1), (0, HIGH), (-1, 0)),
        part((from, to), (0, 2), (-1, 0)),
    ] {
        for (x, z) in studs(patch(b)) {
            c.column(x, z, b.min.y, b.max.y, |_| colour::POOL_TILE);
        }
    }
}

/// From how low to how high (units) a piece goes over each stud it's over:
/// whatever's between is its own, or the room in it.
fn spans(reg: &ShapeRegistry, &(at, shape, orient, _): &Piece) -> Vec<(i64, i64, i64, i64)> {
    let Some(shape) = reg.get(shape) else {
        return Vec::new();
    };
    let mut out: std::collections::BTreeMap<(i64, i64), (i64, i64)> = Default::default();
    for b in shape.placed_boxes(orient) {
        let b = b.to_world(at);
        for at in studs(patch(b)) {
            let s = out.entry(at).or_insert((b.min.y, b.max.y));
            *s = (s.0.min(b.min.y), s.1.max(b.max.y));
        }
    }
    let all = out.into_iter();
    all.map(|((x, z), (lo, hi))| (x, z, lo, hi)).collect()
}

/// The boxes with breakers in the walls of a storey in block `b`.
pub(super) fn boxes(seed: u64, floor: &Floor, b: (i64, i64)) -> Vec<breakers::Breaker> {
    let pos = SectionPos::containing(I64Vec3::new(b.0 * SIZE, floor.floor, b.1 * SIZE));
    (breakers::near(seed, pos).map(|(_, b)| b))
        .filter(|b| SectionPos::containing(b.at) == pos)
        .collect()
}

/// The slide in block `b` between the two floors of the pools, if there is
/// one, or what of one that goes through there.
pub(super) fn ride(wg: &WorldGen, floors: (&Floor, &Floor), b: (i64, i64)) -> Option<Arc<Ride>> {
    tunnels::through(wg, floors, b).or_else(|| {
        let boxes = boxes(wg.seed, floors.1, b);
        Ride::of(wg, floors, b, &boxes).map(Arc::new)
    })
}

/// The slide that's in or goes through the section at `origin`.
fn ride_at(wg: &WorldGen, origin: I64Vec3) -> Option<Arc<Ride>> {
    let block = (origin.x.div_euclid(SIZE), origin.z.div_euclid(SIZE));
    if depth(origin.y) <= 0 {
        return None;
    }
    let floors: Vec<Floor> = Floor::all(wg.seed, depth(origin.y)).collect();
    match &floors[..] {
        [upper, lower] => ride(wg, (upper, lower), block),
        _ => None,
    }
}

/// `WorldGen::course`, of a spring at `p` in the section at `origin`.
pub(in crate::realms) fn course(wg: &WorldGen, origin: I64Vec3, p: I64Vec3) -> Vec<DVec3> {
    let Some(ride) = ride_at(wg, origin).filter(|r| r.springs(wg).any(|s| s.0 == p)) else {
        return Vec::new();
    };
    // (One in each section it reaches into: a funnel lies across borders.)
    let of = |((lo, hi), y): (Patch, i64)| {
        let corners = [lo, (hi.0 - 1, lo.1), (lo.0, hi.1 - 1), (hi.0 - 1, hi.1 - 1)];
        let mut all: Vec<DVec3> = Vec::new();
        for (x, z) in corners {
            let at = I64Vec3::new(x * STUD, y, z * STUD);
            let pos = SectionPos::containing(at);
            if (all.iter()).all(|q| SectionPos::containing(q.as_i64vec3()) != pos) {
                all.push(at.as_dvec3());
            }
        }
        all
    };
    // (And the pool: beyond the last piece, that may be in the next.)
    let low = ride.pieces().map(|(_, p)| p.0.y).min().unwrap_or(p.y);
    let pieces = ride.pieces().map(|(_, p)| (over(wg, p), p.0.y));
    pieces.chain([(ride.pool, low)]).flat_map(of).collect()
}

/// The springs of slides in the section at `origin`.
pub(in crate::realms) fn springs(wg: &WorldGen, origin: I64Vec3) -> Vec<Piece> {
    let here = SectionPos::containing(origin);
    let is_here = |p: &Piece| SectionPos::containing(p.0) == here;
    ride_at(wg, origin).map_or_else(Vec::new, |r| r.springs(wg).filter(is_here).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::slide::{self, Placed};
    use brickstead_common::world::{Brick, World};

    const SEED: u64 = 55;

    /// All of them are as long a way down as it's from floor to floor, none
    /// runs into itself, and there's room for each in a block.
    #[test]
    fn they_reach_the_floor_below() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(SEED, &reg);
        let floors: Vec<Floor> = Floor::all(SEED, 2).collect();
        assert_eq!(floors[0].kind, Kind::Pools);
        let down = floors[0].floor - floors[1].floor;
        for (way, turn) in WAYS.iter().flat_map(|w| (0..4).map(move |q| (w, q))) {
            let pieces = lay(&wg, way, turn, colour::RED);
            let last = pieces.last().unwrap();
            let foot = if last.0 == Slide::Funnel { FOOT } else { 0 };
            assert_eq!(pieces[0].1.0.y - last.1.0.y, down - foot, "{way:?}");
            let mut world = World::new();
            let mut all = Vec::new();
            for (_, p) in &pieces {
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
                assert!(world.place(&reg, brick).is_ok(), "{way:?}");
                all.push(Placed::of(&reg, &brick).unwrap());
            }
            for w in all.windows(2) {
                let on = slide::next(&reg, &world, &w[0], false);
                assert_eq!(on, Some((w[1], true)), "{way:?}");
            }
            let ride = Ride::new(&wg, vec![pieces], floors[0].floor).unwrap();
            let (lo, hi) = ride.bounds(&wg);
            let fits = hi.0 - lo.0 <= BLOCK - 2 && hi.1 - lo.1 <= BLOCK - 2;
            assert!(fits, "{way:?} turned {turn}");
        }
    }

    /// How far (units) one goes straight on at the most, swaying at most.
    fn straight(ride: &Ride) -> f64 {
        let (mut most, mut now) = (0.0f64, 0.0);
        for (slide, _) in &ride.lanes[0] {
            now = if slide.turns() == 0.0 {
                now + slide.long()
            } else {
                0.0
            };
            most = most.max(now);
        }
        most
    }

    /// Most of them go a long way straight on, and some of both end in a
    /// funnel.
    #[test]
    fn most_slides_go_straight_on_and_some_have_a_funnel() {
        let reg = ShapeRegistry::builtin();
        let (mut all, mut long, mut funnels, mut beside) = (0, 0, [0; 2], 0);
        let mut kinds = std::collections::BTreeMap::<String, u32>::new();
        for seed in 0..6 {
            let wg = WorldGen::new(seed, &reg);
            let floors: Vec<Floor> = Floor::all(seed, 2).collect();
            let mut seen = std::collections::BTreeSet::new();
            for b in (0..441).map(|k| (k % 21, k / 21)) {
                let Some(r) = ride(&wg, (&floors[0], &floors[1]), b) else {
                    continue;
                };
                let first = r.lanes[0][0].1.0;
                if !seen.insert((first.x, first.z)) {
                    continue;
                }
                let is_long = straight(&r) > 800.0;
                let funnel = r.lanes[0].last().unwrap().0 == Slide::Funnel;
                all += 1;
                long += i32::from(is_long);
                funnels[usize::from(is_long)] += i32::from(funnel);
                beside += i32::from(r.lanes.len() > 1);
                let kind = match is_long {
                    true => format!("straight, {} beside each other", r.lanes.len()),
                    false => format!("{:?}", r.lanes[0].iter().map(|p| p.0).collect::<Vec<_>>()),
                };
                *kinds.entry(kind).or_default() += 1;
            }
        }
        println!("{all} in 2646 blocks, {long} straight, {beside} of them not alone");
        println!("funnels: {funnels:?} of the winding and the straight; {kinds:#?}");
        assert!(3 * long > 2 * all, "{long} of {all}");
        assert!(all > 2646 / 6, "{all}");
        assert!(funnels.iter().all(|f| *f > 8) && beside > all / 8);
        assert!(all - long > all / 8, "some go round and round");
    }

    /// How long a section of the pools takes with a slide and without one, and
    /// how much of it is looking for where one goes.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_slide_costs() {
        use std::time::{Duration, Instant};
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(SEED, &reg);
        let floors: Vec<Floor> = Floor::all(SEED, 2).collect();
        let y = section_of(2) as i32;
        let mut all = [(Duration::ZERO, 0u32); 2];
        let mut looking = Duration::ZERO;
        for b in (0..400).map(|k| (k % 20, k / 20)) {
            let from = Instant::now();
            let has = ride(&wg, (&floors[0], &floors[1]), b).is_some();
            looking += from.elapsed();
            let from = Instant::now();
            let at = SectionPos(IVec3::new(b.0 as i32, y, b.1 as i32));
            std::hint::black_box(wg.generate(&reg, at));
            let of = &mut all[has as usize];
            *of = (of.0 + from.elapsed(), of.1 + 1);
        }
        let [without, with] = all.map(|(t, n)| t / n.max(1));
        println!(
            "{without:?} without, {with:?} with; looking {:?}",
            looking / 400
        );
    }
}
