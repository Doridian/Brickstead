//! The animals (§15): which there are, what they're like, and how they go
//! over the wire. What they do is the server's business (`fauna` there),
//! how they look the client's (`animals.rs`).

use glam::{DVec3, I64Vec3};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, bitcode::Encode, bitcode::Decode,
)]
pub enum Species {
    Bear,
    Wolf,
    Coyote,
    Fox,
    Raccoon,
    Cat,
    Cougar,
    SnowLeopard,
    Cheetah,
    Lion,
    Tiger,
    Panther,
    Squirrel,
    Rabbit,
    Hedgehog,
    Skunk,
    Deer,
    Duck,
    Fish,
    Crab,
    Parrot,
    Songbird,
    Crow,
    Gull,
    Bee,
    /// Where bees live: it hangs on a tree, and doesn't move.
    Hive,
    Butterfly,
}

/// How a kind of animal is built and how it gets about.
#[derive(Clone, Copy, Debug)]
pub struct Traits {
    /// Its height and half its length (units).
    pub tall: f64,
    pub long: f64,
    /// At ease, and in a hurry (units a second).
    pub walk: f64,
    pub run: f64,
    /// How far (units) up and down it goes in one step.
    pub up: i64,
    pub down: i64,
    /// How deep (units) it wades.
    pub wade: i64,
    /// It goes from whoever comes this near (units), walking as players
    /// do; sooner if they rush, later if they stand still.
    pub shy: f64,
    /// Times it has to be fed before it's somebody's; none if it never is.
    pub trusts_after: Option<u8>,
}

/// The room an animal takes as it's drawn (units, from its middle), so that
/// the server can keep it out of walls. The client's models are held to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// How far its nose is ahead, and its rump and its tail behind.
    pub nose: f64,
    pub rump: f64,
    pub tail: f64,
    /// Half as wide as its trunk, and as its head (antlers and all).
    pub half: f64,
    pub brow: f64,
    /// Its feet, before and behind.
    pub legs: f64,
    /// How high its belly is, standing.
    pub belly: f64,
}

impl Body {
    /// How high (units) the ground may come over its feet: under its belly,
    /// or about a stud of it. It couldn't get up any step otherwise.
    pub fn give(&self) -> f64 {
        (self.belly + 5.0).max(13.0)
    }

    fn scaled(self, k: f64) -> Self {
        Self {
            nose: self.nose * k,
            rump: self.rump * k,
            tail: self.tail * k,
            half: self.half * k,
            brow: self.brow * k,
            legs: self.legs * k,
            belly: self.belly * k,
        }
    }
}

impl Species {
    pub const ALL: [Species; 27] = [
        Self::Bear,
        Self::Wolf,
        Self::Coyote,
        Self::Fox,
        Self::Raccoon,
        Self::Cat,
        Self::Cougar,
        Self::SnowLeopard,
        Self::Cheetah,
        Self::Lion,
        Self::Tiger,
        Self::Panther,
        Self::Squirrel,
        Self::Rabbit,
        Self::Hedgehog,
        Self::Skunk,
        Self::Deer,
        Self::Duck,
        Self::Fish,
        Self::Crab,
        Self::Parrot,
        Self::Songbird,
        Self::Crow,
        Self::Gull,
        Self::Bee,
        Self::Hive,
        Self::Butterfly,
    ];

