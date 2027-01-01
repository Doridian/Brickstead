//! What lamps light round them, on far terrain: as in full detail (`light.rs`),
//! so that it doesn't come up only as one gets near. There's no room to
//! flood it there: it's as far as the lamp is, and a face has it at its
//! corners.

use brickstead_common::colour::{AETHER, FLAME, ICE, LAMP, LAVA, WATER};
use brickstead_common::far::Shown;
use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::Map;
use brickstead_worldgen::{WorldGen, towns};

use super::*;

/// The furthest level with any: past that it'd be a few pixels.
pub const GLOW_LEVEL: u8 = 4;
/// How far a lamp lights (units), and how much less it is every so many.
pub(super) const REACH: i64 = 15 * STEP;
const STEP: i64 = 20;
/// How many steps darker what's turned away from a lamp is: light has to get
/// round to it.
const ROUND: i64 = 5;
/// How far to each side of a lamp a roof over it is looked for.
const UNDER: i64 = 30;

/// The lamps in and round a node, by squares of `REACH`.
#[derive(Default)]
pub(super) struct Glow {
    lamps: Map<(i64, i64), Vec<I64Vec3>>,
}

/// Five places over and round `at`, where one under a roof has it over most.
fn over(at: I64Vec3) -> [(i64, i64); 5] {
    let d = [(0, 0), (UNDER, 0), (-UNDER, 0), (0, UNDER), (0, -UNDER)];
    d.map(|(x, z)| (at.x + x, at.z + z))
}

impl Glow {
    /// Those of node `key`: the seed's, but in sections that have `changed`,
    /// and the lamps of those.
    pub fn new(wg: &WorldGen, key: LodKey, changed: &Map<SectionPos, Shown>) -> Self {
        let mut out = Self::default();
        if key.level > GLOW_LEVEL {
            return out;
        }
        let (ox, oz) = key.origin();
        let size = key.span() as i64 * SECTION_SIZE as i64;
        let x = (ox - REACH, ox + size + REACH);
        let z = (oz - REACH, oz + size + REACH);
        if key.layer == Layer::Ground {
            let mut lamps = Vec::new();
            wg.beacons(x, z, |b| {
                if !changed.contains_key(&SectionPos::containing(b.at)) {
                    lamps.push(b.at);
                }
            });
            out.add_outdoors(wg, (x, z), lamps);
        }
        for (pos, shown) in changed {
            for l in &shown.lights {
                let at = pos.origin() + I64Vec3::from_array(l.at.map(i64::from));
                if !roofed(shown, l.at) {
                    out.add(at);
                }
            }
        }
        out
    }

    /// Those of `lamps` with no roof over them: what's in a house doesn't
    /// light what's round it.
    fn add_outdoors(&mut self, wg: &WorldGen, (x, z): Area, lamps: Vec<I64Vec3>) {
        if lamps.is_empty() {
            return;
        }
        let mut hid = vec![0u8; lamps.len()];
        let mut by: Map<(i64, i64), Vec<usize>> = Map::default();
        for (k, l) in lamps.iter().enumerate() {
            by.entry(square(l.x, l.z)).or_default().push(k);
        }
        towns::boxes_in(wg, x, z, |lo, hi, c| {
            if c == LAMP || c == FLAME {
                return;
            }
            let (a, b) = (
                square(lo.x - UNDER, lo.z - UNDER),
                square(hi.x + UNDER, hi.z + UNDER),
            );
            for s in (a.1..=b.1).flat_map(|z| (a.0..=b.0).map(move |x| (x, z))) {
                for &k in by.get(&s).into_iter().flatten() {
                    let at = lamps[k];
                    if lo.y <= at.y {
                        continue;
                    }
                    for (n, (x, z)) in over(at).into_iter().enumerate() {
                        if (lo.x..hi.x).contains(&x) && (lo.z..hi.z).contains(&z) {
                            hid[k] |= 1 << n;
                        }
                    }
                }
            }
        });
        for (l, hid) in lamps.iter().zip(hid) {
            if hid.count_ones() < 3 {
                self.add(*l);
            }
        }
    }

    fn add(&mut self, at: I64Vec3) {
        self.lamps.entry(square(at.x, at.z)).or_default().push(at);
    }

    /// The lamps that may light anything from `lo` to `hi`.
    fn near(&self, lo: I64Vec3, hi: I64Vec3) -> impl Iterator<Item = I64Vec3> {
        let (a, b) = (
            square(lo.x - REACH, lo.z - REACH),
            square(hi.x + REACH, hi.z + REACH),
        );
        (a.1..=b.1)
            .flat_map(move |z| (a.0..=b.0).map(move |x| (x, z)))
            .filter_map(|s| self.lamps.get(&s))
            .flatten()
            .copied()
            .filter(move |&l| steps(l, l.clamp(lo, hi)) < 15)
    }

