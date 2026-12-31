//! What builders miss once they have bricks, plates and tiles: longer and
//! taller ones, corners, slopes of every steepness, arches, wedges, bricks
//! with studs on their sides, windows and doors, panels.
//!
//! As the other pieces, they're named as wide (x) × deep (z), and × high in
//! bricks where that isn't one. Slopes go down, and studs on a side, doors
//! and brackets face, towards +Z.

use super::formed::{Field, Outline, Studs};
use super::*;

/// All of them, in the order they're registered: new ones go last.
pub(super) fn all() -> Vec<BrickShape> {
    let mut out = boxy();
    out.extend(slopes());
    out.extend(curves_and_arches());
    out.extend(outlined());
    out.extend(side_studs());
    out.extend(walls());
    out
}

fn stud(x: i32, y: i32, z: i32, dir: Dir) -> Connector {
    Connector {
        pos: IVec3::new(x, y, z),
        dir,
        kind: ConnectorKind::Stud,
    }
}

/// Bricks, plates and tiles of more sizes, and plates with a single stud.
fn boxy() -> Vec<BrickShape> {
    let mut out = Vec::new();
    for (x, z) in [(1, 10), (1, 12), (1, 16), (2, 10)] {
        out.push(BrickShape::cuboid(format!("brick_{x}x{z}"), x, 3, z));
    }
    for (x, z, high) in [(1, 1, 3), (1, 2, 2), (1, 2, 5), (2, 2, 3)] {
        let name = format!("brick_{x}x{z}x{high}");
        out.push(BrickShape::cuboid(name, x, 3 * high, z));
    }
    for (x, z) in [
        (1, 10),
        (1, 12),
        (2, 10),
        (2, 12),
        (4, 10),
        (4, 12),
        (6, 8),
        (6, 10),
        (6, 12),
        (8, 16),
        (16, 16),
    ] {
        out.push(BrickShape::cuboid(format!("plate_{x}x{z}"), x, 1, z));
    }
    for (x, z) in [(1, 3), (1, 4), (1, 6), (1, 8), (2, 3), (2, 6), (6, 6)] {
        out.push(tile(&format!("tile_{x}x{z}"), x, z));
    }
    out.extend([
        angle("brick_corner_2x2", B, true),
        angle("plate_corner_2x2", P, true),
        angle("tile_corner_2x2", P, false),
        jumper("plate_jumper_1x2", 1),
        jumper("plate_jumper_2x2", 2),
        grille("tile_grille_1x2"),
    ]);
    out
}

/// Three studs round a corner, `h` tall.
fn angle(name: &str, h: i32, studs: bool) -> BrickShape {
    let mut on = connectors(2, 2, studs.then_some(h), true);
    on.retain(|c| c.pos.x < S || c.pos.z < S);
    BrickShape::new(
        name,
        vec![bx(0, 0, 0, 2 * S, h, S), bx(0, 0, S, S, h, 2 * S)],
        on,
    )
}

/// A plate two studs long with one stud, in the middle of it.
fn jumper(name: &str, wide: i32) -> BrickShape {
    let mut on = vec![stud(wide * S / 2, P, S, Dir::PosY)];
    on.extend(connectors(wide, 2, None, true));
    BrickShape::new(name, vec![bx(0, 0, 0, wide * S, P, 2 * S)], on)
}

/// A tile with slots to look through a little way.
fn grille(name: &str) -> BrickShape {
    let mut s = tile(name, 1, 2);
    s.solid = vec![bx(0, 0, 0, S, 2, 2 * S)];
    s.solid
        .extend([0, 4, 8].map(|x| bx(x, 2, 0, x + 2, P, 2 * S)));
    s
}

/// Down from a stud's width on top to `lip` high at the front, `deep` studs
/// and `h` high.
fn down(wide: i32, deep: i32, h: i32, lip: i32) -> Field {
    Field::across(wide, &[(0, 0, h), (S, 0, h), (deep * S, 0, lip)])
}

/// How high the steeper and the gentler slopes are at the front. (The usual
/// ones, half as deep as they're high or so, are a plate.)
const LIP: i32 = 2;