    /// What its variants are called, in order.
    pub fn variants(self) -> &'static [&'static str] {
        match self {
            Self::Bear => &["brown bear", "black bear", "polar bear"],
            Self::Wolf => &["grey wolf", "white wolf"],
            Self::Coyote => &["coyote", "desert coyote"],
            Self::Fox => &["fox", "arctic fox", "desert fox"],
            Self::Raccoon => &["raccoon"],
            Self::Cat => &["wild cat", "ocelot", "sand cat"],
            Self::Cougar => &["cougar"],
            Self::SnowLeopard => &["snow leopard"],
            Self::Cheetah => &["cheetah"],
            // The males have manes.
            Self::Lion => &["lion", "lioness"],
            Self::Tiger => &["tiger"],
            Self::Panther => &["black panther", "leopard", "jaguar"],
            Self::Squirrel => &["red squirrel", "grey squirrel"],
            Self::Rabbit => &["rabbit", "white rabbit", "desert rabbit"],
            Self::Hedgehog => &["hedgehog"],
            Self::Skunk => &["skunk"],
            // Of each kind, a hind and a stag.
            Self::Deer => &["deer", "stag", "reindeer", "reindeer bull"],
            Self::Duck => &["duck", "drake"],
            Self::Fish => &["clownfish", "blue tang", "trout", "herring"],
            Self::Crab => &["crab", "blue crab"],
            Self::Parrot => &["scarlet macaw", "blue macaw", "green parrot"],
            Self::Songbird => &["robin", "blue tit", "goldfinch"],
            Self::Crow => &["crow"],
            Self::Gull => &["seagull"],
            Self::Bee => &["bee"],
            Self::Hive => &["beehive"],
            Self::Butterfly => &["orange butterfly", "blue butterfly", "white butterfly"],
        }
    }

    /// What one is called.
    pub fn called(self, variant: u8, young: bool) -> &'static str {
        match (self, young) {
            (Self::Duck, true) => "duckling",
            (Self::Gull, true) => "young seagull",
            (Self::Bear, true) => "bear cub",
            (Self::Deer, true) => "fawn",
            (Self::Coyote, true) => "coyote pup",
            (Self::Fox, true) => "fox kit",
            (Self::Raccoon, true) => "raccoon kit",
            (Self::Cougar, true) => "cougar cub",
            (Self::SnowLeopard, true) => "snow leopard cub",
            (Self::Cheetah, true) => "cheetah cub",
            (Self::Lion, true) => "lion cub",
            (Self::Tiger, true) => "tiger cub",
            (Self::Rabbit, true) => "bunny",
            (Self::Skunk, true) => "skunk kit",
            _ => self
                .variants()
                .get(variant as usize)
                .copied()
                .unwrap_or("animal"),
        }
    }

    /// The kind (and variant) called `name`: its own name, or one of its
    /// variants', with dashes or spaces.
    pub fn by_name(name: &str) -> Option<(Self, Option<u8>)> {
        let name = name.to_lowercase().replace('-', " ");
        Self::ALL
            .into_iter()
            .find(|s| format!("{s:?}").to_lowercase() == name)
            .map(|s| (s, None))
            .or_else(|| {
                Self::ALL.into_iter().find_map(|s| {
                    let v = s.variants().iter().position(|v| *v == name)?;
                    Some((s, Some(v as u8)))
                })
            })
    }

    pub fn traits(self) -> Traits {
        let t = |tall, long, walk, run, up, down, wade, shy, trusts_after| Traits {
            tall,
            long,
            walk,
            run,
            up,
            down,
            wade,
            shy,
            trusts_after,
        };
        match self {
            Self::Bear => t(34.0, 26.0, 42.0, 170.0, 13, 24, 14, 260.0, None),
            Self::Wolf => t(24.0, 18.0, 70.0, 220.0, 13, 24, 8, 700.0, None),
            Self::Coyote => t(20.0, 15.0, 60.0, 210.0, 13, 24, 6, 620.0, None),
            Self::Fox => t(14.0, 12.0, 48.0, 190.0, 13, 24, 4, 520.0, Some(4)),
            Self::Raccoon => t(12.0, 9.0, 34.0, 120.0, 13, 24, 5, 330.0, Some(3)),
            Self::Cat => t(13.0, 10.0, 40.0, 200.0, 13, 36, 2, 420.0, Some(4)),
            // (Those that don't live here in life do keep off people, too.)
            Self::Cougar => t(28.0, 21.0, 50.0, 235.0, 13, 40, 4, 620.0, None),
            Self::SnowLeopard => t(25.0, 20.0, 46.0, 225.0, 13, 48, 4, 700.0, None),
            Self::Cheetah => t(30.0, 21.0, 55.0, 420.0, 13, 24, 4, 640.0, None),
            Self::Lion => t(35.0, 27.0, 44.0, 235.0, 13, 24, 6, 420.0, None),
            Self::Tiger => t(34.0, 28.0, 46.0, 230.0, 13, 30, 40, 460.0, None),
            Self::Panther => t(27.0, 21.0, 46.0, 230.0, 13, 36, 6, 600.0, None),
            Self::Squirrel => t(8.0, 5.0, 65.0, 160.0, 13, 24, 1, 330.0, None),
            Self::Rabbit => t(9.0, 6.0, 34.0, 235.0, 13, 24, 1, 380.0, None),
            Self::Hedgehog => t(7.0, 5.0, 15.0, 34.0, 13, 13, 2, 170.0, None),
            // (It needn't hurry.)
            Self::Skunk => t(11.0, 8.0, 25.0, 80.0, 13, 24, 4, 330.0, None),
            Self::Deer => t(36.0, 18.0, 40.0, 260.0, 13, 24, 6, 850.0, None),
            Self::Duck => t(9.0, 6.0, 26.0, 85.0, 13, 24, 4000, 300.0, None),
            Self::Fish => t(4.0, 5.0, 32.0, 150.0, 0, 0, 4000, 190.0, None),
            Self::Crab => t(6.0, 5.0, 26.0, 85.0, 13, 24, 60, 230.0, None),
            Self::Parrot => t(9.0, 5.0, 200.0, 280.0, 5, 12, 0, 330.0, Some(3)),
            Self::Songbird => t(6.0, 3.0, 170.0, 240.0, 5, 12, 0, 300.0, None),
            Self::Crow => t(9.0, 5.0, 185.0, 260.0, 5, 12, 1, 340.0, None),
            Self::Gull => t(10.0, 6.0, 125.0, 235.0, 13, 24, 4000, 250.0, None),
            Self::Bee => t(2.0, 1.5, 85.0, 140.0, 0, 0, 0, 0.0, None),
            Self::Hive => t(12.0, 5.0, 0.0, 0.0, 0, 0, 0, 0.0, None),
            Self::Butterfly => t(4.0, 2.0, 48.0, 110.0, 0, 0, 0, 90.0, None),
        }
    }

    /// How large the young are drawn, next to the grown.
    pub fn size(self, young: bool) -> f64 {
        match self {
            // (Only their feathers show they're young.)
            Self::Gull => 1.0,
            Self::Deer if young => 0.58,
            _ if young => 0.5,
            _ => 1.0,
        }
    }

    /// How far before and behind its middle its feet are, if it goes on all
    /// fours: it leans with a slope by those.
    pub fn legs(self, young: bool) -> Option<f64> {
        let grown = match self {
            // (Theirs are shorter, but a stud's the least there is to a
            // slope.)
            Self::Squirrel | Self::Rabbit | Self::Hedgehog => Some(10.0),
            _ => self.body(Act::Idle, false).map(|b| b.legs),
        };
        grown.map(|l| l * self.size(young))
    }

    /// The room it takes, doing `act`. None for those so small, or so much
    /// in the air, that it doesn't matter.
    pub fn body(self, act: Act, young: bool) -> Option<Body> {
        let (nose, rump, tail, half, brow, belly) = match self {
            Self::Bear => (40.0, 22.0, 26.0, 12.0, 12.0, 10.0),
            Self::Wolf => (33.0, 17.0, 34.0, 7.0, 9.0, 10.0),
            Self::Coyote => (28.0, 14.0, 30.0, 5.0, 7.0, 9.0),
            Self::Fox => (23.0, 11.0, 27.0, 5.0, 7.0, 5.0),
            Self::Raccoon => (20.0, 10.0, 24.0, 6.0, 7.0, 4.0),
            Self::Cat => (17.0, 9.0, 21.0, 4.0, 6.0, 6.0),
            Self::Cougar => (26.0, 16.0, 37.0, 6.0, 6.0, 10.0),
            Self::SnowLeopard => (25.0, 15.0, 42.0, 6.0, 7.0, 7.0),
            Self::Cheetah => (26.0, 17.0, 36.0, 5.0, 5.0, 14.0),
            Self::Lion => (35.0, 20.0, 43.0, 8.0, 13.0, 12.0),
            Self::Tiger => (36.0, 20.0, 44.0, 9.0, 10.0, 12.0),
            Self::Panther => (28.0, 16.0, 37.0, 7.0, 8.0, 8.0),
            Self::Skunk => (15.0, 9.0, 25.0, 5.0, 5.0, 3.0),
            Self::Deer => (39.0, 18.0, 23.0, 7.0, 13.0, 20.0),
            _ => return None,
        };
        let mut b = Body {
            nose,
            rump,
            tail,
            half,
            brow,
            legs: 0.65 * rump,
            belly,
        };
        let deer = self == Self::Deer;
        match act {
            // Up on its hind legs there's little of it before them.
            Act::Rear => {
                b.nose = 0.36 * nose;
                b.rump = 1.42 * rump;
                b.brow += if deer { 6.0 } else { 0.0 };
            }
            Act::Sit | Act::Howl | Act::Bark | Act::Huddle | Act::Wash | Act::Sleep => {
                b.rump += 3.0;
                b.brow += if deer { 14.0 } else { 3.0 };
            }
            Act::Roll => {
                b.rump += if deer { 14.0 } else { 8.0 };
                b.half += 5.0;
                b.brow += if deer { 9.0 } else { 3.0 };
            }
            Act::Shake | Act::Spray => {
                b.half += 2.0;
                b.brow += if deer { 13.0 } else { 5.0 };
            }
            // Neck out, down to the grass.
            Act::Forage if deer => b.brow += 6.0,
            _ => {}
        }
        if deer && matches!(act, Act::Forage | Act::Pounce | Act::Roll) {
            b.nose += 8.0;
        }
        Some(b.scaled(self.size(young)))
    }

    /// Whether it swims on top of the water.
    pub fn swims(self) -> bool {
        matches!(self, Self::Duck | Self::Gull)
    }

    /// Whether it takes food from people at all.
    pub fn eats(self) -> bool {
        !matches!(self, Self::Hive | Self::Bee | Self::Butterfly)
    }

    /// Where it's awake: by day, or from dusk to dawn.
    pub fn nocturnal(self) -> bool {
        matches!(
            self,
            Self::Wolf
                | Self::Coyote
                | Self::Raccoon
                | Self::Fox
                | Self::Cat
                | Self::Hedgehog
                | Self::Skunk
                | Self::Cougar
                | Self::SnowLeopard
                | Self::Lion
                | Self::Tiger
                | Self::Panther
        )
    }

    /// The big cats: rare, and nobody's pets.
    pub fn big_cat(self) -> bool {
        matches!(
            self,
            Self::Cougar
                | Self::SnowLeopard
                | Self::Cheetah
                | Self::Lion
                | Self::Tiger
                | Self::Panther
        )
    }
}

