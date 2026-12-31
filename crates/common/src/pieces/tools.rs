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

/// The silhouette and the colour of the lettering, for the inventory.
pub(super) fn rifle(skin: crate::protocol::RifleSkin, lettering: Colour) -> BrickShape {
    // The first box also sets the tool's base colour.
    let mut parts = vec![
        (bx(0, 10, 1, 4, 13, 4), c::BLACK),
        (bx(4, 11, 2, 10, 12, 3), c::METAL),
        (bx(10, 10, 0, 22, 13, 5), c::ANODISED),
        (bx(10, 13, 1, 22, 14, 4), c::ANODISED),
        (bx(11, 14, 1, 15, 16, 4), c::TAN),
        (bx(22, 10, 1, 23, 14, 4), c::METAL),
        (bx(23, 8, 1, 36, 14, 4), c::ANODISED),
        (bx(24, 11, 0, 32, 12, 1), lettering),
        (bx(24, 11, 4, 32, 12, 5), lettering),
        (bx(26, 14, 1, 30, 16, 4), c::WORN_ANODISED),
        (bx(25, 16, 0, 32, 19, 5), c::ANODISED),
        (bx(27, 19, 2, 29, 20, 3), c::ANODISED),
        (bx(23, 6, 0, 28, 8, 5), c::ANODISED),
        (bx(23, 3, 1, 27, 6, 4), c::POLYMER),
        (bx(22, 1, 1, 26, 3, 4), c::POLYMER),
        (bx(21, 0, 1, 26, 1, 4), c::POLYMER),
        (bx(31, 5, 1, 34, 8, 4), c::POLYMER),
        (bx(32, 2, 1, 35, 5, 4), c::POLYMER),
        (bx(36, 10, 1, 41, 13, 4), c::WORN_ANODISED),
        (bx(41, 10, 0, 49, 14, 5), c::POLYMER),
        (bx(48, 5, 0, 50, 10, 5), c::POLYMER),
        (bx(49, 10, 0, 50, 14, 5), c::POLYMER),
    ];
    for i in 0..5 {
        parts.push((
            bx(41 + i, 9 - i, 1, (45 + i).min(48), 10 - i, 4),
            c::POLYMER,
        ));
    }
    tool(skin.name(), (50, 20, 5), parts)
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

/// A net lying on its side: a hoop with mesh in it, and its pole.
pub(super) fn fishing_net() -> BrickShape {
    let mut parts = vec![
        (bx(9, 2, 20, 11, 4, 40), c::PLANKS_DARK),
        (bx(5, 1, 0, 15, 5, 2), c::METAL),
        (bx(5, 1, 18, 15, 5, 20), c::METAL),
        (bx(1, 1, 4, 3, 5, 16), c::METAL),
        (bx(17, 1, 4, 19, 5, 16), c::METAL),
    ];
    for (x, z) in [(3, 2), (15, 2), (3, 16), (15, 16)] {
        parts.push((bx(x, 1, z, x + 2, 5, z + 2), c::METAL));
    }
    for k in [6, 9, 12] {
        parts.push((bx(k, 0, 2, k + 1, 1, 18), c::WHITE));
        parts.push((bx(3, 0, k, 17, 1, k + 1), c::WHITE));
    }
    tool("fishing_net", (2 * S, 8, 4 * S), parts)
}

/// A rod leaning up, its line hanging from it with a float.
pub(super) fn fishing_rod() -> BrickShape {
    let mut parts: Vec<_> = (0..6)
        .map(|k| {
            let (z, y) = (34 - 6 * k, 4 + 5 * k);
            let colour = if k == 0 { c::BLACK } else { c::REDDISH_BROWN };
            (bx(9, y, z, 11, y + 6, z + 6), colour)
        })
        .collect();
    parts.push((bx(7, 6, 26, 13, 11, 30), c::METAL));
    parts.push((bx(9, 14, 3, 10, 34, 4), c::WHITE));
    parts.push((bx(8, 11, 2, 11, 14, 5), c::RED));
    parts.push((bx(8, 8, 2, 11, 11, 5), c::WHITE));
    tool("fishing_rod", (2 * S, 36, 4 * S), parts)
}

/// What's caught, as it's kept in a bag: one of each kind that can be.
pub(super) fn fish() -> impl Iterator<Item = BrickShape> {
    use crate::fauna::band::sea::Kind;
    Kind::ALL.into_iter().filter_map(|kind| {
        let name = kind.piece()?;
        Some(match kind {
            Kind::Starfish => starfish(name),
            Kind::Seahorse => seahorse(name),
            Kind::Crab => crab(name),
            _ => {
                // Its back, belly and fins; and how high it is.
                let (back, belly, fin, tall) = match kind {
                    Kind::Anthias => (c::ORANGE, c::YELLOW, c::ORANGE, 6),
                    Kind::Tang => (c::YELLOW, c::YELLOW, c::YELLOW, 10),
                    Kind::Idol => (c::WHITE, c::YELLOW, c::BLACK, 12),
                    Kind::Tuna => (c::DARK_BLUE, c::LIGHT_GREY, c::YELLOW, 9),
                    Kind::Minnow => (c::SAND_GREEN, c::WHITE, c::CREAM, 4),
                    Kind::Perch => (c::DARK_GREEN, c::CREAM, c::ORANGE, 8),
                    Kind::Lantern => (c::BLACK, c::LAMP, c::DARK_GREY, 5),
                    Kind::Clown => (c::ORANGE, c::ORANGE, c::WHITE, 7),
                    _ => (c::DARK_BLUE, c::WHITE, c::LIGHT_GREY, 5),
                };
                one_fish(name, (back, belly, fin), tall)
            }
        })
    })
}

/// A fish swimming towards -x, its side to who looks at it.
fn one_fish(name: &str, (back, belly, fin): (Colour, Colour, Colour), tall: i32) -> BrickShape {
    let (y, mid) = (3, 3 + tall / 2);
    let parts = vec![
        (bx(5, mid, 8, 19, y + tall, 12), back),
        (bx(5, y, 8, 19, mid, 12), belly),
        (bx(2, y + 1, 8, 5, y + tall - 1, 12), back),
        (bx(19, y + 1, 9, 23, y + tall - 1, 11), back),
        (bx(23, y - 1, 9, 27, y + 1, 11), fin),
        (bx(23, y + tall - 1, 9, 27, y + tall + 1, 11), fin),
        (bx(22, y + 1, 9, 25, y + tall - 1, 11), fin),
        (bx(9, y + tall, 9, 17, y + tall + 2, 11), fin),
        (bx(11, y - 2, 9, 15, y, 11), fin),
        (
            bx(12, y, 7, 14, y + tall, 13),
            if fin == c::LIGHT_GREY { back } else { fin },
        ),
        (bx(4, mid, 7, 6, mid + 2, 13), c::BLACK),
    ];
    tool(name, (3 * S, tall + 6, 2 * S), parts)
}

fn starfish(name: &str) -> BrickShape {
    let parts = vec![
        (bx(7, 0, 7, 13, 5, 13), c::ORANGE),
        (bx(8, 0, 1, 12, 3, 7), c::ORANGE),
        (bx(1, 0, 6, 7, 3, 10), c::ORANGE),
        (bx(13, 0, 6, 19, 3, 10), c::ORANGE),
        (bx(3, 0, 13, 8, 3, 18), c::ORANGE),
        (bx(12, 0, 13, 17, 3, 18), c::ORANGE),
        (bx(9, 5, 9, 11, 6, 11), c::YELLOW),
    ];
    tool(name, (2 * S, 8, 2 * S), parts)
}

fn seahorse(name: &str) -> BrickShape {
    let parts = vec![
        (bx(3, 19, 8, 9, 22, 11), c::YELLOW),
        (bx(8, 17, 7, 14, 24, 12), c::YELLOW),
        (bx(9, 20, 6, 11, 22, 13), c::BLACK),
        (bx(10, 24, 9, 12, 27, 10), c::ORANGE),
        (bx(8, 8, 7, 14, 17, 12), c::YELLOW),
        (bx(7, 9, 8, 8, 15, 11), c::CREAM),
        (bx(14, 10, 9, 17, 15, 10), c::ORANGE),
        (bx(10, 3, 8, 14, 8, 11), c::YELLOW),
        (bx(6, 1, 8, 12, 3, 11), c::YELLOW),
        (bx(5, 3, 8, 7, 5, 11), c::YELLOW),
    ];
    tool(name, (2 * S, 28, 2 * S), parts)
}

fn crab(name: &str) -> BrickShape {
    let mut parts = vec![
        (bx(5, 3, 7, 15, 8, 15), c::CORAL),
        (bx(7, 8, 9, 13, 9, 14), c::CORAL),
        (bx(7, 8, 6, 8, 11, 7), c::BLACK),
        (bx(12, 8, 6, 13, 11, 7), c::BLACK),
        (bx(1, 4, 1, 6, 8, 5), c::ORANGE),
        (bx(14, 4, 1, 19, 8, 5), c::ORANGE),
        (bx(2, 4, 5, 5, 6, 8), c::CORAL),
        (bx(15, 4, 5, 18, 6, 8), c::CORAL),
    ];
    for z in [9, 12, 15] {
        parts.push((bx(1, 0, z, 5, 4, z + 1), c::CORAL));
        parts.push((bx(15, 0, z, 19, 4, z + 1), c::CORAL));
    }
    tool(name, (2 * S, 12, 2 * S), parts)
}
