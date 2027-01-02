//! Tests of the backrooms: that one gets everywhere in them, down and back
//! up, on foot.

use super::*;
use brickstead_common::circuit::Circuit;
use brickstead_common::slide;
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
                let Some(shape) = self.reg.get(b.kind.shape).filter(|s| s.name != "coin") else {
                    continue;
                };
                // (A slide's piece has room under it and in its bends.)
                let whole = [shape.placed_bounds(b.orient)];
                let parts: Vec<_> = if slide::Slide::of(&shape.name).is_some() {
                    shape.placed_boxes(b.orient).collect()
                } else {
                    whole.to_vec()
                };
                for mut b in parts.into_iter().map(|p| p.translate(b.pos.get())) {
                    // (What reaches out of it is a car's, in a bay.)
                    (b.max.x, b.max.z) = (b.max.x.min(SIZE as i32), b.max.z.min(SIZE as i32));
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
                for m in (plan.modules.iter()).filter(|m| !m.solid && !lobby::is_void(m)) {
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

type Patch = ((i64, i64), (i64, i64));

/// Where a long slide goes through, one still gets to every room on both floors,
/// to where one gets in, and to the edge of the water one comes out in.
#[test]
fn slides_shut_no_ways() {
    let mut looked = HashSet::new();
    for seed in [SEED, 7, 55] {
        let pools = (1..=6).find(|&d| kind(seed, d) == Kind::Pools);
        let floors: Vec<Floor> = Floor::all(seed, pools.expect("one")).collect();
        let (upper, lower) = (&floors[0], &floors[1]);
        let mut solid = Solid::new(seed);
        for b in (0..36).map(|k| (k % 6, k / 6)) {
            let Some(ride) = rides::ride(&solid.wg, (upper, lower), b) else {
                continue;
            };
            let (lo, hi) = ride.bounds(&solid.wg);
            if (hi.0 - lo.0).max(hi.1 - lo.1) < 80 {
                continue;
            }
            // (From the block itself: the way may be round by the next.)
            let x = lines(upper.seed, 0, b.0)[0] + 3;
            let z = lines(upper.seed, 1, b.1)[0] + 3;
            let y = upper.floor / PLATE;
            let start = solid.step(x, y + STEP, z).expect("room to stand");
            let low = lower.under(seed).floor / PLATE;
            let seen = solid.walk((x, start, z), b, 1, (low, y + 12));
            let gets_to = |(lo, hi): Patch, f: &Floor, by: i64| {
                seen.iter().any(|&(x, y, z)| {
                    (lo.0..hi.0).contains(&x)
                        && (lo.1..hi.1).contains(&z)
                        && (y * PLATE - f.floor).abs() <= by * PLATE
                })
            };
            for f in [upper, lower] {
                let plan = Plan::of(seed, *f, b);
                for m in plan.modules.iter().filter(|m| !m.solid) {
                    let room = ((m.lo.0 + 1, m.lo.1 + 1), m.hi);
                    assert!(gets_to(room, f, 26), "{seed} {b:?}, floor {}: {m:?}", f.nth);
                }
            }
            for (p, f, by) in [(ride.door, upper, 8), (ride.pool, lower, 4)] {
                let round = ((p.0.0 - 3, p.0.1 - 3), (p.1.0 + 3, p.1.1 + 3));
                if (p.0.0.div_euclid(N), p.0.1.div_euclid(N)) == b {
                    assert!(
                        gets_to(round, f, by),
                        "{seed} {b:?}, floor {}: {p:?}",
                        f.nth
                    );
                    looked.insert((seed, f.nth, p));
                }
            }
        }
    }
    println!("{} ends of slides looked at", looked.len());
    assert!(looked.len() > 25, "{}", looked.len());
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
                // (Or in a puddle there.)
                (0..=3).any(|k| seen.contains(&(w.x - 3, f.floor / PLATE - k, w.z + 2))),
                "{:?} floor {}",
                f.kind,
                f.nth
            );
        }
    }
}

