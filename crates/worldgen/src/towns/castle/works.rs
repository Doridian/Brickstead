//! Building by the stud: pieces are put where there's room, floors and walls
//! laid in bond over any outline.

use std::sync::Arc;

use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{Colour, ShapeId};

use super::mask::Mask;
use super::*;
use crate::features::Build;
use crate::structures::Shapes;

/// What a layer is laid of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Brick,
    Plate,
    Tile,
}

/// The sizes there are of each, the largest first.
const BRICKS: &[(i64, i64)] = &[
    (8, 8),
    (6, 6),
    (4, 8),
    (4, 6),
    (4, 4),
    (2, 8),
    (2, 6),
    (2, 4),
    (1, 8),
    (2, 3),
    (1, 6),
    (2, 2),
    (1, 4),
    (1, 3),
    (1, 2),
    (1, 1),
];
const TILES: &[(i64, i64)] = &[(4, 4), (2, 4), (2, 2), (1, 2), (1, 1)];

/// The shapes layers are laid of, looked up once.
pub struct Sizes([Vec<(i64, i64, ShapeId)>; 3]);

impl Sizes {
    pub fn new(s: &Shapes) -> Arc<Self> {
        let of = |kind: &str, sizes: &[(i64, i64)]| {
            let get = |&(a, b): &(i64, i64)| (a, b, s.get(&format!("{kind}_{a}x{b}")));
            sizes.iter().map(get).collect()
        };
        Arc::new(Self([
            of("brick", BRICKS),
            of("plate", BRICKS),
            of("tile", TILES),
        ]))
    }
}

/// What pieces of what's been built elsewhere are refused as.
#[cfg(test)]
pub const READY: &str = "something ready";

/// How high can be built, in plates.
const HIGH: i64 = 256;

/// Which bricks may lie across where one section ends and the next begins.
/// A section's light only goes two studs beyond it (`DIM` in the client's
/// light.rs), and what's seen of a brick further out is lit as if it were
/// there: black, if that's in the middle of a wall or under a roof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    All,
    /// Those whose ends aren't seen, or only just over it: for thick walls.
    Unseen,
    /// None: for roofs, whose bricks are seen from above.
    None,
}

/// A place being built on, `w` × `d` studs. It's all in studs from its corner
/// and units from the ground.
pub struct Works<'a> {
    pub b: Build<'a>,
    pub w: i64,
    pub d: i64,
    sizes: Arc<Sizes>,
    /// Which plates are taken over each stud cell.
    taken: Vec<[u128; 2]>,
    /// Up to where what's fallen down still stands, over each.
    stands: Option<Vec<i64>>,
    /// Where it is in the world, if that's known.
    pub frame: Option<crate::harbour::Frame>,
    /// Where its corner is in that.
    pub corner: (i64, i64),
    /// Which bricks may go on where sections end.
    pub over: Over,
    /// Where the ground's higher, and by how much.
    pub raised: Option<(Mask, i64)>,
    /// The other shade of some of the stones.
    pub speckle: Option<(Colour, Colour)>,
    /// What there was no room for.
    #[cfg(test)]
    pub refused: Vec<(String, (i64, i64, i64))>,
}

/// The plates from `lo` up to `hi` of a column.
fn plates(lo: i64, hi: i64) -> [u128; 2] {
    let half = |from: i64| {
        let (lo, hi) = ((lo - from).clamp(0, 128), (hi - from).clamp(0, 128));
        let under = |n: i64| if n >= 128 { u128::MAX } else { (1 << n) - 1 };
        under(hi) & !under(lo)
    };
    [half(0), half(128)]
}

impl<'a> Works<'a> {
    pub fn new(s: &'a Shapes, sizes: Arc<Sizes>, (w, d): (i64, i64)) -> Self {
        Self {
            b: Build::new(s),
            w,
            d,
            sizes,
            taken: vec![[0; 2]; (w * d) as usize],
            stands: None,
            frame: None,
            corner: (0, 0),
            over: Over::All,
            raised: None,
            speckle: None,
            #[cfg(test)]
            refused: Vec::new(),
        }
    }

