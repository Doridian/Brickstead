//! The chapter on keys: a table of what each does, by group, and by it what
//! to do or what's wrong.

use std::ops::Range;

use glam::Vec2;

use super::print::{FAINT, GREY, INK, MARKER, PAPER, Print, WARN, WASH};
use super::{BETWEEN, Hit, Menu, Rect, room_of, wrap};
use crate::input::bindings::{self, Act, Bind};
use crate::ui::CELL;
use crate::ui::menu::keys::act as act_at;

/// Lines kept for what's said by the table, and how high those of the table
/// are, with a mouse and by touch.
const SAID: usize = 4;
const LINE: f32 = 13.0;
const LINE_TOUCH: f32 = 17.0;
const GROUP: f32 = 17.0;
const BOX: f32 = SAID as f32 * CELL.y + 7.0;

/// A row: a group's name, or an action by where it is among them.
#[derive(Clone, Copy)]
pub(super) enum Line {
    Group(&'static str),
    Key(usize, Act),
}

pub(super) fn lines() -> Vec<Line> {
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
        let asked = self.asking.of.and_then(act_at);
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

    fn line_high(&self, line: &Line) -> f32 {
        match line {
            Line::Group(_) => GROUP,
            Line::Key(..) if self.touch => LINE_TOUCH,
            Line::Key(..) => LINE,
        }
    }

    /// Which lines go on each page, `down` pixels of it.
    pub(super) fn key_pages(&self, px: f32, down: f32) -> Vec<Range<usize>> {
        let lines = lines();
        let mut out: Vec<Range<usize>> = Vec::new();
        let (mut from, mut used) = (0, 0.0);
        for (k, line) in lines.iter().enumerate() {
            let n = out.len();
            let said = if n.is_multiple_of(self.leaf.open) {
                BOX + BETWEEN
            } else {
                0.0
            };
            let room = room_of(n, down / px) - said;
            let high = self.line_high(line);
            // (A group's name isn't left alone at the foot of a page.)
            let with = match line {
                Line::Group(_) => high + LINE_TOUCH,
                Line::Key(..) => high,
            };
            if k > from && used + with > room {
                out.push(from..k);
                (from, used) = (k, 0.0);
            }
            used += high;
        }
        out.push(from..lines.len());
        out
    }

    /// Where the action picked is among the lines.
    pub(super) fn line_of_picked(&self) -> usize {
        let is_it = |l: &Line| matches!(l, Line::Key(k, _) if *k == self.field);
        lines().iter().position(is_it).unwrap_or(0)
    }

    /// The lines `which` of the table, and over them what's to be said if
    /// it's the first page open.
    pub(super) fn keys_page(&self, p: &mut Print, room: Rect, which: Range<usize>, first: bool) {
        let px = p.px;
        let mut y = room.min.y;
        if first {
            let (said, wrong) = self.said_of_keys();
            let size = Vec2::new(room.size.x, BOX * px);
            let r = Rect {
                min: room.min,
                size,
            };
            p.fill(r, if self.is_asking() { MARKER } else { WASH });
            p.outline(r, if wrong { WARN } else { INK });
            let across = (room.size.x / px - 10.0) / CELL.x;
            let mut said = wrap(&said, across as usize);
            said.truncate(SAID);
            let at = r.min + Vec2::new(5.0, 3.0) * px;
            p.paragraph(at, &said, if wrong { WARN } else { INK });
            y += (BOX + BETWEEN) * px;
        }
        for line in &lines()[which] {
            let r = Rect {
                min: Vec2::new(room.min.x, y),
                size: Vec2::new(room.size.x, self.line_high(line) * px),
            };
            match *line {
                Line::Group(name) => {
                    let at = r.min + Vec2::new(0.0, 4.0 * px);
                    p.text(at, name, p.accent);
                    let min = at + Vec2::new(0.0, 10.0 * px);
                    let size = Vec2::new(r.size.x, px);
                    p.fill(Rect { min, size }, p.accent);
                }
                Line::Key(k, act) => self.key_line(p, r, k, act),
            }
            y += r.size.y;
        }
    }

    fn key_line(&self, p: &mut Print, r: Rect, k: usize, act: Act) {
        let px = p.px;
        let asked = self.asking.of == Some(k);
        if asked || p.is_over(r) || self.field == k && !self.touch {
            p.fill(r, MARKER);
        }
        let keys = &self.options.keys;
        let clashing = (asked.then_some(self.asking.taken).flatten()).map(|b| b.shown());
        let y = r.min.y + ((r.size.y / px - CELL.y) / 2.0).floor() * px;
        let left = r.min.x + 2.0 * px;
        let name = p.width(act.label());
        let room = r.size.x - name - 24.0 * px;
        let has = shown(keys.of(act), (room / px / CELL.x) as usize);
        let more = |next: &str| match self.asking.more && !has.is_empty() {
            true => format!("{has}, {next}"),
            false => next.into(),
        };
        let (key, rgb) = match clashing {
            Some(taken) => (more(&format!("{taken}?")), WARN),
            _ if asked => (more("..."), INK),
            _ if has.is_empty() => ("no key".into(), WARN),
            // (Another colour for what's been changed.)
            _ if keys.is_first(act) => (has, INK),
            _ => (has, p.accent),
        };
        p.text(Vec2::new(left, y), act.label(), INK);
        // The key's cap, and dots from the one to the other.
        let wide = p.width(&key) + 7.0 * px;
        let cap = Rect {
            min: Vec2::new(r.min.x + r.size.x - wide - 2.0 * px, y),
            size: Vec2::new(wide, 11.0 * px),
        };
        let mut x = ((left + name) / px / 4.0).ceil() * 4.0 * px + 4.0 * px;
        while x < cap.min.x - 4.0 * px {
            let min = Vec2::new(x, y + 7.0 * px);
            let size = Vec2::splat(px);
            p.fill(Rect { min, size }, GREY);
            x += 4.0 * px;
        }
        p.fill(cap, PAPER);
        p.outline(cap, if rgb == INK { FAINT } else { rgb });
        p.text(cap.min + Vec2::new(4.0 * px, 0.0), &key, rgb);
        p.hits.push((r, Hit::Key(k)));
    }
}
