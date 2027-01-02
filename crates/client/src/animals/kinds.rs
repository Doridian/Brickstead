//! What each kind does its own way, in how it holds itself and what's
//! heard of it. (How it's built is in `models/`, and how it lives, the
//! server's business.)

use brickstead_common::fauna::{Act, Species};

use crate::sound::{Ground, Sound};
use crate::tools::Struck;

/// A kind's own ways.
#[derive(Clone, Copy, Debug)]
pub struct Ways {
    /// How far down (radians) a beast's head goes to be at the ground, and
    /// how far up its tail is at ease.
    pub reach: f64,
    pub tail: f64,
    /// How upright a bird sits, how deep (units) it swims, and how often a
    /// second it beats its wings.
    pub upright: f64,
    pub draught: f64,
    pub flaps: f64,
    /// What's heard when it starts to do something.
    pub cries: &'static [(Act, Sound)],
    /// And every so many seconds or so, awake.
    pub murmur: Option<(f64, Sound)>,
}

const BEAST: Ways = Ways {
    reach: -0.8,
    tail: -0.6,
    upright: 0.0,
    draught: 3.2,
    flaps: 5.2,
    cries: &[(Act::Charge, Sound::Growl)],
    murmur: None,
};
/// Its tail hanging, the end curled up. (Mostly they're quiet.)
const BIG_CAT: Ways = Ways {
    reach: -0.9,
    tail: -0.75,
    murmur: Some((90.0, Sound::BigCat)),
    ..BEAST
};

pub trait Kind {
    fn ways(self) -> Ways;
}

