//! Plans: something built, by itself, to keep, look at and build again.
//! (docs/building.md §2.)

use std::collections::BTreeMap;

use crate::cable::Cable;
use crate::protocol::WireBrick;
use crate::shape::ShapeRegistry;
use crate::survival::bag::{Cost, cost};

/// The most bricks a plan that's built into the world may have, and how far
/// apart they may be along any axis (units). One that's set down loose is
/// held to a vehicle's limits (`craft.rs`).
pub const MAX_BRICKS: usize = 20_000;
pub const MAX_SIZE: i64 = 6400;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub name: String,
    /// Set down as one loose thing, as a vehicle is, rather than built into
    /// the world.
    pub loose: bool,
    /// The lowest corner of the box round them is at the origin.
    pub bricks: Vec<WireBrick>,
    pub cables: Vec<Cable>,
}

/// What building something takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bill {
    /// Material by colour, as a bag counts it: what plain pieces take, and
    /// what the parts are made of.
    pub stuff: BTreeMap<u16, u32>,
    /// Pieces by shape and colour (their numbers): how many.
    pub pieces: BTreeMap<(u16, u16), u32>,
    /// Pieces that can only be found, by shape: how many.
    pub found: BTreeMap<u16, u32>,
}

impl Bill {
    pub fn of(reg: &ShapeRegistry, bricks: &[WireBrick]) -> Self {
        let mut bill = Self::default();
        for b in bricks.iter().filter_map(|b| b.brick(reg)) {
            let Some(shape) = reg.get(b.kind.shape) else {
                continue;
            };
            let (shape_id, colour) = (b.kind.shape.0, b.kind.colour.0);
            *bill.pieces.entry((shape_id, colour)).or_default() += 1;
            match cost(shape) {
                Cost::Own(n) => *bill.stuff.entry(colour).or_default() += n,
                Cost::Recipe(needs) => {
                    for (c, n) in needs {
                        *bill.stuff.entry(c.0).or_default() += n;
                    }
                }
                Cost::Found => *bill.found.entry(shape_id).or_default() += 1,
            }
        }
        bill
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{COPPER, METAL, RED};

    #[test]
    fn a_bill_counts_pieces_and_what_they_are_made_of() {
        let reg = ShapeRegistry::builtin();
        let piece = |name: &str, colour: u16, x: i64| WireBrick {
            shape: reg.by_name(name).unwrap().0,
            colour,
            pos: [x, 0, 0],
            orient: 0,
            state: 0,
        };
        let plate = piece("plate_1x1", RED.0, 0);
        let bricks = [
            plate,
            WireBrick {
                pos: [0, 4, 0],
                ..plate
            },
            piece("motor", 0, 100),
            piece("coin", 0, 200),
        ];
        let bill = Bill::of(&reg, &bricks);
        assert_eq!(bill.pieces[&(plate.shape, RED.0)], 2);
        assert_eq!(bill.stuff[&RED.0], 2);
        assert_eq!((bill.stuff[&METAL.0], bill.stuff[&COPPER.0]), (8, 8));
        assert_eq!(bill.found.values().sum::<u32>(), 1);
    }
}
