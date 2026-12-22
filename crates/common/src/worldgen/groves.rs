//! Groves (§10.2): the dense woods of forests, jungles and rainforests.
//!
//! A structure cell in one of those biomes is split into 2 × 2 plots,
//! each with room for one tree wholly inside it, so trees never meet. A
//! forest's plots hold oaks, spruces and birches; a jungle's hold trees
//! hung with vines, and now and then a palm; a rainforest has a giant on
//! buttress roots towering over trees of the lower canopy. Between the
//! trunks grows undergrowth: ferns, tufts, flowers and bushes.
//!
//! Each tree is kept only if none of it digs into the terrain, and the
//! whole grove is planned from the cell alone, once per thread.

use std::cell::RefCell;
use std::rc::Rc;

use glam::{I64Vec3, IVec3};

use super::biome::Biome;
use super::features::{Build, Piece, palm};
use super::kept::Map;
use super::noise::{fbm2, hash2, mix};
use super::structures::{CELL, Tree, column_top, kept_clear};
use super::{BEACH_HEIGHT, COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use crate::colour;
use crate::orientation::Orientation;
use crate::shape::Colour;

const SALT: u64 = 0x9e0f_0000_0000_0051;
/// A plot's side, in studs: a cell holds 2 × 2.
const PLOT: i64 = 16;
const PINES_SALT: u64 = 0x9e0f_0000_0000_0052;
/// Where the snow has pine woods: (wavelength, amplitude).
const PINES: &[(f64, f64)] = &[(7000.0, 1.0), (2100.0, 0.5)];
/// Vines end at least this far above the ground under them.
const VINE_GAP: i64 = 2 * COURSE;
/// A vine's length.
const VINE: i64 = 4 * COURSE;

/// What grows in one cell: its trees (for drawing far away) and every
/// piece of them and of the undergrowth.
#[derive(Default)]
pub struct Grove {
    pub trees: Vec<Tree>,
    pub pieces: Vec<Piece>,
}

thread_local! {
    static GROVES: RefCell<Map<(u64, i64, i64), Rc<Grove>>> = RefCell::new(Map::default());
}
const CACHE: usize = 2048;

fn rnd(h: u64, k: u64) -> u64 {
    mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// The biome whose grove grows in structure cell (cx, cz), if one does.
pub fn wooded(wg: &WorldGen, cx: i64, cz: i64) -> Option<Biome> {
    let (x, z) = (cx * CELL + CELL / 2, cz * CELL + CELL / 2);
    let biome = wg.biome(x, z);
    let grows = match biome {
        Biome::Forest | Biome::Jungle | Biome::Rainforest | Biome::Taiga | Biome::Autumn => true,
        // Pine woods here and there in the snow.
        Biome::Snowy => {
            let at = fbm2(mix(wg.seed ^ PINES_SALT), x as f64, z as f64, PINES);
            at > 0.06
        }
        _ => false,
    };
    grows.then_some(biome)
}

/// Nothing grows on ground higher than this, in units: conifers the
/// highest.
fn tree_line(biome: Biome) -> i64 {
    match biome {
        Biome::Snowy | Biome::Taiga => 1750,
        _ => super::relief::ROCK_LINE,
    }
}

/// The grove in structure cell (cx, cz): empty outside the wooded biomes.
pub fn grove(wg: &WorldGen, cx: i64, cz: i64) -> Rc<Grove> {
    let key = (wg.seed, cx, cz);
    if let Some(g) = GROVES.with(|c| c.borrow().get(&key).cloned()) {
        return g;
    }
    let g = Rc::new(plan(wg, cx, cz));
    GROVES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > CACHE {
            c.clear();
        }
        c.insert(key, g.clone());
    });
    g
}

/// The stud columns of a cell that something stands in or hangs over.
struct Taken {
    x0: i64,
    z0: i64,
    cells: Vec<bool>,
}

impl Taken {
    const SIDE: i64 = CELL / STUD;

    fn index(&self, x: i64, z: i64) -> Option<usize> {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        ((0..Self::SIDE).contains(&i) && (0..Self::SIDE).contains(&j))
            .then_some((j * Self::SIDE + i) as usize)
    }

