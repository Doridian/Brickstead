//! Making a section: all that's built there, the ground under it, and the
//! water.

use brickstead_common::colour;
use brickstead_common::lattice::{LocalPos, SectionPos, WorldBox};
use brickstead_common::layer::{HELL_TOP, Layer};
use brickstead_common::orientation::Orientation;
use brickstead_common::section::{BrickFlags, Section, SectionBrick};
use brickstead_common::shape::{BrickKind, ShapeId, ShapeRegistry};
use brickstead_common::sunlight::{self, Point};
use brickstead_common::water::Fluid;
use glam::I64Vec3;

use super::cells::Cells;
use super::columns::Heights;
use super::features::Piece;
use super::ground::{self, Ground};
use super::realms::DeepBed;
use super::{
    COURSE, MAX_SLOT, PLATE, SEA_LEVEL, SIZE, STUD, WorldGen, city, cover, railways, roads,
    structures, towns, underground, volcano,
};

/// Bricks laid so far, of those in the section at `origin`.
struct Bricks {
    origin: I64Vec3,
    all: Vec<SectionBrick>,
}

impl Bricks {
    fn put(&mut self, (p, shape, orient, colour): Piece, flags: BrickFlags) {
        let local = p - self.origin;
        if local.cmpge(I64Vec3::ZERO).all() && local.cmplt(I64Vec3::splat(SIZE)).all() {
            self.all.push(SectionBrick {
                kind: BrickKind { shape, colour },
                pos: LocalPos::new(local.as_ivec3()),
                orient,
                flags,
                state: 0,
            });
        }
    }
}

type Range = (i64, i64);

/// What's built in and by a section, as far as the ground, its cover and
/// the water have to do with it.
struct Built {
    /// The plate cells it fills, which water flows around.
    blocked: Cells,
    /// The boxes of all of it, which ground cover keeps off.
    stands: Vec<WorldBox>,
    /// The water it holds (fountains, pools).
    water: Vec<(I64Vec3, ShapeId, Orientation)>,
}

/// The cells hollowed out of the ground, and those of them full of water,
/// in flooded caves, and of lava.
struct Hollowed {
    open: Cells,
    flooded: Cells,
    molten: Cells,
}

/// A section's own ranges, in units.
fn ranges(origin: I64Vec3) -> (Range, Range, Range) {
    let of = |v: i64| (v, v + SIZE);
    (of(origin.x), of(origin.y), of(origin.z))
}

impl WorldGen {
    /// Whether the section at `origin` is over everything there is.
    fn is_air(&self, origin: I64Vec3, heights: &Heights) -> bool {
        origin.y >= heights.max.max(SEA_LEVEL) + structures::MAX_HEIGHT
            && self.built_top(origin).is_none_or(|top| origin.y >= top)
    }

    /// Only what structures, towns, roads and railways build in a section (no
    /// terrain, water or caves): enough to find its electrical parts
    /// (§5.2) without generating all of it.
    pub fn built(&self, reg: &ShapeRegistry, pos: SectionPos) -> Section {
        let origin = pos.origin();
        let mut out = Bricks {
            origin,
            all: Vec::new(),
        };
        if Layer::of(pos.0.y) != Layer::Ground {
            let springs = self.springs(pos).into_iter();
            springs.for_each(|p| out.put(p, BrickFlags::NATURAL));
            return Section::of(reg, out.all);
        }
        if self.is_air(origin, &Heights::near(self, origin)) {
            return Section::new();
        }
        let mut put = |p: Piece| out.put(p, BrickFlags::default());
        let (xs, ys, zs) = ranges(origin);
        structures::for_each(self, xs, ys, zs, &mut put);
        towns::for_each(self, xs, ys, zs, &mut put);
        roads::for_each(self, xs, zs, &mut put);
        railways::for_each(self, xs, zs, &mut put);
        city::for_each(self, xs, ys, zs, &mut put);
        Section::of(reg, out.all)
    }

