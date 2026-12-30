//! Makes some thousands of sections over every kind of land at several
//! seeds, and prints for each kind a hash of all that came out and what a
//! section took. To see that a change to the generator made it quicker, and
//! changed nothing: `tests::golden` looks at far fewer.
//!
//! `cargo run --release -p brickstead-worldgen --example worldgen_check [threads] [each] [only=rooms]`
//!
//! Hashes don't depend on the number of threads. For timings use one thread
//! of an idle machine; with more, each place still counts what its own
//! thread took, so the sum shows how much they're in each other's way.
//! `only` leaves out every kind of land but one. `each` prints every section's hash first, to find those that differ.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use brickstead_common::encode::{SectionMeta, decode, encode};
use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::Layer;
use brickstead_common::shape::ShapeRegistry;
use brickstead_worldgen::biome::{Ocean, nearest};
use brickstead_worldgen::{
    Biome, SEA_LEVEL, WorldGen, city, noise, realms, rivers, towns, trees_in, underground, volcano,
};
use glam::{I64Vec3, IVec3};

const SIZE: i64 = SECTION_SIZE as i64;
const SEEDS: [u64; 4] = [1, 7, 55, 0x5eed];
/// Columns made at each place, a side: next to each other, as they stream.
const SIDE: i32 = 4;

struct Place {
    seed: u64,
    kind: String,
    layer: Layer,
    /// Its middle, in units.
    at: (i64, i64),
}

#[derive(Clone, Copy, Default)]
struct Sum {
    hash: u64,
    sections: usize,
    bricks: usize,
    /// Milliseconds: generating, only what's built, encoding, decoding,
    /// and the columns' bounds.
    made: f64,
    built: f64,
    encoded: f64,
    decoded: f64,
    bounds: f64,
}

/// The first `n` cells of a square spiral out from the middle that `find`
/// something.
fn out<T>(cells: i64, n: usize, find: impl Fn(i64, i64) -> Option<T>) -> Vec<T> {
    let ring = |r: i64| {
        (-r..=r)
            .flat_map(move |j| (-r..=r).map(move |i| (i, j)))
            .filter(move |&(i, j): &(i64, i64)| i.abs().max(j.abs()) == r)
    };
    (0..cells)
        .flat_map(ring)
        .filter_map(|(i, j)| find(i, j))
        .take(n)
        .collect()
}

