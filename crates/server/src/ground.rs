//! The lie of the land for animals (`fauna`): per stud column, how high the
//! ground is, what's over it and how deep the water. The server itself
//! only has the sections someone builds in; this is worked out from whole
//! sections, on the threads that make terrain ahead (`ahead.rs`), and is
//! all that's kept of them.
//!
//! A section's bricks can reach past its far sides, so a tile (a column's
//! part of the map) is put together from four columns' `Stuff`. That's
//! kept for a while, as each column is needed for four tiles.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{I64Vec3, IVec2};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};
use superbrick_common::layer::{Layer, Slab};
use superbrick_common::section::{BrickFlags, Section};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::threads::Mutex;
use superbrick_common::water::{Fluid, Q};
use superbrick_common::{colour, compress, encode, protocol};
use superbrick_worldgen::{WorldGen, realms};

const STUD: i64 = 10;
const SIDE: i64 = SECTION_SIZE as i64 / STUD;
/// As far as bricks reach past their section, in studs, and a column with
/// that.
const OVER: i64 = 32;
const WIDE: i64 = SIDE + OVER;
/// What's this far (units) over the ground, or nearer, is part of it: too
/// low for anything to walk under.
const LOW: i64 = 20;
/// Most flowers, trunks and perches kept per tile.
const MOST: usize = 48;

/// No such thing: no ground, water, or anything over it.
pub const NONE: i16 = i16::MIN;

/// One stud column, in units from its tile's `base`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Where one stands.
    pub ground: i16,
    /// What's over that.
    pub roof: i16,
    /// The top of whatever's highest.
    pub top: i16,
    /// The water's surface, where it's over the ground.
    pub water: i16,
}

#[derive(Clone, Debug)]
pub struct Tile {
    pub base: i64,
    cells: Box<[Cell]>,
    /// The tops of flowers.
    pub flowers: Vec<I64Vec3>,
    /// Trees' trunks: the middle of one, at its foot, and how high it's bare.
    pub trunks: Vec<(I64Vec3, i64)>,
    /// Places on top of trees' leaves.
    pub perches: Vec<I64Vec3>,
    /// Other places to look out from: the tops of posts, and the edges of
    /// roofs.
    pub lookouts: Vec<I64Vec3>,
    /// Somebody's dug or built here.
    pub touched: bool,
}

impl Tile {
    /// The cell at (x, z), in studs from the tile's corner.
    pub fn cell(&self, x: usize, z: usize) -> Cell {
        self.cells[x + z * SIDE as usize]
    }

    /// Made land, for tests: each stud's ground and water (units).
    #[cfg(test)]
    pub fn made(corner: IVec2, at: impl Fn(i64, i64) -> (i64, Option<i64>)) -> Self {
        let o = I64Vec3::new(corner.x as i64, 0, corner.y as i64) * SIDE;
        let cells = (0..SIDE * SIDE)
            .map(|i| {
                let (ground, water) = at((o.x + i % SIDE) * STUD, (o.z + i / SIDE) * STUD);
                Cell {
                    ground: ground as i16,
                    roof: NONE,
                    top: ground as i16,
                    water: water.map_or(NONE, |w| w as i16),
                }
            })
            .collect();
        Self {
            base: 0,
            cells,
            flowers: Vec::new(),
            trunks: Vec::new(),
            perches: Vec::new(),
            lookouts: Vec::new(),
            touched: false,
        }
    }

