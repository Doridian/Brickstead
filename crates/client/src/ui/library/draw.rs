//! How the library looks: laid out anew each frame for the window as it is,
//! side by side or, where it's narrow, one after the other.

use std::sync::Arc;

use glam::Vec2;
use superbrick_common::colour::COLOURS;
use superbrick_common::lattice::{UNITS_PER_BRICK, UNITS_PER_STUD};
use superbrick_common::plan::Plan;
use superbrick_common::shape::{ShapeId, ShapeRegistry};
use superbrick_common::survival::bag::Bag;

use super::{Asking, Form, Hit, Press, Shelf, Tab, Typing};
use crate::plans::pictures::Which;
use crate::plans::{Entry, Library, Source};
use crate::renderer::PlanPicture;
use crate::ui::inventory::{Rect, display_name};
use crate::ui::{self, UiRect};

const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
const DIM: [f32; 3] = [0.65, 0.68, 0.74];
const LACKS: [f32; 3] = [1.0, 0.5, 0.42];
const HAS: [f32; 3] = [0.55, 0.9, 0.55];
const AMBER: [f32; 3] = [1.0, 0.72, 0.4];

/// A frame of it: the rectangles, the pictures over them, and which plans
/// they're of, for them to be made.
#[derive(Default)]
pub struct Drawn {
    pub rects: Vec<UiRect>,
    pub pictures: Vec<PlanPicture>,
    pub looked_at: Vec<(Which, Arc<Plan>)>,
}

/// What's being laid out.
struct Sheet {
    out: Drawn,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Vec2>,
    /// A font pixel; a line's height, and a button's.
    px: f32,
    line: f32,
    high: f32,
}

/// `n` with a comma at every thousand.
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// So many pieces, in words.
pub fn pieces_of(n: usize) -> String {
    format!("{} piece{}", count(n), if n == 1 { "" } else { "s" })
}

/// How big a plan is, in words, and in fewer.
fn size(e: &Entry) -> [String; 2] {
    let stud = UNITS_PER_STUD as i64;
    let [x, z] = [e.size.x, e.size.z].map(|v| (v + stud - 1) / stud);
    let high = e.size.y as f64 / UNITS_PER_BRICK as f64;
    let high = (high * 3.0).ceil() / 3.0;
    let high = if high.fract() == 0.0 {
        format!("{high:.0}")
    } else {
        format!("{high:.1}")
    };
    let s = |n: &str| if n == "1" { "" } else { "s" };
    [
        format!("{x} x {z} studs, {high} brick{} high", s(&high)),
        format!("{x} x {z}, {high} high"),
    ]
}

fn first(label: &str) -> &str {
    label.split(' ').next().unwrap_or(label)
}

impl Sheet {
    fn fill(&mut self, r: Rect, rgb: [f32; 3], a: f32) {
        self.out.rects.push(UiRect::srgb(r.min, r.size, rgb, a));
    }

    fn edge(&mut self, r: Rect, w: f32, rgb: [f32; 3], a: f32) {
        ui::outline(&mut self.out.rects, r.min, r.size, w, rgb, a);
    }

    fn text(&mut self, at: Vec2, text: &str, rgb: [f32; 3]) {
        ui::plain_text(&mut self.out.rects, at.floor(), text, self.px, rgb);
    }

    /// As much of `text` as goes in `width`.
    fn cut(&self, text: &str, width: f32) -> String {
        let room = (width / (ui::CELL.x * self.px)) as usize;
        if text.chars().count() <= room {
            return text.into();
        }
        let some: String = text.chars().take(room.saturating_sub(2)).collect();
        format!("{}..", some.trim_end())
    }

    fn is_over(&self, r: Rect) -> bool {
        self.hover.is_some_and(|c| r.contains(c))
    }

