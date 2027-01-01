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
pub const ORANGE: Colour = Colour(13);
pub const LIME: Colour = Colour(14);
pub const MEDIUM_BLUE: Colour = Colour(15);
pub const DARK_BLUE: Colour = Colour(16);
pub const DARK_RED: Colour = Colour(17);
pub const PURPLE: Colour = Colour(18);
pub const PINK: Colour = Colour(19);
pub const SAND_GREEN: Colour = Colour(20);
pub const DARK_TAN: Colour = Colour(21);
pub const REDDISH_BROWN: Colour = Colour(22);
pub const GLASS: Colour = Colour(23);
pub const ICE: Colour = Colour(24);
pub const SNOW: Colour = Colour(25);
pub const SANDSTONE: Colour = Colour(26);
pub const GOLD: Colour = Colour(27);
pub const TEAL: Colour = Colour(28);
pub const LAVENDER: Colour = Colour(29);
pub const MAGENTA: Colour = Colour(30);
pub const CORAL: Colour = Colour(31);
pub const CREAM: Colour = Colour(32);
pub const ASPHALT: Colour = Colour(33);
pub const CRYSTAL_PINK: Colour = Colour(34);
pub const CRYSTAL_BLUE: Colour = Colour(35);
pub const BLUE_GLASS: Colour = Colour(36);
pub const TEAL_GLASS: Colour = Colour(37);
/// Carries electricity (§5.2), whatever its shape.
pub const COPPER: Colour = Colour(38);
/// Fire: glows like a lamp but needs no power.
pub const FLAME: Colour = Colour(39);
/// How an unpowered lamp is drawn; not for building with.
pub const LAMP_OFF: Colour = Colour(40);
/// The dark stone of the deep layers and volcanoes.
pub const BASALT: Colour = Colour(41);
/// Half-molten rock, solid: glows, and lights what's around it. (Lava
/// itself is a fluid: [`LAVA`].)
pub const MAGMA: Colour = Colour(42);
/// Glassy black rock where lava cooled fast.
pub const OBSIDIAN: Colour = Colour(43);
/// Grey volcanic ash over a volcano's slopes.
pub const ASH: Colour = Colour(44);
/// How a light pipe carrying a signal is drawn: glowing, though it lights
/// nothing around it. Not for building with.
pub const FIBER_ON: Colour = Colour(45);
/// How a light pipe without a signal is drawn: clear, like glass. Not
/// for building with.
pub const FIBER_OFF: Colour = Colour(46);
/// Bare metal: contacts and terminals.
pub const METAL: Colour = Colour(47);
/// A battery gauge's segment, lit (it glows) and dark. Not for building.
pub const GAUGE_ON: Colour = Colour(48);
pub const GAUGE_OFF: Colour = Colour(49);
/// How full a battery is, for drawing: how its brick is recoloured in a
/// mesh job's snapshot, `BATTERY_0` empty to `BATTERY_0 + 4` full, its
/// gauge lit that far. Drawn as black; not for building.
pub const BATTERY_0: Colour = Colour(50);
/// How a light pipe carrying a signal above 0 is drawn, by its level in
/// tenths (rounded up): `FIBER_POS` + 0 for up to 10% to + 9 for full,
/// glowing green from dim to bright. Below 0, `FIBER_NEG` the same in
/// red. Not for building.
pub const FIBER_POS: Colour = Colour(55);
pub const FIBER_NEG: Colour = Colour(65);

/// How a light pipe carrying a signal at `level` (percent) is drawn.
pub fn fiber(level: i8) -> Colour {
    if level == 0 {
        return FIBER_OFF;
    }
    let tenths = (level.unsigned_abs() as u16).div_ceil(10).clamp(1, 10) - 1;
    Colour(if level > 0 { FIBER_POS.0 } else { FIBER_NEG.0 } + tenths)
}

/// Whether this is how a light pipe carrying a signal is drawn.
pub fn is_lit_fiber(c: Colour) -> bool {
    c == FIBER_ON || (FIBER_POS.0..FIBER_NEG.0 + 10).contains(&c.0)
}

