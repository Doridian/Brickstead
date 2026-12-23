//! What each colour is made of, and how long it takes to mine.

use crate::colour::{self, *};
use crate::shape::{BrickShape, Colour};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    Earth,
    Sand,
    Plant,
    Wood,
    Stone,
    /// The dark rock deep down.
    DeepStone,
    Metal,
    /// Glass, ice and crystal.
    Glass,
    /// What bricks are made of in colours nothing in nature has.
    Plastic,
}

/// What everyone always has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum Tool {
    Pickaxe,
    Shovel,
    Axe,
    /// Takes down what's been built.
    Hammer,
}

/// How many times as long it takes with a tool that isn't for it.
const WRONG: f32 = 4.0;
/// A piece this big (in 1 × 1 plates) takes its material's `hardness`
/// seconds: a 2 × 4 brick.
const USUAL: f32 = 24.0;
/// The same for anything built, with the hammer.
const BUILT: f32 = 0.2;

impl Material {
    /// Glass and metal are told from the rest by how they look; other
    /// colours are what the land has of them.
    pub fn of(c: Colour) -> Self {
        match c {
            TURF | TURF_DARK | TURF_PALE | TURF_DRY | SOIL | SCORCHED | ASH => Self::Earth,
            SAND | RED_SAND | SNOW => Self::Sand,
            LEAF | LEAF_DARK | LEAF_LIGHT | LEAF_PINK | LEAF_WHITE | LEAF_ORANGE | LEAF_RED
            | LEAF_YELLOW | LEAF_CORAL | LEAF_PALE => Self::Plant,
            BARK | BARK_DARK | BIRCH | PALM_BARK | PLANKS | PLANKS_DARK => Self::Wood,
            ROCK | ROCK_LIGHT | SANDSTONE | LIGHT_GREY | DARK_GREY | ASPHALT | CINDER
            | GOLD_ORE | IRON_ORE => Self::Stone,
            BASALT | OBSIDIAN | MAGMA | LAVA_CRUST => Self::DeepStone,
            GOLD | COPPER | METAL => Self::Metal,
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
            Self::Metal => 2.4,
        }
    }

    pub fn tool(self) -> Tool {
        match self {
            Self::Earth | Self::Sand => Tool::Shovel,
            Self::Plant | Self::Wood => Tool::Axe,
            Self::Plastic => Tool::Hammer,
            Self::Stone | Self::DeepStone | Self::Metal | Self::Glass => Tool::Pickaxe,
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

/// Seconds a piece of this `bulk` and colour takes with `tool`, `natural`
/// or built.
pub fn seconds(bulk: u32, c: Colour, natural: bool, tool: Tool) -> f32 {
    let size = (bulk as f32 / USUAL).powf(2.0 / 3.0);
    let of = Material::of(c);
    if !natural && tool == Tool::Hammer {
        return BUILT * size;
    }
    let right = if natural { of.tool() } else { Tool::Hammer };
    of.hardness() * size * if tool == right { 1.0 } else { WRONG }
}

/// The tool that's quickest on it.
pub fn best_tool(c: Colour, natural: bool) -> Tool {
    if natural {
        Material::of(c).tool()
    } else {
        Tool::Hammer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::ShapeRegistry;

    const TOOLS: [Tool; 4] = [Tool::Pickaxe, Tool::Shovel, Tool::Axe, Tool::Hammer];

    #[test]
    fn a_piece_is_as_big_as_what_it_fills() {
        let reg = ShapeRegistry::builtin();
        let of = |name| bulk(reg.get(reg.by_name(name).unwrap()).unwrap());
        assert_eq!(of("brick_2x4"), 24);
        assert_eq!(of("plate_1x1"), 1);
        assert_eq!(of("plate_4x4"), 16);
        for k in 0..reg.len() {
            let shape = reg.get(crate::shape::ShapeId(k as u16)).unwrap();
            assert!((1..5000).contains(&bulk(shape)), "{}", shape.name);
        }
    }

    /// The tool said to be best is; with any other it still gets done.
    #[test]
    fn every_colour_can_be_mined_with_every_tool() {
        for (k, def) in COLOURS.iter().enumerate() {
            let c = Colour(k as u16);
            for natural in [true, false] {
                let best = seconds(24, c, natural, best_tool(c, natural));
                for tool in TOOLS {
                    let t = seconds(24, c, natural, tool);
                    assert!((best..=12.0).contains(&t), "{} {tool:?}: {t}", def.name);
                }
            }
        }
    }

    #[test]
    fn big_pieces_take_longer_but_give_more_for_the_time() {
        let t = |bulk| seconds(bulk, ROCK, true, Tool::Pickaxe);
        assert!(t(96) > 2.0 * t(24) && t(96) < 4.0 * t(24));
        assert!((t(24) - 1.2).abs() < 1e-6);
    }
}