    fn button(&mut self, r: Rect, press: Press, label: &str, how: Look) {
        let over = self.is_over(r) && how != Look::Off;
        let (fill, edge) = match (how, over) {
            (Look::Off, _) => ([0.14, 0.14, 0.16], [0.26, 0.26, 0.28]),
            (Look::Main, false) => ([0.2, 0.42, 0.24], [0.5, 0.8, 0.55]),
            (Look::Main, true) => ([0.28, 0.58, 0.33], [0.85, 1.0, 0.85]),
            (Look::Bad, false) => ([0.45, 0.18, 0.16], [0.85, 0.5, 0.45]),
            (Look::Bad, true) => ([0.62, 0.24, 0.2], [1.0, 0.8, 0.75]),
            (Look::Plain, false) => ([0.2, 0.24, 0.36], [0.45, 0.5, 0.68]),
            (Look::Plain, true) => ([0.32, 0.4, 0.62], [0.9, 0.92, 1.0]),
        };
        self.fill(r, fill, 0.95);
        self.edge(r, (self.px / 2.0).max(1.0), edge, 1.0);
        let label = self.cut(label, r.size.x - self.px);
        let room = r.size - Vec2::new(ui::text_width(&label, self.px), self.line);
        let rgb = if how == Look::Off { [0.5; 3] } else { WHITE };
        self.text(r.min + room / 2.0, &label, rgb);
        if how != Look::Off {
            self.hits.push((r, Hit::Press(press)));
        }
    }

    /// Buttons side by side across `r`.
    fn row(&mut self, r: Rect, buttons: &[(Press, &str, Look)]) {
        let gap = 2.0 * self.px;
        let n = buttons.len() as f32;
        let room = r.size.x - gap * (n - 1.0);
        // (Each as wide as what it says asks for: all of it, or if there's no
        // room for that, its first word.)
        let wants = |label: &str| label.chars().count() as f32 + 1.5;
        let sum = |short: bool| -> f32 {
            let labels = buttons.iter().map(|b| if short { first(b.1) } else { b.1 });
            labels.map(wants).sum()
        };
        let short = sum(false) * ui::CELL.x * self.px > room;
        let all = sum(short);
        let mut left = r.min.x;
        for &(press, label, how) in buttons {
            let label = if short { first(label) } else { label };
            let w = (room * wants(label) / all).floor();
            let rect = Rect {
                min: Vec2::new(left, r.min.y),
                size: Vec2::new(w, r.size.y),
            };
            self.button(rect, press, label, how);
            left += w + gap;
        }
    }

    /// A field with `value` in it, or `hint` if that's nothing.
    fn field(&mut self, r: Rect, hit: Hit, value: &str, hint: &str, typing: Option<bool>) {
        self.fill(r, [0.02, 0.03, 0.05], 0.95);
        let edge = if typing.is_some() {
            [0.9, 0.92, 1.0]
        } else {
            [0.35, 0.38, 0.5]
        };
        self.edge(r, (self.px / 2.0).max(1.0), edge, 1.0);
        let at = r.min + Vec2::new(3.0 * self.px, (r.size.y - self.line) / 2.0);
        let room = ((r.size.x - 6.0 * self.px) / (ui::CELL.x * self.px)) as usize;
        if value.is_empty() && typing.is_none() {
            let hint = self.cut(hint, r.size.x - 6.0 * self.px);
            self.text(at, &hint, DIM);
        } else {
            // The end of what's long, where it's typed.
            let skip = value.chars().count().saturating_sub(room.saturating_sub(1));
            let mut shown: String = value.chars().skip(skip).collect();
            if typing == Some(true) {
                let over = Rect {
                    min: at - self.px,
                    size: Vec2::new(ui::text_width(&shown, self.px), self.line) + self.px,
                };
                self.fill(over, [0.2, 0.32, 0.6], 1.0);
            }
            if typing.is_some() {
                shown.push('_');
            }
            self.text(at, &shown, WHITE);
        }
        self.hits.push((r, hit));
    }
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    /// What one's most likely to want.
    Main,
    Bad,
    /// It can't be pressed.
    Off,
}