/// A logic part as a mesh job's snapshot has it, when the server has
/// said how it looks: that is in its state ([`crate::shape::PartLook`]).
/// Not for building with, and never drawn (such parts have colours of
/// their own).
pub const LOOKED: Colour = Colour(0xfff0);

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
    // For the biomes and places worldgen makes.
    ColourDef {
        name: "ice",
        rgb: [176, 218, 236],
    },
    ColourDef {
        name: "snow",
        rgb: [250, 252, 255],
    },
    ColourDef {
        name: "sandstone",
        rgb: [214, 170, 110],
    },
    ColourDef {
        name: "gold",
        rgb: [222, 170, 36],
    },
    ColourDef {
        name: "teal",
        rgb: [0, 146, 150],
    },
    ColourDef {
        name: "lavender",
        rgb: [182, 154, 222],
    },
    ColourDef {
        name: "magenta",
        rgb: [196, 34, 132],
    },
    ColourDef {
        name: "coral",
        rgb: [255, 112, 88],
    },
    ColourDef {
        name: "cream",
        rgb: [240, 228, 196],
    },
    ColourDef {
        name: "asphalt",
        rgb: [62, 64, 68],
    },
    ColourDef {
        name: "crystal_pink",
        rgb: [255, 128, 224],
    },
    ColourDef {
        name: "crystal_blue",
        rgb: [112, 224, 255],
    },
    // Tinted glass for windows.
    ColourDef {
        name: "blue_glass",
        rgb: [120, 170, 230],
    },
    ColourDef {
        name: "teal_glass",
        rgb: [90, 190, 190],
    },
    ColourDef {
        name: "copper",
        rgb: [196, 112, 60],
    },
    ColourDef {
        name: "flame",
        rgb: [255, 150, 40],
    },
    ColourDef {
        name: "lamp_off",
        rgb: [176, 160, 112],
    },
    ColourDef {
        name: "basalt",
        rgb: [62, 58, 60],
    },
    ColourDef {
        name: "magma",
        rgb: [255, 96, 16],
    },
    ColourDef {
        name: "obsidian",
        rgb: [28, 20, 38],
    },
    ColourDef {
        name: "ash",
        rgb: [118, 112, 108],
    },
    ColourDef {
        name: "lit fiber",
        rgb: [200, 248, 255],
    },
    ColourDef {
        name: "dark fiber",
        rgb: [214, 228, 236],
    },
    ColourDef {
        name: "metal",
        rgb: [176, 182, 190],
    },
    ColourDef {
        name: "gauge lit",
        rgb: [120, 230, 60],
    },
    ColourDef {
        name: "gauge dark",
        rgb: [40, 52, 44],
    },
    ColourDef {
        name: "battery 0",
        rgb: [27, 42, 52],
    },
    ColourDef {
        name: "battery 1",
        rgb: [27, 42, 52],
    },
    ColourDef {
        name: "battery 2",
        rgb: [27, 42, 52],
    },
    ColourDef {
        name: "battery 3",
        rgb: [27, 42, 52],
    },
    ColourDef {
        name: "battery 4",
        rgb: [27, 42, 52],
    },
    ColourDef {
        name: "fiber +10%",
        rgb: [18, 58, 28],
    },
    ColourDef {
        name: "fiber +20%",
        rgb: [33, 80, 42],
    },
    ColourDef {
        name: "fiber +30%",
        rgb: [47, 102, 55],
    },
    ColourDef {
        name: "fiber +40%",
        rgb: [62, 124, 69],
    },
    ColourDef {
        name: "fiber +50%",
        rgb: [77, 146, 82],
    },
    ColourDef {
        name: "fiber +60%",
        rgb: [91, 167, 96],
    },
    ColourDef {
        name: "fiber +70%",
        rgb: [106, 189, 109],
    },
    ColourDef {
        name: "fiber +80%",
        rgb: [121, 211, 123],
    },
    ColourDef {
        name: "fiber +90%",
        rgb: [135, 233, 136],
    },
    ColourDef {
        name: "fiber +100%",
        rgb: [150, 255, 150],
    },
    ColourDef {
        name: "fiber -10%",
        rgb: [66, 16, 16],
    },
    ColourDef {
        name: "fiber -20%",
        rgb: [87, 30, 29],
    },
    ColourDef {
        name: "fiber -30%",
        rgb: [108, 44, 41],
    },
    ColourDef {
        name: "fiber -40%",
        rgb: [129, 57, 54],
    },
    ColourDef {
        name: "fiber -50%",
        rgb: [150, 71, 67],
    },
    ColourDef {
        name: "fiber -60%",
        rgb: [171, 85, 79],
    },
    ColourDef {
        name: "fiber -70%",
        rgb: [192, 99, 92],
    },
    ColourDef {
        name: "fiber -80%",
        rgb: [213, 112, 105],
    },
    ColourDef {
        name: "fiber -90%",
        rgb: [234, 126, 117],
    },
    ColourDef {
        name: "fiber -100%",
        rgb: [255, 140, 130],
    },
    ColourDef {
        name: "lava",
        rgb: [255, 96, 16],
    },
    ColourDef {
        name: "aether",
        rgb: [176, 150, 255],
    },
    // Materials: colours moulded with a surface of their own ([`finish`]).
    ColourDef {
        name: "bark",
        rgb: [98, 66, 44],
    },
    ColourDef {
        name: "dark_bark",
        rgb: [80, 46, 32],
    },
    ColourDef {
        name: "birch_bark",
        rgb: [228, 224, 212],
    },
    ColourDef {
        name: "palm_bark",
        rgb: [150, 118, 78],
    },
    ColourDef {
        name: "planks",
        rgb: [182, 132, 78],
    },
    ColourDef {
        name: "dark_planks",
        rgb: [104, 64, 38],
    },
    ColourDef {
        name: "turf",
        rgb: [35, 120, 65],
    },
    ColourDef {
        name: "dark_turf",
        rgb: [24, 70, 50],
    },
    ColourDef {
        name: "pale_turf",
        rgb: [150, 184, 160],
    },
    ColourDef {
        name: "soil",
        rgb: [88, 57, 39],
    },
    ColourDef {
        name: "sand",
        rgb: [228, 205, 158],
    },
    ColourDef {
        name: "rock",
        rgb: [108, 110, 104],
    },
    ColourDef {
        name: "light_rock",
        rgb: [160, 165, 169],
    },
    ColourDef {
        name: "leaves",
        rgb: [38, 124, 58],
    },
    ColourDef {
        name: "dark_leaves",
        rgb: [26, 76, 46],
    },
    ColourDef {
        name: "light_leaves",
        rgb: [150, 190, 52],
    },
    ColourDef {
        name: "crystal_amethyst",
        rgb: [176, 112, 255],
    },
    ColourDef {
        name: "crystal_emerald",
        rgb: [84, 232, 146],
    },
    ColourDef {
        name: "crystal_amber",
        rgb: [255, 186, 76],
    },
    ColourDef {
        name: "crystal_ruby",
        rgb: [255, 88, 104],
    },
    ColourDef {
        name: "crystal_clear",
        rgb: [234, 242, 255],
    },
    ColourDef {
        name: "crystal_sapphire",
        rgb: [92, 136, 255],
    },
    ColourDef {
        name: "blossom_leaves",
        rgb: [232, 164, 196],
    },
    ColourDef {
        name: "white_leaves",
        rgb: [238, 238, 232],
    },
    ColourDef {
        name: "orange_leaves",
        rgb: [236, 124, 34],
    },
    ColourDef {
        name: "red_leaves",
        rgb: [196, 40, 22],
    },
    ColourDef {
        name: "yellow_leaves",
        rgb: [238, 198, 54],
    },
    ColourDef {
        name: "coral_leaves",
        rgb: [250, 112, 88],
    },
    ColourDef {
        name: "pale_leaves",
        rgb: [150, 184, 160],
    },
    ColourDef {
        name: "cinder",
        rgb: [88, 82, 80],
    },
    ColourDef {
        name: "scorched",
        rgb: [112, 62, 52],
    },
    ColourDef {
        name: "lava_crust",
        rgb: [58, 36, 32],
    },
    ColourDef {
        name: "dry_turf",
        rgb: [176, 150, 78],
    },
    ColourDef {
        name: "red_sand",
        rgb: [188, 100, 58],
    },
    ColourDef {
        name: "gold_ore",
        rgb: [246, 178, 48],
    },
    ColourDef {
        name: "iron_ore",
        rgb: [226, 190, 170],
    },
    ColourDef {
        name: "cactus",
        rgb: [46, 116, 62],
    },
    ColourDef {
        name: "rust",
        rgb: [130, 48, 32],
    },
    ColourDef {
        name: "dark_rust",
        rgb: [70, 32, 28],
    },
    ColourDef {
        name: "deep_rock",
        rgb: [70, 74, 86],
    },
    ColourDef {
        name: "dark_deep_rock",
        rgb: [48, 50, 60],
    },
    ColourDef {
        name: "hot_deep_rock",
        rgb: [98, 54, 46],
    },
    ColourDef {
        name: "wallpaper",
        rgb: [206, 190, 112],
    },
    ColourDef {
        name: "carpet",
        rgb: [150, 134, 92],
    },
    ColourDef {
        name: "pool_tile",
        rgb: [206, 228, 226],
    },
    ColourDef {
        name: "fluorescent",
        rgb: [255, 246, 214],
    },
    ColourDef {
        name: "slide",
        rgb: [250, 176, 32],
    },
    ColourDef {
        name: "red_carpet",
        rgb: [112, 26, 28],
    },
    ColourDef {
        name: "anodised",
        rgb: [44, 46, 50],
    },
    ColourDef {
        name: "polymer",
        rgb: [24, 24, 26],
    },
    ColourDef {
        name: "worn_anodised",
        rgb: [78, 80, 85],
    },
    ColourDef {
        name: "smoked_lens",
        rgb: [10, 23, 37],
    },
    ColourDef {
        name: "flat_earth",
        rgb: [150, 133, 106],
    },
    ColourDef {
        name: "slide_water",
        rgb: [88, 172, 198],
    },
];

