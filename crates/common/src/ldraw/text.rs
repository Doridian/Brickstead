//! What a file says: its models, and the lines of each that put something
//! somewhere.

use std::collections::HashMap;

use glam::{DMat3, DVec3};

use super::{Error, MAX_VISITS, colours};
use crate::plan::MAX_BRICKS;
use crate::shape::Colour;

/// No number in a file that's further from nought than this means anything.
const FAR: f64 = 1e6;

/// A line that puts part or model `what` at a place.
#[derive(Clone, Debug)]
pub(super) struct Put {
    pub colour: u32,
    pub at: DVec3,
    pub turn: DMat3,
    /// In small letters, folders with `/`.
    pub what: String,
}

/// One of the models in a file, or a part that it brings along.
#[derive(Default, Debug)]
pub(super) struct Model {
    pub puts: Vec<Put>,
    /// It says it's a part, or it's drawn of surfaces.
    pub is_part: bool,
}

pub(super) struct Models {
    /// The first is what the file's of.
    pub all: Vec<Model>,
    by_name: HashMap<String, usize>,
    /// Colours it has of its own.
    own: HashMap<u32, Colour>,
}

impl Models {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut out = Self {
            all: Vec::new(),
            by_name: HashMap::new(),
            own: HashMap::new(),
        };
        // Which model lines are for: before a file in it starts, one with no
        // name, and between files none.
        let mut into = None;
        let (mut named, mut lines, mut puts) = (false, 0usize, 0usize);
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            let (kind, rest) = word(line);
            match kind {
                "0" => {
                    let (what, more) = word(rest);
                    match what {
                        "FILE" => {
                            if !named {
                                // (What was before the first is no model.)
                                out.all.clear();
                                named = true;
                            }
                            if out.all.len() > MAX_BRICKS {
                                return Err(Error::TooBig);
                            }
                            out.all.push(Model::default());
                            into = Some(out.all.len() - 1);
                            let of = out.by_name.entry(tidy(more));
                            of.or_insert(out.all.len() - 1);
                        }
                        "NOFILE" => into = None,
                        "!COLOUR" => out.colour(more),
                        "!LDRAW_ORG" => {
                            let kind = word(more).0.to_ascii_lowercase();
                            let part = ["part", "subpart", "primitive", "shortcut"]
                                .iter()
                                .any(|p| kind.trim_start_matches("unofficial_").starts_with(p));
                            if let Some(m) = into.and_then(|i| out.all.get_mut(i)) {
                                m.is_part |= part;
                            }
                        }
                        _ => {}
                    }
                    lines += 1;
                }
                "1" | "3" | "4" => {
                    if !named && into.is_none() {
                        out.all.push(Model::default());
                        into = Some(0);
                    }
                    let Some(m) = into.and_then(|i| out.all.get_mut(i)) else {
                        continue;
                    };
                    if kind != "1" {
                        m.is_part = true;
                    } else if let Some(put) = put(rest) {
                        m.puts.push(put);
                        puts += 1;
                        if puts > 2 * MAX_VISITS {
                            return Err(Error::TooBig);
                        }
                    }
                    lines += 1;
                }
                _ => {}
            }
        }
        // (Something else altogether may have a few lines that look so.)
        if lines == 0 || out.all.is_empty() {
            return Err(Error::NotOne);
        }
        if out.all.iter().all(|m| m.puts.is_empty()) {
            return Err(Error::Empty);
        }
        Ok(out)
    }

    /// The model called `name` that comes with the file.
    pub fn named(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    /// Ours for colour `code`.
    pub fn colour_of(&self, code: u32) -> Option<Colour> {
        colours::ours(code).or_else(|| self.own.get(&code).copied())
    }

    /// `!COLOUR Name CODE 1 VALUE #112233 EDGE #445566 ALPHA 128`.
    fn colour(&mut self, line: &str) {
        let words: Vec<&str> = line.split_whitespace().take(32).collect();
        let after = |what: &str| {
            let k = words.iter().position(|w| w.eq_ignore_ascii_case(what))?;
            words.get(k + 1).copied()
        };
        let rgb = || {
            let hex = after("VALUE")?
                .trim_start_matches('#')
                .trim_start_matches("0x");
            u32::from_str_radix(hex, 16).ok()
        };
        let code = after("CODE").and_then(|c| c.parse().ok());
        if let (Some(code), Some(rgb)) = (code, rgb()) {
            let [_, r, g, b] = u32::to_be_bytes(rgb);
            let clear = after("ALPHA").and_then(|a| a.parse().ok());
            let clear = clear.is_some_and(|a: u32| a < 250);
            self.own.insert(code, colours::nearest([r, g, b], clear));
        }
    }
}

/// The first word of `s`, and what's after it.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    s.split_once(char::is_whitespace).unwrap_or((s, ""))
}

fn tidy(name: &str) -> String {
    name.trim()
        .trim_matches('"')
        .to_lowercase()
        .replace('\\', "/")
}

/// The rest of a line that puts something: `colour x y z a b c d e f g h i
/// name`. None if it isn't quite one.
fn put(mut rest: &str) -> Option<Put> {
    let mut next = || {
        let (w, r) = word(rest);
        rest = r;
        w
    };
    let colour = colour(next())?;
    let mut n = [0.0; 12];
    for v in &mut n {
        let x: f64 = next().parse().ok()?;
        *v = (x.abs() <= FAR).then_some(x)?;
    }
    let what = tidy(rest);
    (!what.is_empty()).then(|| Put {
        colour,
        at: DVec3::new(n[0], n[1], n[2]),
        turn: DMat3::from_cols_array(&[n[3], n[6], n[9], n[4], n[7], n[10], n[5], n[8], n[11]]),
        what,
    })
}

/// A colour's number, which may be written as `0x2FF0000`.
fn colour(s: &str) -> Option<u32> {
    let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"));
    match hex.or_else(|| s.strip_prefix('#')) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}
