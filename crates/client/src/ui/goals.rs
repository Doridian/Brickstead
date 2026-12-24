//! Goals on the screen: the page with all their trees, the note when one's
//! reached, and the next one in a corner. (What they are is in
//! `common/src/goals.rs`.)

use glam::Vec2;
use superbrick_common::colour::COLOURS;
use superbrick_common::goals::{BRANCHES, Branch, GOALS, Goal, Progress, by_name};
use superbrick_common::shape::{Colour, ShapeId, ShapeRegistry};

use super::book::{self, Book, Cell, DIM, Frame, GOLD, GREEN, Laid, Page, Pen, WHITE};
use super::hearts::short;
use super::inventory::{Rect, display_name};
use super::{CELL, UiRect, outline, text, text_width};

const TILE: f32 = 58.0;
/// From one goal to the next after it, at most, and to the row below.
const STEP: f32 = 96.0;
const ROW: f32 = 68.0;
const HEADING: f32 = 26.0;
/// Seconds the note of one stays.
pub const STAYS: f32 = 6.0;

/// Which column (how many come before) and row of its branch's tree each
/// goal's in: whatever follows one goes on in its row, what else does
/// starts new ones.
fn spots() -> Vec<(usize, usize)> {
    let mut spots: Vec<Option<(usize, usize)>> = vec![None; GOALS.len()];
    for b in BRANCHES {
        let mut rows = 0;
        for (k, g) in GOALS.iter().enumerate() {
            if g.branch == b && g.after.is_none() {
                put(k, 0, &mut rows, &mut spots);
            }
        }
    }
    return spots.into_iter().map(Option::unwrap_or_default).collect();

    fn put(k: usize, column: usize, rows: &mut usize, spots: &mut [Option<(usize, usize)>]) {
        spots[k] = Some((column, *rows));
        let mut first = true;
        for (n, g) in GOALS.iter().enumerate() {
            if g.after == Some(GOALS[k].name) {
                *rows += usize::from(!first);
                first = false;
                put(n, column + 1, rows, spots);
            }
        }
    }
}

/// How the trees are laid out, once for all sizes of screen.
pub struct Trees {
    spots: Vec<(usize, usize)>,
}

impl Default for Trees {
    fn default() -> Self {
        Self { spots: spots() }
    }
}

/// How somebody's doing, and what of it is theirs to see.
#[derive(Clone, Copy)]
pub struct Doing<'a> {
    pub progress: &'a Progress,
    /// Whether there are foes here.
    pub foes: bool,
    /// The one kept in view.
    pub kept: Option<usize>,
}

impl Doing<'_> {
    fn has(&self, b: Branch) -> bool {
        self.foes || b != Branch::Foes
    }

    /// The one to have in view: what's been chosen, or else the next.
    pub fn next(&self) -> Option<usize> {
        let still = |k: &usize| !self.progress.is_done(&GOALS[*k]);
        (self.kept.filter(still)).or_else(|| self.progress.next(self.foes))
    }
}

impl Trees {
    fn step(frame: &Frame) -> f32 {
        let most = GOALS.len().min(6) as f32;
        ((frame.list.size.x - 14.0) / most).min(STEP).floor()
    }

    /// One tree under another, each under its heading.
    pub fn lay(&self, frame: &Frame, foes: bool) -> Laid {
        let step = Self::step(frame);
        let tile = TILE.min(step - 10.0);
        let mut laid = Laid::default();
        let mut y = 0.0;
        for b in BRANCHES.into_iter().filter(|b| foes || *b != Branch::Foes) {
            y += HEADING;
            let mut rows = 0;
            for (of, g) in GOALS.iter().enumerate().filter(|(_, g)| g.branch == b) {
                debug_assert_eq!(g.branch, b);
                let (column, row) = self.spots[of];
                rows = rows.max(row + 1);
                laid.cells.push(Cell {
                    of,
                    rect: Rect {
                        min: Vec2::new(column as f32 * step + 2.0, y + row as f32 * ROW),
                        size: Vec2::splat(tile),
                    },
                });
            }
            y += rows as f32 * ROW + 8.0;
        }
        laid.long = y;
        laid
    }
}

/// The part of `r` (on the list, moved up) that's in sight.
fn cut(frame: &Frame, book: &Book, r: Rect) -> Option<Rect> {
    let l = frame.list;
    let top = (r.min.y - book.up()).max(0.0);
    let end = (r.min.y + r.size.y - book.up()).min(l.size.y);
    (end > top).then_some(Rect {
        min: l.min + Vec2::new(r.min.x, top),
        size: Vec2::new(r.size.x, end - top),
    })
}