    /// Another place, to build something on that's put here after.
    pub fn apart(&self, size: (i64, i64)) -> Self {
        let mut w = Self::new(self.b.s, self.sizes.clone(), size);
        w.speckle = self.speckle;
        w
    }

    /// The same for a part of this place, its corner at `at`.
    pub fn part(&self, at: (i64, i64), size: (i64, i64)) -> Self {
        let mut w = self.apart(size);
        w.frame = self.frame;
        w.corner = (self.corner.0 + at.0, self.corner.1 + at.1);
        w
    }

    /// From here on nothing stands higher than `up` says (units).
    pub fn ruin(&mut self, up: impl Fn(i64, i64) -> i64) {
        let all = (0..self.w * self.d).map(|k| up(k % self.w, k / self.w));
        self.stands = Some(all.collect());
    }

    fn at(&self, x: i64, z: i64) -> Option<usize> {
        ((0..self.w).contains(&x) && (0..self.d).contains(&z)).then(|| (z * self.w + x) as usize)
    }

    /// Whether there's nothing yet over a stud cell from `lo` to `hi`.
    pub fn free(&self, (x, z): (i64, i64), (lo, hi): (i64, i64)) -> bool {
        let Some(k) = self.at(x, z) else { return false };
        let m = plates(lo.div_euclid(PLATE), (hi + PLATE - 1).div_euclid(PLATE));
        let clear = self.taken[k][0] & m[0] == 0 && self.taken[k][1] & m[1] == 0;
        clear && self.stands.as_ref().is_none_or(|s| hi <= s[k])
    }

    /// Whether there's nothing yet in all of a box.
    pub fn all_free(&self, (x, y, z): (i64, i64, i64), (w, h, d): (i64, i64, i64)) -> bool {
        (z..z + d).all(|j| (x..x + w).all(|i| self.free((i, j), (y, y + h))))
    }

    /// Keep a box clear of whatever's built after.
    pub fn keep(&mut self, (x, y, z): (i64, i64, i64), (w, h, d): (i64, i64, i64)) {
        debug_assert!(y + h <= HIGH * PLATE);
        let m = plates(y.div_euclid(PLATE), (y + h + PLATE - 1).div_euclid(PLATE));
        for j in z..z + d {
            for i in x..x + w {
                if let Some(k) = self.at(i, j) {
                    self.taken[k][0] |= m[0];
                    self.taken[k][1] |= m[1];
                }
            }
        }
    }

    /// Put a piece, turned, its corner there, if there's room.
    pub fn put(&mut self, name: &str, at: (i64, i64, i64), yaw: u8, colour: Colour) -> bool {
        let (shape, o) = (self.b.s.get(name), Orientation::yaw(yaw));
        let done = self.place(shape, at, o, colour);
        #[cfg(test)]
        if !done && self.stands.is_none() {
            self.refused.push((name.to_owned(), at));
        }
        done
    }

    /// Put a piece where it's no matter if there's no room for it.
    pub fn try_put(&mut self, name: &str, at: (i64, i64, i64), yaw: u8, colour: Colour) -> bool {
        let (shape, o) = (self.b.s.get(name), Orientation::yaw(yaw));
        self.place(shape, at, o, colour)
    }

    fn place(
        &mut self,
        shape: ShapeId,
        (x, y, z): (i64, i64, i64),
        o: Orientation,
        colour: Colour,
    ) -> bool {
        // (Fires in ruins have long gone out.)
        if self.stands.is_some() && matches!(colour, colour::FLAME | colour::MAGMA) {
            return false;
        }
        let size = self.b.s.size(shape, o).as_i64vec3();
        let studs = |v: i64| (v + STUD - 1).div_euclid(STUD);
        let size = (studs(size.x), size.y, studs(size.z));
        if !self.all_free((x, y, z), size) {
            return false;
        }
        self.keep((x, y, z), size);
        let at = I64Vec3::new(x * STUD, y, z * STUD);
        self.b.out.push((at, shape, o, colour));
        true
    }

