//! What the menus are made of: bricks seen from the side, with studs on top,
//! and letters of small tiles. All of it is flat rectangles, like the rest.

use glam::Vec2;

use crate::ui::inventory::Rect;
use crate::ui::{self, CELL, UiRect, font};

/// The colours there are, each for what's pressed to do one kind of thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brick {
    /// What one's most likely come for.
    Go,
    Plain,
    /// The way out, or back.
    Quiet,
    /// What does away with something.
    Bad,
    /// What's new, or picked.
    Bright,
    /// It can't be pressed.
    Off,
}

impl Brick {
    pub fn rgb(self) -> [f32; 3] {
        match self {
            Brick::Go => [0.14, 0.47, 0.24],
            Brick::Plain => [0.13, 0.33, 0.62],
            Brick::Quiet => [0.34, 0.37, 0.43],
            Brick::Bad => [0.68, 0.16, 0.13],
            Brick::Bright => [0.93, 0.7, 0.16],
            Brick::Off => [0.2, 0.21, 0.24],
        }
    }

    /// The colour of what's written on it, and of the shadow that has.
    fn ink(self) -> ([f32; 3], bool) {
        match self {
            Brick::Bright => ([0.13, 0.1, 0.05], false),
            Brick::Off => ([0.52, 0.53, 0.56], false),
            _ => ([1.0; 3], true),
        }
    }
}

/// `rgb`, so much nearer white (or, below 0, black).
fn shade(rgb: [f32; 3], by: f32) -> [f32; 3] {
    let to = if by > 0.0 { 1.0 } else { 0.0 };
    rgb.map(|c| c + (to - c) * by.abs())
}

/// How high studs are, in font pixels, and how far apart about.
pub const STUD: f32 = 2.0;
const PITCH: f32 = 16.0;

/// A row of studs standing on `y`, from `left` on.
pub fn studs(out: &mut Vec<UiRect>, left: f32, y: f32, width: f32, px: f32, rgb: [f32; 3], a: f32) {
    let n = (width / (PITCH * px)).round().max(1.0);
    let pitch = width / n;
    let (wide, high) = ((pitch * 0.6).round(), STUD * px);
    for k in 0..n as usize {
        let x = (left + (k as f32 + 0.5) * pitch - wide / 2.0).round();
        let min = Vec2::new(x, y - high);
        out.push(UiRect::srgb(min, Vec2::new(wide, high), rgb, a));
        let light = Vec2::new(wide, (px / 2.0).max(1.0));
        out.push(UiRect::srgb(min, light, shade(rgb, 0.3), a));
        let side = Vec2::new(px, high);
        let right = min + Vec2::new(wide - px, 0.0);
        out.push(UiRect::srgb(right, side, shade(rgb, -0.25), a));
    }
}

/// A brick's side, lit from above. Its studs are over it.
pub fn side(out: &mut Vec<UiRect>, r: Rect, px: f32, rgb: [f32; 3], a: f32) {
    let (w, h) = (r.size.x, r.size.y);
    out.push(UiRect::srgb(r.min, r.size, rgb, a));
    out.push(UiRect::srgb(r.min, Vec2::new(w, px), shade(rgb, 0.28), a));
    let foot = Vec2::new(r.min.x, r.min.y + h - px);
    out.push(UiRect::srgb(foot, Vec2::new(w, px), shade(rgb, -0.4), a));
    let right = Vec2::new(r.min.x + w - px, r.min.y + px);
    let down = Vec2::new(px, h - 2.0 * px);
    out.push(UiRect::srgb(right, down, shade(rgb, -0.2), a));
}

/// A button: `label` on a brick, lighter with the mouse `over` it, and with
/// studs if there's room for them above.
pub fn button(
    out: &mut Vec<UiRect>,
    r: Rect,
    px: f32,
    brick: Brick,
    label: &str,
    (over, has_studs): (bool, bool),
) {
    let lit = over && brick != Brick::Off;
    let rgb = shade(brick.rgb(), if lit { 0.2 } else { 0.0 });
    let alpha = if brick == Brick::Off { 0.85 } else { 1.0 };
    if has_studs {
        studs(out, r.min.x, r.min.y, r.size.x, px, rgb, alpha);
    }
    side(out, r, px, rgb, alpha);
    if lit {
        ui::outline(out, r.min, r.size, px, [1.0; 3], 0.9);
    }
    let room = r.size - Vec2::new(ui::text_width(label, px), CELL.y * px);
    let at = r.min + room / 2.0;
    match brick.ink() {
        (rgb, true) => ui::text(out, at, label, px, rgb),
        (rgb, false) => ui::plain_text(out, at, label, px, rgb),
    }
}

/// `text` laid in tiles of `px` pixels, its letters in `colours` by turns, on
/// a dark plate of the same outline.
pub fn lettering(out: &mut Vec<UiRect>, at: Vec2, text: &str, px: f32, colours: &[[f32; 3]]) {
    let mut tiles = Vec::new();
    for (k, c) in text.chars().enumerate() {
        for (x, y) in (0..8).flat_map(|y| (0..5).map(move |x| (x, y))) {
            if font::lit(c, x, y) {
                let cell = Vec2::new(k as f32 * CELL.x + x as f32, y as f32 + 1.0);
                tiles.push((at + cell * px, colours[k % colours.len()]));
            }
        }
    }
    let rim = (px / 4.0).round().max(1.0);
    for &(min, _) in &tiles {
        let size = Vec2::splat(px + 2.0 * rim) + Vec2::Y * rim;
        out.push(UiRect::srgb(min - rim, size, [0.05, 0.06, 0.1], 1.0));
    }
    let edge = (px / 8.0).round().max(1.0);
    for &(min, rgb) in &tiles {
        let all = Vec2::splat(px);
        out.push(UiRect::srgb(min, all, rgb, 1.0));
        out.push(UiRect::srgb(
            min,
            Vec2::new(px, edge),
            shade(rgb, 0.35),
            1.0,
        ));
        let foot = min + Vec2::new(0.0, px - edge);
        out.push(UiRect::srgb(
            foot,
            Vec2::new(px, edge),
            shade(rgb, -0.35),
            1.0,
        ));
        // (A stud, seen from above, where one can be made out.)
        if px >= 7.0 {
            let stud = (px * 0.5).round();
            let mid = min + ((px - stud) / 2.0).round();
            let size = Vec2::splat(stud);
            out.push(UiRect::srgb(mid + edge, size, shade(rgb, -0.3), 1.0));
            out.push(UiRect::srgb(mid, size, shade(rgb, 0.18), 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(rgb: [f32; 3]) -> f32 {
        let [r, g, b] = rgb.map(|c| ((c + 0.055) / 1.055).powf(2.4));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// As much as is asked of text for those who see less well (4.5 to 1);
    /// what can't be pressed needn't have it.
    #[test]
    fn what_is_on_a_brick_can_be_read() {
        use Brick::*;
        for b in [Go, Plain, Quiet, Bad, Bright] {
            let (a, b_) = (light(b.rgb()), light(b.ink().0));
            let ratio = (a.max(b_) + 0.05) / (a.min(b_) + 0.05);
            assert!(ratio >= 4.5, "{b:?}: {ratio}");
        }
    }
}
