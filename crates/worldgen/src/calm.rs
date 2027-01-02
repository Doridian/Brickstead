//! What can be told of a whole block of land at once, so that not every
//! point in it has to ask the slow noises that say where oceans, cities,
//! mountains and cliffs are, and which biome it is: most land is nowhere near
//! any of that, or well inside one biome.
//!
//! Those noises are so broad that in a block they hardly change. What they're
//! at most and at least follows from what they are in its middle, and where
//! that leaves no doubt they needn't be asked again. So nothing of this
//! changes what comes out, down to the last bit: the noises are only left out
//! where any answer they can have comes to the same. (Joining a world takes 7%
//! fewer cycles for it: `joining_costs` in the client, mostly in the courses
//! of rivers.)

use std::cell::Cell;

use super::biome::{self, Biome};
use super::city;
use super::noise::floor;
use super::relief;

/// A block's width, in units.
const BLOCK: f64 = 128.0;
/// How far its corners are from its middle.
const HALF: f64 = 0.708 * BLOCK;
/// Gradient noise of wavelength 1 rises no faster than this: by 1 for its
/// gradients, and by how fast it fades from one to the next (15/8, along both
/// axes) times how far apart those can be there (√2).
const STEEPEST: f64 = 5.0;

/// How far noise of these octaves can be from what it is in the middle of a
/// block.
pub(crate) const fn sway(octaves: &[(f64, f64)]) -> f64 {
    let (mut all, mut i) = (0.0, 0);
    while i < octaves.len() {
        all += octaves[i].1 / octaves[i].0;
        i += 1;
    }
    all * STEEPEST * HALF
}

/// What's known of a block.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Calm(u32);

impl Calm {
    /// `city::urban` is as it is far from any city.
    pub const NO_CITY: u32 = 1;
    /// `biome::vastness` is 0.
    pub const NO_OCEAN: u32 = 2;
    /// `biome::oceanness` is 0.
    pub const INLAND: u32 = 4;
    /// `relief::mountains` is 0.
    pub const NO_RANGE: u32 = 8;
    /// `relief::terrace` leaves the land as it is.
    pub const NO_CLIFFS: u32 = 16;
    const KNOWN: u32 = 1 << 31;
    /// From here on, one more than which of `Biome::ALL` all of it is.
    const BIOME: u32 = 8;

    pub fn is(self, what: u32) -> bool {
        self.0 & what != 0
    }

    /// The biome `biome::blended` says it is everywhere in it.
    pub fn biome(self) -> Option<Biome> {
        let k = self.0 >> Self::BIOME & 0xff;
        (k > 0).then(|| Biome::ALL[k as usize - 1])
    }
}

/// Blocks lately asked for.
const KEPT: usize = 256;
type Block = Cell<(u64, i64, i64, Calm)>;
std::thread_local! {
    static BLOCKS: [Block; KEPT] =
        const { [const { Cell::new((0, i64::MIN, 0, Calm(0))) }; KEPT] };
}

