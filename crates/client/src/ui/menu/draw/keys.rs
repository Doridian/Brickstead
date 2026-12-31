//! The list of keys, by group, and over it what to do or what's wrong.

use glam::Vec2;

use super::{Button, HEADING, Hit, Menu, Page, Rect};
use crate::input::bindings::{self, Act, Bind};
use crate::ui;

const PLAIN: [f32; 3] = [0.8, 0.85, 0.9];
const WARM: [f32; 3] = [1.0, 0.6, 0.45];

/// Lines kept for what's said over the list.
const SAID: usize = 3;
/// Rows it shows at least: with less room it's all drawn smaller.
const FEWEST: usize = 7;

/// A row: a group's name, or an action by where it is among them.
#[derive(Clone, Copy)]
enum Line {
    Group(&'static str),
    Key(usize, Act),
}

fn lines() -> Vec<Line> {
    let mut out = Vec::new();
    let mut last = "";
    for (k, (group, act)) in bindings::all().enumerate() {
        if group != last {
            out.push(Line::Group(group));
            last = group;
        }
        out.push(Line::Key(k, act));
    }
    out
}

/// "Use", "Use and Chat", "Use, Chat and 2 more".
fn listed(acts: &[Act]) -> String {
    match acts {
        [] => String::new(),
        [a] => a.label().into(),
        [a, b] => format!("{} and {}", a.label(), b.label()),
        [a, b, rest @ ..] => format!("{}, {} and {} more", a.label(), b.label(), rest.len()),
    }
}

/// "T, Enter", or "T +1" if that's more than `most` letters.
fn shown(binds: &[Bind], most: usize) -> String {
    let all: Vec<String> = binds.iter().map(|b| b.shown()).collect();
    for n in (1..=all.len()).rev() {
        let mut said = all[..n].join(", ");
        if n < all.len() {
            said += &format!(" +{}", all.len() - n);
        }
        if n == 1 || said.chars().count() <= most {
            return said;
        }
    }
    String::new()
}

impl Menu {
    /// What there is to say over the list, and whether something's wrong.
    fn said_of_keys(&self) -> (String, bool) {
        let keys = &self.options.keys;
        let asked = self.asking.of.and_then(super::super::keys::act);
        if let Some(act) = asked {
            let what = act.label();
            if let Some(bind) = self.asking.taken {
                let others = listed(&keys.clashes(act, bind));
                let key = bind.shown();
                let said = format!(
                    "{key} is for {others}. Press it again to have it for {what}, or another."
                );
                return (said, true);
            }
            if self.asking.unknown {
                return ("That key can't be used: press another.".into(), true);
            }
            if self.asking.is_lost {
                let said = format!("{what} has no key now. Press one for it. Escape: go without.");
                return (said, true);
            }
            let said = match self.asking.more {
                true => format!(
                    "Press one more key for {what}, or one it has to take that away. Escape: \
                     leave it as it is."
                ),
                false => {
                    format!("Press a key for {what}, or click its row. Escape: leave it as it is.")
                }
            };
            return (said, false);
        }
        let without: Vec<Act> = keys.without().collect();
        if !without.is_empty() {
            return (format!("Without a key: {}.", listed(&without)), true);
        }
        let said = "Pick one, then press its new key. Add key gives it one more. Escape is always the \
                    way to the menu.";
        (said.into(), false)
    }