    /// Whether a brick there, in layer `m`, may lie across where a section
    /// ends, if it does (see [`Over`]); `turn` as in [`Self::lay`].
    fn may_cross(&self, m: &Mask, (x, z): (i64, i64), (w, d): (i64, i64), turn: bool) -> bool {
        const STUDS: i64 = brickstead_common::lattice::SECTION_SIZE as i64 / STUD;
        let Some(f) = self.frame.filter(|_| self.over != Over::All) else {
            return true;
        };
        let (i, j) = (x + self.corner.0, z + self.corner.1);
        let (p, q) = (f.place(i, j), f.place(i + w - 1, j + d - 1));
        // (Not equally far in each course, or they'd not bond.)
        let most = if self.over == Over::None {
            0
        } else {
            1 + turn as i64
        };
        let far = |a: i64, b: i64| a.max(b) - (a.min(b) | (STUDS - 1)) > most;
        let (far_x, far_z) = match f.turn % 2 {
            0 => (far(p.0, q.0), far(p.1, q.1)),
            _ => (far(p.1, q.1), far(p.0, q.0)),
        };
        if self.over == Over::None {
            return !far_x && !far_z;
        }
        let on_x = || (z..z + d).all(|j| m.has(x - 1, j) && m.has(x + w, j));
        let on_z = || (x..x + w).all(|i| m.has(i, z - 1) && m.has(i, z + d));
        (!far_x || on_x()) && (!far_z || on_z())
    }

    /// Lay a layer at `y` over what's free of `m`, in the colours `of` says
    /// (or not at all). `turn` it from layer to layer, so that they bond.
    pub fn lay(
        &mut self,
        m: &Mask,
        y: i64,
        (kind, turn): (Of, bool),
        of: impl Fn(i64, i64) -> Option<Colour>,
    ) {
        let h = if kind == Of::Brick { COURSE } else { PLATE };
        let mut open: Vec<Option<Colour>> = (0..m.w * m.d)
            .map(|k| (m.x + k % m.w, m.z + k / m.w))
            .map(|(x, z)| {
                let there = m.has(x, z) && self.free((x, z), (y, y + h));
                there.then(|| of(x, z)).flatten()
            })
            .collect();
        let sizes = self.sizes.clone();
        let sizes = &sizes.0[kind as usize];
        for j in 0..m.d {
            for i in 0..m.w {
                let Some(c) = open[(j * m.w + i) as usize] else {
                    continue;
                };
                let same =
                    |a: i64, b: i64| a < m.w && b < m.d && open[(b * m.w + a) as usize] == Some(c);
                // How far it goes on both ways; a long wall's joints are
                // half a brick on in every other course.
                let run = |on: &dyn Fn(i64) -> bool, from: i64| {
                    let n = (1..9).take_while(|&k| on(k)).count() as i64 + 1;
                    let to_joint = 8 - (from + 4 * turn as i64).rem_euclid(8);
                    if n > 8 { to_joint } else { n }
                };
                let rx = run(&|k| same(i + k, j), m.x + i);
                let rz = run(&|k| same(i, j + k), m.z + j);
                let fits = |w: i64, d: i64| {
                    w <= rx && d <= rz && (1..d).all(|b| (1..w).all(|a| same(i + a, j + b)))
                };
                let (w, d, shape) = sizes
                    .iter()
                    .flat_map(|&(a, b, s)| {
                        let (long, wide) = ((b, a, s), (a, b, s));
                        if turn { [wide, long] } else { [long, wide] }
                    })
                    .find(|&(w, d, _)| {
                        fits(w, d) && self.may_cross(m, (m.x + i, m.z + j), (w, d), turn)
                    })
                    .expect("one by one fits");
                for b in j..j + d {
                    for a in i..i + w {
                        open[(b * m.w + a) as usize] = None;
                    }
                }
                let (x, z) = (m.x + i, m.z + j);
                let c = match self.speckle {
                    Some((stone, other)) if c == stone => {
                        let h = crate::noise::hash2(y as u64, x, z);
                        if h.is_multiple_of(13) { other } else { c }
                    }
                    _ => c,
                };
                let o = Orientation::yaw((w > d) as u8);
                self.place(shape, (x, y, z), o, c);
            }
        }
    }

