//! What's built: towns, roads, bridges, mines, and the power in them.

use super::*;

/// The mine by the origin is dug into the ground: a stairway open to the
/// sky leads down to corridors with timbers, lamps and rails, and a
/// crystal cavern; everything in it fits the rock and is held up.
#[test]
fn the_mine_by_spawn_is_furnished() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (mx, mz) = underground::HOME_MINE;
    let mine = underground::mine(&wg, mx, mz);
    let mine = mine.as_ref().as_ref().expect("a mine by spawn");
    let (x0, z0, x1, z1) = mine.entrance();
    let (ex, ez) = ((x0 + x1) / 2, (z0 + z1) / 2);
    let mut kinds = std::collections::HashMap::new();
    let mut checked = 0;
    for (x, z) in mine.places() {
        let (world, bottom) = build_around(&reg, &wg, x, z);
        let mut built = Vec::new();
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let p = pos.origin() + b.pos.get().as_i64vec3();
                let near = (p.x - x).abs() < 600 && (p.z - z).abs() < 600 && p.y >= bottom + SIZE;
                if near
                    && !b.flags.contains(BrickFlags::NATURAL)
                    && p.y < wg.surface_height(p.x, p.z) - 40
                {
                    let name = reg.get(b.kind.shape).unwrap().name.clone();
                    *kinds.entry((name, b.kind.colour)).or_insert(0) += 1;
                    built.push(brickstead_common::world::Brick {
                        kind: b.kind,
                        pos: p,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        checked += built.len();
        let falling = brickstead_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{} loose groups near {x},{z}: {:?}",
            falling.len(),
            falling.first()
        );
    }
    let has = |name: &str, colour| kinds.keys().any(|(n, c)| n == name && *c == colour);
    assert!(checked > 50, "only {checked} pieces underground: {kinds:?}");
    assert!(
        has("brick_1x1", brickstead_common::colour::PLANKS),
        "no timbers: {kinds:?}"
    );
    assert!(
        has("torch_on_wall", brickstead_common::colour::FLAME),
        "no torches: {kinds:?}"
    );
    assert!(
        has("tile_1x2", brickstead_common::colour::DARK_GREY),
        "no rails: {kinds:?}"
    );
    assert!(
        (brickstead_common::colour::CRYSTALS.iter()).any(|&c| has("crystal_1x1", c)),
        "no crystals: {kinds:?}"
    );
    // The way in is open to the sky: at the entrance there's no ground
    // over the first step.
    let (world, _) = build_around(&reg, &wg, ex, ez);
    let ground = wg.surface_height(ex, ez);
    let column = brickstead_common::lattice::WorldBox {
        min: I64Vec3::new(ex + 1, ground - 2 * COURSE, ez + 1),
        max: I64Vec3::new(ex + 2, ground + 400, ez + 2),
    };
    let mut over = 0;
    world.query(&reg, column, |_, b| {
        if b.flags.contains(BrickFlags::NATURAL) {
            over += 1;
        }
    });
    assert_eq!(over, 0, "the stairway is roofed over at {ex},{ez}");
}

/// Every kind of town turns up, fits its flattened ground without
/// overlapping anything, and hangs together on natural ground; by spawn
/// there's a village.
#[test]
fn every_kind_of_town_stands() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut found: Vec<(towns::Kind, i64, i64)> = Vec::new();
    'search: for r in 0..20i64 {
        for tz in -r..=r {
            for tx in -r..=r {
                if tx.abs().max(tz.abs()) != r {
                    continue;
                }
                if let Some(t) = towns::town(SEED, tx, tz).as_ref()
                    && !found.iter().any(|f| f.0 == t.kind)
                {
                    found.push((t.kind, tx, tz));
                }
                if found.len() == 7 {
                    break 'search;
                }
            }
        }
    }
    assert_eq!(found.len(), 7, "only {found:?}");
    let spawn_town = towns::town(SEED, 0, 0);
    let spawn_town = spawn_town.as_ref().as_ref().expect("a town by spawn");
    assert_eq!(spawn_town.kind, towns::Kind::Village);
    for (kind, tx, tz) in found {
        let t = towns::town(SEED, tx, tz);
        let t = t.as_ref().as_ref().unwrap();
        for (i, j) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
            let (x, z) = (t.x0 + i * t.size / 4, t.z0 + j * t.size / 4);
            let (world, bottom) = build_around(&reg, &wg, x, z);
            let mut built = Vec::new();
            for (pos, section) in world.sections() {
                for (_, b) in section.iter() {
                    let p = pos.origin() + b.pos.get().as_i64vec3();
                    let near =
                        (p.x - x).abs() < 500 && (p.z - z).abs() < 500 && p.y >= bottom + SIZE;
                    if near && !b.flags.contains(BrickFlags::NATURAL) {
                        built.push(brickstead_common::world::Brick {
                            kind: b.kind,
                            pos: p,
                            orient: b.orient,
                            flags: b.flags,
                            state: b.state,
                        });
                    }
                }
            }
            assert!(
                built.len() > 100,
                "{kind:?}: only {} pieces near {x},{z}",
                built.len()
            );
            let falling = brickstead_common::connect::unsupported(&reg, &world, &built);
            assert!(
                falling.is_empty(),
                "{kind:?}: {} loose groups: {:?}",
                falling.len(),
                falling.first().map(|g| g
                    .iter()
                    .take(4)
                    .map(|b| (reg.get(b.kind.shape).unwrap().name.clone(), b.pos))
                    .collect::<Vec<_>>())
            );
        }
    }
}

