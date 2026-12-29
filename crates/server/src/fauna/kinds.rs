//! How each kind of animal lives: what thinks for it, how often it's hungry,
//! how far it goes and how it takes to being disturbed.
//!
//! (What it's like for both sides is in `common/src/fauna/kinds.rs`. Who
//! hunts whom and who avoids whom are about two kinds: `mind::hunts` and
//! `manners::avoids`. Where it lives is in `coming.rs`.)

use brickstead_common::fauna::Species;

/// What decides for one of a kind what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mind {
    /// Those on four legs: in groups, with needs (`beasts.rs`).
    Beast,
    /// Birds that perch (`birds.rs`).
    Bird,
    Gull,
    Duck,
    Fish,
    Crab,
    Squirrel,
    Bee,
    /// And moths.
    Butterfly,
    /// Those that mean harm (`foes/`).
    Foe,
    Fairy,
    /// One out of a shoal (`bands/strays.rs`).
    Stray,
    /// Nothing: it only hangs there.
    None,
}

#[derive(Clone, Copy, Debug)]
pub struct Ways {
    pub mind: Mind,
    /// So many groups of them there may be in a neighbourhood.
    pub lots: usize,
    /// How far apart (units) a family walks in line: the grown, and the
    /// young.
    pub gap: (f64, f64),
    /// How long (seconds) until it's as hungry, thirsty, lively and restless
    /// as it gets.
    pub food: f64,
    pub water: f64,
    pub play: f64,
    pub roam: f64,
    /// How far (units) it runs from what frightens it, and goes to be
    /// somewhere else.
    pub flees: (f64, f64),
    pub roams: (f64, f64),
    /// How far off it notices something to hunt, how long (seconds) it can
    /// run flat out, and how long it sits after that.
    pub notices: f64,
    pub sprint: ((f64, f64), (f64, f64)),
    /// How hard (units a second) it pushes whoever it hits.
    pub blow: f64,
    /// It stops and looks at who's there.
    pub looks: bool,
    /// Grown ones play, too.
    pub plays: bool,
    /// It howls at night, or roars.
    pub howls: bool,
}

const BEAST: Ways = Ways {
    mind: Mind::Beast,
    lots: 1,
    gap: (26.0, 26.0),
    food: 60.0,
    water: 240.0,
    play: 95.0,
    roam: 70.0,
    flees: (150.0, 350.0),
    roams: (150.0, 600.0),
    notices: 0.0,
    sprint: ((4.0, 7.0), (5.0, 9.0)),
    blow: 310.0,
    looks: false,
    plays: false,
    howls: false,
};
/// Rare, and by itself.
const BIG_CAT: Ways = Ways {
    food: 100.0,
    water: 200.0,
    play: 160.0,
    roam: 60.0,
    flees: (700.0, 1200.0),
    roams: (400.0, 1000.0),
    notices: 1500.0,
    sprint: ((3.0, 5.0), (7.0, 12.0)),
    looks: true,
    ..BEAST
};
const FOE: Ways = Ways {
    mind: Mind::Foe,
    lots: 2,
    ..BEAST
};
const BIRD: Ways = Ways {
    mind: Mind::Bird,
    flees: (200.0, 900.0),
    ..BEAST
};

pub trait Kind {
    fn ways(self) -> &'static Ways;
}

