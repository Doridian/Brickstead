//! A model as people write it, made into faces.

use anyhow::{anyhow, ensure};
use brickstead_common::lattice::UnitBox;
use brickstead_common::orientation::Dir;
use brickstead_common::pack::model::{FACES, Face, Grips, loft, packed, ring};
use brickstead_common::pack::{self, BOXES};
use brickstead_common::shape::{BrickShape, ConnectorKind, ShapeRegistry};
use glam::{EulerRot, IVec3, Quat, Vec3, Vec3Swizzles};
use serde::Deserialize;

use super::read::colour_of;

/// A stud, on a brick in a model: its radius and how high it is.
const STUD: (f32, f32) = (3.0, 2.0);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Said {
    scale: f32,
    grip: [f32; 3],
    fore: Option<[f32; 3]>,
    muzzle: [f32; 3],
    sight: [f32; 3],
    part: Vec<Part>,
}

/// One of `turned`, `tube`, `box` and `brick`, with what goes with it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    /// Round about the line of z: (z, radius), from one end to the other.
    turned: Option<Vec<[f32; 2]>>,
    /// Along points: (x, y, z, radius).
    tube: Option<Vec<[f32; 4]>>,
    /// Of `turned` and `tube`.
    sides: Option<usize>,
    /// Its least and its greatest corner.
    #[serde(rename = "box")]
    block: Option<[[f32; 3]; 2]>,
    /// How much of its upright edges is cut off.
    #[serde(default)]
    cut: f32,
    /// One of the game's own shapes, where its middle is, and how it's turned
    /// (degrees about x, y and z).
    brick: Option<String>,
    #[serde(default)]
    at: [f32; 3],
    #[serde(default)]
    turn: [f32; 3],
    colour: String,
}

pub(super) struct Made {
    pub faces: Vec<Face>,
    pub grips: Grips,
    /// Its outline.
    pub boxes: Vec<([u8; 3], [u8; 3], u16)>,
}

/// A model being made.
#[derive(Default)]
struct Making {
    faces: Vec<Face>,
    outline: Vec<(Vec3, Vec3, u16)>,
    past: bool,
}

impl Making {
    fn face(&mut self, at: [Vec3; 4], colour: u16) {
        match packed(at) {
            Some(corners) => self.faces.push(Face { corners, colour }),
            // (Or there's nothing to see of it.)
            None => self.past |= at.iter().any(|p| p.abs().max_element() >= 63.9),
        }
    }

    fn loft(&mut self, rings: &[Vec<Vec3>], colour: u16) {
        loft(rings, |q| self.face(q, colour));
        for pair in rings.windows(2) {
            let all = || pair.iter().flatten().copied();
            let (lo, hi) = (all().reduce(Vec3::min), all().reduce(Vec3::max));
            self.outline
                .extend(lo.zip(hi).map(|(lo, hi)| (lo, hi, colour)));
        }
    }

    fn brick(&mut self, shape: &BrickShape, at: Vec3, turn: Quat, colour: u16) {
        let middle = shape.bounds.size().as_vec3() / 2.0;
        let put = |p: Vec3| at + turn * (p - middle);
        for f in &shape.faces {
            self.face(f.corners.map(|c| put(c.as_vec3())), colour);
        }
        if shape.faces.is_empty() {
            for b in &shape.solid {
                self.sides(b, put, colour);
            }
        }
        for c in shape
            .connectors
            .iter()
            .filter(|c| c.kind == ConnectorKind::Stud)
        {
            let (from, up) = (c.pos.as_vec3(), c.dir.vec().as_vec3());
            let rings = [0.0, STUD.1].map(|h| {
                let r = ring(from + up * h, up, STUD.0, 12);
                r.into_iter().map(put).collect()
            });
            loft(&rings, |q| self.face(q, colour));
        }
        let ends = [put(Vec3::ZERO), put(2.0 * middle)];
        let (lo, hi) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        self.outline.push((lo, hi, colour));
    }

    /// The six sides of a box.
    fn sides(&mut self, b: &UnitBox, put: impl Fn(Vec3) -> Vec3, colour: u16) {
        for d in Dir::ALL {
            let n = d.vec();
            let (u, v) = (n.abs().zxy(), n.abs().yzx());
            let corner = |a: i32, b_: i32| {
                let pick = IVec3::select(
                    (u * a + v * b_ + n.max(IVec3::ZERO)).cmpgt(IVec3::ZERO),
                    b.max,
                    b.min,
                );
                put(pick.as_vec3())
            };
            let mut q = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
            if u.cross(v).dot(n) < 0 {
                q.reverse();
            }
            self.face(q, colour);
        }
    }

