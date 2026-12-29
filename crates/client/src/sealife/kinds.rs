//! What lives in the water, what it's like, and where and when it's found.

use brickstead_worldgen::noise::hash3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    pub const ALL: [Kind; 19] = [
        Kind::Herring,
        Kind::Anthias,
        Kind::Tang,
        Kind::Idol,
        Kind::Tuna,
        Kind::Minnow,
        Kind::Perch,
        Kind::Lantern,
        Kind::Jelly,
        Kind::Manta,
        Kind::Stingray,
        Kind::Turtle,
        Kind::Shark,
        Kind::Angler,
        Kind::Octopus,
        Kind::Seahorse,
        Kind::Eel,
        Kind::Starfish,
        Kind::Crab,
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
            Kind::Herring => of(
                (38, 64),
                (85.0, 3.2),
                (15.0, 5.0),
                (560.0, (90.0, 420.0)),
                190.0,
            ),
            Kind::Anthias => of(
                (18, 30),
                (30.0, 3.0),
                (15.0, 5.0),
                (60.0, (28.0, 75.0)),
                120.0,
            ),
            Kind::Tang => of(
                (5, 10),
                (36.0, 2.4),
                (22.0, 6.0),
                (170.0, (24.0, 80.0)),
                120.0,
            ),
            Kind::Idol => of(
                (2, 4),
                (32.0, 2.0),
                (24.0, 7.0),
                (190.0, (24.0, 80.0)),
                110.0,
            ),
            Kind::Tuna => of(
                (6, 11),
                (190.0, 2.6),
                (48.0, 9.0),
                (640.0, (200.0, 700.0)),
                230.0,
            ),
            Kind::Minnow => of(
                (14, 26),
                (45.0, 4.0),
                (10.0, 3.0),
                (120.0, (7.0, 45.0)),
                130.0,
            ),
            Kind::Perch => of(
                (3, 6),
                (30.0, 2.0),
                (24.0, 6.0),
                (140.0, (10.0, 40.0)),
                130.0,
            ),
            Kind::Lantern => of(
                (16, 28),
                (34.0, 3.0),
                (20.0, 5.0),
                (260.0, (60.0, 300.0)),
                120.0,
            ),
            Kind::Jelly => of(
                (6, 12),
                (9.0, 0.42),
                (75.0, 12.0),
                (150.0, (70.0, 460.0)),
                0.0,
            ),
            Kind::Manta => of(
                (1, 3),
                (75.0, 0.32),
                (150.0, 16.0),
                (620.0, (130.0, 420.0)),
                0.0,
            ),
            Kind::Stingray => of(
                (1, 2),
                (48.0, 0.7),
                (90.0, 9.0),
                (330.0, (14.0, 24.0)),
                95.0,
            ),
            Kind::Turtle => of(
                (1, 2),
                (44.0, 0.42),
                (90.0, 14.0),
                (420.0, (50.0, 330.0)),
                70.0,
            ),
            Kind::Shark => of(
                (1, 1),
                (92.0, 0.75),
                (120.0, 16.0),
                (680.0, (60.0, 330.0)),
                0.0,
            ),
            Kind::Angler => of(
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
        matches!(self, Kind::Shark | Kind::Manta | Kind::Tuna)
    }

    /// Whether the others keep away from it.
    pub fn feared(self) -> bool {
        matches!(self, Kind::Shark | Kind::Tuna)
    }

    /// Whether it goes near the surface at night, wherever it is by day.
    pub fn rises(self) -> bool {
        matches!(self, Kind::Lantern | Kind::Herring)
    }

    /// Whether it's found by coral, or among weeds, only.
    pub fn grows_by(self) -> Option<&'static [&'static str]> {
        match self {
            Kind::Seahorse => Some(&["seaweed", "coral_fan"]),
            _ => None,
        }
    }

    /// Whether it would rather be there.
    pub fn likes(self) -> &'static [&'static str] {
        match self {
            Kind::Anthias | Kind::Tang | Kind::Idol => &["coral_fan", "dome_2x2"],
            Kind::Octopus => &["dome_2x2", "coral_fan", "seaweed"],
            Kind::Seahorse => &["seaweed", "coral_fan"],
            _ => &[],
        }
    }
}

