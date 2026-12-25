//! Which of our pieces is which LDraw part: by the part's number, with how
//! the piece is turned as the part has it, and where the part's origin is in
//! it. And the sizes of parts that are plain boxes but we've no piece like,
//! to make of several.
//!
//! These are our own measurements of parts, compared one by one with the
//! real library (`tests.rs` says how).

use glam::IVec3;

use crate::shape::BrickShape;

/// Where in a piece the part's origin is.
#[derive(Clone, Copy, Debug)]
pub(super) enum Origin {
    /// The middle of its top, studs not counted, or of its bottom.
    Top,
    Bottom,
    /// Its top, over the middle of the studs at the back (-z).
    Back,
    /// Here, from its lowest corner.
    At(i32, i32, i32),
}
use Origin::*;

/// A part that we've a piece for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    /// The number it's written as, with the letter of its mould if it has
    /// one, and the numbers of others that are the same to us.
    pub number: &'static str,
    pub same: &'static [&'static str],
    pub shape: &'static str,
    /// Quarter turns about the vertical from ours to theirs.
    pub turn: u8,
    pub origin: Origin,
}

impl Row {
    /// The part's origin in the piece, in units from its own origin.
    pub fn origin(&self, shape: &BrickShape) -> IVec3 {
        let b = shape.bounds;
        let middle = (b.min + b.max) / 2;
        match self.origin {
            Top => middle.with_y(b.max.y),
            Bottom => middle.with_y(b.min.y),
            Back => IVec3::new(middle.x, b.max.y, 5),
            At(x, y, z) => IVec3::new(x, y, z),
        }
    }
}

const fn row(
    number: &'static str,
    shape: &'static str,
    turn: u8,
    origin: Origin,
    same: &'static [&'static str],
) -> Row {
    Row {
        number,
        same,
        shape,
        turn,
        origin,
    }
}

/// Bricks, plates and tiles. Theirs are long along x.
const BOXES: &[Row] = &[
    row("3005", "brick_1x1", 1, Top, &[]),
    row("3004", "brick_1x2", 1, Top, &["3065"]),
    row("3622", "brick_1x3", 1, Top, &[]),
    row("3010", "brick_1x4", 1, Top, &["3066"]),
    row("3009", "brick_1x6", 1, Top, &["3067"]),
    row("3008", "brick_1x8", 1, Top, &[]),
    row("6111", "brick_1x10", 1, Top, &[]),
    row("6112", "brick_1x12", 1, Top, &[]),
    row("2465", "brick_1x16", 1, Top, &[]),
    row("3003", "brick_2x2", 1, Top, &[]),
    row("3002", "brick_2x3", 1, Top, &[]),
    row("3001", "brick_2x4", 1, Top, &[]),
    row("2456", "brick_2x6", 1, Top, &["44237"]),
    row("3007", "brick_2x8", 1, Top, &[]),
    row("3006", "brick_2x10", 1, Top, &[]),
    row("2356", "brick_4x6", 1, Top, &[]),
    row("4201", "brick_8x8", 1, Top, &[]),
    row("14716", "brick_1x1x3", 1, Top, &[]),
    row("3245b", "brick_1x2x2", 1, Top, &[]),
    row("2454a", "brick_1x2x5", 1, Top, &[]),
    row("30145", "brick_2x2x3", 1, Top, &[]),
    row("3024", "plate_1x1", 1, Top, &[]),
    row("3023b", "plate_1x2", 1, Top, &[]),
    row("3623", "plate_1x3", 1, Top, &[]),
    row("3710", "plate_1x4", 1, Top, &[]),
    row("3666", "plate_1x6", 1, Top, &[]),
    row("3460", "plate_1x8", 1, Top, &[]),
    row("4477", "plate_1x10", 1, Top, &[]),
    row("60479", "plate_1x12", 1, Top, &[]),
    row("3022", "plate_2x2", 1, Top, &[]),
    row("3021", "plate_2x3", 1, Top, &[]),
    row("3020", "plate_2x4", 1, Top, &[]),
    row("3795", "plate_2x6", 1, Top, &[]),
    row("3034", "plate_2x8", 1, Top, &[]),
    row("3832", "plate_2x10", 1, Top, &[]),
    row("2445", "plate_2x12", 1, Top, &[]),
    row("3031", "plate_4x4", 1, Top, &[]),
    row("3032", "plate_4x6", 1, Top, &[]),
    row("3035", "plate_4x8", 1, Top, &[]),
    row("3030", "plate_4x10", 1, Top, &[]),
    row("3029", "plate_4x12", 1, Top, &[]),
    row("3958", "plate_6x6", 1, Top, &[]),
    row("3036", "plate_6x8", 1, Top, &[]),
    row("3033", "plate_6x10", 1, Top, &[]),
    row("3028", "plate_6x12", 1, Top, &[]),
    row("41539", "plate_8x8", 1, Top, &[]),
    row("92438", "plate_8x16", 1, Top, &[]),
    row("91405", "plate_16x16", 1, Top, &[]),
    row("3794b", "plate_jumper_1x2", 1, Top, &["15573"]),
    row("87580", "plate_jumper_2x2", 1, Top, &[]),
    row("3070b", "tile_1x1", 1, Top, &[]),
    row("3069b", "tile_1x2", 1, Top, &[]),
    row("63864", "tile_1x3", 1, Top, &[]),
    row("2431", "tile_1x4", 1, Top, &[]),
    row("6636", "tile_1x6", 1, Top, &[]),
    row("4162", "tile_1x8", 1, Top, &[]),
    row("3068b", "tile_2x2", 1, Top, &[]),
    row("26603", "tile_2x3", 1, Top, &[]),
    row("87079", "tile_2x4", 1, Top, &[]),
    row("69729", "tile_2x6", 1, Top, &[]),
    row("1751", "tile_4x4", 1, Top, &[]),
    row("10202", "tile_6x6", 1, Top, &[]),
    row("2412b", "tile_grille_1x2", 1, Top, &[]),
    row("2357", "brick_corner_2x2", 1, At(5, 12, 5), &[]),
    row("2420", "plate_corner_2x2", 1, At(5, 4, 5), &[]),
    row("14719", "tile_corner_2x2", 1, At(5, 4, 5), &[]),
];

