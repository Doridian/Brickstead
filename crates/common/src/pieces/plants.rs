//! Trunks, flowers, grass and what grows under water.

use super::*;

/// A flower on a 1×1 plate: four rounded petals round the middle.
pub(super) fn flower(name: &str) -> BrickShape {
    let c = S / 2;
    // Petals out to the corners' middles, pinched between.
    let star: Vec<(i32, i32)> = vec![
        (c, c + 5),
        (c + 2, c + 2),
        (c + 5, c),
        (c + 2, c - 2),
        (c, c - 5),
        (c - 2, c - 2),
        (c - 5, c),
        (c - 2, c + 2),
    ];
    // A little cup: petals splay up from a narrower base.
    let base: Vec<(i32, i32)> = star
        .iter()
        .map(|&(x, z)| (c + (x - c) / 2, c + (z - c) / 2))
        .collect();
    let mut faces = loft(c, c, &[(0, base), (P - 1, star.clone())]);
    // The middle: a little round boss.
    let mid = round(c, c, 2);
    faces.extend(loft(c, c, &[(P - 1, mid.clone()), (P, mid)]));
    special(
        name,
        vec![bx(0, 0, 0, S, P, S)],
        vec![bx(3, 0, 3, 7, P, 7)],
        faces,
        connectors(1, 1, None, true),
    )
}

/// `s`, giving way to what walks into it and bending in the wind.
pub(super) fn soft(mut s: BrickShape, sway: Sway) -> BrickShape {
    s.sway = Some(sway);
    s
}

/// A trunk's outline, half-width `r`: ten ribs with grooves between them,
/// `deep` units deep.
fn ribbed(cx: i32, cz: i32, r: i32, deep: i32) -> Vec<(i32, i32)> {
    // Cosines and sines of 0, 18, 36, 54 and 72 degrees, in thousandths.
    const QUARTER: [(i32, i32); 5] = [(1000, 0), (951, 309), (809, 588), (588, 809), (309, 951)];
    (0..20)
        .map(|k| {
            let r = if k % 2 == 0 { r } else { r - deep };
            let (x, z) = QUARTER[k as usize % 5];
            let of = |v: i32| (r * v + 500) / 1000;
            let (x, z) = (0..k / 5).fold((of(x), of(z)), |(x, z), _| (-z, x));
            (cx + x, cz + z)
        })
        .collect()
}

/// A course of a tree's trunk, `studs` across (2 or 4): round and ribbed,
/// the ribs running on from one course to the next.
pub(super) fn trunk(name: &str, studs: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let ring = ribbed(c, c, c, if studs == 4 { 3 } else { 2 });
    let mut joints = connectors(studs, studs, Some(B), true);
    // (Inside its grooves: what it hides can't be seen past it.)
    let mut solid = vec![bx(4, 0, 4, w - 4, B, w - 4)];
    if studs == 4 {
        // Round, so without the corner studs.
        joints.retain(|j| (j.pos.x - c).abs() < 10 || (j.pos.z - c).abs() < 10);
        solid = vec![
            bx(4, 0, 14, w - 4, B, w - 14),
            bx(14, 0, 4, w - 14, B, w - 4),
        ];
    }
    special(
        name,
        vec![bx(0, 0, 0, w, B, w)],
        solid,
        loft(c, c, &[(0, ring.clone()), (B, ring)]),
        joints,
    )
}

/// The foot of a 2 × 2 trunk: its first course, with roots running out
/// from it a stud all round.
pub(super) fn trunk_base(name: &str) -> BrickShape {
    let p = IVec3::new;
    let c = 2 * S;
    let ring = ribbed(c, c, S, 2);
    let mut faces = loft(c, c, &[(0, ring.clone()), (B, ring)]);
    // Two roots each way, splaying apart, out of one along +x.
    let root = |side: i32| {
        let ridge = (p(8, 9, 3 * side), p(19, 1, 7 * side));
        let near = (p(8, 0, 0), p(17, 0, 4 * side));
        let far = (p(7, 0, 7 * side), p(16, 0, 8 * side));
        [
            ([near.0, near.1, ridge.1, ridge.0], p(1, 8, -side * 12)),
            ([far.0, far.1, ridge.1, ridge.0], p(1, 8, side * 12)),
        ]
    };
    for turn in 0..4 {
        let spin = |v: IVec3| (0..turn).fold(v, |v, _| p(-v.z, v.y, v.x));
        for side in [-1, 1] {
            for (corners, out) in root(side) {
                let at = corners.map(|v| spin(v) + p(c, 0, c));
                // (Not flat, so as two triangles.)
                let [a, b, d, e] = at;
                faces.push(ShapeFace::facing([a, b, d, d], 0, spin(out)));
                faces.push(ShapeFace::facing([a, d, e, e], 0, spin(out)));
            }
        }
    }
    // Held by the four studs under its middle.
    let middle = |j: &Connector| (j.pos.x - c).abs() < S && (j.pos.z - c).abs() < S;
    let joints = connectors(4, 4, Some(B), true)
        .into_iter()
        .filter(middle)
        .collect();
    special(
        name,
        vec![
            bx(S, 0, S, 3 * S, B, 3 * S),
            bx(0, 0, S, 4 * S, 3 * P - 2, 3 * S),
            bx(S, 0, 0, 3 * S, 3 * P - 2, 4 * S),
        ],
        vec![bx(S + 4, 0, S + 4, 3 * S - 4, B, 3 * S - 4)],
        faces,
        joints,
    )
}

