//! Gear: better tools to mine with, something to hit harder with, and
//! something worn against harm (docs/progression.md §2). Each is a part in
//! the bag (`bag.rs` has what it takes), and the best there is of each is
//! used and worn by itself. None wears out, and none is lost by dying.
//!
//! Both sides reckon with the same: [`Kit::of`] a bag, then [`Kit::seconds`],
//! [`Kit::blow`] and [`Kit::through`].

use super::bag::Bag;
use super::health::Harm;
use super::material;
use crate::shape::BrickShape;
use crate::world::Brick;

/// What there is of gear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    /// Pickaxe, shovel, axe and hammer, all better at once.
    Tools,
    Sword,
    Armour,
}

pub const PIECES: [Piece; 3] = [Piece::Tools, Piece::Sword, Piece::Armour];

/// How many grades there are over what everyone has (which is 0).
pub const GRADES: u8 = 4;

/// The shapes' names, by piece and grade.
const NAMES: [[&str; GRADES as usize]; 3] = [
    [
        "iron_tools",
        "crystal_tools",
        "obsidian_tools",
        "heartstone_tools",
    ],
    [
        "iron_sword",
        "crystal_sword",
        "obsidian_sword",
        "heartstone_sword",
    ],
    [
        "iron_armour",
        "crystal_armour",
        "obsidian_armour",
        "heartstone_armour",
    ],
];

/// How many times as fast one mines, by grade.
const FASTER: [f32; GRADES as usize + 1] = [1.0, 1.5, 2.0, 2.8, 3.5];
/// Half hearts a blow takes from a foe, and from another player: fights
/// between players would be over before they'd begun.
const BLOWS: [u8; GRADES as usize + 1] = [3, 4, 6, 9, 12];
const PLAYERS: [u8; GRADES as usize + 1] = [3, 4, 5, 6, 7];
/// What share of harm armour takes off.
const OFF: [f32; GRADES as usize + 1] = [0.0, 0.2, 0.35, 0.5, 0.6];

/// The name of the shape that `piece` of `grade` (from 1) is.
pub fn name(piece: Piece, grade: u8) -> Option<&'static str> {
    let k = grade.checked_sub(1)?;
    NAMES[piece as usize].get(k as usize).copied()
}

/// Which gear the shape called `name` is, and of what grade.
pub fn of(name: &str) -> Option<(Piece, u8)> {
    PIECES.into_iter().find_map(|p| {
        let k = NAMES[p as usize].iter().position(|n| *n == name)?;
        Some((p, k as u8 + 1))
    })
}

/// The best grade somebody has of each: 0 for none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub struct Kit {
    pub tools: u8,
    pub sword: u8,
    pub armour: u8,
}

fn by<T: Copy>(table: &[T; GRADES as usize + 1], grade: u8) -> T {
    table[grade.min(GRADES) as usize]
}

impl Kit {
    pub fn of(bag: &Bag) -> Self {
        let best = |p| {
            let held = |g: &u8| name(p, *g).is_some_and(|n| bag.parts.contains_key(n));
            (1..=GRADES).rev().find(held).unwrap_or(0)
        };
        Self {
            tools: best(Piece::Tools),
            sword: best(Piece::Sword),
            armour: best(Piece::Armour),
        }
    }

    pub fn grade(&self, piece: Piece) -> u8 {
        match piece {
            Piece::Tools => self.tools,
            Piece::Sword => self.sword,
            Piece::Armour => self.armour,
        }
    }

    /// How many times as fast as by the basic tools they mine.
    pub fn faster(&self) -> f32 {
        by(&FASTER, self.tools)
    }

    /// Seconds it takes them to mine `brick`; none if it can't be.
    pub fn seconds(&self, shape: &BrickShape, brick: &Brick) -> Option<f32> {
        Some(material::seconds(shape, brick)? / self.faster())
    }

    /// Half hearts one of their blows takes from a foe.
    pub fn blow(&self) -> u8 {
        by(&BLOWS, self.sword)
    }

    /// The same from another player, before their armour.
    pub fn blow_to_player(&self) -> u8 {
        by(&PLAYERS, self.sword)
    }