/// A line of a list: the colour beside it, what it says at its left and its
/// right, and in which colour.
struct Line {
    swatch: Option<u16>,
    left: String,
    right: String,
    rgb: [f32; 3],
}

impl Shelf {
    /// Lay it out for a window of `size`, with the `bag` things are built from,
    /// if they are.
    pub fn draw(
        &mut self,
        reg: &ShapeRegistry,
        all: &Library,
        bag: Option<&Bag>,
        size: Vec2,
    ) -> Drawn {
        let px = ((size.min_element() + 330.0) / 360.0)
            .floor()
            .clamp(1.0, 4.0);
        let line = ui::CELL.y * px;
        let mut s = Sheet {
            out: Drawn::default(),
            hits: Vec::new(),
            hover: self.cursor,
            px,
            line,
            high: 16.0 * px,
        };
        if self.chosen.is_some_and(|id| all.get(id).is_none()) {
            self.choose(None);
        }
        if self.chosen.is_none() && all.is_read() {
            self.choose(all.all().first().map(|e| e.id));
            self.inside = false;
        }
        // The panel, as big as the window but for a rim.
        let rim = (3.0 * px).max(size.min_element() * 0.015).floor();
        let wide = (size.x - 2.0 * rim).min(size.y * 2.2);
        let panel = Rect {
            min: Vec2::new(((size.x - wide) / 2.0).floor(), rim),
            size: Vec2::new(wide, size.y - 2.0 * rim),
        };
        s.fill(panel, [0.04, 0.05, 0.07], 0.94);
        s.edge(panel, 1.0, [1.0; 3], 0.14);
        let pad = 4.0 * px;
        let room = Rect {
            min: panel.min + pad,
            size: panel.size - 2.0 * pad,
        };
        let both = size.x > size.y * 1.15;
        let chosen = self.chosen.and_then(|id| all.get(id));
        let top = s.high + pad;
        let body = Rect {
            min: room.min + Vec2::Y * top,
            size: room.size - Vec2::Y * top,
        };
        self.head(&mut s, room, !both && self.inside && chosen.is_some());
        if both {
            let left = (body.size.x * 0.56).floor();
            let grid = Rect {
                size: Vec2::new(left - pad, body.size.y),
                ..body
            };
            self.grid(&mut s, all, grid);
            let about = Rect {
                min: body.min + Vec2::X * (left + pad),
                size: Vec2::new(body.size.x - left - pad, body.size.y),
            };
            let split = Rect {
                min: about.min - Vec2::X * pad,
                size: Vec2::new(1.0, body.size.y),
            };
            s.fill(split, [1.0; 3], 0.14);
            if let Some(e) = chosen {
                self.about(&mut s, reg, e, bag, about);
            }
        } else if let Some(e) = chosen.filter(|_| self.inside) {
            self.about(&mut s, reg, e, bag, body);
        } else {
            self.grid(&mut s, all, body);
        }
        self.hits = s.hits;
        s.out
    }

    /// Along the top: what this is, what's searched for, and the way out.
    fn head(&self, s: &mut Sheet, room: Rect, inside: bool) {
        let px = s.px;
        let shut = Rect {
            min: Vec2::new(room.min.x + room.size.x - s.high, room.min.y),
            size: Vec2::splat(s.high),
        };
        s.button(shut, Press::Close, "X", Look::Plain);
        let at = room.min + Vec2::Y * (s.high - s.line) / 2.0;
        if inside {
            let back = Rect {
                min: room.min,
                size: Vec2::new(ui::text_width("< All plans", px) + 6.0 * px, s.high),
            };
            s.button(back, Press::Back, "< All plans", Look::Plain);
            return;
        }
        s.text(at, "Plans", GOLD);
        let from = room.min.x + ui::text_width("Plans", px) + 8.0 * px;
        let field = Rect {
            min: Vec2::new(from, room.min.y),
            size: Vec2::new(
                (shut.min.x - from - 4.0 * px).min(ui::text_width("W", px) * 32.0),
                s.high,
            ),
        };
        let typing = (self.typing == Typing::Search).then_some(false);
        s.field(field, Hit::Search, &self.search, "Search", typing);
    }

