//! Typing into text: where the caret is and what's selected, by keyboard and
//! by mouse, and how that's drawn. The chat, the menus' fields and the
//! library's all go by it. The text itself is kept by whoever has it.

use std::ops::Range;

use glam::Vec2;
use web_time::{Duration, Instant};
use winit::keyboard::{Key, KeyCode, NamedKey};

use crate::ui::{self, UiRect};

/// Clicks this close together pick a word, and then all of it.
const DOUBLE: Duration = Duration::from_millis(400);
const SELECTED: [f32; 3] = [0.2, 0.36, 0.75];
const CARET: [f32; 3] = [1.0, 0.95, 0.6];

/// Modifier keys held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    pub control: bool,
    pub shift: bool,
}

/// What may be typed.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// Characters there's room for.
    pub most: usize,
    /// Whether it may have more lines than one.
    pub lines: bool,
}

/// What became of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    /// It isn't one to type with.
    NotOurs,
    Done,
    /// This is to go to the clipboard.
    Copy(String),
    /// What's in the clipboard is to be typed.
    Paste,
}

/// The key somebody means: the one that has that letter or arrow on their
/// keyboard, or else the one at that `place`.
pub fn meant(key: &Key, place: Option<KeyCode>) -> Option<KeyCode> {
    Some(match key {
        Key::Named(NamedKey::ArrowLeft) => KeyCode::ArrowLeft,
        Key::Named(NamedKey::ArrowRight) => KeyCode::ArrowRight,
        Key::Named(NamedKey::ArrowUp) => KeyCode::ArrowUp,
        Key::Named(NamedKey::ArrowDown) => KeyCode::ArrowDown,
        Key::Named(NamedKey::Home) => KeyCode::Home,
        Key::Named(NamedKey::End) => KeyCode::End,
        Key::Named(NamedKey::PageUp) => KeyCode::PageUp,
        Key::Named(NamedKey::PageDown) => KeyCode::PageDown,
        Key::Named(NamedKey::Backspace) => KeyCode::Backspace,
        Key::Named(NamedKey::Delete) => KeyCode::Delete,
        Key::Named(NamedKey::Insert) => KeyCode::Insert,
        Key::Named(NamedKey::Enter) => KeyCode::Enter,
        Key::Named(NamedKey::Tab) => KeyCode::Tab,
        Key::Named(NamedKey::Copy) => KeyCode::Copy,
        Key::Named(NamedKey::Cut) => KeyCode::Cut,
        Key::Named(NamedKey::Paste) => KeyCode::Paste,
        Key::Character(c) => match c.as_str() {
            "a" | "A" => KeyCode::KeyA,
            "c" | "C" => KeyCode::KeyC,
            "v" | "V" => KeyCode::KeyV,
            "x" | "X" => KeyCode::KeyX,
            // (Another Latin letter where one of those would be isn't it.)
            c if c.is_ascii() && place.is_some_and(is_shortcut) => return None,
            _ => return place,
        },
        _ => return place,
    })
}

fn is_shortcut(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::KeyA | KeyCode::KeyC | KeyCode::KeyV | KeyCode::KeyX
    )
}

/// Where text was last drawn: its rows, and which characters are in each.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    rows: Vec<(Vec2, Range<usize>)>,
    cell: Vec2,
    /// The first character shown of a single line, or the first row of more.
    first: usize,
}

impl Laid {
    /// Before which character `at` is, or the nearest.
    fn place(&self, at: Vec2) -> Option<usize> {
        let middle = |r: &(Vec2, Range<usize>)| (r.0.y + self.cell.y / 2.0 - at.y).abs();
        let row = (self.rows.iter()).min_by(|a, b| middle(a).total_cmp(&middle(b)))?;
        let col = ((at.x - row.0.x) / self.cell.x).round().max(0.0) as usize;
        Some((row.1.start + col).min(row.1.end))
    }
}

/// The caret, and what's selected.
#[derive(Clone, Debug)]
pub struct Edit {
    /// Where typing goes, and the other end of what's selected. (Past the
    /// text's end is at it.)
    caret: usize,
    anchor: usize,
    /// When it last moved: it shows for a while then, and blinks.
    since: Instant,
    /// Whether the mouse is selecting; and the last click, where, and how
    /// many came together.
    dragging: bool,
    clicked: Option<(Instant, usize, u32)>,
    laid: Laid,
}

impl Default for Edit {
    fn default() -> Self {
        Self::at_end()
    }
}