    /// Give `lod`'s faces their light.
    pub fn shine(&self, lod: &mut LodMesh) {
        if self.lamps.is_empty() {
            return;
        }
        let node = Lit {
            o: lod.origin.as_i64vec3(),
            unit: lod.scale as i64,
            // (Finer than that it doesn't change by much.)
            most: (40 / lod.scale as i64).max(1),
        };
        let quads = std::mem::take(&mut lod.mesh.quads);
        let mut out = Vec::with_capacity(quads.len());
        for q in quads {
            let kind = Colour(q.colour as u16);
            if [WATER, ICE, LAVA, AETHER].contains(&kind) {
                out.push(q);
                continue;
            }
            let (lo, hi) = node.bounds(&q);
            let lamps: Vec<I64Vec3> = self.near(lo, hi).collect();
            node.split(q, &lamps, &mut out);
        }
        out.sort_by_key(is_water_top);
        lod.mesh.faces = Some(crate::mesh::by_face(&mut out));
        lod.mesh.quads = out;
    }
}

type Area = ((i64, i64), (i64, i64));

fn square(x: i64, z: i64) -> (i64, i64) {
    (x.div_euclid(REACH), z.div_euclid(REACH))
}

/// How many steps darker than at `lamp` it is at `p`.
fn steps(lamp: I64Vec3, p: I64Vec3) -> i64 {
    (lamp - p).abs().element_sum() / STEP
}

/// Whether the light at `at` in a changed section has a roof over it there.
fn roofed(shown: &Shown, at: [i16; 3]) -> bool {
    let n = shown.grid.side() as i64;
    let cube = SECTION_SIZE as i64 / n;
    let at = I64Vec3::from_array(at.map(i64::from));
    // (What's right over it is what it hangs from.)
    let from = (at.y.div_euclid(cube) + 2).max(0) as usize;
    let hid = over(at).into_iter().filter(|&(x, z)| {
        let (x, z) = (x.div_euclid(cube), z.div_euclid(cube));
        (0..n).contains(&x)
            && (0..n).contains(&z)
            && (shown.grid.column(x as usize, z as usize).iter())
                .skip(from)
                .any(|&c| c != 0)
    });
    hid.count() >= 3
}

/// A node whose faces are lit: as its mesh has them.
struct Lit {
    o: I64Vec3,
    unit: i64,
    /// How long a piece of a face that's lit is at most, in its steps.
    most: i64,
}

/// The ways a face's `u` and `v` go, by its axis (as in [`Quad`]).
const ALONG: [(usize, usize); 3] = [(1, 2), (2, 0), (0, 1)];

impl Lit {
    /// Where `q`'s corners are: in the order the shader has them.
    fn corners(&self, q: &Quad) -> [I64Vec3; 4] {
        let at = [q.pos & 1023, q.pos >> 10 & 1023, q.pos >> 20 & 1023];
        let p = I64Vec3::from_array(at.map(i64::from));
        let (ua, va) = ALONG[(q.size >> 20 & 7) as usize / 2];
        let (u, v) = ((q.size & 1023) as i64, (q.size >> 10 & 1023) as i64);
        [(0, 0), (u, 0), (u, v), (0, v)].map(|(u, v)| {
            let mut p = p;
            p[ua] += u;
            p[va] += v;
            self.o + p * self.unit
        })
    }

    fn bounds(&self, q: &Quad) -> (I64Vec3, I64Vec3) {
        let c = self.corners(q);
        (c[0], c[2])
    }

    /// `q` as it's lit by `lamps`, in pieces where it is.
    fn split(&self, q: Quad, lamps: &[I64Vec3], out: &mut Vec<Quad>) {
        let (lo, hi) = self.bounds(&q);
        let near: Vec<I64Vec3> = (lamps.iter().copied())
            .filter(|&l| steps(l, l.clamp(lo, hi)) < 15)
            .collect();
        if near.is_empty() {
            out.push(q);
            return;
        }
        let (u, v) = ((q.size & 1023) as i64, (q.size >> 10 & 1023) as i64);
        if u.max(v) > self.most {
            let along_u = u >= v;
            let half = (u.max(v) + 1) / 2;
            let (ua, va) = ALONG[(q.size >> 20 & 7) as usize / 2];
            let (axis, shift, len) = if along_u { (ua, 0, u) } else { (va, 10, v) };
            let of = |from: i64, len: i64| Quad {
                pos: q.pos + ((from as u32) << (10 * axis)),
                size: q.size & !(1023 << shift) | (len as u32) << shift,
                colour: q.colour,
            };
            self.split(of(0, half), &near, out);
            self.split(of(half, len - half), &near, out);
            return;
        }
        let face = q.size >> 20 & 7;
        let mut way = I64Vec3::ZERO;
        way[face as usize / 2] = if face & 1 == 0 { 1 } else { -1 };
        let much = |p: I64Vec3| {
            let one = |&l: &I64Vec3| {
                let away = (l - p).dot(way) < 0;
                15 - steps(l, p) - if away { ROUND } else { 0 }
            };
            near.iter().map(one).max().unwrap_or(0).clamp(0, 15) as u32
        };
        let bits = (0..).zip(self.corners(&q)).map(|(k, p)| much(p) << (4 * k));
        let bits: u32 = bits.sum();
        out.push(Quad {
            colour: q.colour & 0xffff | bits << 16,
            ..q
        });
    }
}