/// How the fluids besides water are drawn (`water::Fluid`). Not for
/// building with.
pub const LAVA: Colour = Colour(75);
pub const AETHER: Colour = Colour(76);

/// Tree bark: ridged along the trunk.
pub const BARK: Colour = Colour(77);
pub const BARK_DARK: Colour = Colour(78);
/// A birch's: pale and smooth, scored across.
pub const BIRCH: Colour = Colour(79);
pub const PALM_BARK: Colour = Colour(80);
/// Sawn wood, grained along the piece.
pub const PLANKS: Colour = Colour(81);
pub const PLANKS_DARK: Colour = Colour(82);
/// What the land is made of: turf, soil, sand and rock.
pub const TURF: Colour = Colour(83);
pub const TURF_DARK: Colour = Colour(84);
pub const TURF_PALE: Colour = Colour(85);
pub const SOIL: Colour = Colour(86);
pub const SAND: Colour = Colour(87);
pub const ROCK: Colour = Colour(88);
pub const ROCK_LIGHT: Colour = Colour(89);
/// Leaves, for the crowns of trees.
pub const LEAF: Colour = Colour(90);
pub const LEAF_DARK: Colour = Colour(91);
pub const LEAF_LIGHT: Colour = Colour(92);

/// More crystals: as [`CRYSTAL_PINK`] and [`CRYSTAL_BLUE`] in all but hue.
pub const CRYSTAL_AMETHYST: Colour = Colour(93);
pub const CRYSTAL_EMERALD: Colour = Colour(94);
pub const CRYSTAL_AMBER: Colour = Colour(95);
pub const CRYSTAL_RUBY: Colour = Colour(96);
pub const CRYSTAL_CLEAR: Colour = Colour(97);
pub const CRYSTAL_SAPPHIRE: Colour = Colour(98);
/// Every colour crystals come in.
pub const CRYSTALS: [Colour; 8] = [
    CRYSTAL_PINK,
    CRYSTAL_BLUE,
    CRYSTAL_AMETHYST,
    CRYSTAL_EMERALD,
    CRYSTAL_AMBER,
    CRYSTAL_RUBY,
    CRYSTAL_CLEAR,
    CRYSTAL_SAPPHIRE,
];

