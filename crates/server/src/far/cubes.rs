//! A changed section as it's seen from afar, worked out on the threads that
//! make terrain ahead (`ahead.rs`): its bricks, water and lamps, and what
//! reaches into it of its neighbours, in cubes (`far` in common).

use std::collections::HashMap;
use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher};
use std::sync::Arc;

use brickstead_common::far::{CUBE, Grid, LEVELS, Light, SIDE, Shown, merged};
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, UnitBox};
use brickstead_common::layer::Layer;
use brickstead_common::power::Roles;
use brickstead_common::quick::{Map, Set};
use brickstead_common::section::{Section, SectionBrick};
use brickstead_common::shape::{Colour, ShapeRegistry};
use brickstead_common::threads::Mutex;
use brickstead_common::water::{Fluid, Q, Span};
use brickstead_common::{colour, compress, encode};
use brickstead_worldgen::WorldGen;
use glam::{I64Vec3, IVec3};

use crate::grid;
use crate::ground::Given;

/// Sections to look at together, and what's needed for that besides the
/// generator.
#[derive(Clone, Default)]
pub struct Task {
    pub todo: Vec<One>,
    /// Those of them, and of the sections whose bricks reach into them, that
    /// aren't as generated.
    pub given: HashMap<SectionPos, Given>,
}

/// One of them.
#[derive(Clone)]
pub struct One {
    pub pos: SectionPos,
    /// Whether the section over it isn't as generated either.
    pub opened: bool,
    /// Its lamps that are lit, if that's known.
    pub lit: Option<Vec<I64Vec3>>,
}

/// It at every level, packed, the finest first.
pub type Levels = [Arc<[u8]>; LEVELS as usize];

pub struct Found {
    pub pos: SectionPos,
    /// None if nobody can see it: it's under the ground, and what's over it is
    /// as generated.
    pub levels: Option<Levels>,
    /// There's something electrical in it, and whether that's running wasn't
    /// said.
    pub asks: bool,
    /// The sections (a bit for each of [`BESIDE`]) that what reaches into them
    /// from this one isn't as generated in, and a number that's another when
    /// that is.
    pub reaches: (u8, u64),
}

/// How far on the sections are that a section's bricks can reach into.
pub const BESIDE: [IVec3; 7] = [
    IVec3::new(1, 0, 0),
    IVec3::new(0, 1, 0),
    IVec3::new(1, 1, 0),
    IVec3::new(0, 0, 1),
    IVec3::new(1, 0, 1),
    IVec3::new(0, 1, 1),
    IVec3::new(1, 1, 1),
];

/// What reaches out of sections as generated, past their far sides: making
/// one takes far longer than all the rest.
#[derive(Default)]
pub struct Store(Mutex<Map<SectionPos, Arc<Vec<Piece>>>>);

const KEPT: usize = 2048;

/// A box of one colour, from its section's corner.
type Piece = (UnitBox, Colour);

pub fn look(wg: &WorldGen, reg: &ShapeRegistry, store: &Store, task: Task) -> Vec<Found> {
    let mut read: HashMap<SectionPos, Option<Arc<Section>>> = HashMap::new();
    let mut section = |pos: SectionPos| {
        let one = || match task.given.get(&pos)? {
            Given::Whole(s) => Some(s.clone()),
            Given::Saved(blob) => {
                let raw = compress::decompress(blob).ok()?;
                // (The server says so when it loads it itself.)
                Some(Arc::new(encode::decode(&raw, reg).ok()?.0))
            }
        };
        read.entry(pos).or_insert_with(one).clone()
    };
    let roles = Roles::new(reg);
    let mut out = Vec::new();
    for one in &task.todo {
        let pos = one.pos;
        let given = section(pos);
        let reaches = (given.as_ref()).map_or((0, 0), |s| {
            let mut is = Vec::new();
            reaching(reg, s, &mut |b, c| is.push((b, c)));
            differing(&is, &store.of(wg, reg, pos))
        });
        if !one.opened && is_buried(wg, pos) {
            out.push(Found {
                pos,
                levels: None,
                asks: false,
                reaches,
            });
            continue;
        }
        let mut canvas = Canvas::new();
        let wired = given
            .as_ref()
            .map(|s| !grid::parts(reg, &roles, pos, s).is_empty());
        let own = given.unwrap_or_else(|| Arc::new(wg.generate(reg, pos)));
        let mut lamps = Lamps::new(one);
        for (_, b) in own.iter() {
            lamps.see(&b);
            each_box(reg, &b, lamps.colour(&b), |b, c| canvas.draw(b, c));
        }
        for d in BESIDE {
            let beside = SectionPos(pos.0 - d);
            let by = d * SECTION_SIZE;
            let mut draw = |b: UnitBox, c| canvas.draw(b.translate(-by), c);
            match section(beside) {
                Some(s) => reaching(reg, &s, &mut draw),
                None => (store.of(wg, reg, beside).iter()).for_each(|&(b, c)| draw(b, c)),
            }
        }
        canvas.pour(&own);
        canvas.froth();
        out.push(Found {
            pos,
            levels: Some(levels(canvas.grid(), merged(&lamps.lights, 1))),
            asks: one.lit.is_none() && wired.unwrap_or(lamps.any),
            reaches,
        });
    }
    out
}

