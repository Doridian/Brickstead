//! The map of the backrooms: each layer there is a storey, one section high,
//! with a few floors in it, and a tile has the one that whoever it's wanted
//! for is on. Their walls are ground nobody gets up on, and what sheds light
//! is noted, for those who shun it (`fauna/foes/dark.rs`).

use brickstead_common::shape::Colour;
use brickstead_worldgen::realms::rooms::Floor;

use super::*;

/// Heights (plates) of a storey in words: with a little over it, where
/// bricks reach up.
const HIGH: usize = 192;
const WORDS: usize = HIGH / 64;

/// What sheds light, and whether it needs power.
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub at: I64Vec3,
    pub powered: bool,
    pub colour: Colour,
    /// It does so right now.
    pub on: bool,
}

/// What a column of a storey has where. All heights are plates from the
/// storey's bottom: as far down as it goes, units don't fit small numbers.
#[derive(Default)]
pub(super) struct Storey {
    /// Where there's something over each stud column: a bit for each plate.
    solid: Vec<[u64; WORDS]>,
    water: Vec<(u16, u8, u8)>,
    lamps: Vec<Lamp>,
}

/// Look over a storey's section.
pub(super) fn look(reg: &ShapeRegistry, pos: SectionPos, section: &Section) -> Storey {
    let mut solid = vec![[0u64; WORDS]; (WIDE * WIDE) as usize];
    let mut lamps = Vec::new();
    for (_, b) in section.iter() {
        let Some(shape) = reg.get(b.kind.shape) else {
            continue;
        };
        let local = b.pos.get();
        let c = b.kind.colour;
        if colour::is_lamp(c) {
            let powered = c == colour::LAMP;
            lamps.push(Lamp {
                at: pos.origin() + local.as_i64vec3(),
                powered,
                colour: c,
                on: !powered,
            });
        }
        if shape.is_soft() {
            continue;
        }
        for u in shape.placed_boxes(b.orient) {
            let u = u.translate(local);
            let stud = STUD as i32;
            let plate = |y: i32| (y.max(0) as i64 / PLATE).min(HIGH as i64) as usize;
            let (from, to) = (plate(u.min.y), plate(u.max.y + PLATE as i32 - 1));
            for z in u.min.z.div_euclid(stud)..=(u.max.z - 1).div_euclid(stud) {
                for x in u.min.x.div_euclid(stud)..=(u.max.x - 1).div_euclid(stud) {
                    let column = solid.get_mut(x as usize + z as usize * WIDE as usize);
                    let Some(column) = column else { continue };
                    for p in from..to {
                        column[p / 64] |= 1 << (p % 64);
                    }
                }
            }
        }
    }
    let mut water = Vec::new();
    for (x, z, spans) in section.water().columns() {
        let k = (x + z * WIDE as usize) as u16;
        let plate = |v: u16| (v as i64 / Q / PLATE).min(HIGH as i64 - 1) as u8;
        let wet = spans.iter().filter(|s| s.fluid == Fluid::Water);
        water.extend(wet.map(|s| (k, plate(s.lo), plate(s.hi))));
    }
    Storey {
        solid,
        water,
        lamps,
    }
}

/// Where one stands in a column on a floor (plate `floor`), and what's over
/// that. None where it's open right down.
fn stand(column: &[u64; WORDS], floor: usize) -> Option<(usize, Option<usize>)> {
    let is = |p: usize| column[p / 64] >> (p % 64) & 1 == 1;
    let mut top = floor.min(HIGH - 1);
    // (In a pool, or down the stairs, it's further down.)
    while !is(top) {
        if top == 0 {
            return None;
        }
        if is(top - 1) {
            break;
        }
        top -= 1;
    }
    loop {
        top += (top..HIGH).take_while(|&p| is(p)).count();
        let gap = (top..HIGH).take_while(|&p| !is(p)).count();
        let roof = top + gap;
        if roof == HIGH {
            return Some((top, None));
        }
        if gap >= CRACK {
            return Some((top, Some(roof)));
        }
        top = roof;
    }
}

/// The tile over `slab` for whoever's at height `level`, from its four
/// columns' stuff (`FROM`).
pub(super) fn put_together(seed: u64, slab: Slab, level: i64, parts: &[Arc<Stuff>]) -> Tile {
    let base = slab.0.span().0 as i64 * SECTION_SIZE as i64;
    // (Of this storey, wherever they are by then.)
    let level = level.clamp(base, base + SECTION_SIZE as i64 - 1);
    let on = Floor::at(seed, level);
    let floor = on.map_or(level, |f| f.floor);
    let first = ((floor - base) / PLATE) as usize;
    let suits = on.map_or((i64::MIN, i64::MAX), |f| f.reach(seed));
    let n = (SIDE * SIDE) as usize;
    let mut solid = vec![[0u64; WORDS]; n];
    let mut water = vec![None; n];
    let mut lamps = Vec::new();
    for (k, (part, d)) in parts.iter().zip(FROM).enumerate() {
        let place = |k: usize| {
            let (x, z) = (k as i64 % WIDE, k as i64 / WIDE);
            let (x, z) = (x + d.x as i64 * SIDE, z + d.y as i64 * SIDE);
            let inside = (0..SIDE).contains(&x) && (0..SIDE).contains(&z);
            inside.then(|| (x + z * SIDE) as usize)
        };
        for (k, column) in part.storey.solid.iter().enumerate() {
            if let Some(i) = place(k) {
                (solid[i].iter_mut().zip(column)).for_each(|(a, b)| *a |= b);
            }
        }
        if k == 0 {
            for &(k, _, hi) in &part.storey.water {
                if let Some(i) = place(k as usize) {
                    water[i] = water[i].max(Some(hi));
                }
            }
            // (Those of the floors over it and under it don't shine in here.)
            let here = part.storey.lamps.iter();
            lamps.extend(here.filter(|l| (suits.0..suits.1).contains(&l.at.y)));
        }
    }
    let rel = |p: usize| (p as i64 * PLATE) as i16;
    let cells = (solid.iter().zip(water)).map(|(column, water)| {
        let Some((ground, roof)) = stand(column, first) else {
            return Cell {
                ground: NONE,
                roof: NONE,
                top: NONE,
                water: NONE,
            };
        };
        // (Its water's top is as near as a plate.)
        let water = water.map(|w| w as usize);
        let water = water.filter(|&w| w > ground && roof.is_none_or(|r| w <= r));
        Cell {
            ground: rel(ground),
            roof: roof.map_or(NONE, rel),
            top: rel(ground),
            water: water.map_or(NONE, rel),
        }
    });
    Tile {
        base,
        level,
        suits,
        isle: None,
        cells: cells.collect(),
        flowers: Vec::new(),
        trunks: Vec::new(),
        perches: Vec::new(),
        lookouts: Vec::new(),
        growths: Vec::new(),
        lamps,
        touched: parts.iter().any(|p| p.touched),
    }
}
