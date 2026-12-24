//! What gear (`survival/gear.rs`) looks like lying in a cell: never built,
//! as the other tools.

use super::tools::tool;
use super::*;

/// A grade's colours: what it's of, and what sets it off.
pub const LOOKS: [(&str, Colour, Colour); 4] = [
    ("iron", c::METAL, c::DARK_GREY),
    ("crystal", c::CRYSTAL_BLUE, c::GOLD),
    ("obsidian", c::OBSIDIAN, c::MAGMA),
    ("heartstone", c::CRYSTAL_RUBY, c::GOLD),
];

/// All of it, by grade.
pub(super) fn all() -> impl Iterator<Item = BrickShape> {
    LOOKS
        .into_iter()
        .flat_map(|look| [tools(look), sword(look), armour(look)])
}

/// A pickaxe and a shovel, side by side.
fn tools((of, main, trim): (&str, Colour, Colour)) -> BrickShape {
    let parts = vec![
        (bx(5, 0, 9, 7, 19, 11), c::PLANKS_DARK),
        (bx(0, 16, 9, 2, 19, 11), main),
        (bx(1, 19, 9, 11, 22, 11), main),
        (bx(10, 16, 9, 12, 19, 11), main),
        (bx(4, 18, 8, 8, 23, 12), trim),
        (bx(15, 9, 9, 17, 24, 11), c::PLANKS_DARK),
        (bx(13, 2, 9, 19, 9, 11), main),
        (bx(14, 0, 9, 18, 2, 11), main),
        (bx(14, 8, 8, 18, 10, 12), trim),
    ];
    tool(&format!("{of}_tools"), (2 * S, 2 * B, 2 * S), parts)
}

fn sword((of, main, trim): (&str, Colour, Colour)) -> BrickShape {
    let parts = vec![
        (bx(8, 0, 8, 12, 2, 12), trim),
        (bx(9, 2, 9, 11, 6, 11), c::BLACK),
        (bx(4, 6, 8, 16, 8, 12), trim),
        (bx(8, 8, 9, 12, 21, 11), main),
        (bx(9, 21, 9, 11, 24, 11), main),
    ];
    tool(&format!("{of}_sword"), (2 * S, 2 * B, 2 * S), parts)
}

/// A breastplate with its shoulders, a helmet over it.
fn armour((of, main, trim): (&str, Colour, Colour)) -> BrickShape {
    let parts = vec![
        (bx(4, 0, 6, 16, 2, 14), trim),
        (bx(3, 2, 5, 17, 12, 15), main),
        (bx(9, 3, 4, 11, 11, 5), trim),
        (bx(0, 8, 6, 3, 13, 14), main),
        (bx(17, 8, 6, 20, 13, 14), main),
        (bx(6, 14, 6, 14, 22, 14), main),
        (bx(7, 16, 5, 13, 18, 6), c::BLACK),
        (bx(9, 19, 5, 11, 24, 15), trim),
    ];
    tool(&format!("{of}_armour"), (2 * S, 2 * B, 2 * S), parts)
}
