//! Special pieces that aren't boxes: round bricks and cones, domes,
//! flowers, leaves, crystals, coral, seaweed, coins and bars, tiles and
//! the like. Most are found out in the world (and picked up with a middle
//! click) rather than in the hotbar.
//!
//! Round shapes are octagons whose corners sit on whole units: a ring is
//! traced around a centre with its straight sides chamfered.

use glam::IVec3;

use crate::colour as c;
use crate::lattice::{UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use crate::orientation::Dir;
use crate::shape::{BrickShape, Colour, Connector, ConnectorKind, Paint, ShapeFace};

const S: i32 = UNITS_PER_STUD;
const P: i32 = UNITS_PER_PLATE;
const B: i32 = UNITS_PER_BRICK;

/// An octagon around (cx, cz) with half-width `r` and corners cut by
/// `cut` (about 0.3 r looks round), as (x, z) corners counter-clockwise
/// seen from above. `r` 0 is a point.
fn octagon(cx: i32, cz: i32, r: i32, cut: i32) -> Vec<(i32, i32)> {
    if r == 0 {
        return vec![(cx, cz)];
    }
    let (a, b) = (r, r - cut);
    vec![
        (cx + b, cz + a),
        (cx + a, cz + b),
        (cx + a, cz - b),
        (cx + b, cz - a),
        (cx - b, cz - a),
        (cx - a, cz - b),
        (cx - a, cz + b),
        (cx - b, cz + a),
    ]
}

/// A round outline of half-width `r` (in units, for a ring around a
/// centre).
fn round(cx: i32, cz: i32, r: i32) -> Vec<(i32, i32)> {
    octagon(cx, cz, r, (r * 3 + 5) / 10)
}

/// The faces of a solid of revolution: rings (height, outline) from the
/// bottom up, each outline the same number of corners or a single point,
/// joined by side faces; capped below and above if the end rings aren't
/// points. Faces face away from the vertical axis through (cx, cz).
fn loft(cx: i32, cz: i32, rings: &[(i32, Vec<(i32, i32)>)]) -> Vec<ShapeFace> {
    let axis = |y: i32| IVec3::new(cx, y, cz);
    let mut faces = Vec::new();
    for w in rings.windows(2) {
        let ((y0, lo), (y1, hi)) = (&w[0], &w[1]);
        let n = lo.len().max(hi.len());
        let at = |ring: &[(i32, i32)], y: i32, i: usize| {
            let (x, z) = ring[i % ring.len()];
            IVec3::new(x, y, z)
        };
        for i in 0..n {
            let (a, b) = (at(lo, *y0, i), at(lo, *y0, i + 1));
            let (c, d) = (at(hi, *y1, i + 1), at(hi, *y1, i));
            let mid = (a + b + c + d) / 4;
            let out = mid - axis(mid.y);
            let corners = if a == b {
                [a, c, d, d]
            } else if c == d {
                [a, b, c, c]
            } else {
                [a, b, c, d]
            };
            faces.push(ShapeFace::facing(corners, 0, out));
        }
    }
    let cap = |faces: &mut Vec<ShapeFace>, y: i32, ring: &[(i32, i32)], out: IVec3| {
        if ring.len() < 3 {
            return;
        }
        let c = axis(y);
        for i in 0..ring.len() {
            let (x0, z0) = ring[i];
            let (x1, z1) = ring[(i + 1) % ring.len()];
            let (a, b) = (IVec3::new(x0, y, z0), IVec3::new(x1, y, z1));
            faces.push(ShapeFace::facing([c, a, b, b], 0, out));
        }
    };
    let (y, ring) = &rings[0];
    cap(&mut faces, *y, ring, IVec3::NEG_Y);
    let (y, ring) = &rings[rings.len() - 1];
    cap(&mut faces, *y, ring, IVec3::Y);
    faces
}

/// Studs on top (at height `y`) and anti-studs underneath (at 0) over a
/// footprint of studs, as chosen.
fn connectors(sx: i32, sz: i32, top: Option<i32>, bottom: bool) -> Vec<Connector> {
    let mut out = Vec::new();
    for x in 0..sx {
        for z in 0..sz {
            let (cx, cz) = (x * S + S / 2, z * S + S / 2);
            if let Some(y) = top {
                out.push(Connector {
                    pos: IVec3::new(cx, y, cz),
                    dir: Dir::PosY,
                    kind: ConnectorKind::Stud,
                });
            }
            if bottom {
                out.push(Connector {
                    pos: IVec3::new(cx, 0, cz),
                    dir: Dir::NegY,
                    kind: ConnectorKind::AntiStud,
                });
            }
        }
    }
    out
}

/// A shape drawn as `faces`, occupying `boxes`, with `solid` hiding
/// neighbours' faces and carrying its studs.
fn special(
    name: &str,
    boxes: Vec<UnitBox>,
    solid: Vec<UnitBox>,
    faces: Vec<ShapeFace>,
    connectors: Vec<Connector>,
) -> BrickShape {
    let mut s = BrickShape::new(name, boxes, connectors);
    s.solid = solid;
    s.faces = faces;
    s
}

fn bx(x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) -> UnitBox {
    UnitBox::new(IVec3::new(x0, y0, z0), IVec3::new(x1, y1, z1))
}

/// Both sides of a thin flat piece: the face as given and its back.
fn both_sides(faces: &mut Vec<ShapeFace>, corners: [IVec3; 4], normal: IVec3) {
    faces.push(ShapeFace::facing(corners, 0, normal));
    faces.push(ShapeFace::facing(corners, 0, -normal));
}

/// A round brick or plate `studs` across (1 or 2), `h` tall, with studs.
fn round_brick(name: &str, studs: i32, h: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let ring = round(c, c, c);
    // The square inside the round carries the studs and hides neighbours.
    let inset = (w * 3 + 10) / 20;
    special(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        vec![bx(inset, 0, inset, w - inset, h, w - inset)],
        loft(c, c, &[(0, ring.clone()), (h, ring)]),
        connectors(studs, studs, Some(h), true),
    )
}

/// A cone `studs` across (1 or 2), `h` tall, up to a flat top `top_r`
/// across (half-width), with a stud there for the small one.
fn cone(name: &str, studs: i32, h: i32, top_r: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let top = if studs == 1 { Some(h) } else { None };
    let inset = c - top_r.max(2);
    special(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        vec![
            bx(3, 0, 3, w - 3, P, w - 3),
            bx(inset, 0, inset, w - inset, h, w - inset),
        ],
        loft(c, c, &[(0, round(c, c, c)), (h, round(c, c, top_r))]),
        {
            let mut v = connectors(studs, studs, None, true);
            if let Some(y) = top {
                v.push(Connector {
                    pos: IVec3::new(c, y, c),
                    dir: Dir::PosY,
                    kind: ConnectorKind::Stud,
                });
            }
            v
        },
    )
}

/// A dome `studs` across, `h` tall: a rounded cap on anti-studs.
fn dome(name: &str, studs: i32, h: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let rings = vec![
        (0, round(c, c, c)),
        (h * 2 / 5, round(c, c, c * 9 / 10)),
        (h * 3 / 4, round(c, c, c * 3 / 5)),
        (h, round(c, c, c / 4)),
    ];
    special(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        vec![
            bx(3, 0, 3, w - 3, P, w - 3),
            bx(c / 3, 0, c / 3, w - c / 3, h * 2 / 5, w - c / 3),
        ],
        loft(c, c, &rings),
        connectors(studs, studs, None, true),
    )
}

/// A dish `studs` across: a shallow bowl open to the sky, on a stem.
fn dish(name: &str, studs: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let h = B;
    // A stem as wide as the 2 × 2 studs it stands on.
    let stem = round(c, c, S - 1);
    let mut faces = loft(c, c, &[(0, stem.clone()), (P, stem)]);
    // The bowl: outside from the stem's top out to the rim, inside back
    // down to a shallow middle.
    let outer = [
        (P, round(c, c, S - 1)),
        (h * 2 / 3, round(c, c, c * 3 / 4)),
        (h, round(c, c, c)),
    ];
    for w2 in outer.windows(2) {
        faces.extend(
            loft(c, c, &[w2[0].clone(), w2[1].clone()])
                .into_iter()
                .filter(|f| {
                    // Sides only: drop the caps the pair would get.
                    f.corners.iter().map(|v| v.y).min() != f.corners.iter().map(|v| v.y).max()
                }),
        );
    }
    let inner = [
        (h, round(c, c, c - 1)),
        (h * 5 / 6, round(c, c, c / 2)),
        (h * 2 / 3, round(c, c, 0)),
    ];
    for w2 in inner.windows(2) {
        // Seen from above: facing in towards the axis and up.
        for f in loft(c, c, &[w2[1].clone(), w2[0].clone()]) {
            let [a, b, cc, d] = f.corners;
            let flat =
                [a, b, cc, d].iter().map(|v| v.y).min() == [a, b, cc, d].iter().map(|v| v.y).max();
            if !flat {
                faces.push(ShapeFace::facing(
                    [a, b, cc, d],
                    0,
                    IVec3::new(c, 4 * h, c) - (a + cc) / 2,
                ));
            }
        }
    }
    // The rim: a thin ring between outside and inside.
    let (o, i) = (round(c, c, c), round(c, c, c - 1));
    for k in 0..o.len() {
        let n = (k + 1) % o.len();
        let v = |(x, z): (i32, i32)| IVec3::new(x, h, z);
        faces.push(ShapeFace::facing(
            [v(o[k]), v(o[n]), v(i[n]), v(i[k])],
            0,
            IVec3::Y,
        ));
    }
    special(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        vec![bx(c - S + 3, 0, c - S + 3, c + S - 3, P, c + S - 3)],
        faces,
        // Held by the middle 2 × 2 studs under it.
        [(-1, -1), (1, -1), (-1, 1), (1, 1)]
            .into_iter()
            .map(|(i, k)| Connector {
                pos: IVec3::new(c + i * S / 2, 0, c + k * S / 2),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            })
            .collect(),
    )
}

/// A flower on a 1×1 plate: four rounded petals round the middle.
fn flower(name: &str) -> BrickShape {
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

/// A palm leaf: a 1×1 base that clips onto a stud, and a long frond
/// drooping three studs out along +Z.
fn palm_leaf(name: &str) -> BrickShape {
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
fn tuft(name: &str) -> BrickShape {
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
fn fern(name: &str) -> BrickShape {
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
fn vine(name: &str) -> BrickShape {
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
fn seaweed(name: &str) -> BrickShape {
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
fn coral_fan(name: &str) -> BrickShape {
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

/// A crystal `studs` across: an octagonal prism up to a point.
fn crystal(name: &str, studs: i32, h: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let r = c - 1;
    let body = h * 2 / 3;
    let rings = vec![
        (0, round(c, c, r * 4 / 5)),
        (body / 3, round(c, c, r)),
        (body, round(c, c, r * 4 / 5)),
        (h, round(c, c, 0)),
    ];
    special(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        vec![
            bx(3, 0, 3, w - 3, P, w - 3),
            bx(c - r / 2, 0, c - r / 2, c + r / 2, body, c + r / 2),
        ],
        loft(c, c, &rings),
        connectors(studs, studs, None, true),
    )
}

/// A round coin: a thin 1×1 disc.
fn coin(name: &str) -> BrickShape {
    let c = S / 2;
    let ring = round(c, c, 4);
    special(
        name,
        vec![bx(0, 0, 0, S, 2, S)],
        vec![bx(2, 0, 2, 8, 2, 8)],
        loft(c, c, &[(0, ring.clone()), (2, ring)]),
        connectors(1, 1, None, true),
    )
}

/// A gold bar: a 1×2 plate-high block, narrower on top.
fn bar(name: &str) -> BrickShape {
    let (w, d) = (S, 2 * S);
    let p = IVec3::new;
    let bottom = [p(0, 0, 0), p(w, 0, 0), p(w, 0, d), p(0, 0, d)];
    let top = [
        p(2, P, 2),
        p(w - 2, P, 2),
        p(w - 2, P, d - 2),
        p(2, P, d - 2),
    ];
    let mut faces = vec![
        ShapeFace::facing(bottom, 0b1111, IVec3::NEG_Y),
        ShapeFace::facing(top, 0b1111, IVec3::Y),
    ];
    for k in 0..4 {
        let n = (k + 1) % 4;
        let mid = (bottom[k] + bottom[n] + top[k] + top[n]) / 4;
        faces.push(ShapeFace::facing(
            [bottom[k], bottom[n], top[n], top[k]],
            0b1111,
            mid - p(w / 2, mid.y, d / 2),
        ));
    }
    special(
        name,
        vec![bx(0, 0, 0, w, P, d)],
        vec![bx(2, 0, 2, w - 2, P, d - 2)],
        faces,
        connectors(1, 2, None, true),
    )
}

/// A smooth tile: a plate with no studs, for floors and roads.
fn tile(name: &str, sx: i32, sz: i32) -> BrickShape {
    BrickShape::new(
        name,
        vec![bx(0, 0, 0, sx * S, P, sz * S)],
        connectors(sx, sz, None, true),
    )
}

/// A fence one stud deep and four long: posts at the ends and the middle,
/// two rails between, on a plate.
fn fence(name: &str) -> BrickShape {
    let (l, h) = (4 * S, 2 * B);
    let mut boxes = vec![bx(0, 0, 3, l, P, 7)];
    for x in [0, l / 2 - 1, l - 2] {
        boxes.push(bx(x, P, 4, x + 2, h, 6));
    }
    boxes.push(bx(0, h - 6, 4, l, h - 4, 6));
    boxes.push(bx(0, P + 6, 4, l, P + 8, 6));
    // Occupies its whole stud row; drawn as its posts and rails.
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, l, h, S)],
        connectors(4, 1, None, true),
    );
    s.solid = boxes;
    s
}

/// A lamp post: a thin pole on a 1×1 plate with a lamp box on top.
fn lamp_post(name: &str) -> BrickShape {
    let h = 6 * B;
    let boxes = vec![
        bx(1, 0, 1, 9, P, 9),
        bx(4, P, 4, 6, h - P - 2, 6),
        bx(2, h - P - 2, 2, 8, h, 8),
    ];
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        connectors(1, 1, None, true),
    );
    s.solid = boxes;
    s
}

/// A 2 × 2 solar panel: a tile framed round its edge, with a cross
/// dividing it into four cells.
fn solar_panel(name: &str) -> BrickShape {
    let w = 2 * S;
    let mut boxes = vec![bx(0, 0, 0, w, P - 1, w)];
    for (x0, z0, x1, z1) in [
        (0, 0, w, 1),
        (0, w - 1, w, w),
        (0, 1, 1, w - 1),
        (w - 1, 1, w, w - 1),
        (S - 1, 1, S + 1, w - 1),
        (1, S - 1, w - 1, S + 1),
    ] {
        boxes.push(bx(x0, P - 1, z0, x1, P, z1));
    }
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(2, 2, None, true),
    );
    let n = boxes.len();
    s.solid = boxes;
    // Dark blue cells in a light grey frame.
    paint(
        s,
        |i| if i == 0 { c::DARK_BLUE } else { c::LIGHT_GREY },
        n,
        c::LIGHT_GREY,
    )
}

/// Give `s` colours of its own: `colour(i)` for each of its `n` solid
/// boxes, and `studs` for its studs.
fn paint(
    mut s: BrickShape,
    colour: impl Fn(usize) -> Colour,
    n: usize,
    studs: Colour,
) -> BrickShape {
    assert_eq!(n, s.solid.len());
    s.paint = Some(Paint {
        boxes: (0..n).map(colour).collect(),
        studs,
        gauge: Vec::new(),
    });
    s
}

/// A battery `studs` square: a brick a little lower than usual with a
/// terminal standing on it under each stud.
fn battery(name: &str, studs: i32) -> BrickShape {
    let w = studs * S;
    // The body, its front set back a unit for the gauge on it.
    let mut boxes = vec![bx(0, 0, 1, w, B - 2, w)];
    for x in 0..studs {
        for z in 0..studs {
            boxes.push(bx(x * S + 2, B - 2, z * S + 2, x * S + 8, B, z * S + 8));
        }
    }
    let terminals = boxes.len();
    // On its front, a battery drawn in white: a frame with a nub, and
    // inside it the segments of its gauge, lit as far as it's full. On
    // a small one it stands up (filling from the bottom), on a big one
    // it lies (filling from the left, its nub on the right).
    let (frame, segments) = if studs == 1 {
        (
            vec![
                bx(2, 0, 0, 8, 1, 1),
                bx(2, 1, 0, 3, 9, 1),
                bx(7, 1, 0, 8, 9, 1),
                bx(2, 9, 0, 8, 10, 1),
                // The nub, above the body (the terminals are further in).
                bx(4, 10, 0, 6, 11, 1),
            ],
            (0..4).map(|k| bx(3, 1 + 2 * k, 0, 7, 3 + 2 * k, 1)).collect::<Vec<_>>(),
        )
    } else {
        (
            // Seen from the front, +x is to the left: the nub at low x is
            // on the right, and it fills from high x.
            vec![
                bx(4, 1, 0, 18, 2, 1),
                bx(4, 8, 0, 18, 9, 1),
                bx(17, 2, 0, 18, 8, 1),
                bx(4, 2, 0, 5, 8, 1),
                bx(3, 3, 0, 4, 7, 1),
            ],
            (0..4).map(|k| bx(14 - 3 * k, 2, 0, 17 - 3 * k, 8, 1)).collect::<Vec<_>>(),
        )
    };
    boxes.extend(frame);
    let gauge_at = boxes.len();
    boxes.extend(segments);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, B, w)],
        connectors(studs, studs, Some(B), true),
    );
    let n = boxes.len();
    s.solid = boxes;
    // Black, with metal terminals and a white battery on its front.
    let mut s = paint(
        s,
        |i| {
            if i == 0 {
                c::BLACK
            } else if i < terminals {
                c::METAL
            } else if i < gauge_at {
                c::WHITE
            } else {
                c::GAUGE_OFF
            }
        },
        n,
        c::METAL,
    );
    s.paint.as_mut().unwrap().gauge = (gauge_at..n).collect();
    s
}

