//! The animals (§15): which there are, what they're like, and how players
//! are told of them (`telling.rs`). What they do is the server's business
//! (`fauna` there), how they look the client's (`animals/`).

pub mod band;
mod blows;
mod bolts;
mod kinds;
mod telling;
mod touch;

pub use blows::{Blow, Blows, GIVES, Given, How, MOST_TOLD, On, SPREAD};
pub use bolts::{Bolt, BoltKind};
pub use kinds::Kind;
pub use telling::{Info, Known, News, Place, SEEN, crowd, told_every};
pub use touch::{Deed, Line, Touch, Who};

use band::sea::Kind as SeaKind;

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
    Parrot,
    Songbird,
    Crow,
    Gull,
    Bee,
    /// Where bees live: it hangs on a tree, and doesn't move.
    Hive,
    Butterfly,
    // Those that mean harm, where the rules have them (docs/survival.md §8).
    /// Bent rebar and rust, on four legs, in packs: hell's burnt cities.
    RustHound,
    /// Charred bits round something that burns, in the air. It throws
    /// embers.
    Cinder,
    /// Girders and lumps of wall, and very strong.
    Wrecker,
    /// On a broom over the sky islands: witches, and wizards.
    Witch,
    // On the islands in the sky.
    Unicorn,
    Fairy,
    /// It glows, and flies by night.
    Moth,
    // Those that mean harm on the land, away from the world's middle.
    /// A thorny bush, or dry weeds: it lies there like one, and rolls at
    /// whoever comes by.
    Bramble,
    /// Out in the fields, in twos and threes. It stands still for as long
    /// as somebody looks at it.
    Scarecrow,
    /// It throws snowballs.
    Snowman,
    /// A hill of boulders with a tree on it that gets up: rare, far out, and
    /// alone.
    Colossus,
    /// One by itself of those that live in the water in bands (`band/sea.rs`):
    /// its variant says which kind.
    Sea,
    /// Those passing over high up, in bands only (`band/air.rs`): the variant
    /// says which kind.
    Flock,
    // Those that mean harm in the backrooms, where it's dark.
    /// Eyes and teeth, and hardly anything round them. It can't stand light.
    Grin,
    /// Cables, twisted into something tall. It's blind, and hears.
    Wireman,
    // And those there who don't mind the light.
    /// Somebody cut out of the wallpaper, who comes edge on.
    Papercut,
    /// A rubber duck as large as a bath, in the pools.
    BathDuck,
    /// A carton on legs, in the stores, that takes what's in one's bag.
    Snatchbox,
}

/// How many grades there are of each foe: plain, hardened and dread ones.
/// The further out, the more there are of the later.
pub const GRADES: u8 = 3;

const GRADED: [&str; GRADES as usize] = ["", "hardened", "dread"];

/// The grade `name` starts with, and the rest of it.
pub fn grade_named(name: &str) -> (u8, &str) {
    let of = |(k, how): (usize, &&str)| {
        let rest = name.strip_prefix(*how)?.strip_prefix(['-', ' '])?;
        Some((k as u8, rest))
    };
    let mut all = GRADED.iter().enumerate().skip(1);
    all.find_map(of).unwrap_or((0, name))
}

