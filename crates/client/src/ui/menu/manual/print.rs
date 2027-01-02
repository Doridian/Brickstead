//! Ink on paper: what the booklet's pages are printed with. All of it is
//! flat rectangles on the font's grid, without the shadows that letters have
//! over the world.

use glam::Vec2;

use crate::ui::inventory::Rect;
use crate::ui::menu::bricks::Standing;
use crate::ui::menu::{Button, Hit};
use crate::ui::{self, CELL, UiRect};

pub(super) type Rgb = [f32; 3];

pub(super) const PAPER: Rgb = [0.955, 0.935, 0.88];
pub(super) const INK: Rgb = [0.1, 0.12, 0.17];
/// Smaller print.
pub(super) const GREY: Rgb = [0.33, 0.34, 0.37];
/// Lines, and what can't be used just now.
pub(super) const FAINT: Rgb = [0.76, 0.73, 0.66];
/// What's wrong.
pub(super) const WARN: Rgb = [0.68, 0.1, 0.07];
/// The pale ground of pictures, and a marker's stroke.
pub(super) const WASH: Rgb = [0.86, 0.9, 0.9];
pub(super) const MARKER: Rgb = [1.0, 0.86, 0.36];

pub(in crate::ui::menu) struct Print {
    pub(in crate::ui::menu) out: Vec<UiRect>,
    /// Over the bricks: the page that turns.
    pub(in crate::ui::menu) over: Vec<UiRect>,
    pub(in crate::ui::menu) hits: Vec<(Rect, Hit)>,
    pub(in crate::ui::menu) stands: Vec<Standing>,
    /// Screen pixels to a font pixel.
    pub(super) px: f32,
    pub(super) hover: Option<Vec2>,
    /// The chapter's colour.
    pub(super) accent: Rgb,
}

impl Print {
    pub(super) fn fill(&mut self, r: Rect, rgb: Rgb) {
        self.shade(r, rgb, 1.0);
    }

    pub(super) fn shade(&mut self, r: Rect, rgb: Rgb, a: f32) {
        self.out.push(UiRect::srgb(r.min, r.size, rgb, a));
    }

    pub(super) fn outline(&mut self, r: Rect, rgb: Rgb) {
        ui::outline(&mut self.out, r.min, r.size, self.px, rgb, 1.0);
    }

    pub(super) fn text(&mut self, at: Vec2, text: &str, rgb: Rgb) {
        self.sized(at, text, 1.0, rgb);
    }

    pub(super) fn sized(&mut self, at: Vec2, text: &str, scale: f32, rgb: Rgb) {
        ui::plain_text(&mut self.out, at, text, self.px * scale, rgb);
    }

    pub(super) fn width(&self, text: &str) -> f32 {
        ui::text_width(text, self.px) - self.px
    }

    /// `text` in the middle of `r`.
    pub(super) fn centred(&mut self, r: Rect, text: &str, rgb: Rgb) {
        let px = self.px;
        let room = r.size - Vec2::new(self.width(text), CELL.y * px);
        let at = r.min + (room / 2.0 / px).round() * px;
        self.text(at, text, rgb);
    }

    pub(super) fn is_over(&self, r: Rect) -> bool {
        self.hover.is_some_and(|c| r.contains(c))
    }

    /// A word in a box, filled with ink if it's `on`.
    pub(super) fn boxed(&mut self, r: Rect, text: &str, on: bool) {
        let hot = self.is_over(r);
        if on {
            self.fill(r, self.accent);
            self.centred(r, text, PAPER);
        } else {
            if hot {
                self.fill(r, MARKER);
            }
            self.centred(r, text, INK);
        }
    }

    /// Button `b` from `at` on: a box of ink with a word in it. How wide it
    /// is.
    pub(super) fn button(&mut self, at: Vec2, high: f32, b: Button, text: &str, on: bool) -> f32 {
        let size = Vec2::new(self.button_width(text), high);
        let r = Rect { min: at, size };
        if on {
            self.boxed(r, text, false);
            self.hits.push((r, Hit::Button(b)));
        } else {
            self.centred(r, text, FAINT);
        }
        self.outline(r, if on { INK } else { FAINT });
        size.x
    }