fn slopes() -> Vec<BrickShape> {
    let on = Studs::Level;
    let mut out = vec![BrickShape::slope("slope_3x2", 3)];
    for x in [1, 2, 4] {
        let ridge = Field::across(x, &[(0, 0, P), (S, 0, B), (2 * S, 0, P)]);
        out.push(ridge.piece(&format!("slope_ridge_{x}x2"), Studs::None));
    }
    let outer = |deep: i32, lip: i32| {
        Field::corner(
            &[0, S, deep * S],
            move |x, z| if x.max(z) < 2 { B } else { lip },
        )
    };
    let inner = Field::corner(&[0, S, 2 * S], |x, z| if x.min(z) < 2 { B } else { P });
    out.extend([
        outer(2, P).piece("slope_corner_2x2", on),
        inner.piece("slope_corner_inner_2x2", on),
        outer(2, P).over(B).piece("slope_corner_inverted_2x2", on),
    ]);
    for x in [1, 2, 4] {
        out.push(down(x, 3, B, LIP).piece(&format!("slope_33_{x}x3"), on));
    }
    out.push(outer(3, LIP).piece("slope_33_corner_3x3", on));
    for x in [1, 2] {
        let s = down(x, 3, B, LIP).over(B);
        out.push(s.piece(&format!("slope_33_inverted_{x}x3"), on));
    }
    for x in [1, 2] {
        out.push(down(x, 4, B, LIP).piece(&format!("slope_18_{x}x4"), on));
        out.push(down(x, 2, 2 * B, LIP).piece(&format!("slope_65_{x}x2x2"), on));
        out.push(down(x, 2, 3 * B, LIP).piece(&format!("slope_75_{x}x2x3"), on));
        let small = Field::across(x, &[(0, 0, 2 * P), (S, 0, LIP)]);
        out.push(small.piece(&format!("slope_small_{x}x1"), Studs::None));
    }
    out
}

fn curves_and_arches() -> Vec<BrickShape> {
    // How high a curved slope is, every half a stud.
    let curve = |wide: i32, high: &[i32]| {
        let outline: Vec<_> = (high.iter().zip(0..))
            .map(|(&y, k)| (k * S / 2, 0, y))
            .collect();
        Field::across(wide, &outline)
    };
    let mut out = Vec::new();
    for x in [1, 2, 4] {
        let s = curve(x, &[8, 8, 7, 5, 2]);
        out.push(s.piece(&format!("slope_curved_{x}x2"), Studs::None));
    }
    out.push(curve(1, &[12, 12, 11, 10, 8, 5, 2]).piece("slope_curved_1x3", Studs::None));
    for x in [1, 2] {
        let s = curve(x, &[12, 12, 11, 11, 10, 8, 7, 4, 2]);
        out.push(s.piece(&format!("slope_curved_{x}x4"), Studs::None));
    }
    // The left half of an arch's underside, from its foot to its middle.
    let arch = |name: &str, long: i32, h: i32, half: &[(i32, i32)]| {
        let mut o = vec![(0, 0, h), (S, 0, h)];
        o.extend(half.iter().map(|&(z, y)| (z, y, h)));
        o.extend(half.iter().rev().map(|&(z, y)| (long * S - z, y, h)));
        o.extend([((long - 1) * S, 0, h), (long * S, 0, h)]);
        o.dedup();
        Field::across(1, &o).piece(name, Studs::Level)
    };
    out.extend([
        arch("arch_1x3", 3, B, &[(11, 4), (12, 6), (14, 8)]),
        arch(
            "arch_1x4",
            4,
            B,
            &[(11, 2), (12, 4), (14, 6), (16, 7), (18, 8)],
        ),
        arch(
            "arch_1x6",
            6,
            B,
            &[(13, 2), (15, 4), (18, 5), (21, 6), (24, 7), (28, 8)],
        ),
        arch(
            "arch_1x4x2",
            4,
            2 * B,
            &[(10, 12), (11, 14), (12, 16), (14, 18), (16, 19), (18, 20)],
        ),
        arch(
            "arch_1x6x2",
            6,
            2 * B,
            &[
                (11, 5),
                (13, 9),
                (15, 12),
                (18, 14),
                (21, 16),
                (25, 17),
                (28, 18),
            ],
        ),
        arch(
            "arch_1x8x2",
            8,
            2 * B,
            &[
                (12, 5),
                (15, 9),
                (18, 12),
                (21, 14),
                (25, 16),
                (29, 18),
                (34, 19),
                (38, 20),
            ],
        ),
        // Half of one, reaching out from a pillar.
        Field::across(
            1,
            &[
                (0, 0, B),
                (S, 0, B),
                (S, 6, 2 * B),
                (12, 9, 2 * B),
                (15, 12, 2 * B),
                (20, 15, 2 * B),
                (25, 18, 2 * B),
                (3 * S, 20, 2 * B),
            ],
        )
        .piece("arch_half_1x3x2", Studs::Level),
    ]);
    out
}

