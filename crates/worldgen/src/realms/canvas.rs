//! A grid of small cells to paint a section of a realm on, and laying what's
//! painted as bricks.

use super::*;
use crate::features::Piece;

/// Cells of a section, a stud across and a plate high.
pub(super) const N: i64 = SIZE / STUD;
const H: i64 = SIZE / PLATE;

/// On a cell's colour: it's built, not part of the ground.
const BUILT: u16 = 1 << 15;
/// And: it's laid in tiles, without studs.
const SMOOTH: u16 = 1 << 14;
/// The sizes of tiles, the largest first.
const TILES: [(i64, i64); 7] = [(4, 4), (2, 4), (4, 2), (2, 2), (1, 2), (2, 1), (1, 1)];

/// What's drawn of a section.
pub(super) struct Canvas {
    pub(super) origin: I64Vec3,
    /// Colour + 1, or 0: by x, then z, then y.
    pub(super) cells: Vec<u16>,
    /// The cells that something of its own pieces is in, if there's any:
    /// nothing's drawn there.
    blocked: Vec<bool>,
    water: Water,
    /// Whether some of it's built (`BUILT`).
    any_built: bool,
    /// The layers with something `SMOOTH` in them, a bit each.
    smooth: [u64; (H as usize).div_ceil(64)],
    /// Special pieces to stand in it where there's room: which, its corner
    /// (units), and its colour.
    pub(super) loose: Vec<(&'static str, I64Vec3, Colour)>,
    /// Pieces set in it where they are, whatever's round them.
    set: Vec<SectionBrick>,
    /// The height of the foot of what's being drawn, and its columns (in
    /// studs) and their colours there.
    pub(super) foot: Option<f64>,
    feet: Vec<(i64, i64, Colour)>,
}

impl Canvas {
    pub(super) fn new(origin: I64Vec3) -> Self {
        Self {
            origin,
            cells: vec![0; (N * N * H) as usize],
            blocked: Vec::new(),
            water: Water::default(),
            any_built: false,
            smooth: Default::default(),
            loose: Vec::new(),
            set: Vec::new(),
            foot: None,
            feet: Vec::new(),
        }
    }

    fn at(x: i64, y: i64, z: i64) -> usize {
        ((y * N + z) * N + x) as usize
    }

    /// Fill the column of cells at world stud (x, z) between heights `lo`
    /// and `hi` (units, to the nearest plate), coloured by plate height.
    pub(super) fn column(
        &mut self,
        x: i64,
        z: i64,
        lo: i64,
        hi: i64,
        colour: impl Fn(i64) -> Colour,
    ) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        for k in plate(lo)..plate(hi) {
            let at = Self::at(i, k, j);
            if !self.is_blocked(at) {
                self.cells[at] = colour(self.origin.y + k * PLATE).0 + 1;
            }
        }
    }

    fn is_blocked(&self, at: usize) -> bool {
        !self.blocked.is_empty() && self.blocked[at]
    }

    /// Whether all from `lo` to `hi` is there, and no piece's.
    pub(super) fn is_whole(&self, lo: I64Vec3, hi: I64Vec3) -> bool {
        let unit = I64Vec3::new(STUD, PLATE, STUD);
        let (a, b) = ((lo - self.origin) / unit, (hi - self.origin) / unit);
        let mut all = (a.y..b.y)
            .flat_map(|y| (a.z..b.z).map(move |z| (y, z)))
            .flat_map(|(y, z)| (a.x..b.x).map(move |x| Self::at(x, y, z)));
        all.all(|at| self.cells[at] != 0 && !self.is_blocked(at))
    }

    /// Keep the cells a piece from `lo` to `hi` is in clear.
    pub(super) fn block(&mut self, lo: I64Vec3, hi: I64Vec3) {
        if self.blocked.is_empty() {
            self.blocked = vec![false; self.cells.len()];
        }
        let unit = I64Vec3::new(STUD, PLATE, STUD);
        let a = (lo - self.origin).div_euclid(unit).max(I64Vec3::ZERO);
        let b = (hi - self.origin + unit - 1).div_euclid(unit);
        let b = b.min(I64Vec3::new(N, H, N));
        for (y, z) in (a.y..b.y).flat_map(|y| (a.z..b.z).map(move |z| (y, z))) {
            for x in a.x..b.x {
                self.blocked[Self::at(x, y, z)] = true;
            }
        }
    }

