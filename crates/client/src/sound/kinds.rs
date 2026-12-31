//! The sounds there are: their files, how loud and how far they're heard.

use crate::tools::Struck;

/// What's walked on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Brick,
    Grass,
    Sand,
    Snow,
    Wood,
    /// A floor with a film of water on it.
    Wet,
    Carpet,
}

/// The game's sounds. `size` (0 small to 1 big) lowers a brick's pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    RifleShot,
    RifleFar,
    RifleDry,
    MagOut,
    MagIn,
    RifleBolt,
    Selector,
    /// A brick snapping into place.
    Place {
        size: f32,
    },
    /// A brick coming off, with its bits rattling down.
    Break {
        size: f32,
    },
    Step(Ground),
    /// A stroke, or a step in the shallows.
    Swim,
    /// Landing from a fall.
    Land,
    /// Falling or wading into water.
    Splash,
    /// An ice pick biting into a wall, scraping down it, and glancing off
    /// one it can't bite.
    Pick(Struck),
    Scrape,
    Glance,
    /// A sticky glove patted on a wall, and coming off it.
    Pat,
    Peel,
    /// Clothes, as one crouches or lies down or gets up.
    Rustle,
    /// A pick through the air.
    Swing,
    /// A grappling hook thrown, and catching, and its rope pulled in.
    Throw,
    Catch,
    Reel,
    /// A glider spreading, and folding.
    Wing,
    Fold,
    /// A chat line arriving.
    Chat,
    /// Picking a shape, colour or turn.
    Tick,
    /// Thunder, `near` 1 close by (a crack, then rolling) to 0 far away
    /// (a low rumble).
    Thunder {
        near: f32,
    },
    /// Lightning's from cloud to cloud, crackling across the sky.
    SkyThunder,
    /// A volcano's, and the ground shaking by it.
    Eruption,
    Quake,
    /// A wolf's, far over the hills.
    Howl,
    /// A bear's, low: that's near enough.
    Growl,
    /// One charging.
    BearRoar,
    LionRoar,
    TigerRoar,
    /// A panther's, or any big cat's that has none of its own: low, and like
    /// sawing.
    BigCat,
    Cougar,
    Cheetah,
    SnowLeopard,
    /// A big animal's blow.
    PawHit,
    /// An angry one's.
    Stag,
    Hedgehog,
    SkunkStamp,
    SkunkSpray,
    RabbitThump,
    /// A fox's: three hoarse yaps, [`BARK_EVERY`] apart; and what it does at
    /// night.
    Bark,
    FoxScream,
    Quack,
    Duckling,
    Songbird,
    Parrot,
    Deer,
    Raccoon,
    Cat,
    Squirrel,
    Bee,
    /// Seen near by, and heard from afar, too (`soundscape`).
    Crow,
    Coyote,
    /// One of a pack, yapping.
    CoyoteYip,
    // Flocks passing over.
    Goose,
    Gull,
    /// One's long laughing call, its alarm, and what it says to itself.
    GullLong,
    GullAlarm,
    GullMutter,
    /// One diving into the sea, and taking off.
    GullDive,
    GullFlap,
    Starlings,
    // Heard from afar, never seen (see `soundscape`).
    Owl,
    Woodpecker,
    Frog,
    Eagle,
    JungleCall,
    Cricket,
    Dog,
    ShipHorn,
    Drip,
    Rockfall,
    Ice,
    Groan,
    Chime,
    // Foes': a hound's growl and leap, any of iron being struck, and falling
    // to bits.
    HoundGrowl,
    HoundLeap,
    IronHit,
    FallsApart,
    /// A cinder's shell opening, and its ember bursting.
    Kindle,
    EmberBurst,
    /// A wrecker, raising its arms, and bringing them down.
    Wrecker,
    Creak,
    Slam,
    /// A witch or wizard, winding up a star, being elsewhere, and the star
    /// bursting.
    Cackle,
    Cast,
    Blink,
    StarBurst,
    // Those of the sky islands.
    Whinny,
    Snort,
    Fairy,
    Moth,
    /// Far off between the islands.
    Whale,
    Bat,
    // Those of the backrooms: steam let off, a knock in the pipes, a tube
    // about to go, and a door slammed somewhere.
    Steam,
    PipeKnock,
    Flicker,
    FarDoor,
    /// One close by, that somebody uses.
    DoorOpen,
    DoorShut,
    // A breaker's thrown, or blows up, and the lamps go out, or come back.
    Lever,
    Blast,
    LightsOut,
    LightsBack,
}

