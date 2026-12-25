//! Pieces formed out of how high they are from place to place, or of an
//! outline seen from above: slopes, arches, wedges and the like. What they
//! fill, where their studs are and which of their edges are drawn follows
//! from that.

use std::collections::HashMap;

use super::*;

/// A piece as heights over a grid of corners: straight from one to the
/// next, and where a cell isn't flat it's bent from its first corner to the
/// one across. Two lines of the grid in the same place make an upright step.
pub(super) struct Field {
    pub xs: Vec<i32>,
    pub zs: Vec<i32>,
    /// How low and how high it is at each corner, along x and then z.
    pub at: Vec<(i32, i32)>,
}

/// Which way the studs on a piece go.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Studs {
    None,
    /// On every stud's width that's level.
    Level,
}

/// A stud's width of a piece: where it is, and from how low to how high.
type Cell = ((i32, i32), (i32, i32));

impl Field {
    /// The same all along x: `studs` wide, its outline from the side given
    /// as (z, low, high).
    pub fn across(studs: i32, outline: &[(i32, i32, i32)]) -> Self {
        Self {
            xs: vec![0, studs * S],
            zs: outline.iter().map(|o| o.0).collect(),
            at: (outline.iter().flat_map(|o| [(o.1, o.2); 2])).collect(),
        }
    }

    /// A corner of what slopes both ways: `high` at each corner of a grid
    /// with lines at `lines` both ways, standing on the ground.
    pub fn corner(lines: &[i32], high: impl Fn(usize, usize) -> i32) -> Self {
        let n = lines.len();
        Self {
            xs: lines.to_vec(),
            zs: lines.to_vec(),
            at: (0..n * n).map(|k| (0, high(k % n, k / n))).collect(),
        }
    }

    /// Upside down, `h` tall.
    pub fn over(mut self, h: i32) -> Self {
        for (low, high) in &mut self.at {
            (*low, *high) = (h - *high, h - *low);
        }
        self
    }

    fn corner_at(&self, ix: usize, iz: usize) -> (i32, i32) {
        self.at[ix + iz * self.xs.len()]
    }

    /// How low and high it is at (x, z), inside a cell of the grid.
    fn at(&self, x: f32, z: f32) -> (f32, f32) {
        let cell = |lines: &[i32], v: f32| {
            let has = |w: &[i32]| w[0] < w[1] && (w[0] as f32..=w[1] as f32).contains(&v);
            let k = lines.windows(2).position(has).unwrap_or(0);
            let (a, b) = (lines[k] as f32, lines[k + 1] as f32);
            (k, (v - a) / (b - a))
        };
        let ((ix, u), (iz, v)) = (cell(&self.xs, x), cell(&self.zs, z));
        let of = |pick: fn((i32, i32)) -> i32| {
            let c = |dx, dz| pick(self.corner_at(ix + dx, iz + dz)) as f32;
            // (On the side of the bend that it's on.)
            if u >= v {
                c(0, 0) + (c(1, 0) - c(0, 0)) * u + (c(1, 1) - c(1, 0)) * v
            } else {
                c(0, 0) + (c(0, 1) - c(0, 0)) * v + (c(1, 1) - c(0, 1)) * u
            }
        };
        (of(|c| c.0), of(|c| c.1))
    }

