use super::caves::SUNKEN;
use super::*;
use superbrick_common::shape::ShapeRegistry;

const SEED: u64 = 0x5eed;

/// Rivers pour into sinkholes, whose pools run on into caverns; and
/// nothing dry is beside the water in either.
#[test]
fn sinkholes_open_into_flooded_caverns() {
    let reg = superbrick_common::shape::ShapeRegistry::builtin();
    let wg = WorldGen::new(55, &reg);
    let r = 40_000;
    let sinks = crate::rivers::sinks(wg.seed, (-r, r), (-r, r));
    eprintln!("{} sinkholes", sinks.len());
    assert!(sinks.len() > 5);
    let mut caverns = 0;
    for s in &sinks {
        eprintln!("{s:?}");
        let (sx, sz) = (s.at.x as i64, s.at.y as i64);
        assert_eq!(wg.surface_height(sx, sz), s.bed());
        assert_eq!(wg.water_level(sx, sz), s.pool);
        let out = 500;
        let carver = Carver::new(&wg, (sx - out, sx + out), (sz - out, sz + out));
        caverns += carver.hollows.iter().any(|h| h.system == SUNKEN) as usize;
        // The pit's own water beside open, dry cells.
        for z in (sz - 200..sz + 200).step_by(10) {
            for x in (sx - 200..sx + 200).step_by(10) {
                let at = |x: i64, z: i64| {
                    let (cx, cz) = (x.div_euclid(STUD) * STUD, z.div_euclid(STUD) * STUD);
                    (cx, cz, wg.water_level(cx + 5, cz + 5) == s.pool)
                };
                let (cx, cz, pit) = at(x, z);
                if !pit {
                    continue;
                }
                for (dx, dz) in [(10, 0), (-10, 0), (0, 10), (0, -10)] {
                    let (nx, nz, too) = at(cx + dx, cz + dz);
                    let mut y = s.bed().div_euclid(PLATE) * PLATE + PLATE;
                    while !too && y + PLATE <= s.pool {
                        assert!(
                            !carver.open(nx, y, nz) || carver.flooded(nx, y, nz),
                            "dry beside the pool at {nx}, {y}, {nz}"
                        );
                        y += PLATE;
                    }
                }
            }
        }
    }
    assert!(caverns * 3 > sinks.len(), "{caverns} caverns");
}

/// Some caves have water standing in them, held in all round: no open,
/// dry cell is beside it or under it.
#[test]
fn flooded_caves_hold_their_water() {
    let reg = superbrick_common::shape::ShapeRegistry::builtin();
    let wg = WorldGen::new(55, &reg);
    let r = 7000;
    let all = hollows(&wg, (-r, r), (-r, r));
    let flooded: Vec<_> = all.iter().filter(|h| h.water.is_some()).collect();
    let tubes = all.iter().filter(|h| h.system > 0).count();
    eprintln!("{} of {tubes} stretches of cave flooded", flooded.len());
    assert!(flooded.len() * 20 > tubes && flooded.len() * 2 < tubes);
    let mut cells = 0;
    for h in flooded.iter().step_by(flooded.len() / 60 + 1) {
        let grid = |v: f64, step: i64| (v as i64).div_euclid(step) * step;
        let x = (grid(h.lo.x, STUD) - STUD, grid(h.hi.x, STUD) + 2 * STUD);
        let z = (grid(h.lo.z, STUD) - STUD, grid(h.hi.z, STUD) + 2 * STUD);
        let y = (grid(h.lo.y, PLATE) - PLATE, h.water.unwrap() + PLATE);
        let carver = Carver::new(&wg, x, z);
        let mut open = std::collections::HashMap::new();
        carver.each_open(
            x,
            y,
            z,
            |x, z| carver.surface(x, z),
            |x, y, z, wet| *open.entry((x, y, z)).or_insert(false) |= wet.is_some(),
        );
        for (&(x, y, z), _) in open.iter().filter(|&(_, &wet)| wet) {
            cells += 1;
            for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)] {
                let n = open.get(&(x + dx, y + dy, z + dz));
                assert_ne!(n, Some(&false), "open beside water at {x}, {y}, {z}");
                // Nor over the land's surface there, or under an
                // overhang.
                let c = wg.column((x + dx) * STUD + STUD / 2, (z + dz) * STUD + STUD / 2);
                let top = c.carve.map_or(c.height, |(from, _)| from.min(c.height));
                assert!(
                    n.is_some() || (y + dy) * PLATE < top,
                    "open air by water at {x}, {y}, {z}"
                );
            }
        }
    }
    assert!(cells > 10_000, "{cells} cells of water");
}