/// The lines from each goal to those after it.
fn lines(out: &mut Vec<UiRect>, book: &Book, (frame, laid): (&Frame, &Laid), of: &Progress) {
    let rect = |k: usize| laid.cells.iter().find(|c| c.of == k).map(|c| c.rect);
    for c in &laid.cells {
        // (To one out of sight it'd end nowhere.)
        if book.place(frame, c.rect).is_none() {
            continue;
        }
        let before = GOALS[c.of].after.and_then(by_name);
        let Some((k, from)) = before.and_then(|k| Some((k, rect(k)?))) else {
            continue;
        };
        let (rgb, a) = match of.is_done(&GOALS[k]) {
            true => (GREEN, 0.7),
            false => ([1.0; 3], 0.22),
        };
        let (a0, b0) = (from.centre(), c.rect.centre());
        let start = from.min.x + from.size.x;
        let bend = (start + c.rect.min.x) / 2.0 - 1.0;
        let mut line = |x0: f32, y0: f32, x1: f32, y1: f32| {
            let r = Rect {
                min: Vec2::new(x0, y0),
                size: Vec2::new(x1 - x0, y1 - y0),
            };
            if let Some(r) = cut(frame, book, r) {
                out.push(UiRect::srgb(r.min, r.size, rgb, a));
            }
        };
        if a0.y == b0.y {
            line(start, a0.y - 1.0, c.rect.min.x, a0.y + 1.0);
        } else {
            line(bend, a0.y + 1.0, bend + 2.0, b0.y + 1.0);
            line(bend + 2.0, b0.y - 1.0, c.rect.min.x, b0.y + 1.0);
        }
    }
}

/// A bar `got` of `many` full.
fn bar(out: &mut Vec<UiRect>, r: Rect, got: u32, many: u32) {
    let full = got as f32 / many.max(1) as f32;
    let rgb = if got >= many { GREEN } else { GOLD };
    out.push(UiRect::srgb(r.min, r.size, [0.0; 3], 0.6));
    let size = Vec2::new((r.size.x * full.min(1.0)).ceil(), r.size.y);
    out.push(UiRect::srgb(r.min, size, rgb, 0.9));
}

/// What's given for one, in words.
pub fn gifts(goal: &Goal) -> String {
    let stuff = (goal.stuff.iter())
        .map(|(c, n)| format!("{n} {}", display_name(COLOURS[c.0 as usize].name)));
    let part = |(name, n): &(&str, u32)| {
        let many = if *n > 1 { "s" } else { "" };
        format!("{n} {}{many}", display_name(name))
    };
    let all: Vec<_> = goal.parts.iter().map(part).chain(stuff).collect();
    all.join(", ").to_lowercase()
}

/// The button under one that's chosen: keep it in view, or don't.
pub fn buttons(book: &Book, frame: &Frame, doing: &Doing) -> Vec<Rect> {
    let open = |k: &usize| !doing.progress.is_done(&GOALS[*k]);
    let n = book.chosen().filter(open).map_or(0, |_| 1);
    book::buttons(frame.detail, n)
}

fn detail(out: &mut Vec<UiRect>, book: &Book, frame: &Frame, doing: &Doing) {
    let Some((k, goal)) = book.chosen().and_then(|k| Some((k, GOALS.get(k)?))) else {
        let of = |g: &&Goal| doing.has(g.branch);
        let all = GOALS.iter().filter(of).count();
        let done = (GOALS.iter().filter(of))
            .filter(|g| doing.progress.is_done(g))
            .count();
        let mut pen = Pen::new(frame.detail, f32::MAX);
        pen.write(out, &format!("{done} of {all} reached"), GOLD);
        pen.write(
            out,
            "Choose one to see what to do. They needn't be done in order.",
            DIM,
        );
        return;
    };
    let buttons = buttons(book, frame, doing);
    let end = (buttons.first()).map_or(frame.detail.min.y + frame.detail.size.y, |b| b.min.y);
    let mut pen = Pen::new(frame.detail, end - 4.0);
    pen.write(out, goal.title, GOLD);
    pen.write(out, goal.how, WHITE);
    let (got, done) = (doing.progress.got(goal), doing.progress.is_done(goal));
    pen.skip(4.0);
    if done {
        pen.write(out, "Reached", GREEN);
    } else if goal.many > 1
        && let Some(at) = pen.next()
    {
        let size = Vec2::new(frame.detail.size.x - 16.0, 8.0);
        bar(out, Rect { min: at, size }, got, goal.many);
        pen.skip(12.0);
        pen.write(out, &format!("{got} of {}", goal.many), DIM);
    }
    let gift = gifts(goal);
    if !gift.is_empty() {
        let said = if done { "You got" } else { "You'll get" };
        pen.write(
            out,
            &format!("{said} {gift}"),
            if done { DIM } else { GREEN },
        );
    }
    if let Some(r) = buttons.first() {
        let kept = doing.kept == Some(k);
        let label = if kept { "Kept in view" } else { "Keep in view" };
        book::button(out, *r, label, (kept, book.over(*r), true));
    }
}

