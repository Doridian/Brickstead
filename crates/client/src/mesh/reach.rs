//! How far water goes on into what holds it in. Bricks are taken for boxes by
//! the water that runs in them, studs wide, but may look smaller: a pipe is
//! round, a funnel slopes. Short of what's seen the water would end in steps,
//! and past it, it would come out at the other side of a shell a few units
//! thick. So it's cut to end inside that, by the faces that are drawn.

use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::BrickShape;
use glam::{IVec3, Vec2, Vec3};

const STUD: usize = UNITS_PER_STUD as usize;
/// How wide (units) the strips are it's cut in.
const STRIP: usize = 2;
/// How far into what's solid it ends, and how far from its other side at least.
const INTO: f32 = 1.0;
const SPARE: f32 = 0.6;
/// From how far before the stud (units) it's looked for.
const BEFORE: f32 = 5.0;
/// How much of a stud (units) is looked at where only its corner is wet.
const CORNER: usize = 6;
/// The sides and corners of a stud whose height is known: in `Quad::slope`'s
/// order.
const CORNERS: [(usize, usize); 4] = [(0, 0), (0, 1), (1, 1), (1, 0)];
/// Sizes such a part can have (`Quad::slope`), from the largest.
pub(super) const SIZES: [usize; 8] = [10, 8, 6, 5, 4, 3, 2, 1];

/// A stud of something rounder than its boxes, beside what runs.
#[derive(Clone, Copy, Default)]
pub(super) struct Reach {
    /// How high the water is at its corners, where that's known.
    pub heights: [Option<i64>; 4],
    /// From which sides it comes in: -x, +x, -z, +z.
    pub sides: [bool; 4],
}

/// A part of a stud the water goes on over: from where (x, z), how far, and how
/// high its corners are (in the same order).
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub at: [usize; 2],
    pub size: [usize; 2],
    pub heights: [i32; 4],
}

/// The faces that are seen about a stud, as triangles, in units from its
/// corner.
#[derive(Default)]
pub(super) struct Walls(Vec<[Vec3; 3]>);

impl Walls {
    /// Add those of a brick whose corner is at `at` from there, as far as they
    /// come near the stud at heights `low` to `high`.
    pub fn add(
        &mut self,
        shape: &BrickShape,
        orient: Orientation,
        at: IVec3,
        (low, high): (i32, i32),
    ) {
        let (lo, hi) = (IVec3::new(-5, low, -5), IVec3::new(15, high, 15));
        let near = |c: &[IVec3; 4]| {
            let min = c.iter().fold(IVec3::MAX, |a, b| a.min(*b));
            let max = c.iter().fold(IVec3::MIN, |a, b| a.max(*b));
            min.cmple(hi).all() && max.cmpge(lo).all()
        };
        let mut add = |c: [IVec3; 4]| {
            if near(&c) {
                let [a, b, c, d] = c.map(|c| c.as_vec3());
                self.0.push([a, b, c]);
                if c != d {
                    self.0.push([a, c, d]);
                }
            }
        };
        let offset = shape.placement_offset(orient) + at;
        for f in &shape.faces {
            add(f.corners.map(|c| orient.apply(c) + offset));
        }
        if !shape.faces.is_empty() {
            return;
        }
        for b in shape.placed_solid(orient) {
            let (lo, hi) = (b.min + at, b.max + at);
            for axis in 0..3 {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                for top in [false, true] {
                    let of = |a: bool, b: bool| {
                        let mut p = lo;
                        p[axis] = if top { hi[axis] } else { lo[axis] };
                        (p[u], p[v]) =
                            (if a { hi[u] } else { lo[u] }, if b { hi[v] } else { lo[v] });
                        p
                    };
                    let (p, q) = (of(true, false), of(false, true));
                    let (p, q) = if top { (p, q) } else { (q, p) };
                    add([of(false, false), p, of(true, true), q]);
                }
            }
        }
    }