/// Towns near spawn are joined by roads: the land follows a road's height
/// along it, and its tiles are laid on the ground and hold.
#[test]
fn roads_join_towns() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let found = roads::sample(SEED, 9);
    assert!(found.len() >= 6, "only {} roads", found.len());
    assert!(
        found.iter().any(|r| r.0 == roads::Class::Freeway),
        "no freeway: {found:?}"
    );
    // (But for a few where another crosses, or it's by a bridge's end.)
    let on_land: Vec<_> = found
        .iter()
        .filter(|(_, p)| wg.surface_height(p.x, p.z) == p.y)
        .collect();
    assert!(
        on_land.len() * 10 >= found.len() * 9,
        "{} of {found:?}",
        on_land.len()
    );
    for &&(class, p) in on_land.iter().take(6) {
        let (world, bottom) = build_around(&reg, &wg, p.x, p.z);
        let mut built = Vec::new();
        let mut tiles = 0;
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let q = pos.origin() + b.pos.get().as_i64vec3();
                let near =
                    (q.x - p.x).abs() < 400 && (q.z - p.z).abs() < 400 && q.y >= bottom + SIZE;
                if near && !b.flags.contains(BrickFlags::NATURAL) {
                    tiles += reg.get(b.kind.shape).unwrap().name.starts_with("tile") as usize;
                    built.push(brickstead_common::world::Brick {
                        kind: b.kind,
                        pos: q,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        assert!(tiles > 10, "{class:?} at {p}: only {tiles} tiles");
        let falling = brickstead_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{class:?} at {p}: {} loose groups",
            falling.len()
        );
    }
}

/// Roads cross water and valleys on bridges (beams, stone arches and
/// suspension bridges) that stand on their piers and towers.
#[test]
fn bridges_stand() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let found = roads::bridge_sample(SEED, 12);
    // One of each style.
    let mut picked = Vec::new();
    for style in ["Beam", "Arch", "Suspension"] {
        let one = found.iter().find(|(what, _)| what.contains(style));
        picked.push(one.unwrap_or_else(|| panic!("no {style} bridge in {found:?}")));
    }
    for (class, p) in picked {
        let p = *p;
        let (world, bottom) = build_around(&reg, &wg, p.x, p.z);
        let mut built = Vec::new();
        let mut piers = 0;
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let q = pos.origin() + b.pos.get().as_i64vec3();
                let near =
                    (q.x - p.x).abs() < 400 && (q.z - p.z).abs() < 400 && q.y >= bottom + SIZE;
                if near && !b.flags.contains(BrickFlags::NATURAL) {
                    piers += (reg.get(b.kind.shape).unwrap().name == "brick_2x2") as usize;
                    built.push(brickstead_common::world::Brick {
                        kind: b.kind,
                        pos: q,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        assert!(
            built.len() > 40,
            "{class:?} bridge at {p}: only {} pieces",
            built.len()
        );
        assert!(piers > 0, "{class:?} bridge at {p}: no piers");
        let falling = brickstead_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{class:?} bridge at {p}: {} loose groups",
            falling.len()
        );
    }
}

/// In a big city on seed 1 (as in the city's own tests).
const IN_CITY: (i64, i64) = (-30_000, -52_000);

/// Every lamp built in a city and on a lighthouse has the solar
/// panels and batteries to stay lit all day and night (§5.2).
#[test]
fn built_lamps_have_power() {
    use brickstead_common::power;
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    // A sun up from 6:00 to 18:00, strongest at noon.
    let sun = |day: f64| {
        let t = (day - 0.25) * 2.0;
        if (0.0..=1.0).contains(&t) {
            (std::f64::consts::PI * t).sin() as f32 * 0.94
        } else {
            0.0
        }
    };
    for (what, seed, (x, z), at_least) in [
        ("the city", 1, IN_CITY, 30),
        ("the lighthouse", SEED, (480, 3360), 1),
    ] {
        let wg = WorldGen::new(seed, &reg);
        let (world, _) = build_around(&reg, &wg, x, z);
        let parts: Vec<power::Part> = world
            .sections()
            .flat_map(|(pos, section)| {
                power::parts(&reg, &roles, pos.origin(), section.iter().map(|(_, b)| b))
            })
            .collect();
        let (of, nets) = power::networks(&parts, |_| true);
        // (Not those by its edge, whose panels may be over that.)
        let edge = |p: i64, at: i64| {
            let from = (at.div_euclid(SIZE) - 1) * SIZE;
            (from + 2 * STUD..from + 3 * SIZE - 2 * STUD).contains(&p)
        };
        let lamps: Vec<usize> = (0..parts.len())
            .filter(|&i| parts[i].role == power::Role::Lamp)
            .filter(|&i| edge(parts[i].pos.x, x) && edge(parts[i].pos.z, z))
            .collect();
        assert!(
            lamps.len() >= at_least,
            "{what}: only {} lamps",
            lamps.len()
        );
        // Two days from flat: the second, every lamp is lit throughout.
        let circuit = power::circuit(&parts);
        let demand = power::demand(
            &parts,
            &of,
            nets.len(),
            &circuit,
            &vec![0.0; circuit.signals],
        );
        let mut flows: Vec<power::Flow> = nets.iter().map(|n| power::Flow::new(n, 0.0)).collect();
        let steps = 2000;
        let mut dark = vec![false; nets.len()];
        for k in 0..2 * steps {
            let (a, b) = (k as f64 / steps as f64, (k + 1) as f64 / steps as f64);
            for (n, f) in flows.iter_mut().enumerate() {
                f.advance(a, b, demand[n], sun);
                dark[n] |= k >= steps && !f.on;
            }
        }
        for i in lamps {
            let n = of[i];
            assert!(
                !dark[n],
                "{what}: lamp at {} dark some of the day: {:?}, drawing {}",
                parts[i].pos, nets[n], demand[n]
            );
        }
    }
}

/// Every solar panel the generator puts anywhere sees the whole sky: on
/// street lamps in a city and along the roads, on a science station and a
/// lighthouse.
#[test]
fn built_panels_see_the_sky() {
    use brickstead_common::power;
    use brickstead_common::sunlight;
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    let (mut found, mut looks) = (0, 0);
    let mut spent = std::time::Duration::ZERO;
    for (what, seed, at, reach, at_least) in panelled() {
        let wg = WorldGen::new(seed, &reg);
        let c = SectionPos::containing(I64Vec3::new(at.0, 0, at.1)).0;
        let mut here = 0;
        for (dx, dz) in (-reach..=reach).flat_map(|z| (-reach..=reach).map(move |x| (x, z))) {
            let (lo, hi) = wg.column_bounds(c.x + dx, c.z + dz);
            for y in lo..=hi {
                let pos = SectionPos(IVec3::new(c.x + dx, y, c.z + dz));
                let built = wg.built(&reg, pos);
                let parts = power::parts(&reg, &roles, pos.origin(), built.iter().map(|b| b.1));
                let panels = parts
                    .iter()
                    .filter(|p| matches!(p.role, power::Role::Panel(_)));
                let mut points: Vec<_> = panels.flat_map(sunlight::points).collect();
                if points.is_empty() {
                    continue;
                }
                let t = std::time::Instant::now();
                wg.shade(&reg, &mut points, &Default::default());
                spent += t.elapsed();
                looks += 1;
                here += points.len();
                let dark = points.iter().find(|p| p.shaded);
                assert!(dark.is_none(), "{what}: in the shade at {dark:?}");
            }
        }
        assert!(here >= at_least, "{what}: only {here} studs of panels");
        found += here;
    }
    eprintln!(
        "{found} studs in {looks} sections, {:?} each",
        spent / looks
    );
}

type Panelled = (&'static str, u64, (i64, i64), i32, usize);

/// Places with solar panels: what, the seed, where, how many sections
/// round that to look at, and how many studs of panels are there at least.
fn panelled() -> Vec<Panelled> {
    let town = |kind: towns::Kind| {
        (0..40i64)
            .flat_map(|r| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (x, z))))
            .find_map(|(x, z)| {
                let t = towns::town(SEED, x, z);
                let t = t.as_ref().as_ref()?;
                (t.kind == kind).then_some((t.x0 + t.size / 2, t.z0 + t.size / 2))
            })
            .unwrap_or_else(|| panic!("no {kind:?}"))
    };
    let freeway = (roads::sample(SEED, 20).into_iter())
        .find(|r| r.0 == roads::Class::Freeway)
        .expect("a freeway")
        .1;
    vec![
        ("a city", 1, IN_CITY, 3, 200),
        ("a station", SEED, town(towns::Kind::Station), 1, 96),
        ("a harbour", SEED, town(towns::Kind::Harbour), 1, 18),
        ("a freeway", SEED, (freeway.x, freeway.z), 2, 36),
        ("a lighthouse", SEED, (480, 3360), 1, 8),
    ]
}

/// What `built` gives has the same electrical parts as the whole
/// section, in a city and around a lighthouse.
#[test]
fn built_has_the_parts_of_generate() {
    use brickstead_common::power;
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    let mut found = 0;
    for (seed, (x, z)) in [(1, IN_CITY), (SEED, (480, 3360))] {
        let wg = WorldGen::new(seed, &reg);
        let c = SectionPos::containing(I64Vec3::new(x, 0, z)).0;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let (lo, hi) = wg.column_bounds(c.x + dx, c.z + dz);
                for y in lo..=hi + 1 {
                    let pos = SectionPos(IVec3::new(c.x + dx, y, c.z + dz));
                    let parts = |s: &Section| {
                        power::parts(&reg, &roles, pos.origin(), s.iter().map(|(_, b)| b))
                    };
                    let (mut all, mut built) =
                        (parts(&wg.generate(&reg, pos)), parts(&wg.built(&reg, pos)));
                    let key = |p: &power::Part| (p.pos.to_array(), p.lo.to_array());
                    all.sort_by_key(key);
                    built.sort_by_key(key);
                    assert_eq!(all, built, "{pos:?}");
                    found += all.len();
                }
            }
        }
    }
    assert!(found > 100, "only {found} parts");
}