    fn faces(&self) -> Vec<ShapeFace> {
        let mut out = Vec::new();
        let (nx, nz) = (self.xs.len(), self.zs.len());
        let p = |ix: usize, iz: usize, top: bool| {
            let (low, high) = self.corner_at(ix, iz);
            IVec3::new(self.xs[ix], if top { high } else { low }, self.zs[iz])
        };
        for top in [false, true] {
            for (ix, iz) in (0..nz - 1).flat_map(|z| (0..nx - 1).map(move |x| (x, z))) {
                let (a, b) = (p(ix, iz, top), p(ix + 1, iz, top));
                let (c, d) = (p(ix + 1, iz + 1, top), p(ix, iz + 1, top));
                // A step faces the way it goes down (or up, underneath).
                let down = (a.y - d.y) * if top { 1 } else { -1 };
                let out_to = if self.zs[iz] == self.zs[iz + 1] {
                    IVec3::Z * down.signum()
                } else {
                    IVec3::Y * if top { 1 } else { -1 }
                };
                if (b - a).cross(c - a).dot(d - a) == 0 {
                    face(&mut out, &[a, b, c, d], out_to);
                } else {
                    face(&mut out, &[a, b, c], out_to);
                    face(&mut out, &[a, c, d], out_to);
                }
            }
        }
        let mut wall = |a: (usize, usize), b: (usize, usize), out_to| {
            let of = |(x, z), top| p(x, z, top);
            let corners = [of(a, false), of(b, false), of(b, true), of(a, true)];
            face(&mut out, &corners, out_to);
        };
        for k in 0..nx - 1 {
            wall((k, 0), (k + 1, 0), IVec3::NEG_Z);
            wall((k, nz - 1), (k + 1, nz - 1), IVec3::Z);
        }
        for k in 0..nz - 1 {
            wall((0, k), (0, k + 1), IVec3::NEG_X);
            wall((nx - 1, k), (nx - 1, k + 1), IVec3::X);
        }
        out
    }

    /// The piece itself.
    pub fn piece(&self, name: &str, studs: Studs) -> BrickShape {
        let ends = |l: &[i32]| l[l.len() - 1] / S;
        let (mut filled, mut firm, mut connectors) = (Vec::new(), Vec::new(), Vec::new());
        for z in 0..ends(&self.zs) {
            for x in 0..ends(&self.xs) {
                let (mut low, mut high) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
                // (Just inside its edges, where there may be a step.)
                for k in 0..=S {
                    for i in 0..=S {
                        let inside = |v: i32| (v as f32).clamp(0.01, S as f32 - 0.01);
                        let (l, h) =
                            self.at((x * S) as f32 + inside(i), (z * S) as f32 + inside(k));
                        low = (low.0.min(l), low.1.max(l));
                        high = (high.0.min(h), high.1.max(h));
                    }
                }
                let round = |v: f32| (v * 8.0).round() / 8.0;
                let (low, high) = ((round(low.0), round(low.1)), (round(high.0), round(high.1)));
                filled.push(((x, z), (low.0.floor() as i32, high.1.ceil() as i32)));
                firm.push(((x, z), (low.1.ceil() as i32, high.0.floor() as i32)));
                let middle = |y: f32| IVec3::new(x * S + S / 2, y as i32, z * S + S / 2);
                if studs == Studs::Level && high.0 == high.1 {
                    connectors.push(Connector {
                        pos: middle(high.0),
                        dir: Dir::PosY,
                        kind: ConnectorKind::Stud,
                    });
                }
                if low == (0.0, 0.0) {
                    connectors.push(Connector {
                        pos: middle(0.0),
                        dir: Dir::NegY,
                        kind: ConnectorKind::AntiStud,
                    });
                }
            }
        }
        let boxes = joined(&filled);
        // (What's firm is joined within what's filled: nothing of it is in
        // two of those boxes.)
        let solid = (boxes.iter())
            .flat_map(|b| {
                let within = |c: &&Cell| {
                    let ((x, z), _) = **c;
                    let at = IVec3::new(x * S, b.min.y, z * S);
                    at.cmpge(b.min).all() && at.cmplt(b.max).all()
                };
                joined(&firm.iter().filter(within).copied().collect::<Vec<_>>())
            })
            .collect();
        special(name, boxes, solid, seamed(self.faces()), connectors)
    }
}

