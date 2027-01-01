//! What players have changed, in far terrain: cubes (`far` in common) in
//! place of what the seed has in those sections. The rest of a node stays as
//! the seed has it, with its faces cut off where a changed section begins,
//! and new ones where that's open to what's in the ground beside it.

use brickstead_common::colour::{AETHER, ROCK, SOIL, WATER};
use brickstead_common::far::{Grid, Shown, merged, side};
use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::{Map, Set};

use glam::Vec3;

use super::*;

const SIZE: i64 = SECTION_SIZE as i64;
/// The strongest a speck of light is, however many lamps it stands for.
const BRIGHTEST: f32 = 5.0;

/// The changed sections in a node, as the server sent them.
pub type Sent = [(SectionPos, std::sync::Arc<[u8]>)];

/// What a node has as the seed has it, where that meets what's changed.
#[derive(Default)]
pub(super) struct Seeded {
    /// The colours of what's drawn at a place (units), on top and at its
    /// sides; none where there's nothing.
    pub at: Option<At>,
    /// Which cells are open sea, along x first.
    pub sea: Vec<bool>,
}

type At = Box<dyn Fn(I64Vec3) -> Option<[Colour; 2]>>;

impl Seeded {
    fn at(&self, p: I64Vec3) -> Option<[Colour; 2]> {
        self.at.as_ref()?(p)
    }
}

/// `sent` as it's drawn at `level`.
pub(super) fn read(sent: &Sent, level: u8) -> Map<SectionPos, Shown> {
    let one = |(pos, data): &(SectionPos, std::sync::Arc<[u8]>)| {
        let Some(shown) = Shown::unpack(data) else {
            log::error!("section {:?} from afar can't be read", pos.0);
            return None;
        };
        let shown = match shown.grid.level() == level {
            true => shown,
            false => Shown {
                grid: shown.grid.at(level),
                lights: merged(&shown.lights, level),
            },
        };
        Some((*pos, shown))
    };
    sent.iter().filter_map(one).collect()
}

/// The ways a face's `u` and `v` go, by its axis (as in [`Quad`]).
const ALONG: [(usize, usize); 3] = [(1, 2), (2, 0), (0, 1)];

fn corner(q: &Quad) -> IVec3 {
    IVec3::new(q.pos as i32, q.pos as i32 >> 10, q.pos as i32 >> 20) & 1023
}

/// Put `built` into `lod`, which is node `key` as the seed has it.
pub(super) fn add(lod: &mut LodMesh, key: LodKey, built: &Map<SectionPos, Shown>, seeded: &Seeded) {
    let Some(lowest) = built.keys().map(|p| p.origin().y).min() else {
        return;
    };
    let cube = key.cell() / 2;
    // In steps that cubes fit in, and from as far down as they go.
    let mut unit = lod.scale as i64;
    let mut quads = std::mem::take(&mut lod.mesh.quads);
    if quads.is_empty() {
        unit = cube;
        lod.origin.y = lowest as f64;
    }
    let finer = (unit / cube).max(1);
    unit /= finer;
    let base = (lod.origin.y as i64).min(lowest);
    let up = (lod.origin.y as i64 - base) / unit;
    if finer > 1 || up > 0 {
        quads
            .iter_mut()
            .for_each(|q| moved(q, finer as i32, up as i32));
        lod.lights
            .iter_mut()
            .for_each(|l| l[1] += (up * unit) as f32);
    }
    let (ox, oz) = key.origin();
    let node = Node {
        o: I64Vec3::new(ox, base, oz),
        unit,
        cube,
        key,
        built,
        seeded,
        sea: still_sea(key, built, seeded),
    };
    let mut out = Vec::with_capacity(quads.len());
    for q in &quads {
        node.cut(q, &mut out);
    }
    for (pos, shown) in built {
        node.section(*pos, &shown.grid, &mut out);
        let from = (pos.origin() - node.o).as_vec3();
        lod.lights.extend(shown.lights.iter().map(|l| {
            let at = from + Vec3::from_array(l.at.map(f32::from));
            let much = (l.lamps as f32).sqrt().min(BRIGHTEST);
            [at.x, at.y, at.z, if l.fire { -much } else { much }]
        }));
    }
    out.sort_by_key(is_water_top);
    let faces = Some(crate::mesh::by_face(&mut out));
    lod.origin.y = base as f64;
    lod.scale = unit as f32;
    lod.mesh.quads = out;
    lod.mesh.faces = faces;
}