    /// All the plans there are, as pictures.
    fn grid(&mut self, s: &mut Sheet, all: &Library, room: Rect) {
        let px = s.px;
        let foot = Rect {
            min: room.min + Vec2::Y * (room.size.y - s.high),
            size: Vec2::new(room.size.x, s.high),
        };
        let buttons = [
            (Press::Mark, "Mark a box", Look::Plain),
            (Press::Copy, "Copy aimed at", Look::Plain),
            (Press::Import, "Import", Look::Plain),
        ];
        s.row(foot, &buttons);
        let mut bottom = foot.min.y - 3.0 * px;
        // What's wrong, over that.
        let unread = &all.unread;
        let wrong = match (&self.said, unread.first()) {
            (Some(said), _) => Some(said.clone()),
            (None, Some((name, why))) if unread.len() == 1 => {
                Some(format!("Can't read {name}: {why}"))
            }
            (None, Some((name, _))) => Some(format!(
                "Can't read {} files, {name} one of them",
                unread.len()
            )),
            (None, None) => None,
        };
        if let Some(wrong) = wrong {
            bottom -= s.line + 2.0 * px;
            let text = s.cut(&wrong, room.size.x);
            s.text(Vec2::new(room.min.x, bottom), &text, AMBER);
        }
        let shown = self.matching(all);
        let gap = 3.0 * px;
        let across = ((room.size.x + gap) / (60.0 * px + gap)).floor().max(2.0);
        let w = ((room.size.x + gap) / across - gap).floor();
        // (A line under each for its name.)
        let name_h = s.line + 2.0 * px;
        let high = bottom - room.min.y;
        let down = ((high + gap) / (w * 0.62 + name_h + gap)).floor().max(1.0);
        // (Bigger, if they needn't all fit so many rows.)
        let down = down.min((shown.len() as f32 / across).ceil().max(1.0));
        let h = ((high + gap) / down - gap).min(w + name_h).floor();
        let (across, down) = (across as usize, down as usize);
        let rows = shown.len().div_ceil(across);
        let row = self.row.min(rows.saturating_sub(down));
        if shown.is_empty() {
            let said = match all.is_read() {
                true => "None are called that",
                false => "...",
            };
            s.text(room.min + 3.0 * px, said, DIM);
        }
        for (k, e) in shown
            .iter()
            .skip(row * across)
            .take(down * across)
            .enumerate()
        {
            let at = Vec2::new((k % across) as f32, (k / across) as f32);
            let r = Rect {
                min: room.min + at * (Vec2::new(w, h) + gap),
                size: Vec2::new(w, h),
            };
            let (over, picked) = (s.is_over(r), Some(e.id) == self.chosen);
            s.fill(r, [1.0; 3], if over || picked { 0.16 } else { 0.06 });
            if over || picked {
                let rgb = if picked { WHITE } else { GOLD };
                s.edge(r, px, rgb, 0.9);
            }
            let (name, rgb) = match e.source {
                Source::Copied => ("Copied last".into(), GOLD),
                Source::Kept => (e.plan.name.clone(), WHITE),
                Source::Ready(_) => (e.plan.name.clone(), DIM),
            };
            let name = s.cut(&name, w - 2.0 * px);
            let mid = (w - ui::text_width(&name, px)) / 2.0;
            s.text(r.min + Vec2::new(mid, h - name_h), &name, rgb);
            let which = Which::Small(e.id);
            let pic = Vec2::new(w, h - name_h);
            s.out.pictures.push(PlanPicture {
                which,
                centre: r.min + pic / 2.0,
                room: pic * 0.86,
                turn: if over { self.turn } else { 0.6 },
                tilt: super::TILT,
            });
            s.out.looked_at.push((which, e.plan.clone()));
            s.hits.push((r, Hit::Plan(e.id)));
        }
        if rows > down {
            // How far along, at the right edge.
            let bar = Rect {
                min: Vec2::new(room.min.x + room.size.x + px, room.min.y),
                size: Vec2::new(px, high),
            };
            thumb(s, bar, (row, down, rows));
        }
        (self.across, self.row, self.rows) = (across, row, (rows, down));
        self.highs.0 = h + gap;
    }

