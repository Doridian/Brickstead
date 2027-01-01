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

/// A way to look: the cells it goes through, each as the step to it in the
/// grid and the face it's entered by.
struct Ray {
    dir: Vec3,
    steps: Vec<(isize, u8)>,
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
            while next.min_element() < REACH {
                let axis = next.min_position();
                next[axis] += each[axis];
                let up = dir[axis] > 0.0;
                let to = if up { stride[axis] } else { -stride[axis] };
                // (Going up, it's entered by its lower face.)
                steps.push((to, 2 * axis as u8 + !up as u8));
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

/// What each cell of the section (and its border) looks out on, as the slabs
/// after its light: added to `out`.
pub fn look_round(lit: &Lit, out: &mut Vec<u8>) {
    let glows = lit.glow.iter().any(|g| g.iter().any(|&l| l > 0));
    if !glows && lit.sky.iter().all(|&l| l == 0) {
        return;
    }
    let (n, dim) = (DIM as i32, DIM);
    let grid = |c: IVec3| {
        let c = c - 1 + ROUND;
        (c.x + SIDE * (c.y + SIDE * c.z)) as usize
    };
    let cells = |f: &mut dyn FnMut(IVec3, usize)| {
        let mut t = 0;
        for z in 0..n {
            for y in 0..n {
                for x in 0..n {
                    f(IVec3::new(x, y, z), t);
                    t += 1;
                }
            }
        }
    };
    let total = dim * dim * dim;
    // Cells with something in them or beside them are looked at by a face:
    // spread along each axis in turn.
    let mut near = vec![false; total];
    cells(&mut |c, t| {
        near[t] = (lit.filled)(grid(c), c.max_element() > N + 1);
    });
    for step in [1, dim, dim * dim] {
        let was = near.clone();
        for t in 0..total {
            let at = t / step % dim;
            near[t] |= (at > 0 && was[t - step]) || (at + 1 < dim && was[t + step]);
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
    cells(&mut |c, t| {
        let i = grid(c);
        if lit.opaque[i] {
            return;
        }
        if !near[t] {
            // Only for what hangs in the air there (cables): as if over flat
            // ground.
            let s = squared(lit.sky[i], MAX);
            found[t][0] = (BEYOND * s * 0.5).extend(-0.5);
            found[t][2] = OPEN_SKY.truncate().extend(OPEN_SKY.w * s);
            return;
        }
        let (mut day, mut day_up, mut glow) = (Vec3::ZERO, 0.0, Vec3::ZERO);
        let (mut sky, mut sky_from) = (0.0, Vec3::ZERO);
        let (mut shine, mut shines_from) = (0.0, Vec3::ZERO);
        for ray in &rays {
            let mut at = i;
            let mut met = None;
            let mut most = 0;
            for &(step, face) in &ray.steps {
                let next = at.wrapping_add_signed(step);
                if lit.opaque[next] {
                    met = Some((next, face));
                    break;
                }
                at = next;
                if !bright.is_empty() {
                    most = most.max(bright[at]);
                }
            }
            let (back, seen) = if let Some((hit, face)) = met {
                let k = &mut known[hit * 6 + face as usize];
                if *k == 0 {
                    faces.push(lit.sent_back(hit, at, face));
                    *k = faces.len() as u32;
                }
                (faces[*k as usize - 1], 0.0)
            } else {
                let s = squared(lit.sky[at], MAX);
                let up = ray.dir.y > 0.0;
                (
                    [
                        if up { Vec3::ZERO } else { BEYOND * s },
                        if glows {
                            BEYOND * lit.glow_at(at)
                        } else {
                            Vec3::ZERO
                        },
                    ],
                    if up { s } else { 0.0 },
                )
            };
            day += back[0];
            day_up += back[0].element_sum() * ray.dir.y;
            glow += back[1];
            sky += seen;
            sky_from += seen * ray.dir;
            // Brightest where the lamp itself is: much the most, so it's
            // that way and not the middle of all that's lit.
            let b = (most as f32 / 16.0).powi(8);
            shine += b;
            shines_from += b * ray.dir;
        }
        let per = 1.0 / RAYS as f32;
        let mean = |v: Vec3, of: f32| if of > 1e-6 { v / of } else { Vec3::ZERO };
        found[t] = [
            (day * per).extend(day_up / day.element_sum().max(1e-6)),
            (glow * per).extend(0.0),
            mean(sky_from, sky).extend(sky * per),
            mean(shines_from, shine).extend(0.0),
        ];
    });

    // Opaque cells are only filtered towards: they take the mean of the open
    // ones round them, so nothing shows of the walls themselves.
    cells(&mut |c, t| {
        if !lit.opaque[grid(c)] {
            return;
        }
        let mut sum = [Vec4::ZERO; 4];
        let mut open = 0.0;
        for d in 0..27 {
            let d = IVec3::new(d % 3, d / 3 % 3, d / 9) - 1;
            let o = c + d;
            if o.min_element() < 0 || o.max_element() >= n || lit.opaque[grid(o)] {
                continue;
            }
            // Those across a face count for more than those round a corner.
            let w = [0.0, 1.0, 0.25, 0.1][d.abs().element_sum() as usize];
            let from = &found[(o.x + n * (o.y + n * o.z)) as usize];
            for (s, f) in sum.iter_mut().zip(from) {
                *s += *f * w;
            }
            open += w;
        }
        if open > 0.0 {
            found[t] = sum.map(|s| s / open);
        }
    });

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
