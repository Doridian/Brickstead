//! How dangerous a place is, from the seed and the place alone, so that the
//! server and everybody's game say the same of it (docs/progression.md §1).

use glam::DVec3;

use brickstead_common::lattice::SECTION_SIZE;
use brickstead_common::layer::Layer;

use super::noise::{gradient2, mix};
use super::realms::{self, Isle};
use super::{Biome, biome, city, towns};

/// The most a place can be; 0 is a place where nothing's to be feared.
pub const MOST: u8 = 5;

/// How far from the world's middle each step up is on the land, in units.
/// It's reckoned from how long the way takes at a run (2.24 m/s) and in
/// something that hovers (12 m/s):
///
/// | From | On foot | Hovering |
/// |---|---|---|
/// | 400 m | 3 min | 33 s |
/// | 1000 m | 7 min | 83 s |
/// | 2200 m | 16 min | 3 min |
/// | 4500 m | 33 min | 6 min |
/// | 9000 m | 67 min | 12 min |
///
/// A day is 20 minutes: 1 is there and back before dark, 2 a day's outing,
/// 3 needs a night out, and nobody walks to 5 without having made up their
/// mind to.
pub const BORDERS: [f64; MOST as usize] = [40_000.0, 100_000.0, 220_000.0, 450_000.0, 900_000.0];

/// How far a border wanders in and out, of how far off it is, and how long
/// its bends are.
const WANDERS: f64 = 0.2;
const BENDS: f64 = 0.7;
/// Dense woods are like land this much further out.
const LONELY: f64 = 1.25;

const SALT: u64 = 0xda_6e12;

/// How far out (x, z) is in steps, by the way there alone.
fn steps(seed: u64, x: f64, z: f64) -> u8 {
    let far = (x * x + z * z).sqrt();
    // (Nothing wanders so far that the first border comes near this.)
    if far < BORDERS[0] * (1.0 - WANDERS) / LONELY {
        return 0;
    }
    let woods = is_lonely(biome::biome(seed, x, z));
    let far = if woods { far * LONELY } else { far };
    let past = |(k, border): (usize, &f64)| {
        let s = mix(seed ^ SALT ^ k as u64);
        let bend = BENDS * border;
        let off = (1.5 * gradient2(s, x / bend, z / bend)).clamp(-1.0, 1.0);
        far > border * (1.0 + WANDERS * off)
    };
    // Counted from the inside, so that no border is crossed before the one
    // within it.
    let within = BORDERS.iter().enumerate().take_while(|b| past(*b));
    within.count() as u8
}

/// Whether one sees no further than the next few trees there.
pub fn is_lonely(biome: Biome) -> bool {
    matches!(
        biome,
        Biome::Forest | Biome::Jungle | Biome::Rainforest | Biome::Taiga | Biome::Magical
    )
}

/// Somewhere people live: a town, or a city with its lights on.
fn lived_in(seed: u64, x: f64, z: f64) -> bool {
    city::urban(seed, x, z) > 0.0
        || towns::at(seed, x.floor() as i64, z.floor() as i64, true).is_some()
}

/// The danger of the country round `at`, whatever stands right there: what's
/// told of when somebody comes into it, so that a town on the way isn't.
pub fn country(seed: u64, at: DVec3) -> u8 {
    let land = steps(seed, at.x, at.z);
    let y = (at.y / SECTION_SIZE as f64).floor();
    let more = match Layer::of(y.clamp(i32::MIN as f64, i32::MAX as f64) as i32) {
        Layer::Ground | Layer::Air => 0,
        Layer::Sky | Layer::Rim | Layer::Space(_) | Layer::Deep(_) => 1,
        // (As bad as hell's own land, and worse the further down.)
        Layer::Rooms(k) => (2 + k.unsigned_abs() / 8).min(MOST as u32) as u8,
        Layer::Hell if realms::ruin_at(seed, at.x, at.z) => 3,
        Layer::Hell => 2,
    };
    (land + more).min(MOST)
}