    fn part(&mut self, p: Part, reg: &ShapeRegistry) -> anyhow::Result<()> {
        let colour = colour_of(&p.colour)?;
        let sides = p.sides.unwrap_or(12);
        ensure!((3..=32).contains(&sides), "`sides` are 3 to 32");
        let fine = |v: &[f32]| v.iter().all(|x| x.is_finite() && x.abs() <= 64.0);
        ensure!(
            fine(&p.at) && p.turn.iter().all(|t| t.is_finite()),
            "it's too far off"
        );
        match (p.turned, p.tube, p.block, p.brick) {
            (Some(line), None, None, None) => {
                ensure!(
                    (2..=32).contains(&line.len()),
                    "`turned` takes 2 to 32 points"
                );
                ensure!(
                    line.iter().all(|l| fine(l) && l[1] >= 0.0),
                    "it's too large"
                );
                let rings: Vec<_> = (line.iter())
                    .map(|&[z, r]| ring(Vec3::Z * z, Vec3::NEG_Z, r, sides))
                    .collect();
                self.loft(&rings, colour);
            }
            (None, Some(line), None, None) => {
                ensure!(
                    (2..=32).contains(&line.len()),
                    "`tube` takes 2 to 32 points"
                );
                ensure!(
                    line.iter().all(|l| fine(l) && l[3] >= 0.0),
                    "it's too large"
                );
                let at = |i: usize| Vec3::from_slice(&line[i][..3]);
                let rings: Option<Vec<_>> = (0..line.len())
                    .map(|i| {
                        let along = at((i + 1).min(line.len() - 1)) - at(i.saturating_sub(1));
                        Some(ring(at(i), along.try_normalize()?, line[i][3], sides))
                    })
                    .collect();
                let rings = rings.ok_or_else(|| anyhow!("points of a `tube` are in one place"))?;
                self.loft(&rings, colour);
            }
            (None, None, Some([lo, hi]), None) => {
                ensure!(fine(&lo) && fine(&hi), "it's too large");
                let (lo, hi) = (Vec3::from_array(lo), Vec3::from_array(hi));
                ensure!(lo.cmplt(hi).all(), "a `box` has its least corner first");
                let half = (hi - lo) / 2.0;
                let cut = p.cut;
                ensure!(
                    cut >= 0.0 && cut < half.x.min(half.z),
                    "there's nothing left with that much `cut` off"
                );
                let m = (lo + hi) / 2.0;
                let level = |y: f32| {
                    let (w, d) = (half.x, half.z);
                    let all = [
                        (w, d - cut),
                        (w - cut, d),
                        (cut - w, d),
                        (-w, d - cut),
                        (-w, cut - d),
                        (cut - w, -d),
                        (w - cut, -d),
                        (w, cut - d),
                    ];
                    all.map(|(x, z)| Vec3::new(m.x + x, y, m.z + z)).to_vec()
                };
                self.loft(&[level(lo.y), level(hi.y)], colour);
            }
            (None, None, None, Some(name)) => {
                let shape = (reg.by_name(&name).and_then(|id| reg.get(id)))
                    .ok_or_else(|| anyhow!("there's no brick {name:?}"))?;
                let [x, y, z] = p.turn.map(f32::to_radians);
                let turn = Quat::from_euler(EulerRot::YXZ, y, x, z);
                self.brick(shape, Vec3::from_array(p.at), turn, colour);
            }
            _ => anyhow::bail!("a part is one of `turned`, `tube`, `box` and `brick`"),
        }
        ensure!(!self.past, "it's more than 64 units from the middle");
        ensure!(
            self.faces.len() <= FACES,
            "a model has at most {FACES} faces"
        );
        Ok(())
    }

    /// Its outline in whole numbers, from nothing up: the largest boxes, if
    /// there are too many.
    fn boxes(mut self) -> Vec<([u8; 3], [u8; 3], u16)> {
        let size = |b: &(Vec3, Vec3, u16)| (b.1 - b.0).max(Vec3::splat(0.1)).element_product();
        let mut order: Vec<usize> = (0..self.outline.len()).collect();
        order.sort_by(|&a, &b| size(&self.outline[b]).total_cmp(&size(&self.outline[a])));
        order.truncate(BOXES);
        order.sort();
        let all: Vec<_> = order.into_iter().map(|k| self.outline[k]).collect();
        self.outline.clear();
        let least = all
            .iter()
            .map(|b| b.0)
            .reduce(Vec3::min)
            .unwrap_or_default();
        let whole = |p: Vec3| (p - least).round().as_ivec3();
        all.iter()
            .map(|&(lo, hi, c)| {
                let (lo, hi) = (whole(lo), whole(hi));
                let most = pack::model::WIDEST as i32;
                let hi = hi.max(lo + 1).min(IVec3::splat(most));
                let lo = lo.min(hi - 1);
                let bytes = |p: IVec3| p.to_array().map(|v| v as u8);
                (bytes(lo), bytes(hi), c)
            })
            .collect()
    }
}

impl Said {
    pub(super) fn made(self) -> anyhow::Result<Made> {
        let reg = ShapeRegistry::builtin();
        let mut m = Making::default();
        for (k, p) in self.part.into_iter().enumerate() {
            m.part(p, &reg)
                .map_err(|e| anyhow!("part {}: {e:#}", k + 1))?;
        }
        ensure!(!m.faces.is_empty(), "there's nothing in it");
        Ok(Made {
            faces: std::mem::take(&mut m.faces),
            grips: Grips {
                scale: self.scale,
                grip: self.grip,
                fore: self.fore,
                muzzle: self.muzzle,
                sight: self.sight,
            },
            boxes: m.boxes(),
        })
    }
}