/// Slopes, down towards the front.
const SLOPES: &[Row] = &[
    row("3040b", "slope_1x2", 0, Back, &[]),
    row("3039", "slope_2x2", 0, Back, &[]),
    row("3038", "slope_3x2", 0, Back, &[]),
    row("3037", "slope_4x2", 0, Back, &[]),
    row("3665a", "slope_inverted_1x2", 0, Back, &[]),
    row("3660b", "slope_inverted_2x2", 0, Back, &[]),
    row("4286", "slope_33_1x3", 0, Back, &[]),
    row("3298", "slope_33_2x3", 0, Back, &[]),
    row("3297", "slope_33_4x3", 0, Back, &[]),
    row("4287a", "slope_33_inverted_1x3", 0, Back, &[]),
    row("3747b", "slope_33_inverted_2x3", 0, Back, &[]),
    row("60477", "slope_18_1x4", 0, Back, &[]),
    row("30363", "slope_18_2x4", 0, Back, &[]),
    row("60481a", "slope_65_1x2x2", 0, Back, &[]),
    row("3678b", "slope_65_2x2x2", 0, Back, &[]),
    row("4460b", "slope_75_1x2x3", 0, Back, &[]),
    row("3684c", "slope_75_2x2x3", 0, Back, &[]),
    row("3045", "slope_corner_2x2", 0, At(5, 12, 5), &[]),
    row("3046", "slope_corner_inner_2x2", 0, At(5, 12, 5), &[]),
    row("3676", "slope_corner_inverted_2x2", 0, At(5, 12, 5), &[]),
    row("3675", "slope_33_corner_3x3", 0, At(5, 12, 5), &[]),
    row("3044b", "slope_ridge_1x2", 0, Top, &[]),
    row("3043", "slope_ridge_2x2", 0, Top, &[]),
    row("3041", "slope_ridge_4x2", 0, Top, &[]),
    row("50950", "slope_curved_1x3", 0, Top, &[]),
    row("61678", "slope_curved_1x4", 0, Top, &[]),
    row("93606", "slope_curved_2x4", 0, Top, &[]),
    row("54200", "slope_small_1x1", 0, Bottom, &[]),
    row("85984", "slope_small_2x1", 0, Bottom, &[]),
    row("11477", "slope_curved_1x2", 0, Bottom, &[]),
    row("15068", "slope_curved_2x2", 0, Bottom, &[]),
    row("88930", "slope_curved_4x2", 0, Bottom, &[]),
];

