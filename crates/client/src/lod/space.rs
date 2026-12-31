//! Space from afar: its rocks, in cubes.

use super::built::Seeded;
use super::*;
use brickstead_common::lattice::SectionPos;
use realms::space::Rock;

/// A rock is drawn in cubes if it's at least so many of them wide, and else
/// as one box; and not at all if it's less than this part of one.
const CUBES: f64 = 2.5;
const LEAST: f64 = 0.3;

/// Build a node of a storey of space.
pub(super) fn mesh(wg: &WorldGen, key: LodKey) -> (LodMesh, Seeded) {
    let cell = key.cell();
    let (ox, oz) = key.origin();
    let (first, last) = key.layer.span();
    let base = SectionPos(IVec3::new(0, first, 0)).origin().y;
    let tall = (last - first + 1) as i64 * SECTION_SIZE as i64;
    let o = I64Vec3::new(ox, base, oz);
    let size = I64Vec3::new(CELLS as i64 * cell, tall, CELLS as i64 * cell);
    // (Halves of a cell, for what's drawn as a box.)
    let unit = cell / 2;
    let mut quads = Vec::new();
    let rocks = Rock::near(wg.seed(), o, o + size);
    for rock in &rocks {
        for (k, (a, b)) in rock.parts().enumerate() {
            let wide = (b - a).x / 1.45;
            if wide > CUBES * cell as f64 {
                cubes(rock, (a, b), o, size, cell, &mut quads);
                continue;
            }
            let mid = ((a + b) / 2.0).floor().as_i64vec3();
            // (Company only as cubes.)
            if k > 0 || wide < LEAST * cell as f64 || (mid - o).cmplt(I64Vec3::ZERO).any() {
                continue;
            }
            if (mid - o).cmplt(size).all() {
                let half = DVec3::splat(wide * 0.4);
                let mid = mid.as_dvec3();
                let c = rock.skin();
                cuboid(&mut quads, o.as_dvec3(), unit, [mid - half, mid + half], c);
            }
        }
    }
    let faces = Some(crate::mesh::by_face(&mut quads));
    let lod = LodMesh {
        origin: o.as_dvec3(),
        scale: unit as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights: Vec::new(),
    };
    let there = move |p: I64Vec3| {
        let mid = ((p - o).div_euclid(I64Vec3::splat(cell)) * cell + o + cell / 2).as_dvec3();
        let large = |r: &&Rock| {
            let mut parts = r.parts();
            parts.any(|(a, b)| (b - a).x / 1.45 > CUBES * cell as f64)
        };
        let c = rocks
            .iter()
            .filter(large)
            .find_map(|r| r.far(mid, cell as f64))?;
        Some([c, c])
    };
    let seeded = Seeded {
        at: Some(Box::new(there)),
        ..Default::default()
    };
    (lod, seeded)
}

/// The part of `rock` between two corners, as far as it's in the node from
/// `o`, in cubes of `cell`.
fn cubes(
    rock: &Rock,
    (a, b): (DVec3, DVec3),
    o: I64Vec3,
    size: I64Vec3,
    cell: i64,
    quads: &mut Vec<Quad>,
) {
    let all = size / cell;
    let at = |v: DVec3| ((v - o.as_dvec3()) / cell as f64).floor().as_i64vec3();
    let lo = at(a).max(I64Vec3::ZERO);
    let hi = (at(b) + 1).min(all);
    if lo.cmpge(hi).any() {
        return;
    }
    let n = hi - lo;
    let index = |p: I64Vec3| (p.x + n.x * (p.z + n.z * p.y)) as usize;
    let mut is = vec![None; (n.x * n.y * n.z) as usize];
    for y in 0..n.y {
        for (x, z) in (0..n.z).flat_map(|z| (0..n.x).map(move |x| (x, z))) {
            let p = I64Vec3::new(x, y, z);
            let mid = (o + (lo + p) * cell).as_dvec3() + cell as f64 / 2.0;
            is[index(p)] = rock.far(mid, cell as f64);
        }
    }
    // (All that's cut off at the node's edge has a face there: the next one
    // may be drawn at another level, and this hides the crack.)
    let has = |p: I64Vec3| {
        let within = p.cmpge(I64Vec3::ZERO).all() && p.cmplt(n).all();
        within.then(|| is[index(p)]).flatten()
    };
    // For each face which way it looks, and the ways its `u` and `v` go.
    const X: I64Vec3 = I64Vec3::X;
    const Y: I64Vec3 = I64Vec3::Y;
    const Z: I64Vec3 = I64Vec3::Z;
    for (face, out, us, vs) in [
        (0, X, Y, Z),
        (1, -X, Y, Z),
        (2, Y, Z, X),
        (3, -Y, Z, X),
        (4, Z, X, Y),
        (5, -Z, X, Y),
    ] {
        let (nu, nv, deep) = (n.dot(us), n.dot(vs), n.dot(out).abs());
        let along = out.abs();
        for d in 0..deep {
            let of = |u: i64, v: i64| along * d + us * u + vs * v;
            let mut shown: Vec<Option<Colour>> = (0..nu * nv)
                .map(|k| {
                    let p = of(k % nu, k / nu);
                    has(p).filter(|_| has(p + out).is_none())
                })
                .collect();
            for (u, v) in (0..nv).flat_map(|v| (0..nu).map(move |u| (u, v))) {
                let Some(c) = shown[(u + v * nu) as usize] else {
                    continue;
                };
                let same = |u: i64, v: i64| shown[(u + v * nu) as usize] == Some(c);
                let w = (u..nu).take_while(|&u| same(u, v)).count() as i64;
                let h = (v..nv)
                    .take_while(|&v| (u..u + w).all(|u| same(u, v)))
                    .count() as i64;
                for (u, v) in (v..v + h).flat_map(|v| (u..u + w).map(move |u| (u, v))) {
                    shown[(u + v * nu) as usize] = None;
                }
                let front = if face % 2 == 0 { along } else { I64Vec3::ZERO };
                let p = ((lo + of(u, v) + front) * 2).as_ivec3();
                put(quads, p.to_array(), 2 * w as i32, 2 * h as i32, face, c.0);
            }
        }
    }
}