/// The page, all but its icons.
pub fn draw(
    book: &Book,
    (frame, laid): (&Frame, &Laid),
    doing: &Doing,
    keys: &[(Page, String)],
) -> Vec<UiRect> {
    let mut out = book.draw(frame, laid, keys);
    for b in BRANCHES.into_iter().filter(|b| doing.has(*b)) {
        let first = |c: &&Cell| GOALS[c.of].branch == b;
        let Some(top) = laid.cells.iter().find(first).map(|c| c.rect.min.y) else {
            continue;
        };
        let r = Rect {
            min: Vec2::Y * (top - HEADING),
            size: Vec2::new(10.0, HEADING - 4.0),
        };
        if let Some(r) = book.place(frame, r) {
            text(&mut out, r.min, b.title(), book::PX, GOLD);
        }
    }
    lines(&mut out, book, (frame, laid), doing.progress);
    let next = doing.next();
    for c in &laid.cells {
        let Some(r) = book.place(frame, c.rect) else {
            continue;
        };
        let goal = &GOALS[c.of];
        let (hot, chosen) = (book.over(r), book.chosen() == Some(c.of));
        let done = doing.progress.is_done(goal);
        // (Something dark, so that no line shows through.)
        out.push(UiRect::srgb(r.min, r.size, [0.1, 0.11, 0.14], 1.0));
        let (rgb, a) = match (hot, chosen, done) {
            (true, ..) => (GOLD, 0.9),
            (_, true, _) => (WHITE, 0.9),
            (_, _, true) => (GREEN, 0.8),
            _ if next == Some(c.of) => (GOLD, 0.55),
            _ => ([1.0; 3], 0.12),
        };
        if done {
            out.push(UiRect::srgb(r.min, r.size, GREEN, 0.12));
        }
        outline(&mut out, r.min, r.size, 2.0, rgb, a);
        let got = doing.progress.got(goal);
        if !done && got > 0 {
            let min = r.min + Vec2::new(4.0, r.size.y - 8.0);
            let size = Vec2::new(r.size.x - 8.0, 4.0);
            bar(&mut out, Rect { min, size }, got, goal.many);
        }
    }
    detail(&mut out, book, frame, doing);
    out
}

/// Every goal's icon.
pub fn shapes(reg: &ShapeRegistry) -> impl Iterator<Item = Option<(ShapeId, Colour)>> + '_ {
    (GOALS.iter()).map(|g| Some((reg.by_name(g.icon.0)?, g.icon.1)))
}

/// Where each goes: small if what's before it isn't done.
pub fn icons(
    book: &Book,
    (frame, laid): (&Frame, &Laid),
    doing: &Doing,
    spin: f32,
) -> Vec<(Vec2, f32, f32)> {
    let mut all = vec![(Vec2::splat(-1e4), 1.0, 0.0); GOALS.len()];
    for c in &laid.cells {
        let Some(r) = book.place(frame, c.rect) else {
            continue;
        };
        let goal = &GOALS[c.of];
        let open = doing.progress.is_open(goal) || doing.progress.is_done(goal);
        let turn = match book.over(r) || book.chosen() == Some(c.of) {
            true => spin,
            false => 0.0,
        };
        all[c.of] = (r.centre(), r.size.x * if open { 1.0 } else { 0.55 }, turn);
    }
    all
}

