//! What a player carries: material by colour, counted in 1 × 1 plates of
//! it, and parts by number.

use std::collections::BTreeMap;

use super::material::{Material, bulk};
use crate::colour::{self, *};
use crate::shape::{BrickKind, BrickShape, Colour, ShapeRegistry, TORCH, TORCH_ON_WALL};

/// All a bag holds, in 1 × 1 plates: 2000 2 × 4 bricks.
pub const ROOM: u32 = 48_000;

#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Bag {
    /// By colour: how much.
    pub stuff: BTreeMap<u16, u32>,
    /// By shape's name, which lasts where its number might not: how many.
    pub parts: BTreeMap<String, u32>,
}

/// What a kind of piece is made with.
#[derive(Clone, Debug, PartialEq)]
pub enum Cost {
    /// Its own colour, as much as it's big.
    Own(u32),
    /// A part: these colours, by hand. Its own colour is free to choose.
    Recipe(Vec<(Colour, u32)>),
    /// Only found.
    Found,
}

/// Ordinary pieces, which any colour makes.
fn plain(name: &str) -> bool {
    const PLAIN: [&str; 17] = [
        "brick_",
        "plate_",
        "tile_",
        "slope_",
        "round_",
        "cone_",
        "dome_",
        "dish_",
        "fence_",
        "trunk_",
        "palm_trunk_",
        "crystal_",
        "stala",
        "lamp_post",
        "seat",
        "bed_",
        "rebar",
    ];
    const PLANTS: [&str; 10] = [
        "flower",
        "palm_leaf",
        "plant",
        "seaweed",
        "coral",
        "fern",
        "vine",
        "grass_",
        "tulip",
        "inverted_",
    ];
    PLAIN.iter().chain(&PLANTS).any(|p| name.starts_with(p))
}

/// A part's recipe, by what its name starts with; else some metal.
fn recipe(name: &str) -> Vec<(Colour, u32)> {
    type Row = (&'static [&'static str], &'static [(Colour, u32)]);
    let table: &[Row] = &[
        (&["solar_"], &[(GLASS, 8), (COPPER, 4), (GOLD, 1)]),
        (&["battery_"], &[(METAL, 6), (COPPER, 6)]),
        (&["wire_connector", "wire_spool"], &[(COPPER, 2)]),
        (&["fiber", "pipe_"], &[(GLASS, 3)]),
        (
            &["gate_", "diode", "inverter", "attenuator", "amplifier"],
            &[(COPPER, 2), (GOLD, 1)],
        ),
        (
            &["relay", "switch_", "key_", "daylight"],
            &[(COPPER, 2), (METAL, 1)],
        ),
        (&["motor", "servo"], &[(METAL, 8), (COPPER, 8)]),
        (&["propeller", "rotor", "turntable"], &[(METAL, 8)]),
        (&["jet_engine"], &[(METAL, 24), (COPPER, 8), (GOLD, 2)]),
        (&["wheel", "small_wheels"], &[(METAL, 2), (BLACK, 8)]),
        (&["rope_spool", "belt"], &[(PLANKS, 2)]),
        (&["compass"], &[(METAL, 2), (GLASS, 1)]),
        (&["torch"], &[(BARK, 1)]),
        // (With the battery in it.)
        (&["flashlight"], &[(METAL, 4), (COPPER, 4), (GLASS, 1)]),
        (&["glider"], &[(PLANKS, 8), (LEAF, 16)]),
        (
            &["ice_picks", "climbing_claws", "grappling_hook"],
            &[(METAL, 8)],
        ),
        (&["gecko_gloves"], &[(LEAF, 16), (GOLD, 2)]),
    ];
    let of = table
        .iter()
        .find(|(names, _)| names.iter().any(|n| name.starts_with(n)));
    of.map_or_else(|| vec![(METAL, 2)], |(_, r)| r.to_vec())
}

pub fn cost(shape: &BrickShape) -> Cost {
    match shape.name.as_str() {
        "coin" | "gold_bar" => Cost::Found,
        name if plain(name) => Cost::Own(bulk(shape)),
        name => Cost::Recipe(recipe(name)),
    }
}

/// The name a part goes by in a bag: a switch is one, on or off, and a
/// torch one, wherever it was.
fn kept_as(name: &str) -> &str {
    match name {
        "switch_on" => "switch_off",
        TORCH_ON_WALL => TORCH,
        _ => name,
    }
}

