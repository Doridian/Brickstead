use std::sync::Mutex;
use std::time::Instant;

use brickstead_common::layer::Layer;
use glam::{DVec3, I64Vec3};

use super::*;
use crate::jobs;

/// How many sections and quads it would leave out in a few places. Run with
/// `cargo test --release -p brickstead-client -- --ignored --nocapture
/// what_would_be_hidden`.
#[test]
#[ignore]
fn what_would_be_hidden() {
    let at = |x: i64, y: i64, z: i64| I64Vec3::new(x, y, z);
    let places = [
        ("open land", 1, Layer::Ground, at(0, -1, 0)),
        ("a town", 1, Layer::Ground, at(600, -1, 600)),
        ("a city", 1, Layer::Ground, at(-30_000, -1, -52_000)),
        ("a tunnel", 55, Layer::Ground, at(-35_840, 340, -44_660)),
        ("in the depths", 54, Layer::Hell, at(0, 0, 0)),
        ("the deep", 54, Layer::Ground, at(0, -1500, 0)),
        ("the backrooms", 54, Layer::Rooms(-20), at(0, 0, 0)),
    ];
    for (name, seed, layer, at) in places {
        let ctx = jobs::context(seed, &[]);
        let (wg, reg) = (&ctx.wg, &ctx.reg);
        let r = 7;
        let mid = SectionPos::containing(at).0;
        let mut todo = Vec::new();
        for x in mid.x - r - 1..=mid.x + r + 1 {
            for z in mid.z - r - 1..=mid.z + r + 1 {
                let (lo, hi) = match layer {
                    Layer::Ground if at.y > -1000 => wg.column_bounds(x, z),
                    Layer::Ground => (mid.y - 4, mid.y + 4),
                    _ => layer.span(),
                };
                todo.extend((lo..=hi).map(|y| SectionPos(IVec3::new(x, y, z))));
            }
        }
        let world = Mutex::new(World::new());
        let each = |f: &(dyn Fn(SectionPos) + Sync)| {
            std::thread::scope(|s| {
                for k in 0..16 {
                    let todo = &todo;
                    s.spawn(move || todo.iter().skip(k).step_by(16).for_each(|p| f(*p)));
                }
            })
        };
        each(&|p| {
            let s = wg.generate(reg, p);
            world.lock().unwrap().insert_section(p, s);
        });
        let world = world.into_inner().unwrap();
        let known = Mutex::new((Map::default(), Map::default(), 0.0));
        each(&|p| {
            let start = Instant::now();
            let j = sight(reg, &world, p).joins;
            let took = start.elapsed().as_secs_f64() * 1000.0;
            let quads = crate::mesh::mesh_section_with(reg, &world, p, true)
                .quads
                .len();
            let mut k = known.lock().unwrap();
            k.0.insert(p, j);
            k.1.insert(p, quads);
            k.2 += took;
        });
        let (joined, quads, took) = known.into_inner().unwrap();
        let y = match (layer, at.y) {
            (Layer::Ground, -1) => {
                let top = wg.surface_height(at.x, at.z);
                top + 60
            }
            (Layer::Ground, y) => y,
            _ => (layer.span().0 as i64 * 2 + 1) * SECTION_SIZE as i64 / 2,
        };
        let eye = SectionPos::containing(at.with_y(y));
        let drawn: Vec<_> = quads.iter().filter(|(_, q)| **q > 0).collect();
        let lo = todo.iter().fold(IVec3::MAX, |m, p| m.min(p.0));
        let hi = todo.iter().fold(IVec3::MIN, |m, p| m.max(p.0)).max(eye.0);
        let start = Instant::now();
        let seen = Seen::from(eye, (lo, hi), |p| {
            joined.get(&p).copied().unwrap_or(Joins::OPEN)
        });
        let search = start.elapsed().as_secs_f64() * 1000.0;
        let left: Vec<_> = drawn.iter().filter(|(p, _)| seen.has(**p)).collect();
        let sum = |all: &mut dyn Iterator<Item = usize>| all.sum::<usize>();
        println!(
            "{name}: {} of {} meshes left, {} of {} k quads; {:.3} ms a section, search {search:.2} ms",
            left.len(),
            drawn.len(),
            sum(&mut left.iter().map(|(_, q)| **q)) / 1000,
            sum(&mut drawn.iter().map(|(_, q)| **q)) / 1000,
            took / todo.len() as f64,
        );
    }
}