    /// The one chosen: big, and what there is to know of it.
    fn about(
        &mut self,
        s: &mut Sheet,
        reg: &ShapeRegistry,
        e: &Entry,
        bag: Option<&Bag>,
        room: Rect,
    ) {
        let px = s.px;
        let gap = 3.0 * px;
        let strip = |y: f32, h: f32| Rect {
            min: Vec2::new(room.min.x, y),
            size: Vec2::new(room.size.x, h),
        };
        // From the bottom: what can be done with it.
        let mut bottom = room.min.y + room.size.y - s.high;
        let settled = e.file.is_some();
        let could = |yes| if yes { Look::Plain } else { Look::Off };
        let mut row = vec![];
        match e.source {
            Source::Copied => row.push((Press::Keep, "Keep", Look::Plain)),
            Source::Ready(_) => {}
            Source::Kept => {
                row.push((Press::Rename, "Rename", could(e.can_rename())));
                row.push((Press::Delete, "Delete", could(settled)));
            }
        }
        row.push((Press::Export, "Export", Look::Plain));
        let row = match self.asking {
            Asking::Nothing => row,
            Asking::Delete => vec![
                (Press::Really, "Delete for good", Look::Bad),
                (Press::No, "No", Look::Plain),
            ],
            Asking::Export => vec![
                (Press::As(Form::Plan), "Plan", Look::Plain),
                (Press::As(Form::Ldraw), "LDraw", Look::Plain),
                (Press::No, "No", Look::Plain),
            ],
        };
        s.row(strip(bottom, s.high), &row);
        bottom -= s.high + gap;
        let place = match bag {
            Some(_) => "Build this",
            None => "Set down",
        };
        s.row(strip(bottom, s.high), &[(Press::Place, place, Look::Main)]);
        bottom -= gap;

        // From the top: what it is.
        let mut y = room.min.y;
        if self.typing == Typing::Name {
            let name = self.name.clone();
            s.field(strip(y, s.high), Hit::Name, &name, "Name", Some(self.fresh));
            y += s.high + 2.0 * px;
        } else {
            let name = match e.source {
                Source::Copied => format!("Copied last: {}", e.plan.name),
                _ => e.plan.name.clone(),
            };
            let name = s.cut(&name, room.size.x);
            s.text(Vec2::new(room.min.x, y), &name, WHITE);
            y += s.line + px;
        }
        let pieces = pieces_of(e.plan.bricks.len());
        let [long, short] = size(e);
        let one = format!("{pieces}, {long}");
        let fits = |t: &str| ui::text_width(t, px) <= room.size.x;
        let size = if fits(&long) { long } else { short };
        // (In two lines if it's too much for one.)
        let lines = if fits(&one) {
            vec![one]
        } else {
            vec![pieces, size]
        };
        for l in lines {
            s.text(Vec2::new(room.min.x, y), &l, DIM);
            y += s.line;
        }
        y += 2.0 * px;

        // The picture has a good part of what's left, and the list the rest.
        let left = bottom - y;
        let least = s.high + 3.0 * (s.line + px);
        let high = (left * 0.52).min(left - least).min(room.size.x).max(0.0);
        let big = strip(y, high);
        s.fill(big, [1.0; 3], 0.05);
        s.hits.push((big, Hit::Big));
        let which = Which::Big(e.id);
        s.out.pictures.push(PlanPicture {
            which,
            centre: big.centre(),
            room: big.size * 0.9,
            turn: self.turn,
            tilt: self.tilt,
        });
        // (Before the small ones: it's what's looked at.)
        s.out.looked_at.insert(0, (which, e.plan.clone()));
        y += high + gap;
        self.list(s, reg, e, bag, strip(y, bottom - y));
    }