impl Edit {
    /// Typing on after all there is.
    pub fn at_end() -> Self {
        Self {
            caret: usize::MAX,
            anchor: usize::MAX,
            since: Instant::now(),
            dragging: false,
            clicked: None,
            laid: Laid::default(),
        }
    }

    /// All of it selected: typing replaces it.
    pub fn all() -> Self {
        Self {
            anchor: 0,
            ..Self::at_end()
        }
    }

    pub fn caret(&self, len: usize) -> usize {
        self.caret.min(len)
    }

    /// What's selected of a text `len` long.
    pub fn selected(&self, len: usize) -> Range<usize> {
        let (a, b) = (self.caret.min(len), self.anchor.min(len));
        a.min(b)..a.max(b)
    }

    pub fn selection(&self, text: &[char]) -> Option<String> {
        let some = self.selected(text.len());
        (!some.is_empty()).then(|| text[some].iter().collect())
    }

    pub fn is_blink(&self) -> bool {
        self.since.elapsed().as_millis() % 1000 < 500
    }

    pub fn go(&mut self, to: usize, select: bool) {
        self.caret = to;
        if !select {
            self.anchor = to;
        }
        self.since = Instant::now();
    }

    pub fn replace(
        &mut self,
        text: &mut Vec<char>,
        range: Range<usize>,
        with: &[char],
        most: usize,
    ) {
        let room = most.saturating_sub(text.len() - range.len());
        let with = &with[..with.len().min(room)];
        let at = range.start + with.len();
        text.splice(range, with.iter().copied());
        self.go(at, false);
    }

    /// Type `typed` over what's selected. Without `room.lines`, what has more
    /// lines becomes one.
    pub fn insert(&mut self, text: &mut Vec<char>, typed: &str, room: Room) {
        let typed = typed.replace("\r\n", "\n").replace(['\r', '\t'], " ");
        let typed = match room.lines {
            true => typed,
            false => typed.trim_end_matches('\n').replace('\n', " "),
        };
        let keep = |c: &char| *c == '\n' || !c.is_control();
        let typed: Vec<char> = typed.chars().filter(keep).collect();
        if !typed.is_empty() {
            self.replace(text, self.selected(text.len()), &typed, room.most);
        }
    }

    /// A key pressed, with the text it types.
    pub fn key(
        &mut self,
        text: &mut Vec<char>,
        code: Option<KeyCode>,
        typed: Option<&str>,
        mods: Mods,
        room: Room,
    ) -> Typed {
        let len = text.len();
        let (caret, some) = (self.caret(len), self.selected(len));
        let (control, shift) = (mods.control, mods.shift);
        match code {
            Some(KeyCode::KeyC | KeyCode::Insert) if control => return self.copy(text),
            Some(KeyCode::Copy) => return self.copy(text),
            Some(KeyCode::KeyX) if control => return self.cut(text, room),
            Some(KeyCode::Delete) if shift => return self.cut(text, room),
            Some(KeyCode::Cut) => return self.cut(text, room),
            Some(KeyCode::KeyV) if control => return Typed::Paste,
            Some(KeyCode::Insert) if shift => return Typed::Paste,
            Some(KeyCode::Paste) => return Typed::Paste,
            Some(KeyCode::KeyA) if control => {
                self.anchor = 0;
                self.go(len, true);
            }
            Some(KeyCode::ArrowLeft) if control => self.go(word(text, caret, true), shift),
            Some(KeyCode::ArrowRight) if control => self.go(word(text, caret, false), shift),
            // Out of a selection at its end, not past it.
            Some(KeyCode::ArrowLeft) if !shift && !some.is_empty() => self.go(some.start, false),
            Some(KeyCode::ArrowRight) if !shift && !some.is_empty() => self.go(some.end, false),
            Some(KeyCode::ArrowLeft) => self.go(caret.saturating_sub(1), shift),
            Some(KeyCode::ArrowRight) => self.go((caret + 1).min(len), shift),
            Some(KeyCode::ArrowUp | KeyCode::ArrowDown) if room.lines => {
                let to = beside(text, caret, code == Some(KeyCode::ArrowUp));
                self.go(to, shift);
            }
            Some(KeyCode::Home) => {
                let to = if control { 0 } else { line(text, caret).start };
                self.go(to, shift);
            }
            Some(KeyCode::End) => {
                let to = if control { len } else { line(text, caret).end };
                self.go(to, shift);
            }
            Some(KeyCode::Enter | KeyCode::NumpadEnter) if room.lines && shift => {
                self.insert(text, "\n", room);
            }
            Some(KeyCode::Backspace | KeyCode::Delete) => {
                let back = code == Some(KeyCode::Backspace);
                let range = match (back, some.is_empty()) {
                    (_, false) => some,
                    (true, _) if control => word(text, caret, true)..caret,
                    (true, _) => caret.saturating_sub(1)..caret,
                    _ if control => caret..word(text, caret, false),
                    _ => caret..(caret + 1).min(len),
                };
                self.replace(text, range, &[], room.most);
            }
            Some(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape | KeyCode::Tab) => {
                return Typed::NotOurs;
            }
            // (With Control it's a shortcut that means nothing here.)
            _ if control => return Typed::NotOurs,
            _ => match typed.filter(|t| t.chars().any(|c| !c.is_control())) {
                Some(typed) => self.insert(text, typed, room),
                None => return Typed::NotOurs,
            },
        }
        Typed::Done
    }

