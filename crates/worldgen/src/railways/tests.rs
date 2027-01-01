use std::collections::BTreeSet;

use brickstead_common::connect;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::rail::{Rails, Track, Way};
use brickstead_common::section::BrickFlags;
use brickstead_common::world::{Brick, World};
use glam::IVec3;

use super::*;
use crate::SIZE;

/// Dev aid (`--ignored --nocapture`): the railways of a world.
#[test]
#[ignore = "prints places to look at"]
fn railway_survey() {
    let seeds =
        std::env::var("SEED").map_or(vec![1, 2, 7, 54, 55, 99], |s| vec![s.parse().unwrap()]);
    for seed in seeds {
        let t = std::time::Instant::now();
        let (lines, pairs) = sample(seed, 4);
        println!("seed {seed}: {} of {pairs}, {:?}", lines.len(), t.elapsed());
        for l in &lines {
            let l = l.as_ref().as_ref().unwrap();
            let n = |f: fn(&Part) -> bool| l.parts.iter().filter(|p| f(p)).count();
            println!(
                "  {:?} to {:?}: {} parts, {} bends, {} climb, {} on bridges, {} in {} tunnels",
                l.stations[0],
                l.stations[1],
                l.parts.len(),
                n(|p| p.rail == Rail::Wide),
                n(|p| matches!(p.rail, Rail::Foot | Rail::Ramp | Rail::Head)),
                n(|p| matches!(p.on, On::Bridge { .. })),
                n(|p| p.on == On::Tunnel),
                l.tunnels.len(),
            );
        }
    }
}

/// Dev timing (`--ignored --nocapture`, release): planning the railways of a
/// wide land, before and after its roads are.
#[test]
#[ignore = "a measurement"]
fn what_planning_costs() {
    for seed in [1, 2, 7] {
        for warm in [false, true] {
            let seed = seed + 1000 * u64::from(warm);
            let r = 60_000;
            if warm {
                let t = std::time::Instant::now();
                let all = || (-r..r).step_by(crate::towns::TOWN as usize);
                for (x, z) in all().flat_map(|z| all().map(move |x| (x, z))) {
                    crate::roads::paving(seed, x, z);
                }
                println!("  roads {:?}", t.elapsed());
            }
            let t = std::time::Instant::now();
            let pairs = (-3..3).flat_map(|z| (-3..3).map(move |x| (x, z)));
            let pairs = pairs.filter(|&(x, z)| network::pair(seed, x, z).is_some());
            let n = pairs.count();
            let area = Rect {
                x: (-r, r),
                z: (-r, r),
            };
            let lines = lines_in(seed, area).len();
            println!("seed {seed}: {lines} lines of {n} pairs, {:?}", t.elapsed());
        }
    }
}

/// Lines with bridges, ramps, bends and tunnels between them.
const SEEDS: [u64; 3] = [2, 7, 99];

/// The lines of a world, the shortest first.
fn lines_of(seed: u64) -> Vec<Arc<Option<Line>>> {
    let mut lines = sample(seed, 4).0;
    lines.sort_by_key(|l| l.as_ref().as_ref().map(|l| l.parts.len()));
    lines
}

/// The land along a line as it's generated: every section its pieces are in,
/// down to the ground.
fn world_along(reg: &ShapeRegistry, wg: &WorldGen, line: &Line) -> World {
    let mut all = BTreeSet::new();
    let section = |v: i64| v.div_euclid(SIZE) as i32;
    for p in &line.parts {
        // (A station's as high and deep as what's by its track.)
        let r = p.ground().grown(150);
        for z in section(r.z.0)..=section(r.z.1) {
            for x in section(r.x.0)..=section(r.x.1) {
                let (sx, sz) = (x as i64 * SIZE, z as i64 * SIZE);
                let ground = (0..=4)
                    .flat_map(|j| (0..=4).map(move |i| (sx + i * SIZE / 4, sz + j * SIZE / 4)))
                    .map(|(x, z)| wg.surface_height(x, z))
                    .min()
                    .unwrap();
                let low = ground.min(p.y) - 60;
                for y in section(low)..=section(p.y + 200) {
                    all.insert((y, z, x));
                }
            }
        }
    }
    let mut world = World::new();
    for (y, z, x) in all {
        let pos = SectionPos(IVec3::new(x, y, z));
        for (_, b) in wg.generate(reg, pos).iter() {
            let brick = Brick {
                kind: b.kind,
                pos: pos.origin() + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            };
            if world.place(reg, brick).is_err() {
                let shape = reg.get(b.kind.shape).unwrap();
                let mut there = Vec::new();
                let all = shape.placed_bounds(b.orient).to_world(brick.pos);
                world.query(reg, all, |_, b| there.push(b));
                panic!("{brick:?} is in the way of one of {there:?}");
            }
        }
    }
    world
}