/// A light pipe `studs` long along z: a thin rod lying in a plate's
/// height, which carries a logic signal and glows while it's on.
fn light_pipe(name: &str, studs: i32) -> BrickShape {
    let l = studs * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, P, l)],
        connectors(1, studs, None, true),
    );
    s.solid = vec![bx(3, 0, 0, 7, P, l)];
    s
}

/// A light pipe standing a brick tall.
fn light_pipe_up(name: &str) -> BrickShape {
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, B, S)],
        connectors(1, 1, Some(B), true),
    );
    s.solid = vec![bx(3, 0, 3, 7, B, 7)];
    s
}

/// A logic gate: a 2 × 2 plate with an arrow on top towards its output
/// (+z) and marks that say what it is: one pip for NOT, a bar for AND,
/// two pips for OR, three for XOR.
fn gate(name: &str, body: Colour, pips: &[(i32, i32)]) -> BrickShape {
    let w = 2 * S;
    let mut boxes = vec![
        bx(0, 0, 0, w, P - 1, w),
        // The arrow to the output, at the front: a shaft, and a head
        // narrowing a step at a time to its point.
        bx(9, P - 1, 7, 11, P, 11),
    ];
    for k in 0..6 {
        boxes.push(bx(4 + k, P - 1, 11 + k, w - 4 - k, P, 12 + k));
    }
    for &(x0, x1) in pips {
        boxes.push(bx(x0, P - 1, 3, x1, P, 6));
    }
    let marks = boxes.len();
    // Black slots along the sides it reads: its back for NOT, its left
    // and right for the rest.
    if name == "gate_not" {
        boxes.push(bx(4, P - 1, 0, 16, P, 2));
    } else {
        boxes.push(bx(0, P - 1, 7, 2, P, 17));
        boxes.push(bx(w - 2, P - 1, 7, w, P, 17));
    }
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(2, 2, None, true),
    );
    let n = boxes.len();
    s.solid = boxes;
    // A colour for each kind, marked in white, with black input slots.
    paint(
        s,
        |i| match i {
            0 => body,
            i if i < marks => c::WHITE,
            _ => c::BLACK,
        },
        n,
        body,
    )
}