    /// How far on from `from`, `way` (a unit long), something goes that's to
    /// end inside the first wall there, `most` at most. Nowhere, if none's seen:
    /// it would hang in the air. (It's
    /// looked for from a little before that: a stud's edge may be in the wall,
    /// or past it.)
    fn ends(&self, from: Vec3, way: Vec3, most: f32) -> f32 {
        let (mut into, mut out) = (f32::MAX, f32::MAX);
        for &[a, b, c] in &self.0 {
            let (ab, ac) = (b - a, c - a);
            let n = ab.cross(ac);
            let by = n.dot(way);
            if by.abs() < 1e-6 {
                continue;
            }
            let t = n.dot(a - from) / by;
            let p = from + way * t - a;
            let n2 = n.length_squared();
            let (u, v) = (p.cross(ac).dot(n) / n2, ab.cross(p).dot(n) / n2);
            if t < -BEFORE || u < -1e-4 || v < -1e-4 || u + v > 1.0001 {
                continue;
            }
            // (A face is seen from where its normal points.)
            let first = if by < 0.0 { &mut into } else { &mut out };
            *first = first.min(t);
        }
        if into > most + BEFORE {
            return 0.0;
        }
        (into + INTO).min(out - SPARE).clamp(0.0, most)
    }
}

impl Reach {
    /// How high the water is at (x, z) of the stud: as at the corners that are
    /// known, and as beside them at the others.
    fn height(&self, x: f32, z: f32) -> f32 {
        let known = |k: usize| self.heights[k % 4].map(|h| h as f32);
        let all = [0, 1, 2, 3].map(|k| {
            known(k).unwrap_or_else(|| match (known(k + 1), known(k + 3)) {
                (Some(a), Some(b)) => (a + b) / 2.0,
                (a, b) => a.or(b).or(known(k + 2)).unwrap_or(0.0),
            })
        });
        let (x, z) = (x / STUD as f32, z / STUD as f32);
        let near = all[0] + (all[1] - all[0]) * z;
        let far = all[3] + (all[2] - all[3]) * z;
        near + (far - near) * x
    }

    /// The parts of the stud it goes on over, before `walls`.
    pub fn parts(&self, walls: &Walls) -> Vec<Part> {
        let mut wet = [[false; STUD]; STUD];
        // (A hair off where corners of bricks are, and edges between faces.)
        let at = |x: f32, z: f32| Vec3::new(x, self.height(x, z) + 0.37, z);
        let most = STUD as f32;
        for (side, _) in self.sides.iter().enumerate().filter(|s| *s.1) {
            let far = side % 2 == 1;
            for strip in (0..STUD).step_by(STRIP) {
                let across = strip as f32 + STRIP as f32 / 2.0 + 0.013;
                let of = |along: f32| {
                    let along = if far { most - along } else { along };
                    if side < 2 {
                        at(along, across)
                    } else {
                        at(across, along)
                    }
                };
                let (from, to) = (of(0.0), of(most));
                let long = (to - from).length();
                let ends = walls.ends(from, (to - from) / long, long) * most / long;
                for k in 0..ends.round() as usize {
                    let along = if far { STUD - 1 - k } else { k };
                    for across in strip..strip + STRIP {
                        let (x, z) = if side < 2 {
                            (along, across)
                        } else {
                            (across, along)
                        };
                        wet[x][z] = true;
                    }
                }
            }
        }
        // What only touches it at a corner: as far as it's seen from there.
        for (k, &(cx, cz)) in CORNERS.iter().enumerate() {
            let beside = self.sides[cx] || self.sides[2 + cz];
            if self.heights[k].is_none() || beside {
                continue;
            }
            let of = |c: usize, v: f32| if c == 1 { most - v } else { v };
            let from = at(of(cx, 0.01), of(cz, 0.01));
            for (i, j) in (0..CORNER).flat_map(|i| (0..CORNER).map(move |j| (i, j))) {
                let to = at(of(cx, i as f32 + 0.5), of(cz, j as f32 + 0.513));
                let long = (to - from).length();
                if walls.ends(from, (to - from) / long, long) > long - 0.01 {
                    let of = |c: usize, v: usize| if c == 1 { STUD - 1 - v } else { v };
                    wet[of(cx, i)][of(cz, j)] = true;
                }
            }
        }
        self.cut(wet)
    }