/// A course of a palm's trunk: widening up to a rough lip, where an old
/// leaf came off, so they stack in rings.
pub(super) fn palm_trunk(name: &str) -> BrickShape {
    let (w, c) = (2 * S, S);
    special(
        name,
        vec![bx(0, 0, 0, w, B, w)],
        vec![bx(4, 0, 4, 16, B, 16)],
        loft(
            c,
            c,
            &[
                (0, round(c, c, 7)),
                (B - 3, round(c, c, 10)),
                (B, round(c, c, 9)),
            ],
        ),
        connectors(2, 2, Some(B), true),
    )
}

/// A course of a cactus: eight ribs round a stem, with pale spines standing
/// out from each.
pub(super) fn cactus(name: &str) -> BrickShape {
    let (w, c) = (2 * S, S);
    // A quarter of its outline from the middle: a rib, a groove, a rib on
    // the slant, a groove; and which way each rib sticks out.
    let quarter = [(9, 0), (5, 2), (6, 6), (2, 5)];
    let turned = |p: (i32, i32), k: usize| (0..k).fold(p, |(x, z), _| (-z, x));
    let ring: Vec<(i32, i32)> = (0..4)
        .flat_map(|k| quarter.map(|p| turned(p, k)))
        .map(|(x, z)| (c + x, c + z))
        .collect();
    let mut faces = loft(c, c, &[(0, ring.clone()), (B, ring)]);
    let stem = faces.len();
    for k in 0..4 {
        for (rib, tip, across, low) in [((9, 0), (10, 0), (0, 1), 2), ((6, 6), (9, 9), (-1, 1), 4)]
        {
            let at = |(x, z): (i32, i32), y| {
                let (x, z) = turned((x, z), k);
                IVec3::new(c + x, y, c + z)
            };
            for y in [low, low + 6] {
                // One up and one down, from the same tuft.
                for (from, to) in [(y, y + 2), (y + 1, y - 1)] {
                    let (a, b, t) = (at(rib, from), at(rib, from + 1), at(tip, to));
                    let side = at(across, 0) - at((0, 0), 0);
                    both_sides(&mut faces, [a, b, t, t], side);
                }
            }
        }
    }
    let mut colours = vec![None; stem];
    colours.resize(faces.len(), Some(c::CREAM));
    let mut s = special(
        name,
        vec![bx(0, 0, 0, w, B, w)],
        vec![bx(5, 0, 5, 15, B, 15)],
        faces,
        connectors(2, 2, Some(B), true),
    );
    s.face_own = colours;
    s
}

