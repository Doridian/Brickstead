//! LDraw's colours and ours. Theirs go by number; of the many there are,
//! each is the one of ours that's nearest to look at.

use crate::colour::{self, COLOURS, *};
use crate::shape::Colour;

/// A colour's number that means the one of whatever it's part of, and the
/// one that's for that one's edges.
pub(super) const INHERITED: [u32; 2] = [16, 24];
/// From here on a number is a colour by itself: red, green and blue in its
/// last six hexadecimal digits.
const DIRECT: std::ops::Range<u32> = 0x200_0000..0x400_0000;
/// Those that aren't, and aren't told, are this.
pub(super) const UNKNOWN: Colour = LIGHT_GREY;

/// Ours, and theirs that it's written as; then others that come to it.
const TABLE: &[(Colour, u32, &[u32])] = &[
    (WHITE, 15, &[79, 183, 323, 329, 360, 511]),
    (BLACK, 0, &[64, 75, 83, 132, 133, 256]),
    (RED, 4, &[184, 324, 508]),
    (YELLOW, 14, &[18, 65, 191, 226, 368, 10015]),
    (BLUE, 1, &[23, 61, 89, 110, 112, 185, 213, 273]),
    (GREEN, 2, &[10, 62, 186]),
    (DARK_GREEN, 288, &[]),
    (BROWN, 308, &[6, 187, 423]),
    (TAN, 19, &[78, 371]),
    (LIGHT_GREY, 71, &[7, 150, 151, 375, 496, 503]),
    (DARK_GREY, 72, &[8, 76, 87, 148, 316, 342, 493]),
    (
        ORANGE,
        25,
        &[121, 125, 180, 225, 350, 366, 402, 424, 450, 462, 507, 509],
    ),
    (LIME, 27, &[81, 115, 120, 326, 333, 490, 510]),
    (MEDIUM_BLUE, 73, &[9, 137, 212, 232, 313, 321, 322, 379]),
    (DARK_BLUE, 272, &[406]),
    (DARK_RED, 320, &[176, 216]),
    (PURPLE, 22, &[69, 85, 219, 373, 431, 449]),
    (PINK, 13, &[29, 77, 100, 295, 351, 430, 10017]),
    (SAND_GREEN, 378, &[17, 74, 118]),
    (DARK_TAN, 28, &[84, 86, 92, 147, 330, 335, 370, 422]),
    (REDDISH_BROWN, 70, &[128, 346, 484]),
    (TEAL, 3, &[11]),
    (LAVENDER, 31, &[20, 30, 218, 220]),
    (MAGENTA, 26, &[5, 63, 10022]),
    (CORAL, 353, &[12, 123, 332]),
    (CREAM, 21, &[68]),
    (GOLD, 297, &[60, 82, 142, 178, 189, 334]),
    (COPPER, 134, &[300, 495]),
    (METAL, 179, &[80, 135, 296, 315, 383, 494, 504]),
    // See-through. We've no coloured glass but blue and green: what's of
    // another colour is mostly a light, so it's one of our crystals.
    (GLASS, 47, &[39, 40, 67, 294, 362, 363]),
    (BLUE_GLASS, 41, &[43, 293]),
    (TEAL_GLASS, 285, &[]),
    (CRYSTAL_RUBY, 36, &[]),
    (CRYSTAL_AMBER, 57, &[38, 46, 54, 66, 231, 234, 341, 376]),
    (CRYSTAL_EMERALD, 34, &[35, 42, 227, 339, 367]),
    (CRYSTAL_SAPPHIRE, 33, &[]),
    (CRYSTAL_AMETHYST, 52, &[44, 129, 284, 365]),
    (CRYSTAL_PINK, 45, &[37, 114, 158, 364]),
    (CRYSTAL_BLUE, 302, &[]),
    (CRYSTAL_CLEAR, 117, &[]),
];

/// Ours for number `code`, if there's one: not for those that mean another.
pub(super) fn ours(code: u32) -> Option<Colour> {
    let known = |code: u32| {
        let row = TABLE.iter().find(|r| r.1 == code || r.2.contains(&code));
        row.map(|r| r.0)
    };
    if DIRECT.contains(&code) {
        let [_, r, g, b] = code.to_be_bytes();
        return Some(nearest([r, g, b], code >= 0x300_0000));
    }
    // (The same in rubber, or in metal, is 10000 more.)
    known(code).or_else(|| known(code.checked_sub(10_000)?))
}

/// The one of ours that's most like `rgb`; `clear` for one to look through.
pub(super) fn nearest(rgb: [u8; 3], clear: bool) -> Colour {
    if clear {
        let [r, g, b] = rgb.map(i32::from);
        return match () {
            () if r.max(g).max(b) - r.min(g).min(b) < 40 => GLASS,
            () if b >= r && b >= g => BLUE_GLASS,
            () if g >= r => TEAL_GLASS,
            () => CRYSTAL_AMBER,
        };
    }
    let far = |c: Colour| {
        let of = COLOURS[c.0 as usize].rgb;
        let d = std::array::from_fn::<_, 3, _>(|k| (of[k] as i32 - rgb[k] as i32).pow(2));
        // (Green tells most, and blue least.)
        3 * d[0] + 4 * d[1] + 2 * d[2]
    };
    let plain = TABLE.iter().map(|r| r.0);
    plain
        .filter(|&c| !colour::is_clear(c) && !colour::is_crystal(c))
        .min_by_key(|&c| far(c))
        .unwrap_or(UNKNOWN)
}

/// The number ours is written as: its own, or that of what's most like it.
pub(super) fn code(c: Colour) -> u32 {
    let of = |c: Colour| TABLE.iter().find(|r| r.0 == c).map(|r| r.1);
    let alike = || {
        let def = colour::get(c)?;
        match c {
            LAMP | FLAME | TUBE => Some(46),
            ICE => Some(43),
            _ => of(nearest(def.rgb, false)),
        }
    };
    of(c).or_else(alike).unwrap_or(71)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_comes_back_as_it_was_written() {
        for (k, row) in TABLE.iter().enumerate() {
            assert_eq!(ours(code(row.0)), Some(row.0));
            assert!(is_buildable(row.0));
            // And no number is in there twice.
            for n in row.2.iter().chain([&row.1]) {
                let rows = TABLE.iter().filter(|r| r.1 == *n || r.2.contains(n));
                assert_eq!(rows.count(), 1, "{n}");
                assert_eq!(ours(*n), Some(TABLE[k].0));
            }
        }
        for c in (0..COLOURS.len() as u16).map(Colour) {
            assert!(ours(code(c)).is_some());
        }
    }

    #[test]
    fn a_colour_by_itself_is_the_nearest_we_have() {
        assert_eq!(ours(0x2FF0000), Some(RED));
        assert_eq!(ours(0x2101010), Some(BLACK));
        assert_eq!(ours(0x3A0C0FF), Some(BLUE_GLASS));
        assert_eq!(ours(10_004), Some(RED));
        assert_eq!(ours(9999), None);
        assert_eq!(ours(16), None);
    }
}