/// Nearly every lamp's circuit has its box, which knows it's that one's; and
/// many a box is neither on the floor nor in the block it's for.
#[test]
fn lamps_are_on_circuits_with_a_box_somewhere_odd() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let on = reg
        .by_name(brickstead_common::circuit::BREAKERS[0])
        .unwrap();
    let (mut lamps, mut boxes) = (HashMap::new(), HashSet::new());
    for (d, x, z) in (1..=6).flat_map(|d| (0..16).map(move |k| (d, k % 4, k / 4))) {
        let pos = SectionPos(IVec3::new(x, section_of(d as i64) as i32, z));
        for (_, b) in wg.generate(&reg, pos).iter() {
            let at = pos.origin() + b.pos.get().as_i64vec3();
            if b.kind.colour == colour::TUBE {
                let c = circuit(SEED, at).unwrap();
                assert!(c.may_reach(pos), "{c:?} at {at}");
                lamps.entry(c).or_insert(at);
            } else if b.kind.shape == on {
                assert!(
                    !wired_to(SEED, at).is_empty(),
                    "nothing's on the one at {at}"
                );
                boxes.insert(at);
            }
        }
    }
    // (Of the next plots there are only the edges.)
    lamps.retain(|c, _| c.plot.iter().all(|p| (0..2).contains(p)));
    let there = |c: &&Circuit| breaker(SEED, c).is_some_and(|b| boxes.contains(&b.at));
    let with = lamps.keys().filter(there).count();
    assert!(with * 100 > lamps.len() * 95, "{with} of {}", lamps.len());
    let odd = lamps.iter().filter(|(c, at)| {
        let b = breaker(SEED, c).map_or(**at, |b| b.at);
        SectionPos::containing(b) != SectionPos::containing(**at)
            || circuit(SEED, b).unwrap().floor != c.floor
    });
    let odd = odd.count();
    assert!(odd * 2 > lamps.len(), "{odd} of {}", lamps.len());
}

/// However they're moved about, no two are in sight of each other just
/// because they're side by side.
#[test]
fn boxes_are_few_and_far_apart() {
    for storey in 1..=3 {
        let at = |x, z| SectionPos(IVec3::new(x, section_of(storey) as i32, z));
        let plots = (0..36).map(|k| (k % 6, k / 6));
        let mut by_floor: HashMap<u8, Vec<I64Vec3>> = HashMap::new();
        for (_, b) in plots.flat_map(|(x, z)| breakers::near(SEED, at(4 * x, 4 * z))) {
            let floor = circuit(SEED, b.at).unwrap().floor;
            by_floor.entry(floor).or_default().push(b.at);
        }
        for all in by_floor.values() {
            // (Of 24 blocks by 24.)
            assert!(all.len() < 24 * 24 / 4, "{} boxes", all.len());
            for (k, a) in all.iter().enumerate() {
                for b in &all[k + 1..] {
                    let far = (a - b).with_y(0).abs().max_element();
                    assert!(far >= 40 * STUD, "{a} and {b}");
                }
            }
        }
    }
}

/// No piece is in another, in any kind of room, also where they reach over
/// from one section into the next.
#[test]
fn nothing_in_them_is_in_anything_else() {
    use brickstead_common::world::{Brick, World};
    let reg = ShapeRegistry::builtin();
    std::thread::scope(|s| {
        for d in 1..=6 {
            let reg = &reg;
            s.spawn(move || {
                let wg = WorldGen::new(SEED, reg);
                let mut world = World::new();
                for (x, z) in (0..25).map(|k| (k % 5, k / 5)) {
                    let pos = SectionPos(IVec3::new(x, section_of(d as i64) as i32, z));
                    for (_, b) in wg.generate(reg, pos).iter() {
                        let brick = Brick {
                            kind: b.kind,
                            pos: pos.origin() + b.pos.get().as_i64vec3(),
                            orient: b.orient,
                            flags: b.flags,
                            state: b.state,
                        };
                        let name = &reg.get(b.kind.shape).unwrap().name;
                        let at = brick.pos;
                        assert!(world.place(reg, brick).is_ok(), "{d}: {name} at {at}");
                    }
                }
            });
        }
    });
}

/// Halls two floors high are open all the way up in their middle, and
/// upstairs nobody falls in.
#[test]
fn tall_halls_are_open_to_the_floor_over_them() {
    let mut solid = Solid::new(SEED);
    let mut seen = 0;
    for f in Floor::all(SEED, 1) {
        for b in (0..36).map(|k| (k % 6, k / 6)) {
            if Space::of(SEED, &f, b) != Space::Tall {
                continue;
            }
            seen += 1;
            let above = f.above(SEED).unwrap();
            assert_eq!(Space::of(SEED, &above, b), Space::Gallery);
            let at = |k: i64| (b.0 * N + 31 + k % 26, b.1 * N + 31 + k / 26);
            // (But for posts, walls, and lamps on their wires.)
            let open = (0..26 * 26).filter(|&k| {
                let (x, z) = at(k);
                (f.ceiling / PLATE - 3..above.floor / PLATE + 3).all(|y| !solid.at(x, y, z))
            });
            let open = open.count();
            assert!(open > 400, "{b:?}: {open}");
            for k in 31..57 {
                let rim = solid.at(b.0 * N + k, above.floor / PLATE + 3, b.1 * N + 30);
                assert!(rim, "{b:?}: a gap in the parapet at {k}");
            }
        }
    }
    assert!(seen >= 3, "{seen}");
}