/// What an animal is doing, as far as it shows (how fast it goes shows by
/// itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum Act {
    /// Standing about, or on its way.
    #[default]
    Idle,
    /// Head up, taking notice.
    Alert,
    /// Head down: grazing, sniffing, pecking.
    Forage,
    Sit,
    Sleep,
    /// Up on its hind legs.
    Rear,
    /// "That's near enough": head low, or claws up.
    Warn,
    Howl,
    /// In the air, off its feet, after a mouse; or a gull, after a fish.
    Pounce,
    /// Paws in the water, or at its fur or feathers.
    Wash,
    Eat,
    /// Tail up, head under water.
    Dabble,
    Fly,
    /// Up a trunk, head up or down by the way it goes.
    Climb,
    /// Dug in, out of sight.
    Hide,
    /// Calling at somebody: a fox, sitting, or a crow or a gull.
    Bark,
    /// Creeping up on something, low to the ground.
    Stalk,
    /// Running for its life, or so it thinks.
    Flee,
    /// Chest down, rump up: come and play! Or stretching, after a sleep.
    Bow,
    /// On its back, kicking.
    Roll,
    /// A paw out at something: a leaf, or a fish.
    Swat,
    /// Head down to the water.
    Drink,
    /// Hunched up in the rain.
    Huddle,
    /// Shaking itself dry.
    Shake,
    /// Coming straight at somebody.
    Charge,
    /// A blow with a paw, or antlers.
    Strike,
    /// A foot thumped on the ground: "I've seen you", to a foe or a friend.
    /// A gull treads the sand, for worms.
    Stamp,
    /// A skunk's back turned and tail up, and what comes of that.
    Spray,
    /// Rolled up in a ball.
    Curl,
}