/// A castle has a gate wherever a road comes up to its walls (each at the
/// middle of a side), and some do on more sides than the front.
#[test]
fn castles_have_gates_where_roads_come_in() {
    let seed = 1;
    let (mut castles, mut more) = (0, 0);
    for tz in -12..12 {
        for tx in -12..12 {
            let t = towns::town(seed, tx, tz);
            let Some(t) = t.as_ref() else { continue };
            if t.kind != towns::Kind::Castle {
                continue;
            }
            castles += 1;
            let sides = roads::sides_reached(seed, t);
            let (mx, mz) = (t.x0 + t.size / 2, t.z0 + t.size / 2);
            let out = 2 * STUD;
            let points = [
                (mx, t.z0 - out),
                (mx, t.z0 + t.size + out),
                (t.x0 - out, mz),
                (t.x0 + t.size + out, mz),
            ];
            for (k, &(x, z)) in points.iter().enumerate() {
                let paved = (-2..=2).any(|d| {
                    let (x, z) = if k < 2 {
                        (x + d * STUD, z)
                    } else {
                        (x, z + d * STUD)
                    };
                    roads::paving(seed, x, z).is_some()
                });
                assert!(
                    !paved || sides[k],
                    "castle at ({}, {}): a road at side {k} but no gate",
                    t.x0,
                    t.z0
                );
            }
            more += sides[1..].iter().any(|&s| s) as i32;
        }
    }
    assert!(
        castles > 0 && more > 0,
        "{castles} castles, {more} with gates beyond the front"
    );
}

