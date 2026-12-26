//! What survival adds to the screen: hearts, breath, how far a brick is
//! mined, how much there is of what's on the hotbar, how dangerous it is, and
//! dying.

use brickstead_common::survival::health::MOST;
use brickstead_worldgen::danger;
use glam::Vec2;

use super::{UiRect, outline, text, text_width};
use crate::input::touch::{GAP, MARGIN, SLOT};

const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
const RED: [f32; 3] = [0.9, 0.12, 0.14];
const SHORT: [f32; 3] = [1.0, 0.45, 0.4];

/// A heart by rows of pixels, `#` lit; its left half is half a heart.
const HEART: [&str; 7] = [
    ".##.##.", "#######", "#######", "#######", ".#####.", "..###..", "...#...",
];
const BUBBLE: [&str; 7] = [
    "..###..", ".#...#.", "#..#..#", "#.#...#", "#.....#", ".#...#.", "..###..",
];
const SKULL: [&str; 7] = [
    ".#####.", "#######", "#..#..#", "#######", ".##.##.", "..###..", "..#.#..",
];
/// Screen pixels to one of theirs, and from one to the next.
const DOT: f32 = 2.0;
const APART: f32 = 8.0 * DOT;

/// How many rows of the chat it takes, which starts over the hotbar.
pub const ROWS: usize = 2;

/// All that's shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub halves: u8,
    /// Breath left, of 1, when it's less than that.
    pub breath: Option<f32>,
    /// How far the brick is mined, of 1.
    pub mined: Option<f32>,
    /// How many there are of each hotbar slot's piece; none for what isn't
    /// counted.
    pub counts: Vec<Option<u32>>,
    /// How dangerous it is here (`worldgen::danger`), 0 being nothing.
    pub danger: u8,
    /// How red the view is, from being hurt.
    pub red: f32,
    /// How they get up, dead.
    pub up: String,
    /// They're dead: what's said of it.
    pub dead: Option<&'static str>,
    /// And what they carried is left there.
    pub dropped: bool,
}

fn dots(out: &mut Vec<UiRect>, rows: &[&str; 7], at: Vec2, upto: usize, rgb: [f32; 3], a: f32) {
    for (y, row) in rows.iter().enumerate() {
        // Runs of lit pixels, a rectangle each.
        let row = &row.as_bytes()[..upto];
        let mut x = 0;
        while x < row.len() {
            let run = row[x..].iter().take_while(|c| **c == b'#').count();
            if run > 0 {
                let min = at + Vec2::new(x as f32, y as f32) * DOT;
                out.push(UiRect::srgb(min, Vec2::new(run as f32, 1.0) * DOT, rgb, a));
            }
            x += run.max(1);
        }
    }
}

/// `n` in four characters at most.
pub fn short(n: u32) -> String {
    match n {
        0..=9999 => n.to_string(),
        10_000..=999_999 => format!("{}k", n / 1000),
        _ => format!("{}M", n / 1_000_000),
    }
}