/// A switch: a 1 × 2 plate with a lever, back (off) or forward (on).
fn switch(name: &str, on: bool) -> BrickShape {
    let (w, l) = (S, 2 * S);
    let lever = if on {
        [
            bx(3, P, 9, 7, 7, 13),
            bx(3, 7, 12, 7, 10, 16),
            bx(2, 10, 14, 8, 12, 19),
        ]
    } else {
        [
            bx(3, P, 7, 7, 7, 11),
            bx(3, 7, 4, 7, 10, 8),
            bx(2, 10, 1, 8, 12, 6),
        ]
    };
    let mut boxes = vec![bx(0, 0, 0, w, P, l), bx(2, P - 1, 6, 8, P, 14)];
    boxes.extend(lever);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, B, l)],
        connectors(1, 2, None, true),
    );
    s.solid = boxes;
    // A dark base, a black slot, a grey lever with a knob red when off
    // and lime when on.
    let knob = if on { c::LIME } else { c::RED };
    let colours = [c::DARK_GREY, c::BLACK, c::LIGHT_GREY, c::LIGHT_GREY, knob];
    paint(s, |i| colours[i], 5, c::DARK_GREY)
}

/// A daylight sensor: a 1 × 1 plate with a window on top, on while the
/// sun is up.
fn sensor(name: &str) -> BrickShape {
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, 2 * P, S)],
        connectors(1, 1, None, true),
    );
    s.solid = vec![bx(0, 0, 0, S, P, S), bx(2, P, 2, 8, P + 2, 8)];
    // A yellow window on a dark base.
    paint(s, |i| [c::DARK_GREY, c::YELLOW][i], 2, c::DARK_GREY)
}

