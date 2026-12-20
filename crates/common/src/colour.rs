//! Built-in brick colours. Indices are stored in saves, so only append.

use crate::shape::Colour;

pub struct ColourDef {
    pub name: &'static str,
    /// sRGB.
    pub rgb: [u8; 3],
}

pub const WHITE: Colour = Colour(0);
pub const BLACK: Colour = Colour(1);
pub const RED: Colour = Colour(2);
pub const YELLOW: Colour = Colour(3);
pub const BLUE: Colour = Colour(4);
pub const GREEN: Colour = Colour(5);
pub const DARK_GREEN: Colour = Colour(6);
pub const BROWN: Colour = Colour(7);
pub const TAN: Colour = Colour(8);
pub const LIGHT_GREY: Colour = Colour(9);
pub const DARK_GREY: Colour = Colour(10);
pub const WATER: Colour = Colour(11);
pub const LAMP: Colour = Colour(12);
pub const GLASS: Colour = Colour(23);

pub const COLOURS: &[ColourDef] = &[
    ColourDef {
        name: "white",
        rgb: [244, 244, 244],
    },
    ColourDef {
        name: "black",
        rgb: [27, 42, 52],
    },
    ColourDef {
        name: "red",
        rgb: [201, 26, 9],
    },
    ColourDef {
        name: "yellow",
        rgb: [242, 205, 55],
    },
    ColourDef {
        name: "blue",
        rgb: [0, 85, 191],
    },
    ColourDef {
        name: "green",
        rgb: [35, 120, 65],
    },
    ColourDef {
        name: "dark_green",
        rgb: [24, 70, 50],
    },
    ColourDef {
        name: "brown",
        rgb: [88, 57, 39],
    },
    ColourDef {
        name: "tan",
        rgb: [228, 205, 158],
    },
    ColourDef {
        name: "light_grey",
        rgb: [160, 165, 169],
    },
    ColourDef {
        name: "dark_grey",
        rgb: [108, 110, 104],
    },
    ColourDef {
        name: "water",
        rgb: [62, 128, 196],
    },
    ColourDef {
        name: "lamp",
        rgb: [255, 214, 140],
    },
    // More building colours, after the ones worldgen uses so saved indices
    // keep their meaning.
    ColourDef {
        name: "orange",
        rgb: [242, 128, 32],
    },
    ColourDef {
        name: "lime",
        rgb: [176, 214, 40],
    },
    ColourDef {
        name: "medium_blue",
        rgb: [94, 150, 214],
    },
    ColourDef {
        name: "dark_blue",
        rgb: [24, 52, 98],
    },
    ColourDef {
        name: "dark_red",
        rgb: [120, 22, 20],
    },
    ColourDef {
        name: "purple",
        rgb: [118, 54, 140],
    },
    ColourDef {
        name: "pink",
        rgb: [232, 164, 196],
    },
    ColourDef {
        name: "sand_green",
        rgb: [150, 184, 160],
    },
    ColourDef {
        name: "dark_tan",
        rgb: [146, 128, 96],
    },
    ColourDef {
        name: "reddish_brown",
        rgb: [96, 48, 28],
    },
    ColourDef {
        name: "glass",
        rgb: [226, 240, 244],
    },
];

/// Whether bricks of this colour are water: walked through (swum in),
/// aimed through, and pushed out by bricks placed into them.
pub fn is_water(c: Colour) -> bool {
    c == WATER
}

/// Whether bricks of this colour are glass: solid, but see-through.
pub fn is_glass(c: Colour) -> bool {
    c == GLASS
}

/// Whether bricks of this colour glow and light what's around them.
pub fn is_lamp(c: Colour) -> bool {
    c == LAMP
}

/// Whether bricks of this colour are see-through (drawn blended, and
/// hiding only other see-through faces).
pub fn is_clear(c: Colour) -> bool {
    is_water(c) || is_glass(c)
}

pub fn get(c: Colour) -> Option<&'static ColourDef> {
    COLOURS.get(c.0 as usize)
}
