//! Chat: messages from the server (players' lines and who joined or left)
//! and the line being typed. Recent messages show over the hotbar and fade.
//! Opened, it's a panel with what was said before and a line to type in,
//! and the mouse is free: it selects text in either to copy.

use std::collections::VecDeque;
use std::ops::Range;

use brickstead_common::protocol::CHAT_MAX;
use glam::Vec2;
use web_time::{Duration, Instant};
use winit::keyboard::KeyCode;

use crate::ui::edit::{Edit, Mods, Room, Typed, highlight, pieces, word_at};
use crate::ui::{self, UiRect};

/// Messages kept, and lines typed; lines drawn at once over the hotbar, and
/// characters a line.
const KEEP: usize = 500;
pub const LINES: usize = 12;
pub const LINE_CHARS: usize = 96;
/// Characters a line over the hotbar wraps at (or sooner where there's no
/// room, but no sooner than the narrowest), and how many of them a
/// message takes at most there.
const WRAP: usize = 64;
const NARROWEST: usize = 20;
const SHOWN_EACH: usize = 6;
/// How far from the left they start, and how wide a character is, as
/// `overlay.wgsl` draws them.
const LEFT: f32 = 10.0;
const CELL_PX: f32 = 12.0;
/// How long a message shows, and how long of that it fades for.
const SHOW: Duration = Duration::from_secs(12);
const FADE: Duration = Duration::from_secs(3);
/// The open panel: most characters across, and rows of the line typed.
const WIDE: usize = 90;
const TYPED_ROWS: usize = 6;
/// Two clicks this close together pick a word.
const DOUBLE: Duration = Duration::from_millis(400);

/// Where in the text: a message (counted from the first ever, so it stays
/// the same one as more come), or the line being typed; and before which of
/// its characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Said(usize, usize),
    Typed(usize),
}

/// What may be typed: one line.
const ROOM: Room = Room {
    most: CHAT_MAX,
    lines: false,
};

/// The line being typed.
#[derive(Default)]
struct Typing {
    text: Vec<char>,
    edit: Edit,
}

/// A row of text in the panel, as last drawn: where, which characters.
struct Row {
    at: Vec2,
    /// The message, or none for the line typed.
    said: Option<usize>,
    chars: Range<usize>,
}

/// What a key asks of whoever has the clipboard, or to send the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Nothing,
    Copy(String),
    Paste,
    Send(String),
    Close,
}

#[derive(Default)]
pub struct Chat {
    log: VecDeque<(Instant, String)>,
    /// How many messages have been dropped from its start.
    dropped: usize,
    typing: Option<Typing>,
    /// Messages selected from and to: only while nothing typed is.
    picked: Option<(Place, Place)>,
    /// The mouse, where it is and whether it's selecting; the last click.
    pub cursor: Option<Vec2>,
    dragging: bool,
    clicked: Option<(Instant, Place)>,
    /// How many rows up from the latest the panel shows.
    scroll: usize,
    rows: Vec<Row>,
    /// A character's size, as last drawn.
    cell: Vec2,
    /// Lines typed before, the latest last; which of them is being typed
    /// again (counting back from the latest), and what was there before.
    said: Vec<String>,
    recalled: usize,
    draft: String,
}