    /// For tests: something over the ground at `at` (units), from one
    /// height to another, or all the way down.
    #[cfg(test)]
    pub fn roofed(&mut self, corner: IVec2, at: impl Fn(i64, i64) -> Option<(i16, i16, bool)>) {
        let o = I64Vec3::new(corner.x as i64, 0, corner.y as i64) * SIDE;
        for (i, c) in self.cells.iter_mut().enumerate() {
            let (x, z) = (i as i64 % SIDE, i as i64 / SIDE);
            if let Some((from, to, solid)) = at((o.x + x) * STUD, (o.z + z) * STUD) {
                c.top = to;
                if solid {
                    c.ground = to;
                } else {
                    c.roof = from;
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Bark,
    Leaves,
    Other,
    /// Hell's roof.
    Rock,
}

/// Hell is between a floor and a roof of rock, and its map is of the open
/// land there. That's never lower than the sea of lava, and this far (units)
/// over it is its roof wherever that is.
const HELL: (i64, i64) = (realms::LAVA_LEVEL, realms::LAVA_LEVEL + HELL_TALL);
const HELL_TALL: i64 = 2560;
/// Heights (plates) of that in a word.
const WORD: usize = 64;
const PLATE: i64 = 4;
const WORDS: usize = (HELL_TALL / PLATE) as usize / WORD;
/// Gaps lower than this (plates) are only cracks: its land is what's under
/// the first that isn't.
const CRACK: usize = 6;

/// Where there's rock over each stud column of hell's open land: a bit for
/// each plate of height. (Noting each brick, as is done for what's built,
/// would take a hundred times the room: it's solid.)
struct Cavern(Vec<[u64; WORDS]>);

impl Cavern {
    fn new() -> Self {
        Self(vec![[0; WORDS]; (WIDE * WIDE) as usize])
    }

    /// There's rock in stud column `k` between these heights (units).
    fn fill(&mut self, k: usize, from: i64, to: i64) {
        let plate = |y: i64| ((y - HELL.0).clamp(0, HELL_TALL) / PLATE) as usize;
        for p in plate(from)..plate(to) {
            self.0[k][p / WORD] |= 1 << (p % WORD);
        }
    }

    /// The land (units) at stud column `k` and the roof over it. None over
    /// the sea of lava, or a hole.
    fn land(&self, k: usize) -> Option<(i64, Option<i64>)> {
        let rock = |p: usize| self.0[k][p / WORD] >> (p % WORD) & 1 == 1;
        let all = WORDS * WORD;
        if !rock(0) {
            return None;
        }
        let mut top = 0;
        while top < all {
            top += (top..all).take_while(|&p| rock(p)).count();
            let gap = (top..all).take_while(|&p| !rock(p)).count();
            let y = |p: usize| HELL.0 + p as i64 * PLATE;
            if gap >= CRACK || top + gap == all {
                return Some((y(top), (top + gap < all).then(|| y(top + gap))));
            }
            top += gap;
        }
        Some((HELL.1, None))
    }
}

/// What a column's sections put where, over the column and what lies past
/// its far sides.
struct Stuff {
    stamp: u32,
    /// The highest natural ground (units) of each stud column.
    ground: Vec<i32>,
    /// What stands on it: stud column, from, to (units).
    standing: Vec<(u16, i32, i32, Kind)>,
    /// Water, and other fluids: the same, and whether it's water.
    fluids: Vec<(u16, i32, i32, bool)>,
    flowers: Vec<I64Vec3>,
    touched: bool,
}

/// A section that isn't as generated: as the server has it, or as saved.
#[derive(Clone)]
pub enum Given {
    Whole(Arc<Section>),
    Saved(Vec<u8>),
}

/// What's needed to make a tile besides the generator: for each of the four
/// columns (`FROM`), how often it has changed, and its changed sections.
#[derive(Clone, Default)]
pub struct Changed(pub [(u32, Vec<(i32, Given)>); 4]);

/// The columns whose bricks reach a tile, from it.
pub const FROM: [IVec2; 4] = [
    IVec2::new(0, 0),
    IVec2::new(-1, 0),
    IVec2::new(0, -1),
    IVec2::new(-1, -1),
];

/// The columns looked at lately.
#[derive(Default)]
pub struct Store(Mutex<HashMap<Slab, Arc<Stuff>>>);

/// Most of them kept.
const KEPT: usize = 160;

/// The part of the map over `slab`.
pub fn tile(
    wg: &WorldGen,
    reg: &ShapeRegistry,
    store: &Store,
    slab: Slab,
    changed: Changed,
) -> Tile {
    let parts: Vec<_> = (changed.0.into_iter().zip(FROM))
        .map(|((stamp, given), d)| {
            let of = (slab.0, slab.1 + d);
            let kept = store.0.lock().expect("not poisoned").get(&of).cloned();
            kept.filter(|s| s.stamp == stamp).unwrap_or_else(|| {
                let made = Arc::new(survey(wg, reg, of, stamp, given));
                let mut store = store.0.lock().expect("not poisoned");
                if store.len() >= KEPT {
                    // The furthest off.
                    let far = |s: &Slab| (s.1 - of.1).length_squared();
                    if let Some(&k) = store.keys().max_by_key(|s| far(s)) {
                        store.remove(&k);
                    }
                }
                store.insert(of, made.clone());
                made
            })
        })
        .collect();
    put_together(slab, &parts)
}

/// Look over what's in column `slab`.
fn survey(
    wg: &WorldGen,
    reg: &ShapeRegistry,
    slab: Slab,
    stamp: u32,
    given: Vec<(i32, Given)>,
) -> Stuff {
    let mut out = Stuff {
        stamp,
        ground: vec![i32::MIN; (WIDE * WIDE) as usize],
        standing: Vec::new(),
        fluids: Vec::new(),
        flowers: Vec::new(),
        touched: !given.is_empty(),
    };
    let mut cavern = (slab.0 == Layer::Hell).then(Cavern::new);
    let (layer, at) = slab;
    let (mut lo, mut hi) = wg.layer_bounds(layer, at.x, at.y);
    if layer == Layer::Ground {
        // Not all the way down to the deepest cave: to under the lowest
        // ground there.
        let o = I64Vec3::new(at.x as i64, 0, at.y as i64) * SECTION_SIZE as i64;
        let heights = (0..=8).flat_map(|z| (0..=8).map(move |x| (x, z)));
        let lowest = heights
            .map(|(x, z)| wg.surface_height(o.x + x * 80, o.z + z * 80))
            .min()
            .expect("some");
        lo = lo.max((lowest - 80).div_euclid(SECTION_SIZE as i64) as i32);
    }
    if layer == Layer::Hell {
        // Only as far as its open land and the roof's underside.
        let section = |y: i64| y.div_euclid(SECTION_SIZE as i64) as i32;
        (lo, hi) = (section(HELL.0 - 1), section(HELL.1 - 1));
    }
    let mut given: HashMap<i32, Given> = given.into_iter().collect();
    // As far as anyone's dug or built, within reason.
    for &y in given.keys() {
        lo = lo.min(y.max(lo - 4));
        hi = hi.max(y.min(hi + 4));
    }
    let empty = Section::new();
    for y in lo..=hi {
        let pos = protocol::section_in(at.x, y, at.y);
        let mut made = None;
        let section: &Section = match given.remove(&y) {
            Some(Given::Whole(s)) => made.insert(s),
            Some(Given::Saved(blob)) => {
                let read = compress::decompress(&blob)
                    .ok()
                    .and_then(|raw| encode::decode(&raw, reg).ok());
                made.insert(Arc::new(read.map_or_else(
                    // (The server says so when it loads it itself.)
                    || wg.generate(reg, pos),
                    |(s, _)| s,
                )))
            }
            None => made.insert(Arc::new(wg.generate(reg, pos))),
        };
        look(
            reg,
            pos,
            if section.is_empty() { &empty } else { section },
            cavern.as_mut(),
            &mut out,
        );
    }
    for k in 0..out.ground.len() {
        if let Some((land, roof)) = cavern.as_ref().and_then(|c| c.land(k)) {
            out.ground[k] = land as i32;
            // (How thick it is, is no matter.)
            let up = |roof: i64| (k as u16, roof as i32, roof as i32 + 1, Kind::Rock);
            out.standing.extend(roof.map(up));
        }
    }
    out
}

/// Note what's in `section`.
fn look(
    reg: &ShapeRegistry,
    pos: SectionPos,
    section: &Section,
    mut cavern: Option<&mut Cavern>,
    out: &mut Stuff,
) {
    let base = pos.origin().y as i32;
    for (_, b) in section.iter() {
        let Some(shape) = reg.get(b.kind.shape) else {
            continue;
        };
        let local = b.pos.get();
        if shape.is_soft() {
            if shape.name.starts_with("flower") {
                let u = shape.placed_bounds(b.orient).translate(local);
                let top =
                    glam::IVec3::new((u.min.x + u.max.x) / 2, u.max.y, (u.min.z + u.max.z) / 2);
                out.flowers.push(pos.origin() + top.as_i64vec3());
            }
            continue;
        }
        let c = b.kind.colour;
        let kind = match c {
            colour::BARK | colour::BARK_DARK | colour::BIRCH | colour::PALM_BARK => Kind::Bark,
            c if (colour::LEAF.0..=colour::LEAF_LIGHT.0).contains(&c.0)
                || (colour::LEAF_PINK.0..=colour::LEAF_PALE.0).contains(&c.0) =>
            {
                Kind::Leaves
            }
            _ => Kind::Other,
        };
        let natural = b.flags.contains(BrickFlags::NATURAL);
        for u in shape.placed_boxes(b.orient) {
            let u = u.translate(local);
            let stud = STUD as i32;
            let xs = u.min.x.div_euclid(stud)..=(u.max.x - 1).div_euclid(stud);
            for z in u.min.z.div_euclid(stud)..=(u.max.z - 1).div_euclid(stud) {
                for x in xs.clone() {
                    let k = x as usize + z as usize * WIDE as usize;
                    if let Some(c) = cavern.as_mut().filter(|_| natural) {
                        c.fill(k, (base + u.min.y) as i64, (base + u.max.y) as i64);
                    } else if natural {
                        out.ground[k] = out.ground[k].max(base + u.max.y);
                    } else {
                        let (from, to) = (base + u.min.y, base + u.max.y);
                        out.standing.push((k as u16, from, to, kind));
                    }
                }
            }
        }
    }
    for (x, z, spans) in section.water().columns() {
        for s in spans {
            let at = |v: u16| base + (v as i64 / Q) as i32;
            let k = (x + z * WIDE as usize) as u16;
            let water = s.fluid == Fluid::Water;
            if s.fluid != Fluid::Aether {
                out.fluids.push((k, at(s.lo), at(s.hi), water));
            }
        }
    }
}

/// The tile over `slab`, from its four columns' stuff (`FROM`).
fn put_together(slab: Slab, parts: &[Arc<Stuff>]) -> Tile {
    let n = (SIDE * SIDE) as usize;
    let mut ground = vec![i32::MIN; n];
    let mut standing: Vec<(u16, i32, i32, Kind)> = Vec::new();
    // Where a stud of one of the four is on the tile.
    let place = |d: IVec2, k: usize| {
        let (x, z) = (k as i64 % WIDE, k as i64 / WIDE);
        let (x, z) = (x + d.x as i64 * SIDE, z + d.y as i64 * SIDE);
        ((0..SIDE).contains(&x) && (0..SIDE).contains(&z)).then(|| (x + z * SIDE) as usize)
    };
    for (part, d) in parts.iter().zip(FROM) {
        for (k, &g) in part.ground.iter().enumerate().filter(|p| *p.1 > i32::MIN) {
            if let Some(i) = place(d, k) {
                ground[i] = ground[i].max(g);
            }
        }
        for &(k, lo, hi, kind) in &part.standing {
            if let Some(i) = place(d, k as usize) {
                standing.push((i as u16, lo, hi, kind));
            }
        }
    }
    standing.sort_unstable();
    let base = ground.iter().copied().filter(|&g| g > i32::MIN).min();
    let base = base.unwrap_or(0) as i64;
    let rel = |y: i32| (y as i64 - base).clamp(NONE as i64 + 1, i16::MAX as i64) as i16;
    let mut cells = vec![
        Cell {
            ground: NONE,
            roof: NONE,
            top: NONE,
            water: NONE,
        };
        n
    ];
    let o = I64Vec3::new(slab.1.x as i64, 0, slab.1.y as i64) * SECTION_SIZE as i64;
    let world = |i: usize, y: i32| {
        let (x, z) = (i as i64 % SIDE, i as i64 / SIDE);
        I64Vec3::new(o.x + x * STUD + 5, y as i64, o.z + z * STUD + 5)
    };
    // Trunks as they come: each stud of bark that starts at the ground.
    let mut bark: Vec<(usize, i32, i32)> = Vec::new();
    let mut perches = Vec::new();
    let mut high = Vec::new();
    let mut rest = &standing[..];
    for (i, cell) in cells.iter_mut().enumerate() {
        let (mine, more) = rest.split_at(rest.partition_point(|s| s.0 as usize == i));
        rest = more;
        let foot = ground[i];
        if foot == i32::MIN {
            continue;
        }
        let (mut at, mut top, mut roof) = (foot, foot, None);
        let mut trunk = None;
        let mut leafy = false;
        for &(_, lo, hi, kind) in mine.iter().filter(|s| s.2 > foot) {
            if roof.is_none() {
                if (lo as i64) < at as i64 + LOW {
                    if kind == Kind::Bark && lo <= at + 1 {
                        trunk = Some(trunk.map_or((at, hi), |(f, h): (i32, i32)| (f, h.max(hi))));
                    }
                    at = at.max(hi);
                } else {
                    roof = Some(lo);
                }
            }
            if hi > top && kind != Kind::Rock {
                (top, leafy) = (hi, kind == Kind::Leaves);
            }
        }
        *cell = Cell {
            ground: rel(at),
            roof: roof.map_or(NONE, rel),
            top: rel(top),
            water: NONE,
        };
        bark.extend(trunk.filter(|t| t.1 - t.0 >= 24).map(|(f, h)| (i, f, h)));
        if leafy && top - foot > 30 {
            perches.push(world(i, top));
        } else if top - foot > 30 {
            high.push((i, top));
        }
    }
    // Those with nothing beside them are posts, those with something on
    // some sides only edges.
    let (mut posts, mut edges) = (Vec::new(), Vec::new());
    for (i, y) in high {
        let (x, z) = (i as i64 % SIDE, i as i64 / SIDE);
        let beside = [(-2, 0), (2, 0), (0, -2), (0, 2)];
        let drop = beside.map(|(dx, dz)| {
            let (x, z) = (x + dx, z + dz);
            let inside = (0..SIDE).contains(&x) && (0..SIDE).contains(&z);
            inside.then(|| cells[(x + z * SIDE) as usize].top < rel(y) - 20)
        });
        match drop.iter().filter(|d| **d == Some(true)).count() {
            4 => posts.push(world(i, y)),
            // (Past the tile's end one can't say.)
            1.. if !drop.contains(&None) => edges.push(world(i, y)),
            _ => {}
        }
    }
    for part in parts.iter().take(1) {
        for &(k, lo, hi, water) in &part.fluids {
            let Some(i) = place(FROM[0], k as usize) else {
                continue;
            };
            let c = &mut cells[i];
            if c.ground == NONE || rel(hi) <= c.ground || (c.roof != NONE && rel(lo) >= c.roof) {
                continue;
            }
            if water {
                c.water = c.water.max(rel(hi));
            } else {
                // Lava: nobody's ground.
                *c = Cell {
                    ground: NONE,
                    roof: NONE,
                    ..*c
                };
            }
        }
    }
    // Studs of bark side by side are one trunk.
    let mut trunks: Vec<(I64Vec3, i64)> = Vec::new();
    let mut taken = vec![false; bark.len()];
    for a in 0..bark.len() {
        if std::mem::replace(&mut taken[a], true) || trunks.len() >= MOST {
            continue;
        }
        let (mut sum, mut many) = (world(bark[a].0, 0), 1);
        let (foot, mut high) = (bark[a].1, bark[a].2);
        for b in a + 1..bark.len() {
            let d = world(bark[b].0, 0) - world(bark[a].0, 0);
            if !taken[b] && d.x.abs() <= 40 && d.z.abs() <= 40 {
                taken[b] = true;
                (sum, many) = (sum + world(bark[b].0, 0), many + 1);
                high = high.max(bark[b].2);
            }
        }
        let mid = sum / many;
        // Bare up to where its crown starts beside it.
        let beside = [(-25, 0), (25, 0), (0, -25), (0, 25)];
        let crown = beside.iter().filter_map(|&(dx, dz)| {
            let (x, z) = ((mid.x + dx - o.x) / STUD, (mid.z + dz - o.z) / STUD);
            let inside = (0..SIDE).contains(&x) && (0..SIDE).contains(&z);
            let c = inside.then(|| cells[(x + z * SIDE) as usize])?;
            (c.roof != NONE).then_some(base + c.roof as i64)
        });
        let bare = crown.min().unwrap_or(high as i64).min(high as i64) - foot as i64;
        if bare >= 24 {
            trunks.push((mid.with_y(foot as i64), bare));
        }
    }
    // A fair share of the rest, from all over.
    let thin = |v: Vec<I64Vec3>| {
        let by = v.len().div_ceil(MOST).max(1);
        v.into_iter().step_by(by).collect::<Vec<_>>()
    };
    Tile {
        base,
        cells: cells.into(),
        flowers: thin(parts[0].flowers.clone()),
        trunks,
        perches: thin(perches),
        lookouts: [thin(posts), thin(edges)].concat(),
        touched: parts.iter().any(|p| p.touched),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The map is the land as generated: its ground at the height it's laid
    /// to where nothing stands, water where there's water, and trees with
    /// trunks to climb.
    #[test]
    fn the_map_is_the_land() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let store = Store::default();
        let (mut open, mut right, mut trunks, mut perches) = (0, 0, 0, 0);
        for at in [IVec2::new(0, 0), IVec2::new(1, 0), IVec2::new(-3, 2)] {
            let t = tile(&wg, &reg, &store, (Layer::Ground, at), Changed::default());
            for z in 0..SIDE {
                for x in 0..SIDE {
                    let c = t.cell(x as usize, z as usize);
                    assert_ne!(c.ground, NONE, "{at} {x} {z}");
                    let (wx, wz) = (
                        (at.x as i64 * SIDE + x) * STUD,
                        (at.y as i64 * SIDE + z) * STUD,
                    );
                    let h = wg.surface_height(wx, wz);
                    let ground = t.base + c.ground as i64;
                    open += 1;
                    right += ((ground - h).abs() <= 8) as i32;
                    if c.water != NONE {
                        assert!(c.water > c.ground);
                    }
                }
            }
            for &(foot, bare) in &t.trunks {
                assert!(bare >= 24, "{foot} {bare}");
            }
            trunks += t.trunks.len();
            perches += t.perches.len();
        }
        assert!(right * 10 > open * 7, "{right} of {open}");
        assert!(trunks > 0 && perches > 0, "{trunks} {perches}");
    }

    /// In hell it's the open land between the floor and the roof, as that's
    /// laid; over the sea of lava there's none.
    #[test]
    fn the_map_of_hell_is_its_open_land() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let store = Store::default();
        let (mut land, mut right, mut under, mut sea) = (0, 0, 0, 0);
        for at in [IVec2::new(0, 0), IVec2::new(7, 3), IVec2::new(-9, 12)] {
            let t = tile(&wg, &reg, &store, (Layer::Hell, at), Changed::default());
            assert!(!t.touched);
            for (x, z) in (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| (x, z))) {
                let c = t.cell(x as usize, z as usize);
                let (wx, wz) = (at.x as i64 * SIDE + x, at.y as i64 * SIDE + z);
                let rock = realms::hell_ground(55, wx * STUD, wz * STUD);
                if rock.sea() {
                    sea += (c.ground == NONE) as i32;
                    continue;
                }
                if rock.land < HELL.0 + 20 || rock.land == rock.roof || c.ground == NONE {
                    continue;
                }
                land += 1;
                let high = t.base + c.ground as i64 - rock.land;
                let roofed = c.roof != NONE && (t.base + c.roof as i64 - rock.roof).abs() <= 8;
                right += (high.abs() <= 8) as i32;
                under += roofed as i32;
            }
        }
        // (Things stand here and there, and hang from the roof.)
        assert!(land > 1000 && sea > 0, "{land} {sea}");
        assert!(
            right.min(under) * 10 > land * 6,
            "{right}, {under} of {land}"
        );
    }

    /// What's been built is part of it: a wall is higher ground, a roof
    /// something to walk under.
    #[test]
    fn the_map_has_whats_built() {
        use superbrick_common::section::SectionBrick;
        use superbrick_common::shape::BrickKind;
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let slab = (Layer::Ground, IVec2::ZERO);
        let plain = tile(&wg, &reg, &Store::default(), slab, Changed::default());
        // By the origin nothing grows.
        let y = plain.base + plain.cell(0, 0).ground as i64;
        let pos = SectionPos::containing(I64Vec3::new(0, y, 0));
        let mut s = wg.generate(&reg, pos);
        let mut put = |x: i32, up: i64| {
            let at = I64Vec3::new(x as i64, y + up, 0) - pos.origin();
            s.insert(
                &reg,
                SectionBrick {
                    kind: BrickKind {
                        shape: reg.by_name("brick_1x1").unwrap(),
                        colour: colour::RED,
                    },
                    pos: superbrick_common::lattice::LocalPos::new(at.as_ivec3()),
                    orient: superbrick_common::orientation::Orientation::IDENTITY,
                    flags: Default::default(),
                    state: 0,
                },
            )
        };
        put(0, 0);
        put(0, 12);
        put(10, 48);
        let mut changed = Changed::default();
        changed.0[0] = (1, vec![(pos.0.y, Given::Whole(Arc::new(s)))]);
        let t = tile(&wg, &reg, &Store::default(), slab, changed);
        let height = |c: i16| t.base + c as i64 - y;
        assert_eq!(height(t.cell(0, 0).ground), 24);
        let beside = plain.base + plain.cell(1, 0).ground as i64 - y;
        assert_eq!(height(t.cell(1, 0).ground), beside);
        assert_eq!(height(t.cell(1, 0).roof), 48);
    }
}