pub fn draw(shown: &Shown, size: Vec2) -> Vec<UiRect> {
    let mut out = Vec::new();
    if shown.red > 0.0 {
        out.push(UiRect::srgb(Vec2::ZERO, size, RED, 0.4 * shown.red));
    }
    if let Some(how) = shown.dead {
        out.push(UiRect::srgb(Vec2::ZERO, size, [0.12, 0.0, 0.0], 0.55));
        let mut y = size.y * 0.36;
        let left = match shown.dropped {
            true => "What you carried lies where you fell",
            false => "",
        };
        for (line, px, rgb) in [
            ("You died", 5.0, WHITE),
            (how, 2.0, [1.0, 0.75, 0.7]),
            ("", 2.0, WHITE),
            (left, 2.0, WHITE),
            (&shown.up, 2.0, WHITE),
        ] {
            let at = Vec2::new((size.x - text_width(line, px)) / 2.0, y).floor();
            text(&mut out, at, line, px, rgb);
            y += 14.0 * px;
        }
        return out;
    }
    let n = shown.counts.len() as f32;
    let left = (size.x - n * (SLOT + GAP) + GAP) / 2.0;
    let top = size.y - MARGIN - SLOT;
    for (k, n) in shown.counts.iter().enumerate() {
        let Some(n) = *n else {
            continue;
        };
        let (label, rgb) = (short(n), if n == 0 { SHORT } else { WHITE });
        let middle = left + k as f32 * (SLOT + GAP) + SLOT / 2.0;
        let at = Vec2::new(middle - text_width(&label, 1.5) / 2.0, top - 18.0).floor();
        text(&mut out, at, &label, 1.5, rgb);
    }
    // Hearts to the left over it, breath to the right.
    let row = top - 40.0;
    let hearts = MOST as usize / 2;
    let from = (size.x / 2.0 - hearts as f32 * APART - 8.0).max(4.0);
    for k in 0..hearts {
        let at = Vec2::new(from + k as f32 * APART, row).floor();
        dots(
            &mut out,
            &HEART,
            at + Vec2::splat(DOT / 2.0),
            7,
            [0.0; 3],
            0.7,
        );
        dots(&mut out, &HEART, at, 7, [0.22, 0.2, 0.22], 0.9);
        match (shown.halves as usize).saturating_sub(2 * k) {
            0 => {}
            1 => dots(&mut out, &HEART, at, 4, RED, 1.0),
            _ => dots(&mut out, &HEART, at, 7, RED, 1.0),
        }
    }
    if let Some(breath) = shown.breath {
        let left = (breath * 10.0).ceil().max(0.0) as usize;
        for k in 0..left {
            let at = Vec2::new(size.x / 2.0 + 8.0 + k as f32 * APART, row).floor();
            dots(&mut out, &BUBBLE, at, 7, [0.7, 0.9, 1.0], 0.95);
        }
    }
    // Skulls where the breath would be, small: who's out of air has that to
    // think of.
    if shown.danger > 0 && shown.breath.is_none() {
        let hot = shown.danger as f32 / danger::MOST as f32;
        let rgb = [0.95, 0.9 - 0.45 * hot, 0.75 - 0.5 * hot];
        for k in 0..danger::MOST {
            let at = Vec2::new(size.x / 2.0 + 8.0 + k as f32 * APART, row).floor();
            let there = k < shown.danger;
            if there {
                let under = at + Vec2::splat(DOT / 2.0);
                dots(&mut out, &SKULL, under, 7, [0.0; 3], 0.7);
            }
            let (rgb, a) = if there { (rgb, 0.95) } else { ([0.0; 3], 0.35) };
            dots(&mut out, &SKULL, at, 7, rgb, a);
        }
    }
    if let Some(done) = shown.mined {
        let bar = Vec2::new(64.0, 7.0);
        let min = Vec2::new((size.x - bar.x) / 2.0, size.y / 2.0 + 26.0).floor();
        out.push(UiRect::srgb(min, bar, [0.0; 3], 0.55));
        let inner = Vec2::new((bar.x - 2.0) * done.clamp(0.0, 1.0), bar.y - 2.0);
        out.push(UiRect::srgb(min + 1.0, inner, [1.0, 0.82, 0.35], 0.95));
        outline(&mut out, min, bar, 1.0, WHITE, 0.5);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_stay_short_enough_for_their_slot() {
        for n in [0, 9999, 10_000, 999_999, u32::MAX] {
            assert!(text_width(&short(n), 1.5) <= SLOT, "{n}");
        }
    }

    #[test]
    fn the_chat_keeps_clear_of_the_hearts() {
        let shown = Shown {
            halves: MOST,
            breath: Some(0.5),
            ..Default::default()
        };
        let size = Vec2::new(1280.0, 720.0);
        let all = draw(&shown, size);
        let top = all.iter().map(|r| r.rect[1]).fold(size.y, f32::min);
        // (Its lines are 20 high; see overlay.wgsl.)
        let chat = size.y - (MARGIN + SLOT + 16.0) - 20.0 * ROWS as f32;
        assert!(chat <= top, "{chat} over {top}");
    }

    #[test]
    fn fewer_halves_show_less_red() {
        let area = |halves| -> f32 {
            let shown = Shown {
                halves,
                ..Default::default()
            };
            draw(&shown, Vec2::new(800.0, 600.0))
                .iter()
                .filter(|r| r.colour[0] > 0.5)
                .map(|r| r.rect[2] * r.rect[3])
                .sum()
        };
        assert_eq!(area(0), 0.0);
        assert!((1..=MOST).all(|h| area(h) > area(h - 1)));
    }

    #[test]
    fn a_calm_place_shows_no_skulls_and_nobody_out_of_breath_does() {
        let many = |danger, breath| {
            let shown = Shown {
                halves: MOST,
                danger,
                breath,
                ..Default::default()
            };
            draw(&shown, Vec2::new(390.0, 844.0)).len()
        };
        assert!(many(1, None) > many(0, None));
        assert_eq!(many(5, Some(0.5)), many(0, Some(0.5)));
    }

    #[test]
    fn what_is_said_to_the_dead_goes_on_a_phone() {
        let shown = Shown {
            dead: Some("You got too close to the wildlife"),
            dropped: true,
            up: "Tap to get up".into(),
            ..Default::default()
        };
        let size = Vec2::new(640.0, 1385.0);
        for r in draw(&shown, size) {
            assert!(r.rect[0] >= 0.0 && r.rect[0] + r.rect[2] <= size.x);
        }
    }
}