    pub(super) fn button_width(&self, text: &str) -> f32 {
        self.width(text) + 12.0 * self.px
    }

    /// So many of something, as it's written by a part ("2x"), over
    /// the bricks.
    pub(super) fn count(&mut self, r: Rect, text: &str) {
        let px = self.px;
        let at = r.min + Vec2::new(r.size.x - self.width(text) - 2.0 * px, px);
        ui::plain_text(&mut self.over, at, text, px, INK);
    }

    /// A pixel of ink at `at`, on the font's grid.
    fn dot(&mut self, at: Vec2) {
        let (px, size) = (self.px, Vec2::splat(self.px));
        let min = (at / px).floor() * px;
        self.fill(Rect { min, size }, INK);
    }

    /// Dots from `at` on, `long` font pixels of them.
    fn line(&mut self, at: Vec2, way: Vec2, long: f32) {
        let steps = (long * way.abs().max_element()).round().max(1.0);
        for k in 0..steps as usize {
            self.dot(at + way * (k as f32 * long / steps) * self.px);
        }
    }

    pub(super) fn arrow(&mut self, at: Vec2, way: Vec2, long: f32) {
        let side = way.perp();
        for shift in [0.0, 1.0] {
            self.line(at + side * shift * self.px, way, long);
        }
        let tip = at + way * (long - 1.0) * self.px;
        for k in 1..5 {
            let back = tip - way * k as f32 * self.px;
            for n in -k..=k + 1 {
                self.dot(back + side * n as f32 * self.px);
            }
        }
    }

    pub(super) fn cross(&mut self, at: Vec2, half: f32) {
        let (a, b) = (Vec2::new(1.0, 1.0), Vec2::new(1.0, -1.0));
        for way in [a, b] {
            for shift in [Vec2::ZERO, Vec2::X] {
                self.line(at + (shift - way * half) * self.px, way, half * 2.0 + 1.0);
            }
        }
    }

    /// Part of a ring open to the left, `half` high either way: sound.
    pub(super) fn arc(&mut self, at: Vec2, half: f32) {
        let n = half as i32;
        for y in -n..=n {
            let t = y as f32 / (half + 1.0);
            let x = ((1.0 - t * t).max(0.0).sqrt() - 1.0) * half * 0.5;
            for thick in [0.0, 1.0] {
                self.dot(at + Vec2::new(x.round() + thick, y as f32) * self.px);
            }
        }
    }

    /// What's in view from `at`, looking down the page: `wide` to each side
    /// for each down.
    pub(super) fn cone(&mut self, at: Vec2, wide: f32, long: f32) {
        for side in [-1.0, 1.0] {
            let reach = Vec2::new((side * wide * long).clamp(-26.0, 26.0), long);
            let n = reach.abs().max_element().round().max(1.0);
            for k in 0..n as usize {
                self.dot(at + reach * (k as f32 / n) * self.px);
                self.dot(at + (reach * (k as f32 / n) + Vec2::Y) * self.px);
            }
        }
    }

    /// Light going out from `at`, more of it the more there is.
    pub(super) fn rays(&mut self, at: Vec2, much: u16) {
        let diagonal = Vec2::new(0.71, 0.71);
        let ways = [
            Vec2::X,
            Vec2::NEG_X,
            Vec2::NEG_Y,
            diagonal * Vec2::new(1.0, -1.0),
            diagonal * Vec2::new(-1.0, -1.0),
            diagonal,
            diagonal * Vec2::new(-1.0, 1.0),
        ];
        let long = 2.0 + 2.0 * much as f32;
        for way in ways {
            self.line(at + way * 14.0 * self.px, way, long);
        }
    }

    /// Lines of `text`, `most` characters in each at the most. How far down
    /// that goes.
    pub(super) fn paragraph(&mut self, at: Vec2, lines: &[String], rgb: Rgb) -> f32 {
        let line = CELL.y * self.px;
        for (k, l) in lines.iter().enumerate() {
            self.text(at + Vec2::new(0.0, k as f32 * line), l, rgb);
        }
        lines.len() as f32 * line
    }
}