    /// What it takes, or which pieces it's of.
    fn list(
        &mut self,
        s: &mut Sheet,
        reg: &ShapeRegistry,
        e: &Entry,
        bag: Option<&Bag>,
        room: Rect,
    ) {
        let px = s.px;
        let lines = match self.tab {
            Tab::Stuff => self.stuff(reg, e, bag),
            Tab::Pieces => pieces(reg, e),
        };
        // What's only words goes on in the next line.
        let letter = ui::text_width("aa", px) - ui::text_width("a", px);
        let wide = ((room.size.x - 9.0 * px) / letter).max(8.0) as usize;
        let lines: Vec<Line> = (lines.into_iter())
            .flat_map(|l| {
                let words = l.swatch.is_none() && l.right.is_empty();
                let lefts = match words {
                    true => crate::ui::chat::wrap(&l.left, wide),
                    false => vec![l.left],
                };
                let (swatch, right, rgb) = (l.swatch, l.right, l.rgb);
                lefts.into_iter().map(move |left| Line {
                    swatch,
                    left,
                    right: right.clone(),
                    rgb,
                })
            })
            .collect();
        let lacks = bag.is_some_and(|b| {
            let (stuff, found) = self.short(reg, e, b);
            let trowel = crate::plans::trowel_for(b, e.plan.bricks.len());
            !stuff.is_empty() || !found.is_empty() || trowel.is_some()
        });
        let head = 13.0 * px;
        let mut left = room.min.x;
        for (tab, label) in [(Tab::Stuff, "Takes"), (Tab::Pieces, "Pieces")] {
            let r = Rect {
                min: Vec2::new(left, room.min.y),
                size: Vec2::new(ui::text_width(label, px) + 6.0 * px, head),
            };
            let on = self.tab == tab;
            s.fill(r, [1.0; 3], if on { 0.16 } else { 0.05 });
            let at = r.min + Vec2::new(3.0 * px, (head - s.line) / 2.0);
            let rgb = if on || s.is_over(r) { WHITE } else { DIM };
            s.text(at, label, rgb);
            s.hits.push((r, Hit::Tab(tab)));
            left += r.size.x + px;
        }
        if bag.is_some() {
            let (said, rgb) = match lacks {
                true => ("Not enough yet", LACKS),
                false => ("You have it all", HAS),
            };
            let at = room.min.x + room.size.x - ui::text_width(said, px);
            if at >= left + 2.0 * px {
                s.text(Vec2::new(at, room.min.y + (head - s.line) / 2.0), said, rgb);
            }
        }
        let area = Rect {
            min: room.min + Vec2::Y * head,
            size: room.size - Vec2::Y * head,
        };
        s.fill(area, [0.02, 0.03, 0.05], 0.8);
        s.hits.push((area, Hit::List));
        let each = s.line + px;
        let shown = ((area.size.y - 2.0 * px) / each).floor().max(0.0) as usize;
        let from = self.line.min(lines.len().saturating_sub(shown));
        for (k, l) in lines.iter().skip(from).take(shown).enumerate() {
            let at = area.min + Vec2::new(3.0 * px, 2.0 * px + k as f32 * each);
            let mut x = at.x;
            if let Some(c) = l.swatch {
                let r = Rect {
                    min: Vec2::new(x, at.y + px),
                    size: Vec2::splat(8.0 * px),
                };
                let rgb = COLOURS.get(c as usize).map_or([0; 3], |c| c.rgb);
                s.fill(r, rgb.map(|v| v as f32 / 255.0), 1.0);
                s.edge(r, 1.0, [1.0; 3], 0.25);
                x += 11.0 * px;
            }
            let end = area.min.x + area.size.x - 4.0 * px;
            let right = ui::text_width(&l.right, px);
            let name = s.cut(&l.left, end - right - x - 2.0 * px);
            s.text(Vec2::new(x, at.y), &name, l.rgb);
            s.text(Vec2::new(end - right, at.y), &l.right, l.rgb);
        }
        if lines.len() > shown {
            let bar = Rect {
                min: area.min + Vec2::X * (area.size.x - px),
                size: Vec2::new(px, area.size.y),
            };
            thumb(s, bar, (from, shown, lines.len()));
        }
        (self.line, self.lines) = (from, (lines.len(), shown));
        self.highs.1 = each;
    }

