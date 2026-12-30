//! What lives in the water, and what it's like.

/// A kind of sea life. (Saved by its number, with whoever's kept it: new ones
/// go to the end.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    // Shoals.
    Herring,
    Anthias,
    Tang,
    Idol,
    Tuna,
    Minnow,
    Perch,
    Lantern,
    // By themselves, or a few together.
    Jelly,
    Manta,
    Stingray,
    Turtle,
    Shark,
    Angler,
    // On the bottom.
    Octopus,
    Seahorse,
    Eel,
    Starfish,
    Crab,
    /// Another that keeps to the coral.
    Clown,
}

/// How those that swim go about it. Lengths in units, speeds in units a
/// second.
pub struct Traits {
    /// Fewest and most together.
    pub many: (u64, u64),
    pub speed: f64,
    /// How much room each keeps, and how much it takes.
    pub room: f64,
    pub body: f64,
    /// Strokes of its tail or fins a second.
    pub beat: f64,
    /// How far from where it lives it goes.
    pub roams: f64,
    /// How high over the bottom, at the least and the most.
    pub high: (f64, f64),
    /// How far off it is when it takes fright (0: nothing scares it).
    pub shy: f64,
}

impl Kind {
    pub const ALL: [Self; 20] = [
        Self::Herring,
        Self::Anthias,
        Self::Tang,
        Self::Idol,
        Self::Tuna,
        Self::Minnow,
        Self::Perch,
        Self::Lantern,
        Self::Jelly,
        Self::Manta,
        Self::Stingray,
        Self::Turtle,
        Self::Shark,
        Self::Angler,
        Self::Octopus,
        Self::Seahorse,
        Self::Eel,
        Self::Starfish,
        Self::Crab,
        Self::Clown,
    ];

    /// How it swims, if it's one of those that do.
    pub fn swims(self) -> Option<Traits> {
        let of = |many, (speed, beat), (room, body), (roams, high), shy| Traits {
            many,
            speed,
            room,
            body,
            beat,
            roams,
            high,
            shy,
        };
        Some(match self {
            Self::Herring => of(
                (38, 64),
                (85.0, 3.2),
                (15.0, 5.0),
                (560.0, (90.0, 420.0)),
                190.0,
            ),
            Self::Anthias => of(
                (18, 30),
                (30.0, 3.0),
                (15.0, 5.0),
                (60.0, (28.0, 75.0)),
                120.0,
            ),
            Self::Clown => of(
                (4, 9),
                (26.0, 3.0),
                (17.0, 5.0),
                (50.0, (18.0, 50.0)),
                100.0,
            ),
            Self::Tang => of(
                (5, 10),
                (36.0, 2.4),
                (22.0, 6.0),
                (170.0, (24.0, 80.0)),
                120.0,
            ),
            Self::Idol => of(
                (2, 4),
                (32.0, 2.0),
                (24.0, 7.0),
                (190.0, (24.0, 80.0)),
                110.0,
            ),
            Self::Tuna => of(
                (6, 11),
                (190.0, 2.6),
                (48.0, 9.0),
                (640.0, (200.0, 700.0)),
                230.0,
            ),
            Self::Minnow => of(
                (14, 26),
                (45.0, 4.0),
                (10.0, 3.0),
                (120.0, (7.0, 45.0)),
                130.0,
            ),
            Self::Perch => of(
                (3, 6),
                (30.0, 2.0),
                (24.0, 6.0),
                (140.0, (10.0, 40.0)),
                130.0,
            ),
            Self::Lantern => of(
                (16, 28),
                (34.0, 3.0),
                (20.0, 5.0),
                (260.0, (60.0, 300.0)),
                120.0,
            ),
            Self::Jelly => of(
                (6, 12),
                (9.0, 0.42),
                (75.0, 12.0),
                (150.0, (70.0, 460.0)),
                0.0,
            ),
            Self::Manta => of(
                (1, 3),
                (75.0, 0.32),
                (150.0, 16.0),
                (620.0, (130.0, 420.0)),
                0.0,
            ),
            Self::Stingray => of(
                (1, 2),
                (48.0, 0.7),
                (90.0, 9.0),
                (330.0, (14.0, 24.0)),
                95.0,
            ),
            Self::Turtle => of(
                (1, 2),
                (44.0, 0.42),
                (90.0, 14.0),
                (420.0, (50.0, 330.0)),
                70.0,
            ),
            Self::Shark => of(
                (1, 1),
                (92.0, 0.75),
                (120.0, 16.0),
                (680.0, (60.0, 330.0)),
                0.0,
            ),
            Self::Angler => of(
                (1, 2),
                (15.0, 0.9),
                (110.0, 12.0),
                (190.0, (35.0, 120.0)),
                0.0,
            ),
            _ => return None,
        })
    }