    /// Set a piece in it with the corner of its (turned) box at `p.0`, in
    /// place of what's drawn there. One that reaches out of a section is that
    /// one's which its corner is in, and has to be set in the others as well,
    /// for them to leave its room.
    pub(super) fn set(&mut self, wg: &WorldGen, p: Piece) {
        let (at, shape, orient, colour) = p;
        let end = at + wg.structures.size(shape, orient).as_i64vec3();
        let lo = at - self.origin;
        if (end - self.origin).min_element() <= 0 || lo.max_element() >= SIZE {
            return;
        }
        self.block(at, end);
        let unit = I64Vec3::new(STUD, PLATE, STUD);
        let a = lo.div_euclid(unit).max(I64Vec3::ZERO);
        let b = (end - self.origin + unit - 1).div_euclid(unit);
        let b = b.min(I64Vec3::new(N, H, N));
        for (y, z) in (a.y..b.y).flat_map(|y| (a.z..b.z).map(move |z| (y, z))) {
            self.cells[Self::at(a.x, y, z)..=Self::at(b.x - 1, y, z)].fill(0);
        }
        if lo.min_element() >= 0 {
            self.set.push(SectionBrick {
                kind: BrickKind { shape, colour },
                pos: LocalPos::new(lo.as_ivec3()),
                orient,
                flags: BrickFlags::NATURAL,
                state: 0,
            });
        }
    }

    /// Set a piece in place of what's in its own `spans`: columns (x and z in
    /// studs), and from how low to how high. What's round it stays, however far
    /// its box reaches. If that's out of this section, as with [`Canvas::set`].
    pub(super) fn set_hollow(&mut self, p: &Piece, spans: &[(i64, i64, i64, i64)]) {
        let &(at, shape, orient, colour) = p;
        for &(x, z, lo, hi) in spans {
            self.clear(x, z, lo, hi);
            let corner = |x: i64, y: i64, z: i64| I64Vec3::new(x * STUD, y, z * STUD);
            self.block(corner(x, lo, z), corner(x + 1, hi, z + 1));
        }
        let lo = at - self.origin;
        if lo.min_element() >= 0 && lo.max_element() < SIZE {
            self.set.push(SectionBrick {
                kind: BrickKind { shape, colour },
                pos: LocalPos::new(lo.as_ivec3()),
                orient,
                flags: BrickFlags::NATURAL,
                state: 0,
            });
        }
    }

