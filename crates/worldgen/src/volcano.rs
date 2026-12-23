//! Volcanoes (§10): rare, quiet cones of ash and basalt with a pool of
//! lava in the crater at the top. Out at sea they're seamounts whose
//! craters stay under water, and vent bubbles (the client's, from
//! [`near`]).
//!
//! Each volcano lies wholly inside one cell of a coarse grid, planned
//! from the cell's hash and the land (without volcanoes) at its middle,
//! so any point asks only its own cell. The cone is part of the natural
//! land: towns, roads and trees keep off it.

use std::cell::RefCell;

use super::biome;
use super::noise::{fbm2, gradient2, hash2, mix};
use super::{COURSE, DIRT_DEPTH, PLATE, SEA_LEVEL};
use superbrick_common::colour;
use superbrick_common::quick::Map;
use superbrick_common::shape::Colour;

/// Volcanoes are planned on cells this wide, one at most in each, kept
/// this far inside it.
const CELL: i64 = 16000;
const MARGIN: i64 = 3200;
/// Out of 100 cells on land (or out at sea), how many have a volcano.
const LAND_CHANCE: u64 = 30;
const SEA_CHANCE: u64 = 40;
/// None this close to the world's origin.
const HOME: i64 = 9000;
/// A seamount's rim stays this far under the sea.
const UNDER: f64 = 200.0;