    /// Whether it's seen from further off than most.
    pub fn large(self) -> bool {
        matches!(self, Self::Shark | Self::Manta | Self::Tuna)
    }

    /// Whether the others keep away from it.
    pub fn feared(self) -> bool {
        matches!(self, Self::Shark | Self::Tuna)
    }

    /// Whether it goes near the surface at night, wherever it is by day.
    pub fn rises(self) -> bool {
        matches!(self, Self::Lantern | Self::Herring)
    }

    /// Whether it's found by coral, or among weeds, only.
    pub fn grows_by(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Seahorse => Some(&["seaweed", "coral_fan"]),
            _ => None,
        }
    }

    /// Whether it would rather be there.
    pub fn likes(self) -> &'static [&'static str] {
        match self {
            Self::Anthias | Self::Tang | Self::Idol | Self::Clown => &["coral_fan", "dome_2x2"],
            Self::Octopus => &["dome_2x2", "coral_fan", "seaweed"],
            Self::Seahorse => &["seaweed", "coral_fan"],
            _ => &[],
        }
    }

    /// How many looks it has; of jellyfish, not counting that they glow.
    pub fn looks(self) -> u8 {
        match self {
            Self::Anthias | Self::Tang | Self::Crab => 2,
            Self::Jelly | Self::Starfish => 3,
            _ => 1,
        }
    }

    /// What it's called.
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    /// The piece it is in a bag, for those that are caught.
    pub fn piece(self) -> Option<&'static str> {
        Some(match self {
            Self::Herring => "fish_herring",
            Self::Anthias => "fish_anthias",
            Self::Tang => "fish_tang",
            Self::Idol => "fish_idol",
            Self::Tuna => "fish_tuna",
            Self::Minnow => "fish_minnow",
            Self::Perch => "fish_perch",
            Self::Lantern => "fish_lantern",
            Self::Seahorse => "fish_seahorse",
            Self::Starfish => "fish_starfish",
            Self::Crab => "fish_crab",
            Self::Clown => "fish_clown",
            _ => return None,
        })
    }

    /// The one that piece `name` is.
    pub fn of_piece(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.piece() == Some(name))
    }

    /// How many half hearts it mends, eaten. (Nobody eats the others.)
    pub fn mends(self) -> u8 {
        match self {
            Self::Tuna => 8,
            Self::Perch | Self::Crab => 4,
            Self::Herring => 3,
            Self::Minnow | Self::Lantern => 2,
            _ => 0,
        }
    }

    /// Whether it takes food from people.
    pub fn eats(self) -> bool {
        !matches!(self, Self::Jelly | Self::Eel | Self::Starfish)
    }

    /// Whether it takes a bait.
    pub fn bites(self) -> bool {
        matches!(
            self,
            Self::Herring
                | Self::Anthias
                | Self::Tang
                | Self::Idol
                | Self::Tuna
                | Self::Minnow
                | Self::Perch
                | Self::Lantern
                | Self::Clown
        )
    }

    /// Times it has to be fed before it's somebody's; none if it never is.
    pub fn trusts_after(self) -> Option<u8> {
        match self {
            Self::Turtle => Some(3),
            Self::Octopus => Some(4),
            _ => None,
        }
    }

    /// Whether it lets somebody hold on to it.
    pub fn carries(self) -> bool {
        matches!(self, Self::Manta | Self::Turtle)
    }

    /// How many half hearts touching it costs.
    pub fn stings(self) -> u8 {
        match self {
            Self::Jelly => 2,
            Self::Stingray => 4,
            _ => 0,
        }
    }

    /// Half how long, or how wide, the most of it is (units).
    pub fn half(self) -> f64 {
        match self {
            Self::Shark => 40.0,
            Self::Manta => 38.0,
            Self::Tuna | Self::Turtle => 20.0,
            Self::Jelly | Self::Stingray | Self::Angler => 16.0,
            Self::Octopus => 14.0,
            _ => 8.0,
        }
    }
}

/// What they're called, in order.
pub const NAMES: [&str; Kind::ALL.len()] = [
    "silver herring",
    "anthias",
    "tang",
    "moorish idol",
    "tuna",
    "minnow",
    "perch",
    "lanternfish",
    "jellyfish",
    "manta",
    "stingray",
    "turtle",
    "shark",
    "anglerfish",
    "octopus",
    "seahorse",
    "garden eel",
    "starfish",
    "rock crab",
    "clownfish",
];