    /// `n` courses of bricks over `m` from `y` on; returns where they end.
    pub fn courses(&mut self, m: &Mask, y: i64, n: i64, c: Colour) -> i64 {
        for k in 0..n {
            let y = y + k * COURSE;
            self.lay(m, y, (Of::Brick, (y / COURSE) % 2 == 1), |_, _| Some(c));
        }
        y + n * COURSE
    }

    /// A floor a course thick over `m`, at `y`: strips one way, strips the
    /// other way over their joints, and what's seen of it, in the colours
    /// `top` says.
    pub fn floor(&mut self, m: &Mask, y: i64, under: Colour, top: impl Fn(i64, i64) -> Colour) {
        self.strips(m, y, true, under);
        self.strips(m, y + PLATE, false, under);
        self.lay(m, y + 2 * PLATE, (Of::Plate, false), |x, z| Some(top(x, z)));
    }

    /// A layer of plates in strips two studs wide, cut every eight: their
    /// sides are at odd studs and their cuts at even ones, so those of the
    /// layer over them, going the other way, lie across both. Where the edge
    /// isn't straight they're a stud wide, so none is left by itself.
    fn strips(&mut self, m: &Mask, y: i64, along_x: bool, c: Colour) {
        let (long, wide) = if along_x { (m.w, m.d) } else { (m.d, m.w) };
        let place = |k: i64, i: i64| {
            let (a, b) = if along_x { (k, i) } else { (i, k) };
            (m.x + a, m.z + b)
        };
        for i in (-1..wide).step_by(2) {
            for from in (0..long).step_by(8) {
                let to = (from + 8).min(long);
                let row = |works: &Self, i: i64| -> Vec<bool> {
                    let open = |k| {
                        let (x, z) = place(k, i);
                        m.has(x, z) && works.free((x, z), (y, y + PLATE))
                    };
                    (from..to).map(open).collect()
                };
                let rows = [row(self, i), row(self, i + 1)];
                if rows[0] == rows[1] {
                    self.strip(&rows[0], y, &|k| place(from + k, i), 2, along_x, c);
                } else {
                    for (n, r) in rows.iter().enumerate() {
                        self.strip(r, y, &|k| place(from + k, i + n as i64), 1, along_x, c);
                    }
                }
            }
        }
    }

    /// Plates `wide` studs wide over the `open` of up to eight studs in a
    /// row, no single one where there are more.
    fn strip(
        &mut self,
        open: &[bool],
        y: i64,
        at: &dyn Fn(i64) -> (i64, i64),
        wide: i64,
        along_x: bool,
        c: Colour,
    ) {
        let mut k = 0;
        while k < open.len() {
            let n = open[k..].iter().take_while(|&&o| o).count();
            let long = match n {
                0 => {
                    k += 1;
                    continue;
                }
                5 => 3,
                7 => 4,
                n => n,
            };
            let (a, b) = (wide.min(long as i64), wide.max(long as i64));
            let sizes = self.sizes.clone();
            let size = sizes.0[Of::Plate as usize]
                .iter()
                .find(|s| (s.0, s.1) == (a, b));
            let shape = size.expect("a plate that long").2;
            // (They come long along z.)
            let turned = along_x == (long as i64 >= wide) && a != b;
            let (x, z) = at(k as i64);
            self.place(shape, (x, y, z), Orientation::yaw(turned as u8), c);
            k += long;
        }
    }