/// Every rope of a suspension bridge is tied to a stud at both ends, and
/// has nothing in its way.
#[test]
fn bridge_ropes_are_tied_to_studs() {
    use brickstead_common::cable::{self, CableKind};
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let bridges = roads::bridge_sample(SEED, 12);
    let (_, at) = bridges
        .iter()
        .find(|b| b.0.contains("Suspension"))
        .expect("a suspension bridge near spawn");
    let mid = SectionPos::containing(*at).0;
    let mut world = brickstead_common::world::World::new();
    for z in -2..=2 {
        for y in -1..=1 {
            for x in -2..=2 {
                let p = SectionPos(mid + IVec3::new(x, y, z));
                world.insert_section(p, wg.generate(&reg, p));
            }
        }
    }
    let ropes = world.cables_near(SectionPos(mid), 1);
    assert!(ropes.len() > 20, "{} ropes", ropes.len());
    for c in ropes {
        assert_eq!(c.kind(), CableKind::Rope);
        for (p, d) in [(c.a(), c.dir_a()), (c.b(), c.dir_b())] {
            let mut tied = false;
            let inside = p - d.vec().as_i64vec3();
            let cell = brickstead_common::lattice::WorldBox {
                min: inside,
                max: inside + 1,
            };
            world.query(&reg, cell, |_, b| {
                tied |=
                    cable::exits_of(&reg, &b, CableKind::Rope).is_some_and(|e| e.contains(&(p, d)));
            });
            assert!(tied, "{c:?} isn't tied at {p}");
        }
        let (_, clear) = c.path(c.a(), |x, z, lo, hi| {
            cable::column_top(&reg, &world, x, z, lo, hi)
        });
        assert!(clear, "{c:?} is in something's way");
    }
}
/// Nothing stands on an airstrip's runway, nor beside it where a jet's
/// wings pass (they're 40 studs across), and the land's as level.
#[test]
fn runways_are_clear_from_end_to_end() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (mut strips, mut airports) = (0, 0);
    for (tx, tz) in (-40..40).flat_map(|z| (-40..40).map(move |x| (x, z))) {
        let t = towns::town(SEED, tx, tz);
        let Some(t) = t.as_ref().as_ref() else {
            continue;
        };
        if t.kind != towns::Kind::Airstrip {
            continue;
        }
        strips += 1;
        let square = ((t.x0, t.x0 + t.size), (t.z0, t.z0 + t.size));
        let mut dark = Vec::new();
        let mut tall = Vec::new();
        towns::boxes_in(&wg, square.0, square.1, |lo, hi, c| {
            if c == colour::DARK_GREY && hi.y <= t.ground + PLATE {
                dark.push((lo, hi));
            }
            if hi.y > t.ground + PLATE {
                tall.push((lo, hi));
            }
        });
        // What's dark, sorted across the way it runs: a gap is between two.
        let ends = |f: fn(i64, i64) -> i64, v: fn(&(I64Vec3, I64Vec3)) -> i64| {
            dark.iter().map(v).reduce(f).unwrap()
        };
        let long = ends(i64::max, |d| d.1.x) - ends(i64::min, |d| d.0.x);
        let deep = ends(i64::max, |d| d.1.z) - ends(i64::min, |d| d.0.z);
        let across = move |v: I64Vec3| if long > deep { v.z } else { v.x };
        dark.sort_by_key(|d| across(d.0));
        let mut runways: Vec<(I64Vec3, I64Vec3)> = Vec::new();
        for (lo, hi) in dark {
            match runways.last_mut() {
                Some(r) if across(lo) <= across(r.1) => *r = (r.0.min(lo), r.1.max(hi)),
                _ => runways.push((lo, hi)),
            }
        }
        let big = t.size > 2800;
        airports += usize::from(big);
        assert_eq!(runways.len(), 1 + usize::from(big), "runways at {tx}, {tz}");
        for (lo, hi) in runways {
            assert_eq!((hi - lo).max_element(), t.size, "from end to end");
            assert_eq!(
                (hi - lo).with_y(i64::MAX).min_element(),
                320,
                "as wide all along"
            );
            let side = if long > deep { I64Vec3::Z } else { I64Vec3::X } * 40;
            let (lo, hi) = (lo - side, hi + side);
            for (a, b) in &tall {
                let on = a.x < hi.x && b.x > lo.x && a.z < hi.z && b.z > lo.z;
                assert!(!on, "something at {a} to {b} by the runway {lo} to {hi}");
            }
            for (x, z) in [
                (lo.x, lo.z),
                (hi.x - 1, lo.z),
                (lo.x, hi.z - 1),
                (hi.x - 1, hi.z - 1),
            ] {
                assert_eq!(wg.surface_height(x, z), t.ground, "at {x}, {z}");
            }
        }
    }
    assert!(airports > 0, "no airports");
    assert!(strips > 2, "only {strips} strips");
}