impl Chat {
    pub fn push(&mut self, line: String) {
        log::info!("chat: {line}");
        self.log.push_back((Instant::now(), line));
        if self.log.len() > KEEP {
            self.log.pop_front();
            self.dropped += 1;
        }
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Open the panel to type a line.
    pub fn open(&mut self) {
        self.typing = Some(Typing::default());
        self.scroll = 0;
        self.picked = None;
    }

    /// Shut it; the line typed, if any.
    pub fn close(&mut self) -> Option<String> {
        let line: String = self.typing.take()?.text.into_iter().collect();
        self.recalled = 0;
        self.dragging = false;
        self.picked = None;
        let line = line.trim();
        (!line.is_empty()).then(|| line.to_string())
    }

    /// Shut it and send the line: it's kept to be typed again.
    fn send(&mut self) -> Option<String> {
        let line = self.close()?;
        if self.said.last() != Some(&line) {
            self.said.push(line.clone());
            if self.said.len() > KEEP {
                self.said.remove(0);
            }
        }
        Some(line)
    }

    /// Type `text`, over what's selected. Lines pasted become one.
    pub fn type_text(&mut self, text: &str) {
        self.picked = None;
        if let Some(t) = &mut self.typing {
            t.edit.insert(&mut t.text, text, ROOM);
        }
    }

    /// A key pressed while the panel's open, with the text it types.
    pub fn key(&mut self, code: Option<KeyCode>, text: Option<&str>, mods: Mods) -> Ask {
        let page = self.rows.iter().filter(|r| r.said.is_some()).count().max(2) - 1;
        let picked = self.selection().filter(|_| self.picked.is_some());
        let Some(t) = &mut self.typing else {
            return Ask::Nothing;
        };
        match code {
            Some(KeyCode::Enter | KeyCode::NumpadEnter) => {
                return self.send().map_or(Ask::Close, Ask::Send);
            }
            Some(KeyCode::Escape) => {
                self.close();
                return Ask::Close;
            }
            Some(KeyCode::ArrowUp) => self.recall(true),
            Some(KeyCode::ArrowDown) => self.recall(false),
            Some(KeyCode::PageUp) => {
                self.scroll += page;
                return Ask::Nothing;
            }
            Some(KeyCode::PageDown) => {
                self.scroll = self.scroll.saturating_sub(page);
                return Ask::Nothing;
            }
            _ => {
                // (What was said can be copied, but not cut.)
                if let Some(said) = picked
                    && let (true, Some(KeyCode::KeyC | KeyCode::KeyX | KeyCode::Insert))
                    | (_, Some(KeyCode::Copy | KeyCode::Cut)) = (mods.control, code)
                {
                    return Ask::Copy(said);
                }
                match t.edit.key(&mut t.text, code, text, mods, ROOM) {
                    Typed::NotOurs => return Ask::Nothing,
                    Typed::Copy(text) => return Ask::Copy(text),
                    Typed::Paste => return Ask::Paste,
                    Typed::Done => {}
                }
            }
        }
        self.picked = None;
        Ask::Nothing
    }

    /// Put the line said before this one (or, going forward again, after
    /// it) back to be typed.
    fn recall(&mut self, back: bool) {
        let Some(t) = &mut self.typing else {
            return;
        };
        let to = if back {
            (self.recalled + 1).min(self.said.len())
        } else {
            self.recalled.saturating_sub(1)
        };
        if to == self.recalled {
            return;
        }
        if self.recalled == 0 {
            self.draft = t.text.iter().collect();
        }
        self.recalled = to;
        let line = match to {
            0 => std::mem::take(&mut self.draft),
            n => self.said[self.said.len() - n].clone(),
        };
        t.text = line.chars().collect();
        t.edit = Edit::at_end();
    }

    /// The text selected, if any.
    fn selection(&self) -> Option<String> {
        let text = match self.picked {
            Some((a, b)) => {
                let (a, b) = (a.min(b), a.max(b));
                let (Place::Said(from, first), Place::Said(to, last)) = (a, b) else {
                    return None;
                };
                let mut lines = Vec::new();
                for n in from.max(self.dropped)..=to {
                    let (_, line) = self.log.get(n - self.dropped)?;
                    let start = if n == from { first } else { 0 };
                    let end = if n == to { last } else { usize::MAX };
                    let some = line.chars().take(end).skip(start);
                    lines.push(some.collect::<String>());
                }
                lines.join("\n")
            }
            None => {
                let t = self.typing.as_ref()?;
                t.edit.selection(&t.text)?
            }
        };
        (!text.is_empty()).then_some(text)
    }

    /// What's at `at` in the panel, or nearest to it: in a selection begun
    /// in what was said (`Some(true)`) or typed, only there.
    fn place(&self, at: Vec2, within: Option<bool>) -> Option<Place> {
        let rows = self
            .rows
            .iter()
            .filter(|r| within.is_none_or(|said| r.said.is_some() == said));
        let middle = |r: &Row| (r.at.y + self.cell.y / 2.0 - at.y).abs();
        let row = rows.min_by(|a, b| middle(a).total_cmp(&middle(b)))?;
        let col = ((at.x - row.at.x) / self.cell.x).round().max(0.0) as usize;
        let i = (row.chars.start + col).min(row.chars.end);
        Some(match row.said {
            Some(n) => Place::Said(n, i),
            None => Place::Typed(i),
        })
    }

    /// The left button pressed (`shift`: to select on to there), or let go.
    pub fn click(&mut self, pressed: bool, shift: bool) {
        self.dragging = pressed;
        if !pressed {
            return;
        }
        let Some(place) = self.cursor.and_then(|c| self.place(c, None)) else {
            return;
        };
        match place {
            Place::Typed(i) => {
                self.picked = None;
                self.clicked = None;
                if let Some(t) = &mut self.typing {
                    t.edit.press_at(&t.text, i, shift);
                    self.dragging = t.edit.is_dragging();
                }
            }
            Place::Said(n, i) => {
                let again = (self.clicked.replace((Instant::now(), place)))
                    .is_some_and(|(at, p)| p == place && at.elapsed() < DOUBLE);
                let from = self.picked.filter(|_| shift).map_or(place, |p| p.0);
                self.picked = Some((from, place));
                if again && let Some((_, line)) = self.log.get(n - self.dropped) {
                    let line: Vec<char> = line.chars().collect();
                    let w = word_at(&line, i);
                    self.picked = Some((Place::Said(n, w.start), Place::Said(n, w.end)));
                    self.dragging = false;
                }
            }
        }
    }

    /// The mouse moved to `at`.
    pub fn moved(&mut self, at: Vec2) {
        self.cursor = Some(at);
        if !self.dragging {
            return;
        }
        let said = self.picked.is_some();
        match (self.place(at, Some(said)), &mut self.picked) {
            (Some(p @ Place::Said(..)), Some((_, to))) => *to = p,
            (Some(Place::Typed(i)), None) => {
                if let Some(t) = &mut self.typing {
                    t.edit.go(i, true);
                }
            }
            _ => {}
        }
    }

    /// The wheel turned by `lines` (up positive).
    pub fn wheel(&mut self, lines: f32) {
        let by = lines.abs().ceil() as usize * 2;
        self.scroll = if lines > 0.0 {
            self.scroll + by
        } else {
            self.scroll.saturating_sub(by)
        };
    }

    /// The panel, open, in a window `size` pixels big.
    pub fn draw(&mut self, size: Vec2) -> Vec<UiRect> {
        let mut out = Vec::new();
        self.rows.clear();
        let Some(t) = &self.typing else {
            return out;
        };
        let px = (size.y / 320.0).floor().clamp(1.0, 4.0);
        self.cell = ui::CELL * px;
        let (cell, pad) = (self.cell, px * 4.0);
        let across = ((size.x * 0.75 - 2.0 * pad) / cell.x) as usize;
        let across = across.clamp(20, WIDE);
        let width = across as f32 * cell.x + 2.0 * pad;
        let (left, bottom) = (pad, size.y * 0.84);

        // The line typed: the rows round the caret, if there are many.
        let mut typed = pieces(&t.text, across);
        if typed.last().is_none_or(|r| r.len() == across) {
            typed.push(t.text.len()..t.text.len()); // Room for the caret.
        }
        let row_of = |i: usize| typed.iter().rposition(|r| r.start <= i).unwrap_or(0);
        let caret = t.edit.caret(t.text.len());
        let caret_row = row_of(caret);
        let first = (caret_row + 1).saturating_sub(TYPED_ROWS);
        let shown = &typed[first..typed.len().min(first + TYPED_ROWS)];
        let input = Vec2::new(left, bottom - shown.len() as f32 * cell.y - 2.0 * pad);
        let box_size = Vec2::new(width, bottom - input.y);
        out.push(UiRect::srgb(input, box_size, [0.03, 0.04, 0.07], 0.92));
        ui::outline(&mut out, input, box_size, px / 2.0, [0.55, 0.6, 0.8], 1.0);
        let some = t.edit.selected(t.text.len());
        for (k, r) in shown.iter().enumerate() {
            let at = input + Vec2::new(pad, pad + k as f32 * cell.y);
            highlight(&mut out, at, cell, r, &some);
            let text: String = t.text[r.clone()].iter().collect();
            ui::plain_text(&mut out, at, &text, px, [1.0; 3]);
            self.rows.push(Row {
                at,
                said: None,
                chars: r.clone(),
            });
        }
        if t.edit.is_blink() {
            let col = caret - typed[caret_row].start;
            let k = (caret_row - first) as f32;
            let at = input + Vec2::new(pad + col as f32 * cell.x - px, pad + k * cell.y);
            let bar = Vec2::new(px, cell.y);
            out.push(UiRect::srgb(at, bar, [1.0, 0.95, 0.6], 1.0));
        }

        // What was said, the latest at the bottom, as much as there's room
        // for.
        let room = (((input.y - size.y * 0.12) - 2.0 * pad) / cell.y).max(1.0) as usize;
        let mut wanted = self.scroll + room;
        let mut rows: Vec<(usize, Range<usize>)> = Vec::new();
        for (k, (_, line)) in self.log.iter().enumerate().rev() {
            let chars: Vec<char> = line.chars().collect();
            let pieces = pieces(&chars, across);
            wanted = wanted.saturating_sub(pieces.len());
            rows.extend(pieces.into_iter().rev().map(|r| (k + self.dropped, r)));
            if wanted == 0 {
                break;
            }
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(room));
        let rows: Vec<_> = rows.into_iter().skip(self.scroll).take(room).collect();
        let tall = rows.len() as f32 * cell.y + 2.0 * pad;
        let top = Vec2::new(left, input.y - tall);
        if !rows.is_empty() {
            let back = Vec2::new(width, tall);
            out.push(UiRect::srgb(top, back, [0.02, 0.03, 0.05], 0.75));
        }
        let picked = self.picked.map(|(a, b)| (a.min(b), a.max(b)));
        for (k, (n, r)) in rows.into_iter().rev().enumerate() {
            let at = top + Vec2::new(pad, pad + k as f32 * cell.y);
            let line = &self.log[n - self.dropped].1;
            if let Some((Place::Said(from, a), Place::Said(to, b))) = picked
                && (from..=to).contains(&n)
            {
                let start = if n == from { a } else { 0 };
                let end = if n == to { b } else { usize::MAX };
                highlight(&mut out, at, cell, &r, &(start..end));
            }
            let text: String = line.chars().skip(r.start).take(r.len()).collect();
            ui::plain_text(&mut out, at, &text, px, [0.92; 3]);
            self.rows.push(Row {
                at,
                said: Some(n),
                chars: r,
            });
        }
        out
    }

    /// What to draw over the hotbar while the panel's shut, bottom line
    /// first, with each line's opacity. There's `room` for it, in pixels from
    /// the left, and `key` opens the panel.
    pub fn lines(&self, now: Instant, room: f32, key: &str) -> Vec<(String, f32)> {
        let wide = ((room - 2.0 * LEFT) / CELL_PX) as usize;
        let wide = wide.clamp(NARROWEST, WRAP);
        let mut out = Vec::new();
        if self.typing.is_some() {
            return out;
        }
        for (at, line) in self.log.iter().rev() {
            let age = now.saturating_duration_since(*at);
            if age >= SHOW {
                break;
            }
            let alpha = ((SHOW - age).as_secs_f32() / FADE.as_secs_f32()).min(1.0);
            let mut pieces = wrap(line, wide);
            if pieces.len() > SHOWN_EACH {
                pieces.truncate(SHOWN_EACH);
                pieces.push(format!("... ({key} to read the rest)"));
            }
            for piece in pieces.into_iter().rev() {
                out.push((piece, alpha));
            }
            if out.len() >= LINES {
                break;
            }
        }
        out.truncate(LINES);
        out
    }
}

/// `line` in lines of at most `wide` characters.
pub fn wrap(line: &str, wide: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    pieces(&chars, wide)
        .into_iter()
        .map(|r| chars[r].iter().collect::<String>().trim_end().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn typed(c: &Chat) -> String {
        c.typing.as_ref().unwrap().text.iter().collect()
    }

    fn send(c: &mut Chat, line: &str) -> Ask {
        c.open();
        c.type_text(line);
        c.key(Some(KeyCode::Enter), None, NONE)
    }

    #[test]
    fn lines_break_between_words_and_lose_nothing() {
        let line = format!("{} {}", "a".repeat(WRAP - 2), "bbbb");
        assert_eq!(
            wrap(&line, WRAP),
            ["a".repeat(WRAP - 2), "bbbb".to_string()]
        );
        let word = "c".repeat(WRAP + 3);
        assert_eq!(wrap(&word, WRAP), ["c".repeat(WRAP), "ccc".to_string()]);
        assert_eq!(wrap("hi", WRAP), ["hi"]);
        let text: Vec<char> = "some words, and more of  them ".repeat(9).chars().collect();
        let p = pieces(&text, 17);
        assert!(p.windows(2).all(|w| w[0].end == w[1].start));
        assert_eq!((p[0].start, p.last().unwrap().end), (0, text.len()));
        assert!(p.iter().all(|r| (1..=17).contains(&r.len())));
    }

    #[test]
    fn lines_said_come_back_with_the_arrows() {
        let mut chat = Chat::default();
        for line in ["one", "two", "two"] {
            assert_eq!(send(&mut chat, line), Ask::Send(line.into()));
        }
        let up = |c: &mut Chat| c.key(Some(KeyCode::ArrowUp), None, NONE);
        let down = |c: &mut Chat| c.key(Some(KeyCode::ArrowDown), None, NONE);
        chat.open();
        chat.type_text("thr");
        down(&mut chat);
        assert_eq!(typed(&chat), "thr");
        up(&mut chat);
        assert_eq!(typed(&chat), "two");
        up(&mut chat);
        up(&mut chat);
        assert_eq!(typed(&chat), "one");
        down(&mut chat);
        down(&mut chat);
        assert_eq!(typed(&chat), "thr");
        // Changed, it's a line of its own.
        up(&mut chat);
        chat.type_text("!");
        assert_eq!(
            chat.key(Some(KeyCode::Enter), None, NONE),
            Ask::Send("two!".into())
        );
        chat.open();
        up(&mut chat);
        assert_eq!(typed(&chat), "two!");
        assert_eq!(chat.key(Some(KeyCode::Escape), None, NONE), Ask::Close);
        assert!(!chat.is_typing());
    }

    #[test]
    fn long_lines_are_typed_whole_and_edited_anywhere() {
        let mut chat = Chat::default();
        let long = "word ".repeat(400);
        assert_eq!(
            send(&mut chat, &long),
            Ask::Send(long.trim_end().to_string())
        );
        chat.open();
        chat.type_text("brick house");
        chat.key(Some(KeyCode::ArrowLeft), None, CONTROL);
        chat.type_text("red\r\n");
        chat.type_text(" ");
        assert_eq!(typed(&chat), "brick red house");
        chat.key(Some(KeyCode::Home), None, SHIFT);
        assert_eq!(
            chat.key(Some(KeyCode::KeyC), Some("\u{3}"), CONTROL),
            Ask::Copy("brick red ".into())
        );
        chat.type_text("a\nb ");
        assert_eq!(typed(&chat), "a b house");
        chat.key(Some(KeyCode::KeyA), None, CONTROL);
        assert_eq!(
            chat.key(Some(KeyCode::KeyX), None, CONTROL),
            Ask::Copy("a b house".into())
        );
        assert_eq!(typed(&chat), "");
        assert_eq!(chat.key(Some(KeyCode::KeyV), None, CONTROL), Ask::Paste);
        assert_eq!(chat.key(Some(KeyCode::KeyC), None, CONTROL), Ask::Nothing);
        chat.type_text("one two");
        chat.key(Some(KeyCode::Backspace), None, CONTROL);
        assert_eq!(typed(&chat), "one ");
        chat.key(Some(KeyCode::Home), None, NONE);
        chat.key(Some(KeyCode::Delete), None, NONE);
        assert_eq!(typed(&chat), "ne ");
    }

    #[test]
    fn the_mouse_selects_what_was_said_and_typed() {
        let mut chat = Chat::default();
        chat.push("Ann: hello there".into());
        chat.push("Bob: general".into());
        chat.open();
        chat.type_text("typed here");
        assert!(!chat.draw(Vec2::new(1280.0, 800.0)).is_empty());
        let cell = chat.cell;
        // Just inside character `i` of the row that says `text`.
        let spot = |c: &Chat, said: Option<usize>, i: usize| {
            let r = c.rows.iter().find(|r| r.said == said).unwrap();
            r.at + Vec2::new(i as f32 * cell.x + 1.0, cell.y / 2.0)
        };
        let copied = |c: &mut Chat| c.key(Some(KeyCode::KeyC), None, CONTROL);
        // Dragged from one message into the next.
        let (from, to) = (spot(&chat, Some(0), 5), spot(&chat, Some(1), 3));
        chat.moved(from);
        chat.click(true, false);
        chat.moved(to);
        chat.click(false, false);
        assert_eq!(copied(&mut chat), Ask::Copy("hello there\nBob".into()));
        // More said meanwhile doesn't change what's selected.
        for _ in 0..KEEP - 2 {
            chat.push("spam".into());
        }
        assert_eq!(copied(&mut chat), Ask::Copy("hello there\nBob".into()));
        // In the line typed, a word with two clicks.
        chat.moved(spot(&chat, None, 7));
        chat.click(true, false);
        chat.click(false, false);
        chat.click(true, false);
        assert_eq!(copied(&mut chat), Ask::Copy("here".into()));
        chat.type_text("over");
        assert_eq!(typed(&chat), "typed over");
    }

    #[test]
    fn recent_lines_show_newest_first_and_long_ones_wrap() {
        let mut chat = Chat::default();
        chat.push("player 1 joined".into());
        chat.push("x".repeat(WRAP + 5));
        let lines = chat.lines(Instant::now(), 1280.0, "T");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].0, "x".repeat(5));
        assert_eq!(lines[1].0.len(), WRAP);
        assert_eq!(lines[2].0, "player 1 joined");
        assert!(lines.iter().all(|l| l.1 == 1.0));
        // Very long ones show how they start.
        chat.push("y".repeat(CHAT_MAX));
        let lines = chat.lines(Instant::now(), 1280.0, "T");
        assert!(lines[0].0.starts_with("..."));
        assert_eq!(lines[SHOWN_EACH + 1].0, "x".repeat(5));
        // Long after, nothing shows; nor over the open panel.
        assert!(chat.lines(Instant::now() + SHOW, 1280.0, "T").is_empty());
        chat.open();
        assert!(chat.lines(Instant::now(), 1280.0, "T").is_empty());
    }

    #[test]
    fn lines_break_where_the_room_ends() {
        let mut chat = Chat::default();
        chat.push("hold Break to mine, and build with Place".into());
        let lines = chat.lines(Instant::now(), 320.0, "T");
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| l.0.len() <= 25), "{lines:?}");
    }
}