/// Crowns in blossom, and in the colours of autumn.
pub const LEAF_PINK: Colour = Colour(99);
pub const LEAF_WHITE: Colour = Colour(100);
pub const LEAF_ORANGE: Colour = Colour(101);
pub const LEAF_RED: Colour = Colour(102);
pub const LEAF_YELLOW: Colour = Colour(103);
pub const LEAF_CORAL: Colour = Colour(104);
pub const LEAF_PALE: Colour = Colour(105);

/// Between ash and basalt, and between ash and the crimson ground.
pub const CINDER: Colour = Colour(106);
pub const SCORCHED: Colour = Colour(107);
/// The dark crust lava leaves on its banks.
pub const LAVA_CRUST: Colour = Colour(108);
/// Grass gone yellow, on the steppe; and the badlands' sand.
pub const TURF_DRY: Colour = Colour(109);
pub const RED_SAND: Colour = Colour(110);
/// Metal in the rock.
pub const GOLD_ORE: Colour = Colour(111);
pub const IRON_ORE: Colour = Colour(112);
/// A cactus's skin.
pub const CACTUS: Colour = Colour(113);
/// Iron that's been left to rust, and where it's done so longest.
pub const RUST: Colour = Colour(114);
pub const RUST_DARK: Colour = Colour(115);
/// The hard rock of the deep, its darker beds, and where it's hot.
pub const DEEP_ROCK: Colour = Colour(116);
pub const DEEP_ROCK_DARK: Colour = Colour(117);
pub const DEEP_ROCK_HOT: Colour = Colour(118);