/// The note that `goal`'s reached, `age` seconds old, over the middle of the
/// top, `top` pixels down.
pub fn note(out: &mut Vec<UiRect>, size: Vec2, top: f32, goal: &Goal, age: f32) {
    let left = (STAYS - age).min(age * 3.0 + 0.3).clamp(0.0, 1.0);
    let most = ((size.x * 0.8).min(560.0) / (CELL.x * book::PX)) as usize;
    let mut lines = vec![
        ("Goal reached".to_string(), DIM),
        (goal.title.to_string(), GOLD),
    ];
    let gift = gifts(goal);
    if !gift.is_empty() {
        let wrapped = book::wrap(&format!("You got {gift}"), most);
        lines.extend(wrapped.into_iter().map(|l| (l, GREEN)));
    }
    let wide = (lines.iter()).map(|l| text_width(&l.0, book::PX));
    let wide = wide.fold(0.0, f32::max);
    let r = Vec2::new(wide + 32.0, lines.len() as f32 * book::LINE + 16.0);
    let min = Vec2::new((size.x - r.x) / 2.0, top - 40.0 * (1.0 - left)).floor();
    out.push(UiRect::srgb(min, r, [0.04, 0.05, 0.07], 0.9 * left));
    outline(out, min, r, 2.0, GOLD, 0.9 * left);
    if left < 0.6 {
        return;
    }
    for (k, (line, rgb)) in lines.iter().enumerate() {
        let x = (size.x - text_width(line, book::PX)) / 2.0;
        let at = Vec2::new(x, min.y + 9.0 + k as f32 * book::LINE).floor();
        text(out, at, line, book::PX, *rgb);
    }
}

/// The one kept in view, in the top left corner `at`, no wider than `wide`:
/// what it is, how far it's got, and the key for the rest of them.
pub fn corner(out: &mut Vec<UiRect>, at: Vec2, wide: f32, k: usize, of: &Progress, key: &str) {
    const SMALL: f32 = 1.5;
    let goal = &GOALS[k];
    let got = of.got(goal);
    let mut title = goal.title.to_string();
    if goal.many > 1 {
        title += &format!("  {}/{}", short(got), short(goal.many));
    }
    let lines = book::wrap(goal.how, (wide / (CELL.x * SMALL)) as usize);
    let broad = (lines.iter()).map(|l| text_width(l, SMALL));
    let broad = broad.fold(text_width(&title, book::PX), f32::max);
    let key = match key.is_empty() {
        true => String::new(),
        false => format!("{key}: all goals"),
    };
    let step = CELL.y * SMALL + 1.0;
    let rows = lines.len() + usize::from(!key.is_empty());
    let size = Vec2::new(broad + 14.0, book::LINE + rows as f32 * step + 10.0);
    out.push(UiRect::srgb(at, size, [0.04, 0.05, 0.07], 0.5));
    let mut y = at.y + 4.0;
    text(out, Vec2::new(at.x + 7.0, y), &title, book::PX, GOLD);
    y += book::LINE;
    for line in lines {
        text(out, Vec2::new(at.x + 7.0, y).floor(), &line, SMALL, WHITE);
        y += step;
    }
    text(out, Vec2::new(at.x + 7.0, y).floor(), &key, SMALL, DIM);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::book::{Hit, SCREENS};

    #[test]
    fn every_goal_has_a_place_of_its_own_and_can_be_got_at() {
        let trees = Trees::default();
        for screen in SCREENS {
            let (frame, mut book) = (Frame::new(screen), Book::default());
            book.open(Some(Page::Goals));
            let laid = trees.lay(&frame, true);
            assert_eq!(laid.cells.len(), GOALS.len());
            for c in &laid.cells {
                let r = c.rect;
                assert!(r.min.x + r.size.x <= frame.list.size.x - 4.0, "{screen}");
                assert!(r.size.x >= 38.0, "{screen}: big enough for a finger");
                book.show(c.of, &frame, &laid);
                book.cursor = book.place(&frame, r).map(|r| r.centre());
                assert_eq!(book.hit(&frame, &laid, &[], &[]), Hit::Choose(c.of));
            }
        }
        let all = trees.lay(&Frame::new(SCREENS[1]), false);
        assert!(all.cells.iter().all(|c| GOALS[c.of].branch != Branch::Foes));
    }

    /// (The smallest screen shows what to do, if not what's given for it.)
    #[test]
    fn what_to_do_can_be_read_on_every_screen() {
        for screen in SCREENS {
            let frame = Frame::new(screen);
            let most = ((frame.detail.size.x - 16.0) / (CELL.x * book::PX)) as usize;
            let room = ((frame.detail.size.y - 60.0) / book::LINE) as usize;
            for g in GOALS {
                let lines = 1 + book::wrap(g.how, most).len();
                assert!(lines < room, "{screen}: {} {lines} of {room}", g.name);
            }
        }
    }

    #[test]
    fn the_one_kept_in_view_gives_way_to_the_next_once_it_is_done() {
        let mut progress = Progress::default();
        let bed = by_name("bed");
        let next = |progress: &Progress| {
            Doing {
                progress,
                foes: false,
                kept: bed,
            }
            .next()
        };
        assert_eq!(next(&progress), bed);
        progress.did(&superbrick_common::goals::Feat::Rested);
        assert_eq!(next(&progress), by_name("wood"));
    }
}
