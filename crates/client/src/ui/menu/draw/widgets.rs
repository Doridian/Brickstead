//! Parts of screens that more than one can use: a box to check, and a field
//! of several lines.

use glam::Vec2;

use super::{Button, Hit, Page, Rect, blink, wrap};
use crate::ui;

impl Page {
    /// A box, checked or not, and what for: a click anywhere on its row
    /// presses `b`.
    pub(super) fn checkbox(&mut self, b: Button, label: &str, checked: bool) {
        let (rect, px) = (self.next_row(), self.px);
        let over = self.is_over(rect);
        let side = (self.line * 1.2).round();
        let square = Rect {
            min: rect.min + Vec2::new(0.0, (rect.size.y - side) / 2.0),
            size: Vec2::splat(side),
        };
        self.fill(square, [0.03, 0.04, 0.07], 0.95);
        let edge = if over {
            [0.9, 0.92, 1.0]
        } else {
            [0.55, 0.6, 0.8]
        };
        ui::outline(&mut self.out, square.min, square.size, px / 2.0, edge, 1.0);
        if checked {
            let inner = Rect {
                min: square.min + px * 2.0,
                size: square.size - px * 4.0,
            };
            self.fill(inner, [0.5, 0.8, 1.0], 1.0);
        }
        let at = Vec2::new(
            rect.min.x + side + px * 4.0,
            rect.min.y + (rect.size.y - self.line) / 2.0,
        );
        self.text(at, label, [1.0; 3]);
        self.hits.push((rect, Hit::Button(b)));
        self.y += self.row_h + self.gap;
    }

    /// The `k`th field, `rows` lines high and typed into at its end, which
    /// is what shows of more than that. What's `left` stands at its right.
    pub(super) fn area(&mut self, k: usize, label: &str, value: &str, rows: usize, left: &str) {
        let px = self.px;
        self.text(Vec2::new(self.left, self.y), label, [0.8; 3]);
        let at = self.left + self.width - ui::text_width(left, px);
        self.text(Vec2::new(at, self.y), left, [1.0, 0.75, 0.5]);
        self.y += self.line + px;
        let rect = Rect {
            min: Vec2::new(self.left, self.y),
            size: Vec2::new(self.width, rows as f32 * self.line + px * 6.0),
        };
        self.fill(rect, [0.03, 0.04, 0.07], 0.95);
        ui::outline(
            &mut self.out,
            rect.min,
            rect.size,
            px / 2.0,
            [0.9, 0.92, 1.0],
            1.0,
        );
        // (With room for the caret after a full line.)
        let across = ((self.width - px * 6.0) / (ui::CELL.x * px)) as usize;
        let mut lines = Vec::new();
        for part in value.split('\n') {
            let wrapped = wrap(part, across.saturating_sub(1));
            if wrapped.is_empty() {
                lines.push(String::new());
            }
            lines.extend(wrapped);
        }
        if blink()
            && let Some(last) = lines.last_mut()
        {
            last.push('_');
        }
        let from = lines.len().saturating_sub(rows);
        for (i, l) in lines[from..].iter().enumerate() {
            let at = rect.min + px * 3.0 + Vec2::Y * (i as f32 * self.line);
            self.text(at, l, [1.0; 3]);
        }
        self.hits.push((rect, Hit::Field(k)));
        self.y += rect.size.y + self.gap;
    }
}
