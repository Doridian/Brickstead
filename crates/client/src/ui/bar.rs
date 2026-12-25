//! A bar over the world for whatever's being done there with keys of its own
//! (setting down a plan, marking a box): what it is, how it's getting on, and
//! what can be done, by key or, for fingers, by buttons.

use glam::Vec2;

use crate::input::bindings::Act;
use crate::ui::inventory::Rect;
use crate::ui::{self, UiRect};

pub const PLAIN: [f32; 3] = [0.8, 0.83, 0.88];
pub const BAD: [f32; 3] = [1.0, 0.5, 0.42];
pub const GOOD: [f32; 3] = [0.55, 0.9, 0.55];
const TITLE: [f32; 3] = [1.0, 0.82, 0.35];

/// Something that can be done: which actions' keys do it, what the keys are
/// called, and what it is.
pub struct Way {
    pub acts: Vec<Act>,
    pub keys: String,
    pub label: &'static str,
}

#[derive(Default)]
pub struct Bar {
    pub title: String,
    pub lines: Vec<(String, [f32; 3])>,
    /// How far along it is, 0 to 1.
    pub along: Option<f32>,
    pub ways: Vec<Way>,
}

/// What a finger presses for an action that shares its way with others.
fn short(act: Act) -> Option<&'static str> {
    Some(match act {
        Act::NudgeForward => "Away",
        Act::NudgeBack => "Near",
        Act::NudgeLeft => "Left",
        Act::NudgeRight => "Right",
        Act::NudgeUp => "Up",
        Act::NudgeDown => "Down",
        _ => return None,
    })
}

/// Pieces of so many pixels across in rows of at most `room`, `gap` apart.
fn rows(widths: &[f32], room: f32, gap: f32) -> Vec<std::ops::Range<usize>> {
    let (mut out, mut from, mut across) = (Vec::new(), 0, 0.0);
    for (k, w) in widths.iter().enumerate() {
        if k > from && across + gap + w > room {
            out.push(from..k);
            (from, across) = (k, 0.0);
        }
        across += w + if k > from { gap } else { 0.0 };
    }
    if from < widths.len() {
        out.push(from..widths.len());
    }
    out
}

