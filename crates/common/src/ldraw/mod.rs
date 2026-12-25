//! LDraw, the open form that programs for real brick models share: reading
//! `.ldr` and `.mpd` files, and BrickLink Studio's `.io`, into a plan, and
//! writing a plan as one. (docs/building.md §4; the form itself is told of
//! at ldraw.org/article/218.)
//!
//! A line of such a file puts a part, or another model in the same file, at
//! a place, turned by a matrix, in a colour. Its y points down and a stud is
//! 20 of its units, a plate 8: twice ours. So (x, y, z) there is (x, -y, -z)
//! / 2 here.
//!
//! Files come from anywhere: nothing in here may take long, or a lot of
//! memory, whatever's in one.

mod archive;
mod colours;
mod parts;
mod place;
#[cfg(test)]
mod tests;
mod text;
mod write;

use std::collections::BTreeMap;

use thiserror::Error;

use crate::plan::{MAX_BRICKS, Plan, clean_name};
use crate::shape::ShapeRegistry;

/// The most that a model's text may be, unpacked or not.
pub const MAX_TEXT: usize = 16 << 20;
/// How deep models may be in models.
const MAX_DEPTH: usize = 32;
/// The most lines that are followed, those of a model every time it's used.
const MAX_VISITS: usize = 200_000;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("this isn't an LDraw model")]
    NotOne,
    #[error("this file is damaged")]
    Broken,
    #[error("this file is locked: open it in Studio and export it as LDraw")]
    Locked,
    #[error("there's no model in this file")]
    NoModel,
    #[error("this model is too big: {MAX_BRICKS} pieces and 640 studs are the most")]
    TooBig,
    #[error("a model in this file is part of itself")]
    Loop,
    #[error("there's nothing in this model that we've pieces like")]
    Empty,
}

/// How a model came in, by its parts' numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// How many parts became a piece just like them.
    pub came: u32,
    /// Those made of plain pieces instead, as we've none like them.
    pub plain: BTreeMap<String, u32>,
    /// Those left out as we've nothing like them,
    pub unknown: BTreeMap<String, u32>,
    /// as they're turned some way that ours can't be,
    pub askew: BTreeMap<String, u32>,
    /// or as they'd be inside others here.
    pub inside: BTreeMap<String, u32>,
    /// Colours not known, by their numbers, for which there's grey: how many
    /// parts were of each.
    pub colours: BTreeMap<u32, u32>,
}

fn total(of: &BTreeMap<String, u32>) -> u32 {
    of.values().sum()
}

/// The first few of `of`, most first, as a player's told.
fn list(of: &BTreeMap<String, u32>) -> String {
    const SHOWN: usize = 4;
    let mut all: Vec<_> = of.iter().collect();
    all.sort_by_key(|&(name, n)| (std::cmp::Reverse(*n), name));
    let mut said: Vec<_> = (all.iter().take(SHOWN))
        .map(|(name, n)| match **n {
            1 => (*name).clone(),
            n => format!("{name} (x{n})"),
        })
        .collect();
    if all.len() > SHOWN {
        said.push(format!("{} more kinds", all.len() - SHOWN));
    }
    said.join(", ")
}

impl Report {
    /// How many parts were left out altogether.
    pub fn left_out(&self) -> u32 {
        total(&self.unknown) + total(&self.askew) + total(&self.inside)
    }

    /// What to tell a player, a line for each thing: none if all's there as
    /// it was.
    pub fn say(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (what, of) in [
            ("Made of plain pieces", &self.plain),
            ("Left out, no piece like it", &self.unknown),
            ("Left out, at an angle", &self.askew),
            ("Left out, inside others", &self.inside),
        ] {
            if !of.is_empty() {
                out.push(format!("{what} ({}): parts {}", total(of), list(of)));
            }
        }
        if !self.colours.is_empty() {
            let n: u32 = self.colours.values().sum();
            out.push(format!("In grey for a colour not known: {n}"));
        }
        out
    }
}

/// The model in the file `data` called `name`, and how it came in.
pub fn read(name: &str, data: &[u8], reg: &ShapeRegistry) -> Result<(Plan, Report), Error> {
    let unpacked;
    let bytes = if data.starts_with(archive::MAGIC) {
        unpacked = archive::unpack(data, &["model.ldr", "modelv1.ldr", "model2.ldr"])?;
        &unpacked
    } else {
        data
    };
    if bytes.len() > MAX_TEXT {
        return Err(Error::TooBig);
    }
    let text = String::from_utf8_lossy(bytes);
    let models = text::Models::parse(&text)?;
    let (bricks, report) = place::place(&models, reg)?;
    let end = name.rfind(['/', '\\']).map_or(0, |k| k + 1);
    let stem = name[end..].rsplit_once('.').map_or(&name[end..], |s| s.0);
    let plan = Plan {
        name: clean_name(stem),
        loose: false,
        bricks,
        cables: Vec::new(),
    };
    Ok((plan, report))
}

pub use write::write;
