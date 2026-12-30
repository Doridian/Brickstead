//! What turns: axles, gears, wheels, propellers, motors.

use super::*;

pub(super) const M: i32 = crate::kinetic::MODULE;

/// Axle ends at both faces of a part `len` long whose axis is at `c`.
pub(super) fn axle_ends(c: (i32, i32), len: i32) -> Vec<Connector> {
    [(0, Dir::NegZ), (len, Dir::PosZ)]
        .into_iter()
        .map(|(z, dir)| Connector {
            pos: IVec3::new(c.0, c.1, z),
            dir,
            kind: ConnectorKind::Axle,
        })
        .collect()
}

pub(super) fn kinetic(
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
pub(super) fn prism(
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
pub(super) fn outline(c: (i32, i32), n: usize, r: impl Fn(usize) -> (f32, f32)) -> Vec<(i32, i32)> {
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
pub(super) fn gear(name: &str, r: i32, teeth: usize, colour: Colour) -> BrickShape {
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
        label: None,
        looks: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Gear(r), c, true)
}

/// A pulley of radius `r`, half a module thick: a disc with a groove
/// round its rim for a belt (§5.5), its faces in two shades so it's seen
/// to turn.
pub(super) fn pulley(name: &str, r: i32, colour: Colour) -> BrickShape {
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
        label: None,
        looks: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Pulley(r), c, true)
}

/// A wheel three modules across: a black tyre round a grey hub with four
/// dark spokes, so it's seen to turn.
pub(super) fn wheel(name: &str) -> BrickShape {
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
        label: None,
        looks: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Wheel(r), c, true)
}

/// Two small wheels at the ends of a block that a body stands on: for show,
/// they don't turn. Four studs wide, along x.
pub(super) fn small_wheels(name: &str) -> BrickShape {
    const WIDE: i32 = 8;
    let (w, r) = (4 * S, S);
    let n = 16;
    // (y, z) round the axle.
    let tyre = outline((r, r), n, |i| (i as f32 / n as f32, r as f32));
    let rim = outline((r, r), n, |i| (i as f32 / n as f32, 5.5));
    let block = bx(WIDE, P, 0, w - WIDE, 2 * r, 2 * r);
    let mut faces = Vec::new();
    let mut paints = Vec::new();
    let at = |p: (i32, i32), x: i32| IVec3::new(x, p.0, p.1);
    for (x0, x1) in [(0, WIDE), (w - WIDE, w)] {
        for i in 0..n {
            let j = (i + 1) % n;
            for (x, out) in [(x0, IVec3::NEG_X), (x1, IVec3::X)] {
                faces.push(ShapeFace::facing(
                    [at(rim[i], x), at(tyre[i], x), at(tyre[j], x), at(rim[j], x)],
                    0b0100,
                    out,
                ));
                paints.push(0);
                faces.push(ShapeFace::facing(
                    [at((r, r), x), at(rim[i], x), at(rim[j], x), at(rim[j], x)],
                    0,
                    out,
                ));
                paints.push(1);
            }
            let mid = IVec3::new(
                0,
                tyre[i].0 + tyre[j].0 - 2 * r,
                tyre[i].1 + tyre[j].1 - 2 * r,
            );
            faces.push(ShapeFace::facing(
                [
                    at(tyre[i], x0),
                    at(tyre[j], x0),
                    at(tyre[j], x1),
                    at(tyre[i], x1),
                ],
                0b0101,
                mid,
            ));
            paints.push(0);
        }
    }
    let (a, b) = (block.min, block.max);
    let p = IVec3::new;
    for (corners, out) in [
        (
            [
                p(a.x, a.y, a.z),
                p(b.x, a.y, a.z),
                p(b.x, b.y, a.z),
                p(a.x, b.y, a.z),
            ],
            IVec3::NEG_Z,
        ),
        (
            [
                p(a.x, a.y, b.z),
                p(b.x, a.y, b.z),
                p(b.x, b.y, b.z),
                p(a.x, b.y, b.z),
            ],
            IVec3::Z,
        ),
        (
            [
                p(a.x, a.y, a.z),
                p(b.x, a.y, a.z),
                p(b.x, a.y, b.z),
                p(a.x, a.y, b.z),
            ],
            IVec3::NEG_Y,
        ),
        (
            [
                p(a.x, b.y, a.z),
                p(b.x, b.y, a.z),
                p(b.x, b.y, b.z),
                p(a.x, b.y, b.z),
            ],
            IVec3::Y,
        ),
    ] {
        faces.push(ShapeFace::facing(corners, 0b1111, out));
        paints.push(2);
    }
    let mut ends = connectors(2, 2, Some(2 * r - P), true);
    for c in &mut ends {
        c.pos += IVec3::new(S, P, 0);
    }
    let mut s = special(
        name,
        vec![
            block,
            bx(0, 0, 0, WIDE, 2 * r, 2 * r),
            bx(w - WIDE, 0, 0, w, 2 * r, 2 * r),
        ],
        vec![block],
        faces,
        ends,
    );
    s.face_paint = paints;
    s.paint = Some(Paint {
        boxes: vec![c::BLACK, c::LIGHT_GREY, c::DARK_GREY],
        studs: c::DARK_GREY,
        gauge: Vec::new(),
        label: None,
        looks: Vec::new(),
    });
    s
}

