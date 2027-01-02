//! Light that has bounced off bricks, and which way light comes from:
//! daylight is what's seen of the sky, lamps light what faces them, and
//! both pick up the colour of what they fall on.
//!
//! It looks round from every light cell (`light.rs`) that has something
//! beside it, along the same few rays, for the bricks and the sky that light
//! it. They find it in the light already flooded through the cells, so light
//! that has bounced more than once is in it too, more or less.
//!
//! What they find goes after the section's light in the same texture, as
//! more cubes of cells along z ("slabs", read by `light_at` in
//! parts/light.wgsl):
//!
//! 1. Daylight off bricks: RGB (square root), and how much it's from above.
//! 2. The sky: which way it's seen (xyz), and how much of it.
//! 3. Lamplight off bricks: RGB (square root, of `GLOW_MOST`).
//! 4. Which way lamps, crystals and lava shine from.
//!
//! Each is as big as the light itself, so the last two are left out where
//! no lamp shines, and all of them where there's no light at all.

use std::sync::OnceLock;

use brickstead_common::colour;
use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::Layer;
use glam::{IVec3, Vec3, Vec4};

use crate::light::{DIM, LAVA_MAX, MAX, N, PAST};

/// How far (cells) a cell looks for what lights it. With the ray's own
/// spread this stays well within the margin the light is flooded in.
const REACH: f32 = 9.0;
/// How many ways it looks.
const RAYS: usize = 64;
/// The brightest lamplight off bricks that's kept: `GLOW_MOST` in
/// parts/light.wgsl.
const GLOW_MOST: f32 = 8.0;
/// As in parts/light.wgsl.
const LAMP_LIGHT: Vec3 = Vec3::new(1.5, 1.08, 0.6);
const TUBE_LIGHT: Vec3 = Vec3::new(1.25, 1.1625, 0.925);
const CRYSTAL_LIGHT: Vec3 = Vec3::new(0.9, 0.66, 1.2);
const LAVA_LIGHT: Vec3 = Vec3::new(8.0, 1.84, 0.24);
/// What there's likely to be past the end of a ray that meets nothing on
/// its way down or along: how much of the light there it sends back.
const BEYOND: Vec3 = Vec3::new(0.13, 0.17, 0.11);
/// Which way the sky is seen from open, flat ground, and how much of it.
const OPEN_SKY: Vec4 = Vec4::new(0.0, 0.5, 0.0, 0.5);

/// Colours of the solid sub-cells of each cell, as `light::SOLID` numbers
/// them.
pub type Paint = [u8; 20];

/// The cells looked at: the section's, those past it that are lit too, and
/// those this far round them, which is all that rays from them or the border
/// can reach. How many that is along a side, and in all.
const ROUND: i32 = REACH as i32 + 2;
const SIDE: i32 = N + PAST + 2 * ROUND;
pub const CELLS: usize = (SIDE * SIDE * SIDE) as usize;

/// Which of them cell `c` of the section is, if it is.
pub fn index(c: IVec3) -> Option<usize> {
    let c = c + ROUND;
    let within = c.min_element() >= 0 && c.max_element() < SIDE;
    within.then(|| (c.x + SIDE * (c.y + SIDE * c.z)) as usize)
}

/// Those of a larger grid of `size` cells, whose first is the section's `lo`.
pub fn cut<T: Copy>(all: &[T], lo: IVec3, size: IVec3) -> Vec<T> {
    let from = -ROUND - lo;
    let mut out = Vec::with_capacity(CELLS);
    for z in from.z..from.z + SIDE {
        for y in from.y..from.y + SIDE {
            let row = (from.x + size.x * (y + size.y * z)) as usize;
            out.extend_from_slice(&all[row..row + SIDE as usize]);
        }
    }
    out
}

/// The light flooded through them, and what's in them.
pub struct Lit<'a> {
    pub opaque: &'a [bool],
    /// Cells with anything in them that light falls on; past the section, only
    /// with something of its own.
    pub filled: &'a dyn Fn(usize, bool) -> bool,
    pub solid: &'a dyn Fn(usize) -> u32,
    pub paint: &'a [Paint],
    pub sky: &'a [u8],
    /// Lamp, crystal and lava light.
    pub glow: [&'a [u8]; 3],
    /// What light lamps give there ([`lamp_light`]).
    pub lamp: Vec3,
}

/// A way to look, and the cells it goes through.
struct Ray {
    dir: Vec3,
    steps: Vec<Step>,
}