    fn free(&self, x: i64, z: i64, w: i64, d: i64) -> bool {
        (0..d).all(|j| {
            (0..w).all(|i| {
                self.index(x + i * STUD, z + j * STUD)
                    .is_some_and(|k| !self.cells[k])
            })
        })
    }

    fn take(&mut self, x: i64, z: i64, w: i64, d: i64) {
        for j in 0..d {
            for i in 0..w {
                if let Some(k) = self.index(x + i * STUD, z + j * STUD) {
                    self.cells[k] = true;
                }
            }
        }
    }
}

fn plan(wg: &WorldGen, cx: i64, cz: i64) -> Grove {
    let mut grove = Grove::default();
    let (x0, z0) = (cx * CELL, cz * CELL);
    let Some(biome) = wooded(wg, cx, cz).filter(|_| !kept_clear(wg, cx, cz)) else {
        return grove;
    };
    let h = hash2(wg.seed ^ SALT, cx, cz);
    let mut taken = Taken {
        x0,
        z0,
        cells: vec![false; (Taken::SIDE * Taken::SIDE) as usize],
    };
    // A rainforest's giant takes one plot of the four.
    let giant = (biome == Biome::Rainforest && rnd(h, 1) % 100 < 80).then(|| rnd(h, 2) % 4);
    for k in 0..4u64 {
        let hp = rnd(h, 10 + k);
        let plot = (
            x0 + (k % 2) as i64 * PLOT * STUD,
            z0 + (k / 2) as i64 * PLOT * STUD,
        );
        let kind = match biome {
            Biome::Forest => match hp % 100 {
                0..45 => Kind::Oak,
                45..70 => Kind::Spruce,
                70..88 => Kind::Birch,
                _ => continue,
            },
            Biome::Autumn => match hp % 100 {
                0..55 => Kind::Oak,
                55..88 => Kind::Birch,
                _ => continue,
            },
            Biome::Taiga => match hp % 100 {
                0..80 => Kind::Spruce,
                _ => continue,
            },
            Biome::Snowy => match hp % 100 {
                0..55 => Kind::Spruce,
                _ => continue,
            },
            Biome::Jungle => match hp % 100 {
                0..80 => Kind::Jungle,
                80..92 => Kind::Palm,
                _ => continue,
            },
            _ if giant == Some(k) => Kind::Giant,
            _ => match hp % 100 {
                0..85 => Kind::Understorey,
                _ => continue,
            },
        };
        if let Some((mut tree, mut pieces, used)) = tree(wg, biome, kind, plot, hp) {
            for p in &mut pieces {
                p.3 = dressed(biome, hp, p.3);
            }
            tree.leaves = dressed(biome, hp, tree.leaves);
            grove.trees.push(tree);
            for (x, z, w, d) in used {
                taken.take(x, z, w, d);
            }
            grove.pieces.extend(pieces);
        }
    }
    undergrowth(wg, biome, h, &mut taken, &mut grove.pieces);
    grove
}

