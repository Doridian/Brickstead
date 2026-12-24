//! Running a server from the game's menus: what's asked for there, and what
//! they show. (The same can be said in the chat: the server does it all in
//! one place, `server/src/running.rs`.)

use super::PlayerId;
use crate::hub::one_line;
use crate::rules::Mode;

/// Most people listed in one [`People`].
pub const PAGE: usize = 64;
/// Longest thing looked for or named, and reason given, in characters.
pub const WHO_MAX: usize = 64;
pub const WHY_MAX: usize = 200;

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Admin {
    /// A list of people is open, which is to be sent, and again whenever it
    /// changes; or none is any more.
    Look(Option<Look>),
    /// Play by this mode, or as the world does.
    Mode(Option<Mode>),
    /// Have the rule `name` be `value`, as in `/rule`.
    Rule { name: String, value: String },
    /// Let only those on the allowlist in, or everyone.
    Allowlist(bool),
    /// Do something to `who`: a name, or an id written as a UUID.
    Do { who: String, deed: Deed },
    /// Let an address in again.
    PardonIp(String),
}

/// Something done to a player.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Deed {
    Op,
    Deop,
    Kick {
        why: String,
    },
    Ban {
        why: String,
    },
    Pardon,
    Allow,
    Disallow,
    /// Keep out whoever comes from where they are.
    BanIp,
    /// Free their name for somebody else.
    Forget,
    Mode(Option<Mode>),
}

impl Deed {
    /// With the reason given no longer than it may be.
    pub fn tidied(self) -> Self {
        match self {
            Deed::Kick { why } => Deed::Kick {
                why: one_line(&why, WHY_MAX),
            },
            Deed::Ban { why } => Deed::Ban {
                why: one_line(&why, WHY_MAX),
            },
            other => other,
        }
    }
}

/// Which people to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Show {
    /// Those playing now.
    Here,
    /// Those who have been here, too.
    All,
    /// Those kept out, by name or address.
    Banned,
    Ops,
    /// Those on the allowlist.
    Allowed,
    /// Just this one.
    One(PlayerId),
}

#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Look {
    pub show: Show,
    /// Only those with this in their name.
    pub find: String,
    /// The first to send of all there are.
    pub from: u32,
}

impl Look {
    pub fn new(show: Show, find: &str, from: u32) -> Self {
        let find = one_line(find, WHO_MAX);
        Self { show, find, from }
    }

    /// Whether `other` looks at the same list, wherever in it.
    pub fn is_of(&self, other: &Self) -> bool {
        self.show == other.show && self.find == other.find
    }
}

/// Some of the people looked for.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct People {
    /// What this answers.
    pub look: Look,
    /// How many there are in all.
    pub count: u32,
    pub some: Vec<Listed>,
    /// Whether only those on the allowlist get in (told to ops).
    pub allowlist: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Listed {
    Player(Person),
    /// An address that's kept out.
    Address(String),
}

/// A player, as they're listed. Who isn't an op is told no more than the
/// name, and whether it's them.
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Person {
    pub name: String,
    pub here: bool,
    /// It's whoever asks.
    pub you: bool,
    pub id: PlayerId,
    /// Whose own computer this is: nothing but their mode can be changed.
    pub host: bool,
    pub op: bool,
    pub allowed: bool,
    pub ban: Option<Ban>,
    /// The mode of their own they play by.
    pub mode: Option<Mode>,
    /// Their address is known, and no op here has the same.
    pub can_ban_ip: bool,
}

#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Ban {
    pub why: String,
    pub by: String,
}

/// What a player may do here, and what goes besides the `Rules` they're told
/// (those have their own mode in them).
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Standing {
    pub op: bool,
    /// They may look on, and play again.
    pub may_spectate: bool,
    /// The mode of their own they play by, and the world's.
    pub own: Option<Mode>,
    pub world: Mode,
    /// After how many hours debris goes; none, it stays.
    pub debris: Option<u16>,
}

impl Standing {
    /// The modes they may choose for themselves, besides the world's: none if
    /// it's not for them to choose.
    pub fn modes(&self) -> &'static [Mode] {
        match (self.op, self.may_spectate) {
            (true, _) => Mode::ALL,
            (_, true) => &[Mode::Spectator],
            _ => &[],
        }
    }
}