    /// Build with what's made for the world: `f` works in units from this
    /// place's corner.
    pub fn with(&mut self, f: impl FnOnce(&mut Build)) {
        let mut b = Build::new(self.b.s);
        f(&mut b);
        for (p, shape, o, c) in b.out {
            let at = (p.x.div_euclid(STUD), p.y, p.z.div_euclid(STUD));
            let _done = self.place(shape, at, o, c);
            #[cfg(test)]
            if !_done && self.stands.is_none() {
                self.refused.push((READY.into(), at));
            }
        }
    }

    /// Put what's been built on another place here, turned as `f` says and
    /// `y` up.
    pub fn adopt(&mut self, mut other: Works, f: crate::harbour::Frame, y: i64) {
        f.turn(&mut other.b);
        #[cfg(test)]
        self.refused.append(&mut other.refused);
        let (from, all) = (self.b.out.len(), other.b.out.len());
        self.with(|b| {
            b.out = other.b.out;
            b.out.iter_mut().for_each(|p| p.0.y += y);
        });
        // (No chimney without the bit of roof under it that had no room.)
        if self.stands.is_none() && self.b.out.len() < from + all {
            self.settle(from, y);
        }
    }

    /// Take away what holds on to nothing of the pieces from the `from`th
    /// on, by themselves: they stand on the ground, or on what's `up`.
    pub fn settle(&mut self, from: usize, up: i64) {
        let held = self.held(from, up);
        let mut k = 0;
        self.b.out.retain(|_| {
            k += 1;
            k <= from || held[k - 1 - from]
        });
    }

    /// Whether nothing's loose.
    pub fn holds(&self) -> bool {
        self.held(0, 0).into_iter().all(|h| h)
    }

    /// Which pieces from the `from`th on are held: bricks rest on those
    /// under them and hang from those over them, down to the ground or what's at `base`.
    fn held(&self, from: usize, base: i64) -> Vec<bool> {
        let boxes: Vec<_> = (self.b.out[from..].iter())
            .map(|&(p, shape, o, _)| {
                let size = self.b.s.size(shape, o).as_i64vec3();
                (p, p + size)
            })
            .collect();
        // Which piece starts and which ends over each cell at each height.
        let mut ends: std::collections::HashMap<(i64, i64, i64), [Option<u32>; 2]> =
            Default::default();
        let cells = |k: usize| {
            let (lo, hi) = boxes[k];
            (lo.z..hi.z)
                .step_by(STUD as usize)
                .flat_map(move |z| (lo.x..hi.x).step_by(STUD as usize).map(move |x| (x, z)))
        };
        for (k, (lo, hi)) in boxes.iter().enumerate() {
            for (x, z) in cells(k) {
                ends.entry((x, lo.y, z)).or_default()[0] = Some(k as u32);
                ends.entry((x, hi.y, z)).or_default()[1] = Some(k as u32);
            }
        }
        let grounded = |k: usize| {
            let p = boxes[k].0;
            let up = self.raised.as_ref();
            let up = up.filter(|r| r.0.has(p.x.div_euclid(STUD), p.z.div_euclid(STUD)));
            // (What it stands on may have had no room there.)
            let on = |(x, z): (i64, i64)| {
                !self.free(
                    (x.div_euclid(STUD), z.div_euclid(STUD)),
                    (base - PLATE, base),
                )
            };
            p.y == 0
                || up.is_some_and(|r| p.y == r.1)
                || p.y == base && base > 0 && cells(k).any(on)
        };
        let mut held: Vec<bool> = (0..boxes.len()).map(grounded).collect();
        let mut next: Vec<usize> = (0..held.len()).filter(|&k| held[k]).collect();
        while let Some(k) = next.pop() {
            for (x, z) in cells(k) {
                for (y, side) in [(boxes[k].1.y, 0), (boxes[k].0.y, 1)] {
                    let by = ends.get(&(x, y, z)).and_then(|e| e[side]);
                    if let Some(n) = by.map(|n| n as usize)
                        && !held[n]
                    {
                        held[n] = true;
                        next.push(n);
                    }
                }
            }
        }
        held
    }
}