impl Kind for Species {
    fn ways(self) -> &'static Ways {
        match self {
            Self::Bear => &Ways {
                gap: (38.0, 38.0),
                // (Where there's water, there's fish.)
                water: 110.0,
                play: 130.0,
                roam: 80.0,
                flees: (500.0, 900.0),
                roams: (200.0, 700.0),
                blow: 400.0,
                looks: true,
                ..BEAST
            },
            Self::Wolf => &Ways {
                gap: (38.0, 38.0),
                food: 90.0,
                water: 220.0,
                play: 130.0,
                roam: 55.0,
                flees: (900.0, 1500.0),
                roams: (500.0, 1200.0),
                notices: 2200.0,
                looks: true,
                plays: true,
                howls: true,
                ..BEAST
            },
            Self::Coyote => &Ways {
                gap: (34.0, 26.0),
                food: 75.0,
                play: 110.0,
                roam: 55.0,
                flees: (900.0, 1500.0),
                roams: (350.0, 1000.0),
                notices: 1100.0,
                looks: true,
                plays: true,
                howls: true,
                ..BEAST
            },
            Self::Fox => &Ways {
                flees: (500.0, 900.0),
                notices: 800.0,
                looks: true,
                plays: true,
                ..BEAST
            },
            Self::Raccoon => &Ways {
                gap: (17.0, 17.0),
                food: 50.0,
                // (To wash what they've found.)
                water: 75.0,
                play: 110.0,
                roam: 80.0,
                flees: (500.0, 900.0),
                looks: true,
                plays: true,
                ..BEAST
            },
            Self::Cat => &Ways {
                food: 70.0,
                play: 80.0,
                flees: (500.0, 900.0),
                notices: 800.0,
                plays: true,
                ..BEAST
            },
            Self::Cougar | Self::SnowLeopard | Self::Panther => &BIG_CAT,
            Self::Cheetah => &Ways {
                roams: (500.0, 1200.0),
                // The fastest there is, and soon out of breath.
                sprint: ((2.5, 3.5), (14.0, 22.0)),
                ..BIG_CAT
            },
            Self::Lion => &Ways {
                gap: (38.0, 38.0),
                // Not often, but then they mean it.
                food: 150.0,
                water: 260.0,
                play: 180.0,
                roam: 140.0,
                flees: (500.0, 900.0),
                roams: (150.0, 600.0),
                blow: 400.0,
                plays: true,
                howls: true,
                ..BIG_CAT
            },
            Self::Tiger => &Ways {
                roams: (500.0, 1200.0),
                blow: 400.0,
                ..BIG_CAT
            },
            Self::Squirrel => &Ways {
                mind: Mind::Squirrel,
                lots: 2,
                ..BEAST
            },
            Self::Rabbit => &Ways {
                lots: 2,
                food: 30.0,
                water: 400.0,
                play: 120.0,
                roam: 130.0,
                flees: (320.0, 620.0),
                roams: (80.0, 260.0),
                looks: true,
                plays: true,
                ..BEAST
            },
            Self::Hedgehog => &Ways {
                food: 40.0,
                water: 220.0,
                play: 150.0,
                roam: 60.0,
                roams: (80.0, 260.0),
                ..BEAST
            },
            Self::Skunk => &Ways {
                gap: (17.0, 17.0),
                food: 40.0,
                water: 220.0,
                play: 150.0,
                roam: 60.0,
                ..BEAST
            },
            Self::Deer => &Ways {
                food: 35.0,
                water: 200.0,
                play: 170.0,
                roam: 90.0,
                flees: (900.0, 1500.0),
                roams: (180.0, 520.0),
                looks: true,
                ..BEAST
            },
            Self::Duck => &Ways {
                mind: Mind::Duck,
                lots: 2,
                gap: (17.0, 9.0),
                flees: (260.0, 460.0),
                ..BEAST
            },
            Self::Fish => &Ways {
                mind: Mind::Fish,
                lots: 2,
                ..BEAST
            },
            Self::Sea => &Ways {
                mind: Mind::Stray,
                ..BEAST
            },
            Self::Crab => &Ways {
                mind: Mind::Crab,
                flees: (60.0, 160.0),
                ..BEAST
            },
            Self::Parrot => &Ways {
                flees: (600.0, 1500.0),
                ..BIRD
            },
            Self::Songbird => &Ways { lots: 2, ..BIRD },
            Self::Crow => &BIRD,
            Self::Gull => &Ways {
                mind: Mind::Gull,
                lots: 2,
                ..BEAST
            },
            Self::Bee => &Ways {
                mind: Mind::Bee,
                ..BEAST
            },
            Self::Hive => &Ways {
                mind: Mind::None,
                ..BEAST
            },
            Self::RustHound | Self::Cinder | Self::Wrecker | Self::Witch => &FOE,
            Self::Bramble | Self::Scarecrow | Self::Snowman | Self::Colossus => &FOE,
            Self::Butterfly => &Ways {
                mind: Mind::Butterfly,
                lots: 2,
                flees: (60.0, 140.0),
                ..BEAST
            },
            Self::Unicorn | Self::Fairy | Self::Moth => skyborn(self),
        }
    }
}

/// Those of the islands in the sky.
fn skyborn(species: Species) -> &'static Ways {
    match species {
        Species::Unicorn => &Ways {
            gap: (44.0, 34.0),
            food: 40.0,
            water: 140.0,
            play: 110.0,
            roam: 90.0,
            flees: (600.0, 1100.0),
            roams: (180.0, 520.0),
            looks: true,
            plays: true,
            ..BEAST
        },
        Species::Fairy => &Ways {
            mind: Mind::Fairy,
            lots: 2,
            flees: (120.0, 260.0),
            ..BEAST
        },
        Species::Moth => &Ways {
            mind: Mind::Butterfly,
            lots: 2,
            flees: (60.0, 140.0),
            ..BEAST
        },
        _ => &BEAST,
    }
}