/// Blades of grass standing round a stud, which shows between them:
/// a brick high, or a couple and a half, arching over.
pub(super) fn grass(name: &str, tall: bool) -> BrickShape {
    let p = IVec3::new;
    // Each blade's foot, which way it's flat (a step along its width), how
    // high it stands and where its tip has got to.
    type Blade = ((i32, i32), (i32, i32), i32, (i32, i32));
    let blades: &[Blade] = if tall {
        &[
            ((2, 3), (1, -1), 26, (0, 1)),
            ((8, 3), (1, 1), 30, (10, 0)),
            ((8, 8), (1, -1), 24, (9, 10)),
            ((3, 8), (1, 1), 29, (1, 10)),
            ((5, 1), (1, 0), 20, (6, 0)),
            ((1, 6), (0, 1), 22, (0, 7)),
        ]
    } else {
        &[
            ((2, 3), (1, -1), 9, (0, 1)),
            ((8, 3), (1, 1), 12, (10, 1)),
            ((8, 8), (1, -1), 8, (10, 9)),
            ((3, 8), (1, 1), 11, (1, 10)),
            ((5, 1), (1, 0), 7, (5, 0)),
            ((9, 5), (0, 1), 10, (10, 6)),
        ]
    };
    let h = blades.iter().map(|b| b.2).max().expect("it has blades");
    let mut faces = Vec::new();
    for &((x, z), (dx, dz), top, (tx, tz)) in blades {
        let out = p(-dz, 0, dx);
        let foot = (p(x - dx, 0, z - dz), p(x + dx, 0, z + dz));
        let tip = p(tx, top, tz);
        if tall {
            // Upright to half way, then over.
            let mid = p(0, top / 2, 0);
            let (a, b) = (foot.0 + mid, foot.1 + mid);
            both_sides(&mut faces, [foot.0, foot.1, b, a], out);
            both_sides(&mut faces, [a, b, tip, tip], out);
        } else {
            both_sides(&mut faces, [foot.0, foot.1, tip, tip], out);
        }
    }
    special(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        Vec::new(),
        faces,
        connectors(1, 1, None, true),
    )
}

/// A stem up from a stud to `top`, with a leaf either side.
pub(super) fn stem(top: i32) -> Vec<ShapeFace> {
    let p = IVec3::new;
    let c = S / 2;
    let mut faces = Vec::new();
    for (dx, dz) in [(1, 0), (0, 1)] {
        let d = p(dx, 0, dz);
        let (a, b) = (p(c, 0, c), p(c, top, c));
        both_sides(&mut faces, [a - d, a + d, b + d, b - d], p(dz, 0, dx));
    }
    for side in [-1, 1] {
        let foot = p(c, 1, c);
        both_sides(
            &mut faces,
            [
                foot,
                foot + p(side * 3, 3, -1),
                foot + p(side * 5, 7, side),
                foot + p(side * 2, 5, 1),
            ],
            p(-side, 2, 0),
        );
    }
    faces
}

/// A flower's `faces`: those of its green stem, its petals in the brick's
/// colour, then its middle, if it has one, yellow.
fn bloom(name: &str, h: i32, parts: [Vec<ShapeFace>; 3]) -> BrickShape {
    let own = [Some(c::GREEN), None, Some(c::YELLOW)];
    let colours = parts
        .iter()
        .zip(own)
        .flat_map(|(f, colour)| std::iter::repeat_n(colour, f.len()))
        .collect();
    let mut s = special(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        Vec::new(),
        parts.concat(),
        connectors(1, 1, None, true),
    );
    s.face_own = colours;
    s
}

/// A flower on a stem: petals round a yellow middle, facing up.
pub(super) fn tall_flower(name: &str) -> BrickShape {
    let (m, h) = (S / 2, B + P + 1);
    let y = h - 3;
    let p = IVec3::new;
    let mut petals = Vec::new();
    // Eight, pinched between.
    let ring = [
        (5, 0),
        (4, 4),
        (0, 5),
        (-4, 4),
        (-5, 0),
        (-4, -4),
        (0, -5),
        (4, -4),
    ];
    for (k, &(x, z)) in ring.iter().enumerate() {
        let (nx, nz) = ring[(k + 1) % ring.len()];
        let (lx, lz) = ring[(k + 7) % ring.len()];
        let mid = p(m, y, m);
        let side = |ox: i32, oz: i32| p(m + (x + ox) * 3 / 8, y + 1, m + (z + oz) * 3 / 8);
        let tip = p(m + x, y + 2, m + z);
        both_sides(
            &mut petals,
            [mid, side(lx, lz), tip, side(nx, nz)],
            IVec3::Y,
        );
    }
    let eye = round(m, m, 2);
    let middle = loft(m, m, &[(y + 1, eye.clone()), (h, eye)]);
    bloom(name, h, [stem(y), petals, middle])
}

/// A tulip: a closed cup of petals on a stem.
pub(super) fn tulip(name: &str) -> BrickShape {
    let (m, h) = (S / 2, B + 2 * P);
    let y = h - 8;
    let cup = loft(
        m,
        m,
        &[
            (y, octagon(m, m, 1, 0)),
            (y + 3, octagon(m, m, 4, 2)),
            (h - 1, octagon(m, m, 3, 1)),
        ],
    );
    // Points round the rim.
    let mut petals = cup;
    for (dx, dz) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
        let at = IVec3::new(m + 3 * dx, h - 1, m + 3 * dz);
        let along = IVec3::new(dz, 0, dx) * 2;
        let tip = at + IVec3::Y;
        both_sides(
            &mut petals,
            [at - along, at + along, tip, tip],
            IVec3::new(dx, 0, dz),
        );
    }
    bloom(name, h, [stem(y), petals, Vec::new()])
}