/// What's got from mining a piece's colour: ore gives what's in it, and
/// the rest itself.
fn mined(c: Colour, amount: u32) -> Vec<(Colour, u32)> {
    match c {
        // (Copper lies with the iron.)
        IRON_ORE => vec![(METAL, amount - amount / 3), (COPPER, amount / 3)],
        GOLD_ORE => vec![(GOLD, amount)],
        LAMP_OFF => vec![(LAMP, amount)],
        _ => vec![(c, amount)],
    }
}

impl Bag {
    pub fn has(&self, c: Colour) -> u32 {
        self.stuff.get(&c.0).copied().unwrap_or(0)
    }

    /// How much there is of what a recipe wants as `c`: one wood is as good
    /// as another.
    fn has_like(&self, c: Colour) -> u32 {
        if Material::of(c) != Material::Wood {
            return self.has(c);
        }
        let wood = |&(k, _): &(&u16, &u32)| Material::of(Colour(*k)) == Material::Wood;
        let all = self.stuff.iter().filter(wood).map(|(_, n)| *n);
        all.fold(0, u32::saturating_add)
    }

    /// Take out `n` of `c`, which there is.
    fn take(&mut self, c: Colour, n: u32) {
        let left = self.has(c).saturating_sub(n);
        if left == 0 {
            self.stuff.remove(&c.0);
        } else {
            self.stuff.insert(c.0, left);
        }
    }

    /// Take out `n` of what's as good as `c`, that itself first.
    fn take_like(&mut self, c: Colour, mut n: u32) {
        let others: Vec<u16> = self.stuff.keys().copied().collect();
        let alike = |k: &Colour| Material::of(*k) == Material::of(c);
        for k in [c]
            .into_iter()
            .chain(others.into_iter().map(Colour).filter(alike))
        {
            let some = n.min(self.has(k));
            if some > 0 {
                self.take(k, some);
                n -= some;
            }
        }
    }

    /// How much of its room is taken.
    pub fn full(&self, reg: &ShapeRegistry) -> u32 {
        let part = |(name, n): (&String, &u32)| {
            let shape = reg.by_name(name).and_then(|id| reg.get(id));
            shape.map_or(1, bulk).saturating_mul(*n)
        };
        let parts = self.parts.iter().map(part);
        self.stuff
            .values()
            .copied()
            .chain(parts)
            .fold(0, u32::saturating_add)
    }

    /// Put in what taking down a piece gives. What there's no room for is
    /// left out; false if anything was.
    pub fn gather(&mut self, reg: &ShapeRegistry, kind: BrickKind) -> bool {
        let Some(shape) = reg.get(kind.shape) else {
            return true;
        };
        let mut room = ROOM.saturating_sub(self.full(reg));
        let mut all = true;
        match cost(shape) {
            Cost::Own(amount) => {
                for (c, n) in mined(kind.colour, amount) {
                    if n == 0 || !colour::is_buildable(c) {
                        continue;
                    }
                    let got = n.min(room);
                    room -= got;
                    all &= got == n;
                    if got > 0 {
                        *self.stuff.entry(c.0).or_default() += got;
                    }
                }
            }
            Cost::Recipe(_) | Cost::Found => {
                all = bulk(shape) <= room;
                if all {
                    *self.parts.entry(kept_as(&shape.name).into()).or_default() += 1;
                }
            }
        }
        all
    }

    /// Take out what a piece needs: the part itself if it's there, else
    /// what it's made of. False, and nothing's taken, if that's not there.
    pub fn spend(&mut self, reg: &ShapeRegistry, kind: BrickKind) -> bool {
        let Some(shape) = reg.get(kind.shape) else {
            return false;
        };
        let name = kept_as(&shape.name);
        if let Some(n) = self.parts.get_mut(name) {
            *n -= 1;
            if *n == 0 {
                self.parts.remove(name);
            }
            return true;
        }
        match cost(shape) {
            Cost::Own(amount) => {
                let enough = self.has(kind.colour) >= amount;
                if enough {
                    self.take(kind.colour, amount);
                }
                enough
            }
            Cost::Recipe(needs) => {
                let enough = needs.iter().all(|&(c, n)| self.has_like(c) >= n);
                if enough {
                    needs.iter().for_each(|&(c, n)| self.take_like(c, n));
                }
                enough
            }
            Cost::Found => false,
        }
    }

