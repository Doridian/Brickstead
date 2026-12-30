//! Who lives where in the water and on its shores, and when: it's divided into
//! squares, each home to a few by the seed, the day and whether it's night.

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::band::sea_variant;
use brickstead_worldgen::noise::hash3;
use brickstead_worldgen::{SEA_LEVEL, biome};
use glam::DVec3;

use super::Key;
use crate::fauna::way::Map;

/// How wide the squares are that have homes in them (units).
pub const SQUARE: f64 = 720.0;
/// How near (units) what grows has to be to a home for those who like it.
const BY: f64 = 280.0;

/// Somewhere one kind lives.
#[derive(Clone, Copy, Debug)]
pub struct Home {
    pub kind: Kind,
    /// As [`sea_variant`] has it.
    pub variant: u8,
    pub at: DVec3,
    pub own: u64,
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
/// or drifting, and something on the bottom; and to crabs, where there's a
/// shore.
pub const HOMES: usize = 4;
const SHORE: u8 = 3;
/// How high (units) over the sea a shore goes.
const BEACH: f64 = 13.0;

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
        (_, 3..) | (false, _) => &[],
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
            (
                Kind::Clown,
                12,
                warm && !night && (60.0..560.0).contains(&depth),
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

/// Who lives in home `key`, on that day or in that night, if anyone does. The
/// map has to be known round there: `Err` if it isn't.
pub fn home(map: &Map, seed: u64, key: Key, day: i64, night: bool) -> Result<Option<Home>, ()> {
    let (i, j, k) = key;
    let own = own(seed, (i as i64, j as i64), k as usize, day);
    let part = |shift: u32| ((own >> shift) % 1024) as f64 / 1024.0;
    if k == SHORE {
        return shore(map, seed, key, own);
    }
    let mut known = false;
    // (Rivers are narrow: they're looked for in a few places.)
    let spot = (0..if k == 0 { 8 } else { 1 }).find_map(|n| {
        let of = |shift: u32| (part(shift) + 0.618 * n as f64 * (1 + shift / 20) as f64).fract();
        let (x, z) = ((i as f64 + of(8)) * SQUARE, (j as f64 + of(20)) * SQUARE);
        let at = DVec3::new(x, SEA_LEVEL as f64, z);
        known |= map.at(at).is_some();
        // (Up to the surface, or ice.)
        let s = map.at(at)?;
        let top = s.water?.min(s.roof);
        (top > s.ground).then_some((at, s.ground, top))
    });
    if !known {
        return Err(());
    }
    let Some((at, ground, top)) = spot else {
        return Ok(None);
    };
    let place = Place {
        depth: top - ground,
        salt: top == SEA_LEVEL as f64,
        warm: biome::warm_water(seed, at.x, at.z),
        night,
    };
    let Some(kind) = lives(place, k as usize, own >> 40) else {
        return Ok(None);
    };
    let y = kind.swims().map_or(ground, |s| {
        let (lo, hi) = (ground + s.high.0, ground + s.high.1);
        let top = (top - 40.0).max(ground + 0.5 * place.depth);
        lo.min(top) + (hi.min(top) - lo.min(top)).max(0.0) * part(30)
    });
    let mut at = at.with_y(y);
    if !kind.likes().is_empty() {
        let by = map.near(at, 1).flat_map(|t| t.growths.iter());
        let by = (by.filter(|g| kind.likes().contains(&g.1)))
            .map(|g| g.0.as_dvec3())
            .filter(|g| (*g - at).with_y(0.0).length() < BY)
            .min_by_key(|g| g.distance_squared(at) as i64);
        match by {
            Some(g) => at = DVec3::new(g.x + 5.0, g.y + y - ground, g.z + 5.0),
            None if kind.grows_by().is_some() => return Ok(None),
            None => {}
        }
    }
    let look = match kind {
        // Pale ones by day where it's deep: others look black there.
        Kind::Jelly if !night && at.y < SEA_LEVEL as f64 - 350.0 => 1 + (own >> 32) as u8 % 2,
        // (Those are red.)
        Kind::Crab => 0,
        k => (own >> 32) as u8 % k.looks(),
    };
    Ok(Some(Home {
        kind,
        variant: sea_variant(kind, look),
        at,
        own,
    }))
}

/// The crabs on the shore there, in six of ten places that have one.
fn shore(map: &Map, seed: u64, (i, j, _): Key, own: u64) -> Result<Option<Home>, ()> {
    let sea = SEA_LEVEL as f64;
    let mut known = false;
    let spot = (0..12).find_map(|n| {
        let of = |shift: u32, by: f64| {
            let part = ((own >> shift) % 1024) as f64 / 1024.0;
            (part + by * n as f64).fract()
        };
        let (x, z) = (i as f64 + of(8, 0.755), j as f64 + of(20, 0.57));
        let at = DVec3::new(x * SQUARE, sea, z * SQUARE);
        let s = map.at(at)?;
        known = true;
        let low = (sea..sea + BEACH).contains(&s.ground);
        let open = s.water.is_none() && s.roof - s.ground > 40.0;
        (low && open && !biome::biome(seed, at.x, at.z).frozen()).then(|| at.with_y(s.ground))
    });
    let Some(at) = spot.filter(|_| (own >> 40) % 10 < 6) else {
        return if known { Ok(None) } else { Err(()) };
    };
    // (Blue ones where it's warm.)
    let blue = biome::warm_water(seed, at.x, at.z) && (own >> 32) % 10 < 4;
    Ok(Some(Home {
        kind: Kind::Crab,
        variant: sea_variant(Kind::Crab, blue as u8),
        at,
        own,
    }))
}

/// How many live together there.
pub fn many(h: &Home) -> usize {
    let (few, most) = match h.kind.swims() {
        Some(t) => t.many,
        None => super::bottom::company(h.kind).0,
    };
    (few + (h.own >> 50) % (most - few + 1)) as usize
}

/// How wide a shoal of so many is (units, half).
pub fn wide(kind: Kind, many: usize) -> f64 {
    let room = kind.swims().map_or(0.0, |t| t.room);
    // (Each its room, in a ball as flat as theirs are.)
    1.15 * room * (many as f64).cbrt()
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