// Turning parts (§5.5), on the 20-unit module, turning about local +Z.

const M: i32 = crate::kinetic::MODULE;

/// Axle ends at both faces of a part `len` long whose axis is at `c`.
fn axle_ends(c: (i32, i32), len: i32) -> Vec<Connector> {
    [(0, Dir::NegZ), (len, Dir::PosZ)]
        .into_iter()
        .map(|(z, dir)| Connector {
            pos: IVec3::new(c.0, c.1, z),
            dir,
            kind: ConnectorKind::Axle,
        })
        .collect()
}

fn kinetic(
    mut s: BrickShape,
    kind: crate::kinetic::KineticKind,
    c: (i32, i32),
    spins: bool,
) -> BrickShape {
    s.kinetic = Some(crate::kinetic::Kinetic {
        kind,
        pivot: IVec3::new(c.0, c.1, 0),
        spins,
    });
    s
}

/// A prism over the star-shaped outline `pts` (around `c`, in order),
/// from z 0 to `len`: its ends as fans from `c`, in colour `end` (an
/// index into the paint), and its sides in `side`.
fn prism(
    c: (i32, i32),
    pts: &[(i32, i32)],
    len: i32,
    end: u8,
    side: u8,
    faces: &mut Vec<ShapeFace>,
    paints: &mut Vec<u8>,
) {
    let mut pts: Vec<(i32, i32)> = pts.to_vec();
    pts.dedup();
    if pts.first() == pts.last() {
        pts.pop();
    }
    let n = pts.len();
    let at = |p: (i32, i32), z: i32| IVec3::new(p.0, p.1, z);
    let centre = (c.0, c.1);
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        for (z, out) in [(0, IVec3::NEG_Z), (len, IVec3::Z)] {
            faces.push(ShapeFace::facing(
                [at(centre, z), at(a, z), at(b, z), at(b, z)],
                0b10,
                out,
            ));
            paints.push(end);
        }
        let mid = IVec3::new(a.0 + b.0 - 2 * c.0, a.1 + b.1 - 2 * c.1, 0);
        faces.push(ShapeFace::facing(
            [at(a, 0), at(b, 0), at(b, len), at(a, len)],
            0b0101,
            mid,
        ));
        paints.push(side);
    }
}