/// A palm leaf: a 1×1 base that clips onto a stud, and a long frond
/// drooping three studs out along +Z.
pub(super) fn palm_leaf(name: &str) -> BrickShape {
    let h = 3 * P;
    let base = bx(0, h - P, 0, S, h, S);
    let mut faces = loft(
        S / 2,
        S / 2,
        &[
            (h - P, round(S / 2, S / 2, S / 2)),
            (h, round(S / 2, S / 2, S / 2)),
        ],
    );
    // The frond's spine, sampled from the base out to the tip.
    let spine = [
        (S, h, 4),
        (2 * S, h - 2, 5),
        (3 * S, h - 5, 5),
        (4 * S - 2, h - 10, 0),
    ];
    let p = IVec3::new;
    let mut left = vec![p(S / 2 - 3, h, S / 2)];
    let mut right = vec![p(S / 2 + 3, h, S / 2)];
    for &(z, y, half) in &spine {
        left.push(p(S / 2 - half, y, z));
        right.push(p(S / 2 + half, y, z));
    }
    for k in 0..left.len() - 1 {
        let quad = [left[k], right[k], right[k + 1], left[k + 1]];
        let quad = if quad[2] == quad[3] {
            [quad[0], quad[1], quad[2], quad[2]]
        } else {
            quad
        };
        let along = (left[k + 1] + right[k + 1]) - (left[k] + right[k]);
        let up = along.cross(IVec3::X).abs() * IVec3::new(0, 1, 0);
        both_sides(&mut faces, quad, up.max(IVec3::Y));
    }
    special(
        name,
        vec![base, bx(0, 0, S, S, h, 4 * S)],
        vec![base],
        faces,
        vec![Connector {
            pos: p(S / 2, h - P, S / 2),
            dir: Dir::NegY,
            kind: ConnectorKind::AntiStud,
        }],
    )
}

/// Thin blades fanning up from a 1×1 plate: grass, or a small plant.
pub(super) fn tuft(name: &str) -> BrickShape {
    let h = 2 * B;
    let c = S / 2;
    let p = IVec3::new;
    let mut faces = loft(c, c, &[(0, round(c, c, 4)), (P, round(c, c, 4))]);
    let blades = [
        (1, 0, h, 1),
        (-1, 1, h - 6, 2),
        (0, -1, h - 3, 3),
        (1, 1, h - 9, 2),
        (-1, -1, h - 4, 1),
    ];
    for &(dx, dz, top, lean) in &blades {
        let (bx0, bz0) = (c + dx, c + dz);
        let tip = p(bx0 + dx * lean, top, bz0 + dz * lean + lean);
        let a = p(bx0 - 1, P, bz0);
        let b = p(bx0 + 1, P, bz0);
        both_sides(&mut faces, [a, b, tip, tip], p(0, 0, 1));
    }
    special(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        vec![bx(2, 0, 2, 8, P, 8)],
        faces,
        connectors(1, 1, None, true),
    )
}

/// A fern: eight fronds arching out from a little boss on a 2×2 base,
/// their tips drooping to the corners and sides.
pub(super) fn fern(name: &str) -> BrickShape {
    let h = B + P;
    let c = S;
    let p = IVec3::new;
    let mut faces = loft(c, c, &[(0, round(c, c, 3)), (P, round(c, c, 3))]);
    let dirs = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    for (k, &(dx, dz)) in dirs.iter().enumerate() {
        // Diagonal fronds reach as far out as the straight ones.
        let (mid, tip) = if dx != 0 && dz != 0 { (4, 6) } else { (5, 9) };
        let top = if k % 2 == 0 { h } else { h - 3 };
        let (px, pz) = (-dz, dx);
        let at = |r: i32, y: i32, w: i32| p(c + dx * r + px * w, y, c + dz * r + pz * w);
        let (bl, br) = (at(1, P, -1), at(1, P, 1));
        let (ml, mr) = (at(mid, top, -2), at(mid, top, 2));
        let end = at(tip, P + 2, 0);
        both_sides(&mut faces, [bl, br, mr, ml], p(0, 1, 0));
        both_sides(&mut faces, [ml, mr, end, end], p(0, 1, 0));
    }
    special(
        name,
        vec![bx(0, 0, 0, 2 * S, h, 2 * S)],
        vec![bx(4, 0, 4, 16, P, 16)],
        faces,
        connectors(2, 2, None, true),
    )
}