const SALT: u64 = 0x701c_0000_0000_0041;
const ROUGH: &[(f64, f64)] = &[(320.0, 40.0), (90.0, 12.0)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volcano {
    /// The middle of the crater, in units.
    pub x: i64,
    pub z: i64,
    /// The land there before the volcano, and how far its foot reaches.
    base: f64,
    radius: f64,
    /// The cone's height over `base` at its middle (were there no crater).
    height: f64,
    /// The crater's radius and depth below the rim.
    crater: f64,
    depth: f64,
    /// The lava pool's surface, on a plate.
    pub lava: i64,
    /// Out at sea: its crater is under water.
    pub underwater: bool,
}

thread_local! {
    static PLANS: RefCell<Map<(u64, i64, i64), Option<Volcano>>> = RefCell::new(Map::default());
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rnd(h: u64, k: u64) -> f64 {
    (mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Whether volcano cell (cx, cz) may have one: cheap, from its hash.
fn may_have(seed: u64, cx: i64, cz: i64) -> bool {
    hash2(seed ^ SALT, cx, cz) % 100 < LAND_CHANCE.max(SEA_CHANCE)
}

/// The volcano of cell (cx, cz), if it has one.
pub fn of_cell(seed: u64, cx: i64, cz: i64) -> Option<Volcano> {
    if !may_have(seed, cx, cz) {
        return None;
    }
    let key = (seed, cx, cz);
    if let Some(v) = PLANS.with(|p| p.borrow().get(&key).copied()) {
        return v;
    }
    let v = plan(seed, cx, cz);
    PLANS.with(|p| {
        let mut p = p.borrow_mut();
        if p.len() > 256 {
            p.clear();
        }
        p.insert(key, v);
    });
    v
}

fn plan(seed: u64, cx: i64, cz: i64) -> Option<Volcano> {
    let h = hash2(seed ^ SALT, cx, cz);
    let roll = h % 100;
    let x = cx * CELL + MARGIN + (rnd(h, 1) * (CELL - 2 * MARGIN) as f64) as i64;
    let z = cz * CELL + MARGIN + (rnd(h, 2) * (CELL - 2 * MARGIN) as f64) as i64;
    if x.abs().max(z.abs()) < HOME {
        return None;
    }
    // Nor by a city.
    let by = CELL / 2;
    if super::city::near(seed, (x - by, x + by), (z - by, z + by)) {
        return None;
    }
    let base = biome::land_height(seed, x as f64, z as f64);
    let sea = biome::oceanness(seed, x as f64, z as f64);
    let underwater = if sea > 0.95 && base < SEA_LEVEL as f64 - 500.0 {
        if roll >= SEA_CHANCE {
            return None;
        }
        true
    } else if sea <= 0.0 && base > (SEA_LEVEL + 100) as f64 {
        if roll >= LAND_CHANCE {
            return None;
        }
        false
    } else {
        return None;
    };
    let radius = 1800.0 + rnd(h, 3) * 1000.0;

    let crater = radius * (0.17 + rnd(h, 4) * 0.06);
    let tc = 1.0 - crater / radius;
    let mut height = 1100.0 + rnd(h, 5) * 600.0;
    if underwater {
        // Low enough that the rim stays under the sea.
        height = height.min((SEA_LEVEL as f64 - UNDER - base) / (tc * tc));
        if height * tc * tc < 300.0 {
            return None;
        }
    }
    let rim = base + height * tc * tc;
    let depth = 160.0 + rnd(h, 6) * 120.0;
    let lava = ((rim - depth * 0.6) as i64).div_euclid(PLATE) * PLATE;
    // A volcano stands alone, well over the land round its foot: not in
    // among mountains.
    let around = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)];
    if around.iter().any(|&(dx, dz)| {
        let r = radius + 10.0;
        biome::land_height(seed, x as f64 + dx * r, z as f64 + dz * r) > (lava - 220) as f64
    }) {
        return None;
    }
    Some(Volcano {
        x,
        z,
        base,
        radius,
        height,
        crater,
        depth,
        lava,
        underwater,
    })
}

/// How long (seconds on the weather's clock) a volcano is in one mood, and
/// takes to go over to the next.
pub const MOOD: f64 = 1500.0;
const CHANGE: f64 = 90.0;

/// A number from 0 to 1 of the volcano at (x, z) and of `k`.
pub fn lot(x: i64, z: i64, k: i64) -> f64 {
    let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (z as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ (k as u64).wrapping_mul(0x1656_67b1_9e37_79f9);
    h = (h ^ h >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    h = (h ^ h >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
    (h >> 40) as f64 / (1u64 << 24) as f64
}

/// How angry the volcano at (x, z) is at `secs` on the weather's clock, the
/// same for all players: mostly it only steams (up to 0.3), at times it
/// smokes (0.4 to 0.65), and now and then it rages (0.85 on).
/// Dev aid: `SUPERBRICK_FURY` sets it for all of them.
pub fn fury(x: i64, z: i64, secs: f64) -> f32 {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(f) = *FORCED_FURY {
        return f;
    }
    let mood = |k: i64| match lot(x, z, k) {
        u if u < 0.6 => 0.3 * u / 0.6,
        u if u < 0.9 => 0.4 + 0.25 * (u - 0.6) / 0.3,
        u => 0.85 + 0.15 * (u - 0.9) / 0.1,
    };
    // (Not all at the same time.)
    let t = secs / MOOD + lot(x, z, i64::MAX);
    let k = t.floor();
    let into = ((t - k) * MOOD / CHANGE).min(1.0);
    let into = into * into * (3.0 - 2.0 * into);
    (mood(k as i64 - 1) * (1.0 - into) + mood(k as i64) * into) as f32
}

#[cfg(not(target_arch = "wasm32"))]
static FORCED_FURY: std::sync::LazyLock<Option<f32>> =
    std::sync::LazyLock::new(|| std::env::var("SUPERBRICK_FURY").ok()?.parse().ok());

/// How tall (units) the smoke over a volcano so angry stands.
pub fn plume_tall(fury: f64) -> f64 {
    5000.0 + 7000.0 * fury + 13_000.0 * fury.powi(4)
}

/// How far the way of the wind its middle is `h` up, when it's so `tall`
/// (`plume_middle` in `clouds.wgsl`).
pub fn plume_off(h: f64, tall: f64) -> f64 {
    let u = h / tall;
    tall * (0.12 * u + 0.62 * u * u)
}

/// The volcano whose cone reaches (x, z), and how far from its middle.
fn reaching(seed: u64, x: f64, z: f64) -> Option<(Volcano, f64)> {
    let (cx, cz) = (
        (x.floor() as i64).div_euclid(CELL),
        (z.floor() as i64).div_euclid(CELL),
    );
    let v = of_cell(seed, cx, cz)?;
    let (dx, dz) = (x - v.x as f64, z - v.z as f64);
    let d2 = dx * dx + dz * dz;
    (d2 < v.radius * v.radius).then(|| (v, d2.sqrt()))
}

/// What time has done to a cone at some place.
struct Worn {
    /// How far into a gully it is, 0 to 1 at its bottom.
    gully: f64,
    /// How far into an old flow of lava, 0 to 1 in its middle.
    flow: f64,
    /// How much higher or lower the rim is this way (units).
    crest: f64,
}

/// How deep the rain has cut the gullies down a cone (units).
const GULLY: f64 = 130.0;
/// How thick old flows of lava lie on it (units).
const FLOW: f64 = 20.0;

impl Volcano {
    /// What's become of the cone at (x, z), `d` from its middle. Gullies
    /// and flows run down it, winding a little, so what they're shaped by
    /// goes round it, and hardly changes going down.
    fn worn(&self, seed: u64, x: f64, z: f64, d: f64) -> Worn {
        let s = mix(seed ^ SALT ^ hash2(3, self.x, self.z));
        let turn = (z - self.z as f64).atan2(x - self.x as f64)
            + 0.13 * fbm2(mix(s), x, z, &[(700.0, 1.0), (240.0, 0.4)]);
        let (sin, cos) = turn.sin_cos();
        let round = |k: u64, often: f64| gradient2(mix(s ^ k), cos * often, sin * often);
        // A gully wherever that's about nought: big ones all the way down,
        // and small ones that start lower.
        let cut = |n: f64, narrow: f64| (1.0 - narrow * n.abs()).max(0.0);
        let t = d / self.radius;
        let from = self.crater;
        let big = cut(round(1, 2.6), 3.2) * smoothstep(from, 2.0 * from, d);
        let small = cut(round(2, 7.0), 2.6) * smoothstep(1.6 * from, 3.4 * from, d);
        let gully = big.max(0.45 * small) * (1.0 - smoothstep(0.72, 0.98, t));
        // Flows go as far down as each got.
        let long = 0.42 + 0.45 * round(3, 1.7);
        let flow = smoothstep(0.12, 0.3, round(4, 2.1))
            * smoothstep(0.9 * from, 1.15 * from, d)
            * (1.0 - smoothstep(long, long + 0.06, t));
        let crest = (75.0 * round(5, 1.2) + 45.0 * round(6, 3.7)).clamp(-45.0, 70.0);
        Worn { gully, flow, crest }
    }

    /// The cone's own height at `d` from its middle.
    fn cone(&self, seed: u64, x: f64, z: f64, d: f64) -> f64 {
        let t = d / self.radius;
        let worn = self.worn(seed, x, z, d);
        let outer = self.base + self.height * (1.0 - t) * (1.0 - t);
        if d >= self.crater {
            let rough = fbm2(mix(seed ^ SALT), x, z, ROUGH);
            let slope = smoothstep(self.crater, self.crater * 1.5, d);
            return outer
                + rough * (1.0 - t) * slope
                + worn.crest * (1.0 - slope)
                + FLOW * worn.flow
                - GULLY * worn.gully * worn.gully.sqrt() * (1.0 - 0.7 * worn.flow);
        }
        let tc = 1.0 - self.crater / self.radius;
        let rim = self.base + self.height * tc * tc;
        let k = d / self.crater;
        let crest = worn.crest * k.powi(6);
        (rim + crest - self.depth * (1.0 - k * k)).max(self.lava as f64)
    }

    /// Whether the cone is over x0..x1, z0..z1 (or within `pad` of it).
    fn over(&self, (x0, x1): (i64, i64), (z0, z1): (i64, i64), pad: f64) -> bool {
        let nx = (self.x).clamp(x0, x1) - self.x;
        let nz = (self.z).clamp(z0, z1) - self.z;
        let r = self.radius + pad;
        ((nx * nx + nz * nz) as f64) < r * r
    }

    /// How far the cone reaches from its middle, in units.
    pub fn radius(&self) -> i64 {
        self.radius as i64
    }

    /// How far the lava pool reaches from its middle, in units.
    pub fn pool(&self) -> i64 {
        let tc = 1.0 - self.crater / self.radius;
        let rim = self.base + self.height * tc * tc;
        // Where the bowl comes up through the lava.
        let k2 = 1.0 - (rim - self.lava as f64) / self.depth;
        (self.crater * k2.max(0.0).sqrt()) as i64
    }
}

/// The land at (x, z), `land` without volcanoes, raised into any cone
/// there; its foot eases into the land around it.
pub fn raise(seed: u64, x: f64, z: f64, land: f64) -> f64 {
    let Some((v, d)) = reaching(seed, x, z) else {
        return land;
    };
    let cone = v.cone(seed, x, z, d);
    let w = 1.0 - smoothstep(0.7, 1.0, d / v.radius);
    land + (cone - land).max(0.0) * w
}

/// Whether any volcano's cone (with `pad` round it) is over the region.
pub fn covers(seed: u64, x: (i64, i64), z: (i64, i64), pad: i64) -> bool {
    near(seed, x, z, pad).next().is_some()
}

/// Every volcano whose cone, with `pad` round it, is over the region.
pub fn near(seed: u64, x: (i64, i64), z: (i64, i64), pad: i64) -> impl Iterator<Item = Volcano> {
    let (cx0, cx1) = ((x.0 - pad).div_euclid(CELL), (x.1 + pad).div_euclid(CELL));
    let (cz0, cz1) = ((z.0 - pad).div_euclid(CELL), (z.1 + pad).div_euclid(CELL));
    (cz0..=cz1)
        .flat_map(move |cz| (cx0..=cx1).map(move |cx| (cx, cz)))
        .filter_map(move |(cx, cz)| of_cell(seed, cx, cz))
        .filter(move |v| v.over(x, z, pad as f64))
}

/// The layers a cone was built up in, one eruption on another, at `y`:
/// basalt with cinders, scorched red and grey rock between.
fn layers(seed: u64, x: f64, y: i64, z: f64) -> Colour {
    let sway = 26.0 * fbm2(mix(seed ^ SALT ^ 5), x, z, &[(500.0, 1.0), (130.0, 0.3)]);
    let up = y as f64 + sway;
    let k = (up / 30.0).floor() as i64;
    match hash2(seed ^ SALT ^ 6, k, 0) % 9 {
        0 | 1 => colour::CINDER,
        2 => colour::SCORCHED,
        3 => colour::ROCK,
        4 => colour::DARK_GREY,
        _ => colour::BASALT,
    }
}

/// What the ground of a column on a cone is made of, `depth` under its
/// surface at `surface`: lava in the crater's pool; round the rim black
/// and burnt red; ash and cinders on the slopes, with the layers under
/// them laid bare in the gullies, and old flows of lava down them (all
/// bare rock under the sea).
pub fn ground(seed: u64, x: i64, z: i64, surface: i64, depth: i64) -> Option<Colour> {
    let (fx, fz) = (x as f64, z as f64);
    let (v, d) = reaching(seed, fx, fz)?;
    let t = d / v.radius;
    let noise = |k: u64, size: f64| gradient2(mix(seed ^ SALT ^ k), fx / size, fz / size);
    // (The land comes in among the ash at its foot bit by bit.)
    let bit = (hash2(seed ^ SALT ^ 7, x, z) >> 40) as f64 / (1u64 << 24) as f64;
    let edge = 0.74 + 0.14 * noise(1, 400.0) + 0.1 * (bit - 0.5);
    if t > edge {
        return None;
    }
    if d < v.crater && surface <= v.lava + PLATE / 2 {
        return Some(if depth < 2 * COURSE {
            colour::MAGMA
        } else {
            colour::BASALT
        });
    }
    let worn = v.worn(seed, fx, fz, d);
    let patch = noise(2, 160.0);
    if worn.flow > 0.35 && depth < 2 * COURSE {
        // Crust, glassy in places; not quite cold yet high up.
        let crack = noise(8, 34.0).abs();
        let hot = 1.0 - smoothstep(1.1, 1.9, d / v.crater);
        return Some(match () {
            _ if !v.underwater && crack < 0.05 * hot && worn.flow > 0.8 => colour::MAGMA,
            _ if patch > 0.25 => colour::OBSIDIAN,
            _ if patch < -0.2 || worn.flow < 0.7 => colour::BASALT,
            _ => colour::LAVA_CRUST,
        });
    }
    if depth >= COURSE {
        return Some(layers(seed, fx, surface - depth, fz));
    }
    if v.underwater {
        return Some(if patch > 0.35 {
            colour::OBSIDIAN
        } else {
            layers(seed, fx, surface, fz)
        });
    }
    let fine = noise(3, 45.0) + 0.5 * (bit - 0.5);
    if d < v.crater * (1.3 + 0.3 * patch) {
        return Some(match () {
            _ if fine > 0.42 => colour::DARK_RED,
            _ if fine > 0.2 => colour::SCORCHED,
            _ if patch > 0.3 => colour::OBSIDIAN,
            _ if fine < -0.3 => colour::CINDER,
            _ => colour::BASALT,
        });
    }
    if worn.gully > 0.3 + 0.2 * fine {
        return Some(layers(seed, fx, surface, fz));
    }
    // Redder higher up, paler lower down.
    let red = noise(4, 520.0) + 0.45 - 1.1 * t + 0.35 * fine;
    Some(match () {
        _ if red > 0.42 => colour::SCORCHED,
        _ if patch + 0.4 * fine > 0.28 => colour::CINDER,
        _ if patch + 0.5 * fine < -0.48 => colour::ROCK_LIGHT,
        _ if patch + 0.5 * fine < -0.36 => colour::ROCK,
        _ => colour::ASH,
    })
}

/// The stone deep inside a cone at `p`: its layers, down to under its foot.
pub fn stone(seed: u64, x: i64, y: i64, z: i64) -> Option<Colour> {
    let (v, _) = reaching(seed, x as f64, z as f64)?;
    (y as f64 > v.base - DIRT_DEPTH as f64).then(|| layers(seed, x as f64, y, z as f64))
}

/// The top of a column on a cone, as seen from far away.
pub fn top_colour(seed: u64, x: i64, z: i64, h: i64) -> Option<Colour> {
    if h < SEA_LEVEL {
        return None;
    }
    ground(seed, x, z, h, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cones_rise_round_a_lava_pool() {
        let seed = 0x5eed;
        let mut found = (0, 0);
        for cz in -6..6 {
            for cx in -6..6 {
                let Some(v) = of_cell(seed, cx, cz) else {
                    continue;
                };
                let land = |x: i64, z: i64| biome::natural_height(seed, x as f64, z as f64);
                // The pool is flat lava, under the rim.
                let mid = land(v.x, v.z);
                assert_eq!(mid, v.lava as f64, "{v:?}");
                assert!(v.pool() > 60, "{v:?}");
                let rim = land(v.x + v.crater as i64, v.z);
                assert!(rim > mid + 60.0, "{v:?}: rim {rim}");
                assert_eq!(ground(seed, v.x, v.z, v.lava, 0), Some(colour::MAGMA));
                // The cone stands high over its foot.
                let foot = land(v.x + v.radius as i64 + 10, v.z);
                assert!(mid > foot + 200.0, "{v:?}: foot {foot}");
                if v.underwater {
                    assert!(rim < SEA_LEVEL as f64, "{v:?}");
                    found.1 += 1;
                } else {
                    found.0 += 1;
                }
            }
        }
        assert!(found.0 > 0 && found.1 > 0, "{found:?}");
    }

    /// Rain has cut into them, and they're made of more than ash.
    #[test]
    fn cones_are_worn_and_of_many_rocks() {
        let seed = 55;
        let mut seen = 0;
        for v in near(seed, (-100_000, 100_000), (-100_000, 100_000), 0) {
            if v.underwater {
                continue;
            }
            seen += 1;
            // Going round it half way down, the land goes up and down.
            let r = 0.45 * v.radius;
            let round: Vec<(i64, i64)> = (0..360)
                .map(|i| (i as f64).to_radians().sin_cos())
                .map(|(s, c)| (v.x + (r * c) as i64, v.z + (r * s) as i64))
                .collect();
            let high: Vec<f64> = (round.iter())
                .map(|&(x, z)| biome::natural_height(seed, x as f64, z as f64))
                .collect();
            let (lo, hi) =
                (high.iter()).fold((f64::MAX, f64::MIN), |(l, h), &y| (l.min(y), h.max(y)));
            assert!(hi - lo > 80.0, "{v:?}: only {}", hi - lo);
            let mut colours: Vec<_> = (round.iter().zip(&high))
                .filter_map(|(&(x, z), &y)| ground(seed, x, z, y as i64, 0))
                .collect();
            colours.sort_unstable_by_key(|c| c.0);
            colours.dedup();
            assert!(colours.len() >= 5, "{v:?}: {colours:?}");
        }
        assert!(seen > 5, "{seen}");
    }

    /// Where the volcanoes nearest the origin are, for looking at.
    #[test]
    #[ignore]
    fn list_volcanoes() {
        for cz in -4..4 {
            for cx in -4..4 {
                if let Some(v) = of_cell(0x5eed, cx, cz) {
                    eprintln!("{v:?}");
                }
            }
        }
    }
}