/// Pieces cut off at an angle or round, seen from above.
fn outlined() -> Vec<BrickShape> {
    let on = Studs::Level;
    let mut out = Vec::new();
    // A square with a corner cut off, from `off` studs' width on.
    for (n, off) in [(2, 1), (3, 1), (4, 1), (6, 2)] {
        let (n, off) = (n * S, off * S);
        let rows = [(0, 0, n), (off, 0, n), (n, 0, off)];
        let cut = Outline {
            rows: &rows,
            h: P,
            spare: 0,
        };
        out.push(cut.piece(&format!("plate_cut_{0}x{0}", n / S), on));
    }
    // Narrower by a stud towards the front.
    for long in [2, 3, 4] {
        for (side, rows) in [
            ("left", [(0, 0, 2 * S), (long * S, 0, S)]),
            ("right", [(0, 0, 2 * S), (long * S, S, 2 * S)]),
        ] {
            let wing = Outline {
                rows: &rows,
                h: P,
                spare: 0,
            };
            out.push(wing.piece(&format!("plate_wing_2x{long}_{side}"), on));
        }
    }
    // Quarters of a circle about the corner, a stud, two and four across:
    // how far out it goes at each z.
    const ONE: [(i32, i32); 5] = [(0, 10), (4, 9), (7, 7), (9, 4), (10, 0)];
    const TWO: [(i32, i32); 7] = [
        (0, 20),
        (5, 19),
        (10, 17),
        (14, 14),
        (17, 10),
        (19, 5),
        (20, 0),
    ];
    const FOUR: [(i32, i32); 11] = [
        (0, 40),
        (8, 39),
        (15, 37),
        (20, 35),
        (24, 32),
        (28, 28),
        (32, 24),
        (35, 20),
        (37, 15),
        (39, 8),
        (40, 0),
    ];
    let quarter = |of: &[(i32, i32)]| of.iter().map(|&(z, x)| (z, 0, x)).collect::<Vec<_>>();
    let piece = |name: &str, rows: &[(i32, i32, i32)], h, studs| {
        Outline { rows, h, spare: 4 }.piece(name, studs)
    };
    out.push(piece("tile_quarter_1x1", &quarter(&ONE), P, Studs::None));
    let mut corner = piece("round_corner_plate_4x4", &quarter(&FOUR), P, on);
    // (Two studs would stick out over its edge.)
    let far = |c: &Connector| (c.pos * IVec3::new(1, 0, 1)).length_squared() > 37 * 37;
    corner.connectors.retain(|c| c.dir != Dir::PosY || !far(c));
    out.push(corner);
    // The same with a smaller one out of its middle: a wall round a corner.
    let bend = [
        (0, 10, 20),
        (4, 9, 19),
        (7, 7, 18),
        (9, 4, 18),
        (10, 0, 17),
        (14, 0, 14),
        (17, 0, 10),
        (19, 0, 5),
        (20, 0, 0),
    ];
    out.push(piece("round_corner_brick_2x2", &bend, B, on));
    // A whole circle, of those quarters.
    let half: Vec<(i32, i32)> = (TWO.iter().rev().map(|&(z, x)| (20 - z, x)))
        .chain(TWO.iter().skip(1).map(|&(z, x)| (20 + z, x)))
        .collect();
    let circle: Vec<_> = half.iter().map(|&(z, x)| (z, 20 - x, 20 + x)).collect();
    out.push(piece("round_plate_4x4", &circle, P, on));
    out.push(piece("round_brick_4x4", &circle, B, on));
    out.extend([
        round_tile("tile_round_1x1", 1),
        round_tile("tile_round_2x2", 2),
        blunt_cone("cone_4x4x2"),
    ]);
    out
}