/// Points round `c` at `n` angles, at radius `r(angle)`.
fn outline(c: (i32, i32), n: usize, r: impl Fn(usize) -> (f32, f32)) -> Vec<(i32, i32)> {
    (0..n)
        .map(|i| {
            let (turn, radius) = r(i);
            let a = turn * std::f32::consts::TAU;
            (
                c.0 + (radius * a.cos()).round() as i32,
                c.1 + (radius * a.sin()).round() as i32,
            )
        })
        .collect()
}

/// A gear of pitch radius `r` (its teeth reach it), `teeth` of them, a
/// module thick, in one colour.
fn gear(name: &str, r: i32, teeth: usize, colour: Colour) -> BrickShape {
    let w = 2 * r;
    let c = (r, r);
    let root = r as f32 - (r as f32 * 0.25).clamp(2.5, 3.5);
    let pts = outline(c, teeth * 4, |i| {
        let k = (i / 4) as f32;
        let (off, rad) = [
            (-0.32, root),
            (-0.14, r as f32),
            (0.14, r as f32),
            (0.32, root),
        ][i % 4];
        ((k + off) / teeth as f32, rad)
    });
    let mut faces = Vec::new();
    let mut paints = Vec::new();
    prism(c, &pts, M, 0, 0, &mut faces, &mut paints);
    let mut s = special(
        name,
        vec![bx(0, 0, 0, w, w, M)],
        vec![bx(r - 3, r - 3, 0, r + 3, r + 3, M)],
        faces,
        axle_ends(c, M),
    );
    s.face_paint = paints;
    s.paint = Some(Paint {
        boxes: vec![colour],
        studs: colour,
        gauge: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Gear(r), c, true)
}

/// A pulley of radius `r`, half a module thick: a disc with a groove
/// round its rim for a belt (§5.5), its faces in two shades so it's seen
/// to turn.
fn pulley(name: &str, r: i32, colour: Colour) -> BrickShape {
    let t = crate::kinetic::PULLEY;
    let w = 2 * r;
    let c = (r, r);
    let n = 16;
    let pts = outline(c, n, |i| (i as f32 / n as f32, r as f32));
    let mut faces = Vec::new();
    let mut paints = Vec::new();
    prism(c, &pts, t, 0, 1, &mut faces, &mut paints);
    // Every other quarter of each face darker. (The prism lays out, per
    // side: its two end sectors, then the side.)
    for (k, p) in paints.iter_mut().enumerate() {
        let (side, part) = (k / 3, k % 3);
        if part < 2 && (side * 4 / n) % 2 == 1 {
            *p = 1;
        }
    }
    let mut s = special(
        name,
        vec![bx(0, 0, 0, w, w, t)],
        vec![bx(r - 3, r - 3, 0, r + 3, r + 3, t)],
        faces,
        axle_ends(c, t),
    );
    s.face_paint = paints;
    s.paint = Some(Paint {
        boxes: vec![colour, c::DARK_GREY],
        studs: colour,
        gauge: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Pulley(r), c, true)
}

/// A wheel three modules across: a black tyre round a grey hub with four
/// dark spokes, so it's seen to turn.
fn wheel(name: &str) -> BrickShape {
    let r = 3 * M / 2;
    let c = (r, r);
    let n = 24;
    let hub = 21.0;
    let tyre = outline(c, n, |i| (i as f32 / n as f32, r as f32));
    let rim = outline(c, n, |i| (i as f32 / n as f32, hub));
    let mut faces = Vec::new();
    let mut paints = Vec::new();
    let at = |p: (i32, i32), z: i32| IVec3::new(p.0, p.1, z);
    for i in 0..n {
        let j = (i + 1) % n;
        for (z, out) in [(0, IVec3::NEG_Z), (M, IVec3::Z)] {
            // The tyre's side wall, then the hub's sector.
            faces.push(ShapeFace::facing(
                [at(rim[i], z), at(tyre[i], z), at(tyre[j], z), at(rim[j], z)],
                0b0100,
                out,
            ));
            paints.push(0);
            faces.push(ShapeFace::facing(
                [at(c, z), at(rim[i], z), at(rim[j], z), at(rim[j], z)],
                0,
                out,
            ));
            paints.push(if i % 6 < 2 { 2 } else { 1 });
        }
        let mid = IVec3::new(
            tyre[i].0 + tyre[j].0 - 2 * c.0,
            tyre[i].1 + tyre[j].1 - 2 * c.1,
            0,
        );
        faces.push(ShapeFace::facing(
            [
                at(tyre[i], 0),
                at(tyre[j], 0),
                at(tyre[j], M),
                at(tyre[i], M),
            ],
            0b0101,
            mid,
        ));
        paints.push(0);
    }
    let mut s = special(
        name,
        vec![bx(0, 0, 0, 2 * r, 2 * r, M)],
        vec![bx(r - 3, r - 3, 0, r + 3, r + 3, M)],
        faces,
        axle_ends(c, M),
    );
    s.face_paint = paints;
    s.paint = Some(Paint {
        boxes: vec![c::BLACK, c::LIGHT_GREY, c::DARK_GREY],
        studs: c::BLACK,
        gauge: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Wheel(r), c, true)
}

/// A propeller of radius `r`, half a module thick: `blades` blades round
/// a small hub, in the brick's own colour. On a vehicle it pushes along
/// its axis while it turns (§5.5).
fn propeller(name: &str, r: i32, blades: usize) -> BrickShape {
    let t = M / 2;
    let w = 2 * r;
    let c = (r, r);
    let hub = 7.0;
    // Each blade: from the hub, out to its tip and back; narrower at the
    // root than the tip, as a propeller's are seen end on.
    let shape = [(-0.07, hub), (-0.035, r as f32), (0.035, r as f32), (0.07, hub)];
    let pts = outline(c, blades * shape.len(), |i| {
        let (off, rad) = shape[i % shape.len()];
        let k = (i / shape.len()) as f32;
        // The tips' half widths as fractions of a turn, about 5 units.
        let scale = 5.0 / (std::f32::consts::TAU * r as f32 * 0.035);
        let off = if rad > hub { off * scale.min(1.0) } else { off };
        (k / blades as f32 + off, rad)
    });
    let mut faces = Vec::new();
    let mut paints = Vec::new();
    prism(c, &pts, t, 0, 0, &mut faces, &mut paints);
    let s = special(
        name,
        vec![bx(0, 0, 0, w, w, t)],
        vec![bx(r - 4, r - 4, 0, r + 4, r + 4, t)],
        faces,
        axle_ends(c, t),
    );
    kinetic(s, crate::kinetic::KineticKind::Propeller(r), c, true)
}

/// A turntable: a module cube with an axle socket and anti-studs at its
/// back and studs on its front, which turns (slowly: a worm drive inside)
/// with what drives its back, carrying round what's built on it.
fn turntable(name: &str) -> BrickShape {
    let mut connectors = axle_ends((M / 2, M / 2), M);
    connectors.truncate(1);
    for (x, y) in [(5, 5), (15, 5), (5, 15), (15, 15)] {
        connectors.push(Connector {
            pos: IVec3::new(x, y, 0),
            dir: Dir::NegZ,
            kind: ConnectorKind::AntiStud,
        });
        connectors.push(Connector {
            pos: IVec3::new(x, y, M),
            dir: Dir::PosZ,
            kind: ConnectorKind::Stud,
        });
    }
    let mut s = BrickShape::new(name, vec![bx(0, 0, 0, M, M, M)], connectors);
    s.solid = vec![
        // A grey base, a black ring, and a yellow top that turns.
        bx(0, 0, 0, M, M, 12),
        bx(1, 1, 12, M - 1, M - 1, 16),
        bx(0, 0, 16, M, M, M),
    ];
    let s = paint(
        s,
        |i| [c::LIGHT_GREY, c::BLACK, c::YELLOW][i],
        3,
        c::YELLOW,
    );
    kinetic(s, crate::kinetic::KineticKind::Turntable, (M / 2, M / 2), false)
}

/// A cross axle `modules` long: a thin grey cross, though it fills its
/// module square, so it's easy to aim at and build round.
fn axle(name: &str, modules: i32) -> BrickShape {
    let len = modules * M;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, M, M, len)],
        axle_ends((M / 2, M / 2), len),
    );
    s.solid = vec![
        bx(7, 9, 0, 13, 11, len),
        bx(9, 7, 0, 11, 9, len),
        bx(9, 11, 0, 11, 13, len),
    ];
    let s = paint(s, |_| c::LIGHT_GREY, 3, c::LIGHT_GREY);
    kinetic(s, crate::kinetic::KineticKind::Shaft, (M / 2, M / 2), true)
}

