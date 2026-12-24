//! The ways of the sky whales: great slow rounds through the air between the
//! islands, that follow from the seed as the islands do. Where on its way one
//! is goes by the world's clock: everybody sees the same, without a word from
//! the server.

use super::*;

const WHALE_SALT: u64 = 0x5ca1_0000_0000_0047;
/// How far apart they are, about (units).
const WATERS: f64 = 13_000.0;
/// How wide their rounds are.
const ROUND: (f64, f64) = (2300.0, 3900.0);
/// How much air (units) one keeps to every side, and over and under it.
const ROOM: f64 = 420.0;
const OVER: i64 = 330;
/// How far up and down it goes about its height.
const SWELLS: f64 = 90.0;
/// Units a second: they're in no hurry.
const SPEED: f64 = 62.0;

#[derive(Clone, Copy, Debug)]
pub struct Whale {
    /// The middle of its round, and its height.
    pub middle: DVec3,
    pub r: f64,
    /// Which way round, 1 or -1, and where it is when the clock's at 0
    /// (turns).
    way: f64,
    from: f64,
    /// It has a calf by it.
    pub calf: bool,
}

/// Where a whale is, and which way it swims (its nose, as a unit).
#[derive(Clone, Copy, Debug)]
pub struct Swims {
    pub at: DVec3,
    pub ahead: DVec3,
}

/// Those that can be within `reach` of (x, z).
pub fn whales(seed: u64, (x, z): (f64, f64), reach: f64) -> Vec<Whale> {
    static KEPT: Kept<Option<Whale>> = Kept::new(2_000);
    let p = DVec2::new(x, z);
    let mut out = Vec::new();
    cells(p, p, reach + ROUND.1, WATERS, |x, z| {
        out.extend(KEPT.get((seed, x, z), || Whale::of(seed, x, z)));
    });
    out
}

impl Whale {
    /// The one of a cell, if there's a round for it that's clear.
    fn of(seed: u64, x: i64, z: i64) -> Option<Self> {
        let h = mix(hash2(seed ^ WHALE_SALT, x, z).wrapping_add(x as u64));
        (0..24).find_map(|k| {
            let h = rnd(h, k);
            let c = (DVec2::new(x as f64, z as f64)
                + DVec2::new(pick(h, 1, 0.2, 0.8), pick(h, 2, 0.2, 0.8)))
                * WATERS;
            let low = (SKY_FROM as i64 * SIZE) as f64;
            let y = low + pick(h, 3, 0.2, 0.9) * SKY_TALL;
            let whale = Self {
                middle: DVec3::new(c.x, y, c.y),
                r: pick(h, 4, ROUND.0, ROUND.1),
                way: if h & 1 == 0 { 1.0 } else { -1.0 },
                from: pick(h, 5, 0.0, 1.0),
                calf: rnd(h, 6) % 10 < 4,
            };
            whale.clear(seed).then_some(whale)
        })
    }

    /// Whether no island's in its way anywhere.
    fn clear(&self, seed: u64) -> bool {
        let r = DVec2::splat(self.r + ROOM);
        let c = self.middle.xz();
        let near = Grid::all(seed, (c - r, c + r), 0.0, RAGGED);
        let y = self.middle.y as i64;
        let over = OVER + SWELLS as i64;
        near.iter().all(|i| {
            let (lo, hi) = i.span();
            // (Where it's thinner by its edge it would do; but this is
            // enough to find them a way.)
            let far = i.c.distance(c);
            let off = (far - self.r).abs();
            off > i.r * RAGGED + ROOM || y - over > hi || y + over < lo
        })
    }

    /// Where it is when the world's clock is at `secs`.
    pub fn at(&self, secs: f64) -> Swims {
        let round = std::f64::consts::TAU * self.r / SPEED;
        let place = |secs: f64| {
            let turn = (self.from + secs / round).fract() * std::f64::consts::TAU;
            let (s, c) = turn.sin_cos();
            // (Whole waves to a round.)
            let up = SWELLS * (3.0 * turn).sin();
            self.middle + DVec3::new(c * self.r, up, self.way * s * self.r)
        };
        let at = place(secs);
        Swims {
            at,
            ahead: (place(secs + 1.0) - at).normalize_or(DVec3::X),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All the way round there's no island within a whale's length, nor over
    /// or under it, and it goes on without a jump.
    #[test]
    fn whales_swim_clear_of_the_islands() {
        let all = whales(55, (0.0, 0.0), 30_000.0);
        assert!(all.len() >= 6, "{}", all.len());
        for w in &all {
            let mut was = w.at(0.0).at;
            for k in 1..=200 {
                let s = w.at(3.0 * k as f64);
                let p = s.at.floor().as_i64vec3();
                assert!(s.at.distance(was) < 3.5 * SPEED);
                was = s.at;
                let isles = Isles::near(55, (p.x - 200, p.x + 200), (p.z - 200, p.z + 200));
                for (x, z) in [(0, 0), (-200, 0), (200, 0), (0, -200), (0, 200)] {
                    for sheet in isles.at(p.x + x, p.z + z) {
                        assert!(sheet.top < p.y - 150 || sheet.bottom > p.y + 200, "{p}");
                    }
                }
            }
        }
    }
}
