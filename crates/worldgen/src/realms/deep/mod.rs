//! The deep: the hard dark rock between the ground and hell, some 435 m of
//! it. It's solid but for small pockets, and for the chimneys that wind up
//! into it from the shafts in hell's roof (`chimney.rs`).
//!
//! Nothing about a section of it needs its neighbours, so one can be made
//! alone, and which have anything to show is known from the chimneys
//! without making any ([`WorldGen::deep_shown`]): the rest are only made
//! for whoever digs up to them.

use super::*;
use crate::noise::{gradient3, hash3};
use crate::underground::{Hollow, ore};
use brickstead_common::layer::{HELL_TOP, Mask};

mod chimney;
#[cfg(test)]
mod tests;

use chimney::TOP_OF_ALL;
pub(crate) use chimney::above;
pub use chimney::{Chimney, End, Stretch, chimney, chimneys};

const POCKET_SALT: u64 = 0xdee9_0000_0000_0061;
const BED_SALT: u64 = 0xdee9_0000_0000_0062;
const SEAM_SALT: u64 = 0xdee9_0000_0000_0063;

/// How far past a section's corner its bricks can reach, and a cell to
/// spare: a section with anything open so near isn't all rock to look at.
const NEAR: f64 = 90.0;
/// How far from a chimney the rock's still warm, at hell's roof.
pub const WARM: f64 = 460.0;

/// A cell's own number. (`hash2` and `hash3` give two cells on opposite
/// sides of the origin the same one, if their coordinates are odd: there'd
/// be the same chimney twice.)
fn cell(seed: u64, x: i64, y: i64, z: i64) -> u64 {
    [x, y, z].into_iter().fold(seed, |h, v| mix(h ^ v as u64))
}

/// How far down it is, 0 at the top of the deep to 1 at hell.
fn down(y: f64) -> f64 {
    ((FLOOR as f64 - y) / (FLOOR - HELL_TOP) as f64).clamp(0.0, 1.0)
}

/// How far from a chimney the rock's warm at height `y`: they cool a
/// bit on the way up.
pub fn warmth(y: f64) -> f64 {
    WARM * (0.8 + 0.2 * down(y))
}

/// Where the ordinary ground ends at (x, z): not on a line.
pub(crate) fn top(seed: u64, x: i64, z: i64) -> i64 {
    let roll = gradient2(seed ^ BED_SALT, x as f64 / 700.0, z as f64 / 700.0)
        + 0.3 * gradient2(seed ^ BED_SALT ^ 1, x as f64 / 130.0, z as f64 / 130.0);
    FLOOR - 60 + (100.0 * roll) as i64
}

/// What a pocket's walls are of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lining {
    Bare,
    Crystal(Colour),
    Magma,
}

/// A small hollow all inside one section, so far from its sides that the
/// ones round it needn't know.
#[derive(Clone, Copy, Debug)]
pub struct Pocket {
    pub at: Stretch,
    pub lining: Lining,
}

/// The pocket of the section at `origin`, if it has one: about one in four
/// does.
pub fn pocket(seed: u64, origin: I64Vec3) -> Option<Pocket> {
    const MARGIN: f64 = 110.0;
    let h = cell(seed ^ POCKET_SALT, origin.x, origin.y, origin.z);
    if h % 100 >= 26 {
        return None;
    }
    let r = pick(h, 1, 34.0, 78.0);
    let long = way(h, 2) * pick(h, 3, 10.0, 90.0);
    let long = DVec3::new(long.x, pick(h, 4, -20.0, 20.0), long.y);
    let edge = MARGIN + r * 1.25 + 45.0;
    let mid = |k| pick(h, k, edge, SIZE as f64 - edge);
    let mid = origin.as_dvec3() + DVec3::new(mid(5), mid(6), mid(7));
    let hot = down(mid.y);
    let lining = match pick(h, 8, 0.0, 1.0) {
        v if v < 0.12 + 0.4 * hot => Lining::Magma,
        v if v < 0.72 => {
            const OF: [Colour; 5] = [
                colour::CRYSTAL_AMETHYST,
                colour::CRYSTAL_SAPPHIRE,
                colour::CRYSTAL_EMERALD,
                colour::CRYSTAL_AMBER,
                colour::CRYSTAL_CLEAR,
            ];
            Lining::Crystal(OF[(rnd(h, 9) % 5) as usize])
        }
        _ => Lining::Bare,
    };
    Some(Pocket {
        at: Stretch {
            a: mid - long / 2.0,
            b: mid + long / 2.0,
            ra: r,
            rb: r * pick(h, 10, 0.6, 1.0),
            seed: h,
        },
        lining,
    })
}