/// What the backrooms are papered, carpeted and tiled with.
pub const WALLPAPER: Colour = Colour(119);
pub const CARPET: Colour = Colour(120);
pub const POOL_TILE: Colour = Colour(121);
/// A fluorescent tube behind its cover: glows as fire does, without power.
pub const TUBE: Colour = Colour(122);
/// A water slide's wet plastic: feet and wheels slide on it, and down it.
pub const SLIDE: Colour = Colour(123);
/// What hotels have on their floors.
pub const CARPET_RED: Colour = Colour(124);
/// Finishes for the drawn parts of tools only.
pub const ANODISED: Colour = Colour(125);
pub const POLYMER: Colour = Colour(126);
pub const WORN_ANODISED: Colour = Colour(127);
pub const SMOKED_LENS: Colour = Colour(128);
pub const FLAT_EARTH: Colour = Colour(129);
/// The water that runs down a slide's piece (`pieces/slides.rs`), which is
/// drawn on it: no brick's of it. (`free.wgsl` knows it by its number.)
pub const SLIDE_WATER: Colour = Colour(130);

/// How a colour's bricks are moulded. Most are the plain shiny plastic;
/// materials have a surface that suits them, like the grained and ribbed
/// bricks of a real set: still plastic, not a picture of the thing. Drawn
/// by `skin_at` in `parts/skins.wgsl`, which numbers them as here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Finish {
    /// Smooth and shiny.
    Gloss,
    /// Fine-grained and dull: sand, soil, ash.
    Grainy,
    /// Hewn: rock.
    Stone,
    /// Ribbed along the trunk.
    Bark,
    /// Smooth, scored across the trunk in darker lines.
    Birch,
    /// Grained along the piece.
    Wood,
    /// Short and dense, like felt.
    Turf,
    /// Lots of little overlapping leaves.
    Leaf,
    /// Polished metal, mirroring the sky in its own colour.
    Metal,
    /// Polished stone or ice: shinier than plastic.
    Polished,
    /// Bright, soft and glittering.
    Snow,
    /// Rendered and weathered: walls.
    Plaster,
    /// Nuggets of metal in dark stone, that glitter.
    Ore,
    /// Waxy, finely furrowed and flecked.
    Cactus,
    /// Printed with faint stripes, stained here and there: wallpaper.
    Paper,
    /// Small glazed tiles with grout between them.
    Tiled,
    /// Short loops in rows, trodden flat and stained here and there, that go
    /// on from piece to piece.
    Carpet,
    /// Satin black aluminium.
    Anodised,
    /// Matt, finely textured mouldings.
    Polymer,
}