/// A cell on the way, as seen from where the ray starts.
struct Step {
    /// How far along x.
    dx: i32,
    /// How many rows on.
    rows: isize,
    /// The step there from the cell before, in the grid.
    last: isize,
    /// The face it's entered by.
    face: u8,
}

/// What a cell sees along a ray.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seen {
    /// The last open cell on the way.
    at: u32,
    /// The opaque one after it and the face that's met, if one is.
    met: Option<(u32, u8)>,
    /// How brightly the brightest on the way glows.
    most: u8,
}

/// Each row of cells along x, as bits.
fn rows(is: impl Iterator<Item = bool>) -> Vec<u64> {
    let mut rows = vec![0; (SIDE * SIDE) as usize];
    for (i, _) in is.enumerate().filter(|(_, is)| *is) {
        rows[i / SIDE as usize] |= 1 << (i % SIDE as usize);
    }
    rows
}

/// Each bit set in `bits`.
fn each_bit(mut bits: u64, mut f: impl FnMut(usize)) {
    while bits != 0 {
        f(bits.trailing_zeros() as usize);
        bits &= bits - 1;
    }
}

/// What the cells `from` of row `row` see along `ray`, all at once: only
/// where a ray ends, or comes by something that glows (`shining`, as brightly
/// as `bright` says), is a cell looked at by itself. (Going along each
/// cell's rays by themselves takes a section 1 ms longer.)
fn look(
    ray: &Ray,
    (row, from): (usize, u64),
    opaque: &[u64],
    (shining, bright): (&[u64], &[u8]),
    seen: &mut [Seen; SIDE as usize],
) {
    let first = row * SIDE as usize;
    each_bit(from, |x| seen[x] = Seen::default());
    let mut going = from;
    // Where the cell before is from where it starts.
    let mut off = 0;
    for s in &ray.steps {
        let there = row.wrapping_add_signed(s.rows);
        let shifted = |bits: u64| {
            if s.dx >= 0 {
                bits >> s.dx
            } else {
                bits << -s.dx
            }
        };
        let end = going & shifted(opaque[there]);
        each_bit(end, |x| {
            let at = (first + x).wrapping_add_signed(off);
            let hit = at.wrapping_add_signed(s.last);
            seen[x].at = at as u32;
            seen[x].met = Some((hit as u32, s.face));
        });
        going &= !end;
        if going == 0 {
            return;
        }
        off += s.last;
        if !shining.is_empty() {
            each_bit(going & shifted(shining[there]), |x| {
                let here = bright[(first + x).wrapping_add_signed(off)];
                seen[x].most = seen[x].most.max(here);
            });
        }
    }
    each_bit(going, |x| {
        seen[x].at = (first + x).wrapping_add_signed(off) as u32
    });
}

/// Spread evenly over the sphere.
fn rays() -> Vec<Ray> {
    let stride = [1, SIDE as isize, (SIDE * SIDE) as isize];
    (0..RAYS)
        .map(|i| {
            let y = 1.0 - (2 * i + 1) as f32 / RAYS as f32;
            let r = (1.0 - y * y).sqrt();
            let a = i as f32 * 2.399_963;
            let dir = Vec3::new(r * a.cos(), y, r * a.sin());
            // From the middle of a cell, on to whichever side is nearest.
            let each = dir.abs().max(Vec3::splat(1e-6)).recip();
            let mut next = each * 0.5;
            let mut steps = Vec::new();
            let mut c = IVec3::ZERO;
            while next.min_element() < REACH {
                let axis = next.min_position();
                next[axis] += each[axis];
                let up = dir[axis] > 0.0;
                c[axis] += if up { 1 } else { -1 };
                steps.push(Step {
                    dx: c.x,
                    rows: (c.y + SIDE * c.z) as isize,
                    last: if up { stride[axis] } else { -stride[axis] },
                    // (Going up, it's entered by its lower face.)
                    face: 2 * axis as u8 + !up as u8,
                });
            }
            Ray { dir, steps }
        })
        .collect()
}

/// The light of lamps in section `pos`: in the backrooms they're tubes.
pub fn lamp_light(pos: SectionPos) -> Vec3 {
    match Layer::of(pos.0.y) {
        Layer::Rooms(_) => TUBE_LIGHT,
        _ => LAMP_LIGHT,
    }
}

/// The palette, in linear light.
pub fn palette() -> &'static [Vec3] {
    static PALETTE: OnceLock<Vec<Vec3>> = OnceLock::new();
    PALETTE.get_or_init(|| {
        let linear = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let all = colour::COLOURS.iter();
        all.map(|c| Vec3::from_array(c.rgb.map(linear))).collect()
    })
}