/// Seconds from one of a fox's yaps to the next.
pub const BARK_EVERY: f64 = 0.3;

macro_rules! file {
    ($name:expr) => {
        File {
            name: $name,
            #[cfg(not(target_arch = "wasm32"))]
            bytes: include_bytes!(concat!("../../sounds/", $name, ".ogg")),
        }
    };
}

/// The files of a sound's takes. (Statics, so that each is there once: they're
/// known by where they are.)
macro_rules! takes {
    ($($name:literal: $($k:literal)*),+) => {
        {
            static TAKES: &[File] =
                &[$($(file!(concat!($name, "_", $k))),*),+];
            TAKES
        }
    };
}

/// A sound file. The browser gets each as it's needed (`web/files.rs`): all
/// of them are 8 MB, and the rest of the game's a fifth of that.
#[derive(Clone, Copy, Debug)]
pub(super) struct File {
    pub name: &'static str,
    #[cfg(not(target_arch = "wasm32"))]
    pub bytes: &'static [u8],
}

impl Sound {
    /// Its takes, of which one's played.
    pub(super) fn takes(self) -> &'static [File] {
        match self {
            Sound::RifleShot => takes!("rifle_shot": 1 2 3 4),
            Sound::RifleFar => takes!("rifle_far": 1 2 3),
            Sound::RifleDry => takes!("rifle_dry": 1 2),
            Sound::MagOut => takes!("rifle_mag_out": 1 2),
            Sound::MagIn => takes!("rifle_mag_in": 1 2),
            Sound::RifleBolt => takes!("rifle_bolt": 1 2),
            Sound::Selector => takes!("rifle_select": 1 2),
            Sound::Place { .. } => takes!("place": 1 2 3 4 5 6),
            Sound::Break { .. } => takes!("break": 1 2 3 4 5),
            Sound::Step(Ground::Brick) => takes!("step_brick": 1 2 3 4 5 6),
            Sound::Step(Ground::Grass) => takes!("step_grass": 1 2 3 4 5 6),
            Sound::Step(Ground::Sand) => takes!("step_sand": 1 2 3 4 5 6),
            Sound::Step(Ground::Snow) => takes!("step_snow": 1 2 3 4 5 6),
            Sound::Step(Ground::Carpet) => takes!("step_carpet": 1 2 3 4 5),
            Sound::Step(Ground::Wood) => takes!("step_wood": 1 2 3 4 5),
            Sound::Step(Ground::Wet) => takes!("step_wet": 1 2 3 4 5),
            Sound::Swim => takes!("swim": 1 2 3 4 5),
            Sound::Land => takes!("land": 1 2 3 4),
            Sound::Splash => takes!("splash": 1 2 3 4),
            Sound::Pick(Struck::Ice) => takes!("pick_ice": 1 2 3 4 5),
            Sound::Pick(Struck::Rock) => takes!("pick_rock": 1 2 3 4 5),
            Sound::Pick(Struck::Snow) => takes!("pick_snow": 1 2 3 4),
            Sound::Pick(Struck::Soil) => takes!("pick_soil": 1 2 3 4),
            Sound::Pick(Struck::Wood) => takes!("pick_wood": 1 2 3 4),
            Sound::Pick(Struck::Brick) => takes!("claw_brick": 1 2 3 4),
            Sound::Pat => takes!("glove_pat": 1 2 3 4),
            Sound::Peel => takes!("glove_peel": 1 2 3 4),
            Sound::Rustle => takes!("rustle": 1 2 3 4),
            Sound::Scrape => takes!("pick_scrape": 1 2 3),
            Sound::Glance => takes!("pick_glance": 1 2 3 4),
            Sound::Swing => Sound::Swim.takes(),
            Sound::Throw => takes!("hook_throw": 1 2 3),
            Sound::Catch => takes!("hook_catch": 1 2 3 4),
            Sound::Reel => takes!("rope_creak": 1 2 3 4),
            Sound::Wing => takes!("wing_open": 1 2 3),
            Sound::Fold => takes!("wing_fold": 1 2 3),
            Sound::Chat => takes!("chat": 1),
            Sound::Tick => takes!("tick": 1),
            Sound::Thunder { near } if near > 0.85 => takes!("thunder_near": 1 2 3 4),
            Sound::Thunder { near } if near > 0.3 => takes!("thunder_mid": 1 2 3 4),
            Sound::Thunder { .. } => takes!("thunder_far": 1 2 3 4),
            Sound::SkyThunder => takes!("thunder_sky": 1 2 3 4),
            Sound::Eruption => takes!("eruption": 1 2 3 4),
            Sound::Quake => takes!("quake": 1 2 3),
            Sound::Howl => takes!(
                "howl": 1 2 3 4, "howl_low": 1 2, "howl_broken": 1 2,
                "howl_rising": 1 2, "howl_short": 1 2, "howl_bark": 1 2,
                "howl_young": 1 2 3
            ),
            Sound::Growl => takes!("growl": 1 2 3 4),
            Sound::BearRoar => takes!("bear_roar": 1 2 3 4),
            Sound::LionRoar => takes!("lion_roar": 1 2 3),
            Sound::TigerRoar => takes!("tiger_roar": 1 2 3),
            Sound::BigCat => takes!("big_cat": 1 2 3 4),
            Sound::Cougar => takes!("cougar": 1 2 3),
            Sound::Cheetah => takes!("cheetah": 1 2 3 4),
            Sound::SnowLeopard => takes!("snow_leopard": 1 2 3),
            Sound::PawHit => takes!("paw_hit": 1 2 3 4),
            Sound::Stag => takes!("stag": 1 2 3),
            Sound::Hedgehog => takes!("hedgehog": 1 2 3 4),
            Sound::SkunkStamp => takes!("skunk_stamp": 1 2 3),
            Sound::SkunkSpray => takes!("skunk_spray": 1 2 3),
            Sound::RabbitThump => takes!("rabbit_thump": 1 2 3),
            Sound::Bark => takes!("fox_bark": 1 2 3 4 5),
            Sound::FoxScream => takes!("fox_scream": 1 2 3 4 5),
            Sound::Quack => takes!("quack": 1 2 3 4 5),
            Sound::Duckling => takes!("duckling": 1 2 3 4),
            Sound::Songbird => takes!("songbird": 1 2 3 4 5 6 7 8 9 10),
            Sound::Parrot => takes!("parrot": 1 2 3 4 5),
            Sound::Deer => takes!("deer": 1 2 3 4),
            Sound::Raccoon => takes!("raccoon": 1 2 3 4),
            Sound::Cat => takes!("cat": 1 2 3 4 5),
            Sound::Squirrel => takes!("squirrel": 1 2 3 4),
            Sound::Bee => takes!("bee": 1 2 3 4),
            Sound::Goose => takes!("goose": 1 2 3 4 5 6),
            Sound::Gull => takes!("gull": 1 2 3 4 5 6),
            Sound::GullLong => takes!("gull_long": 1 2 3),
            Sound::GullAlarm => takes!("gull_alarm": 1 2 3 4),
            Sound::GullMutter => takes!("gull_mutter": 1 2 3 4),
            Sound::GullDive => takes!("gull_dive": 1 2 3),
            Sound::GullFlap => takes!("gull_flap": 1 2 3),
            Sound::Starlings => takes!("starlings": 1 2 3 4),
            Sound::Owl => takes!("owl": 1 2 3 4),
            Sound::Woodpecker => takes!("woodpecker": 1 2 3 4),
            Sound::Crow => takes!("crow": 1 2 3 4),
            Sound::Frog => takes!("frog": 1 2 3 4 5),
            Sound::Eagle => takes!("eagle": 1 2 3),
            Sound::JungleCall => takes!("jungle_call": 1 2 3 4 5),
            Sound::Coyote => takes!("coyote": 1 2 3),
            Sound::CoyoteYip => takes!("coyote_yip": 1 2 3 4 5 6),
            Sound::Cricket => takes!("cricket": 1 2 3 4 5 6),
            Sound::Dog => takes!("dog": 1 2 3),
            Sound::ShipHorn => takes!("ship_horn": 1 2 3),
            Sound::Drip => takes!("drip": 1 2 3 4 5),
            Sound::Rockfall => takes!("rockfall": 1 2 3 4),
            Sound::Ice => takes!("ice": 1 2 3 4),
            Sound::Groan => takes!("groan": 1 2 3 4 5),
            Sound::Chime => takes!("chime": 1 2 3 4 5),
            Sound::HoundGrowl => takes!("hound_growl": 1 2 3),
            Sound::HoundLeap => takes!("hound_leap": 1 2 3),
            Sound::IronHit => takes!("iron_hit": 1 2 3 4),
            Sound::FallsApart => takes!("falls_apart": 1 2 3),
            Sound::Kindle => takes!("kindle": 1 2 3),
            Sound::EmberBurst => takes!("ember_burst": 1 2 3),
            Sound::Wrecker => takes!("wrecker": 1 2 3),
            Sound::Creak => takes!("creak": 1 2 3),
            Sound::Slam => takes!("slam": 1 2 3),
            Sound::Cackle => takes!("cackle": 1 2 3 4),
            Sound::Cast => takes!("cast": 1 2 3),
            Sound::Blink => takes!("blink": 1 2 3),
            Sound::StarBurst => takes!("star_burst": 1 2 3),
            Sound::Whinny => takes!("whinny": 1 2 3),
            Sound::Snort => takes!("snort": 1 2 3),
            Sound::Fairy => takes!("fairy": 1 2 3 4),
            Sound::Moth => takes!("moth": 1 2 3),
            Sound::Whale => takes!("whale": 1 2 3),
            Sound::Bat => takes!("bat": 1 2 3),
            Sound::Steam => takes!("steam": 1 2 3 4),
            Sound::Blast => takes!("breaker_blast": 1 2 3),
            Sound::LightsOut => takes!("lights_out": 1 2 3),
            Sound::LightsBack => takes!("lights_back": 1 2 3 4),
            Sound::Lever => takes!("breaker_lever": 1 2 3 4),
            Sound::PipeKnock => takes!("pipe_knock": 1 2 3 4),
            Sound::Flicker => takes!("tube_flicker": 1 2 3),
            Sound::FarDoor => takes!("far_door": 1 2 3),
            Sound::DoorOpen => takes!("door_open": 1 2 3),
            Sound::DoorShut => takes!("door_shut": 1 2 3),
        }
    }

    /// How loud it is by itself (the files are all as loud as they go), and
    /// how much its pitch varies either way.
    pub(super) fn level(self) -> (f32, f32) {
        match self {
            // (As loud as goes, over everything else.)
            Sound::RifleShot => (2.0, 0.006),
            Sound::RifleFar => (0.82, 0.035),
            Sound::RifleDry | Sound::MagOut | Sound::MagIn | Sound::RifleBolt | Sound::Selector => {
                (0.48, 0.04)
            }
            Sound::Place { .. } => (0.5, 0.05),
            Sound::Break { .. } => (0.45, 0.06),
            Sound::Step(_) => (0.16, 0.09),
            Sound::Swim => (0.2, 0.08),
            Sound::Land => (0.4, 0.05),
            Sound::Splash => (0.5, 0.06),
            Sound::Pick(_) => (0.35, 0.1),
            Sound::Scrape | Sound::Glance => (0.3, 0.12),
            Sound::Pat => (0.35, 0.1),
            Sound::Peel => (0.25, 0.12),
            Sound::Rustle => (0.2, 0.1),
            Sound::Swing => (0.15, 0.1),
            Sound::Throw => (0.35, 0.08),
            Sound::Catch => (0.5, 0.05),
            Sound::Reel => (0.2, 0.12),
            Sound::Wing | Sound::Fold => (0.45, 0.06),
            Sound::Chat | Sound::Tick => (0.14, 0.0),
            Sound::Thunder { .. } | Sound::Eruption | Sound::Quake => (1.0, 0.08),
            Sound::SkyThunder => (0.8, 0.1),
            // (No two wolves have quite the same voice.)
            Sound::Howl => (0.5, 0.12),
            Sound::Growl | Sound::BigCat => (0.5, 0.05),
            Sound::BearRoar | Sound::LionRoar | Sound::TigerRoar | Sound::PawHit => (0.7, 0.06),
            Sound::Hedgehog | Sound::RabbitThump | Sound::Cheetah => (0.25, 0.08),
            Sound::CoyoteYip => (0.4, 0.12),
            Sound::Bark | Sound::FoxScream | Sound::Goose | Sound::Gull => (0.45, 0.06),
            Sound::GullLong | Sound::GullAlarm => (0.4, 0.08),
            Sound::GullMutter | Sound::GullFlap => (0.25, 0.1),
            Sound::GullDive => (0.35, 0.1),
            Sound::Bee => (0.2, 0.08),
            Sound::Cricket => (0.12, 0.1),
            Sound::Duckling | Sound::Squirrel | Sound::Raccoon | Sound::Deer => (0.25, 0.06),
            Sound::Wrecker | Sound::Slam | Sound::FallsApart => (0.6, 0.08),
            Sound::HoundGrowl | Sound::EmberBurst | Sound::StarBurst => (0.45, 0.08),
            Sound::Fairy | Sound::Snort => (0.25, 0.1),
            Sound::Moth | Sound::Bat => (0.12, 0.1),
            Sound::Steam => (0.4, 0.12),
            Sound::Flicker => (0.2, 0.1),
            Sound::Blast => (0.7, 0.06),
            Sound::LightsOut | Sound::LightsBack => (0.45, 0.04),
            _ => (0.35, 0.05),
        }
    }

    /// How far off (units) it's half as loud: howls carry; most are only
    /// heard near by.
    pub(super) fn reach(self) -> f64 {
        match self {
            Sound::RifleShot | Sound::RifleFar => 2200.0,
            Sound::Howl | Sound::LionRoar => 2500.0,
            Sound::Cougar | Sound::TigerRoar => 1500.0,
            Sound::Hedgehog => 150.0,
            Sound::Coyote | Sound::FoxScream => 2000.0,
            Sound::CoyoteYip => 1500.0,
            Sound::Goose => 1600.0,
            Sound::Crow => 900.0,
            Sound::Starlings => 700.0,
            Sound::Bark | Sound::Gull | Sound::GullLong | Sound::GullAlarm => 1200.0,
            Sound::Whale => 4000.0,
            Sound::Wrecker | Sound::Slam | Sound::Cackle | Sound::Blast => 900.0,
            Sound::Bee | Sound::Moth => 120.0,
            Sound::Bat | Sound::Steam => 250.0,
            _ => 500.0,
        }
    }

    /// Whether it's of the world round about, not something done: as loud
    /// as the player has nature.
    pub(super) fn wild(self) -> bool {
        !matches!(
            self,
            Sound::Place { .. }
                | Sound::RifleShot
                | Sound::RifleFar
                | Sound::RifleDry
                | Sound::MagOut
                | Sound::MagIn
                | Sound::RifleBolt
                | Sound::Selector
                | Sound::Break { .. }
                | Sound::Step(_)
                | Sound::Swim
                | Sound::Land
                | Sound::Splash
                | Sound::Pick(_)
                | Sound::Scrape
                | Sound::Glance
                | Sound::Pat
                | Sound::Peel
                | Sound::Rustle
                | Sound::Swing
                | Sound::Throw
                | Sound::Catch
                | Sound::Reel
                | Sound::Wing
                | Sound::Fold
                | Sound::DoorOpen
                | Sound::DoorShut
                | Sound::Lever
                | Sound::Chat
                | Sound::Tick
        )
    }
}