    fn copy(&self, text: &[char]) -> Typed {
        self.selection(text).map_or(Typed::Done, Typed::Copy)
    }

    fn cut(&mut self, text: &mut Vec<char>, room: Room) -> Typed {
        let cut = self.copy(text);
        self.replace(text, self.selected(text.len()), &[], room.most);
        cut
    }

    /// It's drawn there.
    pub fn lay(&mut self, laid: Laid) {
        self.laid = laid;
    }

    /// The mouse pressed at `at` (`shift`: to select on to there).
    pub fn press(&mut self, text: &[char], at: Vec2, shift: bool) {
        if let Some(i) = self.laid.place(at) {
            self.press_at(text, i, shift);
        }
    }

    /// The same before character `i`.
    pub fn press_at(&mut self, text: &[char], i: usize, shift: bool) {
        let before = self.clicked.filter(|c| c.1 == i && c.0.elapsed() < DOUBLE);
        let times = before.map_or(1, |c| c.2 + 1);
        self.clicked = Some((Instant::now(), i, times));
        self.dragging = times == 1;
        match times {
            1 => self.go(i, shift),
            2 => {
                let w = word_at(text, i);
                self.anchor = w.start;
                self.go(w.end, true);
            }
            _ => {
                self.anchor = 0;
                self.go(text.len(), true);
            }
        }
    }

    /// The mouse moved to `at`: what's selected goes on to there, if it's
    /// held.
    pub fn drag(&mut self, at: Vec2) {
        if self.dragging
            && let Some(i) = self.laid.place(at)
        {
            self.go(i, true);
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }
}

/// Where the word before (or after) `from` begins (or ends).
fn word(text: &[char], from: usize, back: bool) -> usize {
    let space = |i: usize| text[i].is_whitespace();
    let mut i = from;
    if back {
        while i > 0 && space(i - 1) {
            i -= 1;
        }
        while i > 0 && !space(i - 1) {
            i -= 1;
        }
    } else {
        while i < text.len() && space(i) {
            i += 1;
        }
        while i < text.len() && !space(i) {
            i += 1;
        }
    }
    i
}

/// The word that the `i`th character is in or ends.
pub fn word_at(text: &[char], i: usize) -> Range<usize> {
    let i = i.min(text.len());
    let word = |c: &&char| !c.is_whitespace();
    let before = text[..i].iter().rev().take_while(word).count();
    let after = text[i..].iter().take_while(word).count();
    i - before..i + after
}

/// The line `at` is in, without its end.
fn line(text: &[char], at: usize) -> Range<usize> {
    let start = text[..at].iter().rposition(|&c| c == '\n');
    let end = text[at..].iter().position(|&c| c == '\n');
    start.map_or(0, |i| i + 1)..end.map_or(text.len(), |i| at + i)
}

/// As far along the line above or below `at`, or the text's start or end
/// where there's none.
fn beside(text: &[char], at: usize, up: bool) -> usize {
    let now = line(text, at);
    let next = match up {
        true if now.start == 0 => return 0,
        true => line(text, now.start - 1),
        false if now.end == text.len() => return text.len(),
        false => line(text, now.end + 1),
    };
    (next.start + at - now.start).min(next.end)
}

/// `line` in pieces of at most `width` characters, broken after spaces
/// where a word fits: all of it, end to end.
pub fn pieces(line: &[char], width: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while line.len() - at > width {
        let cut = line[at..at + width]
            .iter()
            .rposition(|&c| c == ' ')
            .filter(|&i| i > 0)
            .map_or(width, |i| i + 1);
        out.push(at..at + cut);
        at += cut;
    }
    if at < line.len() || out.is_empty() {
        out.push(at..line.len());
    }
    out
}

/// Mark the part of row `r`, drawn at `at`, that's in `some`.
pub fn highlight(
    out: &mut Vec<UiRect>,
    at: Vec2,
    cell: Vec2,
    r: &Range<usize>,
    some: &Range<usize>,
) {
    let (from, to) = (some.start.max(r.start), some.end.min(r.end));
    if from < to {
        let min = at + Vec2::new((from - r.start) as f32 * cell.x, 0.0);
        let size = Vec2::new((to - from) as f32 * cell.x, cell.y);
        out.push(UiRect::srgb(min, size, SELECTED, 0.9));
    }
}

/// The room a text's drawn in: from where, with font pixels how big, how many
/// characters across, and how many rows (one: it goes sideways to where it's
/// typed).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub at: Vec2,
    pub px: f32,
    pub across: usize,
    pub rows: usize,
}

