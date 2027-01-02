//! One side of one plane: the faces on it, less what hides them, merged
//! into rectangles.
//!
//! This is most of what meshing costs, so the planes are looked up in a
//! table and their cuts put in order by a bit for each: hashed and sorted, a
//! section of ground took 9.7 ms, and so 5.6 (`terrain::tests::job_costs`).

use brickstead_common::colour::is_fluid;
use brickstead_common::lattice::{UNITS_PER_STUD, UnitBox};
use brickstead_common::shape::Colour;
use brickstead_worldgen::swell;

use super::{Quad, SectionMesh, Stud, pack_pos};

#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub u0: i32,
    pub v0: i32,
    pub u1: i32,
    pub v1: i32,
}

pub(super) struct Emitter {
    pub rect: Rect,
    pub colour: u16,
    /// This is the brick's own bottom face, and its box's height (units)
    /// above it.
    pub under: Option<i32>,
    /// Which axis its grain runs along, as in [`Quad`].
    pub grain: u8,
    /// A fluid's: what its quad's upper bits say, besides a top's
    /// (`water_faces`). Only faces with the same merge. Or when rock was still
    /// lava (`cooling.rs`).
    pub fluid: u16,
}

/// Faces on one side of one plane: those to draw, the opposite faces
/// that hide them, studs standing on them as (u, v, colour), and faces
/// that only carry studs (of shapes drawn by their own faces).
#[derive(Default)]
pub(super) struct Side {
    pub emit: Vec<Emitter>,
    pub hide: Vec<Rect>,
    /// Where there's a pane of glass against it that it shows through.
    pub glazed: Vec<Rect>,
    pub studs: Vec<(i32, i32, u32)>,
    pub carry: Vec<Rect>,
    /// How many of `emit`, its last, nothing hides.
    pub over: usize,
}

/// The sides of all planes with faces to draw on them.
#[derive(Default)]
pub(super) struct Planes {
    /// Where each is in `sides`, counted from 1, by face and then plane
    /// (0: nowhere). Every box of every brick about looks for its six here.
    slots: Vec<u16>,
    pub sides: Vec<(u8, i32, Side)>,
}

/// How many planes there are each way: a brick reaches at most its own
/// section past the one it's in, and `pack_pos` has room for no more.
const PLANES: i32 = 1024;

impl Planes {
    fn slot(face: u8, plane: i32) -> Option<usize> {
        (0..PLANES)
            .contains(&plane)
            .then(|| (face as i32 * PLANES + plane) as usize)
    }

    /// The side `face` of `plane`, a new one if need be.
    pub fn side(&mut self, face: u8, plane: i32) -> &mut Side {
        if self.slots.is_empty() {
            self.slots = vec![0; 6 * PLANES as usize];
        }
        let slot = Self::slot(face, plane).expect("a brick within reach of its section");
        if self.slots[slot] == 0 {
            self.sides.push((face, plane, Side::default()));
            self.slots[slot] = self.sides.len() as u16;
        }
        &mut self.sides[self.slots[slot] as usize - 1].2
    }

    fn at(&self, face: u8, plane: i32) -> Option<usize> {
        let slot = *self.slots.get(Self::slot(face, plane)?)?;
        (slot != 0).then(|| slot as usize - 1)
    }

    pub fn get(&self, face: u8, plane: i32) -> Option<&Side> {
        self.at(face, plane).map(|i| &self.sides[i].2)
    }

    pub fn get_mut(&mut self, face: u8, plane: i32) -> Option<&mut Side> {
        self.at(face, plane).map(|i| &mut self.sides[i].2)
    }
}

/// Where a plane is cut one way: every edge of the rectangles on it.
struct Cuts {
    /// A bit for each coordinate from `-Self::OUT` on that's cut at.
    marks: [u64; Self::ALL / 64],
    /// Those in order, and of each coordinate that is one which it is.
    at: Vec<i32>,
    rank: Vec<u16>,
}