    pub fn generate(&self, reg: &ShapeRegistry, pos: SectionPos) -> Section {
        let origin = pos.origin();
        if Layer::of(pos.0.y) != Layer::Ground {
            return self.generate_realm(reg, pos);
        }
        let heights = Heights::near(self, origin);
        if self.is_air(origin, &heights) {
            return Section::new();
        }
        let mut bricks = Bricks {
            origin,
            all: Vec::with_capacity(8192),
        };
        let built = self.build(reg, &mut bricks);

        // The courses the section has some of.
        let first = origin.y.div_euclid(COURSE);
        let last = (origin.y + SIZE - 1).div_euclid(COURSE);
        let (xs, zs) = heights.region();
        let carver = heights.carver(self);
        let hollowed = hollow(&heights, &carver, (first * COURSE, (last + 1) * COURSE));
        let ground = Ground {
            wg: self,
            origin,
            heights: &heights,
            open: &hollowed.open,
            carver: &carver,
            volcanic: volcano::covers(self.seed, xs, zs, STUD),
            deep: (Layer::of(pos.0.y - 1).is_deep()).then(|| DeepBed::near(self, origin)),
        };
        let mut lay = |p, shape, orient, colour| {
            bricks.put((p, shape, orient, colour), BrickFlags::NATURAL);
        };
        ground.lay((first, last), &mut lay);
        // From each column's terrain top up to the sea, and caves under the
        // sea full of it; around what structures build in it.
        let fluids = (&hollowed.flooded, &hollowed.molten);
        let mut water = ground.lay_water(&built.blocked, fluids, &mut lay);
        ground::pour(reg, origin, &built.water, &mut water);
        // Grass, where there's ground.
        cover::for_each(
            self,
            &heights,
            origin,
            &built.stands,
            |x, y, z| hollowed.open.get(x, y, z),
            |p, shape, colour| {
                let piece = (p, shape, Orientation::IDENTITY, colour);
                bricks.put(piece, BrickFlags::default());
            },
        );

        let mut out = Section::of(reg, bricks.all);
        out.put_water(water);
        let (xs, _, zs) = ranges(origin);
        roads::ropes(self.seed, xs, zs, |c| {
            if c.section() == pos {
                out.add_cable(brickstead_common::cable::LocalCable::local(&c));
            }
        });
        out
    }

    /// The section of the deep at `origin`: laid as the ground is, so that
    /// one goes on from the other.
    pub(super) fn generate_deep(&self, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
        let deep = DeepBed::near(self, origin);
        let heights = Heights::buried(self, origin);
        let carver = underground::Carver::of(self, deep.hollows().into());
        let first = origin.y.div_euclid(COURSE);
        let last = (origin.y + SIZE - 1).div_euclid(COURSE);
        let mut hollowed = hollow(&heights, &carver, (first * COURSE, (last + 1) * COURSE));
        if origin.y == HELL_TOP {
            // Hell's rock ends between two courses: what's of the lower one
            // up here is laid in plates.
            let (xs, zs) = heights.region();
            let taken = (first * COURSE / PLATE, HELL_TOP / PLATE);
            if hollowed.open.is_empty() {
                let ys = (first * COURSE, (last + 1) * COURSE);
                hollowed.open = Cells::new(xs, ys, zs, true);
            }
            for z in (zs.0 / STUD)..(zs.1 / STUD) {
                for x in (xs.0 / STUD)..(xs.1 / STUD) {
                    hollowed.open.fill(x, z, taken);
                }
            }
        }
        let ground = Ground {
            wg: self,
            origin,
            heights: &heights,
            open: &hollowed.open,
            carver: &carver,
            volcanic: false,
            deep: Some(deep),
        };
        let mut bricks = Bricks {
            origin,
            all: Vec::with_capacity(8192),
        };
        ground.lay((first, last), &mut |p, shape, orient, colour| {
            bricks.put((p, shape, orient, colour), BrickFlags::NATURAL);
        });
        Section::of(reg, bricks.all)
    }

    /// All that's built in the section `bricks` are of.
    fn build(&self, reg: &ShapeRegistry, bricks: &mut Bricks) -> Built {
        // Water can reach past the section's sides, and so can what
        // stands in it: look a little beyond them.
        const REACH: i64 = 16 * STUD;
        let (xs, ys, zs) = ranges(bricks.origin);
        let wide = |(a, b): Range| (a - REACH, b + REACH);
        // (And what's just over it, for tall grass to keep under.)
        let tall = (ys.0, ys.1 + cover::HEIGHT);
        let mut built = Built {
            blocked: Cells::new(xs, ys, zs, ys.0 < SEA_LEVEL),
            stands: Vec::new(),
            water: Vec::new(),
        };
        let mut stand = |piece: Piece| {
            let (p, shape, orient, _) = piece;
            let s = reg.get(shape).expect("built-in shape");
            for b in s.placed_boxes(orient).map(|b| b.to_world(p)) {
                built.stands.push(b);
                if p.y < SEA_LEVEL {
                    block(&mut built.blocked, b);
                }
            }
            put(bricks, &mut built.water, piece);
        };
        structures::for_each(self, wide(xs), tall, wide(zs), &mut stand);
        // Roads and railways too: bridge piers stand in water.
        roads::for_each(self, wide(xs), wide(zs), &mut stand);
        railways::for_each(self, wide(xs), wide(zs), &mut stand);
        city::for_each(self, xs, tall, zs, &mut stand);
        let mut inside = |piece| put(bricks, &mut built.water, piece);
        underground::for_each(self, xs, ys, zs, &mut inside);
        towns::for_each(self, xs, ys, zs, &mut inside);
        built
    }

