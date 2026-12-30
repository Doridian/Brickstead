//! Tests of the backrooms: that one gets everywhere in them, down and back
//! up, on foot.

use super::*;
use std::collections::{HashMap, HashSet, VecDeque};

const SEED: u64 = 0x5eed;
/// One's height, and how high one steps (plates).
const TALL: usize = 14;
const STEP: i64 = 3;
const HIGH: usize = (SIZE / PLATE) as usize;

/// What's solid in a few sections, a plate to a cell.
struct Solid {
    wg: WorldGen,
    reg: ShapeRegistry,
    made: HashMap<IVec3, Vec<bool>>,
}

impl Solid {
    fn new(seed: u64) -> Self {
        let reg = ShapeRegistry::builtin();
        Self {
            wg: WorldGen::new(seed, &reg),
            reg,
            made: HashMap::new(),
        }
    }

    /// Whether there's anything at a stud and plate of the world.
    fn at(&mut self, x: i64, y: i64, z: i64) -> bool {
        let (n, h) = (N, HIGH as i64);
        let pos = I64Vec3::new(x.div_euclid(n), y.div_euclid(h), z.div_euclid(n)).as_ivec3();
        let cells = self.made.entry(pos).or_insert_with(|| {
            let s = self.wg.generate(&self.reg, SectionPos(pos));
            let mut cells = vec![false; (N * N) as usize * HIGH];
            for (_, b) in s.iter() {
                if self.reg.get(b.kind.shape).is_some_and(|s| s.name == "coin") {
                    continue;
                }
                let b = b.bounds(&self.reg);
                for (x, z) in (b.min.z / 10..(b.max.z + 9) / 10)
                    .flat_map(|z| (b.min.x / 10..(b.max.x + 9) / 10).map(move |x| (x, z)))
                {
                    for y in b.min.y.max(0) / 4..(b.max.y + 3) / 4 {
                        if (y as usize) < HIGH {
                            cells[(x + z * 64) as usize * HIGH + y as usize] = true;
                        }
                    }
                }
            }
            cells
        });
        let (x, y, z) = (x.rem_euclid(n), y.rem_euclid(h), z.rem_euclid(n));
        cells[(x + z * n) as usize * HIGH + y as usize]
    }

    /// Where one would stand, stepping to (x, z) from height `y`.
    fn step(&mut self, x: i64, y: i64, z: i64) -> Option<i64> {
        (y - 60..=y + STEP).rev().find(|&g| {
            self.at(x, g - 1, z)
                && (0..TALL as i64).all(|k| !self.at(x, g + k, z))
                && (g..y).all(|k| !self.at(x, k, z))
        })
    }

    /// All one gets to on foot from a place, in so many blocks each way
    /// from (bx, bz) and between two heights (plates).
    fn walk(
        &mut self,
        from: (i64, i64, i64),
        (bx, bz): (i64, i64),
        r: i64,
        (low, high): (i64, i64),
    ) -> HashSet<(i64, i64, i64)> {
        let within = |v: i64, b: i64| ((b - r) * N..(b + r + 1) * N).contains(&v);
        let mut seen = HashSet::from([from]);
        let mut next = VecDeque::from([from]);
        while let Some((x, y, z)) = next.pop_front() {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, z) = (x + dx, z + dz);
                if !within(x, bx) || !within(z, bz) {
                    continue;
                }
                let Some(y) = self.step(x, y, z).filter(|&y| (low..high).contains(&y)) else {
                    continue;
                };
                if seen.insert((x, y, z)) {
                    next.push_back((x, y, z));
                }
            }
        }
        seen
    }
}

#[test]
fn storeys_come_in_turn_and_never_two_alike() {
    let first: Vec<Kind> = (1..=6).map(|d| kind(SEED, d)).collect();
    assert_eq!(first, Kind::ALL);
    let mut depths = (1..4000).chain((1 << 30)..(1 << 30) + 4000);
    assert!(depths.all(|d| kind(SEED, d) != kind(SEED, d + 1)));
    for n in 1..300 {
        let six: HashSet<Kind> = (1..=6).map(|k| kind(SEED, n * 6 + k)).collect();
        assert_eq!(six.len(), 6);
    }
}

#[test]
fn a_height_is_on_the_floor_around_it() {
    for d in (1..60).chain([1 << 20, 1 << 26]) {
        for f in Floor::all(SEED, d) {
            for y in [f.floor, f.floor + 50, f.ceiling - 1] {
                assert_eq!(Floor::at(SEED, y), Some(f), "{d}");
            }
            assert!(f.under(SEED).ceiling < f.floor);
            assert_eq!(f.floor.rem_euclid(PLATE), 0);
        }
    }
    assert_eq!(Floor::at(SEED, TOP), None);
}

#[test]
fn one_can_walk_everywhere_and_down_and_up() {
    for (seed, top, b) in [(SEED, 1, (3, -8)), (7, 9, (-40, 12)), (99, 1 << 26, (0, 0))] {
        let mut solid = Solid::new(seed);
        // Six storeys, each of its kind, from one's first floor to the next's.
        for d in top..top + 6 {
            let floors: Vec<Floor> = Floor::all(seed, d).collect();
            let low = floors[floors.len() - 1].under(seed).floor / PLATE;
            // Off the stairs, in the ways through.
            let f = floors[0];
            let (x, z) = (lines(f.seed, 0, b.0)[0] + 3, lines(f.seed, 1, b.1)[0] + 3);
            let y = f.floor / PLATE;
            let start = solid.step(x, y + STEP, z).expect("room to stand");
            let seen = solid.walk((x, start, z), b, 1, (low, y + 12));
            // To each room of the block in the middle that isn't solid.
            for f in &floors {
                let plan = Plan::of(seed, *f, b);
                for m in plan.modules.iter().filter(|m| !m.solid) {
                    let has = seen.iter().any(|&(x, y, z)| {
                        (m.lo.0 + 1..m.hi.0).contains(&x)
                            && (m.lo.1 + 1..m.hi.1).contains(&z)
                            && (y * PLATE - f.floor).abs() <= 26 * PLATE
                    });
                    assert!(has, "{:?} {d}, floor {}: {m:?}", f.kind, f.nth);
                }
            }
            // And out at the bottom of the last one's.
            let out = seen.iter().filter(|p| p.1 == low).count();
            assert!(out > 100, "{:?} {d}: {out} on the next", f.kind);
            solid.made.clear();
        }
    }
}

