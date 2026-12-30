//! What each colour is made of, and how long it takes to mine.

use crate::colour::{self, *};
use crate::layer::{FLOOR, HELL_TOP};
use crate::section::BrickFlags;
use crate::shape::{BrickShape, Colour};
use crate::world::Brick;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    Earth,
    Sand,
    Plant,
    Wood,
    Stone,
    /// The dark rock deep down.
    DeepStone,
    /// The rock of the deep, between the ground and hell.
    HardStone,
    Metal,
    /// Glass, ice and crystal.
    Glass,
    /// What bricks are made of in colours nothing in nature has.
    Plastic,
}

/// What everyone always has. The right one comes to hand by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum Tool {
    Pickaxe,
    Shovel,
    Axe,
    /// For what's made: plastic bricks and machinery.
    Hammer,
}

/// A piece this big (in 1 × 1 plates) takes its material's `hardness`
/// seconds: a 2 × 4 brick.
const USUAL: f32 = 24.0;
/// Seconds a part takes, of whatever size.
const PART: f32 = 0.4;

impl Material {
    /// Glass and metal are told from the rest by how they look; other
    /// colours are what the land has of them.
    pub fn of(c: Colour) -> Self {
        match c {
            TURF | TURF_DARK | TURF_PALE | TURF_DRY | SOIL | SCORCHED | ASH => Self::Earth,
            SAND | RED_SAND | SNOW => Self::Sand,
            LEAF | LEAF_DARK | LEAF_LIGHT | LEAF_PINK | LEAF_WHITE | LEAF_ORANGE | LEAF_RED
            | LEAF_YELLOW | LEAF_CORAL | LEAF_PALE | CACTUS => Self::Plant,
            BARK | BARK_DARK | BIRCH | PALM_BARK | PLANKS | PLANKS_DARK => Self::Wood,
            ROCK | ROCK_LIGHT | SANDSTONE | LIGHT_GREY | DARK_GREY | ASPHALT | CINDER
            | GOLD_ORE | IRON_ORE | POOL_TILE => Self::Stone,
            BASALT | OBSIDIAN | MAGMA | LAVA_CRUST => Self::DeepStone,
            DEEP_ROCK | DEEP_ROCK_DARK | DEEP_ROCK_HOT => Self::HardStone,
            GOLD | COPPER | METAL | RUST | RUST_DARK => Self::Metal,
            TUBE => Self::Glass,
            _ if colour::is_glass(c) || colour::is_crystal(c) => Self::Glass,
            _ => Self::Plastic,
        }
    }

    /// Seconds a usual piece takes with the right tool.
    fn hardness(self) -> f32 {
        match self {
            Self::Sand => 0.4,
            Self::Earth => 0.5,
            Self::Plant => 0.2,
            Self::Wood => 0.9,
            Self::Glass => 0.6,
            Self::Plastic => 0.8,
            Self::Stone => 1.2,
            Self::DeepStone => 2.0,
            Self::HardStone => 4.0,
            Self::Metal => 2.4,
        }
    }

    pub fn tool(self) -> Tool {
        match self {
            Self::Earth | Self::Sand => Tool::Shovel,
            Self::Plant | Self::Wood => Tool::Axe,
            Self::Plastic => Tool::Hammer,
            Self::Stone | Self::DeepStone | Self::HardStone | Self::Metal | Self::Glass => {
                Tool::Pickaxe
            }
        }
    }
}

/// How big a piece is, in 1 × 1 plates (at least one).
pub fn bulk(shape: &BrickShape) -> u32 {
    const PLATE: i64 = 10 * 10 * 4;
    let size = |b: &crate::lattice::UnitBox| (b.max - b.min).as_i64vec3().element_product();
    let all: i64 = shape.boxes.iter().map(size).sum();
    ((all + PLATE - 1) / PLATE).clamp(1, u32::MAX as i64) as u32
}

/// How much harder the deep's rock is at height `y` than at its top: by half,
/// at the bottom.
fn pressed(y: i64) -> f32 {
    let down = (FLOOR - y) as f32 / (FLOOR - HELL_TOP) as f32;
    1.0 + 0.5 * down.clamp(0.0, 1.0)
}