    pub(super) fn keys_page(&mut self, page: &mut Page) {
        page.start(0.04);
        page.title("Keys", 2.0);
        let (said, wrong) = self.said_of_keys();
        let top = page.y;
        // (Dark, as the sky behind it may be bright; and no wider than the
        // window.)
        let side = (page.px * 2.0).min(page.left);
        let back = Rect {
            min: Vec2::new(page.left - side, top - page.px * 2.0),
            size: Vec2::new(
                page.width + side * 2.0,
                SAID as f32 * (page.line + page.px) + page.px * 3.0,
            ),
        };
        page.fill(back, [0.05, 0.06, 0.1], 0.6);
        page.paragraph(&said, if wrong { WARM } else { PLAIN });
        page.y = top + SAID as f32 * (page.line + page.px) + page.gap;

        let lines = lines();
        let row_h = page.line * 1.5;
        let foot = page.gap + page.line + page.gap + page.row_h + page.gap;
        let room = ((page.size.y - page.y - foot) / row_h).floor().max(0.0) as usize;
        let shown = room.clamp(FEWEST, lines.len());
        if std::mem::take(&mut self.asking.reveal) {
            let is_it = |l: &Line| matches!(l, Line::Key(k, _) if *k == self.field);
            let at = lines.iter().position(is_it).unwrap_or(0);
            // (With its group's name, if that's just over it.)
            let from = if at == 1 { 0 } else { at };
            self.scroll = self.scroll.clamp((at + 1).saturating_sub(shown), from);
        }
        self.scroll = self.scroll.min(lines.len() - shown);
        let whole = Rect {
            min: Vec2::new(page.left, page.y),
            size: Vec2::new(page.width, shown as f32 * row_h),
        };
        page.fill(whole, [0.05, 0.06, 0.1], 0.85);
        for line in &lines[self.scroll..self.scroll + shown] {
            let rect = Rect {
                min: Vec2::new(page.left, page.y),
                size: Vec2::new(page.width, row_h),
            };
            match *line {
                Line::Group(name) => {
                    page.fill(rect, [0.12, 0.15, 0.24], 0.9);
                    page.centred_in(rect, name);
                }
                Line::Key(k, act) => self.key_row(page, rect, k, act),
            }
            page.y += row_h;
        }
        page.y += page.gap;
        let (first, last) = (self.scroll + 1, self.scroll + shown);
        if shown < lines.len() {
            let more = format!("{first}-{last} of {} (scroll for more)", lines.len());
            page.centred(&more, 1.0, [0.8; 3]);
        }
        page.y += page.line + page.gap;
        let picked = super::super::keys::act(self.field);
        let changed = picked.is_some_and(|a| !self.options.keys.is_first(a));
        page.row(
            self,
            &[
                (Button::Back, true),
                (Button::AddKey, picked.is_some()),
                (Button::Reset, changed),
                (Button::Defaults, true),
            ],
        );
    }

    fn key_row(&self, page: &mut Page, rect: Rect, k: usize, act: Act) {
        let asked = self.asking.of == Some(k);
        if asked {
            page.fill(rect, [0.3, 0.4, 0.65], 0.95);
        } else if self.field == k || page.is_over(rect) {
            page.fill(rect, [0.18, 0.2, 0.32], 0.9);
        }
        let keys = &self.options.keys;
        let clashing = (asked.then_some(self.asking.taken).flatten()).map(|b| b.shown());
        let side = page.px * 4.0;
        let room = rect.size.x - 3.0 * side - ui::text_width(act.label(), page.px);
        let has = shown(keys.of(act), (room / ui::text_width(" ", page.px)) as usize);
        let more = |next: &str| match self.asking.more && !has.is_empty() {
            true => format!("{has}, {next}"),
            false => next.into(),
        };
        let (key, colour) = match clashing {
            Some(taken) => (more(&format!("{taken}?")), WARM),
            _ if asked => (more("..."), [1.0; 3]),
            _ if has.is_empty() => ("no key".into(), WARM),
            // (Another colour for what's been changed.)
            _ if keys.is_first(act) => (has, HEADING),
            _ => (has, [0.55, 0.9, 1.0]),
        };
        let y = rect.min.y + (rect.size.y - page.line) / 2.0;
        page.text(Vec2::new(rect.min.x + side, y), act.label(), [1.0; 3]);
        let left = rect.min.x + rect.size.x - side - ui::text_width(&key, page.px);
        page.text(Vec2::new(left, y), &key, colour);
        page.hits.push((rect, Hit::Key(k)));
    }
}

impl Page {
    /// `text` in the middle of `rect`.
    fn centred_in(&mut self, rect: Rect, text: &str) {
        let room = rect.size - Vec2::new(ui::text_width(text, self.px), self.line);
        self.text(rect.min + room / 2.0, text, HEADING);
    }
}
