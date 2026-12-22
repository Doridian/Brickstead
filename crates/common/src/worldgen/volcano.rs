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
use super::kept::Map;
use super::noise::{fbm2, hash2, mix};
use super::{COURSE, DIRT_DEPTH, PLATE, SEA_LEVEL};
use crate::colour;
use crate::shape::Colour;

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

impl Volcano {
    /// The cone's own height at `d` from its middle.
    fn cone(&self, seed: u64, x: f64, z: f64, d: f64) -> f64 {
        let t = d / self.radius;
        let outer = self.base + self.height * (1.0 - t) * (1.0 - t);
        if d >= self.crater {
            let rough = fbm2(mix(seed ^ SALT), x, z, ROUGH);
            return outer + rough * (1.0 - t) * smoothstep(self.crater, self.crater * 1.5, d);
        }
        let tc = 1.0 - self.crater / self.radius;
        let rim = self.base + self.height * tc * tc;
        let k = d / self.crater;
        (rim - self.depth * (1.0 - k * k)).max(self.lava as f64)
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

/// What the ground of a column on a cone is made of, `depth` under its
/// surface at `surface`: lava in the crater's pool, ash (bare basalt
/// under the sea) with streaks of obsidian on the slopes, basalt below.
pub fn ground(seed: u64, x: i64, z: i64, surface: i64, depth: i64) -> Option<Colour> {
    let (v, d) = reaching(seed, x as f64, z as f64)?;
    let t = d / v.radius;
    let edge = 0.72 + 0.12 * fbm2(mix(seed ^ SALT ^ 1), x as f64, z as f64, &[(400.0, 1.0)]);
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
    if depth >= COURSE {
        return Some(colour::BASALT);
    }
    let streak = fbm2(mix(seed ^ SALT ^ 2), x as f64, z as f64, &[(160.0, 1.0)]);
    if v.underwater || d < v.crater * 1.25 {
        Some(if streak > 0.35 {
            colour::OBSIDIAN
        } else {
            colour::BASALT
        })
    } else if streak > 0.42 {
        Some(colour::OBSIDIAN)
    } else {
        Some(colour::ASH)
    }
}

/// The stone deep inside a cone at `p`: basalt down to under its foot.
pub fn stone(seed: u64, x: i64, y: i64, z: i64) -> Option<Colour> {
    let (v, _) = reaching(seed, x as f64, z as f64)?;
    (y as f64 > v.base - DIRT_DEPTH as f64).then_some(colour::BASALT)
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