impl Sound {
    /// Whether it's heard from outdoors: dully, from in a house.
    pub(super) fn outside(self) -> bool {
        self.wild()
            && !matches!(
                self,
                Sound::Drip
                    | Sound::Rockfall
                    | Sound::Groan
                    | Sound::Quake
                    | Sound::Steam
                    | Sound::PipeKnock
                    | Sound::Flicker
                    | Sound::FarDoor
                    | Sound::Blast
                    | Sound::LightsOut
                    | Sound::LightsBack
            )
    }
}

/// Sounds that go on for as long as they last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambience {
    /// Single drops, near by: on bricks, in puddles.
    Patter,
    /// The rush of heavy rain all round.
    Downpour,
    /// Rain on the roof one's under.
    Roof,
    /// Wind, rising and falling: all that's heard of snow.
    Wind,
    Breeze,
    /// Birds in the woods, by day.
    Woods,
    Crickets,
    Jungle,
    JungleNight,
    Desert,
    Sea,
    Stream,
    Waterfall,
    City,
    /// A heavenly city's fountains and chimes.
    Heaven,
    Cave,
    /// Far under the ground.
    Depths,
    Lava,
    /// Up among the sky islands.
    Heights,
    Underwater,
    /// Jet engines running.
    Jet,
    /// Water pumps running.
    Pump,
    /// Fluorescent tubes, in the backrooms.
    Hum,
    /// Their boiler rooms, their pools and their car park.
    Boiler,
    Baths,
    CarPark,
}