fn round_tile(name: &str, studs: i32) -> BrickShape {
    let mut s = round_brick(name, studs, P);
    s.connectors.retain(|c| c.kind != ConnectorKind::Stud);
    s
}

/// From four studs across to two, two bricks high.
fn blunt_cone(name: &str) -> BrickShape {
    let c = 2 * S;
    let mut on = connectors(4, 4, None, true);
    let far = |p: IVec3| (p - IVec3::new(c, p.y, c)).length_squared();
    on.retain(|a| far(a.pos) < 2 * 15 * 15);
    on.extend(
        [(-1, -1), (1, -1), (-1, 1), (1, 1)]
            .map(|(x, z)| stud(c + x * S / 2, 2 * B, c + z * S / 2, Dir::PosY)),
    );
    special(
        name,
        vec![bx(0, 0, 0, 4 * S, 2 * B, 4 * S)],
        vec![
            bx(3, 0, 11, 37, 2, 29),
            bx(11, 0, 3, 29, 2, 37),
            bx(13, 0, 13, 27, 2 * B, 27),
        ],
        loft(c, c, &[(0, round(c, c, c)), (2 * B, round(c, c, S))]),
        on,
    )
}

/// Bricks and plates with studs on their sides, to build sideways on, and
/// bricks with a surface of their own.
fn side_studs() -> Vec<BrickShape> {
    // (A stud on a side is where a plate on it ends level with the top.)
    let up = B - S / 2;
    let sided = |name: &str, long: i32, sides: &[Dir]| {
        let mut s = BrickShape::cuboid(name, long, 3, 1);
        for &d in sides {
            for k in 0..long {
                let middle = IVec3::new(k * S + S / 2, up, S / 2);
                let at = middle + d.vec() * (S / 2);
                s.connectors.push(stud(at.x, at.y, at.z, d));
            }
        }
        s
    };
    use Dir::{NegX, NegZ, PosX, PosZ};
    let mut tall = BrickShape::cuboid("brick_side_studs_1x2_tall", 2, 5, 1);
    for (x, y) in [(5, 5), (15, 5), (5, 15), (15, 15)] {
        tall.connectors.push(stud(x, y, S, PosZ));
    }
    let mut headlight = BrickShape::new(
        "brick_headlight_1x1",
        vec![bx(0, 0, 0, S, B, 8), bx(0, 0, 8, S, 2, S)],
        connectors(1, 1, Some(B), true),
    );
    headlight.connectors.push(stud(S / 2, up, 8, PosZ));
    vec![
        sided("brick_side_stud_1x1", 1, &[PosZ]),
        sided("brick_side_studs_1x1_opposite", 1, &[PosZ, NegZ]),
        sided("brick_side_studs_1x1_corner", 1, &[PosZ, PosX]),
        sided("brick_side_studs_1x1_all", 1, &[PosZ, PosX, NegZ, NegX]),
        sided("brick_side_studs_1x2", 2, &[PosZ]),
        sided("brick_side_studs_1x4", 4, &[PosZ]),
        tall,
        headlight,
        bracket("plate_bracket_1x1_down", 1, 1, false),
        bracket("plate_bracket_1x1_up", 1, 1, true),
        bracket("plate_bracket_1x2_down", 2, 1, false),
        bracket("plate_bracket_1x2_up", 2, 1, true),
        bracket("plate_bracket_2x2_down", 2, 2, false),
        bracket("plate_bracket_2x2_up", 2, 2, true),
        log("brick_log_1x2"),
        masonry("brick_masonry_1x2"),
        grooved("brick_grooved_1x2"),
    ]
}

