//! What's held in the hand or worn.

use super::*;
use crate::shape::{TORCH, TORCH_ON_WALL};

/// A spool of cable: not built, but held to string cables between
/// connectors (§5.4).
pub(super) fn spool(name: &str, cable: Colour) -> BrickShape {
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

/// Something held to get about with (the client's `tools`): like a spool
/// it's never built, so it connects to nothing.
pub(super) fn tool(name: &str, size: (i32, i32, i32), parts: Vec<(UnitBox, Colour)>) -> BrickShape {
    let mut s = BrickShape::new(name, vec![bx(0, 0, 0, size.0, size.1, size.2)], Vec::new());
    s.solid = parts.iter().map(|p| p.0).collect();
    let n = parts.len();
    paint(s, |i| parts[i].1, n, c::DARK_GREY)
}

/// A pair of ice picks, side by side.
pub(super) fn ice_picks() -> BrickShape {
    let mut parts = Vec::new();
    for (x, z) in [(3, 0), (13, 4)] {
        parts.push((bx(x, 0, z + 9, x + 3, 9, z + 12), c::BLACK));
        parts.push((bx(x, 9, z + 9, x + 3, 21, z + 12), c::ORANGE));
        parts.push((bx(x, 21, z + 5, x + 3, 24, z + 15), c::LIGHT_GREY));
        parts.push((bx(x, 19, z + 2, x + 3, 23, z + 5), c::LIGHT_GREY));
        parts.push((bx(x + 1, 16, z, x + 2, 20, z + 2), c::LIGHT_GREY));
    }
    tool("ice_picks", (2 * S, 2 * B, 2 * S), parts)
}

/// Climbing claws: a pair of cuffs with bent steel fingers on them.
pub(super) fn climbing_claws() -> BrickShape {
    let mut parts = Vec::new();
    for x in [0, 11] {
        parts.push((bx(x + 1, 0, 6, x + 8, 7, 14), c::BLACK));
        parts.push((bx(x, 3, 5, x + 9, 5, 15), c::YELLOW));
        parts.push((bx(x, 7, 5, x + 9, 13, 14), c::DARK_GREY));
        for f in [0, 4, 7] {
            parts.push((bx(x + f, 13, 8, x + f + 2, 21, 11), c::LIGHT_GREY));
            parts.push((bx(x + f, 19, 3, x + f + 2, 22, 8), c::LIGHT_GREY));
            parts.push((bx(x + f, 15, 1, x + f + 2, 19, 3), c::LIGHT_GREY));
        }
    }
    tool("climbing_claws", (2 * S, 2 * B, 2 * S), parts)
}

/// Gecko gloves: a pair of green ones, fingers spread, their pads pale.
pub(super) fn gecko_gloves() -> BrickShape {
    let mut parts = Vec::new();
    for (x, thumb) in [(1, 0), (11, 18)] {
        parts.push((bx(x + 1, 0, 8, x + 7, 5, 13), c::DARK_GREEN));
        parts.push((bx(x, 5, 7, x + 8, 14, 13), c::LIME));
        parts.push((bx(x + 1, 6, 6, x + 7, 13, 7), c::WHITE));
        parts.push((bx(thumb, 8, 8, thumb + 2, 12, 12), c::LIME));
        for f in [0, 3, 6] {
            parts.push((bx(x + f, 14, 8, x + f + 2, 20, 11), c::LIME));
            parts.push((bx(x + f, 20, 7, x + f + 2, 23, 12), c::LIME));
            parts.push((bx(x + f, 20, 6, x + f + 2, 23, 7), c::WHITE));
        }
    }
    tool("gecko_gloves", (2 * S, 2 * B, 2 * S), parts)
}

/// A compass lying on its back: a round case with its needle, and the
/// altimeter's window below.
pub(super) fn compass() -> BrickShape {
    let parts = vec![
        (bx(5, 0, 0, 15, 5, 14), c::GOLD),
        (bx(3, 0, 2, 17, 5, 12), c::GOLD),
        (bx(2, 0, 14, 18, 5, 20), c::DARK_GREY),
        (bx(6, 5, 1, 14, 6, 13), c::BLACK),
        (bx(4, 5, 3, 16, 6, 11), c::BLACK),
        (bx(9, 6, 2, 11, 7, 7), c::RED),
        (bx(9, 6, 7, 11, 7, 12), c::WHITE),
        (bx(4, 5, 15, 16, 6, 19), c::BLACK),
        (bx(6, 6, 16, 7, 7, 18), c::LAMP),
        (bx(8, 6, 16, 10, 7, 18), c::LAMP),
        (bx(11, 6, 16, 13, 7, 18), c::LAMP),
    ];
    tool("compass", (2 * S, 8, 2 * S), parts)
}

/// A grappling hook standing on its coil of rope.
pub(super) fn grappling_hook() -> BrickShape {
    let mut parts = vec![
        (bx(3, 0, 1, 17, 5, 19), c::TAN),
        (bx(1, 1, 3, 3, 4, 17), c::TAN),
        (bx(17, 1, 3, 19, 4, 17), c::TAN),
        (bx(9, 5, 9, 11, 24, 11), c::DARK_GREY),
    ];
    for b in [
        bx(3, 7, 9, 9, 9, 11),
        bx(3, 9, 9, 5, 15, 11),
        bx(11, 7, 9, 17, 9, 11),
        bx(15, 9, 9, 17, 15, 11),
        bx(9, 7, 3, 11, 9, 9),
        bx(9, 9, 3, 11, 15, 5),
        bx(9, 7, 11, 11, 9, 17),
        bx(9, 9, 15, 11, 15, 17),
    ] {
        parts.push((b, c::LIGHT_GREY));
    }
    tool("grappling_hook", (2 * S, 2 * B, 2 * S), parts)
}

/// A glider: a striped wing over the bar it's held by.
pub(super) fn glider() -> BrickShape {
    let mut parts: Vec<_> = (0..5)
        .map(|k| {
            let sail = if k % 2 == 0 { c::ORANGE } else { c::WHITE };
            let half = 4 + 4 * k;
            (bx(20 - half, 10, 4 * k, 20 + half, B, 4 * k + 4), sail)
        })
        .collect();
    for b in [
        bx(12, 0, 9, 28, 2, 11),
        bx(12, 2, 9, 14, 10, 11),
        bx(26, 2, 9, 28, 10, 11),
    ] {
        parts.push((b, c::DARK_GREY));
    }
    tool("glider", (4 * S, B, 2 * S), parts)
}

/// A torch: a stick with a burning head, standing on a stud.
pub(super) fn torch() -> BrickShape {
    let parts = vec![
        (bx(4, P, 4, 6, 17, 6), c::PLANKS_DARK),
        (bx(2, 0, 2, 8, P, 8), c::DARK_GREY),
        (bx(3, 15, 3, 7, 17, 7), c::DARK_GREY),
        (bx(3, 17, 3, 7, 22, 7), c::FLAME),
        (bx(4, 22, 4, 6, 24, 6), c::FLAME),
    ];
    let mut s = tool(TORCH, (S, 2 * B, S), parts);
    s.connectors = connectors(1, 1, None, true);
    s
}

/// The same leaning out from a wall behind it (z = 0), which it's clipped to.
pub(super) fn torch_on_wall() -> BrickShape {
    let parts = vec![
        (bx(4, 2, 1, 6, 8, 3), c::PLANKS_DARK),
        (bx(4, 7, 2, 6, 13, 4), c::PLANKS_DARK),
        (bx(4, 12, 3, 6, 17, 5), c::PLANKS_DARK),
        (bx(3, 3, 0, 7, 6, 4), c::DARK_GREY),
        (bx(3, 15, 2, 7, 17, 6), c::DARK_GREY),
        (bx(3, 17, 2, 7, 22, 6), c::FLAME),
        (bx(4, 22, 3, 6, 24, 5), c::FLAME),
    ];
    let mut s = tool(TORCH_ON_WALL, (S, 2 * B, S), parts);
    s.connectors = vec![Connector {
        pos: IVec3::new(S / 2, 4, 0),
        dir: Dir::NegZ,
        kind: ConnectorKind::Clip,
    }];
    s
}

/// A flashlight lying on its side, its lens towards -z.
pub(super) fn flashlight() -> BrickShape {
    let parts = vec![
        (bx(7, 2, 7, 13, 8, 20), c::DARK_GREY),
        (bx(8, 1, 8, 12, 9, 19), c::DARK_GREY),
        (bx(6, 1, 2, 14, 9, 7), c::BLACK),
        (bx(5, 2, 2, 15, 8, 7), c::BLACK),
        (bx(6, 2, 1, 14, 8, 2), c::LAMP),
        (bx(9, 9, 10, 11, 10, 13), c::RED),
    ];
    tool("flashlight", (2 * S, B, 2 * S), parts)
}

/// A trowel lying flat: a pointed blade towards -z, and its handle.
pub(super) fn trowel(name: &str, blade: Colour, handle: Colour) -> BrickShape {
    let mut parts: Vec<_> = (0..5)
        .map(|k| (bx(9 - k, 1, 2 * k, 11 + k, 2, 2 * k + 2), blade))
        .collect();
    parts.push((bx(5, 1, 10, 15, 2, 11), blade));
    parts.push((bx(9, 2, 9, 11, 4, 11), c::LIGHT_GREY));
    parts.push((bx(9, 4, 9, 11, 6, 13), c::LIGHT_GREY));
    parts.push((bx(8, 3, 13, 12, 7, 19), handle));
    parts.push((bx(9, 4, 19, 11, 6, 20), c::BLACK));
    tool(name, (2 * S, 8, 2 * S), parts)
}