/// Ride a generated line from one buffer to the other over the track that's
/// in the land: each piece goes on from the last without a gap or a kink, and
/// nothing stands or hangs where a train goes, with somebody sitting on it.
/// All of it is held up by the ground.
#[test]
fn a_train_can_ride_every_line_from_end_to_end() {
    let reg = ShapeRegistry::builtin();
    let rails = Rails::new(&reg);
    let (mut bridges, mut tunnels, mut ramps, mut bends) = (0, 0, 0, 0);
    for seed in SEEDS {
        let wg = WorldGen::new(seed, &reg);
        for l in lines_of(seed).iter().take(3) {
            let line = l.as_ref().as_ref().unwrap();
            let world = world_along(&reg, &wg, line);
            tunnels += line.tunnels.len();
            let mut held = Vec::new();
            let mut end: Option<Way> = None;
            for (k, p) in line.parts.iter().enumerate() {
                let corner = p.bed();
                let at = I64Vec3::new(corner.x.0, p.y, corner.z.0);
                let what = format!("piece {k} of seed {seed}, {p:?}");
                let mut found = Vec::new();
                let here = WorldBox {
                    min: at,
                    max: at + I64Vec3::new(320, 8, 320),
                };
                world.query(&reg, here, |_, b| {
                    if b.pos == at && rails.of(b.kind.shape) == Some(p.rail) {
                        found.push(b);
                    }
                });
                let [brick] = found[..] else {
                    panic!("{what} isn't there");
                };
                held.push(brick);
                let track = Track::of(&reg, p.rail, &brick).expect("it lies on its feet");
                let way = p.rail.lines()[0];
                // (Whichever of its ends goes on from there.)
                let on = |back: bool, s: f64| {
                    let mut w = track.way(way, if back { way.long() - s } else { s });
                    w.along *= if back { -1.0 } else { 1.0 };
                    w
                };
                let goes_on = |back: &bool| {
                    let begins = on(*back, 0.0);
                    end.is_none_or(|e| {
                        e.at.distance(begins.at) < 1e-6 && e.along.dot(begins.along) > 0.999_999
                    })
                };
                // (The first has the buffer behind it.)
                let back = [false, true].into_iter().find(goes_on);
                let back = back.unwrap_or_else(|| panic!("{what} doesn't go on from {end:?}"));
                let steps = (way.long() / 20.0).ceil();
                // (The buffers are at the very ends of it.)
                for i in 1..steps as i32 {
                    let w = on(back, way.long() * i as f64 / steps);
                    clear(&reg, &world, &rails, w, &what);
                }
                end = Some(on(back, way.long()));
                bridges += usize::from(matches!(p.on, On::Bridge { .. }));
                ramps += usize::from(p.rail == Rail::Ramp);
                bends += usize::from(p.rail == Rail::Wide);
            }
            // Stations, piers and tunnels as well.
            for (pos, section) in world.sections() {
                for (_, b) in section.iter() {
                    let at = pos.origin() + b.pos.get().as_i64vec3();
                    // (Not what's deep under it.)
                    let on = |r: Rect, y: i64| r.out(at.x, at.z) == 0 && at.y >= y - 2 * COURSE;
                    let ours = (line.parts.iter()).any(|p| on(p.ground(), p.y))
                        || (line.stations.iter()).any(|s| on(s.ground(), s.land()));
                    if ours && !b.flags.contains(BrickFlags::NATURAL) {
                        held.push(Brick {
                            kind: b.kind,
                            pos: at,
                            orient: b.orient,
                            flags: b.flags,
                            state: b.state,
                        });
                    }
                }
            }
            let falling = connect::unsupported(&reg, &world, &held);
            assert!(falling.is_empty(), "seed {seed}: {:?} falls", falling[0][0]);
        }
    }
    let all = (bridges, tunnels, ramps, bends);
    assert!(
        bridges > 40 && tunnels > 0 && ramps > 20 && bends > 8,
        "{all:?}"
    );
}