/// Places of every kind of land there is.
fn places(seed: u64, wg: &WorldGen) -> Vec<Place> {
    let mut all = Vec::new();
    let mut add = |kind: &str, layer, at: (i64, i64)| {
        all.push(Place {
            seed,
            kind: kind.to_owned(),
            layer,
            at,
        })
    };
    let ground = Layer::Ground;
    for b in Biome::ALL {
        if let Some((x, z)) = nearest(seed, 0.0, 0.0, b) {
            add(b.name(), ground, (x as i64, z as i64));
            if b == Biome::City {
                for k in 1..4 {
                    add("city", ground, (x as i64 + k * 5000, z as i64 + k * 1700));
                }
            }
        }
    }
    for o in Ocean::ALL {
        if let Some((x, z)) = o.nearest(seed, 0.0, 0.0) {
            add("ocean", ground, (x as i64, z as i64));
        }
    }
    let height = |i: i64, j: i64| wg.surface_height(i, j);
    for at in out(120, 3, |i, j| {
        let (x, z) = (i * 3100, j * 2900);
        (height(x, z) > 1500).then_some((x, z))
    }) {
        add("mountains", ground, at);
    }
    for at in out(120, 4, |i, j| {
        let (x, z) = (i * 5100, j * 4900);
        let low = |x, z| height(x, z) < SEA_LEVEL - 60;
        (low(x, z) && !low(x + 1000, z)).then_some((x + 500, z))
    }) {
        add("coast", ground, at);
    }
    for at in out(200, 3, |i, j| {
        let (x, z) = (i * 700 + 1500, j * 700);
        let there = rivers::at(seed, x as f64, z as f64).is_some_and(|r| r.wet());
        (there && height(x, z) > SEA_LEVEL).then_some((x, z))
    }) {
        add("river", ground, at);
    }
    for kind in [
        towns::Kind::Magic,
        towns::Kind::Station,
        towns::Kind::Resort,
        towns::Kind::Village,
        towns::Kind::Castle,
        towns::Kind::Airstrip,
        towns::Kind::Harbour,
    ] {
        for at in out(40, 2, |i, j| {
            let t = towns::town(seed, i, j);
            let t = t.as_ref().as_ref().filter(|t| t.kind == kind)?;
            Some((t.x0 + t.size / 2, t.z0 + t.size / 2))
        }) {
            let castle = kind == towns::Kind::Castle;
            add(if castle { "castle" } else { "town" }, ground, at);
        }
    }
    for at in out(20, 2, |i, j| {
        volcano::of_cell(seed, i, j).map(|v| (v.x, v.z))
    }) {
        add("volcano", ground, at);
    }
    for at in out(9, 2, |i, j| {
        let m = underground::mine(wg, i, j);
        m.as_ref().as_ref().map(|m| {
            let e = m.entrance();
            (e.0, e.2)
        })
    }) {
        add("mine", ground, at);
    }
    for k in 0..4 {
        add("sky", Layer::Sky, (k * 9000 - 14_000, k * 7000 - 9000));
        add("depths", Layer::Hell, (k * 9000 - 14_000, k * 7000 - 9000));
        let from = (k * 9000 - 14_000, k * 7000 - 9000);
        if let Some((x, z)) = realms::nearest_ruin(seed, from.0 as f64, from.1 as f64) {
            add("ruins", Layer::Hell, (x as i64, z as i64));
        }
        if let Some((x, z)) = realms::nearest_city(seed, from.0 as f64, from.1 as f64) {
            add("heaven", Layer::Sky, (x as i64, z as i64));
        }
    }
    // One of each kind of storey, and a few rocks.
    for d in 1..=6 {
        let at = (d as i64 * 9000 - 14_000, d as i64 * 7000 - 9000);
        add("rooms", Layer::Rooms(-d), at);
    }
    let (lo, hi) = (
        I64Vec3::new(0, 70_000, 0),
        I64Vec3::new(20_000, 95_000, 20_000),
    );
    for rock in realms::space::Rock::near(seed, lo, hi).iter().take(4) {
        let (from, to) = rock.bounds();
        let mid = ((from + to) / 2.0).as_i64vec3();
        add("space", Layer::at(mid.y as f64), (mid.x, mid.z));
    }
    // Where the golden test found special things.
    if seed == 0x5eed {
        for at in [
            (-13_211, -19_559),
            (-8350, -8350),
            (-9100, 10_950),
            (-5735, -703),
            (-6010, -4071),
            (-20_500, 2700),
        ] {
            add("sights", ground, at);
        }
        for at in [(-5435, -3055), (11_200, -13_640), (641, -3215), (-4848, 7)] {
            add("sky", Layer::Sky, at);
        }
        for at in [(-5400, -7900), (-6095, -5405)] {
            add("depths", Layer::Hell, at);
        }
    }
    all
}

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// Milliseconds `f` takes, added to `sum`.
fn timed<T>(sum: &mut f64, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let v = f();
    *sum += start.elapsed().as_secs_f64() * 1e3;
    v
}

