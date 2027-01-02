//! What packs add to a world (docs/packs.md): plain numbers, models and
//! sounds, never code. A server reads them from the world's folder, where
//! people write them as they like, and sends them in the forms here, which
//! both sides check alike ([`checked`]): a client takes nothing on trust.

use bitcode::{Decode, Encode};

use crate::colour;
use crate::shape::Colour;

pub mod model;
pub mod sound;

pub use model::Grips;

/// Most things of all packs of a world together.
pub const THINGS: usize = 64;
/// Most bytes their models and sounds come to, all together.
pub const BYTES: usize = 1 << 20;
/// Of a file that's being sent, as many bytes go in one message: on a slow
/// line an edit has at most this to wait for.
pub const PIECE: usize = 16 << 10;
/// Longest title, in characters.
pub const TITLE: usize = 32;
/// Most sounds in a pack or made by mods, and takes of one.
pub const SOUNDS: usize = 64;
pub const TAKES: usize = 8;
/// Most colours in a recipe.
const COLOURS: usize = 12;
/// Most boxes in an outline.
pub const BOXES: usize = 32;

/// What a file is known by: the SHA-256 of what's in it.
pub type Hash = [u8; 32];

pub fn hash(bytes: &[u8]) -> Hash {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}

/// A thing to have in hand. Lengths are in units, angles in radians.
#[derive(Clone, Debug, PartialEq, Encode, Decode)]
pub struct Held {
    /// `pack:thing`, as bags and hotbars have it.
    pub name: String,
    /// What it's called.
    pub title: String,
    /// What it's made with, by colour; if nothing, it isn't made.
    pub recipe: Vec<(u16, u32)>,
    /// Its outline, for the inventory and until its model's there.
    pub boxes: Vec<([u8; 3], [u8; 3], u16)>,
    /// Its model ([`model::faces`]).
    pub model: Hash,
    pub grips: Grips,
    pub fires: Option<Fires>,
}

/// A thing that fires bolts.
#[derive(Clone, Debug, PartialEq, Encode, Decode)]
pub struct Fires {
    /// So many a second, at most.
    pub pace: f32,
    /// Goes on while the button's down.
    pub auto: bool,
    /// How far off they go, from the hip and aimed.
    pub spread: f32,
    pub aimed: f32,
    /// How far up it throws the view.
    pub kick: f32,
    pub sound: Option<Sounds>,
    pub heat: Option<Heats>,
    pub bolt: Bolt,
    pub hits: Hits,
}

/// How hot it gets, of 1. There it fires no more, till it's down to `again`.
#[derive(Clone, Debug, PartialEq, Encode, Decode)]
pub struct Heats {
    /// By each shot.
    pub shot: f32,
    /// How much it loses in a second.
    pub cools: f32,
    pub again: f32,
    /// Made as it gets too hot.
    pub sound: Option<Sounds>,
}

#[derive(Clone, Copy, Debug, PartialEq, Encode, Decode)]
pub struct Bolt {
    /// In a second.
    pub speed: f32,
    pub reach: f32,
    pub long: f32,
    pub thick: f32,
    pub colour: u16,
    /// How far it lights things; 0 for not at all.
    pub light: f32,
}

/// What a bolt does where it ends.
#[derive(Clone, Debug, PartialEq, Encode, Decode)]
pub struct Hits {
    /// Half hearts.
    pub players: u8,
    pub foes: u8,
    /// How hard it hits bricks, in seconds of mining.
    pub bricks: f32,
    /// Whether it pushes loose things.
    pub pushes: bool,
    pub shows: Shows,
    pub sound: Option<Sounds>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Shows {
    Nothing,
    Sparks,
    Burst,
}

/// A sound: one of its takes at a time.
#[derive(Clone, Debug, PartialEq, Encode, Decode)]
pub struct Sounds {
    /// Files ([`sound::unpack`]).
    pub takes: Vec<Hash>,
    pub loud: f32,
    /// How much higher or lower it's played, by chance.
    pub varies: f32,
    /// How far off it's half as loud.
    pub heard: f32,
}

/// Whether `v` is from `lo` to `hi`, and so a number.
fn within(what: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if (lo..=hi).contains(&v) {
        return Ok(());
    }
    Err(format!("{what} has to be from {lo} to {hi}"))
}

/// Whether things may be of this colour.
pub fn is_colour(c: u16) -> bool {
    (c as usize) < colour::COLOURS.len() && colour::is_buildable(Colour(c))
}

fn of_colour(what: &str, c: u16) -> Result<(), String> {
    match is_colour(c) {
        true => Ok(()),
        false => Err(format!("{what} has a colour there isn't")),
    }
}

/// Whether `s` may name a pack, or a thing in one: nothing in it that means
/// something in a path, or to a command.
pub fn is_name(s: &str) -> bool {
    let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    (1..=24).contains(&s.len()) && s.chars().all(fine)
}

impl Sounds {
    /// What's wrong with it, if anything is.
    pub fn check(&self, what: &str) -> Result<(), String> {
        if !(1..=TAKES).contains(&self.takes.len()) {
            return Err(format!("{what} needs 1 to {TAKES} takes"));
        }
        within(&format!("how loud {what} is"), self.loud, 0.0, 1.0)?;
        within(&format!("how {what} varies"), self.varies, 0.0, 0.5)?;
        within(
            &format!("how far {what} is heard"),
            self.heard,
            10.0,
            2500.0,
        )
    }
}

impl Fires {
    fn sounds(&self) -> impl Iterator<Item = &Sounds> {
        let steam = self.heat.as_ref().and_then(|h| h.sound.as_ref());
        [self.sound.as_ref(), steam, self.hits.sound.as_ref()]
            .into_iter()
            .flatten()
    }