/// The finish of bricks of this colour.
pub fn finish(c: Colour) -> Finish {
    match c {
        SAND | RED_SAND | SOIL | ASH | ASPHALT | CINDER | SCORCHED | RUST | RUST_DARK => {
            Finish::Grainy
        }
        ROCK | ROCK_LIGHT | BASALT | SANDSTONE | LAVA_CRUST | DEEP_ROCK | DEEP_ROCK_DARK
        | DEEP_ROCK_HOT => Finish::Stone,
        BARK | BARK_DARK => Finish::Bark,
        BIRCH => Finish::Birch,
        // (A palm's is all fibres.)
        PLANKS | PLANKS_DARK | PALM_BARK => Finish::Wood,
        TURF | TURF_DARK | TURF_PALE | TURF_DRY => Finish::Turf,
        LEAF | LEAF_DARK | LEAF_LIGHT | LEAF_PINK | LEAF_WHITE | LEAF_ORANGE | LEAF_RED
        | LEAF_YELLOW | LEAF_CORAL | LEAF_PALE => Finish::Leaf,
        GOLD | COPPER | METAL => Finish::Metal,
        OBSIDIAN | ICE | SMOKED_LENS | SLIDE_WATER => Finish::Polished,
        ANODISED | WORN_ANODISED => Finish::Anodised,
        POLYMER | FLAT_EARTH => Finish::Polymer,
        SNOW => Finish::Snow,
        GOLD_ORE | IRON_ORE => Finish::Ore,
        CACTUS => Finish::Cactus,
        WALLPAPER => Finish::Paper,
        POOL_TILE => Finish::Tiled,
        CARPET | CARPET_RED => Finish::Carpet,
        WHITE | LIGHT_GREY | DARK_GREY | TAN | DARK_TAN | CREAM | SAND_GREEN => Finish::Plaster,
        _ => Finish::Gloss,
    }
}

/// How many of a battery's gauge segments are lit, if its brick has been
/// recoloured to say ([`BATTERY_0`]).
pub fn gauge_level(c: Colour) -> Option<u8> {
    (BATTERY_0.0..BATTERY_0.0 + 5)
        .contains(&c.0)
        .then(|| (c.0 - BATTERY_0.0) as u8)
}

/// Whether bricks of this colour are water: walked through (swum in),
/// aimed through, and pushed out by bricks placed into them.
pub fn is_water(c: Colour) -> bool {
    c == WATER
}

/// Whether this is how a fluid is drawn (water or another).
pub fn is_fluid(c: Colour) -> bool {
    c == WATER || c == LAVA || c == AETHER
}

/// Whether bricks of this colour are glass (clear or tinted): solid, but
/// see-through. Ice is too, so frozen seas still show what's under them.
pub fn is_glass(c: Colour) -> bool {
    c == GLASS || c == ICE || c == BLUE_GLASS || c == TEAL_GLASS || c == FIBER_OFF
}

/// Whether feet, wheels and what's pushed over it slide on `c`.
pub fn is_slippery(c: Colour) -> bool {
    c == ICE || c == SLIDE
}

/// Whether bricks of this colour light what's round them as lamps do, but
/// without power.
pub fn is_fire(c: Colour) -> bool {
    c == FLAME || c == TUBE
}