impl Bar {
    /// Lay it out at the top of a window of `size`; for fingers below `under`,
    /// where the buttons along the top end. And what's to be pressed where.
    pub fn draw(&self, size: Vec2, under: Option<f32>) -> (Vec<UiRect>, Vec<(Rect, Act)>) {
        let px = ((size.min_element() + 330.0) / 360.0)
            .floor()
            .clamp(1.0, 3.0);
        let (line, pad) = (ui::CELL.y * px, 4.0 * px);
        let room = (size.x - 4.0 * pad).min(ui::CELL.x * px * 76.0);
        // What can be pressed or read, as wide as it's said in.
        let mut ways: Vec<(String, String, Option<Act>)> = Vec::new();
        for w in &self.ways {
            match (under, &w.acts[..]) {
                (None, _) => ways.push((w.keys.clone(), w.label.into(), None)),
                (Some(_), [act]) => ways.push((String::new(), w.label.into(), Some(*act))),
                (Some(_), acts) => ways.extend(acts.iter().map(|a| {
                    let label = short(*a).unwrap_or(w.label);
                    (String::new(), label.into(), Some(*a))
                })),
            }
        }
        let high = if under.is_some() {
            20.0 * px
        } else {
            line + px
        };
        let gap = if under.is_some() { 2.0 * px } else { 12.0 * px };
        let wide = |(key, label, act): &(String, String, Option<Act>)| {
            let text = |t: &str| ui::text_width(t, px);
            match act {
                Some(_) => text(label) + 8.0 * px,
                None => text(key) + 5.0 * px + text(label),
            }
        };
        let widths: Vec<f32> = ways.iter().map(wide).collect();
        let rows = rows(&widths, room, gap);
        let across = |r: &std::ops::Range<usize>| {
            widths[r.clone()].iter().sum::<f32>() + gap * (r.len() - 1) as f32
        };
        let fit = |t: &str| {
            let most = (room / (ui::CELL.x * px)) as usize;
            t.chars().take(most).collect::<String>()
        };
        let (title, lines) = (
            fit(&self.title),
            (self.lines.iter())
                .map(|(l, rgb)| (fit(l), *rgb))
                .collect::<Vec<_>>(),
        );
        let widest = (rows.iter().map(across))
            .chain(lines.iter().map(|l| ui::text_width(&l.0, px)))
            .fold(ui::text_width(&title, px), f32::max);
        let along = if self.along.is_some() { 5.0 * px } else { 0.0 };
        let tall = line * (1 + lines.len()) as f32
            + along
            + rows.len() as f32 * (high + px)
            + if rows.is_empty() { 0.0 } else { 2.0 * px };
        let panel = Rect {
            min: Vec2::new(
                ((size.x - widest) / 2.0 - pad).floor(),
                under.unwrap_or(0.0) + pad,
            ),
            size: Vec2::new(widest, tall) + 2.0 * pad,
        };
        let mut out = vec![UiRect::srgb(
            panel.min,
            panel.size,
            [0.04, 0.05, 0.07],
            0.72,
        )];
        let middle = panel.min.x + panel.size.x / 2.0;
        let mut y = panel.min.y + pad;
        for (text, rgb) in std::iter::once(&(title, TITLE)).chain(&lines) {
            let at = Vec2::new((middle - ui::text_width(text, px) / 2.0).floor(), y);
            ui::plain_text(&mut out, at, text, px, *rgb);
            y += line;
        }
        if let Some(along) = self.along {
            let at = Vec2::new(panel.min.x + pad, y + px);
            let all = Vec2::new(widest, 2.0 * px);
            out.push(UiRect::srgb(at, all, [1.0; 3], 0.15));
            let some = Vec2::new(widest * along.clamp(0.0, 1.0), 2.0 * px);
            out.push(UiRect::srgb(at, some, GOOD, 0.9));
            y += 5.0 * px;
        }
        y += 2.0 * px;
        let mut hits = Vec::new();
        for r in rows {
            let mut x = (middle - across(&r) / 2.0).floor();
            for k in r {
                let (key, label, act) = &ways[k];
                match act {
                    Some(act) => {
                        let rect = Rect {
                            min: Vec2::new(x, y),
                            size: Vec2::new(widths[k], high),
                        };
                        out.push(UiRect::srgb(rect.min, rect.size, [0.2, 0.24, 0.36], 0.9));
                        ui::outline(&mut out, rect.min, rect.size, 1.0, [0.6, 0.65, 0.8], 1.0);
                        let at = rect.min + Vec2::new(4.0 * px, (high - line) / 2.0);
                        ui::plain_text(&mut out, at.floor(), label, px, [1.0; 3]);
                        hits.push((rect, *act));
                    }
                    None => {
                        ui::plain_text(&mut out, Vec2::new(x, y), key, px, [1.0; 3]);
                        let at = Vec2::new(x + ui::text_width(key, px) + 5.0 * px, y);
                        ui::plain_text(&mut out, at, label, px, PLAIN);
                    }
                }
                x += widths[k] + gap;
            }
            y += high + px;
        }
        (out, hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> Bar {
        let nudge = vec![
            Act::NudgeForward,
            Act::NudgeBack,
            Act::NudgeLeft,
            Act::NudgeRight,
            Act::NudgeUp,
            Act::NudgeDown,
        ];
        let way = |acts, label| Way {
            acts,
            keys: "Right mouse".into(),
            label,
        };
        Bar {
            title: "A castle with a very long name ".repeat(4),
            lines: vec![("12 pieces have no room".into(), BAD)],
            along: Some(0.5),
            ways: vec![
                way(vec![Act::Place], "Set down"),
                way(vec![Act::Turn], "Turn"),
                way(nudge, "Nudge"),
                way(vec![Act::Break], "Put away"),
            ],
        }
    }

    #[test]
    fn it_stays_in_the_window_and_every_button_can_be_pressed() {
        for size in [
            [1280.0, 720.0],
            [600.0, 1298.0],
            [1298.0, 600.0],
            [844.0, 390.0],
        ] {
            let size = Vec2::from_array(size);
            for under in [None, Some(80.0)] {
                let (rects, hits) = bar().draw(size, under);
                for r in rects {
                    let [x, y, w, h] = r.rect;
                    assert!(x >= 0.0 && y >= under.unwrap_or(0.0), "{r:?}");
                    assert!(x + w <= size.x && y + h <= size.y, "{size}: {r:?}");
                }
                assert_eq!(hits.len(), if under.is_some() { 9 } else { 0 });
                for (k, (a, _)) in hits.iter().enumerate() {
                    for (b, _) in &hits[k + 1..] {
                        let apart = a.min.cmpge(b.min + b.size) | b.min.cmpge(a.min + a.size);
                        assert!(apart.any());
                    }
                }
            }
        }
    }
}