/// A vine: a leafy strand hanging four bricks down from a clip on top,
/// which plugs into the underside of a branch or a canopy.
pub(super) fn vine(name: &str) -> BrickShape {
    let h = 4 * B;
    let c = S / 2;
    let p = IVec3::new;
    let mut faces = loft(c, c, &[(h - P, round(c, c, 3)), (h, round(c, c, 3))]);
    let sway = [0, 2, 3, 1, -2, -3, -1, 1, 2];
    let step = (h - P) / (sway.len() as i32 - 1);
    for k in 0..sway.len() - 1 {
        let (y1, y0) = (h - P - k as i32 * step, h - P - (k as i32 + 1) * step);
        let (x1, x0) = (c + sway[k], c + sway[k + 1]);
        let quad = [
            p(x1, y1, c - 1),
            p(x1, y1, c + 1),
            p(x0, y0, c + 1),
            p(x0, y0, c - 1),
        ];
        both_sides(&mut faces, quad, p(1, 0, 0));
        // A leaf off alternate sides, pointing down and out.
        let side = if k % 2 == 0 { 1 } else { -1 };
        let leaf = [
            p(x1, y1, c + side),
            p(x0, y0 + 1, c + side),
            p(x0 + side, y0 + 2, c + side * 4),
            p(x0 + side, y0 + 2, c + side * 4),
        ];
        both_sides(&mut faces, leaf, p(1, 0, 0));
    }
    special(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        vec![bx(2, h - P, 2, 8, h, 8)],
        faces,
        connectors(1, 1, Some(h), false),
    )
}

/// Seaweed: a ribbon swaying up from a 1×1 plate.
pub(super) fn seaweed(name: &str) -> BrickShape {
    let h = 4 * B;
    let c = S / 2;
    let p = IVec3::new;
    let mut faces = loft(c, c, &[(0, round(c, c, 4)), (P, round(c, c, 4))]);
    let sway = [0, 3, 4, 1, -3, -4, -1, 2];
    let step = (h - P) / (sway.len() as i32 - 1);
    for k in 0..sway.len() - 1 {
        let (y0, y1) = (P + k as i32 * step, P + (k as i32 + 1) * step);
        let (x0, x1) = (c + sway[k], c + sway[k + 1]);
        let w = |k: usize| 3 - (k as i32 * 2 / sway.len() as i32);
        let quad = [
            p(x0, y0, c - w(k)),
            p(x0, y0, c + w(k)),
            p(x1, y1, c + w(k + 1)),
            p(x1, y1, c - w(k + 1)),
        ];
        both_sides(&mut faces, quad, p(1, 0, 0));
    }
    special(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        vec![bx(2, 0, 2, 8, P, 8)],
        faces,
        connectors(1, 1, None, true),
    )
}

/// A coral fan: a flat, lobed fan two studs wide standing on a 1×2 plate.
pub(super) fn coral_fan(name: &str) -> BrickShape {
    let (w, h) = (2 * S, 2 * B + P);
    let p = IVec3::new;
    let z = S / 2;
    let mut faces = Vec::new();
    // The plate: a rounded 1×2 strip.
    let strip = vec![(18, 8), (18, 2), (2, 2), (2, 8)];
    faces.extend(loft(S, z, &[(0, strip.clone()), (P, strip)]));
    // Lobes round the top, as triangles from the foot.
    let foot = p(S, P, z);
    let rim = [
        (1, P + 6),
        (2, P + 14),
        (5, h - 2),
        (10, h),
        (15, h - 2),
        (18, P + 14),
        (19, P + 6),
    ];
    for k in 0..rim.len() - 1 {
        let (a, b) = (rim[k], rim[k + 1]);
        both_sides(
            &mut faces,
            [foot, p(a.0, a.1, z), p(b.0, b.1, z), p(b.0, b.1, z)],
            p(0, 0, 1),
        );
    }
    special(
        name,
        vec![bx(0, 0, 0, w, h, S)],
        vec![bx(2, 0, 2, w - 2, P, S - 2)],
        faces,
        vec![
            Connector {
                pos: p(S / 2, 0, z),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            },
            Connector {
                pos: p(S + S / 2, 0, z),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            },
        ],
    )
}