/// A propeller of radius `r`, half a module thick: `blades` blades round
/// a small hub, in the brick's own colour. On a vehicle it pushes along
/// its axis while it turns (§5.5).
pub(super) fn propeller(name: &str, r: i32, blades: usize) -> BrickShape {
    let t = M / 2;
    let w = 2 * r;
    let c = (r, r);
    let hub = 7.0;
    // Each blade: from the hub, out to its tip and back; narrower at the
    // root than the tip, as a propeller's are seen end on.
    let shape = [
        (-0.07, hub),
        (-0.035, r as f32),
        (0.035, r as f32),
        (0.07, hub),
    ];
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

/// A length of a hovercraft's skirt (§5.5), a brick high, that hangs under the
/// edge of its floor: folds of cloth on a strip that's all of it that's firm
/// ([`BrickShape::gives`]).
pub(super) fn skirt(name: &str, studs: i32) -> BrickShape {
    let l = studs * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, B, l)],
        connectors(1, studs, Some(B), true),
    );
    s.solid = vec![bx(0, B - P, 0, S, B, l)];
    for k in 0..studs * 2 {
        // (A fold every half stud, each other one further in.)
        let (z, inset) = (k * S / 2, k % 2);
        s.solid.push(bx(inset, 0, z, S - inset, B - P, z + S / 2));
    }
    s
}

/// A turntable: a module cube with an axle socket and anti-studs at its
/// back and studs on its front, which turns (slowly: a worm drive inside)
/// with what drives its back, carrying round what's built on it.
pub(super) fn turntable(name: &str) -> BrickShape {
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
    let s = paint(s, |i| [c::LIGHT_GREY, c::BLACK, c::YELLOW][i], 3, c::YELLOW);
    kinetic(
        s,
        crate::kinetic::KineticKind::Turntable,
        (M / 2, M / 2),
        false,
    )
}

/// A servo: a module cube with anti-studs at its back to mount it by and
/// studs on its front, which turns to the angle its signal sets,
/// carrying round what's built on it. Fibres plug into its sides, black
/// slots marking them.
pub(super) fn servo(name: &str) -> BrickShape {
    let mut connectors = Vec::new();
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
        // A dark base, a black ring, and an orange top that turns.
        bx(0, 0, 0, M, M, 12),
        bx(1, 1, 12, M - 1, M - 1, 16),
        bx(0, 0, 16, M, M, M),
        // The slots on its sides.
        bx(0, 7, 3, 1, 13, 9),
        bx(M - 1, 7, 3, M, 13, 9),
        bx(7, 0, 3, 13, 1, 9),
        bx(7, M - 1, 3, 13, M, 9),
    ];
    let s = paint(
        s,
        |i| {
            [
                c::DARK_GREY,
                c::BLACK,
                c::ORANGE,
                c::BLACK,
                c::BLACK,
                c::BLACK,
                c::BLACK,
            ][i]
        },
        7,
        c::ORANGE,
    );
    kinetic(s, crate::kinetic::KineticKind::Servo, (M / 2, M / 2), false)
}

/// A cross axle `modules` long: a thin grey cross, though it fills its
/// module square, so it's easy to aim at and build round.
pub(super) fn axle(name: &str, modules: i32) -> BrickShape {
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
pub(super) fn motor(name: &str) -> BrickShape {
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
    // Its input (§5.3) is along its body, marked on its sides with black
    // slots where fibres plug in, as a gate's are.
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
            (6, 18, c::BLACK),
            (18, 22, c::DARK_GREY),
            (22, 30, c::BLACK),
            (30, 2 * M - 8, c::DARK_GREY),
        ] {
            s.solid.push(bx(x, 0, z0, x + 1, M, z1));
            colours.push(colour);
        }
    }
    let s = paint(s, |i| colours[i], colours.len(), c::DARK_GREY);
    kinetic(s, crate::kinetic::KineticKind::Motor, (M / 2, M / 2), false)
}