impl Default for Cuts {
    fn default() -> Self {
        Self {
            marks: [0; Self::ALL / 64],
            at: Vec::new(),
            rank: vec![0; Self::ALL],
        }
    }
}

impl Cuts {
    /// Bricks beside a section start up to a section's width before it, and
    /// those in it end as far after: well within these.
    const OUT: i32 = 1024;
    const ALL: usize = 4096;

    fn clear(&mut self) {
        self.marks.fill(0);
        self.at.clear();
    }

    fn cut(&mut self, at: i32) {
        let k = (at + Self::OUT) as usize;
        self.marks[k / 64] |= 1 << (k % 64);
    }

    /// Put them in order, once all are cut.
    fn settle(&mut self) {
        for (w, &word) in self.marks.iter().enumerate() {
            let mut left = word;
            while left != 0 {
                let k = w * 64 + left.trailing_zeros() as usize;
                self.rank[k] = self.at.len() as u16;
                self.at.push(k as i32 - Self::OUT);
                left &= left - 1;
            }
        }
    }

    /// The cells between two of them.
    fn span(&self, lo: i32, hi: i32) -> std::ops::Range<usize> {
        let rank = |c: i32| self.rank[(c + Self::OUT) as usize] as usize;
        rank(lo)..rank(hi)
    }
}

/// What meshing a side needs room for, kept from one to the next.
#[derive(Default)]
pub(super) struct Scratch {
    us: Cuts,
    vs: Cuts,
    cells: Vec<u32>,
    /// Per cell, the open sides of water's.
    open: Vec<u8>,
    /// What hides something, cut off where there's nothing to hide.
    hide: Vec<Rect>,
}

const EMPTY: u32 = u32::MAX;
/// On a cell's face: it's water with a pane of glass against it.
const BEHIND_GLASS: u32 = 1 << 30;
/// In a wall of water's upper bits: it stands behind glass, so it doesn't
/// fall (`stands` in fluids.wgsl).
const STANDS: u16 = 0x4000;
/// A cell of a face that carries studs but isn't drawn.
const CARRIER: u32 = u32::MAX - 1;

/// Gives a water top quad's upper bits from its corners (`top_bits`).
pub(super) type TopBits<'a> = dyn FnMut([(i32, i32); 4]) -> u32 + 'a;

/// Whether water drops away past an edge of its top (edge bit as a
/// quad's: 1 at u's start, 2 its end, 4 v's start, 8 its end), at
/// coordinate `edge` across it, between `lo` and `hi` along it.
pub(super) type Drops<'a> = dyn Fn(u8, i32, i32, i32) -> bool + 'a;

/// The kinds of fluid on a side: colour, `Emitter::fluid`, and the first
/// face of it, which all its cells are marked with.
type Fluids = Vec<(u16, u16, u32)>;