/// The deep caverns' lakes are real lava, nearly all, and it's held in.
#[test]
fn lava_lakes_hold() {
    let reg = superbrick_common::shape::ShapeRegistry::builtin();
    let wg = WorldGen::new(55, &reg);
    let r = 12_000;
    let all = hollows(&wg, (-r, r), (-r, r));
    let lakes: Vec<_> = all.iter().filter(|h| h.lava.is_some()).collect();
    let molten: Vec<_> = lakes.iter().filter(|h| h.molten).collect();
    eprintln!("{} of {} lakes are lava", molten.len(), lakes.len());
    assert!(molten.len() * 2 > lakes.len());
    let mut cells = 0;
    for h in molten.iter().take(4) {
        let grid = |v: f64, step: i64| (v as i64).div_euclid(step) * step;
        let x = (grid(h.lo.x, STUD) - STUD, grid(h.hi.x, STUD) + 2 * STUD);
        let z = (grid(h.lo.z, STUD) - STUD, grid(h.hi.z, STUD) + 2 * STUD);
        let y = (grid(h.lo.y, PLATE) - PLATE, h.lava.unwrap() as i64);
        let carver = Carver::new(&wg, x, z);
        let mut open = std::collections::HashMap::new();
        carver.each_open(
            x,
            y,
            z,
            |x, z| carver.surface(x, z),
            |x, y, z, f| *open.entry((x, y, z)).or_insert(None) = f,
        );
        for (&(x, y, z), _) in open.iter().filter(|(_, f)| **f == Some(Fluid::Lava)) {
            cells += 1;
            for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)] {
                let n = open.get(&(x + dx, y + dy, z + dz));
                assert!(matches!(n, None | Some(Some(Fluid::Lava))), "{x}, {y}, {z}");
            }
        }
    }
    assert!(cells > 10_000, "{cells} cells of lava");
    if let Some(h) = molten.first() {
        eprintln!("one at {} {:?}", (h.lo + h.hi) / 2.0, h.lava);
    }
}

/// No cave's mouth or mine's way in cuts into a river, whose water
/// would stand open to it.
#[test]
fn rivers_dont_stand_by_open_caves() {
    let reg = superbrick_common::shape::ShapeRegistry::builtin();
    let wg = WorldGen::new(55, &reg);
    let (mut ways, mut near) = (0, 0);
    // (Two mouths did, here.)
    for (cx, cz) in [
        (-8998, 78760),
        (-4381, 82652),
        (6000, 20000),
        (-3000, 40000),
    ] {
        let r = 6000;
        for h in hollows(&wg, (cx - r, cx + r), (cz - r, cz + r)) {
            if !h.roofless {
                continue;
            }
            ways += 1;
            let (tx, _, tz) = h.top();
            near += (-3..=3)
                .any(|j| (-3..=3).any(|i| wg.river(tx + i * 100, tz + j * 100).is_some()))
                as usize;
            for z in (h.lo.z as i64..h.hi.z as i64).step_by(10) {
                for x in (h.lo.x as i64..h.hi.x as i64).step_by(10) {
                    let Some((_, top)) = h.column(x as f64, z as f64) else {
                        continue;
                    };
                    let bed = wg.surface_height(x, z);
                    let wet = bed > SEA_LEVEL && wg.water_level(x, z) > bed;
                    assert!(!wet || top < bed as f64, "open to a river at {x}, {z}");
                }
            }
        }
    }
    assert!(ways > 10 && near > 0, "{ways} ways in, {near}");
}

