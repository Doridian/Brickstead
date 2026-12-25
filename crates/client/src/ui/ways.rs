//! Choosing how to build (docs/building.md §3): the panel of ways, and by
//! the hotbar which one it is.

use glam::Vec2;

use crate::input::touch::{GAP, MARGIN, SLOT};
use crate::shaping::Way;
use crate::ui::bar::PLAIN;
use crate::ui::inventory::Rect;
use crate::ui::{self, UiRect};

const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
/// The longest line on a card, in letters.
const LETTERS: f32 = 22.0;

/// What a card is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Way(Way),
    Mirror,
}

fn choices() -> impl Iterator<Item = Choice> {
    (Way::ALL.into_iter().map(Choice::Way)).chain([Choice::Mirror])
}

#[derive(Default)]
pub struct Picker {
    open: bool,
    pub cursor: Option<Vec2>,
}

/// Where it all goes in a window.
struct Layout {
    px: f32,
    title: Vec2,
    cards: Vec<(Choice, Rect)>,
    all: Rect,
}

fn layout(size: Vec2) -> Layout {
    let n = choices().count();
    let at = |px: f32, columns: usize| {
        let pad = 5.0 * px;
        let card = Vec2::new(
            LETTERS * ui::CELL.x * px + 2.0 * pad,
            2.0 * ui::CELL.y * px + 2.0 * pad,
        );
        let gap = 3.0 * px;
        let head = ui::CELL.y * px + pad;
        let rows = n.div_ceil(columns);
        let inner = Vec2::new(
            columns as f32 * (card.x + gap) - gap,
            head + rows as f32 * (card.y + gap) - gap,
        );
        (inner, card, gap, head, pad)
    };
    // The biggest that fits, as near to square as that allows.
    let fits = |&(px, columns): &(f32, usize)| {
        let (inner, .., pad) = at(px, columns);
        (inner + 2.0 * pad).cmple(size - 8.0).all()
    };
    let most = (((size.min_element() + 330.0) / 360.0).floor() as i32).clamp(1, 3);
    let (px, columns) = (1..=most)
        .rev()
        .map(|px| px as f32)
        .flat_map(|px| [3, 4, 2, 1].map(|c| (px, c)))
        .find(fits)
        .unwrap_or((1.0, 1));
    let (inner, card, gap, head, pad) = at(px, columns);
    let min = ((size - inner) / 2.0).max(Vec2::ZERO).floor();
    let place = |k: usize| {
        let cell = Vec2::new((k % columns) as f32, (k / columns) as f32);
        min + Vec2::new(0.0, head) + cell * (card + gap)
    };
    Layout {
        px,
        title: min,
        cards: choices()
            .enumerate()
            .map(|(k, c)| {
                let min = place(k);
                (c, Rect { min, size: card })
            })
            .collect(),
        all: Rect {
            min: min - pad,
            size: inner + 2.0 * pad,
        },
    }
}