    /// What share of `harm` their armour takes off. (It doesn't help against
    /// falling or drowning.)
    pub fn off(&self, harm: Harm) -> f32 {
        match harm {
            Harm::Fall | Harm::Drowning => 0.0,
            Harm::Heat
            | Harm::Crash
            | Harm::Animal
            | Harm::Storm
            | Harm::Eruption
            | Harm::Player
            | Harm::Foe(_) => by(&OFF, self.armour),
        }
    }

    /// Half hearts of `halves` that get through their armour. `owed` is the
    /// part of a half left over, kept from one to the next, so that small
    /// harm counts for as much as it should.
    pub fn through(&self, harm: Harm, halves: u8, owed: &mut f32) -> u8 {
        let off = self.off(harm);
        if off == 0.0 {
            return halves;
        }
        let all = halves as f32 * (1.0 - off) + owed.clamp(0.0, 1.0);
        // (A hair more, for what's one but for rounding.)
        let whole = (all + 1e-3).floor();
        *owed = (all - whole).max(0.0);
        whole as u8
    }
}

/// What `piece` of `grade` does, in a few words.
pub fn does(piece: Piece, grade: u8) -> String {
    match piece {
        Piece::Tools => format!("mines {} times as fast", by(&FASTER, grade)),
        Piece::Sword => format!(
            "takes {} hearts a blow, not {}",
            by(&BLOWS, grade) as f32 / 2.0,
            BLOWS[0] as f32 / 2.0
        ),
        Piece::Armour => format!("{:.0}% off most harm", by(&OFF, grade) * 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fauna::Species;
    use crate::shape::ShapeRegistry;
    use crate::survival::bag::{Cost, cost};

    fn with(names: &[&str]) -> Kit {
        let mut bag = Bag::default();
        for n in names {
            bag.parts.insert((*n).into(), 1);
        }
        Kit::of(&bag)
    }

    #[test]
    fn all_gear_is_a_part_made_of_something() {
        let reg = ShapeRegistry::builtin();
        for p in PIECES {
            assert_eq!(name(p, 0), None);
            assert_eq!(name(p, GRADES + 1), None);
            for g in 1..=GRADES {
                let n = name(p, g).unwrap();
                assert_eq!(of(n), Some((p, g)));
                let shape = reg.get(reg.by_name(n).unwrap()).unwrap();
                let Cost::Recipe(needs) = cost(shape) else {
                    panic!("{n}");
                };
                assert!(needs.len() > 1, "{n}: {needs:?}");
                assert!(shape.connectors.is_empty(), "{n} is never built");
            }
        }
        assert_eq!(of("motor"), None);
    }

    #[test]
    fn the_best_there_is_gets_used() {
        assert_eq!(with(&[]), Kit::default());
        let kit = with(&["iron_tools", "obsidian_tools", "crystal_sword"]);
        assert_eq!((kit.tools, kit.sword, kit.armour), (3, 2, 0));
    }

    #[test]
    fn each_grade_is_better_than_the_last() {
        let kit = |g| Kit {
            tools: g,
            sword: g,
            armour: g,
        };
        let foe = Harm::Foe(Species::Wrecker);
        for g in 0..GRADES {
            let (a, b) = (kit(g), kit(g + 1));
            assert!(a.faster() < b.faster());
            assert!(a.blow() < b.blow() && a.blow_to_player() < b.blow_to_player());
            assert!(a.off(foe) < b.off(foe));
        }
        assert_eq!(
            kit(99).faster(),
            kit(GRADES).faster(),
            "nonsense is no more"
        );
        assert_eq!(kit(3).off(Harm::Fall), 0.0);
    }

    #[test]
    fn small_harm_adds_up_through_armour() {
        for (grade, through) in [(0, 100), (1, 80), (2, 65), (3, 50), (4, 40)] {
            let kit = Kit {
                armour: grade,
                ..Kit::default()
            };
            let mut owed = 0.0;
            let all = (0..100).map(|_| kit.through(Harm::Heat, 1, &mut owed) as i32);
            assert!((all.sum::<i32>() - through).abs() <= 1, "grade {grade}");
            assert_eq!(kit.through(Harm::Drowning, 2, &mut owed), 2);
        }
    }
}