/// Most of the water one can swim in is in pools bigger than a room, and
/// there are few that are smaller than one.
#[test]
fn pools_are_big_ones() {
    let floor = (1..=6).flat_map(|d| Floor::all(SEED, d));
    let floor = floor.into_iter().find(|f| f.kind == Kind::Pools).unwrap();
    const BLOCKS: i64 = 6;
    let mut deep = HashSet::new();
    for b in (0..BLOCKS * BLOCKS).map(|k| (k % BLOCKS, k / BLOCKS)) {
        let plan = Plan::of(SEED, floor, b);
        for k in 0..plan.modules.len() {
            let (lo, hi) = (plan.modules[k].lo, plan.modules[k].hi);
            for (x, z) in (lo.1 + 1..hi.1).flat_map(|z| (lo.0..hi.0).map(move |x| (x, z))) {
                if things::spot(&plan, k, x, z).sunk > 6 {
                    deep.insert((x, z));
                }
            }
            // (The lines between two, for it to go on across them.)
            for x in lo.0..hi.0 {
                if things::spot(&plan, k, x, lo.1).sunk > 6 {
                    deep.insert((x, lo.1));
                }
            }
        }
    }
    let all = deep.len();
    let (mut pools, mut in_big) = (0, 0);
    while let Some(&from) = deep.iter().next() {
        deep.remove(&from);
        let (mut next, mut size) = (vec![from], 0);
        while let Some((x, z)) = next.pop() {
            size += 1;
            let round = [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)];
            next.extend(round.into_iter().filter(|p| deep.remove(p)));
        }
        pools += 1;
        in_big += if size > 400 { size } else { 0 };
    }
    assert!(all > 5000 && all / pools > 150, "{pools} pools of {all}");
    assert!(in_big * 2 > all, "{in_big} of {all}");
}