/// Cut the plane along every edge there is on it, and make room for its
/// cells: along the swell's grid too if `gridded`.
fn cut_up(side: &Side, fluid: bool, gridded: bool, s: &mut Scratch) {
    // All there is to draw or stand on: what's outside that hides nothing.
    let mut all = Rect {
        u0: i32::MAX,
        v0: i32::MAX,
        u1: i32::MIN,
        v1: i32::MIN,
    };
    s.us.clear();
    s.vs.clear();
    for r in side.emit.iter().map(|e| &e.rect).chain(&side.carry) {
        all = Rect {
            u0: all.u0.min(r.u0),
            v0: all.v0.min(r.v0),
            u1: all.u1.max(r.u1),
            v1: all.v1.max(r.v1),
        };
        s.us.cut(r.u0);
        s.us.cut(r.u1);
        s.vs.cut(r.v0);
        s.vs.cut(r.v1);
    }
    s.hide.clear();
    if fluid {
        // (Water's edges are told by what's beside it, too.)
        s.hide.extend(&side.hide);
    } else {
        let cut = side.hide.iter().map(|r| Rect {
            u0: r.u0.max(all.u0),
            v0: r.v0.max(all.v0),
            u1: r.u1.min(all.u1),
            v1: r.v1.min(all.v1),
        });
        s.hide.extend(cut.filter(|r| r.u0 < r.u1 && r.v0 < r.v1));
    }
    for r in s.hide.iter().chain(&side.glazed) {
        s.us.cut(r.u0);
        s.us.cut(r.u1);
        s.vs.cut(r.v0);
        s.vs.cut(r.v1);
    }
    if gridded {
        let cell = swell::CELL as i32;
        let grid = |c: &mut Cuts, lo: i32, hi: i32| {
            for k in lo.div_euclid(cell) + 1..=(hi - 1).div_euclid(cell) {
                c.cut(k * cell);
            }
        };
        let of = |lo: fn(&Rect) -> i32| s.hide.iter().map(lo);
        let u0 = of(|r| r.u0).fold(all.u0, i32::min);
        let v0 = of(|r| r.v0).fold(all.v0, i32::min);
        let u1 = of(|r| r.u1).fold(all.u1, i32::max);
        let v1 = of(|r| r.v1).fold(all.v1, i32::max);
        grid(&mut s.us, u0, u1);
        grid(&mut s.vs, v0, v1);
    }
}

/// What water does at each cell (`Scratch::open`): its sides that meet no
/// more of it (bits as a quad's edges), so the shader can round them off.
/// Kept whole along a quad's edge where it can be: water merges only with
/// cells open the same way there.
fn open_sides(fluids: &[(u16, u16, u32)], drops: Option<&Drops>, s: &mut Scratch) {
    let (nu, nv) = (s.us.at.len() - 1, s.vs.at.len() - 1);
    let fluid_of = |id: u32| fluids.iter().find(|f| f.2 == id).map(|f| f.0);
    s.open.clear();
    s.open.resize(nu * nv, 0);
    let border = brickstead_common::lattice::SECTION_SIZE;
    // `edge`: the coordinate of the edge crossed to get there.
    let wet = |w: u16, iu: isize, iv: isize, edge: i32| -> bool {
        if iu < 0 || iv < 0 || iu >= nu as isize || iv >= nv as isize {
            // Past what's here: open, unless it's the next section.
            return edge <= 0 || edge >= border;
        }
        fluid_of(s.cells[iv as usize * nu + iu as usize]) == Some(w)
    };
    for iv in 0..nv {
        for iu in 0..nu {
            let Some(w) = fluid_of(s.cells[iv * nu + iu]) else {
                continue;
            };
            let (u, v) = (iu as isize, iv as isize);
            let (u0, u1, v0, v1) = (s.us.at[iu], s.us.at[iu + 1], s.vs.at[iv], s.vs.at[iv + 1]);
            // A top rounds over only where its water drops away (at a
            // bank it would bulge the wrong way).
            let falls =
                |bit: u8, edge: i32, lo: i32, hi: i32| drops.is_none_or(|d| d(bit, edge, lo, hi));
            let mut m = 0;
            m |= (!wet(w, u - 1, v, u0) && falls(1, u0, v0, v1)) as u8;
            m |= ((!wet(w, u + 1, v, u1) && falls(2, u1, v0, v1)) as u8) << 1;
            m |= ((!wet(w, u, v - 1, v0) && falls(4, v0, u0, u1)) as u8) << 2;
            m |= ((!wet(w, u, v + 1, v1) && falls(8, v1, u0, u1)) as u8) << 3;
            s.open[iv * nu + iu] = m;
        }
    }
}