/// The danger at `at`, from 0 to [`MOST`]. (It asks for a few noises, and
/// for the town there: fine for each player now and then, not for each foe
/// and tick.)
pub fn danger(seed: u64, at: DVec3) -> u8 {
    let y = (at.y / SECTION_SIZE as f64).floor();
    let calm = match Layer::of(y.clamp(i32::MIN as f64, i32::MAX as f64) as i32) {
        Layer::Ground | Layer::Air => lived_in(seed, at.x, at.z),
        Layer::Sky => realms::isle_at(seed, at) == Some(Isle::City),
        // (Nothing lives there.)
        Layer::Rim | Layer::Space(_) => true,
        Layer::Deep(_) | Layer::Hell | Layer::Rooms(_) => false,
    };
    if calm { 0 } else { country(seed, at) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEDS: [u64; 4] = [0, 2, 0x5eed, u64::MAX];

    /// Places round the middle, `far` off.
    fn round(far: f64) -> impl Iterator<Item = DVec3> {
        (0..64).map(move |k| {
            // (A square, which is as good as a circle here, made to one.)
            let t = k as f64 / 16.0;
            let (side, s) = (t as i32, 2.0 * t.fract() - 1.0);
            let d = match side {
                0 => DVec3::new(s, 0.0, -1.0),
                1 => DVec3::new(1.0, 0.0, s),
                2 => DVec3::new(-s, 0.0, 1.0),
                _ => DVec3::new(-1.0, 0.0, -s),
            };
            far * d / d.length()
        })
    }

    #[test]
    fn it_is_calm_by_the_middle_and_worst_far_out() {
        for seed in SEEDS {
            for far in [0.0, 10_000.0, 25_000.0] {
                assert!(round(far).all(|p| danger(seed, p) == 0), "{seed} {far}");
            }
            let mut most = round(1_200_000.0).map(|p| country(seed, p));
            assert!(most.all(|d| d == MOST), "{seed}");
            // Half way between two borders it's mostly what it should be.
            for (k, b) in BORDERS.windows(2).enumerate() {
                let far = (b[0] * b[1]).sqrt();
                let right = round(far).filter(|&p| country(seed, p) as usize == k + 1);
                assert!(right.count() > 40, "{seed} {k}");
            }
        }
    }

    #[test]
    fn its_borders_wander() {
        let out = |p: DVec3| {
            let d = p.normalize();
            (0..2000).find(|k| country(2, d * (1000 * k) as f64) >= 3)
        };
        let all: Vec<i32> = round(1.0).filter_map(out).collect();
        assert_eq!(all.len(), 64);
        let (lo, hi) = (all.iter().min().unwrap(), all.iter().max().unwrap());
        assert!(*lo >= 140 && *hi <= 265 && hi - lo > 40, "{lo} {hi}");
    }

    #[test]
    fn the_sky_and_the_depths_are_worse_than_the_land_and_never_past_the_most() {
        for p in round(130_000.0).chain(round(5_000.0)).chain(round(2e6)) {
            let at = |y: f64| country(2, p.with_y(y));
            let land = at(200.0);
            assert_eq!(at(54_000.0), (land + 1).min(MOST));
            assert_eq!(at(-10_000.0), (land + 1).min(MOST));
            assert!((land + 2).min(MOST) <= at(-22_840.0));
        }
    }

    #[test]
    fn towns_are_calm_however_far_out() {
        let mut towns = 0;
        for k in 0..4000 {
            let (x, z) = (300_000 + 1_300 * (k % 63), 1_700 * (k / 63));
            if towns::at(2, x, z, false).is_some() {
                towns += 1;
                assert_eq!(danger(2, DVec3::new(x as f64, 100.0, z as f64)), 0);
            }
        }
        assert!(towns > 10, "{towns}");
    }

    /// `cargo test --release -p brickstead-worldgen what_danger_costs --
    /// --ignored --nocapture`: walked across the land, where nothing's known
    /// yet.
    #[test]
    #[ignore = "a measurement"]
    fn what_danger_costs() {
        let mut took = Vec::new();
        for k in 0..20_000 {
            let p = DVec3::new(100_000.0 + 130.0 * k as f64, 100.0, 5_000.0);
            let t = std::time::Instant::now();
            std::hint::black_box(danger(2, p));
            took.push(t.elapsed().as_secs_f64() * 1e6);
        }
        took.sort_by(f64::total_cmp);
        let at = |k: usize| took[took.len() * k / 1000];
        let mean = took.iter().sum::<f64>() / took.len() as f64;
        println!(
            "mean {mean:.1} us, middle {:.1}, 99% {:.1}, 99.9% {:.1}, worst {:.1}",
            at(500),
            at(990),
            at(999),
            took[took.len() - 1]
        );
    }

    /// The same everywhere, on every platform: these are what they are.
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn it_stays_the_same() {
        let mut h = 0u64;
        for far in [35_000.0, 90_000.0, 210_000.0, 430_000.0, 880_000.0] {
            for x in [-1.0, -0.6, -0.2, 0.3, 0.8, 1.0] {
                for z in [-0.9, -0.4, 0.1, 0.5, 0.7] {
                    let d = danger(0x5eed, DVec3::new(x * far, 0.0, z * far));
                    h = mix(h ^ d as u64);
                }
            }
        }
        assert_eq!(h, 11_671_561_631_473_683_751);
    }
}