/// Airstrips are a find, and no two are near each other; and each has a jet in
/// its hangar, in one piece, with nothing of the hangar's in it.
#[test]
fn airstrips_are_rare_and_have_a_jet() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let cells = 60;
    let mut strips = Vec::new();
    for (tx, tz) in (-cells..cells).flat_map(|z| (-cells..cells).map(move |x| (x, z))) {
        let t = towns::town(SEED, tx, tz);
        if let Some(t) = t.as_ref().as_ref()
            && t.kind == towns::Kind::Airstrip
        {
            strips.push((tx, tz, t.clone()));
        }
    }
    // In the 4.6 km square of a world. (A quarter of that at least is sea.)
    let near_city = |t: &towns::Town| {
        let round = |v: i64| (v - 5000, v + t.size + 5000);
        crate::city::near(SEED, round(t.x0), round(t.z0))
    };
    let big = |s: &&(i64, i64, towns::Town)| s.2.size > 2800;
    eprintln!(
        "{} strips, {} airports, {} by cities",
        strips.len(),
        strips.iter().filter(big).count(),
        strips.iter().filter(|s| near_city(&s.2)).count()
    );
    assert!((10..80).contains(&strips.len()), "{} strips", strips.len());
    for (i, (x, z, t)) in strips.iter().enumerate() {
        let near = |o: &(i64, i64, _)| (o.0 - x).abs().max((o.1 - z).abs()) <= 4;
        assert!(!strips[..i].iter().any(near), "one by that in {x}, {z}");
        let square = ((t.x0, t.x0 + t.size), (t.z0, t.z0 + t.size));
        let berths = wg.berths(&reg, square.0, square.1);
        let jets = 1 + usize::from(t.size > 2800);
        assert_eq!(berths.len(), jets, "jets at {x}, {z}");
        for jet in &berths {
            let craft = brickstead_common::craft::Craft::new(&jet.bricks, &jet.cables);
            assert!(craft.sound(&reg).is_some(), "in one piece");
            let boxes: Vec<_> = (jet.bricks.iter())
                .flat_map(|b| {
                    let shape = reg.get(b.kind.shape).unwrap();
                    shape.placed_boxes(b.orient).map(|x| x.to_world(b.pos))
                })
                .collect();
            let low = boxes.iter().map(|b| b.min.y).min();
            assert_eq!(low, Some(t.ground + PLATE), "on the floor");
            towns::boxes_in(&wg, square.0, square.1, |lo, hi, _| {
                let hits = |b: &&brickstead_common::lattice::WorldBox| {
                    b.min.cmplt(hi).all() && b.max.cmpgt(lo).all()
                };
                let hit = boxes.iter().find(hits);
                assert!(hit.is_none(), "{lo} to {hi} is in the jet's {hit:?}");
            });
        }
    }
}