    /// Make a part of what it takes, to have rather than to build with.
    pub fn make(&mut self, reg: &ShapeRegistry, kind: BrickKind) -> bool {
        let Some(shape) = reg.get(kind.shape) else {
            return false;
        };
        if !matches!(cost(shape), Cost::Recipe(_)) || self.holds(&shape.name) {
            return false;
        }
        let made = self.spend(reg, kind);
        if made {
            self.parts.insert(kept_as(&shape.name).into(), 1);
        }
        made
    }

    /// Whether there's such a part in it, ready made.
    pub fn holds(&self, name: &str) -> bool {
        self.parts.contains_key(kept_as(name))
    }

    /// Call the parts in a bag that was saved what they go by.
    pub fn sort(&mut self) {
        for (name, n) in std::mem::take(&mut self.parts) {
            let of = self.parts.entry(kept_as(&name).into()).or_default();
            *of = of.saturating_add(n);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.stuff.is_empty() && self.parts.is_empty()
    }

    /// Take what's in `other`, as far as there's room.
    pub fn take_from(&mut self, reg: &ShapeRegistry, other: &mut Bag) {
        let mut room = ROOM.saturating_sub(self.full(reg));
        for (name, n) in &mut other.parts {
            let shape = reg.by_name(name).and_then(|id| reg.get(id));
            let size = shape.map_or(1, bulk).max(1);
            let got = (*n).min(room / size);
            if got > 0 {
                room -= got * size;
                *n -= got;
                *self.parts.entry(name.clone()).or_default() += got;
            }
        }
        for (&c, n) in &mut other.stuff {
            let got = (*n).min(room);
            if got > 0 {
                room -= got;
                *n -= got;
                *self.stuff.entry(c).or_default() += got;
            }
        }
        other.parts.retain(|_, n| *n > 0);
        other.stuff.retain(|_, n| *n > 0);
    }

    /// How many of a piece there's enough for.
    pub fn enough_for(&self, reg: &ShapeRegistry, kind: BrickKind) -> u32 {
        let Some(shape) = reg.get(kind.shape) else {
            return 0;
        };
        let made = match cost(shape) {
            Cost::Own(amount) => self.has(kind.colour) / amount,
            Cost::Recipe(needs) => (needs.iter())
                .map(|&(c, n)| self.has_like(c) / n)
                .min()
                .unwrap_or(0),
            Cost::Found => 0,
        };
        let ready = self.parts.get(kept_as(&shape.name)).copied().unwrap_or(0);
        made.saturating_add(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::ShapeId;

    fn kind(reg: &ShapeRegistry, name: &str, colour: Colour) -> BrickKind {
        let shape = reg.by_name(name).unwrap_or_else(|| panic!("{name}"));
        BrickKind { shape, colour }
    }

    #[test]
    fn a_mined_brick_builds_others_of_its_colour() {
        let reg = ShapeRegistry::builtin();
        let mut bag = Bag::default();
        assert!(bag.gather(&reg, kind(&reg, "brick_2x4", ROCK)));
        let plate = kind(&reg, "plate_2x4", ROCK);
        assert_eq!(bag.enough_for(&reg, plate), 3);
        for _ in 0..3 {
            assert!(bag.spend(&reg, plate));
        }
        assert!(!bag.spend(&reg, plate));
        assert_eq!(bag, Bag::default());
        assert!(!bag.spend(&reg, kind(&reg, "plate_1x1", RED)));
    }

    /// Building something and taking it down again never makes any more of
    /// anything: nobody gets rich by it.
    #[test]
    fn nothing_comes_from_nothing() {
        let reg = ShapeRegistry::builtin();
        for k in 0..reg.len() {
            for colour in [ROCK, GOLD, IRON_ORE, LAMP_OFF] {
                let kind = BrickKind {
                    shape: ShapeId(k as u16),
                    colour,
                };
                let mut bag = Bag::default();
                for c in 0..COLOURS.len() as u16 {
                    bag.stuff.insert(c, 100);
                }
                let before = bag.full(&reg);
                if !bag.spend(&reg, kind) {
                    continue;
                }
                let spent = before - bag.full(&reg);
                bag.gather(&reg, kind);
                let shape = reg.get(kind.shape).unwrap();
                if matches!(cost(shape), Cost::Own(_)) {
                    assert!(bag.full(&reg) <= before, "{}", shape.name);
                } else {
                    assert!(
                        spent > 0 && bag.parts[kept_as(&shape.name)] == 1,
                        "{}",
                        shape.name
                    );
                    assert!(bag.spend(&reg, kind), "{}", shape.name);
                    assert!(bag.parts.is_empty());
                }
            }
        }
    }

    #[test]
    fn ore_gives_what_is_in_it_and_motors_come_of_that() {
        let reg = ShapeRegistry::builtin();
        let mut bag = Bag::default();
        let motor = kind(&reg, "motor", YELLOW);
        assert_eq!(bag.enough_for(&reg, motor), 0);
        bag.gather(&reg, kind(&reg, "brick_2x4", IRON_ORE));
        assert_eq!((bag.has(METAL), bag.has(COPPER)), (16, 8));
        assert_eq!(bag.enough_for(&reg, motor), 1);
    }

    #[test]
    fn a_switch_taken_down_while_on_is_one_like_any_other() {
        let reg = ShapeRegistry::builtin();
        let (on, off) = (
            kind(&reg, "switch_on", YELLOW),
            kind(&reg, "switch_off", YELLOW),
        );
        let mut bag = Bag::default();
        bag.gather(&reg, on);
        assert_eq!(bag.enough_for(&reg, off), 1);
        assert!(bag.spend(&reg, off) && bag.is_empty());
        bag.parts
            .extend([("switch_on".into(), 2), ("switch_off".into(), 1)]);
        bag.sort();
        assert_eq!(bag.enough_for(&reg, off), 3);
    }

    #[test]
    fn torches_come_of_any_wood_and_go_on_floors_and_walls_alike() {
        let reg = ShapeRegistry::builtin();
        let mut bag = Bag::default();
        bag.gather(&reg, kind(&reg, "plate_1x2", BIRCH));
        let torch = kind(&reg, TORCH, RED);
        assert_eq!(bag.enough_for(&reg, torch), 2);
        assert!(bag.spend(&reg, kind(&reg, TORCH_ON_WALL, RED)));
        assert_eq!(bag.has(BIRCH), 1);
        bag.gather(&reg, kind(&reg, TORCH_ON_WALL, RED));
        assert_eq!(bag.parts[TORCH], 1);
        assert_eq!(bag.enough_for(&reg, torch), 2);
        // To build with, a colour is itself.
        assert!(!bag.spend(&reg, kind(&reg, "plate_1x1", BARK)));
        // The wood it asks for goes first.
        let mut bag = Bag::default();
        bag.stuff.extend([(BARK.0, 1), (PLANKS.0, 9)]);
        assert!(bag.spend(&reg, torch) && bag.has(BARK) == 0 && bag.has(PLANKS) == 9);
    }

    #[test]
    fn a_dropped_bag_is_taken_up_as_far_as_there_is_room() {
        let reg = ShapeRegistry::builtin();
        let (mut mine, mut lost) = (Bag::default(), Bag::default());
        mine.stuff.insert(ROCK.0, ROOM - 100);
        lost.stuff.extend([(ROCK.0, 60), (SAND.0, 60)]);
        mine.take_from(&reg, &mut lost);
        assert_eq!(mine.full(&reg), ROOM);
        assert_eq!(lost.full(&reg), 20);
        Bag::default().take_from(&reg, &mut lost);
        assert!(lost.is_empty());
    }

    #[test]
    fn a_tool_is_made_once_and_kept() {
        let reg = ShapeRegistry::builtin();
        let glider = kind(&reg, "glider", DARK_GREY);
        let mut bag = Bag::default();
        assert!(!bag.make(&reg, glider));
        bag.stuff.extend([(PLANKS.0, 20), (LEAF.0, 40)]);
        assert!(bag.make(&reg, glider) && bag.holds("glider"));
        assert!(!bag.make(&reg, glider));
        assert_eq!(bag.has(PLANKS), 12);
        assert!(!bag.make(&reg, kind(&reg, "brick_2x4", PLANKS)));
    }

    #[test]
    fn a_full_bag_takes_no_more() {
        let reg = ShapeRegistry::builtin();
        let mut bag = Bag::default();
        bag.stuff.insert(ROCK.0, ROOM - 10);
        assert!(!bag.gather(&reg, kind(&reg, "brick_2x4", SAND)));
        assert_eq!((bag.has(SAND), bag.full(&reg)), (10, ROOM));
        let motor = kind(&reg, "motor", YELLOW);
        assert!(!bag.gather(&reg, motor) && bag.parts.is_empty());
    }
}
