//! What pieces are built up from, and the plainer ones: round bricks, cones,
//! domes, tiles, fences.

use super::*;

/// An octagon around (cx, cz) with half-width `r` and corners cut by
/// `cut` (about 0.3 r looks round), as (x, z) corners counter-clockwise
/// seen from above. `r` 0 is a point.
pub(super) fn octagon(cx: i32, cz: i32, r: i32, cut: i32) -> Vec<(i32, i32)> {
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
/// centre): sixteen corners, as near a circle as whole units get (small
/// ones have fewer, some of them twice).
pub(super) fn round(cx: i32, cz: i32, r: i32) -> Vec<(i32, i32)> {
    // Cosines of 11.25 and 33.75 degrees and their sines, in thousandths.
    let of = |k: i32| (r * k + 500) / 1000;
    let (a, b, c, d) = (of(981), of(831), of(556), of(195));
    let quarter = [(a, d), (b, c), (c, b), (d, a)];
    (0..4)
        .flat_map(|turn| quarter.map(|p| (0..turn).fold(p, |(x, z), _| (-z, x))))
        .map(|(x, z)| (cx + x, cz + z))
        .collect()
}

/// The faces of a solid of revolution: rings (height, outline) from the
/// bottom up, each outline the same number of corners or a single point,
/// joined by side faces; capped below and above if the end rings aren't
/// points. Faces face away from the vertical axis through (cx, cz).
pub(super) fn loft(cx: i32, cz: i32, rings: &[(i32, Vec<(i32, i32)>)]) -> Vec<ShapeFace> {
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
            if a == b && c == d {
                continue;
            }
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
            if a == b {
                continue;
            }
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
pub(super) fn connectors(sx: i32, sz: i32, top: Option<i32>, bottom: bool) -> Vec<Connector> {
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
pub(super) fn special(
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

pub(super) fn bx(x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) -> UnitBox {
    UnitBox::new(IVec3::new(x0, y0, z0), IVec3::new(x1, y1, z1))
}

/// Both sides of a thin flat piece: the face as given and its back.
pub(super) fn both_sides(faces: &mut Vec<ShapeFace>, corners: [IVec3; 4], normal: IVec3) {
    faces.push(ShapeFace::facing(corners, 0, normal));
    faces.push(ShapeFace::facing(corners, 0, -normal));
}

/// A round brick or plate `studs` across (1 or 2), `h` tall, with studs.
pub(super) fn round_brick(name: &str, studs: i32, h: i32) -> BrickShape {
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
pub(super) fn cone(name: &str, studs: i32, h: i32, top_r: i32) -> BrickShape {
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

/// What dripping water leaves in a cave, `studs` across (1 or 2) and `h`
/// tall: a rough spike up from the floor, or `hangs` down by studs that go
/// into the ceiling.
pub(super) fn dripstone(name: &str, studs: i32, h: i32, hangs: bool) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    // From the foot to the tip, in tenths of each: thinner in rings.
    let rings = [
        (0, 10),
        (1, 8),
        (3, 7),
        (4, 5),
        (6, 4),
        (7, 3),
        (9, 2),
        (10, 0),
    ];
    let mut rings: Vec<_> = (rings.iter())
        .map(|&(up, out)| (h * up / 10, round(c, c, c * out / 10)))
        .collect();
    let thin = c / 2;
    let mut solid = vec![
        bx(c / 4, 0, c / 4, w - c / 4, h / 10, w - c / 4),
        bx(thin, 0, thin, w - thin, h * 4 / 10, w - thin),
    ];
    if hangs {
        rings.iter_mut().for_each(|r| r.0 = h - r.0);
        rings.reverse();
        for b in &mut solid {
            (b.min.y, b.max.y) = (h - b.max.y, h - b.min.y);
        }
    }
    special(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        solid,
        loft(c, c, &rings),
        connectors(studs, studs, hangs.then_some(h), !hangs),
    )
}

/// A dome `studs` across, `h` tall: a rounded cap on anti-studs.
pub(super) fn dome(name: &str, studs: i32, h: i32) -> BrickShape {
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
pub(super) fn dish(name: &str, studs: i32) -> BrickShape {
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

/// A crystal `studs` across: an octagonal prism up to a point.
pub(super) fn crystal(name: &str, studs: i32, h: i32) -> BrickShape {
    let w = studs * S;
    let c = w / 2;
    let r = c - 1;
    let body = h * 2 / 3;
    // Cut in facets, not round.
    let cut = |r: i32| octagon(c, c, r, (r * 2 + 2) / 5);
    let rings = vec![
        (0, cut(r * 4 / 5)),
        (body / 3, cut(r)),
        (body, cut(r * 4 / 5)),
        (h, cut(0)),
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
pub(super) fn coin(name: &str) -> BrickShape {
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

/// A heartstone: a cut gem, broad in the middle, standing on its point's
/// flattened end.
pub(super) fn heartstone(name: &str) -> BrickShape {
    let c = S / 2;
    let cut = |r: i32| octagon(c, c, r, (r * 2 + 2) / 5);
    let rings = vec![(0, cut(2)), (4, cut(4)), (6, cut(4)), (9, cut(2))];
    special(
        name,
        vec![bx(0, 0, 0, S, 9, S)],
        vec![bx(1, 0, 1, S - 1, 9, S - 1)],
        loft(c, c, &rings),
        connectors(1, 1, None, true),
    )
}

/// A gold bar: a 1×2 plate-high block, narrower on top.
pub(super) fn bar(name: &str) -> BrickShape {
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
pub(super) fn tile(name: &str, sx: i32, sz: i32) -> BrickShape {
    BrickShape::new(
        name,
        vec![bx(0, 0, 0, sx * S, P, sz * S)],
        connectors(sx, sz, None, true),
    )
}

/// A fence one stud deep and four long: posts at the ends and the middle,
/// two rails between, on a plate.
pub(super) fn fence(name: &str) -> BrickShape {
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

/// A bed two studs wide and six long, its head towards +Z: a wooden frame,
/// white linen, and a blanket in the brick's own colour.
pub(super) fn bed(name: &str) -> BrickShape {
    let (w, l) = (2 * S, 6 * S);
    let parts = [
        // The frame, its head and foot.
        (bx(0, 0, 0, w, 5, l - 3), Some(c::PLANKS)),
        (bx(0, 0, l - 3, w, 16, l), Some(c::PLANKS)),
        (bx(0, 5, 0, w, 10, 2), Some(c::PLANKS)),
        // The blanket, turned down over a sheet, the mattress and pillow.
        (bx(0, 5, 2, w, 9, 36), None),
        (bx(0, 5, 36, w, 10, 40), Some(c::WHITE)),
        (bx(1, 5, 40, w - 1, 8, l - 3), Some(c::WHITE)),
        (bx(3, 8, 44, w - 3, 10, l - 5), Some(c::WHITE)),
    ];
    let mut faces = Vec::new();
    let mut colours = Vec::new();
    for (b, colour) in parts {
        faces.extend(box_faces(b));
        colours.resize(faces.len(), colour);
    }
    let mut s = special(
        name,
        vec![bx(0, 0, 0, w, 10, l - 3), parts[1].0],
        vec![parts[0].0, parts[1].0],
        faces,
        connectors(2, 6, None, true),
    );
    s.face_own = colours;
    s
}

/// The six sides of a box.
pub(super) fn box_faces(b: UnitBox) -> impl Iterator<Item = ShapeFace> {
    (0..3).flat_map(move |a| {
        let (u, v) = (IVec3::AXES[(a + 1) % 3], IVec3::AXES[(a + 2) % 3]);
        let size = b.size();
        let (u, v) = (u * size, v * size);
        [(b.min, IVec3::NEG_ONE), (b.max - u - v, IVec3::ONE)].map(|(p, out)| {
            ShapeFace::facing([p, p + u, p + u + v, p + v], 0b1111, IVec3::AXES[a] * out)
        })
    })
}

/// A steel bar out of broken concrete, ribbed, two bricks high; or `bent`
/// over to +x.
pub(super) fn rebar(name: &str, bent: bool) -> BrickShape {
    let c = S / 2;
    let p = IVec3::new;
    // The lump it's cast in.
    let mut faces = loft(c, c, &[(0, round(c, c, 4)), (P - 1, round(c, c, 3))]);
    // How thick it is on its way, each a point and which way's across there.
    let mut way = vec![(p(c, 0, c), p(1, 0, 0), 2)];
    let ribs = if bent { 1 } else { 3 };
    for k in 1..=ribs {
        let y = 6 * k;
        way.extend([(y - 1, 2), (y, 3), (y + 1, 2)].map(|(y, r)| (p(c, y, c), p(1, 0, 0), r)));
    }
    let boxes = if bent {
        way.extend([
            (p(c, 11, c), p(1, 0, 0), 2),
            (p(c + 4, 18, c), p(1, -1, 0), 2),
            (p(c + 12, 21, c), p(0, -1, 0), 2),
        ]);
        vec![
            bx(0, 0, 0, S, P, S),
            bx(3, P, 3, 7, 13, 7),
            bx(3, 13, 3, 18, 2 * B, 7),
        ]
    } else {
        way.push((p(c, 2 * B, c), p(1, 0, 0), 2));
        vec![bx(0, 0, 0, S, P, S), bx(3, P, 3, 7, 2 * B, 7)]
    };
    let ends = |&(at, across, r): &(IVec3, IVec3, i32)| {
        [(1, 1), (1, -1), (-1, -1), (-1, 1)].map(|(a, z)| at + across * a * r + p(0, 0, z * r))
    };
    for w in way.windows(2) {
        let (a, b) = (ends(&w[0]), ends(&w[1]));
        for k in 0..4 {
            let j = (k + 1) % 4;
            let corners = [a[k], a[j], b[j], b[k]];
            let out = a[k] + a[j] - 2 * w[0].0;
            faces.push(ShapeFace::facing(corners, 0, out));
        }
    }
    let last = way.last().expect("some");
    let on = last.0 - way[way.len() - 2].0;
    faces.push(ShapeFace::facing(ends(last), 0, on));
    special(name, boxes, vec![], faces, connectors(1, 1, None, true))
}