/// How large one of grade `grade` is, next to a plain one.
pub fn grown(grade: u8) -> f64 {
    [1.0, 1.1, 1.22][grade.min(GRADES - 1) as usize]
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

    pub fn scaled(self, k: f64) -> Self {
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
    pub const ALL: [Species; 43] = [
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
        Self::Parrot,
        Self::Songbird,
        Self::Crow,
        Self::Gull,
        Self::Bee,
        Self::Hive,
        Self::Butterfly,
        Self::RustHound,
        Self::Cinder,
        Self::Wrecker,
        Self::Witch,
        Self::Unicorn,
        Self::Fairy,
        Self::Moth,
        Self::Bramble,
        Self::Scarecrow,
        Self::Snowman,
        Self::Colossus,
        Self::Sea,
        Self::Flock,
        Self::Grin,
        Self::Wireman,
        Self::Papercut,
        Self::BathDuck,
        Self::Snatchbox,
    ];

    /// What its variants are called, in order.
    pub fn variants(self) -> &'static [&'static str] {
        self.kind().variants
    }

    /// What one is called.
    pub fn called(self, variant: u8, young: bool) -> &'static str {
        if self == Self::Sea {
            return band::sea_kind(variant).name();
        }
        let kind = self.kind();
        (kind.young.filter(|_| young))
            .or_else(|| kind.variants.get(variant as usize).copied())
            .unwrap_or("animal")
    }

    /// What a foe of that grade is called.
    pub fn graded(self, variant: u8, grade: u8) -> String {
        let called = self.called(variant, false);
        match GRADED[grade.min(GRADES - 1) as usize] {
            "" => called.to_string(),
            how => format!("{how} {called}"),
        }
    }

    /// The kind (and variant) called `name`: its own name, or one of its
    /// variants', with dashes or spaces.
    pub fn by_name(name: &str) -> Option<(Self, Option<u8>)> {
        let name = name.to_lowercase().replace('-', " ");
        // (Any will do.)
        let any = match &name[..] {
            "fish" => Some(SeaKind::Perch),
            "crab" => Some(SeaKind::Crab),
            _ => None,
        };
        if let Some(kind) = any {
            return Some((Self::Sea, Some(kind as u8)));
        }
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

    pub fn traits(self) -> &'static Traits {
        &self.kind().traits
    }

    /// Times it has to be fed before it's somebody's; none if it never is.
    pub fn trusts_after(self, variant: u8) -> Option<u8> {
        match self {
            Self::Sea => band::sea_kind(variant).trusts_after(),
            _ => self.kind().trusts_after,
        }
    }

    /// How large the young are drawn, next to the grown.
    pub fn size(self, young: bool) -> f64 {
        if young { self.kind().young_size } else { 1.0 }
    }

    /// How far before and behind its middle its feet are, if it goes on all
    /// fours: it leans with a slope by those.
    pub fn legs(self, young: bool) -> Option<f64> {
        let kind = self.kind();
        let grown = kind.legs.or(kind.body.map(|b| b.legs))?;
        Some(grown * self.size(young))
    }

    /// The room it takes, doing `act`. None for those so small, or so much
    /// in the air, that it doesn't matter.
    pub fn body(self, act: Act, young: bool) -> Option<Body> {
        let mut b = self.kind().body?;
        let Body { nose, rump, .. } = b;
        // (Long legs to fold away, and a long neck to put down.)
        let hoofed = self.hoofed();
        match act {
            // Up on its hind legs there's little of it before them.
            Act::Rear | Act::Spar => {
                // (Boxing, its paws are out.)
                b.nose = if act == Act::Spar { 0.6 } else { 0.36 } * nose;
                b.rump = 1.42 * rump;
                b.brow += if hoofed { 6.0 } else { 0.0 };
            }
            // Any way round.
            Act::Spin => {
                let most = nose.max(rump);
                (b.half, b.brow) = (most, most);
            }
            Act::Sit | Act::Howl | Act::Bark | Act::Huddle | Act::Wash | Act::Sleep => {
                // (It may lie on its side, its legs stretched out.)
                if act == Act::Sleep && !hoofed {
                    b.half = b.half.max(0.72 * nose);
                }
                b.rump += 3.0;
                b.brow += if hoofed { 14.0 } else { 3.0 };
                b.brow += if hoofed && act == Act::Sleep {
                    6.0
                } else {
                    0.0
                };
            }
            Act::Roll => {
                b.rump += if hoofed { 14.0 } else { 8.0 };
                b.half += 5.0;
                b.brow += if hoofed { 9.0 } else { 3.0 };
            }
            Act::Shake | Act::Spray => {
                b.half += 2.0;
                b.brow += if hoofed { 13.0 } else { 5.0 };
            }
            // Neck out, down to the grass.
            Act::Forage if hoofed => b.brow += 6.0,
            _ => {}
        }
        use Act::{Eat, Forage, Huddle, Pounce, Roll};
        if hoofed && matches!(act, Forage | Eat | Huddle | Pounce | Roll) {
            b.nose += 8.0;
        }
        Some(b.scaled(self.size(young)))
    }

    /// Whether it's on hooves: it grazes, and lies down with its legs under
    /// it.
    pub fn hoofed(self) -> bool {
        self.kind().hoofed
    }

    /// Whether it swims on top of the water.
    pub fn swims(self) -> bool {
        self.kind().swims
    }

    /// Whether it takes food from people at all.
    pub fn eats(self) -> bool {
        self.kind().eats
    }

    /// Where it's awake: by day, or from dusk to dawn.
    pub fn nocturnal(self) -> bool {
        self.kind().nocturnal
    }

    /// Whether it means harm, where the rules let it: a foe, no animal.
    pub fn hostile(self) -> bool {
        self.kind().hostile
    }

    /// The big cats: rare, and nobody's pets.
    pub fn big_cat(self) -> bool {
        self.kind().big_cat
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
    /// Winding up to throw something: time to get out of its way.
    Cast,
    /// Both arms up, for as long as [`SMASH`] or [`STOMP`] says, and down.
    Smash,
    /// Struck, and out of step for a moment.
    Flinch,
    /// Beaten: it falls to bits.
    Crumble,
    /// Up on its hind legs, boxing with somebody who's boxing back.
    Spar,
    /// Round and round after its own tail: [`SPIN`] seconds of it.
    Spin,
    /// Up in the air on all fours, for joy.
    Hop,
}

/// How long (seconds) one's after its tail before it gives up.
pub const SPIN: f64 = 2.4;
/// How long (seconds) a wrecker has its arms up before they come down.
pub const SMASH: f64 = 1.1;
/// And a colossus.
pub const STOMP: f64 = 1.5;

impl Act {
    pub const ALL: [Act; 36] = [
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
        Self::Cast,
        Self::Smash,
        Self::Flinch,
        Self::Crumble,
        Self::Spar,
        Self::Spin,
        Self::Hop,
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

/// How near (units) an animal has to be to be fed or told anything.
pub const REACH: f64 = 480.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animals_are_found_by_name() {
        assert_eq!(Species::by_name("duck"), Some((Species::Duck, None)));
        assert_eq!(
            Species::by_name("polar-bear"),
            Some((Species::Bear, Some(2)))
        );
        assert_eq!(Species::by_name("dragon"), None);
        let crab = band::sea_variant(SeaKind::Crab, 0);
        assert_eq!(Species::by_name("crab"), Some((Species::Sea, Some(crab))));
        assert_eq!(Species::by_name("goose"), Some((Species::Flock, Some(1))));
        assert_eq!(grade_named("dread-witch"), (2, "witch"));
        assert_eq!(grade_named("dreadful"), (0, "dreadful"));
        assert_eq!(Species::Witch.graded(1, 1), "hardened wizard");
        assert_eq!(Species::Snowman.graded(0, 0), "snowman");
        for s in Species::ALL {
            assert_eq!(
                Species::by_name(&format!("{s:?}")).map(|f| f.0),
                Some(s),
                "{s:?}"
            );
        }
    }
}