    /// What it takes, what there's too little of first and then the most.
    fn stuff(&mut self, reg: &ShapeRegistry, e: &Entry, bag: Option<&Bag>) -> Vec<Line> {
        let short = bag.map(|b| self.short(reg, e, b).clone());
        let (lacks, unfound) = short.clone().unwrap_or_default();
        let mut stuff: Vec<(u16, u32, u32)> = (e.bill.stuff.iter())
            .map(|(&c, &n)| (c, n, lacks.get(&c).copied().unwrap_or(0)))
            .collect();
        stuff.sort_by_key(|&(c, n, lacks)| (lacks == 0, std::cmp::Reverse(n), c));
        let told = |n: u32, lacks: u32| match (&short, lacks) {
            (None, _) => (count(n as usize), WHITE),
            (Some(_), 0) => (count(n as usize), HAS),
            // (What there is of what's needed.)
            (Some(_), _) => {
                let has = count(n.saturating_sub(lacks) as usize);
                (format!("{has} of {}", count(n as usize)), LACKS)
            }
        };
        let trowel = bag.and_then(|b| crate::plans::trowel_for(b, e.plan.bricks.len()));
        let mut lines: Vec<Line> = (e.missing.iter())
            .map(|m| Line {
                swatch: None,
                left: m.clone(),
                right: String::new(),
                rgb: AMBER,
            })
            .collect();
        lines.extend(trowel.map(|name| Line {
            swatch: None,
            left: format!("To build it: {name}"),
            right: "none".into(),
            rgb: LACKS,
        }));
        lines.extend(e.bill.found.iter().map(|(&shape, &n)| {
            let (right, rgb) = told(n, unfound.get(&shape).copied().unwrap_or(0));
            let left = format!("{}, only found", shape_name(reg, shape));
            Line {
                swatch: None,
                left,
                right,
                rgb,
            }
        }));
        lines.extend(stuff.into_iter().map(|(c, n, lacks)| {
            let (right, rgb) = told(n, lacks);
            Line {
                swatch: Some(c),
                left: display_name(COLOURS.get(c as usize).map_or("", |c| c.name)),
                right,
                rgb,
            }
        }));
        lines
    }
}

fn shape_name(reg: &ShapeRegistry, shape: u16) -> String {
    let shape = reg.get(ShapeId(shape));
    shape.map_or(String::new(), |s| display_name(&s.name))
}

/// Which pieces there are, the most of one kind first.
fn pieces(reg: &ShapeRegistry, e: &Entry) -> Vec<Line> {
    let mut all: Vec<_> = e.bill.pieces.iter().map(|(k, n)| (*k, *n)).collect();
    all.sort_by_key(|&(k, n)| (std::cmp::Reverse(n), k));
    let line = |((shape, colour), n): ((u16, u16), u32)| Line {
        swatch: Some(colour),
        left: shape_name(reg, shape),
        right: count(n as usize),
        rgb: WHITE,
    };
    all.into_iter().map(line).collect()
}

/// A bar that says how far along a list is: from where, how many are shown,
/// and of how many.
fn thumb(s: &mut Sheet, bar: Rect, (from, shown, all): (usize, usize, usize)) {
    s.fill(bar, [1.0; 3], 0.08);
    let part = |n: usize| bar.size.y * n as f32 / all.max(1) as f32;
    let r = Rect {
        min: bar.min + Vec2::Y * part(from),
        size: Vec2::new(bar.size.x, part(shown)),
    };
    s.fill(r, [1.0; 3], 0.5);
}