/// The mean colour of what shows on the face (-x, +x, -y, +y, -z, +z) of a
/// cell with the solid sub-cells `m`.
fn face_colour(m: u32, paint: &Paint, face: u8) -> Vec3 {
    // Sub-cells are at `sx + 2 sz + 4 sy`: the step inwards, how many of
    // them, and where the columns behind the face start.
    let (step, deep, starts): (i32, i32, &[i32]) = match face {
        0 => (1, 2, &[0, 2, 4, 6, 8, 10, 12, 14, 16, 18]),
        1 => (-1, 2, &[1, 3, 5, 7, 9, 11, 13, 15, 17, 19]),
        2 => (4, 5, &[0, 1, 2, 3]),
        3 => (-4, 5, &[16, 17, 18, 19]),
        4 => (2, 2, &[0, 1, 4, 5, 8, 9, 12, 13, 16, 17]),
        _ => (-2, 2, &[2, 3, 6, 7, 10, 11, 14, 15, 18, 19]),
    };
    let palette = palette();
    let mut sum = Vec3::ZERO;
    let mut n = 0.0;
    for &s in starts {
        let first = (0..deep).map(|k| s + k * step).find(|b| m >> b & 1 != 0);
        if let Some(b) = first {
            sum += palette[paint[b as usize] as usize];
            n += 1.0;
        }
    }
    sum / f32::max(n, 1.0)
}

fn squared(level: u8, max: u8) -> f32 {
    let l = level as f32 / max as f32;
    l * l
}

impl Lit<'_> {
    fn glow_at(&self, i: usize) -> Vec3 {
        self.lamp * squared(self.glow[0][i], MAX)
            + CRYSTAL_LIGHT * squared(self.glow[1][i], MAX)
            + LAVA_LIGHT * squared(self.glow[2][i], LAVA_MAX)
    }

    /// Daylight and lamplight sent back by the face of the opaque cell `i`
    /// that a ray from cell `from` meets.
    fn sent_back(&self, i: usize, from: usize, face: u8) -> [Vec3; 2] {
        let own = face_colour((self.solid)(i), &self.paint[i], face);
        // As `lit_surface` lights it, with the sun somewhere up there: what
        // faces up has more of it. (Only where it's under the open sky.)
        let (ambient, sun) = match face {
            2 => (0.2, 0.0),
            3 => (0.6, 0.55),
            _ => (0.4, 0.25),
        };
        let level = self.sky[from] as f32 / MAX as f32;
        let open = ((level - 0.6) / 0.35).clamp(0.0, 1.0);
        let day = ambient * level * level + sun * open * open * (3.0 - 2.0 * open);
        [own * day, own * self.glow_at(from)]
    }
}

/// What a cell has seen along its rays so far.
#[derive(Clone, Copy, Default)]
struct Sum {
    day: Vec3,
    /// How much of it's from above.
    day_up: f32,
    glow: Vec3,
    sky: f32,
    sky_from: Vec3,
    shine: f32,
    shines_from: Vec3,
}

impl Sum {
    /// Along `dir` there's `back` sent back (daylight and lamplight), `sky`
    /// of the sky, and a glow of `most` at the most.
    fn add(&mut self, dir: Vec3, back: [Vec3; 2], sky: f32, most: u8) {
        self.day += back[0];
        self.day_up += back[0].element_sum() * dir.y;
        self.glow += back[1];
        self.sky += sky;
        self.sky_from += sky * dir;
        // Brightest where the lamp itself is: much the most, so it's
        // that way and not the middle of all that's lit.
        let b = (most as f32 / 16.0).powi(8);
        self.shine += b;
        self.shines_from += b * dir;
    }

    /// Day (w: how much of it's from above), glow, sky and lamps' direction.
    fn found(&self) -> [Vec4; 4] {
        let per = 1.0 / RAYS as f32;
        let mean = |v: Vec3, of: f32| if of > 1e-6 { v / of } else { Vec3::ZERO };
        let up = self.day_up / self.day.element_sum().max(1e-6);
        [
            (self.day * per).extend(up),
            (self.glow * per).extend(0.0),
            mean(self.sky_from, self.sky).extend(self.sky * per),
            mean(self.shines_from, self.shine).extend(0.0),
        ]
    }
}