/// Draw `text` in `frame`, with the caret and what's selected if it's typed
/// into, and say where it went.
pub fn draw(
    out: &mut Vec<UiRect>,
    frame: Frame,
    text: &[char],
    edit: Option<&Edit>,
    rgb: [f32; 3],
) -> Laid {
    let Frame { at, px, .. } = frame;
    let across = frame.across.max(2);
    let cell = ui::CELL * px;
    let len = text.len();
    let caret = edit.map(|e| e.caret(len));
    let was = edit.map_or(0, |e| e.laid.first);
    // (With room for the caret after a full row.)
    let (all, first) = if frame.rows <= 1 {
        let least = caret.map_or(0, |c| (c + 1).saturating_sub(across));
        // No room's left empty after a text that goes on before it.
        let most = caret.map_or(0, |c| c.min((len + 1).saturating_sub(across)));
        let first = was.min(most).max(least);
        let shown = first..len.min(first + across);
        (Vec::from([shown]), first)
    } else {
        let mut all = Vec::new();
        let mut from = 0;
        for part in text.split(|&c| c == '\n') {
            let rows = pieces(part, across - 1).into_iter();
            all.extend(rows.map(|r| from + r.start..from + r.end));
            from += part.len() + 1;
        }
        let row = caret.map_or(0, |c| row_of(&all, c));
        let least = (row + 1).saturating_sub(frame.rows);
        let most = row.min(all.len().saturating_sub(frame.rows));
        (all, was.min(most).max(least))
    };
    let skip = if frame.rows <= 1 { 0 } else { first };
    let some = edit.map_or(0..0, |e| e.selected(len));
    let caret_row = caret.map(|c| row_of(&all, c));
    let mut rows = Vec::new();
    for (k, r) in all.iter().enumerate().skip(skip).take(frame.rows.max(1)) {
        let at = at + Vec2::Y * ((k - skip) as f32 * cell.y);
        highlight(out, at, cell, r, &some);
        let shown: String = text[r.clone()].iter().collect();
        ui::plain_text(out, at, &shown, px, rgb);
        if let (Some(c), true) = (caret, caret_row == Some(k))
            && edit.is_some_and(Edit::is_blink)
        {
            let at = at + Vec2::new((c - r.start) as f32 * cell.x - px, 0.0);
            out.push(UiRect::srgb(at, Vec2::new(px, cell.y), CARET, 1.0));
        }
        rows.push((at, r.clone()));
    }
    Laid { rows, cell, first }
}