impl Kind for Species {
    fn ways(self) -> Ways {
        let murmur = |every, sound| Some((every, sound));
        match self {
            Self::Bear => Ways {
                reach: -0.75,
                tail: 0.0,
                cries: &[(Act::Warn, Sound::Growl), (Act::Charge, Sound::BearRoar)],
                ..BEAST
            },
            // (Drawn elsewhere: `sealife/` and `flocks.rs`.)
            Self::Sea | Self::Flock => BEAST,
            Self::Wolf => Ways {
                reach: -0.95,
                tail: -0.95,
                cries: &[(Act::Howl, Sound::Howl), (Act::Charge, Sound::Growl)],
                ..BEAST
            },
            Self::Coyote => Ways {
                cries: &[
                    (Act::Howl, Sound::Coyote),
                    (Act::Bark, Sound::CoyoteYip),
                    (Act::Charge, Sound::Growl),
                ],
                ..Self::Wolf.ways()
            },
            Self::Fox => Ways {
                cries: &[(Act::Bark, Sound::Bark), (Act::Charge, Sound::Growl)],
                ..BEAST
            },
            Self::Raccoon => Ways {
                murmur: murmur(35.0, Sound::Raccoon),
                ..BEAST
            },
            // (Its tail up.)
            Self::Cat => Ways {
                tail: 0.35,
                murmur: murmur(35.0, Sound::Cat),
                ..BEAST
            },
            Self::Cougar => Ways {
                murmur: murmur(90.0, Sound::Cougar),
                ..BIG_CAT
            },
            Self::SnowLeopard => Ways {
                murmur: murmur(80.0, Sound::SnowLeopard),
                ..BIG_CAT
            },
            Self::Cheetah => Ways {
                murmur: murmur(45.0, Sound::Cheetah),
                ..BIG_CAT
            },
            Self::Lion => Ways {
                cries: &[
                    (Act::Howl, Sound::LionRoar),
                    (Act::Charge, Sound::LionRoar),
                    (Act::Warn, Sound::BigCat),
                ],
                ..BIG_CAT
            },
            Self::Tiger => Ways {
                cries: &[
                    (Act::Warn, Sound::TigerRoar),
                    (Act::Charge, Sound::TigerRoar),
                ],
                ..BIG_CAT
            },
            Self::Panther => BIG_CAT,
            Self::Squirrel => Ways {
                reach: -0.4,
                tail: 0.0,
                murmur: murmur(30.0, Sound::Squirrel),
                ..BEAST
            },
            Self::Rabbit => Ways {
                reach: -0.55,
                tail: 0.0,
                cries: &[(Act::Stamp, Sound::RabbitThump)],
                ..BEAST
            },
            Self::Hedgehog => Ways {
                reach: -0.4,
                tail: 0.0,
                murmur: murmur(18.0, Sound::Hedgehog),
                ..BEAST
            },
            Self::Skunk => Ways {
                tail: 0.35,
                cries: &[
                    (Act::Stamp, Sound::SkunkStamp),
                    (Act::Spray, Sound::SkunkSpray),
                ],
                ..BEAST
            },
            Self::Deer => Ways {
                reach: -1.95,
                tail: -0.5,
                cries: &[(Act::Warn, Sound::Stag), (Act::Charge, Sound::Stag)],
                murmur: murmur(50.0, Sound::Deer),
                ..BEAST
            },
            Self::Duck => Ways {
                flaps: 6.5,
                murmur: murmur(24.0, Sound::Quack),
                ..BEAST
            },
            Self::Parrot => Ways {
                upright: 0.75,
                flaps: 3.6,
                murmur: murmur(25.0, Sound::Parrot),
                ..BEAST
            },
            Self::Songbird => Ways {
                upright: 0.4,
                flaps: 9.0,
                murmur: murmur(25.0, Sound::Songbird),
                ..BEAST
            },
            Self::Crow => Ways {
                upright: 0.3,
                flaps: 4.2,
                cries: &[(Act::Bark, Sound::Crow)],
                ..BEAST
            },
            Self::Gull => Ways {
                upright: 0.1,
                draught: 4.6,
                flaps: 2.6,
                cries: &[
                    (Act::Bark, Sound::GullLong),
                    (Act::Flee, Sound::GullAlarm),
                    (Act::Warn, Sound::GullAlarm),
                    (Act::Fly, Sound::GullFlap),
                ],
                murmur: murmur(30.0, Sound::GullMutter),
                ..BEAST
            },
            Self::Bee => Ways {
                flaps: 17.0,
                murmur: murmur(5.0, Sound::Bee),
                ..BEAST
            },
            Self::RustHound => Ways {
                reach: -0.7,
                tail: 0.3,
                cries: &[
                    (Act::Alert, Sound::HoundGrowl),
                    (Act::Warn, Sound::HoundGrowl),
                    (Act::Pounce, Sound::HoundLeap),
                    (Act::Flinch, Sound::IronHit),
                    (Act::Crumble, Sound::FallsApart),
                ],
                murmur: murmur(12.0, Sound::HoundGrowl),
                ..BEAST
            },
            Self::Wrecker => Ways {
                reach: -0.5,
                tail: 0.0,
                cries: &[
                    (Act::Alert, Sound::Wrecker),
                    (Act::Smash, Sound::Creak),
                    (Act::Flinch, Sound::IronHit),
                    (Act::Crumble, Sound::FallsApart),
                ],
                murmur: murmur(14.0, Sound::Wrecker),
                ..BEAST
            },
            Self::Cinder => Ways {
                cries: &[
                    (Act::Cast, Sound::Kindle),
                    (Act::Strike, Sound::Throw),
                    (Act::Flinch, Sound::IronHit),
                    (Act::Crumble, Sound::FallsApart),
                ],
                ..BEAST
            },
            Self::Witch => Ways {
                cries: &[
                    (Act::Alert, Sound::Cackle),
                    (Act::Cast, Sound::Cast),
                    (Act::Strike, Sound::Swing),
                    (Act::Flinch, Sound::Rustle),
                    (Act::Crumble, Sound::Chime),
                ],
                murmur: murmur(20.0, Sound::Cackle),
                ..BEAST
            },
            Self::Bramble | Self::Scarecrow | Self::Snowman | Self::Colossus => roamer(self),
            Self::Grin | Self::Wireman | Self::Papercut => roamer(self),
            Self::BathDuck | Self::Snatchbox => roamer(self),
            Self::Unicorn | Self::Fairy | Self::Moth => skyborn(self),
            Self::Hive | Self::Butterfly => BEAST,
        }
    }
}