/// Caves under the sea are flooded: a tunnel that climbs through the
/// seabed is full of water all the way, not a dry hole.
#[test]
fn sea_caves_are_flooded() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let r = 6000;
    let (a, b) = hollows(&wg, (-r, r), (-r, r))
        .into_iter()
        .filter(|h| h.wet)
        .find_map(|h| match h.kind {
            Kind::Tube { a, b, .. } => {
                let top = if a.y > b.y { a } else { b };
                let ground = wg.surface_height(top.x as i64, top.z as i64);
                (top.y >= ground as f64).then_some((a, b))
            }
            _ => None,
        })
        .expect("a wet tunnel up to the seabed");
    let mut checked = 0;
    for k in 1..20 {
        let p = a + (b - a) * (k as f64 / 20.0);
        let ground = wg.surface_height(p.x as i64, p.z as i64);
        if p.y < (ground - PLATE) as f64 && p.y < (SEA_LEVEL - PLATE) as f64 {
            let pos = superbrick_common::lattice::SectionPos::containing(p.floor().as_i64vec3());
            let mut world = superbrick_common::world::World::new();
            world.insert_section(pos, wg.generate(&reg, pos));
            assert!(world.wet_at(p), "dry at {p} (seabed {ground})");
            checked += 1;
        }
    }
    assert!(checked >= 5, "only {checked} points under the seabed");
}

/// Water in a cave that's open to the sea has no dry cave beside it.
#[test]
fn no_dry_cave_opens_on_a_flooded_one() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let r = 6000;
    let all = hollows(&wg, (-r, r), (-r, r));
    let wet: Vec<&Hollow> = all.iter().filter(|h| h.wet).collect();
    let met = (all.iter())
        .filter(|h| !h.wet && !h.is_room())
        .filter(|h| wet.iter().any(|w| h.meets(w, SEA_LEVEL)))
        .count();
    eprintln!("{met} of {} meet one of {} wet ones", all.len(), wet.len());
    assert!(wet.len() > 20);
    assert_eq!(met, 0);
}

/// Caverns aren't ellipsoids: their walls are rough (many columns
/// open where the main lobe's ellipsoid isn't, or the other way),
/// their floors flat and their ceilings rough.
#[test]
fn caverns_are_irregular_with_flat_floors() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let r = 6000;
    let caverns: Vec<Hollow> = hollows(&wg, (-r, r), (-r, r))
        .into_iter()
        .filter(|h| matches!(h.kind, Kind::Cavern(_)) && h.lava.is_none())
        .collect();
    assert!(caverns.len() >= 5, "only {} caverns", caverns.len());
    for h in &caverns {
        let Kind::Cavern(c) = &h.kind else {
            unreachable!()
        };
        let (main, r) = (c.c, c.lobes[0].1);
        let (mut differ, mut cells) = (0, 0);
        let (mut floors, mut ceilings) = (Vec::new(), Vec::new());
        for j in -8i64..=8 {
            for i in -8i64..=8 {
                let (x, z) = (
                    main.x + r.x * i as f64 / 10.0,
                    main.z + r.z * j as f64 / 10.0,
                );
                let (mut lo, mut hi) = (None, None);
                let mut y = main.y - r.y * 1.3;
                while y < main.y + r.y * 1.3 {
                    let p = DVec3::new(x, y, z);
                    let open = h.contains(p);
                    let ellipsoid = ((p - main) / r).length_squared() < 1.0;
                    differ += (open != ellipsoid) as usize;
                    cells += 1;
                    if open {
                        lo.get_or_insert(y);
                        hi = Some(y);
                    }
                    y += PLATE as f64;
                }
                // Floors and ceilings in the middle, clear of pillars.
                if i.abs() <= 4
                    && j.abs() <= 4
                    && !c.pillar(x, z)
                    && let (Some(lo), Some(hi)) = (lo, hi)
                {
                    floors.push(lo);
                    ceilings.push(hi);
                }
            }
        }
        let share = differ as f64 / cells as f64;
        assert!(
            share > 0.08,
            "cavern at {main} is {:.0}% unlike an ellipsoid",
            share * 100.0
        );
        let spread = |v: &[f64]| {
            let m = v.iter().sum::<f64>() / v.len() as f64;
            (v.iter().map(|y| (y - m) * (y - m)).sum::<f64>() / v.len() as f64).sqrt()
        };
        if floors.len() >= 20 {
            let (f, c) = (spread(&floors), spread(&ceilings));
            assert!(
                f < c,
                "cavern at {main}: floor spread {f:.0} not under ceiling's {c:.0}"
            );
        }
    }
}