impl Store {
    fn of(&self, wg: &WorldGen, reg: &ShapeRegistry, pos: SectionPos) -> Arc<Vec<Piece>> {
        if let Some(made) = self.0.lock().expect("not poisoned").get(&pos) {
            return made.clone();
        }
        let mut pieces = Vec::new();
        reaching(reg, &wg.generate(reg, pos), &mut |b, c| pieces.push((b, c)));
        let pieces = Arc::new(pieces);
        let mut all = self.0.lock().expect("not poisoned");
        if all.len() >= KEPT {
            all.clear();
        }
        all.insert(pos, pieces.clone());
        pieces
    }
}

/// What differs of two lots of pieces reaching out of a section
/// ([`Found::reaches`]).
fn differing(is: &[Piece], was: &[Piece]) -> (u8, u64) {
    let (a, b): (Set<Piece>, Set<Piece>) =
        (is.iter().copied().collect(), was.iter().copied().collect());
    let (mut into, mut sum) = (0, 0u64);
    for piece in a.symmetric_difference(&b) {
        for (k, d) in BESIDE.iter().enumerate() {
            let there = UnitBox::new(IVec3::ZERO, IVec3::splat(SECTION_SIZE));
            if piece.0.intersects(there.translate(*d * SECTION_SIZE)) {
                into |= 1 << k;
            }
        }
        // (In whatever order they come.)
        sum = sum.wrapping_add(BuildHasherDefault::<DefaultHasher>::default().hash_one(piece));
    }
    (into, sum)
}

/// Whether section `pos` is all under the ground as generated.
fn is_buried(wg: &WorldGen, pos: SectionPos) -> bool {
    const STEP: i64 = 80;
    let o = pos.origin();
    let top = o.y + SECTION_SIZE as i64;
    let steps = SECTION_SIZE as i64 / STEP;
    let under = |(x, z): (i64, i64)| wg.surface_height(o.x + x * STEP, o.z + z * STEP) > top + STEP;
    Layer::of(pos.0.y) == Layer::Ground
        && (0..=steps)
            .flat_map(|z| (0..=steps).map(move |x| (x, z)))
            .all(under)
}

fn levels(grid: Grid, lights: Vec<Light>) -> Levels {
    let mut shown = Shown { grid, lights };
    std::array::from_fn(|k| {
        if k > 0 {
            shown = shown.halved();
        }
        shown.pack().into()
    })
}

/// The lamps of a section.
struct Lamps {
    lit: Set<IVec3>,
    lights: Vec<Light>,
    any: bool,
}

impl Lamps {
    fn new(of: &One) -> Self {
        let o = of.pos.origin();
        let lit = of.lit.iter().flatten();
        Self {
            lit: lit.map(|p| (p - o).as_ivec3()).collect(),
            lights: Vec::new(),
            any: false,
        }
    }

    /// The colour `b` is drawn in: its own, but for a lamp that's out.
    fn colour(&self, b: &SectionBrick) -> Colour {
        match b.kind.colour {
            colour::LAMP if !self.lit.contains(&b.pos.get()) => colour::LAMP_OFF,
            c => c,
        }
    }

    fn see(&mut self, b: &SectionBrick) {
        let c = b.kind.colour;
        self.any |= c == colour::LAMP;
        let p = b.pos.get();
        if colour::is_fire(c) || self.lit.contains(&p) && c == colour::LAMP {
            self.lights.push(Light {
                at: (p + 5).as_i16vec3().to_array(),
                lamps: 1,
                fire: c == colour::FLAME,
            });
        }
    }
}

/// The boxes `b` is made of and what colour each is, itself being `own`.
/// Grass and such is too small to be seen.
fn each_box(
    reg: &ShapeRegistry,
    b: &SectionBrick,
    own: Colour,
    mut f: impl FnMut(UnitBox, Colour),
) {
    let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
        return;
    };
    let at = b.pos.get();
    match &shape.paint {
        Some(paint) => {
            for (i, part) in shape.placed_solid(b.orient).enumerate() {
                f(part.translate(at), paint.as_lit(i, own));
            }
        }
        None => {
            for part in shape.placed_boxes(b.orient) {
                f(part.translate(at), own);
            }
        }
    }
}