#[test]
fn stairs_can_be_walked_up() {
    let seed = SEED;
    let mut solid = Solid::new(seed);
    for d in 1..=6 {
        for f in Floor::all(seed, d) {
            let at = |i: i64| (i % 2, i / 2);
            let b = (0..4)
                .map(at)
                .find(|b| corner(seed, b.0, b.1) == f.stairs());
            let b = b.expect("one of the four");
            let w = Well::of(seed, &f, b);
            // From the foot of them, beside the pillar.
            let from = (w.x + 14, w.bottom / PLATE, w.z + 14);
            let from = (
                from.0,
                solid.step(from.0, from.1 + 40, from.2).expect("a step"),
                from.2,
            );
            let seen = solid.walk(from, b, 0, (w.bottom / PLATE, w.ceiling / PLATE));
            assert!(
                seen.contains(&(w.x - 3, f.floor / PLATE, w.z + 2)),
                "{:?} floor {}",
                f.kind,
                f.nth
            );
        }
    }
}

#[test]
fn hell_has_ways_in() {
    for seed in [SEED, 7, 12345] {
        let all = entries(seed, (-64_000, 64_000), (-64_000, 64_000));
        assert!(all.len() > 100, "only {}", all.len());
        let near = entry_near(seed, 0.0, 0.0).expect("one");
        let mut solid = Solid::new(seed);
        // Up to the door from the land, in, and down to the first floor.
        let from = (near.x - 12, near.top / PLATE, near.z + 2);
        let foot = solid.step(from.0, from.1 + 2, from.2).expect("a way up");
        assert!(foot <= from.1);
        let from = (from.0, foot, from.2);
        let b = (near.x.div_euclid(N), near.z.div_euclid(N));
        let seen = solid.walk(from, b, 1, (near.bottom / PLATE, near.ceiling / PLATE));
        let out = seen.iter().filter(|p| p.1 == near.bottom / PLATE).count();
        assert!(out > 200, "{near:?}: {out}");
    }
}

#[test]
fn it_is_the_same_whoever_asks_and_different_everywhere() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let at = |x, d: i32, z| {
        let pos = SectionPos(IVec3::new(x, ROOMS_TO + 1 - d, z));
        wg.generate(&reg, pos)
            .iter()
            .map(|(_, b)| b)
            .collect::<Vec<_>>()
    };
    assert_eq!(at(5, 2, -9), at(5, 2, -9));
    assert_ne!(at(5, 2, -9), at(-5, 2, 9));
    assert_ne!(at(5, 2, -9), at(6, 2, -9));
    // As far down as anything goes.
    let last = (brickstead_common::lattice::FURTHEST / SIZE) as i32 - 100;
    assert!(at(1, last, 1).len() > 100);
}

#[test]
fn some_of_it_is_dark_and_more_further_down() {
    let dark = |d: i64| {
        let all = Floor::all(SEED, d).flat_map(|f| {
            (0..900).map(move |k| f.is_dark((k % 30 * 640) as f64, (k / 30 * 640) as f64))
        });
        let (n, of) = all.fold((0, 0), |(n, of), dark| (n + dark as u32, of + 1));
        n as f64 / of as f64
    };
    let first = dark(1);
    assert!((0.05..0.35).contains(&first), "{first}");
    // (Of its own kind.)
    let deep = (40..80).find(|&d| kind(SEED, d) == Kind::Lobby).unwrap();
    assert!(dark(deep) > first + 0.1);
}

/// Where to put the camera (`BRICKSTEAD_CAMERA`, seed 55) for a look at each
/// kind: along a way through that's lit, and into a room; and where it's
/// dark.
#[test]
#[ignore = "prints places to look at"]
fn places_to_look_at() {
    for d in 1..=6 {
        let f = Floor::all(55, d).next().unwrap();
        for b in (0..200).map(|k| (k % 20, k / 20)) {
            let plan = Plan::of(55, f, b);
            let own = |i, j| plan.modules.iter().rfind(|m| m.at == (i, j)).unwrap();
            let (way, room) = (own(0, 1), own(2, 2));
            let mid = |m: &Module| ((m.lo.0 + m.hi.0 + 1) * 5, (m.lo.1 + m.hi.1 + 1) * 5);
            if way.dark && room.dark && !room.solid && !way.by_stairs {
                let ((x, z), y) = (mid(way), f.floor + 50);
                println!("{:?}-dark @{x},{y},{z},180,-5", f.kind);
            }
            if way.dim || room.dim || room.solid || way.by_stairs || b.0 % 3 != 0 {
                continue;
            }
            let ((x, z), (u, v)) = (mid(way), mid(room));
            let y = f.floor + 50;
            println!("{:?} @{x},{y},{z},180,-5 @{u},{y},{v},140,-8", f.kind);
        }
    }
}
