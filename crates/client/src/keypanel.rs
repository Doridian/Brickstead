//! A key sensor's settings (§5.3): opened by using one, it shows the key
//! it reads and every key it could, to press or click, and a slider for
//! the level it drives its fibres at while the key's held.

use glam::Vec2;
use superbrick_common::power::{Key, LEVEL_STEP, LEVEL_STEPS, key_level};
use superbrick_common::world::Brick;

use crate::ui::{self, UiRect};

const COLS: usize = 11;
const CELL: f32 = 46.0;
const GAP: f32 = 6.0;
const PAD: f32 = 20.0;
const TOP: f32 = 64.0;
/// The level slider's row, under the keys.
const LEVEL_ROW: f32 = 64.0;
const FOOT: f32 = 34.0;

/// The panel's corner and size, its scale, each key's cell, and the level
/// slider's track (corner and size).
type Layout = (Vec2, Vec2, f32, Vec<(Key, Vec2)>, (Vec2, Vec2));

/// What's under the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Key(Key),
    /// A step along the level slider, from 1 (-100%) to
    /// `LEVEL_STEPS + 1` (+100%).
    Level(u8),
}

const HINT: &str = "Press or click a key. E/Esc: done";
/// Room kept for the hotbar under it, in pixels.
const HOTBAR: f32 = 160.0;

/// What the level slider says at `level`.
fn level_label(level: f32) -> String {
    format!("Drives {:+.0}% while held", level * 100.0)
}

/// The level slider's step for a sensor set to `state`.
pub fn level_step(state: u32) -> u8 {
    ((key_level(state) + 1.0) / LEVEL_STEP).round() as u8 + 1
}

/// The level at slider step `step`.
pub fn step_level(step: u8) -> f32 {
    (step.max(1) - 1) as f32 * LEVEL_STEP - 1.0
}

/// The panel, open on one key sensor.
pub struct KeyPanel {
    /// The sensor, as it was when opened (its setting may change since).
    pub brick: Brick,
    /// Where the mouse is, in pixels.
    pub cursor: Option<Vec2>,
    /// Whether the level slider is being dragged.
    pub dragging: bool,
}

impl KeyPanel {
    pub fn new(brick: Brick) -> Self {
        Self {
            brick,
            cursor: None,
            dragging: false,
        }
    }

    /// How much bigger than designed it's drawn, to stay legible on a big
    /// screen and fit on a small one.
    /// Clear of the hotbar below it. Its text is drawn in whole pixels,
    /// up to a third bigger than the rest at the smallest scale.
    fn scale(size: Vec2) -> f32 {
        let w = COLS as f32 * (CELL + GAP) - GAP + 2.0 * PAD;
        let h = Self::grid().1 as f32 * (CELL + GAP) - GAP + TOP + LEVEL_ROW + FOOT + PAD;
        (size.y / 720.0)
            .clamp(0.75, 2.0)
            .min(size.x * 0.95 / w)
            .min((size.y - HOTBAR) * 0.95 / h)
    }

    /// The panel's rectangle, its scale, every key's cell in it, and the
    /// level slider's track (corner and size).
    /// Each key's column and row, the keyboard's then (from a row of its
    /// own) a gamepad's, and how many rows that takes.
    fn grid() -> (Vec<(Key, usize, usize)>, usize) {
        let (mut col, mut row) = (0, 0);
        let mut out = Vec::new();
        let mut last_pad = false;
        for k in Key::all() {
            if (col == COLS) || (k.is_pad() && !last_pad && col > 0) {
                (col, row) = (0, row + 1);
            }
            last_pad = k.is_pad();
            out.push((k, col, row));
            col += 1;
        }
        (out, row + 1)
    }

    fn layout(size: Vec2) -> Layout {
        let s = Self::scale(size);
        let (keys, rows) = Self::grid();
        let inner = Vec2::new(
            COLS as f32 * (CELL + GAP) - GAP,
            rows as f32 * (CELL + GAP) - GAP,
        );
        let panel = (inner + Vec2::new(2.0 * PAD, TOP + LEVEL_ROW + FOOT + PAD)) * s;
        let min = ((size - panel) / 2.0).floor();
        let track = (
            min + Vec2::new(PAD, TOP + inner.y + PAD + crate::settings::LABEL) * s,
            Vec2::new(inner.x, crate::settings::TRACK) * s,
        );
        let cells = keys
            .into_iter()
            .map(|(k, col, row)| {
                let (col, row) = (col as f32, row as f32);
                (
                    k,
                    min + Vec2::new(PAD + col * (CELL + GAP), TOP + row * (CELL + GAP)) * s,
                )
            })
            .collect();
        (min, panel, s, cells, track)
    }

    /// Whether the mouse is on the panel at all.
    pub fn holds(&self, size: Vec2) -> bool {
        let (min, panel, ..) = Self::layout(size);
        let on = |c: Vec2| c.cmpge(min).all() && c.cmplt(min + panel).all();
        self.cursor.is_some_and(on)
    }