/// The boxes in `section` that reach past its far sides.
fn reaching(reg: &ShapeRegistry, section: &Section, f: &mut impl FnMut(UnitBox, Colour)) {
    let past = |b: UnitBox| b.max.cmpgt(IVec3::splat(SECTION_SIZE)).any();
    for (_, b) in section.iter().filter(|(_, b)| past(b.bounds(reg))) {
        // (Whether a lamp's lit is seen to in its own section.)
        let own = match b.kind.colour {
            colour::LAMP => colour::LAMP_OFF,
            c => c,
        };
        each_box(reg, &b, own, |part, c| {
            if past(part) {
                f(part, c);
            }
        });
    }
}

/// Water shallower than this (steps, a plate) is only a wet floor.
const FILM: u16 = 4 * Q as u16;

/// The cubes of a section being filled: how much of each the largest part in
/// it takes up, and that one's colour and one more.
struct Canvas(Vec<(u16, u16)>);

/// The cubes from `lo` to `hi` (units), to the nearest, and at least one.
fn cubes(lo: i32, hi: i32) -> (i32, i32) {
    let cube = CUBE as i32;
    let near = |v: i32| (v + cube / 2).div_euclid(cube);
    let (a, b) = (near(lo), near(hi));
    if b > a {
        (a, b)
    } else {
        // (The one its middle is in.)
        let mid = (lo + hi).div_euclid(2 * cube);
        (mid, mid + 1)
    }
}

impl Canvas {
    fn new() -> Self {
        Self(vec![(0, 0); SIDE * SIDE * SIDE])
    }

    fn draw(&mut self, b: UnitBox, c: Colour) {
        let side = SIDE as i32;
        let of = |k: usize| {
            let (lo, hi) = cubes(b.min[k], b.max[k]);
            lo.max(0)..hi.min(side)
        };
        let inside = |k: usize, at: i32| {
            let lo = at * CUBE as i32;
            (b.max[k].min(lo + CUBE as i32) - b.min[k].max(lo)).max(1)
        };
        for z in of(2) {
            for x in of(0) {
                let flat = inside(0, x) * inside(2, z);
                for y in of(1) {
                    let much = (flat * inside(1, y)) as u16;
                    let at = &mut self.0[(y + side * (x + side * z)) as usize];
                    if much > at.0 {
                        *at = (much, c.0 + 1);
                    }
                }
            }
        }
    }

    /// Fill what's left with the section's water.
    fn pour(&mut self, section: &Section) {
        for (x, z, spans) in section.water().columns() {
            self.drip((x, z), spans);
            for s in spans.iter().filter(|s| s.hi - s.lo >= FILM) {
                let units = |v: u16| (v as i64 / Q) as i32;
                let (lo, hi) = cubes(units(s.lo), units(s.hi));
                for y in lo.max(0)..hi.min(SIDE as i32) {
                    let at = &mut self.0[y as usize + SIDE * (x + SIDE * z)];
                    if at.0 == 0 {
                        *at = (1, s.fluid.colour().0 + 1);
                    }
                }
            }
        }
    }

    /// A thin fall comes in drops, which stand for all of it.
    fn drip(&mut self, (x, z): (usize, usize), spans: &[Span]) {
        // How far apart (units) they may be.
        const APART: i64 = 160;
        let loose = |s: &Span| s.fluid == Fluid::Water && !s.natural;
        for two in spans.windows(2).filter(|w| w.iter().all(loose)) {
            let gap = two[1].lo as i64 - two[0].hi as i64;
            if gap >= APART * Q {
                continue;
            }
            // (From what it stands on up, if it's that; and where it lands and comes
            // from there may be bricks in the same cubes.)
            let low = match two[0] {
                s if s.hi - s.lo < FILM => s.lo,
                s => s.hi,
            };
            let units = |v: u16| (v as i64 / Q) as i32;
            let (lo, hi) = cubes(units(low), units(two[1].hi));
            let from = SIDE * (x + SIDE * z);
            let all = &mut self.0[from + lo.max(0) as usize..from + hi.min(SIDE as i32) as usize];
            let n = all.len();
            if (all.iter().enumerate()).all(|(k, c)| c.0 <= 1 || k == 0 || k + 1 == n) {
                for c in all.iter_mut().filter(|c| c.0 == 0) {
                    *c = (1, colour::WHITE.0 + 1);
                }
            }
        }
    }