/// Have `q` in steps `finer` times as fine, and `up` of those further up.
pub(super) fn moved(q: &mut Quad, finer: i32, up: i32) {
    let p = corner(q) * finer + IVec3::Y * up;
    q.pos = pack_pos(p.min(IVec3::splat(1023)).to_array());
    let (u, v) = (q.size & 1023, q.size >> 10 & 1023);
    let by = finer as u32;
    q.size = (q.size >> 20) << 20 | (u * by).min(1023) | (v * by).min(1023) << 10;
    // (Aether rising free says how high it's gone.)
    if q.colour & 0xffff == AETHER.0 as u32 && q.colour >> 31 != 0 {
        let high = (q.colour >> 16 & 0x7fff) * by + up as u32;
        q.colour = AETHER.0 as u32 | (0x8000 | high.min(1023)) << 16;
    }
}

/// The cells of a changed section that are open sea as they were.
fn still_sea(key: LodKey, built: &Map<SectionPos, Shown>, seeded: &Seeded) -> Set<(i64, i64)> {
    let mut out = Set::default();
    if seeded.sea.is_empty() {
        return out;
    }
    let (ox, oz) = key.origin();
    let cube = key.cell() / 2;
    let cells = CELLS as i64;
    for (pos, shown) in built {
        let o = pos.origin();
        let y = SEA_LEVEL - 1 - o.y;
        if !(0..SIZE).contains(&y) {
            continue;
        }
        let (y, n) = ((y / cube) as usize, shown.grid.side());
        let open = |x: usize, z: usize| {
            let column = shown.grid.column(x, z);
            column[y] == WATER.0 + 1 && column.get(y + 1).is_none_or(|&c| c == 0)
        };
        let (i0, j0) = ((o.x - ox) / key.cell(), (o.z - oz) / key.cell());
        for (z, x) in (0..n / 2).flat_map(|z| (0..n / 2).map(move |x| (z, x))) {
            let (i, j) = (i0 + x as i64, j0 + z as i64);
            let all = [(0, 0), (1, 0), (0, 1), (1, 1)];
            if seeded.sea[(j * cells + i) as usize]
                && all.iter().all(|&(a, b)| open(2 * x + a, 2 * z + b))
            {
                out.insert((i, j));
            }
        }
    }
    out
}

struct Node<'a> {
    /// Where its quads count from, and how long their steps are (units).
    o: I64Vec3,
    unit: i64,
    cube: i64,
    key: LodKey,
    built: &'a Map<SectionPos, Shown>,
    seeded: &'a Seeded,
    sea: Set<(i64, i64)>,
}

/// Rectangles of the same in a square: where, how large, and what.
fn merge(n: usize, mut all: Vec<u32>, mut f: impl FnMut([usize; 2], [usize; 2], u32)) {
    for v in 0..n {
        let mut u = 0;
        while u < n {
            let c = all[u + v * n];
            if c == 0 {
                u += 1;
                continue;
            }
            let w = (u..n).take_while(|&u| all[u + v * n] == c).count();
            let same = |v: &usize| all[u + v * n..u + v * n + w].iter().all(|&o| o == c);
            let h = (v..n).take_while(same).count();
            for v in v..v + h {
                all[u + v * n..u + v * n + w].fill(0);
            }
            f([u, v], [w, h], c);
            u += w;
        }
    }
}