/// Boxes for cells, with those of the same height side by side made one.
fn joined(cells: &[Cell]) -> Vec<UnitBox> {
    let mut left: Vec<Cell> = (cells.iter()).filter(|c| c.1.0 < c.1.1).copied().collect();
    let mut out = Vec::new();
    while let Some(&((x, z), of)) = left.first() {
        let has = |x: i32, z: i32| left.contains(&((x, z), of));
        let wide = (1..).find(|&n| !has(x + n, z)).expect("it ends");
        let long = (1..)
            .find(|&n| (0..wide).any(|i| !has(x + i, z + n)))
            .expect("it ends");
        left.retain(|&((cx, cz), _)| !((x..x + wide).contains(&cx) && (z..z + long).contains(&cz)));
        let (x1, z1) = (x + wide, z + long);
        out.push(bx(x * S, of.0, z * S, x1 * S, of.1, z1 * S));
    }
    out
}

/// Add the face with these corners, but for those that are the same; none,
/// if that leaves too few.
fn face(out: &mut Vec<ShapeFace>, corners: &[IVec3], outward: IVec3) {
    let mut c: Vec<IVec3> = Vec::with_capacity(4);
    for &p in corners {
        if !c.contains(&p) {
            c.push(p);
        }
    }
    match c[..] {
        [a, b, d] if (b - a).cross(d - a) != IVec3::ZERO => {
            out.push(ShapeFace::facing([a, b, d, d], 0, outward));
        }
        [a, b, d, e] if (b - a).cross(d - a) != IVec3::ZERO => {
            out.push(ShapeFace::facing([a, b, d, e], 0, outward))
        }
        _ => {}
    }
}

/// `faces` with their edges marked where the piece really has one: where it
/// bends sharply, not where a level or rounded side is made of several.
pub(super) fn seamed(mut faces: Vec<ShapeFace>) -> Vec<ShapeFace> {
    let normal = |f: &ShapeFace| {
        let [a, b, c, _] = f.corners.map(|c| c.as_vec3());
        (b - a).cross(c - a).normalize()
    };
    let edges: HashMap<(IVec3, IVec3), glam::Vec3> = (faces.iter())
        .flat_map(|f| {
            let n = normal(f);
            (0..4).map(move |k| ((f.corners[k], f.corners[(k + 1) % 4]), n))
        })
        .collect();
    for f in &mut faces {
        let n = normal(f);
        f.edges = (0..4).fold(0, |all, k| {
            let (a, b) = (f.corners[k], f.corners[(k + 1) % 4]);
            let smooth = edges.get(&(b, a)).is_some_and(|o| o.dot(n) > 0.94);
            all | ((a != b && !smooth) as u8) << k
        });
    }
    faces
}

/// A level piece with an outline: at each z, from which x to which. Two at
/// the same z make a step.
pub(super) struct Outline<'a> {
    pub rows: &'a [(i32, i32, i32)],
    pub h: i32,
    /// How much of a stud's width may be cut off for there to be a stud on
    /// it all the same.
    pub spare: i32,
}