pub(super) const AMBIENCES: usize = Ambience::ALL.len();

/// How loud each ambience is.
pub type Mix = [f32; AMBIENCES];

impl Ambience {
    pub const ALL: [Self; 26] = [
        Self::Patter,
        Self::Downpour,
        Self::Roof,
        Self::Wind,
        Self::Breeze,
        Self::Woods,
        Self::Crickets,
        Self::Jungle,
        Self::JungleNight,
        Self::Desert,
        Self::Sea,
        Self::Stream,
        Self::Waterfall,
        Self::City,
        Self::Heaven,
        Self::Cave,
        Self::Depths,
        Self::Lava,
        Self::Heights,
        Self::Underwater,
        Self::Jet,
        Self::Pump,
        Self::Hum,
        Self::Boiler,
        Self::Baths,
        Self::CarPark,
    ];

    /// Whether it's outdoors: heard dully from in a house.
    pub(super) fn outside(self) -> bool {
        !matches!(
            self,
            Self::Roof
                | Self::Stream
                | Self::Waterfall
                | Self::Cave
                | Self::Depths
                | Self::Lava
                | Self::Underwater
                | Self::Pump
                | Self::Hum
                | Self::Boiler
                | Self::Baths
                | Self::CarPark
        )
    }

    pub(super) fn file(self) -> File {
        macro_rules! round {
            ($name:literal) => {{
                static ROUND: File = file!($name);
                ROUND
            }};
        }
        match self {
            Self::Patter => round!("patter"),
            Self::Downpour => round!("downpour"),
            Self::Roof => round!("roof"),
            Self::Wind => round!("wind"),
            Self::Breeze => round!("breeze"),
            Self::Woods => round!("woods"),
            Self::Crickets => round!("crickets"),
            Self::Jungle => round!("jungle"),
            Self::JungleNight => round!("jungle_night"),
            Self::Desert => round!("desert"),
            Self::Sea => round!("sea"),
            Self::Stream => round!("stream"),
            Self::Waterfall => round!("waterfall"),
            Self::City => round!("city"),
            Self::Heaven => round!("heaven"),
            Self::Cave => round!("cave"),
            Self::Depths => round!("depths"),
            Self::Lava => round!("lava"),
            Self::Heights => round!("heights"),
            Self::Underwater => round!("underwater"),
            Self::Jet => round!("jet"),
            Self::Pump => round!("pump"),
            Self::Hum => round!("hum"),
            Self::Boiler => round!("boiler"),
            Self::Baths => round!("baths"),
            Self::CarPark => round!("car_park"),
        }
    }
}