/// The foes of the land.
fn roamer(species: Species) -> Ways {
    let cries: &'static [(Act, Sound)] = match species {
        Species::Bramble => &[
            (Act::Alert, Sound::Rustle),
            (Act::Warn, Sound::Rustle),
            (Act::Charge, Sound::Throw),
            (Act::Flinch, Sound::Rustle),
            (Act::Crumble, Sound::Break { size: 0.4 }),
        ],
        Species::Scarecrow => &[
            (Act::Alert, Sound::Creak),
            (Act::Warn, Sound::Creak),
            (Act::Strike, Sound::Throw),
            (Act::Flinch, Sound::Rustle),
            (Act::Crumble, Sound::Break { size: 0.4 }),
        ],
        Species::Grin => &[
            (Act::Alert, Sound::Scrape),
            (Act::Warn, Sound::Creak),
            (Act::Pounce, Sound::Throw),
            (Act::Flinch, Sound::Rustle),
            (Act::Crumble, Sound::Break { size: 0.3 }),
        ],
        Species::Wireman => &[
            (Act::Alert, Sound::Groan),
            (Act::Warn, Sound::Creak),
            (Act::Strike, Sound::Throw),
            (Act::Crumble, Sound::Break { size: 0.6 }),
        ],
        // (Cardboard; and what one had, rattling about in it.)
        Species::Snatchbox => &[
            (Act::Warn, Sound::Scrape),
            (Act::Strike, Sound::Catch),
            (Act::Flee, Sound::Place { size: 0.3 }),
            (Act::Flinch, Sound::Pat),
            (Act::Crumble, Sound::Break { size: 0.5 }),
        ],
        // (Rubber, and water.)
        Species::BathDuck => &[
            (Act::Alert, Sound::Pat),
            (Act::Dabble, Sound::Peel),
            (Act::Hide, Sound::Splash),
            (Act::Pounce, Sound::Splash),
            (Act::Flinch, Sound::Pat),
            (Act::Crumble, Sound::Peel),
        ],
        // (Paper: it rustles, comes off something, and swishes.)
        Species::Papercut => &[
            (Act::Alert, Sound::Rustle),
            (Act::Warn, Sound::Peel),
            (Act::Strike, Sound::Swing),
            (Act::Flinch, Sound::Rustle),
            (Act::Crumble, Sound::Peel),
        ],
        Species::Snowman => &[
            (Act::Alert, Sound::Step(Ground::Snow)),
            (Act::Cast, Sound::Pick(Struck::Snow)),
            (Act::Strike, Sound::Throw),
            (Act::Flinch, Sound::Pick(Struck::Snow)),
            (Act::Crumble, Sound::Pick(Struck::Snow)),
        ],
        _ => &[
            (Act::Alert, Sound::Groan),
            (Act::Smash, Sound::Groan),
            (Act::Cast, Sound::Scrape),
            (Act::Strike, Sound::Throw),
            (Act::Huddle, Sound::Rockfall),
            (Act::Flinch, Sound::Pick(Struck::Rock)),
            (Act::Crumble, Sound::Rockfall),
        ],
    };
    Ways {
        reach: -0.5,
        tail: 0.0,
        cries,
        murmur: match species {
            Species::Scarecrow => Some((16.0, Sound::Creak)),
            Species::Colossus => Some((14.0, Sound::Groan)),
            Species::Grin => Some((9.0, Sound::Scrape)),
            Species::Wireman => Some((7.0, Sound::Creak)),
            Species::Papercut => Some((5.0, Sound::Rustle)),
            Species::BathDuck => Some((9.0, Sound::Swim)),
            Species::Snatchbox => Some((8.0, Sound::Scrape)),
            _ => None,
        },
        ..BEAST
    }
}

/// Those of the islands in the sky.
fn skyborn(species: Species) -> Ways {
    match species {
        // (Its tail hanging, but for when it runs.)
        Species::Unicorn => Ways {
            reach: -2.0,
            tail: -1.15,
            cries: &[(Act::Rear, Sound::Whinny), (Act::Flee, Sound::Whinny)],
            murmur: Some((50.0, Sound::Snort)),
            ..BEAST
        },
        Species::Fairy => Ways {
            flaps: 8.0,
            cries: &[(Act::Bow, Sound::Fairy), (Act::Roll, Sound::Fairy)],
            murmur: Some((40.0, Sound::Fairy)),
            ..BEAST
        },
        Species::Moth => Ways {
            flaps: 6.0,
            murmur: Some((8.0, Sound::Moth)),
            ..BEAST
        },
        _ => BEAST,
    }
}