/// The row that character `i` is in, or the caret before it.
fn row_of(rows: &[Range<usize>], i: usize) -> usize {
    rows.iter().rposition(|r| r.start <= i).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        most: 40,
        lines: false,
    };
    const LINES: Room = Room {
        lines: true,
        ..ROOM
    };
    const NONE: Mods = Mods {
        control: false,
        shift: false,
    };
    const CONTROL: Mods = Mods {
        control: true,
        shift: false,
    };
    const SHIFT: Mods = Mods {
        control: false,
        shift: true,
    };

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn string(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn what_is_selected_is_copied_cut_and_typed_over() {
        let mut t = chars("New world");
        let mut e = Edit::all();
        let key = |e: &mut Edit, t: &mut Vec<char>, code, typed, mods| {
            e.key(t, Some(code), typed, mods, ROOM)
        };
        let all = Typed::Copy("New world".into());
        assert_eq!(key(&mut e, &mut t, KeyCode::KeyC, None, CONTROL), all);
        key(&mut e, &mut t, KeyCode::KeyM, Some("m"), NONE);
        assert_eq!(string(&t), "m");
        e.insert(&mut t, "y castle\r\nby\tme\n", ROOM);
        assert_eq!(string(&t), "my castle by me");
        for _ in 0..2 {
            key(&mut e, &mut t, KeyCode::ArrowLeft, None, SHIFT);
        }
        let cut = key(&mut e, &mut t, KeyCode::KeyX, None, CONTROL);
        assert_eq!(
            (cut, string(&t)),
            (Typed::Copy("me".into()), "my castle by ".into())
        );
        assert_eq!(
            key(&mut e, &mut t, KeyCode::KeyV, None, CONTROL),
            Typed::Paste
        );
        assert_eq!(
            key(&mut e, &mut t, KeyCode::Enter, None, SHIFT),
            Typed::NotOurs
        );
        e.insert(&mut t, &"x".repeat(100), ROOM);
        assert_eq!(t.len(), ROOM.most);
    }

    #[test]
    fn the_mouse_picks_a_place_a_stretch_a_word_and_all() {
        let t = chars("one two three");
        let mut e = Edit::at_end();
        let frame = Frame {
            at: Vec2::new(100.0, 50.0),
            px: 2.0,
            across: 30,
            rows: 1,
        };
        let mut out = Vec::new();
        e.lay(draw(&mut out, frame, &t, Some(&e), [1.0; 3]));
        let at = |i: usize| Vec2::new(100.0 + 12.0 * i as f32 + 1.0, 60.0);
        e.press(&t, at(1), false);
        e.drag(at(5));
        e.release();
        e.drag(at(9));
        assert_eq!(e.selection(&t).as_deref(), Some("ne t"));
        e.press(&t, at(9), true);
        assert_eq!(e.selection(&t).as_deref(), Some("ne two t"));
        for want in [None, Some("two"), Some("one two three")] {
            e.press(&t, at(5), false);
            e.release();
            assert_eq!(e.selection(&t).as_deref(), want);
        }
    }

    #[test]
    fn a_long_line_shows_where_it_is_typed() {
        let t = chars(&"abcdefghij".repeat(5));
        let frame = Frame {
            at: Vec2::ZERO,
            px: 1.0,
            across: 20,
            rows: 1,
        };
        let mut e = Edit::at_end();
        let shown = |e: &mut Edit| {
            let laid = draw(&mut Vec::new(), frame, &t, Some(e), [1.0; 3]);
            e.lay(laid);
            e.laid.rows[0].1.clone()
        };
        assert_eq!(shown(&mut e), 31..50);
        // Going back, what shows stays till the caret would leave it.
        e.go(35, false);
        assert_eq!(shown(&mut e), 31..50);
        e.go(10, false);
        assert_eq!(shown(&mut e), 10..30);
        // Not typed into, it shows how it starts.
        assert_eq!(
            draw(&mut Vec::new(), frame, &t, None, [1.0; 3]).rows[0].1,
            0..20
        );
    }

    #[test]
    fn the_caret_goes_up_and_down_between_lines() {
        let mut t = chars("first line\nab\nthe third");
        let mut e = Edit::at_end();
        e.go(5, false);
        let mut go = |e: &mut Edit, code| {
            e.key(&mut t, Some(code), None, NONE, LINES);
            e.caret(usize::MAX)
        };
        assert_eq!(go(&mut e, KeyCode::ArrowDown), 13);
        assert_eq!(go(&mut e, KeyCode::ArrowDown), 16);
        assert_eq!(go(&mut e, KeyCode::End), 23);
        assert_eq!(go(&mut e, KeyCode::ArrowDown), 23);
        assert_eq!(go(&mut e, KeyCode::Home), 14);
        assert_eq!(go(&mut e, KeyCode::ArrowUp), 11);
        assert_eq!(go(&mut e, KeyCode::ArrowUp), 0);
        e.key(&mut t, Some(KeyCode::Enter), None, SHIFT, LINES);
        assert_eq!(t[0], '\n');
    }

    /// On a French keyboard A is where others have Q; a Russian one has
    /// neither.
    #[test]
    fn shortcuts_go_by_the_letter_on_the_key() {
        let key = |c: &str| Key::Character(c.into());
        assert_eq!(meant(&key("a"), Some(KeyCode::KeyQ)), Some(KeyCode::KeyA));
        assert_eq!(meant(&key("q"), Some(KeyCode::KeyA)), None);
        assert_eq!(meant(&key("ф"), Some(KeyCode::KeyA)), Some(KeyCode::KeyA));
        let left = Key::Named(NamedKey::ArrowLeft);
        assert_eq!(
            meant(&left, Some(KeyCode::Numpad4)),
            Some(KeyCode::ArrowLeft)
        );
    }
}
