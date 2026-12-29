//! What a castle is made of: its stone, its roofs, its banners.

use brickstead_common::colour;
use brickstead_common::shape::Colour;

use crate::biome::Biome;
use crate::noise::pick;

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub stone: Colour,
    /// Some of the stones, for a wall that doesn't look poured.
    pub speckle: Colour,
    /// Battlements, jambs, bands.
    pub trim: Colour,
    pub roof: Colour,
    /// What the houses in the yard have.
    pub thatch: Colour,
    /// Between their timbers.
    pub plaster: Colour,
    pub timber: Colour,
    pub banner: Colour,
    pub second: Colour,
    pub path: Colour,
    pub paving: Colour,
    pub leaves: Colour,
}

impl Look {
    pub fn of(biome: Biome, h: u64) -> Self {
        let snowy = biome.frozen();
        // Stone, some of it, and what's trimmed with it.
        const GREY: [Colour; 3] = [colour::LIGHT_GREY, colour::ROCK_LIGHT, colour::DARK_GREY];
        const PALE: [Colour; 3] = [colour::LIGHT_GREY, colour::ROCK_LIGHT, colour::WHITE];
        const DARK: [Colour; 3] = [colour::DARK_GREY, colour::ROCK, colour::LIGHT_GREY];
        const SANDY: [Colour; 3] = [colour::SANDSTONE, colour::TAN, colour::DARK_TAN];
        const BUFF: [Colour; 3] = [colour::TAN, colour::SANDSTONE, colour::LIGHT_GREY];
        const CREAM: [Colour; 3] = [colour::CREAM, colour::WHITE, colour::DARK_TAN];
        const WHITE: [Colour; 3] = [colour::WHITE, colour::LIGHT_GREY, colour::LIGHT_GREY];
        const ICY: [Colour; 3] = [colour::WHITE, colour::SNOW, colour::MEDIUM_BLUE];
        let stones: &[[Colour; 3]] = match biome {
            Biome::Taiga => &[DARK, GREY, WHITE],
            _ if snowy => &[WHITE, ICY, WHITE, GREY],
            Biome::Steppe => &[SANDY, BUFF, CREAM],
            Biome::Autumn => &[GREY, DARK, BUFF],
            Biome::Meadow => &[PALE, CREAM, GREY, BUFF],
            _ => &[GREY, PALE, DARK, SANDY, GREY],
        };
        let [stone, speckle, trim] = pick(h, 1, stones);
        const ROOFS: &[Colour] = &[
            colour::RED,
            colour::DARK_RED,
            colour::DARK_BLUE,
            colour::MEDIUM_BLUE,
            colour::DARK_GREEN,
            colour::SAND_GREEN,
            colour::REDDISH_BROWN,
        ];
        let cold = &[
            colour::MEDIUM_BLUE,
            colour::DARK_BLUE,
            colour::TEAL,
            colour::SAND_GREEN,
        ];
        const BANNERS: &[[Colour; 2]] = &[
            [colour::RED, colour::GOLD],
            [colour::BLUE, colour::WHITE],
            [colour::DARK_GREEN, colour::YELLOW],
            [colour::PURPLE, colour::GOLD],
            [colour::BLACK, colour::YELLOW],
            [colour::DARK_RED, colour::WHITE],
            [colour::ORANGE, colour::DARK_BLUE],
        ];
        let [banner, second] = pick(h, 3, BANNERS);
        Self {
            stone,
            speckle,
            trim,
            roof: pick(h, 2, if snowy { cold } else { ROOFS }),
            thatch: if snowy {
                colour::SNOW
            } else {
                pick(h, 4, &[colour::DARK_TAN, colour::BROWN, colour::DARK_RED])
            },
            plaster: pick(h, 5, &[colour::WHITE, colour::CREAM, colour::TAN]),
            timber: colour::PLANKS_DARK,
            banner,
            second,
            path: if snowy {
                colour::LIGHT_GREY
            } else {
                colour::DARK_TAN
            },
            paving: if stone == colour::DARK_GREY {
                colour::LIGHT_GREY
            } else {
                pick(h, 6, &[colour::DARK_GREY, colour::LIGHT_GREY, colour::TAN])
            },
            leaves: if snowy {
                colour::LEAF_DARK
            } else {
                pick(h, 7, &[colour::LEAF, colour::LEAF_DARK, colour::LEAF_LIGHT])
            },
        }
    }
}