impl Node<'_> {
    /// The parts of `q` that aren't in a changed section.
    fn cut(&self, q: &Quad, out: &mut Vec<Quad>) {
        let face = q.size >> 20 & 7;
        let axis = face as usize / 2;
        let (ua, va) = ALONG[axis];
        let size = [(q.size & 1023) as i64, (q.size >> 10 & 1023) as i64];
        // What it's a face of is behind it.
        let mut p = corner(q).as_i64vec3();
        if face & 1 == 0 {
            p[axis] -= 1;
        }
        let from = self.o + p * self.unit;
        let section = |w: I64Vec3| SectionPos::containing(w);
        let last = |v: i64, len: i64| v + len * self.unit - 1;
        let far = {
            let mut w = from;
            w[ua] = last(from[ua], size[0]);
            w[va] = last(from[va], size[1]);
            section(w)
        };
        let first = section(from);
        let mut touched = false;
        for a in first.0[ua]..=far.0[ua] {
            for b in first.0[va]..=far.0[va] {
                let mut s = first.0;
                (s[ua], s[va]) = (a, b);
                touched |= self.built.contains_key(&SectionPos(s));
            }
        }
        if !touched {
            out.push(*q);
            return;
        }
        let sea = q.colour >> 16 & SEA_TOP != 0 && is_water_top(q);
        // In pieces that are each in one section, or one cell of the sea.
        let step = if sea { self.key.cell() } else { SIZE };
        let ends = |from: i64, len: i64| {
            let to = from + len * self.unit;
            let mut at = from;
            std::iter::from_fn(move || {
                let next = ((at.div_euclid(step) + 1) * step).min(to);
                let piece = (at, next - at);
                at = next;
                (piece.1 > 0).then_some(piece)
            })
        };
        for (a, la) in ends(from[ua], size[0]) {
            for (b, lb) in ends(from[va], size[1]) {
                let mut w = from;
                (w[ua], w[va]) = (a, b);
                let cell = (w - self.o).div_euclid(I64Vec3::splat(self.key.cell()));
                let gone = self.built.contains_key(&section(w));
                if gone && !(sea && self.sea.contains(&(cell.x, cell.z))) {
                    continue;
                }
                let mut p = corner(q);
                p[ua] += ((a - from[ua]) / self.unit) as i32;
                p[va] += ((b - from[va]) / self.unit) as i32;
                let [lu, lv] = [la, lb].map(|l| (l / self.unit) as u32);
                let mut piece = Quad {
                    pos: pack_pos(p.to_array()),
                    size: (q.size >> 20) << 20 | lu | lv << 10,
                    colour: q.colour,
                };
                if sea {
                    let from = [(a - from[ua]) / self.unit, (b - from[va]) / self.unit];
                    let bits = part_of_sea(q.colour >> 16, size, from, [lu as i64, lv as i64]);
                    piece.colour = q.colour & 0xffff | (SEA_TOP | bits) << 16;
                }
                out.push(piece);
            }
        }
    }

    /// The faces of the cubes of section `pos`, and of what's beside it that
    /// they leave open.
    fn section(&self, pos: SectionPos, grid: &Grid, out: &mut Vec<Quad>) {
        let n = side(self.key.level);
        let origin = pos.origin();
        let from = (origin - self.o) / self.unit;
        let k = (self.cube / self.unit) as i32;
        let middle = |c: IVec3| origin + c.as_i64vec3() * self.cube + self.cube / 2;
        let span = self.key.span();
        let (x0, z0) = (self.key.x * span, self.key.z * span);
        for face in 0..6u32 {
            let axis = face as usize / 2;
            let (ua, va) = ALONG[axis];
            let mut out_of = IVec3::ZERO;
            out_of[axis] = if face & 1 == 0 { 1 } else { -1 };
            let next = SectionPos(pos.0 + out_of);
            let beside = self.built.get(&next).map(|s| &s.grid);
            let edge = !(x0..x0 + span).contains(&next.0.x) || !(z0..z0 + span).contains(&next.0.z);
            for d in 0..n {
                let last = if face & 1 == 0 { d + 1 == n } else { d == 0 };
                let mut ours = vec![0u32; n * n];
                let mut theirs = vec![0u32; n * n];
                for i in 0..n * n {
                    let mut c = IVec3::ZERO;
                    (c[axis], c[ua], c[va]) = (d as i32, (i % n) as i32, (i / n) as i32);
                    let is = cube_at(grid, c);
                    let o = c + out_of;
                    let covered = match (last, beside) {
                        (false, _) => cube_at(grid, o) != 0,
                        (true, Some(g)) => cube_at(g, o.rem_euclid(IVec3::splat(n as i32))) != 0,
                        // (The next node may be drawn at another level, and
                        // this hides the crack. Not under the sea's waves.)
                        (true, None) if edge => {
                            is == WATER.0 + 1 && middle(c).y < SEA_LEVEL + self.cube
                        }
                        (true, None) => {
                            let there = self.seeded.at(middle(o));
                            if is == 0
                                && let Some([top, beside]) = there
                                && self.seeded.at(middle(c)).is_some()
                            {
                                // (Its face was hidden, as the seed has it.)
                                let c = if face == 3 { top } else { beside };
                                theirs[i] = c.0 as u32 + 1;
                            }
                            there.is_some()
                        }
                    };
                    if is != 0 && !covered {
                        let c = self.colour(is - 1, face, middle(c), last);
                        ours[i] = c.map_or(0, |c| c + 1);
                    }
                }
                let plane = d as i32 + (face & 1 ^ 1) as i32;
                let mut emit = |face: u32, all| {
                    merge(n, all, |at, size, c| {
                        let mut p = IVec3::ZERO;
                        (p[axis], p[ua], p[va]) = (plane, at[0] as i32, at[1] as i32);
                        let p = from.as_ivec3() + p * k;
                        let [u, v] = size.map(|s| s as i32 * k);
                        put(out, p.to_array(), u, v, face, 0);
                        out.last_mut().expect("just put").colour = c - 1;
                    });
                };
                emit(face, ours);
                if last {
                    emit(face ^ 1, theirs);
                }
            }
        }
    }

    /// What a cube of colour `c` with its middle at `mid` is drawn in at its
    /// `face`, as a quad says it; none if it isn't.
    fn colour(&self, c: u16, face: u32, mid: I64Vec3, last: bool) -> Option<u32> {
        let top = mid.y + self.cube / 2;
        if face == 2 && c == WATER.0 && (top - self.cube..top).contains(&(SEA_LEVEL - 1)) {
            let cell = (mid - self.o).div_euclid(I64Vec3::splat(self.key.cell()));
            // (There as the seed has it.)
            if self.sea.contains(&(cell.x, cell.z)) {
                return None;
            }
            return Some(c as u32 | SEA_TOP << 16);
        }
        // The very top of the ground may be a bit over the section, and too
        // little to be drawn.
        if face == 2 && last && [SOIL.0, ROCK.0].contains(&c) {
            return Some(self.seeded.at(mid).map_or(c, |s| s[0].0) as u32);
        }
        Some(c as u32)
    }
}

/// What's in cube `c` of `grid`, as it keeps it.
fn cube_at(grid: &Grid, c: IVec3) -> u16 {
    grid.column(c.x as usize, c.z as usize)[c.y as usize]
}

/// The corners' shares of the swell (`SEA_TOP`) in a part of a piece of sea.
fn part_of_sea(bits: u32, size: [i64; 2], from: [i64; 2], part: [i64; 2]) -> u32 {
    let share = |k: u32| (bits >> (3 * k) & 7) as f64;
    // (In the order they're put in: `ground::tops`.)
    let at = |u: i64, v: i64| {
        let (u, v) = (u as f64 / size[0] as f64, v as f64 / size[1] as f64);
        let near = share(0) + (share(1) - share(0)) * u;
        let far = share(3) + (share(2) - share(3)) * u;
        (near + (far - near) * v + 1e-6) as u32
    };
    let ([u, v], [w, h]) = (from, part);
    let all = [(u, v), (u + w, v), (u + w, v + h), (u, v + h)];
    (0..).zip(all).map(|(k, (u, v))| at(u, v) << (3 * k)).sum()
}