    /// The key, or step along the level slider, under the mouse.
    pub fn hover(&self, size: Vec2) -> Option<Hit> {
        let at = self.cursor?;
        let (_, _, s, cells, (t_min, t_size)) = Self::layout(size);
        if crate::settings::on_slider(at, t_min, t_size, s) {
            let steps = LEVEL_STEPS as u8 + 1;
            return Some(Hit::Level(crate::settings::step_at(
                steps,
                (at.x - t_min.x) / t_size.x,
            )));
        }
        cells
            .into_iter()
            .find(|&(_, min)| {
                let d = at - min;
                d.x >= 0.0 && d.y >= 0.0 && d.x < CELL * s && d.y < CELL * s
            })
            .map(|(k, _)| Hit::Key(k))
    }

    /// While dragging the level slider, the step it points at.
    pub fn drag(&self, size: Vec2) -> Option<u8> {
        let at = self.cursor.filter(|_| self.dragging)?;
        let (_, _, _, _, (t_min, t_size)) = Self::layout(size);
        Some(crate::settings::step_at(
            LEVEL_STEPS as u8 + 1,
            (at.x - t_min.x) / t_size.x,
        ))
    }

    /// The panel for a screen `size`, showing the sensor set to `state`.
    pub fn draw(&self, size: Vec2, state: u32) -> Vec<UiRect> {
        let now = Key::of_state(state);
        const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
        const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
        const DIM: [f32; 3] = [0.65, 0.68, 0.74];
        let (min, panel, s, cells, (t_min, t_size)) = Self::layout(size);
        let px = (2.0 * s).round().max(1.0);
        let mut out = Vec::new();
        out.push(UiRect::srgb(min, panel, [0.04, 0.05, 0.07], 0.93));
        ui::outline(&mut out, min, panel, (2.0 * s).max(1.0), [1.0; 3], 0.14);
        let title = format!("Key sensor: reads {}", now.name());
        ui::text(&mut out, min + Vec2::new(PAD, 18.0) * s, &title, px, WHITE);
        let hit = self.hover(size);
        let hover = match hit {
            Some(Hit::Key(k)) => Some(k),
            _ => None,
        };
        let level = key_level(state);
        let spec = crate::settings::Spec {
            label: level_label(level),
            steps: LEVEL_STEPS as u8 + 1,
            at: level_step(state),
        };
        let lit = self.dragging || matches!(hit, Some(Hit::Level(_)));
        crate::settings::draw_slider(&mut out, t_min, t_size, s, &spec, lit, false);
        let big = (3.0 * s).round().max(1.0);
        for (k, at) in cells {
            let cell = Vec2::splat(CELL * s);
            let chosen = k == now;
            let lit = hover == Some(k);
            let a = if lit {
                0.24
            } else if chosen {
                0.18
            } else {
                0.07
            };
            out.push(UiRect::srgb(at, cell, [1.0; 3], a));
            if chosen {
                ui::outline(&mut out, at, cell, (2.0 * s).max(1.0), GOLD, 0.95);
            } else if lit {
                ui::outline(&mut out, at, cell, (2.0 * s).max(1.0), WHITE, 0.85);
            }
            // The key's glyph, as on the sensor's cap.
            let glyph = crate::mesh::key_glyph(k);
            let g = Vec2::new(glyph.width as f32, 7.0) * big;
            let o = (at + (cell - g) / 2.0).floor();
            for y in 0..7 {
                for x in 0..glyph.width {
                    if glyph.lit(x, y) {
                        let p = o + Vec2::new(x as f32, y as f32) * big;
                        out.push(UiRect::srgb(
                            p,
                            Vec2::splat(big),
                            if chosen { GOLD } else { WHITE },
                            1.0,
                        ));
                    }
                }
            }
        }
        let hint = HINT;
        let hint_at = Vec2::new(min.x + PAD * s, min.y + panel.y - (FOOT - 4.0) * s);
        ui::text(&mut out, hint_at, hint, px, DIM);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its text fits across its keys, and the slider's steps and levels
    /// agree.
    #[test]
    fn its_text_fits_and_levels_step() {
        // At the smallest scale, its text drawn at 1.
        let room = (COLS as f32 * (CELL + GAP) - GAP) * 0.75;
        for l in [-1.0, -0.55, 0.0, 1.0] {
            assert!(crate::ui::text_width(&level_label(l), 2.0) <= room);
        }
        assert!(crate::ui::text_width(HINT, 2.0) <= room);
        for k in Key::all() {
            let title = format!("Key sensor: reads {}", k.name());
            assert!(crate::ui::text_width(&title, 2.0) <= room, "{title}");
        }
        for step in 1..=LEVEL_STEPS as u8 + 1 {
            let state = superbrick_common::power::key_state(Key::A, step_level(step));
            assert_eq!(level_step(state), step);
        }
        assert_eq!(step_level(1), -1.0);
        assert_eq!(step_level(LEVEL_STEPS as u8 + 1), 1.0);
    }
}
