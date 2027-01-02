//! What's said of a player: how they hold themselves, what's in their hand,
//! and what's kept for them till they're back.

use glam::DVec3;

use crate::survival::material::Tool;

/// How a player holds themselves on foot. (Their box is as wide whichever
/// it is.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Posture {
    #[default]
    Standing,
    Crouched,
    Prone,
}

impl Posture {
    /// How high (units) the eye is over the feet.
    pub fn eye(self) -> f64 {
        match self {
            Posture::Standing => 50.0,
            Posture::Crouched => 31.0,
            Posture::Prone => 14.0,
        }
    }

    /// How tall it is: crouched they fit under three bricks, and lying
    /// down through a gap of two.
    pub fn height(self) -> f64 {
        match self {
            Posture::Standing => 56.0,
            Posture::Crouched => 36.0,
            Posture::Prone => 19.0,
        }
    }

    /// How near animals let them come, as a share of how near when they
    /// stand.
    pub fn noticed(self) -> f64 {
        match self {
            Posture::Standing => 1.0,
            Posture::Crouched => 0.6,
            Posture::Prone => 0.4,
        }
    }
}

/// The tool a player has in hand, as others see it.
#[derive(Clone, Copy, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Holding {
    #[default]
    Nothing,
    /// Ice picks, and where they're dug into a wall, if they are.
    Picks(Option<DVec3>),
    /// The same with climbing claws, and with gecko gloves.
    Claws(Option<DVec3>),
    Gloves(Option<DVec3>),
    /// A compass, held up to look at.
    Compass,
    /// A grappling hook, and what it has caught on.
    Hook(Option<DVec3>),
    /// A glider, and whether it's spread.
    Glider(bool),
    /// What they mine with.
    Tool(Tool),
    /// The sword they strike with, if there's one in their kit.
    Sword,
    /// What they catch fish with.
    Net,
    Rod,
    Rifle {
        skin: RifleSkin,
        aiming: bool,
        reloading: bool,
    },
    /// A thing of a pack's: which of those there are (`ServerMsg::Packs`).
    Given {
        thing: u8,
        aiming: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum RifleSkin {
    Superbrick,
    BrickedUp,
}

/// The magazines are separate, even when a player owns both pieces.
pub const ROUNDS: u8 = 30;
pub const RELOAD: f64 = 2.2;
pub const RELOAD_EMPTY: f64 = 2.5;
pub const SHOT_RANGE: f64 = 30_000.0;

impl RifleSkin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Superbrick => "rifle",
            Self::BrickedUp => "rifle_bricked_up",
        }
    }
}

/// What lights the way for a player, in their left hand: the right one's
/// free to build and to mine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum HandLight {
    #[default]
    None,
    Torch,
    /// Shines the way they look.
    Flashlight,
}

impl Holding {
    /// Where someone climbs with it, if they do.
    pub fn climbs(&self) -> Option<DVec3> {
        match *self {
            Holding::Picks(at) | Holding::Claws(at) | Holding::Gloves(at) => at,
            _ => None,
        }
    }

    /// Furthest a hook holds from whoever threw it (units, about 30 m).
    pub const ROPE: f64 = 860.0;

    /// Whether it's something a client whose eye is at `eye` could have
    /// sent: what it has hold of is within reach. (With some to spare, as
    /// where it is was said a moment before.)
    pub fn sane(&self, eye: DVec3) -> bool {
        match self {
            Holding::Picks(Some(at))
            | Holding::Claws(Some(at))
            | Holding::Gloves(Some(at))
            | Holding::Hook(Some(at)) => at.is_finite() && at.distance(eye) < 2.0 * Self::ROPE,
            _ => true,
        }
    }
}

/// What a player keeps between visits besides where they are and which
/// way they face: how they look and move, and their hotbar. The server
/// saves it with the player, and gives it back in `Welcome`. Peers are
/// untrusted: [`Kept::sane`].
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Kept {
    /// Radians above the horizon.
    pub pitch: f32,
    pub walking: bool,
    /// Fly speed, studs per second.
    pub speed: f32,
    pub hotbar: Hotbar,
}

/// A hotbar as kept: every page's slots (shapes by name, so they survive
/// the registry changing, and colours), and which page and slot are in
/// use, whether the hand is empty, and how the piece held is turned
/// (`Orientation::index`).
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Hotbar {
    pub pages: Vec<Vec<(String, u16)>>,
    pub page: u8,
    pub selected: u8,
    pub empty: bool,
    pub orient: u8,
}

impl Kept {
    /// Most pages, slots on a page, and characters in a shape's name.
    const MOST: usize = 32;

    /// Whether it's something a client could have sent.
    pub fn sane(&self) -> bool {
        let h = &self.hotbar;
        self.pitch.is_finite()
            && self.pitch.abs() <= 2.0
            && self.speed.is_finite()
            && (0.0..=1e4).contains(&self.speed)
            && h.pages.len() <= Self::MOST
            && h.pages
                .iter()
                .all(|p| p.len() <= Self::MOST && p.iter().all(|(n, _)| n.len() <= Self::MOST * 2))
    }
}

/// Somebody who's here, for the list of players. What they're called is in
/// `ServerMsg::Names`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Present {
    /// As in `PlayerState`.
    pub id: u32,
    /// How long it takes from the server to them and back, in milliseconds,
    /// if there's a network between.
    pub ping: Option<u16>,
    /// The world runs on their computer.
    pub host: bool,
    pub op: bool,
    /// They only look on: said to ops and others who do.
    pub spectates: bool,
}