/// What each cell of the section (and its border) looks out on, as the slabs
/// after its light: added to `out`.
pub fn look_round(lit: &Lit, out: &mut Vec<u8>) {
    let glows = lit.glow.iter().any(|g| g.iter().any(|&l| l > 0));
    if !glows && lit.sky.iter().all(|&l| l == 0) {
        return;
    }
    let n = DIM as i32;
    let total = DIM * DIM * DIM;
    // The rows of them in the grid, each with where in the grid and in the
    // slabs its first would be, were it as long as the grid's.
    let ours = || {
        let all = (0..n).flat_map(move |z| (0..n).map(move |y| (y, z)));
        all.map(move |(y, z)| {
            let row = (y + ROUND - 1 + SIDE * (z + ROUND - 1)) as usize;
            (
                row,
                row * SIDE as usize,
                (n * (y + n * z) + 1 - ROUND) as isize,
            )
        })
    };
    let slab = |first: isize, x: usize| x.wrapping_add_signed(first);
    let across = ((1u64 << n) - 1) << (ROUND - 1);
    // Cells with something in them or beside them are looked at by a face:
    // spread along each axis in turn.
    let mut near = vec![0u64; (SIDE * SIDE) as usize];
    for (t, (row, first, _)) in ours().enumerate() {
        let (y, z) = (t as i32 % n, t as i32 / n);
        each_bit(across, |x| {
            let past = (x as i32 + 1 - ROUND).max(y).max(z) > N + 1;
            near[row] |= ((lit.filled)(first + x, past) as u64) << x;
        });
        near[row] |= (near[row] << 1 | near[row] >> 1) & across;
    }
    for step in [1, SIDE as usize] {
        let was = near.clone();
        for (row, ..) in ours() {
            near[row] |= was[row - step] | was[row + step];
        }
    }

    // How brightly each cell glows in all, to find which way that is from.
    let bright: Vec<u8> = if glows {
        let [a, b, c] = lit.glow;
        let each = a.iter().zip(b).zip(c);
        each.map(|((&a, &b), &c)| a.max(b).max(c)).collect()
    } else {
        Vec::new()
    };
    let rays = rays();
    // What faces send back, worked out as rays first meet them.
    let mut known = vec![0u32; lit.opaque.len() * 6];
    let mut faces: Vec<[Vec3; 2]> = Vec::new();

    // Day (w: how much of it's from above), glow, sky and lamps' direction.
    let mut found = vec![[Vec4::ZERO; 4]; total];
    let opaque = rows(lit.opaque.iter().copied());
    let shining = if glows {
        rows(bright.iter().map(|&b| b > 0))
    } else {
        Vec::new()
    };
    let mut seen = [Seen::default(); SIDE as usize];
    for (row, first, to) in ours() {
        let open = across & !opaque[row];
        each_bit(open & !near[row], |x| {
            // Only for what hangs in the air there (cables): as if over flat
            // ground.
            let s = squared(lit.sky[first + x], MAX);
            let f = &mut found[slab(to, x)];
            f[0] = (BEYOND * s * 0.5).extend(-0.5);
            f[2] = OPEN_SKY.truncate().extend(OPEN_SKY.w * s);
        });
        let from = open & near[row];
        if from == 0 {
            continue;
        }
        let mut sums = [Sum::default(); SIDE as usize];
        for ray in &rays {
            look(ray, (row, from), &opaque, (&shining, &bright), &mut seen);
            each_bit(from, |x| {
                let Seen { at, met, most } = seen[x];
                let at = at as usize;
                let (back, sky) = if let Some((hit, face)) = met {
                    let k = &mut known[hit as usize * 6 + face as usize];
                    if *k == 0 {
                        faces.push(lit.sent_back(hit as usize, at, face));
                        *k = faces.len() as u32;
                    }
                    (faces[*k as usize - 1], 0.0)
                } else {
                    let s = squared(lit.sky[at], MAX);
                    let up = ray.dir.y > 0.0;
                    let day = if up { Vec3::ZERO } else { BEYOND * s };
                    let glow = if glows {
                        BEYOND * lit.glow_at(at)
                    } else {
                        Vec3::ZERO
                    };
                    ([day, glow], if up { s } else { 0.0 })
                };
                sums[x].add(ray.dir, back, sky, most);
            });
        }
        each_bit(from, |x| found[slab(to, x)] = sums[x].found());
    }

    // Opaque cells are only filtered towards: they take the mean of the open
    // ones round them, so nothing shows of the walls themselves.
    let mut open = vec![0u64; (SIDE * SIDE) as usize];
    for (row, ..) in ours() {
        open[row] = across & !opaque[row];
    }
    let round: Vec<(i32, usize, isize, f32)> = (0..27)
        .map(|d| IVec3::new(d % 3, d / 3 % 3, d / 9) - 1)
        .filter(|&d| d != IVec3::ZERO)
        .map(|d| {
            // Those across a face count for more than those round a corner.
            let w = [0.0, 1.0, 0.25, 0.1][d.abs().element_sum() as usize];
            let rows = (d.y + 1 + SIDE * (d.z + 1)) as usize;
            (d.x + 1, rows, (d.x + n * (d.y + n * d.z)) as isize, w)
        })
        .collect();
    for (row, _, to) in ours() {
        // (Most are deep in the ground, with nothing open beside them.)
        let corner = row - 1 - SIDE as usize;
        let any = (0..9).fold(0, |any, k| {
            any | open[corner + k % 3 + SIDE as usize * (k / 3)]
        });
        let any = any | any << 1 | any >> 1;
        each_bit(across & opaque[row] & any, |x| {
            let t = slab(to, x);
            let mut sum = [Vec4::ZERO; 4];
            let mut of = 0.0;
            for &(dx, rows, step, w) in &round {
                if open[corner + rows] >> (x as i32 - 1 + dx) & 1 == 0 {
                    continue;
                }
                let from = &found[t.wrapping_add_signed(step)];
                for (s, f) in sum.iter_mut().zip(from) {
                    *s += *f * w;
                }
                of += w;
            }
            found[t] = sum.map(|s| s / of);
        });
    }

    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let root = |v: Vec3| v.to_array().map(|v| byte(v.max(0.0).sqrt()));
    let way = |v: Vec3| v.to_array().map(|v| byte(v * 0.5 + 0.5));
    for f in &found {
        let [r, g, b] = root(f[0].truncate());
        out.extend([r, g, b, byte(f[0].w * 0.5 + 0.5)]);
    }
    for f in &found {
        let [x, y, z] = way(f[2].truncate());
        out.extend([x, y, z, byte(f[2].w.sqrt())]);
    }
    if glows {
        for f in &found {
            let [r, g, b] = root(f[1].truncate() / GLOW_MOST);
            out.extend([r, g, b, 0]);
        }
        for f in &found {
            let [x, y, z] = way(f[3].truncate());
            out.extend([x, y, z, 0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row that looks all at once sees what each of its cells would by
    /// going along the ray alone, in the dark and among lamps.
    #[test]
    fn a_row_sees_what_each_cell_alone_would() {
        let mut state = 5u64;
        let mut rnd = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            state >> 33
        };
        let solid: Vec<bool> = (0..CELLS).map(|_| rnd() % 9 == 0).collect();
        let lamps: Vec<u8> = (0..CELLS)
            .map(|_| if rnd() % 5 == 0 { rnd() as u8 % 32 } else { 0 })
            .collect();
        let opaque = rows(solid.iter().copied());
        let shining = rows(lamps.iter().map(|&b| b > 0));
        let side = SIDE as usize;
        let (mut met, mut through) = (0, 0);
        for (y, z) in [(10, 10), (30, 20), (47, 47)] {
            let row = y + side * z;
            let from = (10..48).filter(|x| !solid[row * side + x]);
            let from = from.fold(0, |bits, x| bits | 1 << x);
            for ray in &rays() {
                let mut dark = [Seen::default(); SIDE as usize];
                let mut seen = dark;
                look(ray, (row, from), &opaque, (&[], &[]), &mut dark);
                look(ray, (row, from), &opaque, (&shining, &lamps), &mut seen);
                each_bit(from, |x| {
                    let mut alone = Seen::default();
                    let mut at = row * side + x;
                    for s in &ray.steps {
                        let next = at.wrapping_add_signed(s.last);
                        if solid[next] {
                            alone.met = Some((next as u32, s.face));
                            break;
                        }
                        at = next;
                        alone.most = alone.most.max(lamps[at]);
                    }
                    alone.at = at as u32;
                    assert_eq!(seen[x], alone, "{x} {y} {z} along {}", ray.dir);
                    assert_eq!(dark[x], Seen { most: 0, ..alone });
                    *(if alone.met.is_some() {
                        &mut met
                    } else {
                        &mut through
                    }) += 1;
                });
            }
        }
        assert!(met > 1000 && through > 500, "{met} {through}");
    }
}