/// A plate one stud deep with a thin one down from its front (or `up` from
/// it), `high` studs of it.
fn bracket(name: &str, long: i32, high: i32, up: bool) -> BrickShape {
    let (w, h) = (long * S, high * S);
    let y = if up { 0 } else { h - P };
    let mut on = connectors(long, 1, Some(P), true);
    on.iter_mut().for_each(|c| c.pos.y += y);
    for k in 0..long * high {
        let at = (k % long * S + S / 2, k / long * S + S / 2);
        on.push(stud(at.0, at.1, S + 2, Dir::PosZ));
    }
    BrickShape::new(
        name,
        vec![bx(0, y, 0, w, y + P, S), bx(0, 0, S, w, h, S + 2)],
        on,
    )
}

/// Half a log lying on another, from both sides.
fn log(name: &str) -> BrickShape {
    let round = [
        (0, 3, 9),
        (1, 1, 11),
        (3, 0, B),
        (7, 0, B),
        (9, 1, 11),
        (10, 3, 9),
    ];
    let formed = Field::across(2, &round).piece(name, Studs::None);
    special(
        name,
        vec![bx(0, 0, 0, 2 * S, B, S)],
        vec![bx(0, 0, 3, 2 * S, B, 7)],
        formed.faces,
        connectors(2, 1, Some(B), true),
    )
}

/// Two courses of small bricks, on both sides.
fn masonry(name: &str) -> BrickShape {
    let mut s = BrickShape::cuboid(name, 2, 3, 1);
    s.solid = vec![bx(0, 0, 1, 2 * S, B, S - 1)];
    for z in [0, S - 1] {
        let low = [(0, 9), (10, 19)].map(|(a, b)| bx(a, 0, z, b, 5, z + 1));
        let high = [(0, 4), (5, 14), (15, 20)].map(|(a, b)| bx(a, 6, z, b, 11, z + 1));
        s.solid.extend(low.into_iter().chain(high));
    }
    s
}

/// Grooves along both sides.
fn grooved(name: &str) -> BrickShape {
    let mut s = BrickShape::cuboid(name, 2, 3, 1);
    s.solid = vec![bx(0, 0, 1, 2 * S, B, S - 1)];
    for z in [0, S - 1] {
        s.solid
            .extend([0, 3, 6, 9].map(|y| bx(0, y, z, 2 * S, y + 2, z + 1)));
    }
    s
}

/// Windows, doors, panels and a low fence: all long along x.
fn walls() -> Vec<BrickShape> {
    vec![
        window("window_1x2x2", 2, 2),
        window("window_1x2x3", 2, 3),
        window("window_1x4x3", 4, 3),
        doorway("door_frame_1x4x6", None),
        doorway(crate::shape::DOORS[0], Some(false)),
        doorway(crate::shape::DOORS[1], Some(true)),
        panel("panel_1x2x1", 2, 1),
        panel("panel_1x4x1", 4, 1),
        panel("panel_1x2x2", 2, 2),
        panel("panel_1x2x3", 2, 3),
        panel("panel_1x4x3", 4, 3),
        corner_panel("panel_corner_1x1x1"),
        low_fence("fence_1x4x1"),
    ]
}

/// The sides, lintel and sill (up to `sill`) of an opening.
fn frame(w: i32, h: i32, sill: i32) -> [UnitBox; 4] {
    [
        bx(0, 0, 0, w, sill, S),
        bx(0, h - 2, 0, w, h, S),
        bx(0, sill, 0, 2, h - 2, S),
        bx(w - 2, sill, 0, w, h - 2, S),
    ]
}

/// A piece drawn as these boxes, each in its own colour or the piece's.
pub(super) fn made_of(
    name: &str,
    parts: &[(UnitBox, Option<Colour>)],
    fills: Vec<UnitBox>,
    solid: Vec<UnitBox>,
    on: Vec<Connector>,
) -> BrickShape {
    let (mut faces, mut colours) = (Vec::new(), Vec::new());
    for &(b, colour) in parts {
        faces.extend(box_faces(b));
        colours.resize(faces.len(), colour);
    }
    let mut s = special(name, fills, solid, faces, on);
    s.face_own = colours;
    s
}

