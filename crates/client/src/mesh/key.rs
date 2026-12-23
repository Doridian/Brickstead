//! What's on a key sensor's cap: the key it reads, in strips.

use glam::IVec3;
use superbrick_common::lattice::UnitBox;

/// The top of a key sensor's cap `cap` (in its shape's own frame) cut in
/// one-unit strips along x, each a thin box at the cap's top and whether
/// it's of the key's glyph: one font pixel a unit, centred, the glyph's
/// top towards +z and its left towards +x (read facing +z).
pub(super) fn label_strips(
    cap: UnitBox,
    key: superbrick_common::power::Key,
) -> Vec<(UnitBox, bool)> {
    let glyph = key_glyph(key);
    let w = glyph.width as i32;
    let (x0, x1, z0, z1) = (cap.min.x, cap.max.x, cap.min.z, cap.max.z);
    let y = cap.max.y;
    // The glyph's top right corner (its column 0, row 0), facing +z.
    let right = x0 + (x1 - x0 + w) / 2;
    let top = z0 + (z1 - z0 + 7) / 2;
    let mut out = Vec::new();
    for z in z0..z1 {
        let row = top - 1 - z;
        let mut x = x0;
        let run = |a: i32, b: i32, lit: bool, out: &mut Vec<_>| {
            if b > a {
                out.push((
                    UnitBox::new(IVec3::new(a, y - 1, z), IVec3::new(b, y, z + 1)),
                    lit,
                ));
            }
        };
        if (0..7).contains(&row) {
            for col in (0..w).rev() {
                let at = right - 1 - col;
                if glyph.lit(col as u32, row as usize) {
                    run(x, at, false, &mut out);
                    run(at, at + 1, true, &mut out);
                    x = at + 1;
                }
            }
        }
        run(x, x1, false, &mut out);
    }
    out
}

/// A key's glyph: 7 rows, `width` pixels across, each row's leftmost
/// pixel its top bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub rows: [u16; 7],
    pub width: u32,
}

impl Glyph {
    /// Whether pixel `x` (from the left) of row `y` (from the top) is lit.
    pub fn lit(&self, x: u32, y: usize) -> bool {
        x < self.width && self.rows[y] >> (self.width - 1 - x) & 1 != 0
    }
}

/// A key's glyph, 5 × 7: a letter or digit from the font, a sign for
/// the rest; or two of them side by side for a gamepad's (L or R and
/// which way, D and an arrow for the pad, LB, RT and the like; a dot and
/// the letter for its face buttons).
pub fn key_glyph(key: superbrick_common::power::Key) -> Glyph {
    use superbrick_common::power::Key;
    let rows = |r: [&str; 7]| r.map(|s| s.bytes().fold(0u8, |a, c| a << 1 | (c == b'#') as u8));
    let ch = |c: char| -> [u8; 7] {
        std::array::from_fn(|y| {
            (0..5).fold(0u8, |a, x| a << 1 | crate::ui::font::lit(c, x, y) as u8)
        })
    };
    let up = rows([
        "..#..", ".###.", "#.#.#", "..#..", "..#..", "..#..", "..#..",
    ]);
    let down = rows([
        "..#..", "..#..", "..#..", "..#..", "#.#.#", ".###.", "..#..",
    ]);
    let left = rows([
        ".....", "..#..", ".#...", "#####", ".#...", "..#..", ".....",
    ]);
    let right = rows([
        ".....", "..#..", "...#.", "#####", "...#.", "..#..", ".....",
    ]);
    let across = rows([
        ".....", ".....", ".#.#.", "#####", ".#.#.", ".....", ".....",
    ]);
    let upright = rows([
        "..#..", ".###.", "..#..", "..#..", "..#..", ".###.", "..#..",
    ]);
    let one = |g: [u8; 7]| Glyph {
        rows: g.map(u16::from),
        width: 5,
    };
    let two = |a: [u8; 7], b: [u8; 7]| Glyph {
        rows: std::array::from_fn(|y| (a[y] as u16) << 6 | b[y] as u16),
        width: 11,
    };
    let dot = rows([
        ".....", ".....", ".###.", "#####", "#####", ".###.", ".....",
    ]);
    match key {
        Key::SPACE => one(rows([
            ".....", ".....", ".....", ".....", "#...#", "#...#", "#####",
        ])),
        Key::SHIFT => one(rows([
            "..#..", ".#.#.", "#...#", ".#.#.", ".#.#.", ".#.#.", ".###.",
        ])),
        Key::CTRL => one(rows([
            ".....", "..#..", ".#.#.", "#...#", ".....", ".....", ".....",
        ])),
        Key::UP => one(up),
        Key::DOWN => one(down),
        Key::LEFT => one(left),
        Key::RIGHT => one(right),
        Key::PAD_A => two(dot, ch('A')),
        Key::PAD_B => two(dot, ch('B')),
        Key::PAD_X => two(dot, ch('X')),
        Key::PAD_Y => two(dot, ch('Y')),
        Key::PAD_LB => two(ch('L'), ch('B')),
        Key::PAD_RB => two(ch('R'), ch('B')),
        Key::PAD_BACK => two(ch('B'), ch('K')),
        Key::PAD_START => two(ch('S'), ch('T')),
        Key::PAD_L3 => two(ch('L'), ch('3')),
        Key::PAD_R3 => two(ch('R'), ch('3')),
        Key::PAD_UP => two(ch('D'), up),
        Key::PAD_DOWN => two(ch('D'), down),
        Key::PAD_LEFT => two(ch('D'), left),
        Key::PAD_RIGHT => two(ch('D'), right),
        Key::LEFT_X => two(ch('L'), across),
        Key::LEFT_Y => two(ch('L'), upright),
        Key::RIGHT_X => two(ch('R'), across),
        Key::RIGHT_Y => two(ch('R'), upright),
        Key::LEFT_RIGHT => two(ch('L'), right),
        Key::LEFT_LEFT => two(ch('L'), left),
        Key::LEFT_UP => two(ch('L'), up),
        Key::LEFT_DOWN => two(ch('L'), down),
        Key::RIGHT_RIGHT => two(ch('R'), right),
        Key::RIGHT_LEFT => two(ch('R'), left),
        Key::RIGHT_UP => two(ch('R'), up),
        Key::RIGHT_DOWN => two(ch('R'), down),
        Key::LEFT_TRIGGER => two(ch('L'), ch('T')),
        Key::RIGHT_TRIGGER => two(ch('R'), ch('T')),
        k => one(ch(k.name().chars().next().unwrap_or(' '))),
    }
}