fn make(reg: &ShapeRegistry, p: &Place, each: bool) -> Sum {
    let wg = WorldGen::new(p.seed, reg);
    let mut s = Sum::default();
    let add = |hash: &mut u64, v: u64| *hash = noise::mix(*hash ^ v);
    let (cx, cz) = (
        p.at.0.div_euclid(SIZE) as i32,
        p.at.1.div_euclid(SIZE) as i32,
    );
    for k in 0..SIDE * SIDE {
        let (x, z) = (cx + k % SIDE - SIDE / 2, cz + k / SIDE - SIDE / 2);
        let (lo, hi) = timed(&mut s.bounds, || wg.layer_bounds(p.layer, x, z));
        add(&mut s.hash, (lo as u64) << 32 | hi as u32 as u64);
        // Under what's streamed too, as when somebody digs.
        for y in lo - (p.layer == Layer::Ground) as i32..=hi {
            let pos = SectionPos(IVec3::new(x, y, z));
            let section = timed(&mut s.made, || wg.generate(reg, pos));
            let built = timed(&mut s.built, || wg.built(reg, pos));
            let meta = SectionMeta::default();
            let blob = timed(&mut s.encoded, || encode(&section, reg, meta));
            let back = timed(&mut s.decoded, || decode(&blob, reg)).expect("reads back");
            assert_eq!(back.0.len(), section.len());
            let hashes = [fnv(&blob), fnv(&encode(&built, reg, meta))];
            hashes.into_iter().for_each(|h| add(&mut s.hash, h));
            if each {
                println!("{} {} {:?} {hashes:x?}", p.kind, p.seed, pos.0);
            }
            s.sections += 1;
            s.bricks += section.len();
        }
    }
    // What's asked of the generator by others than the sections.
    let (x, z) = (cx as i64 * SIZE, cz as i64 * SIZE);
    let (xs, zs) = ((x - SIZE, x + SIZE), (z - SIZE, z + SIZE));
    let mut say = |what: String| add(&mut s.hash, fnv(what.as_bytes()));
    match p.layer {
        Layer::Ground => {
            for k in 0..400 {
                let (x, z) = (x + k % 20 * 131 - 1300, z + k / 20 * 127 - 1300);
                say(format!("{:?} {:?}", wg.far(x, z), wg.biome(x, z)));
            }
            wg.beacons(xs, zs, |b| say(format!("{b:?}")));
            trees_in(&wg, xs, zs, |t| {
                say(format!("{} {} {} {}", t.x, t.z, t.ground, t.crown))
            });
            city::masses(p.seed, xs, zs, |m| say(format!("{m:?}")));
            for b in wg.berths(reg, xs, zs) {
                say(format!("{:?}", b.at));
            }
        }
        Layer::Sky => {
            realms::sky_features(p.seed, xs, zs, |f| say(format!("{f:?}")));
            for b in realms::bridges(p.seed, xs, zs) {
                say(format!("{b:?}"));
            }
        }
        _ => {}
    }
    s
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let each = args.iter().any(|a| a == "each");
    let threads = args.iter().find_map(|a| a.parse().ok()).unwrap_or(1);
    let reg = ShapeRegistry::builtin();
    let mut all = Vec::new();
    for seed in SEEDS {
        all.extend(places(seed, &WorldGen::new(seed, &reg)));
    }
    if let Some(only) = args.iter().find_map(|a| a.strip_prefix("only=")) {
        all.retain(|p| p.kind == only);
    }
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(vec![Sum::default(); all.len()]);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some(p) = all.get(k) else { return };
                    let sum = make(&reg, p, each);
                    done.lock().unwrap()[k] = sum;
                }
            });
        }
    });
    let took = start.elapsed().as_secs_f64();
    let done = done.into_inner().unwrap();
    let mut kinds: Vec<&str> = Vec::new();
    for p in &all {
        if !kinds.contains(&p.kind.as_str()) {
            kinds.push(&p.kind);
        }
    }
    println!(
        "{:>12} {:>16} sections bricks | made  built encode decode ms a section, bounds ms a column",
        "", "hash"
    );
    let mut total = Sum::default();
    let show = |name: &str, s: &Sum, places: usize| {
        let n = s.sections.max(1);
        let each = |t: f64| t / n as f64;
        println!(
            "{name:>12} {:016x} {:>8} {:>6} | {:>5.2} {:>5.2} {:>5.2} {:>5.2} {:>6.2}",
            s.hash,
            s.sections,
            s.bricks / n,
            each(s.made),
            each(s.built),
            each(s.encoded),
            each(s.decoded),
            s.bounds / places as f64 / (SIDE * SIDE) as f64,
        );
    };
    let join = |a: &mut Sum, b: &Sum| {
        a.hash = noise::mix(a.hash ^ b.hash);
        a.sections += b.sections;
        a.bricks += b.bricks;
        a.made += b.made;
        a.built += b.built;
        a.encoded += b.encoded;
        a.decoded += b.decoded;
        a.bounds += b.bounds;
    };
    for kind in kinds {
        let (mut sum, mut n) = (Sum::default(), 0);
        for (p, s) in all.iter().zip(&done) {
            if p.kind == kind {
                join(&mut sum, s);
                n += 1;
            }
        }
        show(kind, &sum, n);
        join(&mut total, &sum);
    }
    show("all", &total, all.len());
    println!("{} places in {took:.2} s on {threads} threads", all.len());
}