    fn check(&self) -> Result<(), String> {
        const TURN: f32 = 0.35;
        within("pace", self.pace, 0.1, 12.0)?;
        within("spread", self.spread, 0.0, TURN)?;
        within("aimed", self.aimed, 0.0, TURN)?;
        within("kick", self.kick, 0.0, TURN)?;
        if let Some(h) = &self.heat {
            within("heat's shot", h.shot, 0.0, 1.0)?;
            within("heat's cools", h.cools, 0.01, 10.0)?;
            within("heat's again", h.again, 0.0, 0.95)?;
        }
        let b = &self.bolt;
        within("a bolt's speed", b.speed, 100.0, 20_000.0)?;
        within("a bolt's reach", b.reach, 10.0, 10_000.0)?;
        // (They pile up in the air.)
        within("the seconds a bolt flies", b.reach / b.speed, 0.0, 5.0)?;
        within("how long a bolt is", b.long, 1.0, 100.0)?;
        within("how thick a bolt is", b.thick, 0.5, 20.0)?;
        within("a bolt's light", b.light, 0.0, 160.0)?;
        of_colour("a bolt", b.colour)?;
        within("what it does to bricks", self.hits.bricks, 0.0, 10.0)?;
        (self.sounds()).try_for_each(|s| s.check("a sound"))
    }
}

impl Held {
    /// The files it's made of.
    pub fn files(&self) -> impl Iterator<Item = Hash> {
        let sounds = self.fires.iter().flat_map(Fires::sounds);
        std::iter::once(self.model).chain(sounds.flat_map(|s| s.takes.iter().copied()))
    }

    /// Some how many bytes of memory the lists in it take up.
    pub fn room(&self) -> usize {
        let takes = self.fires.iter().flat_map(Fires::sounds);
        let takes = takes.map(|s| size_of_val(&s.takes[..])).sum::<usize>();
        let words = self.name.len() + self.title.len();
        words + size_of_val(&self.recipe[..]) + size_of_val(&self.boxes[..]) + takes
    }

    /// What's wrong with it, if anything is.
    pub fn check(&self) -> Result<(), String> {
        let (pack, thing) = self.name.split_once(':').unwrap_or_default();
        if !is_name(pack) || !is_name(thing) {
            return Err("names are 1 to 24 of a-z, 0-9 and _".into());
        }
        if self.title.is_empty() || crate::hub::one_line(&self.title, TITLE) != self.title {
            return Err(format!("its title has to be one line of 1 to {TITLE}"));
        }
        if self.recipe.len() > COLOURS {
            return Err(format!("its recipe has more than {COLOURS} colours"));
        }
        for &(c, n) in &self.recipe {
            of_colour("its recipe", c)?;
            within("how much a recipe takes", n as f32, 1.0, 10_000.0)?;
        }
        if !(1..=BOXES).contains(&self.boxes.len()) {
            return Err(format!("its outline needs 1 to {BOXES} boxes"));
        }
        for (lo, hi, c) in &self.boxes {
            if (0..3).any(|k| lo[k] >= hi[k] || hi[k] > model::WIDEST) {
                return Err("its outline makes no sense".into());
            }
            of_colour("its outline", *c)?;
        }
        self.grips.check()?;
        self.fires.as_ref().map_or(Ok(()), Fires::check)
    }
}

/// Whether `things` are all as they should be: both sides give them numbers
/// by their places, so one that isn't can't just be left out.
pub fn checked(things: &[Held]) -> Result<(), String> {
    if things.len() > THINGS {
        return Err(format!("there are more than {THINGS} things"));
    }
    for (k, t) in things.iter().enumerate() {
        // (Names are as anybody wrote them till they've been checked.)
        let called = || crate::hub::one_line(&t.name, TITLE);
        t.check().map_err(|e| format!("{:?}: {e}", called()))?;
        if things[..k].iter().any(|o| o.name == t.name) {
            return Err(format!("there are two of {}", t.name));
        }
    }
    Ok(())
}

/// The same of the sounds that mods may make.
pub fn checked_sounds(sounds: &[Sounds]) -> Result<(), String> {
    if sounds.len() > SOUNDS {
        return Err(format!("there are more than {SOUNDS} sounds"));
    }
    sounds.iter().try_for_each(|s| s.check("a mod's sound"))
}

/// How hot a thing is, as it's fired. The server counts as well as the
/// player's own game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heat {
    pub hot: f32,
    /// It got too hot, and isn't down yet.
    pub spent: bool,
}

impl Heat {
    /// `secs` go by.
    pub fn cool(&mut self, by: &Heats, secs: f32) {
        self.hot = (self.hot - by.cools * secs).max(0.0);
        self.spent &= self.hot > by.again;
    }

    /// Fire it, if that may be; at `most` it's too hot.
    pub fn fire(&mut self, by: &Heats, most: f32) -> bool {
        if self.spent {
            return false;
        }
        self.hot = (self.hot + by.shot).min(most);
        self.spent = self.hot >= most;
        true
    }
}

#[cfg(test)]
pub(crate) mod tests;