/// A jet engine, three modules long: a round grey pod between two rails, one
/// with studs to hang it under a wing by and one with anti-studs to stand it
/// on something, its fan in a red-lipped mouth at the front (-z) and its
/// nozzle at the back. Fibres and wires plug into the black strips on its
/// sides.
pub(super) fn jet_engine(name: &str) -> BrickShape {
    const LONG: i32 = 3 * M;
    let (w, n) = (2 * M, 20);
    let c = (M, M);
    let ring = |r: f32| outline(c, n, |i| (i as f32 / n as f32, r));
    let at = |p: (i32, i32), z: i32| IVec3::new(p.0, p.1, z);
    let (body, black, lip, fan, hot) = (0, 1, 2, 3, 4);
    // The skin from its lip back, into the mouth and up the nozzle: each
    // ring's radius, where it is, and the colour of the band up to it.
    let skin = [
        (12.0, 5, lip),
        (15.0, 0, lip),
        (19.0, 4, lip),
        (19.0, 40, body),
        (13.0, LONG, black),
        (11.0, LONG, black),
        (9.0, 50, hot),
    ];
    let mut faces = Vec::new();
    let mut paints = Vec::new();
    for pair in skin.windows(2) {
        let ((r0, z0, _), (r1, z1, colour)) = (pair[0], pair[1]);
        let (a, b) = (ring(r0), ring(r1));
        for i in 0..n {
            let j = (i + 1) % n;
            let round = IVec3::new(a[i].0 + a[j].0 - w, a[i].1 + a[j].1 - w, 0);
            // Out from the axis outside, towards it in the mouth and nozzle,
            // and along it where it's flat across.
            let out = if z0 == z1 {
                IVec3::Z
            } else if r1 > r0 && z1 < z0 || r1 < r0 && z1 < z0 {
                -round
            } else {
                round
            };
            faces.push(ShapeFace::facing(
                [at(a[i], z0), at(a[j], z0), at(b[j], z1), at(b[i], z1)],
                0b0101,
                out,
            ));
            paints.push(colour);
        }
    }
    // The fan's blades, light and dark, and the fire in the nozzle.
    for (r, z, out) in [(12.0, 5, IVec3::NEG_Z), (9.0, 50, IVec3::Z)] {
        let edge = ring(r);
        for i in 0..n {
            let b = edge[(i + 1) % n];
            faces.push(ShapeFace::facing(
                [at(c, z), at(edge[i], z), at(b, z), at(b, z)],
                0,
                out,
            ));
            paints.push(if z == 50 { hot } else { [fan, black][i % 2] });
        }
    }
    let rails = [bx(10, 0, 10, 30, 4, 50), bx(10, w - 4, 10, 30, w, 50)];
    let strips = [bx(0, 16, 8, 3, 24, 48), bx(w - 3, 16, 8, w, 24, 48)];
    for (b, colour) in rails
        .map(|b| (b, body))
        .into_iter()
        .chain(strips.map(|b| (b, black)))
    {
        box_faces(b, &mut faces);
        paints.resize(faces.len(), colour);
    }
    let mut ends = connectors(2, 4, Some(w), true);
    for c in &mut ends {
        c.pos += IVec3::new(S, 0, S);
    }
    let mut s = special(
        name,
        vec![bx(0, 0, 0, w, w, LONG)],
        vec![rails[0], rails[1], strips[0], strips[1]],
        faces,
        ends,
    );
    s.face_paint = paints;
    s.paint = Some(Paint {
        boxes: vec![c::LIGHT_GREY, c::BLACK, c::RED, c::DARK_GREY, c::ORANGE],
        studs: c::LIGHT_GREY,
        gauge: Vec::new(),
        label: None,
        looks: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Jet, c, false)
}

/// The six faces of a box.
fn box_faces(b: UnitBox, faces: &mut Vec<ShapeFace>) {
    let (lo, hi) = (b.min, b.max);
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for (side, out) in [(lo[axis], -1), (hi[axis], 1)] {
            let corner = |p: i32, q: i32| {
                let mut c = IVec3::ZERO;
                (c[axis], c[u], c[v]) = (side, p, q);
                c
            };
            let mut normal = IVec3::ZERO;
            normal[axis] = out;
            faces.push(ShapeFace::facing(
                [
                    corner(lo[u], lo[v]),
                    corner(hi[u], lo[v]),
                    corner(hi[u], hi[v]),
                    corner(lo[u], hi[v]),
                ],
                0b1111,
                normal,
            ));
        }
    }
}

/// A bearing: a module cube with studs, holding axles that pass through
/// its black hub.
pub(super) fn bearing(name: &str) -> BrickShape {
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