/// A motor: a module square, two long, with studs on top; while it has
/// power it turns what's on its output, at its front (-z).
fn motor(name: &str) -> BrickShape {
    let mut connectors = connectors(2, 4, Some(M), true);
    connectors.extend(axle_ends((M / 2, M / 2), 2 * M).into_iter().take(1));
    // Anti-studs on its back too, so stood on end it drives a vertical
    // axle.
    for (x, y) in [(5, 5), (15, 5), (5, 15), (15, 15)] {
        connectors.push(Connector {
            pos: IVec3::new(x, y, 2 * M),
            dir: Dir::PosZ,
            kind: ConnectorKind::AntiStud,
        });
    }
    let mut s = BrickShape::new(name, vec![bx(0, 0, 0, M, M, 2 * M)], connectors);
    // Its inputs (§5.3) are along its body, marked on its sides: lime on
    // the half nearest its output for forwards, red on the back half for
    // backwards.
    s.solid = vec![
        bx(1, 0, 4, M - 1, M, 2 * M - 8),
        bx(3, 3, 0, M - 3, M - 3, 4),
        // An orange band round its back.
        bx(0, 0, 2 * M - 8, M, M, 2 * M - 4),
        bx(0, 0, 2 * M - 4, M, M, 2 * M),
    ];
    let mut colours = vec![c::DARK_GREY, c::BLACK, c::ORANGE, c::DARK_GREY];
    for x in [0, M - 1] {
        for (z0, z1, colour) in [
            (4, 6, c::DARK_GREY),
            (6, 18, c::LIME),
            (18, 22, c::DARK_GREY),
            (22, 30, c::RED),
            (30, 2 * M - 8, c::DARK_GREY),
        ] {
            s.solid.push(bx(x, 0, z0, x + 1, M, z1));
            colours.push(colour);
        }
    }
    let s = paint(s, |i| colours[i], colours.len(), c::DARK_GREY);
    kinetic(s, crate::kinetic::KineticKind::Motor, (M / 2, M / 2), false)
}

/// A bearing: a module cube with studs, holding axles that pass through
/// its black hub.
fn bearing(name: &str) -> BrickShape {
    let mut connectors = connectors(2, 2, Some(M), true);
    connectors.extend(axle_ends((M / 2, M / 2), M));
    let mut s = BrickShape::new(name, vec![bx(0, 0, 0, M, M, M)], connectors);
    s.solid = vec![
        bx(0, 0, 0, M, 7, M),
        bx(0, 13, 0, M, M, M),
        bx(0, 7, 0, 7, 13, M),
        bx(13, 7, 0, M, 13, M),
        bx(7, 7, 0, 13, 13, M),
    ];
    let s = paint(
        s,
        |i| if i == 4 { c::BLACK } else { c::LIGHT_GREY },
        5,
        c::LIGHT_GREY,
    );
    kinetic(s, crate::kinetic::KineticKind::Shaft, (M / 2, M / 2), false)
}

/// A relay: a 2 × 2 plate that carries power while a light pipe beside
/// it is on. Copper contacts at its front and back, an orange coil in a
/// black window between.
fn relay(name: &str) -> BrickShape {
    let w = 2 * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(2, 2, None, true),
    );
    s.solid = vec![
        bx(0, 0, 0, w, P - 1, w),
        bx(2, P - 1, 1, w - 2, P, 4),
        bx(2, P - 1, w - 4, w - 2, P, w - 1),
        // The window round the coil.
        bx(4, P - 1, 6, 7, P, w - 6),
        bx(w - 7, P - 1, 6, w - 4, P, w - 6),
        bx(7, P - 1, 6, w - 7, P, 8),
        bx(7, P - 1, w - 8, w - 7, P, w - 6),
        bx(7, P - 1, 8, w - 7, P, w - 8),
    ];
    let colours = [
        c::DARK_GREY,
        c::COPPER,
        c::COPPER,
        c::BLACK,
        c::BLACK,
        c::BLACK,
        c::BLACK,
        c::ORANGE,
    ];
    paint(s, |i| colours[i], colours.len(), c::DARK_GREY)
}