    /// Mark what's in column (x, z) from `lo` to `hi` as built: it falls when
    /// what holds it goes.
    pub(super) fn built(&mut self, x: i64, z: i64, lo: i64, hi: i64) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        for k in plate(lo)..plate(hi) {
            let cell = &mut self.cells[Self::at(i, k, j)];
            if *cell != 0 {
                self.any_built = true;
                *cell |= BUILT;
            }
        }
    }

    /// Lay the plate at height `y` of column (x, z) as a tile, if there's
    /// anything there.
    pub(super) fn smooth(&mut self, x: i64, z: i64, y: i64) {
        let at = I64Vec3::new(x * STUD, y, z * STUD) - self.origin;
        if at.min_element() < 0 || at.max_element() >= SIZE {
            return;
        }
        let k = at.y / PLATE;
        let cell = &mut self.cells[Self::at(at.x / STUD, k, at.z / STUD)];
        if *cell != 0 {
            *cell |= SMOOTH;
            self.smooth[k as usize / 64] |= 1 << (k % 64);
        }
    }

    /// Lay the tiles, and leave the rest.
    fn lay_tiles(&mut self, wg: &WorldGen, reg: &ShapeRegistry, out: &mut Section) {
        for y in 0..H {
            if self.smooth[y as usize / 64] >> (y % 64) & 1 == 0 {
                continue;
            }
            let row = &mut self.cells[(y * N * N) as usize..][..(N * N) as usize];
            let tiles: Vec<u16> = (row.iter())
                .map(|&c| if c & SMOOTH != 0 { c } else { 0 })
                .collect();
            tile(&tiles, y % 2 == 1, &TILES, |x, z, sx, sz, c| {
                let name = format!("tile_{}x{}", sx.min(sz), sx.max(sz));
                let at = I64Vec3::new(x * STUD, y * PLATE, z * STUD);
                let piece = SectionBrick {
                    kind: BrickKind {
                        shape: wg.structures.get(&name),
                        colour: Colour((c & !SMOOTH) - 1),
                    },
                    pos: LocalPos::new(at.as_ivec3()),
                    orient: Orientation::yaw((sx > sz) as u8),
                    flags: BrickFlags::NATURAL,
                    state: 0,
                };
                out.insert(reg, piece);
            });
            for c in row.iter_mut().filter(|c| **c & SMOOTH != 0) {
                *c = 0;
            }
        }
    }

    /// Whether there's nothing in a cell of the section.
    pub(super) fn free(&self, x: i64, y: i64, z: i64) -> bool {
        let at = Self::at(x, y, z);
        self.cells[at] == 0 && !self.is_blocked(at)
    }

    /// Empty the column of cells at world stud (x, z) between two heights.
    pub(super) fn clear(&mut self, x: i64, z: i64, lo: i64, hi: i64) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        for k in plate(lo)..plate(hi) {
            self.cells[Self::at(i, k, j)] = 0;
        }
    }

    /// Take whatever's poured out of the column at world stud (x, z).
    pub(super) fn dry(&mut self, x: i64, z: i64) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if (0..N).contains(&i) && (0..N).contains(&j) {
            self.water.set(i as usize, j as usize, Vec::new());
        }
    }

    /// Take what's poured out of column (x, z) between two heights. (It's in
    /// spans of a plate each, as poured.)
    pub(super) fn dry_between(&mut self, x: i64, z: i64, lo: i64, hi: i64) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let of = |y: i64| (y - self.origin.y) * Q;
        let (lo, hi) = (of(lo), of(hi));
        let mut spans = self.water.column(i as usize, j as usize).to_vec();
        spans.retain(|s| (s.hi as i64) <= lo || (s.lo as i64) >= hi);
        self.water.set(i as usize, j as usize, spans);
    }

    /// Fill what of column (x, z) from `lo` to `hi` is empty with `fluid`.
    pub(super) fn pour(&mut self, x: i64, z: i64, lo: i64, hi: i64, fluid: Fluid) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        let mut spans = self.water.column(i as usize, j as usize).to_vec();
        for k in plate(lo)..plate(hi) {
            if self.cells[Self::at(i, k, j)] == 0 {
                spans.push(Span {
                    lo: (k * PLATE * Q) as u16,
                    hi: ((k + 1) * PLATE * Q) as u16,
                    natural: true,
                    fluid,
                });
            }
        }
        self.water.set(i as usize, j as usize, spans);
    }

    /// Fill the cells whose middles (units) `f` gives a colour, of those
    /// within a box.
    pub(super) fn draw(&mut self, lo: DVec3, hi: DVec3, f: impl Fn(DVec3) -> Option<Colour>) {
        let o = self.origin.as_dvec3();
        let cell = DVec3::new(STUD as f64, PLATE as f64, STUD as f64);
        let size = I64Vec3::new(N, H, N);
        let a = ((lo - o) / cell).floor().as_i64vec3().max(I64Vec3::ZERO);
        let b = ((hi - o) / cell).ceil().as_i64vec3().min(size);
        if let Some(y) = self
            .foot
            .map(|y| y + 2.0)
            .filter(|y| (lo.y..hi.y).contains(y))
        {
            for z in a.z..b.z {
                for x in a.x..b.x {
                    let p = o + (I64Vec3::new(x, 0, z).as_dvec3() + 0.5) * cell;
                    if let Some(c) = f(p.with_y(y)) {
                        let (i, j) = (self.origin.x / STUD, self.origin.z / STUD);
                        self.feet.push((x + i, z + j, c));
                    }
                }
            }
        }
        for y in a.y..b.y {
            for z in a.z..b.z {
                for x in a.x..b.x {
                    let p = o + (I64Vec3::new(x, y, z).as_dvec3() + 0.5) * cell;
                    if self.is_blocked(Self::at(x, y, z)) {
                        continue;
                    }
                    if let Some(c) = f(p) {
                        self.cells[Self::at(x, y, z)] = c.0 + 1;
                    }
                }
            }
        }
    }

    /// Draw a feature, and under its foot down to the ground where that
    /// falls away: `tops(x, z)` are its heights at a point.
    pub(super) fn stand<T: IntoIterator<Item = i64>>(
        &mut self,
        f: &Feature,
        tops: impl Fn(i64, i64) -> T,
    ) {
        self.foot = Some(f.at.y);
        f.draw(self);
        self.foot = None;
        let y = f.at.y as i64;
        for (x, z, c) in std::mem::take(&mut self.feet) {
            if let Some(from) = footing(tops(x * STUD + STUD / 2, z * STUD + STUD / 2), y) {
                self.column(x, z, from, y, |_| c);
            }
        }
    }

    /// Take fluid out from where something's since been drawn over it.
    fn drain(&mut self) {
        for j in 0..N {
            for i in 0..N {
                let spans = self.water.column(i as usize, j as usize);
                let step = PLATE * Q;
                let filled = |k: i64| self.cells[Self::at(i, k, j)] != 0;
                let plates = |s: &Span| s.lo as i64 / step..(s.hi as i64 + step - 1) / step;
                if !spans.iter().any(|s| plates(s).any(filled)) {
                    continue;
                }
                let left = (spans.iter())
                    .flat_map(|s| {
                        plates(s).filter(|&k| !filled(k)).map(|k| Span {
                            lo: s.lo.max((k * step) as u16),
                            hi: s.hi.min(((k + 1) * step) as u16),
                            ..*s
                        })
                    })
                    .collect();
                self.water.set(i as usize, j as usize, left);
            }
        }
    }

    /// The loose pieces that lie wholly in this section, on something, with
    /// nothing in their way.
    fn standing(&self, wg: &WorldGen) -> Vec<SectionBrick> {
        let mut taken: Vec<(I64Vec3, I64Vec3)> = Vec::new();
        let mut out = Vec::new();
        for &(name, at, colour) in &self.loose {
            let shape = wg.structures.get(name);
            let unit = I64Vec3::new(STUD, PLATE, STUD);
            let size = wg.structures.size(shape, Orientation::yaw(0)).as_i64vec3();
            let lo = at - self.origin;
            let hi = lo + size;
            if lo.min_element() < 0 || hi.max_element() > SIZE {
                continue;
            }
            let (a, b) = (lo / unit, (hi + unit - 1) / unit);
            let filled = |y: i64| {
                (a.z..b.z)
                    .flat_map(|z| (a.x..b.x).map(move |x| (x, z)))
                    .filter(|&(x, z)| self.cells[Self::at(x, y, z)] != 0)
                    .count() as i64
            };
            // (At the section's bottom what's under it can't be seen, but a
            // stud's own column is ground.)
            let studs = (b.x - a.x) * (b.z - a.z);
            let on = if a.y == 0 {
                studs == 1
            } else {
                filled(a.y - 1) == studs
            };
            let clash = |&(p, q): &(I64Vec3, I64Vec3)| lo.cmplt(q).all() && hi.cmpgt(p).all();
            let in_way = |y: i64| {
                filled(y) > 0
                    || (a.z..b.z).any(|z| (a.x..b.x).any(|x| self.is_blocked(Self::at(x, y, z))))
            };
            if !on || (a.y..b.y).any(in_way) || taken.iter().any(clash) {
                continue;
            }
            taken.push((lo, hi));
            out.push(SectionBrick {
                kind: BrickKind { shape, colour },
                pos: LocalPos::new(lo.as_ivec3()),
                orient: Orientation::yaw(0),
                flags: BrickFlags::NATURAL,
                state: 0,
            });
        }
        out
    }

    /// Lay it in bricks.
    pub(super) fn build(mut self, wg: &WorldGen, reg: &ShapeRegistry) -> Section {
        self.drain();
        let mut out = Section::new();
        for piece in self.standing(wg) {
            out.insert(reg, piece);
        }
        for piece in std::mem::take(&mut self.set) {
            out.insert(reg, piece);
        }
        self.lay_tiles(wg, reg, &mut out);
        let any_built = self.any_built;
        let mut laid = Vec::new();
        let mut lay = |x: i64, y: i64, z: i64, sx: i64, sz: i64, brick: bool, c: u16| {
            let shape = if (sx.min(sz), sx.max(sz)) == (4, 8) {
                wg.big[0].shape
            } else {
                wg.pieces.get(sx, sz, brick).0
            };
            let built = c & BUILT != 0;
            let piece = SectionBrick {
                kind: BrickKind {
                    shape,
                    colour: Colour((c & !BUILT) - 1),
                },
                pos: LocalPos::new(IVec3::new(
                    (x * STUD) as i32,
                    (y * PLATE) as i32,
                    (z * STUD) as i32,
                )),
                orient: Orientation::yaw((sx > sz) as u8),
                flags: if built {
                    BrickFlags::default()
                } else {
                    BrickFlags::NATURAL
                },
                state: 0,
            };
            if any_built {
                laid.push((piece, [x, y, z, sx, if brick { 3 } else { 1 }, sz]));
            } else {
                out.insert(reg, piece);
            }
        };
        let layer = (N * N) as usize;
        let mut whole = vec![0u16; layer];
        let mut y = 0;
        while y < H {
            let from = (y * N * N) as usize;
            // Whole courses in bricks, the rest plate by plate.
            if y + 3 <= H {
                let (below, rest) = self.cells[from..].split_at_mut(layer);
                let (mid, rest) = rest.split_at_mut(layer);
                let rows = below.iter_mut().zip(mid).zip(&mut rest[..layer]);
                for (w, ((a, b), c)) in whole.iter_mut().zip(rows) {
                    // (All ones where it's a whole brick's.)
                    let same = ((*a == *b && *b == *c) as u16).wrapping_neg();
                    *w = *a & same;
                    *a &= !same;
                    *b &= !same;
                    *c &= !same;
                }
                let turned = (y / 3) % 2 == 1;
                tile(&whole, turned, &BRICKS, |x, z, sx, sz, c| {
                    lay(x, y, z, sx, sz, true, c)
                });
            }
            for l in y..(y + 3).min(H) {
                let row = &self.cells[(l * N * N) as usize..][..layer];
                tile(row, l % 2 == 1, PIECES, |x, z, sx, sz, c| {
                    lay(x, l, z, sx, sz, false, c)
                });
            }
            y += 3;
        }
        hold(&mut laid);
        for (piece, _) in laid {
            out.insert(reg, piece);
        }
        out.put_water(self.water);
        out
    }
}