/// Nothing is where a train goes by at `way`: as wide as its wheels are, and
/// as high as who sits on it.
fn clear(reg: &ShapeRegistry, world: &World, rails: &Rails, way: Way, what: &str) {
    for (out, up) in [(-48.0, 12), (-30.0, 20), (0.0, 20), (30.0, 20), (48.0, 12)] {
        let p = (way.at + way.left() * out).floor().as_i64vec3();
        let min = p + I64Vec3::Y * up;
        let room = WorldBox {
            min,
            // (Standing on the seat, even.)
            max: p + I64Vec3::new(1, 108, 1),
        };
        world.query(reg, room, |_, b| {
            let shape = reg.get(b.kind.shape).expect("a shape that's there");
            let hit = (shape.placed_boxes(b.orient))
                .map(|x| x.to_world(b.pos))
                .any(|x| x.min.cmplt(room.max).all() && x.max.cmpgt(room.min).all());
            let track = rails.of(b.kind.shape).is_some();
            assert!(!hit || track, "{b:?} is in a train's way on {what}");
        });
    }
}

/// Whoever asks first: planned again it's the same line, and an area's pieces
/// are those of its parts.
#[test]
fn a_line_is_the_same_however_its_asked_for() {
    let reg = ShapeRegistry::builtin();
    let seed = SEEDS[0];
    let wg = WorldGen::new(seed, &reg);
    let mut planned = 0;
    for (cx, cz) in (-4..=4).flat_map(|z| (-4..=4).map(move |x| (x, z))) {
        let Some(pair) = network::pair(seed, cx, cz) else {
            continue;
        };
        let twice = [(); 2].map(|()| route::plan(seed, &pair));
        let [a, b] = twice.map(|l| l.map(|l| format!("{:?}{:?}", l.parts, l.stations)));
        assert_eq!(a, b);
        planned += usize::from(a.is_some());
    }
    assert!(planned > 2, "{planned}");
    let lines = lines_of(seed);
    let line = lines[0].as_ref().as_ref().unwrap();
    for p in line.parts.iter().step_by(7) {
        let r = p.ground().grown(100);
        let pieces = |x: Range, z: Range| {
            let mut out = Vec::new();
            for_each(&wg, x, z, |p| {
                let inside = (x.0..x.1).contains(&p.0.x) && (z.0..z.1).contains(&p.0.z);
                if inside {
                    out.push((p.0.to_array(), p.1, p.3.0));
                }
            });
            out.sort_unstable_by_key(|p| (p.0, p.1.0, p.2));
            out
        };
        let whole = pieces(r.x, r.z);
        let (mx, mz) = ((r.x.0 + r.x.1) / 2, (r.z.0 + r.z.1) / 2);
        let mut parts = Vec::new();
        for x in [(r.x.0, mx), (mx, r.x.1)] {
            for z in [(mz, r.z.1), (r.z.0, mz)] {
                parts.extend(pieces(x, z));
            }
        }
        parts.sort_unstable_by_key(|p| (p.0, p.1.0, p.2));
        assert!(!whole.is_empty() && whole == parts);
    }
}

/// What the land, rivers and roads are to lines: they run over roads with
/// room for who's on them, and no bank of theirs is in a river.
#[test]
fn lines_keep_over_roads_and_out_of_rivers() {
    let mut crossed = 0;
    for seed in [1, 2, 7, 54, 55, 99] {
        for l in lines_of(seed) {
            let line = l.as_ref().as_ref().unwrap();
            for p in &line.parts {
                let r = p.ground();
                for (x, z) in [(r.x.0, r.z.0), (r.x.1 - 1, r.z.1 - 1), p.at] {
                    let river = crate::rivers::at(seed, x as f64, z as f64);
                    let wet = river.is_some_and(|r| r.off < r.width);
                    let built = adjust(seed, x, z, 0) == p.land(x, z);
                    assert!(!wet || p.on != On::Ground, "{p:?} at {x} {z}, {built}");
                }
                if p.rail == Rail::Wide || p.on == On::Tunnel {
                    continue;
                }
                let (line, along) = if step(p.dir).0 != 0 {
                    ((true, p.at.1), r.x)
                } else {
                    ((false, p.at.0), r.z)
                };
                let roads = crate::roads::crossings(seed, line, along, 300);
                for c in roads.expect("no road's in its way") {
                    assert!(p.y - DECK - c.h >= 11 * COURSE, "{p:?} over {c:?}");
                    crossed += 1;
                }
            }
        }
    }
    assert!(crossed > 3, "{crossed}");
}