/// A wire connector: a 2 × 2, two plates high, whose wire leaves from
/// the middle of its front (-z), with metal contacts round its back studs.
fn wire_connector(name: &str) -> BrickShape {
    let (w, h) = (2 * S, 2 * P);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        connectors(2, 2, Some(h), true),
    );
    s.solid = vec![
        bx(0, 0, 0, w, h, S),
        bx(0, 0, S, w, h - 1, w),
        bx(1, h - 1, S + 1, S - 1, h, w - 1),
        bx(S + 1, h - 1, S + 1, w - 1, h, w - 1),
        bx(0, h - 1, S, 1, h, w),
        bx(S - 1, h - 1, S, S + 1, h, w),
        bx(w - 1, h - 1, S, w, h, w),
        bx(1, h - 1, S, S - 1, h, S + 1),
        bx(S + 1, h - 1, S, w - 1, h, S + 1),
        bx(1, h - 1, w - 1, S - 1, h, w),
        bx(S + 1, h - 1, w - 1, w - 1, h, w),
    ];
    paint(
        s,
        |i| {
            if i == 2 || i == 3 {
                c::METAL
            } else {
                c::DARK_GREY
            }
        },
        11,
        c::DARK_GREY,
    )
}

/// A fibre holder: a 1 × 1 brick with a square hole through it front to
/// back, for a fibre's tip.
fn fiber_holder(name: &str) -> BrickShape {
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, B, S)],
        connectors(1, 1, Some(B), true),
    );
    s.solid = vec![
        bx(0, 0, 0, S, 4, S),
        bx(0, 8, 0, S, B, S),
        bx(0, 4, 0, 3, 8, S),
        bx(7, 4, 0, S, 8, S),
    ];
    paint(s, |_| c::MEDIUM_BLUE, 4, c::MEDIUM_BLUE)
}

/// A light pipe `studs` long along z that lies between two rows of
/// studs, half a stud over from them: so it meets the middle of a 2 × 2
/// gate's side. It's held by the studs along its edges.
fn pipe(name: &str, studs: i32) -> BrickShape {
    let l = studs * S;
    let mut conns = Vec::new();
    for z in 0..studs {
        for x in [0, S] {
            conns.push(Connector {
                pos: IVec3::new(x, 0, z * S + S / 2),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            });
        }
    }
    let mut s = BrickShape::new(name, vec![bx(0, 0, 0, S, P, l)], conns);
    s.solid = vec![bx(3, 0, 0, 7, P, l)];
    // A clip out to each side's studs.
    for z in 0..studs {
        let z = z * S + S / 2;
        s.solid.push(bx(0, 0, z - 1, 3, 1, z + 1));
        s.solid.push(bx(7, 0, z - 1, S, 1, z + 1));
    }
    s
}

/// A fibre hub: a 2 × 2 plate that fibres plug into at the middle of any
/// side, or on top, and light pipes meet; all of them carry one signal.
fn fiber_hub(name: &str) -> BrickShape {
    let w = 2 * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(2, 2, None, true),
    );
    s.solid = vec![
        bx(0, 0, 0, w, P - 1, w),
        // A socket on top, and a mouth at the middle of each side.
        bx(7, P - 1, 7, 13, P, 13),
        bx(8, P - 1, 0, 12, P, 2),
        bx(8, P - 1, w - 2, 12, P, w),
        bx(0, P - 1, 8, 2, P, 12),
        bx(w - 2, P - 1, 8, w, P, 12),
    ];
    paint(
        s,
        |i| if i == 0 { c::MEDIUM_BLUE } else { c::BLACK },
        6,
        c::MEDIUM_BLUE,
    )
}

/// A key sensor (§5.3): a 2 × 2 plate with a key cap on it, on while the
/// pilot of the vehicle it's built into holds its key: an arrow for W,
/// A, S and D, pointing forwards, left, back or right (`turns` quarter
/// turns left from forwards, +z); a bar on a lime cap for Space (up) and
/// on an orange one for Shift (down).
fn key_sensor(name: &str, turns: Option<u8>, cap: Colour) -> BrickShape {
    let w = 2 * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, 2 * P, w)],
        connectors(2, 2, None, true),
    );
    let top = 2 * P - 1;
    let marks: Vec<UnitBox> = match turns {
        Some(k) => {
            // An arrow forwards, turned: a shaft and a stepped head.
            let mut a = vec![bx(9, top, 5, 11, 2 * P, 10)];
            for i in 0..5 {
                a.push(bx(5 + i, top, 10 + i, w - 5 - i, 2 * P, 11 + i));
            }
            a.into_iter()
                .map(|b| {
                    let turn = |x: i32, z: i32| match k % 4 {
                        0 => (x, z),
                        1 => (w - z, x),
                        2 => (w - x, w - z),
                        _ => (z, w - x),
                    };
                    let (x0, z0) = turn(b.min.x, b.min.z);
                    let (x1, z1) = turn(b.max.x, b.max.z);
                    bx(x0.min(x1), top, z0.min(z1), x0.max(x1), 2 * P, z0.max(z1))
                })
                .collect()
        }
        None => vec![bx(5, top, 8, 15, 2 * P, 12)],
    };
    let mut boxes = vec![bx(0, 0, 0, w, P, w), bx(3, P, 3, w - 3, top, w - 3)];
    // The cap's top, round the marks: cut into the rows between them.
    let mut rows: Vec<i32> = vec![3, w - 3];
    for m in &marks {
        rows.push(m.min.z.clamp(3, w - 3));
        rows.push(m.max.z.clamp(3, w - 3));
    }
    rows.sort_unstable();
    rows.dedup();
    for r in rows.windows(2) {
        let (z0, z1) = (r[0], r[1]);
        let mut cuts: Vec<(i32, i32)> = marks
            .iter()
            .filter(|m| m.min.z <= z0 && m.max.z >= z1)
            .map(|m| (m.min.x, m.max.x))
            .collect();
        cuts.sort_unstable();
        let mut x = 3;
        for (a, b) in cuts {
            if a > x {
                boxes.push(bx(x, top, z0, a, 2 * P, z1));
            }
            x = x.max(b);
        }
        if x < w - 3 {
            boxes.push(bx(x, top, z0, w - 3, 2 * P, z1));
        }
    }
    let caps = boxes.len();
    boxes.extend(marks);
    let n = boxes.len();
    s.solid = boxes;
    paint(
        s,
        |i| match i {
            0 => c::DARK_GREY,
            i if i < caps => cap,
            _ => c::BLACK,
        },
        n,
        c::DARK_GREY,
    )
}

