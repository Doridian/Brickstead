//! Chat: messages from the server (players' lines and who joined or left)
//! and the line being typed. Recent messages show over the hotbar and fade;
//! while typing, the history shows in full.

use std::collections::VecDeque;
use web_time::{Duration, Instant};

/// Messages kept, lines drawn at once, and characters a line.
const KEEP: usize = 50;
pub const LINES: usize = 12;
pub const LINE_CHARS: usize = 96;
/// Longest line typed; the server cuts longer ones too.
pub const MAX_TYPED: usize = 100;
/// Characters a drawn line wraps at.
const WRAP: usize = 64;
/// How long a message shows, and how long of that it fades for.
const SHOW: Duration = Duration::from_secs(12);
const FADE: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Chat {
    log: VecDeque<(Instant, String)>,
    /// The line being typed and when typing started, while typing.
    typing: Option<(String, Instant)>,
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
        }
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Start typing a line.
    pub fn open(&mut self) {
        self.typing = Some((String::new(), Instant::now()));
    }

    /// Stop typing; the line typed, if any.
    pub fn close(&mut self) -> Option<String> {
        let (line, _) = self.typing.take()?;
        self.recalled = 0;
        let line = line.trim();
        (!line.is_empty()).then(|| line.to_string())
    }

    /// Stop typing and send the line: it's kept to be typed again.
    pub fn send(&mut self) -> Option<String> {
        let line = self.close()?;
        if self.said.last() != Some(&line) {
            self.said.push(line.clone());
            if self.said.len() > KEEP {
                self.said.remove(0);
            }
        }
        Some(line)
    }

    /// Put the line said before this one (or, going forward again, after
    /// it) back to be typed.
    pub fn recall(&mut self, back: bool) {
        let Some((line, _)) = &mut self.typing else {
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
            self.draft = line.clone();
        }
        self.recalled = to;
        *line = match to {
            0 => std::mem::take(&mut self.draft),
            n => self.said[self.said.len() - n].clone(),
        };
    }

    /// Type `text` (control characters are left out).
    pub fn type_text(&mut self, text: &str) {
        if let Some((line, _)) = &mut self.typing {
            for c in text.chars().filter(|c| !c.is_control()) {
                if line.chars().count() < MAX_TYPED {
                    line.push(c);
                }
            }
        }
    }

    pub fn backspace(&mut self) {
        if let Some((line, _)) = &mut self.typing {
            line.pop();
        }
    }

    /// What to draw, bottom line first, with each line's opacity.
    pub fn lines(&self, now: Instant) -> Vec<(String, f32)> {
        let mut out = Vec::new();
        if let Some((t, since)) = &self.typing {
            // A blinking cursor; the start of a long line scrolls away.
            let on = now.saturating_duration_since(*since).as_millis() % 1000 < 500;
            let cursor = if on { "_" } else { " " };
            let skip = t.chars().count().saturating_sub(WRAP - 3);
            let shown: String = t.chars().skip(skip).collect();
            out.push((format!("> {shown}{cursor}"), 1.0));
        }
        for (at, line) in self.log.iter().rev() {
            let alpha = if self.typing.is_some() {
                1.0
            } else {
                let age = now.saturating_duration_since(*at);
                if age >= SHOW {
                    break;
                }
                ((SHOW - age).as_secs_f32() / FADE.as_secs_f32()).min(1.0)
            };
            for piece in wrap(line).into_iter().rev() {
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

/// `line` in pieces of at most `WRAP` characters, broken at spaces where
/// a word fits.
fn wrap(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest: Vec<char> = line.chars().collect();
    while rest.len() > WRAP {
        let cut = rest[..=WRAP]
            .iter()
            .rposition(|&c| c == ' ')
            .filter(|&i| i > 0)
            .unwrap_or(WRAP);
        out.push(rest[..cut].iter().collect());
        let skip = if rest.get(cut) == Some(&' ') {
            cut + 1
        } else {
            cut
        };
        rest.drain(..skip);
    }
    out.push(rest.into_iter().collect());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_break_between_words() {
        let line = format!("{} {}", "a".repeat(WRAP - 2), "bbbb");
        assert_eq!(wrap(&line), ["a".repeat(WRAP - 2), "bbbb".to_string()]);
        let word = "c".repeat(WRAP + 3);
        assert_eq!(wrap(&word), ["c".repeat(WRAP), "ccc".to_string()]);
        assert_eq!(wrap("hi"), ["hi"]);
    }

    #[test]
    fn lines_said_come_back_with_the_arrows() {
        let mut chat = Chat::default();
        for line in ["one", "two", "two"] {
            chat.open();
            chat.type_text(line);
            assert_eq!(chat.send().as_deref(), Some(line));
        }
        let typed = |c: &Chat| c.typing.as_ref().unwrap().0.clone();
        chat.open();
        chat.type_text("thr");
        chat.recall(false);
        assert_eq!(typed(&chat), "thr");
        chat.recall(true);
        assert_eq!(typed(&chat), "two");
        chat.recall(true);
        chat.recall(true);
        assert_eq!(typed(&chat), "one");
        chat.recall(false);
        chat.recall(false);
        assert_eq!(typed(&chat), "thr");
        // Changed, it's a line of its own.
        chat.recall(true);
        chat.type_text("!");
        assert_eq!(chat.send().as_deref(), Some("two!"));
        chat.open();
        chat.recall(true);
        assert_eq!(typed(&chat), "two!");
    }

    #[test]
    fn recent_lines_show_newest_first_and_long_ones_wrap() {
        let mut chat = Chat::default();
        chat.push("player 1 joined".into());
        chat.push("x".repeat(WRAP + 5));
        let lines = chat.lines(Instant::now());
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].0, "x".repeat(5));
        assert_eq!(lines[1].0.len(), WRAP);
        assert_eq!(lines[2].0, "player 1 joined");
        assert!(lines.iter().all(|l| l.1 == 1.0));
        // Long after, nothing shows unless typing.
        let later = Instant::now() + SHOW;
        assert!(chat.lines(later).is_empty());
        chat.open();
        chat.type_text("hi\n");
        let lines = chat.lines(later);
        assert!(lines[0].0.starts_with("> hi"));
        assert_eq!(lines.len(), 4);
        assert_eq!(chat.close().as_deref(), Some("hi"));
        assert!(!chat.is_typing());
    }
}