    /// What's `wet`, in as few parts as it goes of such `SIZES`.
    fn cut(&self, mut wet: [[bool; STUD]; STUD]) -> Vec<Part> {
        let mut out = Vec::new();
        for x in 0..STUD {
            for z in 0..STUD {
                if !wet[x][z] {
                    continue;
                }
                let fit = |n: usize| SIZES.into_iter().find(|s| *s <= n).unwrap_or(1);
                let long = fit((z..STUD).take_while(|&z| wet[x][z]).count());
                let row = |x: usize| wet[x][z..z + long].iter().all(|w| *w);
                let wide = fit((x..STUD).take_while(|&x| row(x)).count());
                for row in &mut wet[x..x + wide] {
                    row[z..z + long].fill(false);
                }
                let heights = CORNERS.map(|(cx, cz)| {
                    let p = Vec2::new((x + cx * wide) as f32, (z + cz * long) as f32);
                    self.height(p.x, p.y).round() as i32
                });
                out.push(Part {
                    at: [x, z],
                    size: [wide, long],
                    heights,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::lattice::{SectionPos, WorldBox};
    use brickstead_common::shape::{BrickKind, ShapeRegistry};
    use brickstead_common::slide::{BOWL, FUNNEL_MID, Placed, Slide, bowl};
    use brickstead_common::water::Q;
    use brickstead_common::world::{Brick, World};
    use glam::{DVec3, I64Vec3};

    use super::*;
    use crate::mesh::mesh_section;

    /// How far `p` (of its own frame) is out of the shell of a piece: below 0
    /// in it.
    fn off(slide: Slide, p: DVec3) -> f64 {
        // (As `OUT` in pieces/slides.rs.)
        const OUT: [(f64, f64); 4] = [(0.0, 30.0), (10.0, 30.0), (24.0, 24.0), (30.0, 10.0)];
        let w = slide.way(slide.beside(p));
        let (x, y) = ((p - w.at).with_y(0.0).length(), (p.y - w.at.y).abs());
        // (Seen along it, where it's steep.)
        let y = y * w.along.with_y(0.0).length();
        let sides = OUT.windows(2).map(|s| {
            let ((x0, y0), (x1, y1)) = (s[0], s[1]);
            ((y0 - y1) * (x - x0) + (x1 - x0) * (y - y0)) / (x1 - x0).hypot(y1 - y0)
        });
        let pipe = sides.fold(x - 30.0, f64::max);
        if slide != Slide::Funnel {
            return pipe;
        }
        // (From its mouth it falls into the bowl, over the gap that's open
        // between the two: that isn't through a shell.)
        if p.y > 71.0 && p.z < 80.0 && (p.x - 40.0).abs() < 30.0 && p.z > 40.0 {
            return -1.0;
        }
        let pipe = pipe.max(p.z - 40.0).max(-p.z);
        // (Sixteen-sided: as far out as the corners of the side it's at.)
        let (x, z) = (p.x - FUNNEL_MID, p.z - FUNNEL_MID);
        let side = std::f64::consts::PI / 16.0;
        let r = (0..16)
            .map(|i| (side * (2 * i + 1) as f64).sin_cos())
            .map(|(sin, cos)| (x * cos + z * sin) / side.cos())
            .fold(0.0, f64::max);
        // (Its underside is 14 lower and 4 further out.)
        let (seen, steep) = bowl(r - 4.0);
        let rim = BOWL[BOWL.len() - 1].0 as f64 + 4.0;
        let under = (seen - 14.0).max(0.0);
        pipe.min(((under - p.y) / steep.hypot(1.0)).max(r - rim))
    }

    /// The tops of water drawn in one of `slide` turned by `turn` quarters, with
    /// some so deep on all of its inside: points on them, in its own frame.
    fn drawn(reg: &ShapeRegistry, slide: Slide, turn: u8, deep: i64) -> Vec<DVec3> {
        let mut world = World::new();
        let brick = Brick {
            kind: BrickKind {
                shape: reg.by_name(slide.name()).unwrap(),
                colour: colour::YELLOW,
            },
            pos: I64Vec3::new(160, 80, 160),
            orient: Orientation::yaw(turn),
            flags: Default::default(),
            state: 0,
        };
        world.place(reg, brick).unwrap();
        let p = Placed::of(reg, &brick).unwrap();
        let boxes: Vec<WorldBox> = (reg.get(brick.kind.shape).unwrap())
            .placed_boxes(brick.orient)
            .map(|b| b.to_world(brick.pos))
            .collect();
        for (x, z) in (16..42).flat_map(|x| (16..42).map(move |z| (x, z))) {
            let mid = |y: i64| I64Vec3::new(x * 10 + 5, y, z * 10 + 5);
            let full = |y: i64| {
                let c = mid(y);
                boxes
                    .iter()
                    .any(|b| b.min.cmple(c).all() && b.max.cmpgt(c).all())
            };
            for y in (80..240)
                .step_by(4)
                .filter(|&y| full(y - 1) && !full(y + 1))
            {
                // (Inside, not on top of it.)
                let own = p.to_own(mid(y + 2).as_dvec3());
                let pipe = (own - slide.way(slide.beside(own)).at).length() < 25.0;
                let inside = match slide {
                    Slide::Funnel if own.z > 40.0 => off(slide, own) < 0.0 && own.y < 78.0,
                    _ => pipe,
                };
                if inside {
                    let (lo, hi) = (y * Q, (y + deep) * Q);
                    world.set_water(x, z, lo, hi, &[(lo, hi, false)]);
                }
            }
        }
        let mesh = mesh_section(reg, &world, SectionPos::default());
        let mut all = Vec::new();
        for q in &mesh.quads {
            let top = q.face() == 2 && q.size >> 27 & 1 == 1;
            if !top || q.colour_index() != colour::WATER.0 {
                continue;
            }
            let size = [
                SIZES[(q.size >> 23 & 7) as usize],
                SIZES[(q.size >> 26 & 1 | (q.colour >> 29 & 3) << 1) as usize],
            ];
            let r = [
                q.size & 255,
                q.size >> 8 & 255,
                q.size >> 16 & 15 | (q.colour >> 16 & 15) << 4,
                q.colour >> 20 & 255,
            ]
            .map(|r| r as f64 - 128.0);
            let at = [q.pos & 1023, q.pos >> 10 & 1023, q.pos >> 20 & 1023].map(f64::from);
            for (u, v) in
                (0..=4).flat_map(|u| (0..=4).map(move |v| (u as f64 / 4.0, v as f64 / 4.0)))
            {
                let near = r[0] + (r[1] - r[0]) * u;
                let far = r[3] + (r[2] - r[3]) * u;
                let y = near + (far - near) * v;
                let (dz, dx) = (u * size[0] as f64, v * size[1] as f64);
                all.push(p.to_own(DVec3::new(at[0] + dx, at[1] + y, at[2] + dz)));
            }
        }
        all
    }

    #[test]
    fn water_in_a_slide_isnt_seen_from_outside() {
        let reg = ShapeRegistry::builtin();
        for (slide, _) in Slide::ALL {
            for (turn, deep) in (0..4).flat_map(|t| [1, 3, 6].map(|d| (t, d))) {
                let all = drawn(&reg, slide, turn, deep);
                assert!(all.len() > 300, "{slide:?}: {}", all.len());
                let worst = (all.iter())
                    .map(|&p| (off(slide, p), p))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .unwrap();
                assert!(
                    worst.0 < 0.5,
                    "{slide:?} turned {turn}, {deep} deep: {worst:?}, {}",
                    all.len() / 25
                );
            }
        }
    }
}