/// Arches, plates cut at an angle, and what's round.
const ROUND: &[Row] = &[
    row("4490", "arch_1x3", 1, Top, &[]),
    row("3659", "arch_1x4", 1, Top, &[]),
    row("3455", "arch_1x6", 1, Top, &[]),
    row("6182", "arch_1x4x2", 1, Top, &[]),
    row("3307", "arch_1x6x2", 1, Top, &["15254"]),
    row("3308", "arch_1x8x2", 1, Top, &[]),
    row("88292", "arch_half_1x3x2", 2, At(5, 24, 5), &[]),
    row("26601", "plate_cut_2x2", 0, Top, &[]),
    row("2450", "plate_cut_3x3", 0, Top, &[]),
    row("30503", "plate_cut_4x4", 0, Top, &[]),
    row("6106", "plate_cut_6x6", 0, Top, &[]),
    row("24307", "plate_wing_2x2_right", 0, Top, &[]),
    row("24299", "plate_wing_2x2_left", 0, Top, &[]),
    row("43722", "plate_wing_2x3_right", 0, Top, &[]),
    row("43723", "plate_wing_2x3_left", 0, Top, &[]),
    row("41769", "plate_wing_2x4_right", 0, Top, &[]),
    row("41770", "plate_wing_2x4_left", 0, Top, &[]),
    row("3062b", "round_brick_1x1", 0, Top, &[]),
    row("6141", "round_plate_1x1", 0, Top, &["4073"]),
    row("3941", "round_brick_2x2", 0, Top, &["6143"]),
    row("4032b", "round_plate_2x2", 0, Top, &[]),
    row("6222", "round_brick_4x4", 0, Top, &[]),
    row("60474", "round_plate_4x4", 0, Top, &[]),
    row("30565", "round_corner_plate_4x4", 0, Top, &[]),
    row("4589", "cone_1x1", 0, Top, &[]),
    row("3942c", "cone_2x2", 0, Top, &[]),
    row("3943b", "cone_4x4x2", 0, Top, &[]),
    row("98138", "tile_round_1x1", 0, Top, &[]),
    row("14769", "tile_round_2x2", 0, Top, &["4150"]),
    row("25269", "tile_quarter_1x1", 0, Top, &[]),
    row(
        "3063b",
        "round_corner_brick_2x2",
        0,
        At(5, 12, 5),
        &["85080"],
    ),
];

/// With studs on their sides, or a surface of their own.
const SIDEWAYS: &[Row] = &[
    row("87087", "brick_side_stud_1x1", 0, Top, &[]),
    row("47905", "brick_side_studs_1x1_opposite", 0, Top, &[]),
    row("26604", "brick_side_studs_1x1_corner", 0, Top, &[]),
    row("4733", "brick_side_studs_1x1_all", 0, Top, &[]),
    row("11211", "brick_side_studs_1x2", 0, Top, &[]),
    row("30414", "brick_side_studs_1x4", 0, Top, &[]),
    row("22885", "brick_side_studs_1x2_tall", 0, Top, &[]),
    row("2877", "brick_grooved_1x2", 0, Top, &[]),
    row("98283", "brick_masonry_1x2", 0, Top, &[]),
    row("30136", "brick_log_1x2", 0, Top, &[]),
    row("4070", "brick_headlight_1x1", 0, At(5, 12, 5), &[]),
    row("36841", "plate_bracket_1x1_down", 0, At(5, 10, 5), &[]),
    row("36840", "plate_bracket_1x1_up", 0, At(5, 4, 5), &[]),
    row("99781", "plate_bracket_1x2_down", 0, At(10, 10, 5), &[]),
    row("99780", "plate_bracket_1x2_up", 0, At(10, 4, 5), &[]),
    row("44728", "plate_bracket_2x2_down", 0, At(10, 20, 5), &[]),
    row("99207", "plate_bracket_2x2_up", 0, At(10, 4, 5), &[]),
];

/// Windows and doors, whose panes and leaves are parts by themselves, thin
/// walls and fences, and the rest.
const WALLS: &[Row] = &[
    row("60592", "window_1x2x2", 0, Top, &[]),
    row("60593", "window_1x2x3", 0, Top, &[]),
    row("60594", "window_1x4x3", 0, Top, &[]),
    row("60596", "door_frame_1x4x6", 0, Top, &[]),
    row("4865a", "panel_1x2x1", 0, Top, &["15714"]),
    row("30413", "panel_1x4x1", 0, Top, &[]),
    row("6231", "panel_corner_1x1x1", 0, Top, &[]),
    row("3633", "fence_1x4x1", 0, Top, &[]),
    row("87552", "panel_1x2x2", 2, Top, &[]),
    row("2362b", "panel_1x2x3", 2, Top, &[]),
    row("60581", "panel_1x4x3", 2, Top, &["4215"]),
    row("3185", "fence_1x4", 0, Top, &[]),
    row("4079", "seat_2x2", 2, At(10, 4, 10), &[]),
    row("99563", "gold_bar", 1, Top, &[]),
    row("4600", AXLE, 0, Top, &["6157"]),
];