/// The deep's rock round a section, and what colours it.
pub(crate) struct Bed {
    seed: u64,
    chimneys: Vec<Stretch>,
    pocket: Option<Pocket>,
}

impl Bed {
    /// That of the box from `lo` to `hi`, with the pocket of the section
    /// at `origin` if that's in the deep.
    pub fn near(wg: &WorldGen, origin: I64Vec3) -> Self {
        let reach = I64Vec3::splat(crate::MAX_SLOT + WARM as i64);
        let deep = Layer::of(origin.y.div_euclid(SIZE) as i32).is_deep();
        Self {
            seed: wg.seed,
            chimneys: chimney::stretches(wg, origin - reach, origin + SIZE + reach),
            pocket: pocket(wg.seed, origin).filter(|_| deep),
        }
    }

    /// All that's hollow in it.
    pub fn hollows(&self) -> Vec<Hollow> {
        let pocket = self.pocket.iter().map(|p| &p.at);
        (self.chimneys.iter().chain(pocket))
            .map(Stretch::hollow)
            .collect()
    }

    /// The colour of the piece at `p`, `size` across, if it's of the deep.
    pub fn colour(&self, wg: &WorldGen, p: I64Vec3, size: (i64, i64)) -> Option<Colour> {
        // (Up there most of it isn't.)
        if p.y >= FLOOR + 80 || p.y >= FLOOR - 200 && p.y >= top(self.seed, p.x, p.z) {
            return None;
        }
        let at = p + I64Vec3::new(size.0 / 2, COURSE / 2, size.1 / 2);
        let at = at.as_dvec3();
        if let Some(c) = self.lining(at) {
            return Some(c);
        }
        let off = (self.chimneys.iter())
            .map(|s| s.off(at))
            .fold(f64::MAX, f64::min);
        Some(
            scorched(self.seed, at, off)
                .or_else(|| seam(self.seed, at))
                .or_else(|| lode(wg, p, at))
                .unwrap_or_else(|| plain(self.seed, at)),
        )
    }

    fn lining(&self, at: DVec3) -> Option<Colour> {
        let p = self.pocket.as_ref()?;
        let off = p.at.off(at);
        if off > 26.0 {
            return None;
        }
        let k = hash3(p.at.seed, at.x as i64, at.y as i64, at.z as i64) % 10;
        match p.lining {
            Lining::Bare => None,
            Lining::Crystal(c) => Some(if k < 5 { c } else { colour::DEEP_ROCK_DARK }),
            Lining::Magma if k < 5 => Some(colour::MAGMA),
            Lining::Magma => Some(colour::LAVA_CRUST),
        }
    }
}

/// How the heat of a chimney shows in rock `off` from its walls: cracks
/// that glow by them, then red rock, more and more of it thinning out.
fn scorched(seed: u64, at: DVec3, off: f64) -> Option<Colour> {
    let reach = warmth(at.y);
    if off >= reach {
        return None;
    }
    let near = 1.0 - off.max(0.0) / reach;
    let crack = gradient3(seed ^ SEAM_SALT ^ 7, at.x / 75.0, at.y / 60.0, at.z / 75.0).abs();
    let hot = near * near * (0.35 + 0.65 * down(at.y));
    if crack < 0.075 * hot {
        return Some(colour::MAGMA);
    }
    if crack < 0.2 * hot {
        return Some(colour::LAVA_CRUST);
    }
    let patch = gradient3(
        seed ^ SEAM_SALT ^ 8,
        at.x / 110.0,
        at.y / 90.0,
        at.z / 110.0,
    );
    (near + 0.5 * patch > 0.42).then_some(colour::DEEP_ROCK_HOT)
}

/// The rock right by a way into hell.
pub(super) fn glowing(seed: u64, at: DVec3) -> Colour {
    scorched(seed, at, 0.0).unwrap_or(colour::DEEP_ROCK_HOT)
}