/// Pieces hold on to what's over and under them, never to what's beside them,
/// so a corner of a dome or a floor can come out on its own. Those are made
/// part of the ground, that holds itself. (What goes on over or under the
/// section is likely held there, but for a few pieces nobody knows.)
fn hold(laid: &mut [(SectionBrick, [i64; 6])]) {
    let at = |x: i64, y: i64, z: i64| ((y * N + z) * N + x) as usize;
    // Which piece each cell is of, counted from 1.
    let mut of = vec![
        0u32;
        if laid.is_empty() {
            0
        } else {
            (N * N * H) as usize
        }
    ];
    // How well each group is held: enough of it on the section's top or
    // bottom is as good as ground.
    const ENOUGH: u32 = 40;
    let mut held = vec![0u32; laid.len() + 1];
    for (k, (piece, [x, y, z, sx, sy, sz])) in laid.iter().enumerate() {
        held[k + 1] = if piece.flags.contains(BrickFlags::NATURAL) {
            ENOUGH
        } else {
            (*y == 0 || y + sy == H) as u32
        };
        for l in *y..y + sy {
            for j in *z..z + sz {
                of[at(*x, l, j)..][..*sx as usize].fill(k as u32 + 1);
            }
        }
    }
    let mut root: Vec<u32> = (0..held.len() as u32).collect();
    fn top(root: &mut [u32], mut k: u32) -> u32 {
        while root[k as usize] != k {
            root[k as usize] = root[root[k as usize] as usize];
            k = root[k as usize];
        }
        k
    }
    for (k, &(_, [x, y, z, sx, sy, sz])) in laid.iter().enumerate() {
        if y + sy >= H {
            continue;
        }
        for (i, j) in (0..sz).flat_map(|j| (0..sx).map(move |i| (i, j))) {
            let over = of[at(x + i, y + sy, z + j)];
            if over == 0 {
                continue;
            }
            let (a, b) = (top(&mut root, k as u32 + 1), top(&mut root, over));
            if a != b {
                root[b as usize] = a;
                held[a as usize] += held[b as usize];
            }
        }
    }
    for (k, (piece, _)) in laid.iter_mut().enumerate() {
        let group = top(&mut root, k as u32 + 1);
        if held[group as usize] < ENOUGH {
            piece.flags = BrickFlags::NATURAL;
        }
    }
}