impl Act {
    pub const ALL: [Act; 29] = [
        Self::Idle,
        Self::Alert,
        Self::Forage,
        Self::Sit,
        Self::Sleep,
        Self::Rear,
        Self::Warn,
        Self::Howl,
        Self::Pounce,
        Self::Wash,
        Self::Eat,
        Self::Dabble,
        Self::Fly,
        Self::Climb,
        Self::Hide,
        Self::Bark,
        Self::Stalk,
        Self::Flee,
        Self::Bow,
        Self::Roll,
        Self::Swat,
        Self::Drink,
        Self::Huddle,
        Self::Shake,
        Self::Charge,
        Self::Strike,
        Self::Stamp,
        Self::Spray,
        Self::Curl,
    ];
}

/// Whose it is, to the one who's told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Bond {
    #[default]
    Wild,
    Yours,
    Theirs,
}

/// An animal come into sight, or changed.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Info {
    pub id: u16,
    pub species: Species,
    pub variant: u8,
    pub young: bool,
    pub bond: Bond,
    pub name: Option<String>,
}

/// Where an animal is now, as sent: kept small, since there are many.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Move {
    pub id: u16,
    /// From the message's `from`, in `STEPS`ths of a unit.
    pub at: [i16; 3],
    /// Which way it faces, in 256ths of a turn.
    pub yaw: u8,
    /// How far its nose is up, or down, on a slope: in `LEANS`ths of a
    /// radian.
    pub lean: i8,
    pub act: Act,
    /// It's in the water, and goes up and down with it.
    pub afloat: bool,
}

