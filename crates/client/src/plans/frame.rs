//! The frame round a box marked in the world: a bar along each edge, those
//! round the side that's being moved thicker and yellow.

use std::collections::BTreeMap;

use glam::{DVec3, I64Vec3};
use superbrick_common::colour;
use superbrick_common::lattice::SECTION_SIZE;
use superbrick_common::orientation::Dir;

use super::model::Model;
use crate::mesh::{FreeQuad, SectionMesh, pack_pos};

/// A bar's half as thick as this share of the box, within these (units).
const THICK: f64 = 0.004;
const THICKNESS: (f64, f64) = (0.8, 4.0);

type Parts = BTreeMap<[i64; 3], SectionMesh>;

/// A box, as part of the meshes it goes in. (It's no longer than a section.)
fn bar(parts: &mut Parts, lo: I64Vec3, hi: I64Vec3, colour: u16) {
    let section = I64Vec3::splat(SECTION_SIZE as i64);
    let key = lo.div_euclid(section);
    let mesh = parts.entry(key.to_array()).or_default();
    let (lo, hi) = (lo - key * section, hi - key * section);
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for out in [false, true] {
            let mut corners = [(lo, lo), (hi, lo), (hi, hi), (lo, hi)].map(|(a, b)| {
                let mut p = I64Vec3::ZERO;
                (p[axis], p[u], p[v]) = (if out { hi[axis] } else { lo[axis] }, a[u], b[v]);
                pack_pos(p.as_ivec3().to_array())
            });
            // (Counter-clockwise, seen from outside.)
            if !out {
                corners.reverse();
            }
            mesh.free.push(FreeQuad {
                corners,
                colour_edges: colour as u32,
            });
        }
    }
}

/// Its frame, round the outside of a box of this size whose lowest corner is
/// at the origin, and where that starts from there.
pub fn frame(size: I64Vec3, lit: Option<Dir>) -> (DVec3, Model) {
    let thick = (size.max_element() as f64 * THICK).clamp(THICKNESS.0, THICKNESS.1);
    let mut parts = Parts::new();
    // (Kept off the corner so that nothing's below nought.)
    let off = I64Vec3::splat(16);
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for (at_u, at_v) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let by_lit = lit.is_some_and(|d| {
                let n = d.vec();
                let far = |k: usize, at: i64| n[k] != 0 && (n[k] > 0) == (at == 1);
                far(u, at_u) || far(v, at_v)
            });
            let w = (if by_lit { thick * 2.0 } else { thick }).ceil() as i64;
            let colour = if by_lit { colour::LAMP } else { colour::WHITE };
            let mut lo = I64Vec3::ZERO;
            (lo[u], lo[v]) = (at_u * (size[u] + w) - w, at_v * (size[v] + w) - w);
            let (from, to) = (-w, size[axis] + w);
            let step = SECTION_SIZE as i64 / 2;
            let mut at = from;
            while at < to {
                let mut a = lo;
                a[axis] = at;
                let mut b = a + w;
                b[axis] = (at + step).min(to);
                bar(&mut parts, a + off, b + off, colour.0);
                at += step;
            }
        }
    }
    let section = SECTION_SIZE as f64;
    let parts = parts.into_iter();
    let model = Model {
        parts: parts
            .map(|(k, m)| (I64Vec3::from_array(k).as_dvec3() * section, m))
            .collect(),
        size: size.as_dvec3(),
    };
    (-off.as_dvec3(), model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_goes_round_its_box_however_big() {
        for size in [[10, 4, 10], [6400, 800, 1210]].map(I64Vec3::from_array) {
            let (from, model) = frame(size, Some(Dir::PosX));
            let (mut lo, mut hi) = (DVec3::MAX, DVec3::MIN);
            for (at, mesh) in &model.parts {
                for c in mesh.free.iter().flat_map(|f| f.corners) {
                    let p = [c, c >> 10, c >> 20].map(|v| (v & 1023) as f64);
                    let p = from + *at + DVec3::from_array(p);
                    (lo, hi) = (lo.min(p), hi.max(p));
                }
            }
            assert!(lo.cmplt(DVec3::ZERO).all() && lo.cmpge(DVec3::splat(-9.0)).all());
            let past = hi - size.as_dvec3();
            assert!(past.cmpgt(DVec3::ZERO).all() && past.cmple(DVec3::splat(9.0)).all());
        }
    }
}