/// Seconds it takes to mine `brick`, with the tool for it; none if it
/// can't be: bedrock, which is all the land has that's black.
pub fn seconds(shape: &BrickShape, brick: &Brick) -> Option<f32> {
    let c = brick.kind.colour;
    let natural = brick.flags.contains(BrickFlags::NATURAL);
    if c == BLACK && natural {
        return None;
    }
    if !matches!(super::bag::cost(shape), super::bag::Cost::Own(_)) {
        return Some(PART);
    }
    let size = (bulk(shape) as f32 / USUAL).powf(2.0 / 3.0);
    let of = Material::of(c);
    let pressed = match of {
        Material::HardStone if natural => pressed(brick.pos.y),
        _ => 1.0,
    };
    Some(of.hardness() * pressed * size)
}

/// The tool for it.
pub fn tool(shape: &BrickShape, c: Colour) -> Tool {
    match super::bag::cost(shape) {
        super::bag::Cost::Own(_) => Material::of(c).tool(),
        _ => Tool::Hammer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{BrickKind, ShapeId, ShapeRegistry};

    fn time(reg: &ShapeRegistry, name: &str, colour: Colour, flags: BrickFlags) -> Option<f32> {
        let shape = reg.by_name(name).unwrap();
        let brick = Brick {
            kind: BrickKind { shape, colour },
            pos: Default::default(),
            orient: Default::default(),
            flags,
            state: 0,
        };
        seconds(reg.get(shape).unwrap(), &brick)
    }

    #[test]
    fn a_piece_is_as_big_as_what_it_fills() {
        let reg = ShapeRegistry::builtin();
        let of = |name| bulk(reg.get(reg.by_name(name).unwrap()).unwrap());
        assert_eq!(of("brick_2x4"), 24);
        assert_eq!(of("plate_1x1"), 1);
        assert_eq!(of("plate_4x4"), 16);
        for k in 0..reg.len() {
            let shape = reg.get(ShapeId(k as u16)).unwrap();
            assert!((1..5000).contains(&bulk(shape)), "{}", shape.name);
        }
    }

    #[test]
    fn everything_but_bedrock_can_be_mined() {
        let reg = ShapeRegistry::builtin();
        for (k, def) in COLOURS.iter().enumerate() {
            let c = Colour(k as u16);
            for flags in [BrickFlags::default(), BrickFlags::NATURAL] {
                let t = time(&reg, "brick_2x4", c, flags);
                if c == BLACK && flags == BrickFlags::NATURAL {
                    assert_eq!(t, None);
                } else {
                    assert!((0.1..=4.0).contains(&t.unwrap()), "{}", def.name);
                }
            }
        }
    }

    #[test]
    fn big_pieces_take_longer_but_give_more_for_the_time() {
        let reg = ShapeRegistry::builtin();
        let t = |name| time(&reg, name, ROCK, BrickFlags::NATURAL).unwrap();
        let (small, big) = (t("brick_2x4"), t("brick_4x8"));
        assert!(big > 2.0 * small && big < 4.0 * small);
        assert!((small - 1.2).abs() < 1e-6);
    }

    /// Twice as long as basalt at its top, and half as long again at its
    /// bottom; but built with, it's the same everywhere.
    #[test]
    fn the_deep_is_hard_and_harder_further_down() {
        let reg = ShapeRegistry::builtin();
        let shape = reg.by_name("brick_2x4").unwrap();
        let at = |colour, y, flags| {
            let brick = Brick {
                kind: BrickKind { shape, colour },
                pos: glam::I64Vec3::new(0, y, 0),
                orient: Default::default(),
                flags,
                state: 0,
            };
            seconds(reg.get(shape).unwrap(), &brick).unwrap()
        };
        let natural = |y| at(DEEP_ROCK, y, BrickFlags::NATURAL);
        assert_eq!(natural(FLOOR), 2.0 * at(BASALT, FLOOR, BrickFlags::NATURAL));
        assert!(natural(-25_000) > natural(-4000) + 0.5);
        assert_eq!(natural(HELL_TOP), 6.0);
        assert_eq!(at(DEEP_ROCK, HELL_TOP, BrickFlags::default()), 4.0);
    }
}