/// What it's like somewhere in the water.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Units from the bottom to the surface.
    pub depth: f64,
    /// Whether it's the sea.
    pub salt: bool,
    /// Whether it's warm enough for coral.
    pub warm: bool,
    pub night: bool,
}

/// How many each part of the water may be home to: a shoal, something large
/// or drifting, and something on the bottom.
pub const HOMES: usize = 3;

/// Who lives in a place, by `h`, which is that place's own.
pub fn lives(at: Place, home: usize, h: u64) -> Option<Kind> {
    let Place {
        depth,
        salt,
        warm,
        night,
    } = at;
    // Each with its chance in a hundred, where it can be at all.
    let kinds: &[(Kind, u64, bool)] = match (salt, home) {
        (false, 0) => &[
            (Kind::Minnow, 55, depth > 18.0),
            (Kind::Perch, 30, depth > 28.0),
        ],
        (false, _) => &[],
        (true, 0) => &[
            (
                Kind::Anthias,
                26,
                warm && !night && (90.0..700.0).contains(&depth),
            ),
            (Kind::Tang, 20, warm && (80.0..700.0).contains(&depth)),
            (
                Kind::Idol,
                16,
                warm && !night && (80.0..700.0).contains(&depth),
            ),
            (Kind::Lantern, 22, depth > 760.0),
            (Kind::Tuna, 12, depth > 560.0),
            (Kind::Herring, 38, depth > 200.0),
        ],
        (true, 1) => &[
            (Kind::Jelly, if night { 34 } else { 15 }, depth > 160.0),
            (Kind::Shark, if night { 9 } else { 6 }, depth > 260.0),
            (Kind::Turtle, 15, warm && depth > 120.0),
            (Kind::Manta, 11, warm && depth > 420.0),
            (Kind::Angler, 16, depth > 820.0),
            (Kind::Stingray, 15, depth > 60.0),
        ],
        (true, _) => &[
            (Kind::Eel, 20, warm && depth > 70.0),
            (Kind::Seahorse, 22, depth > 60.0),
            (Kind::Octopus, 15, depth > 60.0),
            (Kind::Crab, 18, depth > 40.0),
            (Kind::Starfish, 18, depth > 25.0),
        ],
    };
    let mut roll = h % 100;
    for &(kind, chance, fits) in kinds {
        if !fits {
            continue;
        }
        if roll < chance {
            return Some(kind);
        }
        roll -= chance;
    }
    None
}

/// The number that's a part of the water's own, on day `day`.
pub fn own(seed: u64, (x, z): (i64, i64), home: usize, day: i64) -> u64 {
    hash3(seed ^ 0x5ea_11fe, x, home as i64 + 8 * day, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of a hundred places like `at` have `kind`.
    fn share(at: Place, kind: Kind) -> usize {
        let found =
            |k: i64| (0..HOMES).any(|home| lives(at, home, own(7, (k, 3), home, 0)) == Some(kind));
        (0..1000).filter(|&k| found(k)).count() / 10
    }

    #[test]
    fn everybody_lives_somewhere_and_nobody_where_they_cant() {
        let sea = Place {
            depth: 500.0,
            salt: true,
            warm: true,
            night: false,
        };
        let deep = Place {
            depth: 1000.0,
            ..sea
        };
        let cold = Place {
            warm: false,
            ..deep
        };
        let lake = Place {
            depth: 60.0,
            salt: false,
            ..cold
        };
        for kind in Kind::ALL {
            let most = [sea, deep, cold, lake].map(|p| share(p, kind));
            assert!(most.iter().max() > Some(&3), "{kind:?}: {most:?}");
        }
        for kind in [Kind::Anthias, Kind::Turtle, Kind::Manta, Kind::Eel] {
            assert_eq!(share(cold, kind) + share(lake, kind), 0, "{kind:?}");
        }
        assert_eq!(share(sea, Kind::Angler), 0);
        assert_eq!(share(lake, Kind::Herring), 0);
        let puddle = Place {
            depth: 15.0,
            ..lake
        };
        assert!(Kind::ALL.iter().all(|&k| share(puddle, k) == 0));
    }

    #[test]
    fn more_jellyfish_come_by_night() {
        let at = |night| Place {
            depth: 500.0,
            salt: true,
            warm: false,
            night,
        };
        assert!(share(at(true), Kind::Jelly) > share(at(false), Kind::Jelly) + 8);
    }
}
