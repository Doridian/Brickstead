//! A key sensor's settings (§5.3): opened by using one, it shows the key
//! it reads and every key it could, to press or click.

use glam::Vec2;
use superbrick_common::power::Key;
use superbrick_common::world::Brick;

use crate::ui::{self, UiRect};

const COLS: usize = 11;
const CELL: f32 = 46.0;
const GAP: f32 = 6.0;
const PAD: f32 = 20.0;
const TOP: f32 = 64.0;
const FOOT: f32 = 34.0;

/// The panel, open on one key sensor.
pub struct KeyPanel {
    /// The sensor, as it was when opened (its setting may change since).
    pub brick: Brick,
    /// Where the mouse is, in pixels.
    pub cursor: Option<Vec2>,
}

impl KeyPanel {
    pub fn new(brick: Brick) -> Self {
        Self {
            brick,
            cursor: None,
        }
    }

    /// How much bigger than designed it's drawn, to stay legible on a big
    /// screen and fit on a small one.
    fn scale(size: Vec2) -> f32 {
        let w = COLS as f32 * (CELL + GAP) - GAP + 2.0 * PAD;
        (size.y / 720.0).clamp(0.75, 2.0).min(size.x * 0.95 / w)
    }

    /// The panel's rectangle and every key's cell in it.
    fn layout(size: Vec2) -> (Vec2, Vec2, f32, Vec<(Key, Vec2)>) {
        let s = Self::scale(size);
        let keys: Vec<Key> = Key::all().collect();
        let rows = keys.len().div_ceil(COLS);
        let inner = Vec2::new(
            COLS as f32 * (CELL + GAP) - GAP,
            rows as f32 * (CELL + GAP) - GAP,
        );
        let panel = (inner + Vec2::new(2.0 * PAD, TOP + FOOT + PAD)) * s;
        let min = ((size - panel) / 2.0).floor();
        let cells = keys
            .into_iter()
            .enumerate()
            .map(|(i, k)| {
                let (col, row) = ((i % COLS) as f32, (i / COLS) as f32);
                (k, min + Vec2::new(PAD + col * (CELL + GAP), TOP + row * (CELL + GAP)) * s)
            })
            .collect();
        (min, panel, s, cells)
    }

    /// The key under the mouse.
    pub fn hover(&self, size: Vec2) -> Option<Key> {
        let at = self.cursor?;
        let (_, _, s, cells) = Self::layout(size);
        cells
            .into_iter()
            .find(|&(_, min)| {
                let d = at - min;
                d.x >= 0.0 && d.y >= 0.0 && d.x < CELL * s && d.y < CELL * s
            })
            .map(|(k, _)| k)
    }

    /// The panel for a screen `size`, showing `now` as the key it reads.
    pub fn draw(&self, size: Vec2, now: Key) -> Vec<UiRect> {
        const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
        const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
        const DIM: [f32; 3] = [0.65, 0.68, 0.74];
        let (min, panel, s, cells) = Self::layout(size);
        let px = (2.0 * s).round().max(1.0);
        let mut out = Vec::new();
        out.push(UiRect::srgb(min, panel, [0.04, 0.05, 0.07], 0.93));
        ui::outline(&mut out, min, panel, (2.0 * s).max(1.0), [1.0; 3], 0.14);
        let title = format!("Key sensor: reads {}", now.name());
        ui::text(&mut out, min + Vec2::new(PAD, 18.0) * s, &title, px, WHITE);
        let hover = self.hover(size);
        let big = (3.0 * s).round().max(1.0);
        for (k, at) in cells {
            let cell = Vec2::splat(CELL * s);
            let chosen = k == now;
            let lit = hover == Some(k);
            let a = if lit { 0.24 } else if chosen { 0.18 } else { 0.07 };
            out.push(UiRect::srgb(at, cell, [1.0; 3], a));
            if chosen {
                ui::outline(&mut out, at, cell, (2.0 * s).max(1.0), GOLD, 0.95);
            } else if lit {
                ui::outline(&mut out, at, cell, (2.0 * s).max(1.0), WHITE, 0.85);
            }
            // The key's glyph, as on the sensor's cap.
            let glyph = crate::mesh::key_glyph(k);
            let g = Vec2::new(5.0, 7.0) * big;
            let o = at + (cell - g) / 2.0;
            for (y, row) in glyph.iter().enumerate() {
                for x in 0..5 {
                    if row >> (4 - x) & 1 != 0 {
                        let p = o + Vec2::new(x as f32, y as f32) * big;
                        out.push(UiRect::srgb(p, Vec2::splat(big), if chosen { GOLD } else { WHITE }, 1.0));
                    }
                }
            }
        }
        let hint = "Press a key or click one. E or Esc: done";
        let hint_at = Vec2::new(min.x + PAD * s, min.y + panel.y - (FOOT - 4.0) * s);
        ui::text(&mut out, hint_at, hint, px, DIM);
        out
    }
}