/// All of them.
pub(super) fn rows() -> impl Iterator<Item = &'static Row> {
    [BOXES, SLOPES, ROUND, SIDEWAYS, WALLS]
        .into_iter()
        .flatten()
}

/// A door that goes in the frame, in pieces of ours one with it: the frame's
/// shape, and the numbers of doors that open one way and the other.
pub(super) const DOOR_FRAME: &str = "door_frame_1x4x6";
pub(super) const DOOR_LEAVES: [&str; 2] = ["60616", "60623"];
/// What the leaf's written as, and where its hinge is in the frame: LDraw's
/// units, from the frame's origin.
pub(super) const DOOR_LEAF: &str = "60623";

/// Two small wheels and what they're on: one piece of ours.
pub(super) const AXLE: &str = "small_wheels";
/// The rims and tyres that go on it. The first two are the ones written, at
/// the axle's ends: LDraw's units, from the axle's origin.
pub(super) const WHEELS: [&str; 8] = [
    "4624", "3641", "42610", "50951", "59895", "6014", "6015", "3139",
];

/// A window's pane, which ours has in it: by the window's number.
pub(super) const PANES: [(&str, &str); 3] =
    [("60592", "60601"), ("60593", "60602"), ("60594", "60603")];

/// Parts that are boxes with studs all over, or as good as: how many studs
/// along x, plates high, and studs along z. The origin's in the middle of
/// the top.
const PLAIN: &[(&str, [i32; 3])] = &[
    // Bricks, high ones and those with holes in them.
    ("2453", [1, 15, 1]),
    ("30144", [4, 9, 2]),
    ("3754", [6, 15, 1]),
    ("3755", [3, 15, 1]),
    ("6541", [1, 3, 1]),
    ("3700", [2, 3, 1]),
    ("32000", [2, 3, 1]),
    ("3701", [4, 3, 1]),
    ("3894", [6, 3, 1]),
    ("3702", [8, 3, 1]),
    ("2730", [10, 3, 1]),
    ("3895", [12, 3, 1]),
    ("3703", [16, 3, 1]),
    ("30137", [4, 3, 1]),
    ("15533", [4, 3, 1]),
    // Plates, those with holes, and the biggest.
    ("78329", [5, 1, 1]),
    ("11212", [3, 1, 3]),
    ("91988", [14, 1, 2]),
    ("4282", [16, 1, 2]),
    ("3456", [14, 1, 6]),
    ("3027", [16, 1, 6]),
    ("3026", [24, 1, 6]),
    ("3709", [4, 1, 2]),
    ("32001", [6, 1, 2]),
    ("3738", [8, 1, 2]),
    ("3867", [16, 1, 16]),
    ("3857", [32, 1, 16]),
    ("3811", [32, 1, 32]),
    ("4186", [48, 1, 48]),
    ("90498", [16, 1, 8]),
];

/// A part's number without its mould's letter and its print: `3068bp04` is a
/// `3068`. None if it hasn't one.
pub(super) fn number(name: &str) -> Option<&str> {
    let end = name
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(name.len());
    let (digits, rest) = name.split_at(end);
    // (`973c01` is a whole of several parts, but the same one in front.)
    let known = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    (digits.len() > 2 && rest.chars().all(known)).then_some(digits)
}

/// What's known of part `name`, which is without its `.dat`.
#[derive(Clone, Copy, Debug)]
pub(super) enum Known {
    Piece(&'static Row),
    /// So many studs along x, plates and studs along z.
    Plain([i32; 3]),
    /// A door for the frame, whose hinge is at its origin.
    Leaf,
    /// Something that our piece has in it already.
    Within,
    /// A wheel, which [`AXLE`] has on it, if that's there.
    Wheel,
}

pub(super) fn known(name: &str) -> Option<Known> {
    let n = number(name)?;
    if DOOR_LEAVES.contains(&n) {
        return Some(Known::Leaf);
    }
    if PANES.iter().any(|p| p.1 == n) {
        return Some(Known::Within);
    }
    if WHEELS.contains(&n) {
        return Some(Known::Wheel);
    }
    let is = |r: &&Row| number(r.number) == Some(n) || r.same.contains(&n);
    let piece = || rows().find(is).map(Known::Piece);
    let plain = || PLAIN.iter().find(|p| p.0 == n).map(|p| Known::Plain(p.1));
    piece().or_else(plain)
}

#[cfg(test)]
pub(super) fn plains() -> impl Iterator<Item = (&'static str, [i32; 3])> {
    PLAIN.iter().copied()
}