/// The sizes of bricks, the largest first.
const BRICKS: [(i64, i64); PIECES.len() + 1] = {
    let mut all = [(4, 8); PIECES.len() + 1];
    let mut k = 0;
    while k < PIECES.len() {
        all[k + 1] = PIECES[k];
        k += 1;
    }
    all
};

/// Cover the coloured cells of a layer with pieces of one colour each.
/// (By rows of bits, a cell each: looking at every cell for every size of
/// piece would be most of the work of making a section.)
fn tile(
    cells: &[u16],
    turned: bool,
    sizes: &[(i64, i64)],
    mut f: impl FnMut(i64, i64, i64, i64, u16),
) {
    const _: () = assert!(N == 64, "a row is as many bits");
    const ROWS: usize = N as usize;
    if cells.iter().fold(0, |a, &c| a | c) == 0 {
        return;
    }
    // Which cells are to be covered, which are the same as the next along
    // the row, and which as that in the row after.
    let (mut full, mut along, mut down) = ([0u64; ROWS], [0u64; ROWS], [0u64; ROWS]);
    let bits = |row: &[u16], f: &dyn Fn(usize, u16) -> bool| {
        (row.iter().enumerate()).fold(0u64, |m, (i, &c)| m | (f(i, c) as u64) << i)
    };
    for (z, row) in cells.as_chunks::<ROWS>().0.iter().enumerate() {
        full[z] = bits(row, &|_, c| c != 0);
        if full[z] == 0 {
            continue;
        }
        along[z] = bits(&row[..ROWS - 1], &|i, c| c == row[i + 1]);
        if let Some(next) = cells.get((z + 1) * ROWS..(z + 2) * ROWS) {
            down[z] = bits(row, &|i, c| c == next[i]);
        }
    }
    let mut left: u32 = full.iter().map(|m| m.count_ones()).sum();
    // The bits that `n` set ones start at.
    let runs = |m: u64, n: i64| (1..n).fold(m, |r, k| r & m >> k);
    for &(a, b) in sizes {
        if left == 0 {
            return;
        }
        let (sx, sz) = if turned { (b, a) } else { (a, b) };
        // Set off from the course under it (and what that leaves at the
        // start of the row after).
        let off = if turned { sx / 2 } else { 0 };
        let step = |s: i64| if s >= 4 { 2 } else { 1 };
        let mut z = 0;
        while z + sz <= N {
            // Where one fits: all to be covered, and all the same.
            let mut fits = u64::MAX;
            for j in z as usize..(z + sz) as usize {
                fits &= runs(full[j], sx);
                if sx > 1 {
                    fits &= runs(along[j], sx - 1);
                }
                if j + 1 < (z + sz) as usize {
                    fits &= down[j];
                }
            }
            for start in [off, 0] {
                let mut x = start;
                while fits != 0 && x + sx <= N {
                    let every = if step(sx) == 2 {
                        0x5555_5555_5555_5555
                    } else {
                        u64::MAX
                    };
                    let next = fits & every << x;
                    if next == 0 {
                        break;
                    }
                    x = next.trailing_zeros() as i64;
                    let taken = ((1u128 << sx) - 1) as u64;
                    for row in &mut full[z as usize..(z + sz) as usize] {
                        *row &= !(taken << x);
                    }
                    // (None may start here now, nor reach in from before.)
                    let near = (x - sx + 1).max(0);
                    fits &= !((((1u128 << (x + sx - near)) - 1) as u64) << near);
                    left -= (sx * sz) as u32;
                    f(x, z, sx, sz, cells[(z * N + x) as usize]);
                    x += sx;
                }
                if off == 0 {
                    break;
                }
            }
            z += step(sz);
        }
    }
}

// ---------------------------------------------------------------------------
// The sky.