/// What's known of the block (x, z) is in. The first time a thread asks for
/// one that's nothing: what's only asked about one point of (far terrain,
/// say) isn't worth looking at as a whole.
pub(crate) fn calm(seed: u64, x: f64, z: f64) -> Calm {
    let (bx, bz) = (floor(x / BLOCK).0, floor(z / BLOCK).0);
    let slot = seed
        .wrapping_add((bx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add((bz as u64).wrapping_mul(0xd6e8_feb8_6659_fd93))
        >> 56;
    BLOCKS.with(|b| {
        let block = &b[slot as usize];
        let (s, i, j, known) = block.get();
        if (s, i, j) != (seed, bx, bz) {
            block.set((seed, bx, bz, Calm(0)));
            return Calm(0);
        }
        if known.is(Calm::KNOWN) {
            return known;
        }
        let known = look(seed, (bx as f64 + 0.5) * BLOCK, (bz as f64 + 0.5) * BLOCK);
        block.set((seed, bx, bz, known));
        known
    })
}

/// What's so all over the block whose middle is (x, z).
fn look(seed: u64, x: f64, z: f64) -> Calm {
    let mut all = Calm::KNOWN;
    let mut so = |what: u32, is: bool| all |= if is { what } else { 0 };
    let wild = city::is_country(seed, x, z);
    so(Calm::NO_CITY, wild);
    let (no_ocean, inland) = biome::is_inland(seed, x, z);
    so(Calm::NO_OCEAN, no_ocean);
    so(Calm::INLAND, inland);
    so(Calm::NO_RANGE, relief::is_low(seed, x, z));
    so(Calm::NO_CLIFFS, relief::is_gentle(seed, x, z));
    if wild && let Some(b) = biome::is_all(seed, x, z) {
        let k = Biome::ALL.iter().position(|a| *a == b);
        all |= (k.expect("it's one of them") as u32 + 1) << Calm::BIOME;
    }
    Calm(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::{gradient2, hash2};

    #[test]
    fn noise_rises_no_faster_than_it_may() {
        let mut most = 0.0f64;
        for k in 0..400_000 {
            let h = hash2(5, k, 1);
            let (x, z) = ((h & 0xffff) as f64 / 64.0, (h >> 16 & 0xffff) as f64 / 64.0);
            let (dx, dz) = [(1e-4, 0.0), (0.0, 1e-4)][(h >> 40 & 1) as usize];
            most = most.max((gradient2(9, x + dx, z + dz) - gradient2(9, x, z)).abs() / 1e-4);
        }
        // (That's along one axis.)
        assert!(most > 1.5 && most * 2f64.sqrt() < STEEPEST, "{most}");
    }

    /// Whatever it says of a block is so at every point of it.
    #[test]
    fn what_is_said_of_a_block_holds_at_each_of_its_points() {
        let mut said = [0; 6];
        for seed in [1, 7, 55, 0x5eed] {
            for k in 0..3000 {
                let h = hash2(seed, k, 2);
                // (Some round home, where the climate and the sea are others.)
                let wide = [30_000.0, 400_000.0][(k % 4 != 0) as usize];
                let of = |h: u64| ((h & 0xffff_ffff) as f64 / 4294967296.0 - 0.5) * wide;
                let (bx, bz) = (floor(of(h) / BLOCK).1, floor(of(h >> 32) / BLOCK).1);
                let c = look(seed, (bx + 0.5) * BLOCK, (bz + 0.5) * BLOCK);
                for (n, is) in said.iter_mut().zip([
                    c.is(Calm::NO_CITY),
                    c.is(Calm::NO_OCEAN),
                    c.is(Calm::INLAND),
                    c.is(Calm::NO_RANGE),
                    c.is(Calm::NO_CLIFFS),
                    c.biome().is_some(),
                ]) {
                    *n += is as u32;
                }
                for p in 0..12 {
                    let h = hash2(h, p, 3);
                    // (Its corners too.)
                    let of = |h: u64| match h % 5 {
                        0 => 0.0,
                        1 => BLOCK - 1e-6,
                        _ => (h >> 8 & 0xffff) as f64 / 65536.0 * BLOCK,
                    };
                    let (x, z) = (bx * BLOCK + of(h), bz * BLOCK + of(h >> 32));
                    // Each asked for the first time, so as worked out in full.
                    let none = (0, i64::MIN, 0, Calm(0));
                    let fresh = || BLOCKS.with(|b| b.iter().for_each(|b| b.set(none)));
                    let at = (seed, x, z);
                    fresh();
                    let urban = city::urban(seed, x, z);
                    assert!(!c.is(Calm::NO_CITY) || urban == -1.0, "{at:?}: {urban}");
                    fresh();
                    let vast = biome::vastness(seed, x, z);
                    assert!(!c.is(Calm::NO_OCEAN) || vast == 0.0, "{at:?}: {vast}");
                    fresh();
                    let sea = biome::oceanness(seed, x, z);
                    assert!(!c.is(Calm::INLAND) || sea == 0.0, "{at:?}: {sea}");
                    fresh();
                    let up = relief::mountains(seed, x, z);
                    assert!(!c.is(Calm::NO_RANGE) || up == 0.0, "{at:?}: {up}");
                    fresh();
                    let cut = relief::terrace(seed, x, z, 500.0, 1.0, |_, _| 500.0);
                    let plain = relief::Relief::plain(500.0);
                    assert!(!c.is(Calm::NO_CLIFFS) || cut == plain, "{at:?}: {cut:?}");
                    fresh();
                    let b = biome::blended(seed, x, z);
                    assert!(c.biome().is_none_or(|all| all == b), "{at:?}: {b:?}");
                }
            }
        }
        // (Or it's of no use. Of 12000 blocks.)
        assert!(said.iter().all(|&n| n > 1500), "{said:?}");
    }
}