fn window(name: &str, studs: i32, bricks: i32) -> BrickShape {
    let (w, h) = (studs * S, bricks * B);
    let frame = frame(w, h, 2);
    let pane = bx(2, 2, 4, w - 2, h - 2, 6);
    let mut parts: Vec<_> = frame.iter().map(|&b| (b, None)).collect();
    parts.push((pane, Some(c::GLASS)));
    let mut fills = frame.to_vec();
    fills.push(pane);
    made_of(
        name,
        &parts,
        fills,
        frame.to_vec(),
        connectors(studs, 1, Some(h), true),
    )
}

/// The frame of a door, four studs wide and six bricks high, and the door in
/// it: shut, or `open` out to the front, its hinges at -x. Its sill is a
/// plate high, so that it swings over a floor or a path of plates before it.
fn doorway(name: &str, open: Option<bool>) -> BrickShape {
    let (w, h) = (4 * S, 6 * B);
    let frame = frame(w, h, P);
    let mut fills = frame.to_vec();
    let mut parts: Vec<_> = frame.iter().map(|&b| (b, None)).collect();
    if let Some(open) = open {
        // As it is shut, two thick, and the same swung round its hinge.
        let swung = |b: UnitBox| {
            if !open {
                return b;
            }
            let (lo, hi) = (b.min, b.max);
            bx(lo.z - 2, lo.y, lo.x + 2, hi.z - 2, hi.y, hi.x + 2)
        };
        let leaf = |x0, y0, x1, y1| swung(bx(x0, y0, 4, x1, y1, 6));
        fills.push(leaf(2, P, w - 2, h - 2));
        // A panel below, and two panes over it with a rail between.
        let glass = [leaf(6, 34, 18, h - 6), leaf(22, 34, w - 6, h - 6)];
        let wood = [
            leaf(2, P, w - 2, 34),
            leaf(2, h - 6, w - 2, h - 2),
            leaf(2, 34, 6, h - 6),
            leaf(18, 34, 22, h - 6),
            leaf(w - 6, 34, w - 2, h - 6),
        ];
        parts.extend(wood.map(|b| (b, None)));
        parts.extend(glass.map(|b| (b, Some(c::GLASS))));
        let handle = |z0, z1| swung(bx(w - 6, 28, z0, w - 4, 32, z1));
        let handles = [handle(3, 4), handle(6, 7)];
        fills.extend(handles);
        parts.extend(handles.iter().map(|&b| (b, Some(c::METAL))));
    }
    made_of(
        name,
        &parts,
        fills,
        frame.to_vec(),
        connectors(4, 1, Some(h), true),
    )
}

/// A thin wall at the back of a plate, with studs on top if it's higher than
/// a brick.
fn panel(name: &str, studs: i32, bricks: i32) -> BrickShape {
    let (w, h) = (studs * S, bricks * B);
    let tall = bricks > 1;
    let mut boxes = vec![bx(0, 0, 0, w, P, S)];
    if tall {
        boxes.push(bx(0, P, 0, w, h - P, 2));
        boxes.push(bx(0, h - P, 0, w, h, S));
    } else {
        boxes.push(bx(0, P, 0, w, h, 2));
    }
    BrickShape::new(name, boxes, connectors(studs, 1, tall.then_some(h), true))
}

fn corner_panel(name: &str) -> BrickShape {
    let boxes = vec![
        bx(0, 0, 0, S, P, S),
        bx(0, P, 0, S, B, 2),
        bx(0, P, 2, 2, B, S),
    ];
    BrickShape::new(name, boxes, connectors(1, 1, None, true))
}

/// A fence a brick high: a rail on a plate, with bars between.
fn low_fence(name: &str) -> BrickShape {
    let l = 4 * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, l, B, S)],
        connectors(4, 1, None, true),
    );
    s.solid = vec![bx(0, 0, 3, l, P, 7), bx(0, B - 2, 4, l, B, 6)];
    let bars = (0..7).map(|k| bx(k * 6 + 1, P, 4, k * 6 + 3, B - 2, 6));
    s.solid.extend(bars);
    s
}