    /// What falls is white, as it is from near: water that's open to a side, where
    /// it couldn't stand, in two cubes over each other.
    fn froth(&mut self) {
        let water = Fluid::Water.colour().0 + 1;
        let at = |x: usize, y: usize, z: usize| y + SIDE * (x + SIDE * z);
        let open = |x: usize, y: usize, z: usize| {
            let air = |x: usize, z: usize| x < SIDE && z < SIDE && self.0[at(x, y, z)].1 == 0;
            self.0[at(x, y, z)].1 == water
                && (air(x + 1, z)
                    || air(x.wrapping_sub(1), z)
                    || air(x, z + 1)
                    || air(x, z.wrapping_sub(1)))
        };
        let mut falls = Vec::new();
        for (z, x) in (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| (z, x))) {
            let mut under = false;
            for y in 0..SIDE {
                let it = open(x, y, z);
                if it && under {
                    falls.extend([at(x, y - 1, z), at(x, y, z)]);
                }
                under = it;
            }
        }
        for k in falls {
            self.0[k].1 = colour::WHITE.0 + 1;
        }
    }

    fn grid(self) -> Grid {
        Grid::of(self.0.into_iter().map(|c| c.1).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whats_next_to_each_other_leaves_no_gap() {
        for at in 0..40 {
            let (_, a) = cubes(at, at + 12);
            let (b, _) = cubes(at + 12, at + 24);
            assert_eq!(a, b);
        }
        let (lo, hi) = cubes(11, 13);
        assert_eq!((lo, hi), (1, 2), "a thin thing is a cube thick");
    }

    #[test]
    fn what_falls_is_white_from_afar_and_a_pool_isnt() {
        let span = |lo: i64, hi: i64| Span {
            lo: (lo * Q) as u16,
            hi: (hi * Q) as u16,
            natural: false,
            fluid: Fluid::Water,
        };
        let (white, blue) = (colour::WHITE.0 + 1, Fluid::Water.colour().0 + 1);
        let seen = |fill: &dyn Fn(&mut Section)| {
            let mut section = Section::default();
            fill(&mut section);
            let mut canvas = Canvas::new();
            canvas.pour(&section);
            canvas.froth();
            move |x: usize, y: usize, z: usize| canvas.0[y + SIDE * (x + SIDE * z)].1
        };
        let fall = seen(&|s| {
            s.set_water(5, 5, vec![span(0, 300)]);
        });
        assert_eq!(
            [fall(5, 0, 5), fall(5, 29, 5), fall(5, 30, 5)],
            [white, white, 0]
        );
        // In drops, each too thin to be seen alone.
        let drops = (0..5)
            .map(|k| span(100 + 60 * k, 102 + 60 * k))
            .collect::<Vec<_>>();
        let thin = seen(&|s| {
            s.set_water(5, 5, drops.clone());
        });
        assert!((10..34).all(|y| thin(5, y, 5) == white) && thin(5, 50, 5) == 0);
        // As it falls from a spring, each cell part full, on to a brick.
        let cells: Vec<_> = (0..20).map(|k| span(12 + 4 * k, 14 + 4 * k)).collect();
        let full = seen(&|s| {
            s.set_water(5, 5, cells.clone());
        });
        assert!((1..9).all(|y| full(5, y, 5) == white));
        // A pool has more of itself, or a wall, on all sides (but for the box's).
        let pool = seen(&|s| {
            for (x, z) in (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| (x, z))) {
                s.set_water(x, z, vec![span(0, 60)]);
            }
        });
        assert!((0..6).all(|y| pool(0, y, 9) == blue && pool(30, y, 30) == blue));
    }

    #[test]
    fn a_section_looks_from_afar_as_it_does_near_by() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(1, &reg);
        let pos = brickstead_worldgen::surface_section(&wg);
        let one = One {
            pos,
            opened: false,
            lit: None,
        };
        let task = Task {
            todo: vec![one],
            given: HashMap::new(),
        };
        let found = look(&wg, &reg, &Store::default(), task);
        let levels = found[0].levels.as_ref().expect("the ground's top is seen");
        let o = pos.origin();
        for (k, data) in levels.iter().enumerate() {
            let shown = Shown::unpack(data).expect("whole");
            let (n, cube) = (shown.grid.side(), CUBE << k);
            let mut off = 0;
            for (x, z) in (0..n).flat_map(|z| (0..n).map(move |x| (x, z))) {
                let mid = |v: usize| v as i64 * cube + cube / 2;
                let is = wg.surface_height(o.x + mid(x), o.z + mid(z));
                let filled = shown.grid.column(x, z).iter().take_while(|&&c| c != 0);
                let top = o.y + filled.count() as i64 * cube;
                off += i64::from((top - is).abs() > cube + 24);
            }
            assert!(off * 10 <= (n * n) as i64, "level {}: {off} are off", k + 1);
        }
    }
}