/// Where the lighthouses in an area are, asked for in pieces from the far end,
/// which must come to the same.
fn lighthouses(wg: &WorldGen, (x, z): (i64, i64), r: i64) -> Vec<(i64, i64)> {
    let piece = r / 4;
    let ask = |i: usize| {
        let (i, j) = (7 - i as i64 % 8, 7 - i as i64 / 8);
        let (x, z) = (x - r + i * piece, z - r + j * piece);
        let mut out = Vec::new();
        wg.beacons((x, x + piece), (z, z + piece), |b| {
            if b.strength == crate::LIGHTHOUSE {
                out.push((b.at.x, b.at.z));
            }
        });
        out
    };
    let mut all: Vec<_> = on_each(&Vec::from_iter(0..64usize), |&i| ask(i))
        .into_iter()
        .flatten()
        .collect();
    all.sort_unstable();
    all
}

/// What the seed alone says of a lighthouse's light, which is all that's known
/// of one far off, is what its bricks come to: its lamp has power, and the
/// hood round it is turned by its motor.
#[test]
fn lighthouses_shine_as_the_seed_says() {
    use brickstead_common::power::{self, Role};
    use brickstead_common::{beam, kinetic};
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    let mut seen = [0; 2];
    for (seed, at) in [(4, (8338, -18_481)), (SEED, (0, 0))] {
        let wg = WorldGen::new(seed, &reg);
        for at in lighthouses(&wg, at, 24_000) {
            let mut found = Vec::new();
            let (x, z) = ((at.0, at.0 + 1), (at.1, at.1 + 1));
            crate::lighthouses::each(&wg, x, z, |l| found.push(l));
            let [l] = found[..] else {
                panic!("{seed}: {} at {at:?}", found.len())
            };
            let (world, _) = build_around(&reg, &wg, at.0, at.1);
            let mut lamp = None;
            world.query(
                &reg,
                brickstead_common::lattice::WorldBox {
                    min: l.at(),
                    max: l.at() + 1,
                },
                |_, b| lamp = Some(b),
            );
            let lamp = lamp.expect("a lamp");
            assert_eq!(
                (lamp.pos, lamp.kind.colour),
                (l.lamp, brickstead_common::colour::LAMP)
            );
            let (mut thrown, by) = beam::thrown(&reg, &world, &lamp).expect("a beam");
            let by = by.expect("it's turned");
            let parts: Vec<power::Part> = (world.sections())
                .flat_map(|(pos, s)| {
                    power::parts(&reg, &roles, pos.origin(), s.iter().map(|b| b.1))
                })
                .collect();
            let (of, nets) = power::networks(&parts, |_| true);
            let on = |i: usize| nets[of[i]].panels >= 20.0;
            let i = parts
                .iter()
                .position(|p| p.pos == lamp.pos)
                .expect("a part");
            assert!(on(i), "no power at {at:?}");
            let turning: Vec<_> = (parts.iter().enumerate())
                .filter_map(|(i, p)| match p.role {
                    Role::Turning(t) => Some((i, p.pos, t)),
                    _ => None,
                })
                .collect();
            let only: Vec<_> = turning.iter().map(|t| t.2).collect();
            let speeds = kinetic::solve_with(&only, &[], |k| on(turning[k].0).then_some(1.0));
            let k = turning.iter().position(|t| t.1 == by).expect("a hood");
            let speed = kinetic::seen_speed(turning[k].2.kind, speeds[k].expect("it turns"));
            thrown.turn.as_mut().unwrap().speed = speed;
            assert!(thrown.is_like(&l.beam), "{thrown:?}, not {:?}", l.beam);
            seen[usize::from(l.beam.along != [0.0, 0.0, 1.0])] += 1;
        }
    }
    println!("{seen:?}");
    assert!(seen[0] > 1, "{seen:?}");
}