/// Rays from all about a section, at random, till they meet something: every
/// section they get to has to be among those seen.
#[test]
fn whatever_a_ray_gets_to_is_seen() {
    let places = [
        // (A tunnel, a city's streets, the depths and the backrooms.)
        (55, IVec3::new(-56, 0, -70), (-1, 1)),
        (1, IVec3::new(-47, 0, -82), (0, 2)),
        (54, IVec3::new(0, Layer::Hell.span().0 + 3, 0), (-2, 2)),
        (54, IVec3::new(0, Layer::Rooms(-20).span().0, 0), (0, 0)),
    ];
    for (seed, eye, (down, up)) in places {
        let ctx = jobs::context(seed, &[]);
        let reg = &ctx.reg;
        const R: i32 = 3;
        let (lo, hi) = (eye + IVec3::new(-R, down, -R), eye + IVec3::new(R, up, R));
        let mut world = World::new();
        // (With those whose bricks reach in.)
        for x in lo.x - 1..=hi.x {
            for z in lo.z - 1..=hi.z {
                for y in lo.y - 1..=hi.y {
                    let p = SectionPos(IVec3::new(x, y, z));
                    world.insert_section(p, ctx.wg.generate(reg, p));
                }
            }
        }
        let mut cells = Map::default();
        for x in lo.x..=hi.x {
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    let p = SectionPos(IVec3::new(x, y, z));
                    cells.insert(p, filled(reg, &world, p));
                }
            }
        }
        let seen = Seen::from(SectionPos(eye), (lo, hi), |p| {
            flooded(&mut cells[&p].clone())
        });
        let size = SECTION_SIZE as f64;
        let mut n = 0x9e37_79b9_7f4a_7c15u64;
        let mut any = || {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            (n >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut got = Map::default();
        for _ in 0..20_000 {
            let mut at =
                eye.as_dvec3() * size + glam::DVec3::new(any(), any(), any()) * (size - 0.01);
            let dir = (glam::DVec3::new(any(), any(), any()) - 0.5).normalize() * 1.7;
            loop {
                let p = SectionPos::containing(at.floor().as_i64vec3());
                let Some(there) = cells.get(&p) else { break };
                let c = (at - p.origin().as_dvec3()).floor().as_ivec3() / WIDTH;
                if there[row(c.y as usize, c.z as usize)] >> c.x & 1 != 0 {
                    break;
                }
                *got.entry(p).or_insert(0) += 1;
                at += dir;
            }
        }
        for p in got.keys() {
            assert!(seen.has(*p), "{p:?} from {eye:?} in {seed}");
        }
        assert!(got.len() > 1);
    }
}

#[test]
fn a_wall_hides_whats_behind_it_until_theres_a_hole() {
    // (Nothing to be seen from side to side along x.)
    let mut wall = Joins::SHUT;
    wall.join(1);
    wall.join(2 | 4 | 8 | 16 | 32);
    let at = |x: i32| SectionPos(IVec3::new(x, 0, 0));
    let mut hiding = Hiding::default();
    let all: Vec<_> = (0..5).map(at).collect();
    let shut = Sight {
        joins: wall,
        ..Default::default()
    };
    hiding.show(at(2), shut);
    hiding.look(Some(at(0)), all.iter(), |_| false);
    let shown = |h: &Hiding| all.iter().map(|p| h.shows(*p)).collect::<Vec<_>>();
    assert_eq!(shown(&hiding), [true, true, true, false, false]);
    // What reaches out of the hidden one is seen where it gets to.
    let far = Sight {
        reaches: 1,
        ..Default::default()
    };
    hiding.show(at(3), far);
    hiding.look(Some(at(4)), all.iter(), |_| false);
    assert_eq!(shown(&hiding), [false, false, true, true, true]);
    // A hole shows in the next frame.
    hiding.show(at(2), Sight::default());
    hiding.look(Some(at(4)), all.iter(), |_| false);
    assert_eq!(shown(&hiding), [true; 5]);
    // What closes it may take a few.
    hiding.show(at(2), shut);
    for _ in 0..=LATER + 1 {
        hiding.look(Some(at(4)), all.iter(), |_| false);
    }
    assert!(!hiding.shows(at(1)));
    // Past the sections there are, one sees by the sides one can get to.
    let far = |h: &Hiding, lo: i32, hi: i32| {
        let at = |x: i32| DVec3::new(x as f64 + 0.5, 0.5, 0.5) * SECTION_SIZE as f64;
        h.shows_far(at(lo), at(hi))
    };
    assert!(far(&hiding, 9, 9) && far(&hiding, 3, 3));
    assert!(!far(&hiding, -9, -9) && !far(&hiding, 0, 1));
    // In the midst of rock there's no telling.
    hiding.look(None, all.iter(), |_| false);
    assert_eq!(shown(&hiding), [true; 5]);
}

#[test]
fn sections_very_far_apart_take_no_room_and_all_are_shown() {
    let eye = SectionPos(IVec3::ZERO);
    let near = SectionPos(IVec3::new(3, 0, 0));
    for far in [IVec3::splat(3000), IVec3::MAX, IVec3::MIN] {
        let mut hiding = Hiding::default();
        // Nothing but rock: none of it would be seen.
        hiding.look(Some(eye), [near].iter(), |_| true);
        assert!(!hiding.shows(near));
        hiding.stale = Some(LATER);
        hiding.look(Some(eye), [near, SectionPos(far)].iter(), |_| true);
        assert!(hiding.seen.is_none() && hiding.shows(near));
    }
}