impl Picker {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        (self.open, self.cursor) = (open, None);
    }

    /// What the pointer's on, in a window of `size`.
    pub fn hover(&self, size: Vec2) -> Option<Choice> {
        let at = self.cursor?;
        let all = layout(size).cards;
        all.iter().find(|(_, r)| r.contains(at)).map(|c| c.0)
    }

    /// The panel, with the way that's `chosen` and whether there's a mirror;
    /// and what the keys are called that open it and set up the mirror
    /// (nothing by touch).
    pub fn draw(&self, size: Vec2, chosen: (Way, bool), keys: (&str, &str)) -> Vec<UiRect> {
        let l = layout(size);
        let hover = self.hover(size);
        let mut out = vec![UiRect::srgb(
            l.all.min,
            l.all.size,
            [0.04, 0.05, 0.07],
            0.88,
        )];
        let (px, pad) = (l.px, 5.0 * l.px);
        let title = "How to build";
        ui::plain_text(&mut out, l.title, title, px, GOLD);
        if !keys.0.is_empty() {
            let shut = format!("{}: shut", keys.0);
            let right = l.title.x + l.all.size.x - 2.0 * pad - ui::text_width(&shut, px);
            let at = Vec2::new(right, l.title.y);
            if right > l.title.x + ui::text_width(title, px) + pad {
                ui::plain_text(&mut out, at, &shut, px, PLAIN);
            }
        }
        for (k, (choice, r)) in l.cards.iter().enumerate() {
            let (name, told, lit, key) = match choice {
                Choice::Way(w) => {
                    let key = format!("{}", (k + 1) % 10);
                    (w.name(), w.told(), chosen.0 == *w, key)
                }
                Choice::Mirror if chosen.1 => ("Mirror", "Take it away", true, keys.1.into()),
                Choice::Mirror => ("Mirror", "Where you look", false, keys.1.into()),
            };
            let over = hover == Some(*choice);
            let (fill, edge) = match (lit, over) {
                (true, _) => ([0.42, 0.34, 0.12], GOLD),
                (false, true) => ([0.35, 0.45, 0.7], [0.9, 0.92, 1.0]),
                (false, false) => ([0.2, 0.24, 0.36], [0.45, 0.5, 0.65]),
            };
            out.push(UiRect::srgb(r.min, r.size, fill, 0.95));
            ui::outline(&mut out, r.min, r.size, (px / 2.0).max(1.0), edge, 1.0);
            let at = r.min + pad;
            ui::plain_text(&mut out, at, name, px, [1.0; 3]);
            let under = at + Vec2::new(0.0, ui::CELL.y * px);
            ui::plain_text(&mut out, under, told, px, PLAIN);
            if !keys.0.is_empty() {
                let right = r.min.x + r.size.x - pad - ui::text_width(&key, px);
                ui::plain_text(&mut out, Vec2::new(right, at.y), &key, px, GOLD);
            }
        }
        out
    }
}

/// Beside the hotbar of `slots`, or over its end where there's no room: how
/// it's built, and the keys to change that.
pub fn chip(size: Vec2, slots: usize, way: (&str, Way), mirror: Option<&str>) -> Vec<UiRect> {
    let px = 2.0;
    let mut lines = vec![(way.0.to_string(), way.1.name())];
    lines.extend(mirror.map(|key| (key.to_string(), "Mirror")));
    let wide = (lines.iter())
        .map(|(key, name)| ui::text_width(key, px) + ui::text_width(name, px) + 5.0 * px)
        .fold(0.0, f32::max);
    let tall = lines.len() as f32 * ui::CELL.y * px;
    let bar = slots as f32 * (SLOT + GAP);
    let bottom = if (size.x - bar) / 2.0 > wide + 2.0 * MARGIN {
        size.y - MARGIN
    } else {
        // (Over what's written there of how much there is, too.)
        size.y - MARGIN - SLOT - 68.0
    };
    let at = Vec2::new(size.x - MARGIN - wide, bottom - tall).floor();
    let mut out = vec![UiRect::srgb(
        at - 4.0,
        Vec2::new(wide, tall) + 8.0,
        [0.04, 0.05, 0.07],
        0.55,
    )];
    for (k, (key, name)) in lines.iter().enumerate() {
        let at = at + Vec2::new(0.0, k as f32 * ui::CELL.y * px);
        ui::text(&mut out, at, key, px, GOLD);
        let after = Vec2::new(ui::text_width(key, px) + 5.0 * px, 0.0);
        ui::text(&mut out, at + after, name, px, [1.0; 3]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_can_be_pressed_on_any_screen() {
        for size in [
            [1280.0, 720.0],
            [844.0, 390.0],
            [390.0, 844.0],
            [600.0, 1298.0],
            [1298.0, 600.0],
        ] {
            let size = Vec2::from_array(size);
            let l = layout(size);
            assert!(l.all.min.cmpge(Vec2::ZERO).all(), "{size}");
            assert!((l.all.min + l.all.size).cmple(size).all(), "{size}");
            for (choice, r) in &l.cards {
                let mut p = Picker::default();
                p.set_open(true);
                p.cursor = Some(r.centre());
                assert_eq!(p.hover(size), Some(*choice), "{size}");
            }
        }
    }

    #[test]
    fn what_is_said_of_a_way_fits_its_card() {
        for w in Way::ALL {
            assert!(w.told().len() as f32 <= LETTERS, "{}", w.told());
            assert!(w.name().len() as f32 <= LETTERS - 8.0);
            assert!(w.short().len() <= "Bricks".len());
        }
    }
}