/// Thin sheets of crystal and of magma through the rock, here and there:
/// more magma the nearer hell is.
fn seam(seed: u64, at: DVec3) -> Option<Colour> {
    let wave = |k: u64, wide: f64, high: f64| {
        gradient3(seed ^ SEAM_SALT ^ k, at.x / wide, at.y / high, at.z / wide)
    };
    let hot = down(at.y);
    let where_ = wave(1, 900.0, 700.0);
    if where_ > 0.42 - 0.3 * hot * hot {
        let sheet = wave(2, 420.0, 260.0).abs();
        if sheet < 0.022 + 0.02 * hot {
            return Some(colour::MAGMA);
        }
        if sheet < 0.05 + 0.03 * hot {
            return Some(colour::LAVA_CRUST);
        }
    } else if where_ < -0.4 && wave(3, 380.0, 240.0).abs() < 0.02 {
        // (One kind for a good way round.)
        let kind = wave(4, 2600.0, 2600.0);
        return Some(match kind {
            k if k < -0.2 => colour::CRYSTAL_SAPPHIRE,
            k if k < 0.0 => colour::CRYSTAL_AMETHYST,
            k if k < 0.2 => colour::CRYSTAL_EMERALD,
            _ => colour::CRYSTAL_AMBER,
        });
    }
    None
}

/// Ore: a bit everywhere, as in the ground, and rich in lodes.
fn lode(wg: &WorldGen, p: I64Vec3, at: DVec3) -> Option<Colour> {
    let rich = gradient3(
        wg.seed ^ SEAM_SALT ^ 9,
        at.x / 210.0,
        at.y / 150.0,
        at.z / 210.0,
    );
    if rich > 0.5 {
        let h = hash3(wg.seed ^ SEAM_SALT ^ 10, p.x, p.y, p.z);
        if h % 100 < 22 {
            let gold = gradient3(
                wg.seed ^ SEAM_SALT ^ 11,
                at.x / 900.0,
                at.y / 900.0,
                at.z / 900.0,
            );
            return Some(if gold > 0.0 {
                colour::GOLD_ORE
            } else {
                colour::IRON_ORE
            });
        }
    }
    ore(wg, p)
}

/// The rock itself, in beds that roll.
pub(super) fn plain(seed: u64, at: DVec3) -> Colour {
    let s = seed ^ BED_SALT;
    let roll = 240.0 * gradient3(s ^ 2, at.x / 1500.0, at.y / 1900.0, at.z / 1500.0)
        + 40.0 * gradient3(s ^ 3, at.x / 260.0, at.y / 260.0, at.z / 260.0);
    let y = at.y + roll;
    let bed = hash2(s ^ 4, (y / 84.0).floor() as i64, 0) % 100;
    // Towards hell it's hot through and through, a bed here and there first.
    let hot = smooth(0.86, 1.06, down(at.y)) * 100.0;
    if (bed as f64) < hot {
        colour::DEEP_ROCK_HOT
    } else {
        match bed {
            0..52 => colour::DEEP_ROCK,
            52..90 => colour::DEEP_ROCK_DARK,
            90..96 => colour::BASALT,
            _ => colour::OBSIDIAN,
        }
    }
}

impl WorldGen {
    /// The sections of a storey of the deep in column (x, z) that have
    /// something to show, as it's generated: a chimney goes through them, or
    /// comes so near that it does through what their bricks reach into. The
    /// rest are solid rock, but for a pocket shut in here and there.
    pub fn deep_shown(&self, layer: Layer, x: i32, z: i32) -> Mask {
        let (first, last) = layer.span();
        let lo = SectionPos(IVec3::new(x, first, z)).origin();
        let hi = SectionPos(IVec3::new(x, last, z)).origin() + SIZE;
        let near = I64Vec3::splat(NEAR as i64);
        let stretches = chimney::stretches(self, lo - near, hi + near);
        (first..=last)
            .filter(|&y| {
                let lo = SectionPos(IVec3::new(x, y, z)).origin().as_dvec3();
                let hi = lo + SIZE as f64;
                stretches.iter().any(|s| s.comes_within(NEAR, lo, hi))
            })
            .fold(0, |m, y| m | 1 << (y - first))
    }

    /// How warm it is at `p` by the nearest chimney: 0 out of reach of any,
    /// to 1 in it.
    pub fn chimney_warmth(&self, p: DVec3) -> f64 {
        if !(HELL_TOP as f64..TOP_OF_ALL).contains(&p.y) {
            return 0.0;
        }
        let reach = I64Vec3::splat(WARM as i64);
        let at = p.floor().as_i64vec3();
        let off = (chimney::stretches(self, at - reach, at + reach).iter())
            .map(|s| s.off(p))
            .fold(f64::MAX, f64::min);
        (1.0 - off.max(0.0) / warmth(p.y)).clamp(0.0, 1.0)
    }
}