/// A spool of cable: not built, but held to string cables between
/// connectors (§5.4).
fn spool(name: &str, cable: Colour) -> BrickShape {
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, 2 * S, B, 2 * S)],
        connectors(2, 2, None, false),
    );
    s.connectors.clear();
    s.solid = vec![
        bx(1, 0, 1, 19, 2, 19),
        bx(4, 2, 4, 16, 10, 16),
        bx(2, 3, 2, 18, 9, 18),
        bx(1, 10, 1, 19, B, 19),
    ];
    paint(
        s,
        |i| if i == 2 { cable } else { c::REDDISH_BROWN },
        4,
        c::REDDISH_BROWN,
    )
}

/// Every special piece, to register after the plain bricks.
pub fn all() -> Vec<BrickShape> {
    vec![
        round_brick("round_brick_1x1", 1, B),
        round_brick("round_plate_1x1", 1, P),
        round_brick("round_brick_2x2", 2, B),
        round_brick("round_plate_2x2", 2, P),
        cone("cone_1x1", 1, B, 2),
        cone("cone_2x2", 2, 2 * B, 0),
        cone("cone_4x4", 4, 4 * B, 0),
        dome("dome_2x2", 2, B),
        dome("dome_4x4", 4, 2 * B),
        dish("dish_4x4", 4),
        flower("flower"),
        palm_leaf("palm_leaf"),
        tuft("plant"),
        seaweed("seaweed"),
        coral_fan("coral_fan"),
        crystal("crystal_1x1", 1, 2 * B),
        crystal("crystal_2x2", 2, 4 * B),
        coin("coin"),
        bar("gold_bar"),
        tile("tile_1x1", 1, 1),
        tile("tile_1x2", 1, 2),
        tile("tile_2x2", 2, 2),
        tile("tile_2x4", 2, 4),
        tile("tile_4x4", 4, 4),
        fence("fence_1x4"),
        lamp_post("lamp_post"),
        solar_panel("solar_panel_2x2"),
        battery("battery_1x1", 1),
        battery("battery_2x2", 2),
        light_pipe("light_pipe_1x2", 2),
        light_pipe("light_pipe_1x4", 4),
        light_pipe("light_pipe_1x8", 8),
        light_pipe_up("light_pipe_up"),
        gate("gate_not", c::RED, &[(8, 12)]),
        gate("gate_and", c::MEDIUM_BLUE, &[(4, 16)]),
        gate("gate_or", c::LIME, &[(4, 8), (12, 16)]),
        gate("gate_xor", c::ORANGE, &[(3, 6), (8, 12), (14, 17)]),
        switch("switch_off", false),
        switch("switch_on", true),
        sensor("daylight_sensor"),
        relay("relay"),
        motor("motor"),
        axle("axle_1", 1),
        axle("axle_2", 2),
        axle("axle_4", 4),
        gear("gear_small", M / 2, 8, c::TAN),
        gear("gear_large", 3 * M / 2, 24, c::LIGHT_GREY),
        wheel("wheel"),
        bearing("bearing"),
        pulley("pulley_small", M / 2, c::MEDIUM_BLUE),
        pulley("pulley_large", M, c::MEDIUM_BLUE),
        propeller("propeller", 3 * M / 2, 3),
        propeller("rotor", 3 * M, 2),
        turntable("turntable"),
        wire_connector("wire_connector"),
        fiber_holder("fiber_holder"),
        spool("wire_spool", c::BLACK),
        spool("fiber_spool", c::FIBER_ON),
        spool("belt_spool", c::DARK_GREY),
        fern("fern"),
        vine("vine"),
        // Added since: new shapes go last, so the ones before keep their
        // ids.
        pipe("pipe_1x2", 2),
        pipe("pipe_1x4", 4),
        pipe("pipe_1x8", 8),
        fiber_hub("fiber_hub"),
        key_sensor("key_w", Some(0), c::LIGHT_GREY),
        key_sensor("key_a", Some(1), c::LIGHT_GREY),
        key_sensor("key_s", Some(2), c::LIGHT_GREY),
        key_sensor("key_d", Some(3), c::LIGHT_GREY),
        key_sensor("key_space", None, c::LIME),
        key_sensor("key_shift", None, c::ORANGE),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_pieces_are_well_formed() {
        for s in all() {
            for f in &s.faces {
                for v in f.corners {
                    assert!(
                        v.cmpge(s.bounds.min).all() && v.cmple(s.bounds.max).all(),
                        "{}: {v} outside {:?}",
                        s.name,
                        s.bounds
                    );
                }
                let [a, b, c, _] = f.corners;
                assert_ne!(
                    (b - a).cross(c - a),
                    IVec3::ZERO,
                    "{}: degenerate {f:?}",
                    s.name
                );
            }
            for c in &s.connectors {
                let on_solid = s
                    .solid
                    .iter()
                    .any(|b| c.pos.cmpge(b.min).all() && c.pos.cmple(b.max).all());
                let on_box = s
                    .boxes
                    .iter()
                    .any(|b| c.pos.cmpge(b.min).all() && c.pos.cmple(b.max).all());
                assert!(
                    on_solid || (s.faces.is_empty() && on_box),
                    "{}: {c:?}",
                    s.name
                );
            }
            for b in &s.solid {
                assert!(
                    s.boxes
                        .iter()
                        .any(|o| b.min.cmpge(o.min).all() && b.max.cmple(o.max).all()),
                    "{}: solid {b:?} outside its boxes",
                    s.name
                );
            }
        }
    }
}