/// Some pools have a shaft no light gets to the bottom of: water all the way
/// down through the floor under them, where it's shut in by walls. One still
/// gets everywhere on that floor.
#[test]
fn some_pools_go_down_out_of_sight() {
    const SIDE: i64 = 20;
    let upper = (1..=6).find_map(|d| Floor::all(SEED, d).find(|f| f.kind == Kind::Pools));
    let upper = upper.unwrap();
    let lower = upper.under(SEED);
    let blocks = (0..SIDE * SIDE).map(|k| (k % SIDE, k / SIDE));
    let all: Vec<_> = blocks.filter(|&b| upper.has_shaft(SEED, b)).collect();
    assert!((12..80).contains(&all.len()), "{} of 400", all.len());
    let mut solid = Solid::new(SEED);
    for &b in &all[..3] {
        let (x, z) = (b.0 * N, b.1 * N);
        let pos = IVec3::new(b.0 as i32, section_of(upper.depth) as i32, b.1 as i32);
        let section = solid.wg.generate(&solid.reg, SectionPos(pos));
        let top = (upper.floor / PLATE - 1).rem_euclid(HIGH as i64) * PLATE * Q;
        // (But for posts, that stand in it all the way down.)
        let deep = (SHAFT_AT.flat_map(|i| SHAFT_AT.map(move |j| (i, j))))
            .filter(|&(i, j)| {
                let spans = section.water().column(i as usize, j as usize);
                spans
                    .iter()
                    .any(|s| s.hi as i64 == top && (s.hi - s.lo) as i64 >= 90 * PLATE * Q)
            })
            .count();
        assert!(deep > 380, "{b:?}: {deep}");
        for y in lower.floor / PLATE..upper.floor / PLATE {
            for k in SHAFT_AT.start - 1..=SHAFT_AT.end {
                for (i, j) in [
                    (k, SHAFT_AT.start - 1),
                    (k, SHAFT_AT.end),
                    (SHAFT_AT.start - 1, k),
                    (SHAFT_AT.end, k),
                ] {
                    // (The pool it's in is over it.)
                    let shut = y >= upper.floor / PLATE - DEEPEST || solid.at(x + i, y, z + j);
                    assert!(shut, "{b:?} at {i} {y} {j}");
                }
            }
        }
        // From one of the ways through past it to all four.
        let plan = Plan::of(SEED, lower, b);
        let way = |at| {
            plan.modules
                .iter()
                .find(|m| m.at == at && m.lo.0 >= x && m.lo.1 >= z)
        };
        let m = way((2, 0)).expect("a way through");
        let (u, v) = (m.lo.0 + 3, m.lo.1 + 3);
        let y = solid.step(u, lower.floor / PLATE, v).expect("a floor");
        let (low, high) = (lower.floor / PLATE - DEEPEST, lower.ceiling / PLATE);
        let seen = solid.walk((u, y, v), b, 1, (low, high));
        let gets = |m: &&Module| {
            seen.iter()
                .any(|p| (m.lo.0 + 1..m.hi.0).contains(&p.0) && (m.lo.1 + 1..m.hi.1).contains(&p.2))
        };
        let rooms = plan
            .modules
            .iter()
            .filter(|m| !m.solid && m.lo.0 >= x && m.lo.1 >= z);
        let (got, missed): (Vec<&Module>, Vec<&Module>) = rooms.partition(gets);
        assert!(
            missed.is_empty(),
            "{b:?}: {:?} of {}",
            missed[0].at,
            got.len()
        );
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
        let pos = SectionPos(IVec3::new(x, section_of(d as i64) as i32, z));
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
        // (The second, which has the tall halls.)
        let f = Floor::all(55, d).nth(1).unwrap();
        for b in (0..200).map(|k| (k % 20, k / 20)) {
            let plan = Plan::of(55, f, b);
            // The corners of halls and canals, from where the slides are seen.
            let bath = f.bath(55, b);
            if f.kind == Kind::Pools && bath != Bath::Rooms && !plan.modules[0].dark {
                let (x, y, z) = (b.0 * SIZE + 600, f.floor + 60, b.1 * SIZE + 600);
                let (u, v) = (b.0 * SIZE + 160, b.1 * SIZE + 160);
                println!(
                    "{bath:?} @{x},{y},{z},45,-15 @{u},{},{v},270,-5",
                    f.floor + 50
                );
            }
            for c in breakers::near(
                55,
                SectionPos(IVec3::new(b.0 as i32, 0, b.1 as i32).with_y(section_of(d) as i32)),
            ) {
                let (at, out) = (c.1.at, c.1.orient.apply(IVec3::Z).as_i64vec3() * 45);
                let yaw = if out.x > 0 {
                    90
                } else if out.z > 0 {
                    0
                } else {
                    180
                };
                let p = at + out + I64Vec3::new(5, 25, 5);
                if circuit(55, p).is_some_and(|c| c.floor == 1) {
                    println!("Breaker-{:?} @{},{},{},{yaw},-10", f.kind, p.x, p.y, p.z);
                }
            }
            let space = Space::of(55, &f, b);
            if space != Space::Rooms && !plan.modules[0].dark {
                let (x, z) = (b.0 * SIZE + 610, b.1 * SIZE + 610);
                println!("{space:?} @{x},{},{z},45,-5", f.floor + 55);
            }
            for m in plan.modules.iter().filter(|m| !m.dark) {
                let core = furnish::Core::of(m).filter(|_| f.kind == Kind::Garage);
                if let Some((what, door)) = core.map(|c| c.door(m)) {
                    let (x, z) = (door.0 * STUD, door.1 * STUD);
                    println!("{what} @{x},{},{z},0,-5", f.floor + 50);
                    println!("{what}-in @{x},{},{},0,-10", f.floor + 50, z - 80);
                }
            }
            if matches!(f.kind, Kind::Lobby | Kind::Hotel) {
                for m in plan.modules.iter().filter(|m| !m.dark && !m.is_way()) {
                    let at = |v: i64| (v - 2) * STUD;
                    if furnish::is_furnished(&f, m) && m.north == Way::Wall {
                        let (x, z) = (at(m.hi.0), at(m.hi.1));
                        println!("{:?}-room @{x},{},{z},45,-12", f.kind, f.floor + 60);
                    }
                }
            }
            let pipes = plan.modules.iter().filter(|_| f.kind == Kind::Pipes);
            for m in pipes.filter(|m| !m.dark) {
                if let Some(plant) = pipes::plant(m) {
                    let (x, z) = ((m.lo.0 + 2) * STUD, (m.lo.1 + 2) * STUD);
                    println!("{plant:?} @{x},{},{z},225,-10", f.floor + 60);
                }
            }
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
