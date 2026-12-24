use std::collections::HashMap;

use super::*;
use crate::SIZE;
use crate::realms::hell_ground;
use superbrick_common::lattice::SectionPos;
use superbrick_common::section::BrickFlags;
use superbrick_common::world::{Brick, World};

const SEED: u64 = 55;

/// The districts of ruined cities round the middle of the world.
fn districts() -> Vec<Arc<District>> {
    districts_in(site(SEED), (-1200, 1200), (-1200, 1200))
}

/// One place of each sort (units).
fn places() -> HashMap<String, (i64, i64)> {
    let mut out = HashMap::new();
    for d in districts() {
        let mut add = |what: String, (x, z): (i64, i64)| {
            out.entry(what).or_insert((x * STUD, z * STUD));
        };
        for b in &d.blocks {
            if matches!(b.used, Use::Square(_)) {
                add("Square".into(), b.at.middle());
            }
            for l in &b.lots {
                let fallen = Fate::of(SEED, l).crown(DVec2::new(
                    ((l.at.x + l.at.w / 2) * STUD) as f64,
                    ((l.at.z + l.at.d / 2) * STUD) as f64,
                )) < 170.0;
                add(
                    format!("{:?}{}", l.what, ["", ", fallen"][fallen as usize]),
                    l.at.middle(),
                );
            }
        }
        if d.frame().crossing.is_some() {
            add("Crossing".into(), d.crossing().middle());
        }
        for s in streets(&d).filter(|s| s.is_live(s.len() / 2)) {
            add(
                format!("street {}", s.width()),
                s.place(s.len() / 2, s.width() / 2),
            );
        }
    }
    out
}

/// What there is round one place of each sort fits together, and nothing of
/// it hangs in the air.
#[test]
fn every_part_of_a_ruined_city_stands() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let places = places();
    for what in [
        "Tower", "Offices", "House", "Square", "Crossing", "street 8",
    ] {
        assert!(places.contains_key(what), "no {what}: {places:?}");
    }
    for (what, (x, z)) in places {
        let mut world = World::new();
        let ground = hell_ground(SEED, x, z).land;
        let lowest = (ground - 200).div_euclid(SIZE) as i32;
        let of = |v: i64| v.div_euclid(SIZE) as i32;
        for y in lowest..lowest + 5 {
            for (i, j) in (0..9).map(|k| (k % 3 - 1, k / 3 - 1)) {
                let pos = SectionPos(glam::IVec3::new(of(x) + i, y, of(z) + j));
                world.insert_section(pos, wg.generate(&reg, pos));
            }
        }
        let mut built: Vec<Brick> = Vec::new();
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let p = pos.origin() + b.pos.get().as_i64vec3();
                let brick = Brick {
                    kind: b.kind,
                    pos: p,
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                };
                let near = (p.x - x).abs() < 450 && (p.z - z).abs() < 450;
                if near && !b.flags.contains(BrickFlags::NATURAL) {
                    let over = world.overlapping(&reg, &brick);
                    assert!(over.len() <= 1, "{what}: {over:?}");
                    built.push(brick);
                }
            }
        }
        let loose = superbrick_common::connect::unsupported(&reg, &world, &built);
        let what = |g: &Vec<Brick>| (reg.get(g[0].kind.shape).unwrap().name.clone(), g[0].pos);
        assert!(
            loose.is_empty(),
            "{} loose of {} at {x}, {z}: {:?}",
            loose.len(),
            built.len(),
            loose.iter().take(5).map(what).collect::<Vec<_>>()
        );
    }
}

/// From afar a building stands about as high as it does from near by.
#[test]
fn ruins_are_as_high_from_afar() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut off = Vec::new();
    let all = districts();
    let lots = all.iter().flat_map(|d| &d.blocks).filter(|b| b.built());
    for b in lots.take(60) {
        let built = wreck::build(&wg, &reg, b);
        for l in &b.lots {
            let highest = |tops: &mut dyn Iterator<Item = (I64Vec3, i64)>| {
                let mine = tops.filter(|(p, _)| l.at.holds(studs(p.x), studs(p.z)));
                mine.map(|(_, top)| top - l.y).max().unwrap_or(0)
            };
            let near = highest(&mut built.iter().map(|p| (p.0, p.0.y)));
            let (x, z) = (l.at.x * STUD, l.at.z * STUD);
            let mut parts = Vec::new();
            let area = ((x, x + l.at.w * STUD), (z, z + l.at.d * STUD));
            masses(SEED, area.0, area.1, 80, |m| parts.push(m));
            let far = highest(&mut parts.iter().map(|m| ((m.min + m.max) / 2, m.max.y)));
            off.push((near - far).abs());
        }
    }
    off.sort_unstable();
    let (half, most) = (off[off.len() / 2], off[off.len() * 9 / 10]);
    assert!(off.len() > 50, "only {}", off.len());
    assert!(half <= STOREY && most <= 3 * STOREY, "{half}, {most}");
}

/// Every city below has what makes it one: cars, glowing cracks, iron that
/// grows, and some houses on fire.
#[test]
fn cities_below_burn_and_are_grown_over() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (mut cars, mut fires, mut limbs, mut cracks) = (0, 0, 0, 0);
    for d in districts() {
        let litter = street::litter(&wg, &reg, &d);
        cars += litter.iter().filter(|p| p.3 == colour::ASPHALT).count();
        let lots = d.blocks.iter().flat_map(|b| &b.lots);
        fires += lots.filter(|l| Fate::of(SEED, l).burning).count();
        let of = |from: i64, long: i64| (from * STUD, (from + long) * STUD);
        roots(SEED, of(d.at.x, d.at.w), of(d.at.z, d.at.d), |_| limbs += 1);
        for s in streets(&d) {
            for t in 0..s.len() {
                let (x, z) = s.place(t, s.width() / 2);
                let g = ground(SEED, x * STUD + 5, z * STUD + 5, false);
                cracks += g.is_some_and(|g| g.top == colour::MAGMA) as usize;
            }
        }
    }
    let found = [cars, fires, limbs, cracks];
    assert!(found.iter().all(|&n| n > 30), "{found:?}");
}