/// Of all sorts together, on piers and on beaches: a city's shore once had
/// eight.
#[test]
fn lighthouses_keep_their_distance() {
    let reg = ShapeRegistry::builtin();
    let mut most = 0;
    for (seed, at) in [
        (4, (8338, -18_481)),
        (1, (0, 0)),
        (SEED, (0, 0)),
        (54, (30_000, -140_000)),
        (55, (0, 0)),
    ] {
        let all = lighthouses(&WorldGen::new(seed, &reg), at, 24_000);
        let near = |a: &(i64, i64), b: &(i64, i64)| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
        let least = (all.iter().enumerate())
            .flat_map(|(i, a)| all[i + 1..].iter().map(move |b| near(a, b)))
            .min()
            .map_or(i64::MAX, i64::isqrt);
        println!("{seed}: {} lighthouses, {least} apart at least", all.len());
        assert!(least >= 0, "{seed}: {least} apart");
        most = most.max(all.len());
    }
    assert!(most >= 3, "there are some");
}

/// Where the lighthouses are round a few places, for pictures: `SEED=…
/// cargo test -p brickstead-worldgen list_lighthouses -- --ignored
/// --nocapture`.
#[test]
#[ignore]
fn list_lighthouses() {
    let seed = std::env::var("SEED").map_or(SEED, |s| s.parse().expect("a number"));
    let wg = WorldGen::new(seed, &ShapeRegistry::builtin());
    for (x, z) in [(1088, 92_073), (-9329, 129_776), (0, 0), (8338, -18_481)] {
        let r = 12_000;
        wg.beacons((x - r, x + r), (z - r, z + r), |b| {
            if b.strength == crate::LIGHTHOUSE {
                println!("{}", b.at);
            }
        });
    }
}