impl Outline<'_> {
    /// Whether all of the box from (x0, z0) to (x1, z1) is inside.
    fn covers(&self, (x0, z0): (i32, i32), (x1, z1): (i32, i32)) -> bool {
        // (Its sides are straight, so they're furthest in at an end of a
        // stretch, or of the box.)
        self.rows.windows(2).all(|w| {
            let ((za, a0, a1), (zb, b0, b1)) = (w[0], w[1]);
            let (from, to) = (za.max(z0), zb.min(z1));
            from >= to
                || [from, to].iter().all(|z| {
                    let part = |a: i32, b: i32| a * (zb - z) + b * (z - za);
                    part(a0, b0) <= x0 * (zb - za) && part(a1, b1) >= x1 * (zb - za)
                })
        }) && self.rows[0].0 <= z0
            && self.rows[self.rows.len() - 1].0 >= z1
    }

    /// The most of a stud's width that's inside, with no more than `spare`
    /// off its sides, if that's enough.
    fn within(&self, (x, z): (i32, i32), spare: i32) -> Option<UnitBox> {
        let mut ways: Vec<(i32, u32)> = (0..=spare)
            .flat_map(|s| (0..16).map(move |m| (s, m)))
            .collect();
        ways.sort_by_key(|&(s, m)| s * m.count_ones() as i32);
        ways.into_iter().find_map(|(s, m)| {
            let off = |k: u32| s * (m >> k & 1) as i32;
            let lo = (x * S + off(0), z * S + off(1));
            let hi = ((x + 1) * S - off(2), (z + 1) * S - off(3));
            (self.covers(lo, hi)).then(|| bx(lo.0, 0, lo.1, hi.0, self.h, hi.1))
        })
    }

    pub fn piece(&self, name: &str, studs: Studs) -> BrickShape {
        let h = self.h;
        let p = IVec3::new;
        let mut faces = Vec::new();
        for (y, up) in [(0, IVec3::NEG_Y), (h, IVec3::Y)] {
            for w in self.rows.windows(2) {
                let ((za, a0, a1), (zb, b0, b1)) = (w[0], w[1]);
                if za != zb {
                    face(
                        &mut faces,
                        &[p(a0, y, za), p(a1, y, za), p(b1, y, zb), p(b0, y, zb)],
                        up,
                    );
                }
            }
        }
        let mut wall = |a: (i32, i32), b: (i32, i32), out| {
            face(
                &mut faces,
                &[
                    p(a.0, 0, a.1),
                    p(b.0, 0, b.1),
                    p(b.0, h, b.1),
                    p(a.0, h, a.1),
                ],
                out,
            );
        };
        for w in self.rows.windows(2) {
            let ((za, a0, a1), (zb, b0, b1)) = (w[0], w[1]);
            let step = |more: bool| if more { IVec3::Z } else { IVec3::NEG_Z };
            let (left, right) = if za == zb {
                (step(b0 > a0), step(b1 < a1))
            } else {
                (IVec3::NEG_X, IVec3::X)
            };
            wall((a0, za), (b0, zb), left);
            wall((a1, za), (b1, zb), right);
        }
        let (first, last) = (self.rows[0], self.rows[self.rows.len() - 1]);
        wall((first.1, first.0), (first.2, first.0), IVec3::NEG_Z);
        wall((last.1, last.0), (last.2, last.0), IVec3::Z);

        let wide = (self.rows.iter().map(|r| r.2).max()).expect("some") / S;
        let (mut solid, mut connectors) = (Vec::new(), Vec::new());
        for (x, z) in (0..last.0 / S).flat_map(|z| (0..wide).map(move |x| (x, z))) {
            let middle = |y| p(x * S + S / 2, y, z * S + S / 2);
            // (It's held by what's only half there, too: 4 leaves the
            // middle in.)
            let Some(b) = self.within((x, z), 4) else {
                continue;
            };
            solid.push(b);
            connectors.push(Connector {
                pos: middle(0),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            });
            if studs == Studs::Level && self.within((x, z), self.spare).is_some() {
                connectors.push(Connector {
                    pos: middle(h),
                    dir: Dir::PosY,
                    kind: ConnectorKind::Stud,
                });
            }
        }
        special(
            name,
            vec![bx(0, 0, 0, wide * S, h, last.0)],
            merged(solid),
            seamed(faces),
            connectors,
        )
    }
}

/// Boxes that make a bigger one together, made one.
fn merged(mut boxes: Vec<UnitBox>) -> Vec<UnitBox> {
    let one = |a: &UnitBox, b: &UnitBox| {
        let (lo, hi) = (a.min.min(b.min), a.max.max(b.max));
        let all = UnitBox::new(lo, hi);
        (all.volume() == a.volume() + b.volume()).then_some(all)
    };
    'again: loop {
        for i in 0..boxes.len() {
            for k in i + 1..boxes.len() {
                if let Some(all) = one(&boxes[i], &boxes[k]) {
                    boxes[i] = all;
                    boxes.remove(k);
                    continue 'again;
                }
            }
        }
        return boxes;
    }
}