/// Tunnels vary in width as they go, some fork, caverns have a way
/// out, and there are tall narrow fissures.
#[test]
fn tunnels_vary_and_lead_out_of_caverns() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let r = 6000;
    let all = hollows(&wg, (-r, r), (-r, r));
    let tubes: Vec<(DVec3, DVec3, f64, f64)> = all
        .iter()
        .filter_map(|h| match h.kind {
            Kind::Tube { a, b, ra, rb, .. } => Some((a, b, ra, rb)),
            _ => None,
        })
        .collect();
    let varying = tubes.iter().filter(|t| (t.2 - t.3).abs() >= 4.0).count();
    assert!(
        varying * 2 > tubes.len(),
        "{varying} of {} tunnels vary",
        tubes.len()
    );
    // A fork: two stretches starting from the same point.
    let forks = tubes
        .iter()
        .filter(|t| tubes.iter().filter(|o| o.0 == t.0).count() >= 2)
        .count();
    assert!(forks >= 3, "only {forks} forks");
    for h in all
        .iter()
        .filter(|h| matches!(h.kind, Kind::Cavern(_)) && h.lava.is_none())
    {
        let Kind::Cavern(c) = &h.kind else {
            unreachable!()
        };
        if mine_cells(
            (c.c.x as i64, c.c.x as i64 + 1),
            (c.c.z as i64, c.c.z as i64 + 1),
        )
        .count()
            > 0
            && h.tint.is_some()
            && !tubes.iter().any(|t| h.contains(t.0))
        {
            // A mine's cavern: the mine is its way in.
            continue;
        }
        assert!(
            tubes
                .iter()
                .any(|t| h.contains(t.0) || h.contains(t.0 + DVec3::Y * 20.0)),
            "no tunnel out of the cavern at {}",
            c.c
        );
    }
    let fissures = all
        .iter()
        .filter(|h| matches!(h.kind, Kind::Fissure { half, height, .. } if half <= 26.0 && height >= 120.0))
        .count();
    assert!(fissures >= 3, "only {fissures} fissures");
}

/// Dev aid (`--ignored --nocapture`): SUPERBRICK_CAMERA specs looking
/// along the longest open view from inside caverns, tunnels, fissures
/// and sea caves near spawn.
#[test]
#[ignore]
fn cave_cameras() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let eye0 = wg.surface_height(0, 0) + 60;
    let r = 6000;
    let carver = Carver::new(&wg, (-r - 1500, r + 1500), (-r - 1500, r + 1500));
    let open = |p: DVec3| {
        let c = p.floor().as_i64vec3();
        carver.open(
            c.x.div_euclid(STUD) * STUD,
            c.y.div_euclid(PLATE) * PLATE,
            c.z.div_euclid(STUD) * STUD,
        )
    };
    for h in hollows(&wg, (-4000, 4000), (-4000, 4000)) {
        let (label, eye) = match &h.kind {
            Kind::Cavern(c) if h.lava.is_none() => {
                ("cavern", DVec3::new(c.c.x, c.floor + 45.0, c.c.z))
            }
            Kind::Tube { a, b, .. } if !h.roofless => ("tube", (*a + *b) / 2.0),
            Kind::Fissure { a, dir, len, .. } => ("fissure", *a + *dir * (*len / 2.0)),
            _ => continue,
        };
        let label = if h.wet {
            format!("wet {label}")
        } else {
            label.to_string()
        };
        if !open(eye) {
            continue;
        }
        let (mut best, mut far) = (0, 0.0);
        for (k, &(dx, dz)) in HEADINGS.iter().enumerate() {
            let d = DVec3::new(dx, 0.0, dz);
            let mut t = 0.0;
            while t < 1500.0 && open(eye + d * t) {
                t += 5.0;
            }
            if t > far {
                (best, far) = (k, t);
            }
        }
        let (dx, dz) = HEADINGS[best];
        // Step back to the far side so the view takes in the whole run.
        let yaw = (-dx).atan2(-dz).to_degrees();
        let c = |v: f64| (v as i64).div_euclid(CAVE);
        let drips = drip::pieces(&wg, c(eye.x), c(eye.z));
        let near = |p: &&Piece| p.0.as_dvec3().distance(eye) < far.min(400.0);
        let drips = drips.iter().filter(near).count();
        println!(
            "{label} view {far:.0}, {drips} dripstones: SUPERBRICK_CAMERA=\"{:.0},{:.0},{:.0},{yaw:.0},-5\" ground {}",
            eye.x,
            eye.y - eye0 as f64,
            eye.z,
            wg.surface_height(eye.x as i64, eye.z as i64)
        );
    }
}