/// Positions are sent in this many steps a unit.
pub const STEPS: f64 = 4.0;
/// And leans in this many a radian.
const LEANS: f64 = 100.0;
/// Animals are seen within this of a player (units), which `Move` can say.
pub const SEEN: f64 = 5000.0;

/// Those `far` (units) from a player are told of every so many tenths of a
/// second, if they've moved.
pub fn told_every(far: f64) -> u32 {
    match far {
        f if f < 1800.0 => 1,
        f if f < 3200.0 => 2,
        _ => 4,
    }
}

/// How near (units) an animal has to be to be fed or told anything.
pub const REACH: f64 = 480.0;

impl Move {
    pub fn new(id: u16, at: DVec3, from: I64Vec3, yaw: f64, act: Act, afloat: bool) -> Self {
        let d = (at - from.as_dvec3()) * STEPS;
        // (Out of range it's held at the edge; nobody sees that far.)
        let q = |v: f64| v.round().clamp(-32767.0, 32767.0) as i16;
        Self {
            id,
            at: [q(d.x), q(d.y), q(d.z)],
            yaw: (yaw / std::f64::consts::TAU * 256.0)
                .round()
                .rem_euclid(256.0) as u8,
            lean: 0,
            act,
            afloat,
        }
    }

    /// The same, leaning (radians, nose up).
    pub fn leaning(mut self, lean: f64) -> Self {
        self.lean = (lean * LEANS).round() as i8;
        self
    }

    pub fn lean(&self) -> f64 {
        self.lean as f64 / LEANS
    }

    pub fn place(&self, from: I64Vec3) -> DVec3 {
        from.as_dvec3() + DVec3::from_array(self.at.map(|v| v as f64)) / STEPS
    }

    /// Which way it faces: radians about +Y, 0 along -Z, as players.
    pub fn facing(&self) -> f64 {
        self.yaw as f64 / 256.0 * std::f64::consts::TAU
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_are_small_and_close_enough() {
        let from = I64Vec3::new(1 << 40, -160, -77);
        let at = from.as_dvec3() + DVec3::new(3999.3, -20.6, -4123.9);
        let m = Move::new(9, at, from, -1.0, Act::Forage, true);
        assert!((m.place(from) - at).length() < 0.25);
        let turn = (m.facing() + 1.0).rem_euclid(std::f64::consts::TAU);
        assert!(turn < 0.02 || turn > std::f64::consts::TAU - 0.02);
        // A flock of them comes to about ten bytes each.
        let many: Vec<Move> = (0..40)
            .map(|i| Move {
                id: i * 7,
                at: [i as i16 * 301, 5, -(i as i16) * 57],
                ..m
            })
            .collect();
        let n = crate::protocol::to_wire(&many).len();
        assert!(n <= 40 * 11, "{n} bytes");
    }

    #[test]
    fn animals_are_found_by_name() {
        assert_eq!(Species::by_name("duck"), Some((Species::Duck, None)));
        assert_eq!(
            Species::by_name("polar-bear"),
            Some((Species::Bear, Some(2)))
        );
        assert_eq!(Species::by_name("dragon"), None);
        for s in Species::ALL {
            assert_eq!(
                Species::by_name(&format!("{s:?}")).map(|f| f.0),
                Some(s),
                "{s:?}"
            );
        }
    }
}