    /// Mark those of `points` (all in one layer) that have something solid
    /// of the generator's over them, leaving out the sections in `skip`.
    /// Cheap for what stands in the open: only under the ground (or in the
    /// realms) are whole sections made to look at.
    pub fn shade(
        &self,
        reg: &ShapeRegistry,
        points: &mut [Point],
        skip: &std::collections::HashSet<SectionPos>,
    ) {
        let Some(lowest) = points.iter().map(|p| p.at.y).min() else {
            return;
        };
        let layer = Layer::of(lowest.div_euclid(SIZE) as i32);
        let top = match layer {
            // No sun gets down there.
            Layer::Rooms(_) | Layer::Hell | Layer::Deep(_) => {
                points.iter_mut().for_each(|p| p.shaded = true);
                return;
            }
            Layer::Ground => layer.span().1,
            // (Nothing's generated there.)
            Layer::Air | Layer::Rim => return,
            Layer::Sky | Layer::Space(_) => {
                let at = |p: &Point| (p.at.x.div_euclid(SIZE), p.at.z.div_euclid(SIZE));
                let mut columns: Vec<_> = points.iter().map(at).collect();
                columns.sort_unstable();
                columns.dedup();
                (columns.iter())
                    .map(|&(x, z)| self.layer_bounds(layer, x as i32, z as i32).1)
                    .max()
                    .expect("some points")
            }
        };
        let land: Vec<i64> = (points.iter())
            .map(|p| match layer {
                Layer::Ground => self.surface_height(p.at.x, p.at.z),
                _ => i64::MAX,
            })
            .collect();
        for pos in sunlight::sections_over(points, top) {
            if points.iter().all(|p| p.shaded) {
                return;
            }
            if skip.contains(&pos) {
                continue;
            }
            // Whether any of the ground here may be over one: caves and
            // pits are hollowed out of it, so its height alone won't say.
            let origin = pos.origin();
            let ground = points.iter().zip(&land).any(|(p, &land)| {
                let by = |v: i64, from: i64| (from..from + SIZE + MAX_SLOT).contains(&v);
                !p.shaded
                    && by(p.at.x, origin.x)
                    && by(p.at.z, origin.z)
                    && p.at.y < origin.y + SIZE + COURSE
                    && land > p.at.y.max(origin.y)
            });
            let section = if ground {
                self.generate(reg, pos)
            } else {
                self.built(reg, pos)
            };
            sunlight::shade(reg, pos, &section, points);
        }
    }
}

/// Lay a piece something builds, or keep it for later if it's of water.
fn put(bricks: &mut Bricks, water: &mut Vec<(I64Vec3, ShapeId, Orientation)>, piece: Piece) {
    let (p, shape, orient, colour) = piece;
    if colour == colour::WATER {
        water.push((p, shape, orient));
    } else {
        bricks.put(piece, BrickFlags::default());
    }
}

/// Add every cell a box reaches into.
fn block(cells: &mut Cells, b: WorldBox) {
    let (lo, hi) = (b.min, b.max);
    let to = |v: i64, step: i64| (v + step - 1).div_euclid(step);
    let ys = (lo.y.div_euclid(PLATE), to(hi.y, PLATE));
    for z in lo.z.div_euclid(STUD)..to(hi.z, STUD) {
        for x in lo.x.div_euclid(STUD)..to(hi.x, STUD) {
            cells.fill(x, z, ys);
        }
    }
}

/// The cells caves and mines leave open between the heights `ys`, and those
/// under overhangs and through arches.
fn hollow(heights: &Heights, carver: &underground::Carver, ys: Range) -> Hollowed {
    let (xs, zs) = heights.region();
    let caves = !carver.is_empty();
    let carved = (heights.carves.iter()).any(|&(_, lo, hi)| lo < ys.1 && hi > ys.0);
    let cells = |used: bool| Cells::new(xs, ys, zs, used);
    let mut out = Hollowed {
        open: cells(caves || carved),
        flooded: cells(caves),
        molten: cells(caves),
    };
    if caves {
        carver.each_open(
            xs,
            ys,
            zs,
            |x, z| heights.at(x, z),
            |x, y, z, full| {
                out.open.set(x, y, z);
                match full {
                    Some(Fluid::Lava) => out.molten.set(x, y, z),
                    Some(_) => out.flooded.set(x, y, z),
                    None => {}
                }
            },
        );
    }
    for &(k, lo, hi) in &heights.carves {
        let (i, j) = (k % heights.width, k / heights.width);
        let (x, z) = (heights.x0 / STUD + i, heights.z0 / STUD + j);
        let plate = |y: i64| (y + PLATE - 1).div_euclid(PLATE);
        out.open.fill(x, z, (lo.div_euclid(PLATE), plate(hi)));
    }
    out
}
