//! Plans: something built, by itself, to keep, look at and build again.
//! (docs/building.md §2.)

use std::collections::BTreeMap;

use glam::I64Vec3;

use crate::cable::Cable;
use crate::craft::{Craft, around};
use crate::protocol::WireBrick;
use crate::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use crate::survival::bag::{Bag, Cost, cost};
use crate::world::{Brick, World};

pub mod file;
pub mod take;
pub mod turn;

pub use file::{Missing, PlanError};
pub use take::Taken;
pub use turn::{Pose, Posed};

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

/// Longest name a plan has, in characters.
pub const MAX_NAME: usize = 48;
/// The most cables one has.
pub const MAX_CABLES: usize = 4 * crate::craft::MAX_VEHICLE_BRICKS;

impl Plan {
    /// A plan of these, wherever they are.
    pub fn of(
        reg: &ShapeRegistry,
        name: &str,
        loose: bool,
        bricks: &[Brick],
        cables: &[Cable],
    ) -> Self {
        let from = around(reg, bricks).map_or(I64Vec3::ZERO, |b| b.min);
        let moved = |b: &Brick| {
            let mut kind = b.kind;
            // (What has colours of its own is kept in those.)
            if let Some(own) = reg.get(kind.shape).and_then(|s| s.paint.as_ref()) {
                kind.colour = own.base();
            }
            WireBrick::new(&Brick {
                kind,
                pos: b.pos - from,
                ..*b
            })
        };
        Self {
            name: clean_name(name),
            loose,
            bricks: bricks.iter().map(moved).collect(),
            cables: (cables.iter())
                .map(|c| c.moved(|p| p - from, |d| d))
                .collect(),
        }
    }

    pub fn of_craft(reg: &ShapeRegistry, name: &str, loose: bool, craft: &Craft) -> Self {
        let bricks: Vec<_> = craft.bricks.iter().filter_map(|b| b.brick(reg)).collect();
        Self::of(reg, name, loose, &bricks, &craft.cables)
    }

    /// Its bricks, for the world. (Those there are none of are left out.)
    pub fn placed(&self, reg: &ShapeRegistry) -> Vec<Brick> {
        self.bricks.iter().filter_map(|b| b.brick(reg)).collect()
    }

    /// How big it is, in units.
    pub fn size(&self, reg: &ShapeRegistry) -> I64Vec3 {
        around(reg, &self.placed(reg)).map_or(I64Vec3::ZERO, |b| b.max - b.min)
    }

    /// Why it can't be set down loose, if it can't.
    pub fn not_loose(&self, reg: &ShapeRegistry) -> Option<&'static str> {
        use crate::craft::{MAX_VEHICLE_BRICKS, MAX_VEHICLE_SIZE};
        if self.bricks.len() > MAX_VEHICLE_BRICKS {
            return Some("it has too many pieces to be loose");
        }
        if self.size(reg).max_element() > MAX_VEHICLE_SIZE {
            return Some("it's too big to be loose");
        }
        let craft = Craft {
            bricks: self.bricks.clone(),
            cables: self.cables.clone(),
        };
        (craft.sound(reg).is_none()).then_some("it isn't all joined, so it can't be loose")
    }

    /// Its bricks in a world of their own, at the origin, and its cables. A
    /// brick that's in another isn't there.
    pub fn world(&self, reg: &ShapeRegistry) -> World {
        let mut world = World::new();
        for b in self.placed(reg) {
            let _ = world.place(reg, b);
        }
        for c in self.cables.iter().filter(|c| c.valid()) {
            world.add_cable(c);
        }
        world
    }
}

/// Tidy a plan's name, typed in or from a file: one line, short enough.
pub fn clean_name(name: &str) -> String {
    let name: String = (name.trim().chars())
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        "Unnamed".into()
    } else {
        name
    }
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

    /// What of it there isn't in `bag`: material by colour, and pieces that
    /// can only be found, by shape. (A part that's there needn't be made.)
    pub fn short(
        &self,
        reg: &ShapeRegistry,
        bag: &Bag,
    ) -> (BTreeMap<u16, u32>, BTreeMap<u16, u32>) {
        let mut left = bag.clone();
        let mut found = BTreeMap::new();
        let mut stuff: BTreeMap<u16, u32> = BTreeMap::new();
        for (&(shape, colour), &n) in &self.pieces {
            let kind = BrickKind {
                shape: ShapeId(shape),
                colour: Colour(colour),
            };
            let got = (0..n).take_while(|_| left.spend(reg, kind)).count() as u32;
            let Some(shape) = reg.get(kind.shape).filter(|_| got < n) else {
                continue;
            };
            let mut lacks = |c: u16, each: u32| *stuff.entry(c).or_default() += each * (n - got);
            match cost(shape) {
                Cost::Own(each) => lacks(colour, each),
                Cost::Recipe(needs) => needs.iter().for_each(|(c, each)| lacks(c.0, *each)),
                Cost::Found => *found.entry(kind.shape.0).or_default() += n - got,
            }
        }
        // (There may be some, though not enough for a whole piece.)
        for (c, n) in &mut stuff {
            *n = n.saturating_sub(left.has(Colour(*c)));
        }
        stuff.retain(|_, n| *n > 0);
        (stuff, found)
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

    #[test]
    fn what_is_short_leaves_out_what_the_bag_has() {
        let reg = ShapeRegistry::builtin();
        let piece = |name: &str, colour: u16| WireBrick {
            shape: reg.by_name(name).unwrap().0,
            colour,
            pos: [0; 3],
            orient: 0,
            state: 0,
        };
        let bricks = [
            piece("plate_1x1", RED.0),
            piece("plate_1x1", RED.0),
            piece("motor", 0),
            piece("motor", 0),
            piece("coin", 0),
        ];
        let bill = Bill::of(&reg, &bricks);
        let mut bag = Bag::default();
        bag.stuff.insert(RED.0, 1);
        bag.stuff.insert(METAL.0, 3);
        bag.parts.insert("motor".into(), 1);
        let (stuff, found) = bill.short(&reg, &bag);
        assert_eq!(stuff[&RED.0], 1);
        // (One motor's there; of the other's metal, some.)
        assert_eq!((stuff[&METAL.0], stuff[&COPPER.0]), (5, 8));
        assert_eq!(found.len(), 1);
        bag.stuff.extend([(RED.0, 2), (METAL.0, 8), (COPPER.0, 8)]);
        bag.parts.insert("coin".into(), 1);
        assert_eq!(bill.short(&reg, &bag), Default::default());
    }
}