/// Mesh one side of one plane. `swell`, for water's top surface, gives
/// what a quad with corners at (section-local u, v) carries in its upper
/// 16 bits (`top_bits`): the surface is cut along the swell's grid.
pub(super) fn mesh_side(
    face: u8,
    plane: i32,
    side: &Side,
    s: &mut Scratch,
    out: &mut SectionMesh,
    mut swell: Option<&mut TopBits>,
    drops: Option<&Drops>,
) {
    if side.emit.is_empty() && side.carry.is_empty() {
        return;
    }
    let fluid = side.emit.iter().any(|e| is_fluid(Colour(e.colour)));
    let cell = swell::CELL as i32;
    // Aether's surface, under it, is cut along it too.
    let aether = brickstead_common::colour::AETHER.0;
    let gridded = swell.is_some() || (face == 3 && side.emit.iter().any(|e| e.colour == aether));
    cut_up(side, fluid, gridded, s);
    let on_grid = |c: i32| gridded && c.rem_euclid(cell) == 0;
    s.us.settle();
    s.vs.settle();
    let (nu, nv) = (s.us.at.len() - 1, s.vs.at.len() - 1);
    s.cells.clear();
    s.cells.resize(nu * nv, EMPTY);

    let fill = |cells: &mut [u32], r: &Rect, with: u32| {
        let across = s.us.span(r.u0, r.u1);
        for iv in s.vs.span(r.v0, r.v1) {
            cells[iv * nu..][across.clone()].fill(with);
        }
    };
    // A fluid is one liquid, not bricks: all of a side's merges into the
    // fewest quads (as if it were all the first one's face).
    let mut fluids: Fluids = Vec::new();
    let hidden = side.emit.len() - side.over;
    let hide = |cells: &mut [u32]| {
        for r in &s.hide {
            fill(cells, r, EMPTY);
        }
    };
    for (i, e) in side.emit.iter().enumerate() {
        if side.over > 0 && i == hidden {
            hide(&mut s.cells);
        }
        let id = if !is_fluid(Colour(e.colour)) {
            i
        } else if let Some(f) = fluids.iter().find(|f| (f.0, f.1) == (e.colour, e.fluid)) {
            f.2 as usize
        } else {
            fluids.push((e.colour, e.fluid, i as u32));
            i
        };
        fill(&mut s.cells, &e.rect, id as u32);
    }
    for r in &side.carry {
        fill(&mut s.cells, r, CARRIER);
    }
    if side.over == 0 {
        hide(&mut s.cells);
    }
    let water = brickstead_common::colour::WATER.0;
    let wet: Vec<u32> = (fluids.iter().filter(|f| f.0 == water).map(|f| f.2)).collect();
    for r in side.glazed.iter().filter(|_| !wet.is_empty()) {
        let across = s.us.span(r.u0, r.u1);
        for iv in s.vs.span(r.v0, r.v1) {
            for c in &mut s.cells[iv * nu..][across.clone()] {
                if wet.contains(c) {
                    *c |= BEHIND_GLASS;
                }
            }
        }
    }
    if !side.glazed.is_empty() {
        fluids.extend(wet.iter().map(|id| (water, STANDS, id | BEHIND_GLASS)));
    }

    let axis = (face / 2) as usize;
    let (ua, va) = ((axis + 1) % 3, (axis + 2) % 3);
    let at = |u: i32, v: i32| {
        let mut p = [0i32; 3];
        p[axis] = plane;
        p[ua] = u;
        p[va] = v;
        pack_pos(p)
    };

    // A stud shows where the face under it does.
    for &(u, v, colour) in &side.studs {
        let iu = s.us.at.partition_point(|&x| x <= u);
        let iv = s.vs.at.partition_point(|&x| x <= v);
        let shown = (1..=nu).contains(&iu)
            && (1..=nv).contains(&iv)
            && s.cells[(iv - 1) * nu + iu - 1] != EMPTY;
        if shown {
            out.studs.push(Stud {
                pos: at(u, v),
                face_colour: face as u32 | colour << 3,
            });
        }
    }

    if fluid {
        open_sides(&fluids, drops, s);
    }
    let fluid_of = |id: u32| fluids.iter().find(|f| f.2 == id).map(|f| f.0);

    // Greedy merge of cells from the same face rectangle.
    for iv in 0..nv {
        for iu in 0..nu {
            let c = s.cells[iv * nu + iu];
            if c == EMPTY || c == CARRIER {
                continue;
            }
            let is_water = fluid_of(c).is_some();
            let open = |iu: usize, iv: usize| s.open[iv * nu + iu];
            let mut w = 1;
            while iu + w < nu
                && s.cells[iv * nu + iu + w] == c
                && !on_grid(s.us.at[iu + w])
                && (!is_water || open(iu + w, iv) & 4 == open(iu, iv) & 4)
            {
                w += 1;
            }
            let mut h = 1;
            while iv + h < nv
                && s.cells[(iv + h) * nu + iu..][..w].iter().all(|&x| x == c)
                && !on_grid(s.vs.at[iv + h])
                && (!is_water
                    || (open(iu, iv + h) & 1 == open(iu, iv) & 1
                        && open(iu + w - 1, iv + h) & 2 == open(iu + w - 1, iv) & 2))
            {
                h += 1;
            }
            for row in iv..iv + h {
                s.cells[row * nu + iu..][..w].fill(EMPTY);
            }

            let e = &side.emit[(c & !BEHIND_GLASS) as usize];
            let stands = if c & BEHIND_GLASS != 0 { STANDS } else { 0 };
            let (u0, u1, v0, v1) = (s.us.at[iu], s.us.at[iu + w], s.vs.at[iv], s.vs.at[iv + h]);
            let edges = if is_water {
                // Open along the whole edge.
                let along_u = |row: usize, bit: u8| (iu..iu + w).all(|k| open(k, row) & bit != 0);
                let along_v = |col: usize, bit: u8| (iv..iv + h).all(|k| open(col, k) & bit != 0);
                along_v(iu, 1) as u32
                    | (along_v(iu + w - 1, 2) as u32) << 1
                    | (along_u(iv, 4) as u32) << 2
                    | (along_u(iv + h - 1, 8) as u32) << 3
            } else {
                (u0 == e.rect.u0) as u32
                    | ((u1 == e.rect.u1) as u32) << 1
                    | ((v0 == e.rect.v0) as u32) << 2
                    | ((v1 == e.rect.v1) as u32) << 3
            };
            let stud = UNITS_PER_STUD;
            let under = match e.under {
                // The hollow goes up to a top as thick as a wall.
                Some(height) => {
                    1 | ((u0 - e.rect.u0).rem_euclid(stud) as u32) << 1
                        | ((v0 - e.rect.v0).rem_euclid(stud) as u32) << 5
                        | ((height - 1).clamp(0, 127) as u32) << 9
                }
                None => match swell.as_mut() {
                    // Water's top: its corners' shares of the swell, in
                    // the order the shader draws them.
                    Some(share) if brickstead_common::colour::is_water(Colour(e.colour)) => {
                        (share([(u0, v0), (u1, v0), (u1, v1), (u0, v1)]) | e.fluid as u32) & 0xffff
                    }
                    _ => (e.fluid | stands) as u32 | (e.grain as u32) << 1,
                },
            };
            out.quads.push(Quad {
                pos: at(u0, v0),
                size: (u1 - u0) as u32
                    | ((v1 - v0) as u32) << 10
                    | (face as u32) << 20
                    | edges << 23,
                colour: e.colour as u32 | under << 16,
            });
        }
    }
}

/// The six faces of a box as (face index, plane coordinate, rectangle).
pub(super) fn faces(b: UnitBox) -> impl Iterator<Item = (u8, i32, Rect)> {
    (0..3).flat_map(move |a| {
        let (u, v) = ((a + 1) % 3, (a + 2) % 3);
        let rect = Rect {
            u0: b.min[u],
            v0: b.min[v],
            u1: b.max[u],
            v1: b.max[v],
        };
        let a8 = a as u8;
        [(a8 * 2, b.max[a], rect), (a8 * 2 + 1, b.min[a], rect)]
    })
}