/// Whether bricks of this colour glow and light what's around them:
/// lamps, and the crystals that light caves.
pub fn is_lamp(c: Colour) -> bool {
    c == LAMP || is_fire(c) || c == MAGMA || is_crystal(c)
}

/// Glows, but shows what's behind it where it isn't a plain block.
pub fn is_crystal(c: Colour) -> bool {
    CRYSTALS.contains(&c)
}

/// Colours that can occur on a brick or cable, including old saves.
pub fn is_world_colour(c: Colour) -> bool {
    (c.0 as usize) < COLOURS.len() && !(ANODISED.0..=SLIDE_WATER.0).contains(&c.0)
}

/// Whether players build with this colour (not just how something is
/// drawn).
pub fn is_buildable(c: Colour) -> bool {
    (c != LAMP_OFF && c != FIBER_ON && c != FIBER_OFF && c.0 < GAUGE_ON.0)
        || (c.0 >= BARK.0 && is_world_colour(c))
}

/// Whether bricks of this colour are drawn glowing: lamps, and lit light
/// pipes (which light nothing else).
pub fn glows(c: Colour) -> bool {
    is_lamp(c) || is_lit_fiber(c) || c == GAUGE_ON || c == LAVA || c == AETHER
}

/// Whether bricks of this colour are see-through (drawn blended, and
/// hiding only other see-through faces).
pub fn is_clear(c: Colour) -> bool {
    is_fluid(c) || is_glass(c)
}

/// The colour called `name`, as plans have them (`plan/file.rs`).
pub fn by_name(name: &str) -> Option<Colour> {
    let k = COLOURS.iter().position(|c| c.name == name)?;
    let c = Colour(k as u16);
    is_world_colour(c).then_some(c)
}

pub fn get(c: Colour) -> Option<&'static ColourDef> {
    COLOURS.get(c.0 as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_finishes_are_only_for_drawing() {
        for (c, surface) in [
            (ANODISED, Finish::Anodised),
            (WORN_ANODISED, Finish::Anodised),
            (POLYMER, Finish::Polymer),
            (SMOKED_LENS, Finish::Polished),
            (FLAT_EARTH, Finish::Polymer),
        ] {
            assert_eq!(finish(c), surface);
            assert!(!is_buildable(c) && !is_world_colour(c));
            assert_eq!(by_name(get(c).unwrap().name), None);
        }
    }

    #[test]
    fn materials_are_where_they_say() {
        for (c, name) in [
            (BARK, "bark"),
            (TURF, "turf"),
            (LEAF_LIGHT, "light_leaves"),
            (CRYSTAL_SAPPHIRE, "crystal_sapphire"),
            (LEAF_PALE, "pale_leaves"),
            (LAVA_CRUST, "lava_crust"),
            (TURF_DRY, "dry_turf"),
            (RED_SAND, "red_sand"),
            (GOLD_ORE, "gold_ore"),
            (IRON_ORE, "iron_ore"),
            (CACTUS, "cactus"),
            (RUST, "rust"),
            (RUST_DARK, "dark_rust"),
            (DEEP_ROCK, "deep_rock"),
            (DEEP_ROCK_HOT, "hot_deep_rock"),
            (WALLPAPER, "wallpaper"),
            (CARPET, "carpet"),
            (POOL_TILE, "pool_tile"),
            (TUBE, "fluorescent"),
            (SLIDE, "slide"),
            (CARPET_RED, "red_carpet"),
        ] {
            assert_eq!(get(c).unwrap().name, name);
            assert!(is_buildable(c));
        }
        assert_eq!(COLOURS.len(), SLIDE_WATER.0 as usize + 1);
        assert!(!is_buildable(LAVA) && !is_buildable(AETHER));
        assert_eq!(finish(RED), Finish::Gloss);
        assert_eq!(finish(BARK), Finish::Bark);
        assert_eq!(finish(LEAF_PINK), Finish::Leaf);
        for c in CRYSTALS {
            assert!(get(c).unwrap().name.starts_with("crystal_"));
            assert!(is_crystal(c) && is_lamp(c) && glows(c) && !is_clear(c));
        }
    }
}