/// What `c`, a colour of a tree with hash `h`, is in `biome`: leaves turn
/// in autumn, each tree its own way, and in the taiga snow lies on them.
fn dressed(biome: Biome, h: u64, c: Colour) -> Colour {
    let leaf = [colour::LEAF_DARK, colour::LEAF, colour::LEAF_LIGHT]
        .iter()
        .position(|&l| l == c);
    match (biome, leaf) {
        (Biome::Autumn, Some(k)) => {
            const TURNED: [[Colour; 3]; 4] = [
                [colour::LEAF_RED, colour::LEAF_ORANGE, colour::LEAF_ORANGE],
                [
                    colour::LEAF_ORANGE,
                    colour::LEAF_YELLOW,
                    colour::LEAF_YELLOW,
                ],
                [
                    colour::LEAF_YELLOW,
                    colour::LEAF_ORANGE,
                    colour::LEAF_YELLOW,
                ],
                [colour::LEAF_RED, colour::LEAF_RED, colour::LEAF_CORAL],
            ];
            TURNED[(rnd(h, 900) % 4) as usize][k]
        }
        (Biome::Taiga | Biome::Snowy, Some(1)) => colour::SNOW,
        _ => c,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Oak,
    Spruce,
    Birch,
    Jungle,
    Palm,
    Understorey,
    Giant,
}

impl Kind {
    /// Trunk and canopy widths, in studs.
    fn widths(self) -> (i64, i64) {
        match self {
            Kind::Oak | Kind::Spruce | Kind::Jungle | Kind::Understorey => (2, 6),
            Kind::Birch => (2, 4),
            Kind::Palm => (2, 8),
            Kind::Giant => (4, 12),
        }
    }
}

/// Columns a tree takes: (x, z, w, d) in units and studs.
type Used = Vec<(i64, i64, i64, i64)>;

/// A tree of `kind` somewhere in the plot at `(px, pz)`, if it fits.
fn tree(
    wg: &WorldGen,
    biome: Biome,
    kind: Kind,
    (px, pz): (i64, i64),
    h: u64,
) -> Option<(Tree, Vec<Piece>, Used)> {
    let (tw, cw) = kind.widths();
    // The trunk's corner, with the canopy a stud inside the plot.
    let margin = (cw - tw) / 2 + 1;
    let room = (PLOT - 2 * margin - tw + 1).max(1) as u64;
    let tx = px + (margin + (rnd(h, 1) % room) as i64) * STUD;
    let tz = pz + (margin + (rnd(h, 2) % room) as i64) * STUD;
    let mut b = Build::new(&wg.structures);
    if kind == Kind::Palm {
        palm(wg, &mut b, (tx - 3 * STUD, tz - 3 * STUD), h)?;
        let g = b.out[0].0.y;
        if !(SEA_LEVEL + BEACH_HEIGHT..=tree_line(biome)).contains(&g)
            || wg.by_river_any(tx, tz, 2)
            || !clear(wg, &b.out)
        {
            return None;
        }
        let top = b.out.iter().map(|p| p.0.y).max().unwrap_or(g);
        let tree = Tree {
            x: tx,
            z: tz,
            ground: g,
            trunk: top - g,
            width: 2 * STUD,
            canopy: 8 * STUD,
            crown: COURSE,
            leaves: colour::LEAF,
        };
        return Some((tree, b.out, vec![(tx - 3 * STUD, tz - 3 * STUD, 8, 8)]));
    }
    let ground = (0..tw)
        .flat_map(|j| (0..tw).map(move |i| (i, j)))
        .map(|(i, j)| column_top(wg, tx + i * STUD, tz + j * STUD))
        .max()
        .expect("a trunk has columns");
    if !(SEA_LEVEL + BEACH_HEIGHT..=tree_line(biome)).contains(&ground)
        || wg.by_river_any(tx, tz, tw)
    {
        return None;
    }
    // A giant's trunk is round: its corners rest on nothing.
    if kind == Kind::Giant
        && !(0..tw).any(|j| {
            (0..tw).any(|i| {
                let corner = (i == 0 || i == tw - 1) && (j == 0 || j == tw - 1);
                !corner && column_top(wg, tx + i * STUD, tz + j * STUD) == ground
            })
        })
    {
        return None;
    }
    let mut used = vec![(tx, tz, tw, tw)];
    let rooted = tw == 2 && rootable(wg, tx, tz);
    let (trunk, crown, leaves) = match kind {
        Kind::Oak => oak(&mut b, (tx, ground, tz), h, rooted),
        Kind::Spruce => spruce(&mut b, (tx, ground, tz), h, rooted),
        Kind::Birch => birch(&mut b, tx, ground, tz, h),
        Kind::Jungle | Kind::Understorey => {
            let tall = if kind == Kind::Jungle { 7 } else { 10 };
            hung(&mut b, (tx, ground, tz), h, tall, rooted)
        }
        Kind::Giant => giant(&mut b, tx, ground, tz, h),
        Kind::Palm => unreachable!("palms are planned above"),
    };
    if !clear(wg, &b.out) {
        return None;
    }
    // Buttress roots and vines, each kept where it fits.
    if kind == Kind::Giant {
        for side in 0..4 {
            let mut r = Build::new(&wg.structures);
            let (x, z, w, d) = buttress(&mut r, tx, ground, tz, side, h);
            let level = (0..d)
                .all(|j| (0..w).all(|i| column_top(wg, x + i * STUD, z + j * STUD) <= ground))
                // Both halves of it standing on something.
                && [(0, 0), (w - 2, d - 2)].iter().all(|&(a, b)| {
                    (0..4).any(|k| {
                        let (i, j) = (a + k % 2, b + k / 2);
                        column_top(wg, x + i * STUD, z + j * STUD) == ground
                    })
                });
            if level && clear(wg, &r.out) {
                b.out.extend(r.out);
                used.push((x, z, w, d));
            }
        }
    }
    if matches!(kind, Kind::Jungle | Kind::Understorey | Kind::Giant) {
        let crown_y = ground + trunk;
        let spots = vine_spots(kind, tx, tz);
        let want = 2 + rnd(h, 40) % 3;
        let mut hung = 0;
        for k in 0..4 * want {
            if hung == want {
                break;
            }
            let (vx, vz, under) = spots[(rnd(h, 50 + k) % spots.len() as u64) as usize];
            let y = crown_y + under - VINE;
            let busy = used
                .iter()
                .any(|&(x, z, w, d)| vx >= x && vx < x + w * STUD && vz >= z && vz < z + d * STUD);
            if busy || column_top(wg, vx, vz) + VINE_GAP > y {
                continue;
            }
            let c = if k % 2 == 0 {
                colour::GREEN
            } else {
                colour::DARK_GREEN
            };
            b.put("vine", vx, y, vz, 0, c);
            used.push((vx, vz, 1, 1));
            hung += 1;
        }
    }
    // The whole canopy is kept clear of undergrowth.
    let inset = (cw - tw) / 2;
    used.push((tx - inset * STUD, tz - inset * STUD, cw, cw));
    let tree = Tree {
        x: tx,
        z: tz,
        ground,
        trunk,
        width: tw * STUD,
        canopy: cw * STUD,
        crown,
        leaves,
    };
    Some((tree, b.out, used))
}

/// Whether no piece digs into the terrain.
fn clear(wg: &WorldGen, pieces: &[Piece]) -> bool {
    pieces.iter().all(|&(p, shape, o, _)| {
        let size = wg.structures.size(shape, o);
        (0..size.z as i64 / STUD).all(|j| {
            (0..size.x as i64 / STUD).all(|i| column_top(wg, p.x + i * STUD, p.z + j * STUD) <= p.y)
        })
    })
}

/// Where vines may hang under a crown: (x, z, height of the underside
/// above the crown's bottom).
fn vine_spots(kind: Kind, tx: i64, tz: i64) -> Vec<(i64, i64, i64)> {
    let at = |i: i64, j: i64, up: i64| (tx + i * STUD, tz + j * STUD, up);
    let mut out = Vec::new();
    match kind {
        Kind::Giant => {
            // Under the 8 × 8 crown's rim, and under its arms.
            for k in -2..6 {
                out.extend([at(k, -2, 0), at(k, 5, 0), at(-2, k, 0), at(5, k, 0)]);
            }
            for k in 0..4 {
                out.extend([
                    at(k, -4, COURSE),
                    at(k, 7, COURSE),
                    at(-4, k, COURSE),
                    at(7, k, COURSE),
                ]);
            }
        }
        _ => {
            // Under the 6 × 6 crown's rim.
            for k in -2..4 {
                out.extend([at(k, -2, 0), at(k, 3, 0), at(-2, k, 0), at(3, k, 0)]);
            }
        }
    }
    out
}

/// A trunk two studs thick, `n` courses up from `at`, its foot spreading
/// into roots if `rooted`; `bark` gives each course's colour.
pub(super) fn trunk(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    n: i64,
    rooted: bool,
    bark: impl Fn(i64) -> Colour,
) {
    for k in 0..n {
        if k == 0 && rooted {
            b.put("trunk_base_4x4", x - STUD, y, z - STUD, 0, bark(k));
        } else {
            b.put("trunk_2x2", x, y + k * COURSE, z, 0, bark(k));
        }
    }
}

/// Whether the ground's level all round a 2 × 2 trunk at (x, z), so it can
/// have roots.
pub(super) fn rootable(wg: &WorldGen, x: i64, z: i64) -> bool {
    super::features::flat(wg, x - STUD, z - STUD, 4, 4, 0).is_some()
}

/// An oak: a trunk and a crown of three layers.
fn oak(b: &mut Build, (tx, g, tz): (i64, i64, i64), h: u64, rooted: bool) -> (i64, i64, Colour) {
    let n = 3 + (rnd(h, 3) % 4) as i64;
    trunk(b, (tx, g, tz), n, rooted, |_| colour::BARK);
    let y = g + n * COURSE;
    b.put(
        "brick_6x6",
        tx - 2 * STUD,
        y,
        tz - 2 * STUD,
        0,
        colour::LEAF_DARK,
    );
    b.put(
        "brick_4x4",
        tx - STUD,
        y + COURSE,
        tz - STUD,
        0,
        colour::LEAF,
    );
    b.put("brick_2x2", tx, y + 2 * COURSE, tz, 0, colour::LEAF_DARK);
    (n * COURSE, 3 * COURSE, colour::LEAF_DARK)
}

/// A spruce: a short trunk under tiers of dark green narrowing to a cone.
fn spruce(b: &mut Build, (tx, g, tz): (i64, i64, i64), h: u64, rooted: bool) -> (i64, i64, Colour) {
    let n = 2 + (rnd(h, 3) % 2) as i64;
    trunk(b, (tx, g, tz), n, rooted, |_| colour::BARK_DARK);
    let mut y = g + n * COURSE;
    let tiers = 2 + (rnd(h, 4) % 2) as i64;
    for t in 0..tiers {
        let c = if t % 2 == 0 {
            colour::LEAF_DARK
        } else {
            colour::LEAF
        };
        b.put("brick_6x6", tx - 2 * STUD, y, tz - 2 * STUD, 0, c);
        b.put("brick_4x4", tx - STUD, y + COURSE, tz - STUD, 0, c);
        y += 2 * COURSE;
    }
    b.put("brick_2x2", tx, y, tz, 0, colour::LEAF_DARK);
    b.put("cone_2x2", tx, y + COURSE, tz, 0, colour::LEAF_DARK);
    let crown = y + 3 * COURSE - (g + n * COURSE);
    (n * COURSE, crown, colour::LEAF_DARK)
}

/// A birch: a tall white trunk, scored across, and a light crown.
fn birch(b: &mut Build, tx: i64, g: i64, tz: i64, h: u64) -> (i64, i64, Colour) {
    let n = 5 + (rnd(h, 3) % 4) as i64;
    for k in 0..n {
        b.put("round_brick_2x2", tx, g + k * COURSE, tz, 0, colour::BIRCH);
    }
    let y = g + n * COURSE;
    b.put("brick_4x4", tx - STUD, y, tz - STUD, 0, colour::LEAF_LIGHT);
    b.put(
        "brick_4x4",
        tx - STUD,
        y + COURSE,
        tz - STUD,
        0,
        colour::LEAF,
    );
    b.put("brick_2x2", tx, y + 2 * COURSE, tz, 0, colour::LEAF_LIGHT);
    (n * COURSE, 3 * COURSE, colour::LEAF_LIGHT)
}

/// A jungle tree: a tall round trunk, mossy in places, under a wide flat
/// crown; vines are hung from it afterwards.
fn hung(
    b: &mut Build,
    (tx, g, tz): (i64, i64, i64),
    h: u64,
    tall: i64,
    rooted: bool,
) -> (i64, i64, Colour) {
    let n = tall + (rnd(h, 3) % 5) as i64;
    trunk(b, (tx, g, tz), n, rooted, |k| {
        // Bark, with moss here and there.
        if rnd(h, 100 + k as u64).is_multiple_of(5) {
            colour::TURF_DARK
        } else if tall > 7 {
            colour::BARK_DARK
        } else {
            colour::BARK
        }
    });
    let y = g + n * COURSE;
    b.put(
        "brick_6x6",
        tx - 2 * STUD,
        y,
        tz - 2 * STUD,
        0,
        colour::LEAF_DARK,
    );
    // The second layer sits a stud off the middle, either way.
    let (ox, oz) = ((rnd(h, 5) % 3) as i64 - 1, (rnd(h, 6) % 3) as i64 - 1);
    b.put(
        "brick_4x4",
        tx + (ox - 1) * STUD,
        y + COURSE,
        tz + (oz - 1) * STUD,
        0,
        colour::LEAF,
    );
    let top = if rnd(h, 7).is_multiple_of(2) {
        colour::LEAF_LIGHT
    } else {
        colour::LEAF_DARK
    };
    b.put(
        "plate_2x2",
        tx + ox * STUD,
        y + 2 * COURSE,
        tz + oz * STUD,
        0,
        top,
    );
    (n * COURSE, 2 * COURSE + PLATE, colour::LEAF_DARK)
}

/// A rainforest giant: a thick trunk and a crown spreading in a
/// cross above an 8 × 8 base, twelve studs across.
fn giant(b: &mut Build, tx: i64, g: i64, tz: i64, h: u64) -> (i64, i64, Colour) {
    let n = 15 + (rnd(h, 3) % 6) as i64;
    for k in 0..n {
        let c = if rnd(h, 100 + k as u64).is_multiple_of(6) {
            colour::TURF_DARK
        } else {
            colour::BARK_DARK
        };
        b.put("trunk_4x4", tx, g + k * COURSE, tz, 0, c);
    }
    let y = g + n * COURSE;
    let at = |i: i64, j: i64| (tx + i * STUD, tz + j * STUD);
    let (x, z) = at(-2, -2);
    b.put("brick_8x8", x, y, z, 0, colour::LEAF_DARK);
    for (k, (i, j)) in [(0, 0), (0, -4), (0, 4), (-4, 0), (4, 0)]
        .into_iter()
        .enumerate()
    {
        let (x, z) = at(i, j);
        let c = if k % 2 == 0 {
            colour::LEAF
        } else {
            colour::LEAF_DARK
        };
        b.put("brick_4x4", x, y + COURSE, z, 0, c);
    }
    let (x, z) = at(-1, -1);
    b.put("brick_6x6", x, y + 2 * COURSE, z, 0, colour::LEAF_DARK);
    let (x, z) = at(0, 0);
    b.put("plate_4x4", x, y + 3 * COURSE, z, 0, colour::LEAF_LIGHT);
    (n * COURSE, 3 * COURSE + PLATE, colour::LEAF_DARK)
}

/// A buttress root on side `side` (0..4: −z, +x, +z, −x) of a giant's
/// 4 × 4 trunk: two courses stepping down and out. Returns the columns it
/// takes.
fn buttress(b: &mut Build, tx: i64, g: i64, tz: i64, side: u64, h: u64) -> (i64, i64, i64, i64) {
    let out = [IVec3::NEG_Z, IVec3::X, IVec3::Z, IVec3::NEG_X][side as usize];
    let yaw = (0..4)
        .find(|&y| Orientation::yaw(y).apply(IVec3::Z) == out)
        .expect("a yaw faces each way");
    // The 2 × 2 spots next to the trunk's middle, and one further out.
    let (o, d) = (out.x as i64, out.z as i64);
    let spot = |k: i64| {
        let x = if o == 0 {
            tx + STUD
        } else if o > 0 {
            tx + (4 + 2 * (k - 1)) * STUD
        } else {
            tx - 2 * k * STUD
        };
        let z = if d == 0 {
            tz + STUD
        } else if d > 0 {
            tz + (4 + 2 * (k - 1)) * STUD
        } else {
            tz - 2 * k * STUD
        };
        (x, z)
    };
    let c = if rnd(h, 60 + side).is_multiple_of(2) {
        colour::BARK
    } else {
        colour::BARK_DARK
    };
    let (ix, iz) = spot(1);
    let (ox, oz) = spot(2);
    b.put("brick_2x2", ix, g, iz, 0, c);
    b.put("slope_2x2", ix, g + COURSE, iz, yaw, c);
    b.put("slope_2x2", ox, g, oz, yaw, c);
    let (x, z) = (ix.min(ox), iz.min(oz));
    let (w, dd) = if o != 0 { (4, 2) } else { (2, 4) };
    (x, z, w, dd)
}

/// Ferns, tufts, flowers and bushes where nothing else stands.
fn undergrowth(wg: &WorldGen, biome: Biome, h: u64, taken: &mut Taken, out: &mut Vec<Piece>) {
    let (tries, kinds): (u64, &[(&str, i64, Colour)]) = match biome {
        Biome::Forest => (
            10,
            &[
                ("fern", 2, colour::GREEN),
                ("plant", 1, colour::GREEN),
                ("flower", 1, colour::WHITE),
                ("bush", 2, colour::DARK_GREEN),
            ],
        ),
        Biome::Autumn => (
            10,
            &[
                ("fern", 2, colour::ORANGE),
                ("plant", 1, colour::DARK_TAN),
                ("flower", 1, colour::RED),
                ("bush", 2, colour::DARK_RED),
            ],
        ),
        Biome::Taiga | Biome::Snowy => (
            5,
            &[
                ("fern", 2, colour::DARK_GREEN),
                ("plant", 1, colour::DARK_TAN),
            ],
        ),
        Biome::Jungle => (
            30,
            &[
                ("sapling", 4, colour::GREEN),
                ("fern", 2, colour::GREEN),
                ("fern", 2, colour::LIME),
                ("plant", 1, colour::LIME),
                ("flower", 1, colour::MAGENTA),
                ("flower", 1, colour::ORANGE),
                ("bush", 2, colour::GREEN),
            ],
        ),
        _ => (
            36,
            &[
                ("sapling", 4, colour::DARK_GREEN),
                ("sapling", 4, colour::GREEN),
                ("fern", 2, colour::DARK_GREEN),
                ("fern", 2, colour::GREEN),
                ("fern", 2, colour::DARK_GREEN),
                ("plant", 1, colour::GREEN),
                ("flower", 1, colour::RED),
            ],
        ),
    };
    let (x0, z0) = (taken.x0, taken.z0);
    let side = Taken::SIDE;
    for k in 0..tries {
        let f = rnd(h, 1000 + k);
        let (name, w, c) = kinds[(f % kinds.len() as u64) as usize];
        let i = 1 + ((f >> 8) % (side - 1 - w) as u64) as i64;
        let j = 1 + ((f >> 24) % (side - 1 - w) as u64) as i64;
        let (x, z) = (x0 + i * STUD, z0 + j * STUD);
        if !taken.free(x, z, w, w) {
            continue;
        }
        let tops: Vec<i64> = (0..w)
            .flat_map(|j| (0..w).map(move |i| (i, j)))
            .map(|(i, j)| column_top(wg, x + i * STUD, z + j * STUD))
            .collect();
        let (lo, mut g) = (
            *tops.iter().min().expect("w > 0"),
            *tops.iter().max().expect("w > 0"),
        );
        if g - lo > PLATE
            || !(SEA_LEVEL + BEACH_HEIGHT..=tree_line(biome)).contains(&g)
            || wg.by_river_any(x, z, w)
        {
            continue;
        }
        if name == "sapling" {
            // It stands on its trunk's columns; the crown clears the rest.
            g = [(1, 1), (2, 1), (1, 2), (2, 2)]
                .iter()
                .map(|&(i, j)| tops[(j * w + i) as usize])
                .max()
                .expect("four columns");
        }
        let at = |dx: i64, y: i64, dz: i64| I64Vec3::new(x + dx * STUD, y, z + dz * STUD);
        let shape = |n: &str| wg.structures.get(n);
        let leafy = if c == colour::DARK_GREEN {
            colour::LEAF_DARK
        } else {
            colour::LEAF
        };
        if name == "sapling" {
            // A young tree of the lower storey: a short trunk and a crown.
            let n = 2 + ((f >> 40) % 3) as i64;
            for k in 0..n {
                out.push((
                    at(1, g + k * COURSE, 1),
                    shape("trunk_2x2"),
                    Orientation::IDENTITY,
                    colour::BARK,
                ));
            }
            let y = g + n * COURSE;
            out.push((
                at(0, y, 0),
                shape("brick_4x4"),
                Orientation::IDENTITY,
                leafy,
            ));
            out.push((
                at(1, y + COURSE, 1),
                shape("plate_2x2"),
                Orientation::IDENTITY,
                colour::LEAF_LIGHT,
            ));
        } else if name == "bush" {
            out.push((
                at(0, g, 0),
                shape("brick_2x2"),
                Orientation::IDENTITY,
                leafy,
            ));
            out.push((
                at(0, g + COURSE, 0),
                shape("plant"),
                Orientation::IDENTITY,
                colour::LIME,
            ));
            out.push((
                at(1, g + COURSE, 1),
                shape("plant"),
                Orientation::IDENTITY,
                c,
            ));
        } else {
            out.push((at(0, g, 0), shape(name), Orientation::IDENTITY, c));
        }
        taken.take(x, z, w, w);
    }
}
