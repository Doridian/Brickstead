//! The inventory as laid out, drawn: all but the shapes' icons.

use brickstead_common::colour::{self, COLOURS};
use brickstead_common::craft::ready;
use brickstead_common::shape::{Colour, ShapeId, ShapeRegistry};
use glam::Vec2;

use super::layout::{Layout, PAD};
use super::{CATEGORIES, Carried, Rect, Target, display_name};
use crate::ui::{self, UiRect};

impl Layout {
    /// Everything but the icons, as rectangles: the panel, its headings,
    /// cells (the hovered one lit, the selected shape and colour marked),
    /// swatches, and the name of what's pointed at. `key` shuts it.
    pub fn draw(
        &self,
        reg: &ShapeRegistry,
        hover: Option<Target>,
        selected: (ShapeId, u16),
        slot: usize,
        carried: Option<Carried>,
        key: &str,
    ) -> Vec<UiRect> {
        const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
        const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
        const DIM: [f32; 3] = [0.65, 0.68, 0.74];
        let mut out = Vec::new();
        let s = self.scale;
        let px = self.font_px();
        let line = |rect: Rect, w: f32, rgb, a, out: &mut Vec<UiRect>| {
            ui::outline(out, rect.min, rect.size, (w * s).max(1.0), rgb, a)
        };

        // The panel: dark, and hardly see-through, as what's behind
        // it makes the icons hard to tell; with a faint rim.
        let p = self.panel;
        out.push(UiRect::srgb(p.min, p.size, [0.04, 0.05, 0.07], 0.985));
        line(p, 2.0, [1.0, 1.0, 1.0], 0.14, &mut out);

        let title = match carried {
            Some(c) => format!("Your bag, {}% full", c.full),
            None => "Creative inventory".into(),
        };
        ui::text(&mut out, self.title, &title, px, WHITE);
        let hint = match self.touch {
            true => "Tap here to close".into(),
            false => format!("{key} or Esc to close"),
        };
        let hint_at = Vec2::new(
            p.min.x + p.size.x - PAD * s - ui::text_width(&hint, px),
            self.title.y,
        );
        // (On a narrow one there's no room for both.)
        if hint_at.x > self.title.x + ui::text_width(&title, px) {
            ui::text(&mut out, hint_at, &hint, px, DIM);
        }
        for &(at, name) in &self.headings {
            ui::text(&mut out, at, name, px, GOLD);
        }
        ui::text(&mut out, self.palette_heading, "Colours", px, GOLD);
        // How far down it is, if there's more than is seen.
        if self.longest > 0.0 {
            let w = self.window;
            let part = w.size.y / (w.size.y + self.longest);
            let at = (w.size.y * (1.0 - part)) * self.scroll / self.longest;
            let min = Vec2::new(w.min.x + w.size.x - 9.0 * s, w.min.y);
            let wide = 5.0 * s;
            out.push(UiRect::srgb(min, Vec2::new(wide, w.size.y), [1.0; 3], 0.06));
            let (bar, tall) = (min + Vec2::Y * at, w.size.y * part);
            out.push(UiRect::srgb(bar, Vec2::new(wide, tall), DIM, 0.8));
        }

        for cell in &self.cells {
            let r = cell.rect;
            let hovered = hover == Some(cell.target);
            match cell.target {
                Target::Shape(_) | Target::Ready(_) => {
                    let chosen = cell.target == Target::Shape(selected.0);
                    let a = if hovered {
                        0.22
                    } else if chosen {
                        0.14
                    } else {
                        0.06
                    };
                    out.push(UiRect::srgb(r.min, r.size, [1.0; 3], a));
                    if hovered {
                        line(r, 2.0, GOLD, 0.95, &mut out);
                    } else if chosen {
                        line(r, 2.0, WHITE, 0.85, &mut out);
                    }
                }
                Target::Category(k) => {
                    let chosen = k == self.shown;
                    if chosen || hovered {
                        let a = if chosen { 0.16 } else { 0.08 };
                        out.push(UiRect::srgb(r.min, r.size, [1.0; 3], a));
                    }
                    if chosen {
                        let edge = Vec2::new((3.0 * s).max(2.0), r.size.y);
                        out.push(UiRect::srgb(r.min, edge, GOLD, 1.0));
                    }
                    let at = Vec2::new(
                        self.picture_of(r).x + r.size.y / 2.0 + 4.0 * s,
                        r.centre().y - ui::CELL.y * px / 2.0,
                    );
                    let rgb = if chosen { GOLD } else { WHITE };
                    ui::text(&mut out, at.floor(), CATEGORIES[k], px, rgb);
                }
                Target::Colour(c) => {
                    let def = &COLOURS[c as usize];
                    let rgb = def.rgb.map(|v| v as f32 / 255.0);
                    if colour::is_clear(Colour(c)) {
                        // See-through: over a checker, half covering it.
                        let half = r.size / 2.0;
                        for (i, shade) in [0.8, 0.35, 0.35, 0.8].into_iter().enumerate() {
                            let at = r.min + half * Vec2::new((i % 2) as f32, (i / 2) as f32);
                            out.push(UiRect::srgb(at, half, [shade; 3], 1.0));
                        }
                        out.push(UiRect::srgb(r.min, r.size, rgb, 0.6));
                    } else {
                        out.push(UiRect::srgb(r.min, r.size, rgb, 1.0));
                    }
                    let n = carried.map_or(0, |b| (b.of)(c));
                    if n > 0 {
                        let label = ui::hearts::short(n);
                        let wide = Vec2::new(ui::text_width(&label, 1.0), 10.0);
                        let at = (r.centre() - wide / 2.0).floor();
                        ui::text(&mut out, at, &label, 1.0, WHITE);
                    }
                    if hovered {
                        line(r, 3.0, GOLD, 1.0, &mut out);
                    } else if c == selected.1 {
                        line(r, 3.0, WHITE, 1.0, &mut out);
                        let inner = Rect {
                            min: r.min + 3.0 * s,
                            size: r.size - 6.0 * s,
                        };
                        line(inner, 1.0, [0.0; 3], 0.8, &mut out);
                    } else {
                        line(r, 1.0, [0.0; 3], 0.5, &mut out);
                    }
                }
            }
        }

        // What's pointed at, else what's selected.
        let colour_name = |c: u16| display_name(COLOURS[c as usize].name);
        let shape_name = |id| reg.get(id).map_or(String::new(), |s| display_name(&s.name));
        let (text, rgb) = match hover {
            Some(Target::Shape(id)) if reg.by_name("lamp_hood") == Some(id) => {
                let how = "on a motor, it turns the beam of the lamp in it";
                (format!("{}: {how}", shape_name(id)), WHITE)
            }
            Some(Target::Shape(id)) => (shape_name(id), WHITE),
            Some(Target::Colour(c)) if c == colour::LAMP.0 => {
                let how = "with bricks on all sides but one, it throws a beam";
                (format!("{}: {how}", colour_name(c)), WHITE)
            }
            Some(Target::Colour(c)) => (colour_name(c), WHITE),
            Some(Target::Ready(k)) => (
                format!("a {}, ready to go: sets one down", ready::NAMES[k]),
                WHITE,
            ),
            None | Some(Target::Category(_)) => (
                format!(
                    "slot {}: {} in {}",
                    slot + 1,
                    shape_name(selected.0),
                    colour_name(selected.1)
                ),
                DIM,
            ),
        };
        if let Some(c) = carried {
            let shape = match hover {
                Some(Target::Shape(id)) => id,
                _ => selected.0,
            };
            // (Of what's pointed at in the colours, just how much there is.)
            let what = match hover {
                Some(Target::Colour(c2)) => format!("{} in it", (c.of)(c2)),
                _ => (c.told)(shape),
            };
            // Smaller if there's much to say.
            let wide = |px| ui::text_width(&text, px) + 3.0 * px * 6.0;
            let room = p.size.x - 2.0 * PAD * s;
            let fits = |px: &f32| wide(*px) + ui::text_width(&what, *px) <= room;
            let px = [px, px - 1.0]
                .into_iter()
                .find(fits)
                .unwrap_or(1.0)
                .max(1.0);
            ui::text(&mut out, self.footer, &text, px, rgb);
            ui::text(&mut out, self.footer + Vec2::X * wide(px), &what, px, DIM);
        } else {
            ui::text(&mut out, self.footer, &text, px, rgb);
        }
        out
    }
}
