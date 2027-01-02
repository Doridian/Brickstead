//! Running water, lava and aether.

use super::*;

#[test]
fn building_in_water_takes_the_water_out() {
    use brickstead_common::colour::{RED, WATER};
    use brickstead_worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let at = DVec3::new(x as f64, 0.0, z as f64);
    let mut server = Server::new(1, None);
    let a = join(&mut server, at);
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    // The top of the lake bed, under the water.
    let h = server.wg.surface_height(x, z);
    server.load_around(WorldBox {
        min: I64Vec3::new(x, h - 100, z),
        max: I64Vec3::new(x + 10, SEA_LEVEL + 100, z + 10),
    });
    let mut bed = i64::MIN;
    let reg = &server.reg;
    let probe = WorldBox {
        min: I64Vec3::new(x + 5, h - 100, z + 5),
        max: I64Vec3::new(x + 6, SEA_LEVEL + 100, z + 6),
    };
    server.world.query(reg, probe, |_, b| {
        if b.kind.colour != WATER {
            let top = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max.y as i64;
            bed = bed.max(b.pos.y + top);
        }
    });
    assert!(bed < SEA_LEVEL - 12, "a lake here: bed {bed}");

    let brick = Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: reg.by_name("brick_1x1").unwrap(),
            colour: RED,
        },
        pos: I64Vec3::new(x, bed, z),
        orient: brickstead_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    };
    // Not on the water's surface, though: water holds nothing up.
    let afloat = Brick {
        pos: I64Vec3::new(x, SEA_LEVEL, z),
        ..brick
    };
    a.send(ClientMsg::Edit(1, EditOp::Place(WireBrick::new(&afloat))))
        .unwrap();
    a.send(ClientMsg::Edit(2, EditOp::Place(WireBrick::new(&brick))))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    assert!(msgs.contains(&ServerMsg::Rejected { seq: 1 }));
    let ops: Vec<EditOp> = edits(&msgs).into_iter().map(|(_, _, op)| op).collect();
    assert_eq!(ops, vec![EditOp::Place(WireBrick::new(&brick))]);
    assert!(server.world.find(&server.reg, brick.key()).is_some());
    // Its water is gone, and players are told.
    let q = brickstead_common::water::Q;
    let (cx, cz) = (x / 10, z / 10);
    assert!(
        server
            .world
            .water_spans(cx, cz, bed * q, (bed + 12) * q)
            .is_empty(),
        "dry where it is"
    );
    assert!(
        msgs.iter().any(|m| matches!(m, ServerMsg::Water { columns, .. }
            if columns.iter().any(|c| c.index as i64 == cx.rem_euclid(64) + cz.rem_euclid(64) * 64))),
        "players see it go"
    );
    assert_follow_on(&msgs);
    // Above it the lake stays.
    assert!(
        !server
            .world
            .water_spans(cx, cz, (bed + 12) * q, SEA_LEVEL * q)
            .is_empty()
    );
}

#[test]
fn what_is_set_down_in_water_is_dry_inside() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(0.0, 6400.0, 0.0));
    let top = walled_pool(&mut server, I64Vec3::new(0, 6400, 0), 6, &[]);
    let (q, y) = (
        brickstead_common::water::Q,
        top * brickstead_common::water::Q,
    );
    let on = Default::default();
    let brick = piece(
        &server.reg,
        "brick_2x2",
        c::RED,
        on,
        I64Vec3::new(20, top, 20),
    );
    let k = server.add_construct(vec![brick], Vec::new(), HashMap::new(), None);
    for _ in 0..5 {
        server.tick();
    }
    for (x, z) in (0..6).flat_map(|z| (0..6).map(move |x| (x, z))) {
        let water = [(y, y + 8 * q, false)];
        let changed = server.world.set_water(x, z, y, y + 8 * q, &water);
        server.water_changed(x, z, changed);
    }
    server.send_water();
    drain(&a);
    server.land(k);
    server.tick();
    let msgs = drain(&a);
    assert!(edits(&msgs).iter().any(|e| matches!(e.2, EditOp::Place(_))));
    assert_follow_on(&msgs);
    let left = server.world.water_spans(2, 2, y, y + 8 * q);
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn spilt_water_runs_on_after_loading() {
    let dir = std::env::temp_dir().join(format!("brickstead-spill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Option<Box<dyn Saves>> {
        Some(Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())))
    };
    let mut server = Server::new(1, saves());
    let _a = join_as(&mut server, DVec3::ZERO, [9; 16]);
    server.tick();
    // Loose water high in the air, saved before it has fallen.
    let (x, z) = (3, 4);
    let y = (server.spawn().y as i64).div_euclid(UNITS_PER_PLATE as i64) + 40;
    let q = brickstead_common::water::CELL;
    let pos = SectionPos::containing(I64Vec3::new(x * 20, y * 8, z * 20));
    server.load_around(WorldBox {
        min: pos.origin(),
        max: pos.origin() + I64Vec3::splat(1),
    });
    let changed = server
        .world
        .set_water(x, z, y * q, (y + 1) * q, &[(y * q, (y + 1) * q, false)]);
    server.water_changed(x, z, changed);
    // Sent (and so saved) with the tick, but not woken: still there.
    server.tick();
    assert!(
        !server
            .world
            .water_spans(x, z, y * q, (y + 1) * q)
            .is_empty()
    );
    drop(server);
    let mut server = Server::new(1, saves());
    let _a = join_as(&mut server, DVec3::ZERO, [9; 16]);
    server.tick();
    server.load_around(WorldBox {
        min: pos.origin(),
        max: pos.origin() + I64Vec3::splat(1),
    });
    assert!(
        !server
            .world
            .water_spans(x, z, y * q, (y + 1) * q)
            .is_empty(),
        "saved where it was"
    );
    for _ in 0..20 {
        server.tick();
    }
    assert!(
        server
            .world
            .water_spans(x, z, y * q, (y + 1) * q)
            .is_empty(),
        "and it falls on"
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn water_held_up_by_a_section_not_loaded_runs_on_once_it_is() {
    use brickstead_common::water::CELL;
    let mut server = Server::new(1, None);
    let spawn = server.spawn().as_i64vec3();
    let pos = SectionPos(SectionPos::containing(spawn).0 + glam::IVec3::new(0, 3, 0));
    let load = |server: &mut Server, pos: SectionPos| {
        server.load_around(WorldBox {
            min: pos.origin(),
            max: pos.origin() + I64Vec3::splat(1),
        });
    };
    let under = SectionPos(pos.0 - glam::IVec3::Y);
    server.load(pos);
    assert!(server.world.section(under).is_none());
    // At its bottom, in the air.
    let o = pos.origin();
    let (x, z) = (o.x.div_euclid(10) + 30, o.z.div_euclid(10) + 30);
    let lo = o.y.div_euclid(UNITS_PER_PLATE as i64) * CELL;
    let changed = (server.world).set_water(x, z, lo, lo + CELL, &[(lo, lo + CELL, false)]);
    server.water_changed(x, z, changed);
    server.stir(WorldBox {
        min: I64Vec3::new(x * 10, o.y, z * 10),
        max: I64Vec3::new(x * 10 + 10, o.y + 4, z * 10 + 10),
    });
    let held = |server: &Server| -> i64 {
        let near = (-8..=8).flat_map(|dz| (-8..=8).map(move |dx| (x + dx, z + dz)));
        near.flat_map(|(x, z)| server.world.water_spans(x, z, lo, lo + CELL))
            .map(|s| s.1 - s.0)
            .sum()
    };
    for _ in 0..60 {
        server.tick();
    }
    assert!(held(&server) > 0, "it has nowhere to go");
    load(&mut server, under);
    for _ in 0..60 {
        server.tick();
    }
    assert_eq!(held(&server), 0, "it falls");
}

#[test]
fn water_flows_back_into_holes_dug_under_it() {
    use brickstead_common::colour::WATER;
    use brickstead_worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    let h = server.wg.surface_height(x, z);
    let area = WorldBox {
        min: I64Vec3::new(x - 100, h - 200, z - 100),
        max: I64Vec3::new(x + 100, SEA_LEVEL + 100, z + 100),
    };
    server.load_around(area);
    // The highest non-water brick under (x + 5, z + 5): the lake bed.
    let probe = WorldBox {
        min: I64Vec3::new(x + 5, h - 200, z + 5),
        max: I64Vec3::new(x + 6, SEA_LEVEL, z + 6),
    };
    let mut bed: Option<Brick> = None;
    server.world.query(&server.reg, probe, |_, b| {
        if b.kind.colour != WATER && bed.is_none_or(|o| b.pos.y > o.pos.y) {
            bed = Some(b);
        }
    });
    let bed = bed.expect("a lake bed");
    // In quarter-unit columns.
    let q = brickstead_common::water::Q;
    let water_volume = |server: &Server| {
        let mut v = 0;
        for cz in area.min.z / 10..area.max.z / 10 {
            for cx in area.min.x / 10..area.max.x / 10 {
                for (lo, hi, _) in server
                    .world
                    .water_spans(cx, cz, area.min.y * q, area.max.y * q)
                {
                    v += hi - lo;
                }
            }
        }
        v
    };
    let before = water_volume(&server);
    a.send(ClientMsg::Position(
        bed.pos.as_dvec3() + DVec3::new(0.0, 100.0, 0.0),
    ))
    .unwrap();
    a.send(ClientMsg::Edit(1, EditOp::Remove(WireBrick::new(&bed))))
        .unwrap();
    server.tick();
    assert!(server.world.find(&server.reg, bed.key()).is_none(), "dug");
    for _ in 0..200 {
        server.tick();
        if server.flow.is_empty() {
            break;
        }
    }
    assert!(server.flow.is_empty(), "the water settles");
    let size = server.boxes_of(&bed)[0];
    let d = size.max - size.min;
    let hole = d.x / 10 * d.z / 10 * d.y * q;
    // The hole is under water now, and nothing more: the lake stays as
    // it was, its own water made good.
    assert_eq!(water_volume(&server), before + hole);
    let msgs = drain(&a);
    assert!(
        msgs.iter().any(|m| matches!(m, ServerMsg::Water { .. })),
        "clients see it fill"
    );
}

/// Loose water poured on a walled floor runs out flat and settles, none
/// of it lost or made; poured over the edge of a ledge, it falls.
#[test]
fn spilt_water_spreads_level_and_keeps_its_volume() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    // A floor 16 studs square, walled a plate high.
    for i in 0..2 {
        for j in 0..2 {
            put_piece(
                &mut server,
                "plate_8x8",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(i * 80, 0, j * 80),
                true,
            );
        }
    }
    let q = brickstead_common::water::Q;
    let floor = at.y + 4;
    for k in 0..16 {
        for (x, z) in [(k, -1), (k, 16), (-1, k), (16, k)] {
            put_piece(
                &mut server,
                "plate_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 0, z * 10),
                true,
            );
            put_piece(
                &mut server,
                "brick_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 4, z * 10),
                true,
            );
        }
    }
    // A column of water 4 × 4 studs, 12 plates high, in the middle.
    let (cx, cz) = (at.x / 10 + 6, at.z / 10 + 6);
    let volume = |server: &Server| -> i64 {
        (cz - 10..cz + 14)
            .flat_map(|z| (cx - 10..cx + 14).map(move |x| (x, z)))
            .flat_map(|(x, z)| {
                server
                    .world
                    .water_spans(x, z, (floor - 40) * q, (floor + 200) * q)
            })
            .map(|(lo, hi, _)| hi - lo)
            .sum()
    };
    for z in cz..cz + 4 {
        for x in cx..cx + 4 {
            server.world.set_water(
                x,
                z,
                floor * q,
                (floor + 48) * q,
                &[(floor * q, (floor + 48) * q, false)],
            );
        }
    }
    server.stir(WorldBox {
        min: I64Vec3::new(cx * 10, floor, cz * 10),
        max: I64Vec3::new(cx * 10 + 40, floor + 48, cz * 10 + 40),
    });
    let poured = volume(&server);
    assert_eq!(poured, 16 * 48 * q);
    let mut ticks = 0;
    while !server.flow.is_empty() && ticks < 3000 {
        server.tick();
        ticks += 1;
    }
    assert!(server.flow.is_empty(), "settles");
    assert_eq!(volume(&server), poured, "none lost or made");
    // Spread over the floor: 16 × 48 units over 256 columns is 3 units
    // deep, give or take the film where it stops.
    let levels: Vec<i64> = (0..16)
        .flat_map(|z| (0..16).map(move |x| (x, z)))
        .map(|(x, z)| {
            let s = server.world.water_spans(
                at.x / 10 + x,
                at.z / 10 + z,
                floor * q,
                (floor + 200) * q,
            );
            s.iter().map(|(lo, hi, _)| hi - lo).sum::<i64>()
        })
        .collect();
    let (lo, hi) = (*levels.iter().min().unwrap(), *levels.iter().max().unwrap());
    eprintln!("levels {lo}..{hi} steps after {ticks} ticks");
    assert!(lo > 0, "reaches the walls");
    assert!(hi - lo <= 2 * q, "level to within two units: {lo}..{hi}");

    // A plate of natural water under a film of loose: the loose sinks
    // in, and the natural stays as it was.
    for z in 0..16 {
        for x in 0..16 {
            let (x, z) = (at.x / 10 + x, at.z / 10 + z);
            let (a, b, c) = (floor * q, (floor + 4) * q, (floor + 6) * q);
            server
                .world
                .set_water(x, z, a, (floor + 200) * q, &[(a, b, true), (b, c, false)]);
        }
    }
    server.stir(WorldBox {
        min: I64Vec3::new(at.x, floor, at.z),
        max: I64Vec3::new(at.x + 160, floor + 8, at.z + 160),
    });
    let mut ticks = 0;
    while !server.flow.is_empty() && ticks < 3000 {
        server.tick();
        ticks += 1;
    }
    let (mut natural, mut loose) = (0, 0);
    for z in 0..16 {
        for x in 0..16 {
            for (lo, hi, n) in
                server
                    .world
                    .water_spans(at.x / 10 + x, at.z / 10 + z, floor * q, (floor + 200) * q)
            {
                *if n { &mut natural } else { &mut loose } += hi - lo;
            }
        }
    }
    assert_eq!((natural, loose), (256 * 4 * q, 0), "after {ticks} ticks");
}

/// A pool up in the sky at `at`: a floor `n` × `n` studs of natural
/// plates, but for the studs in `holes` (from `at`, for a spring or drain
/// set in it), walled a plate and a brick high. Returns the floor's top.
pub fn walled_pool(server: &mut Server, at: I64Vec3, n: i64, holes: &[(i64, i64)]) -> i64 {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let id = Orientation::IDENTITY;
    for x in 0..n {
        for z in 0..n {
            // A hole has a plate under it.
            let y = if holes.contains(&(x, z)) { -4 } else { 0 };
            put_piece(
                server,
                "plate_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, y, z * 10),
                true,
            );
        }
    }
    for k in 0..n {
        for (x, z) in [(k, -1), (k, n), (-1, k), (n, k)] {
            put_piece(
                server,
                "plate_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 0, z * 10),
                true,
            );
            put_piece(
                server,
                "brick_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 4, z * 10),
                true,
            );
        }
    }
    at.y + 4
}

/// How deep the water over stud column (x, z) is above `floor`, in steps
/// (all of it, wherever it is up to 200 units over).
pub fn wet(server: &Server, x: i64, z: i64, floor: i64) -> i64 {
    let q = brickstead_common::water::Q;
    server
        .world
        .water_spans(x, z, floor * q, (floor + 200) * q)
        .iter()
        .map(|(lo, hi, _)| hi - lo)
        .sum()
}

/// Ticks until the water's still (at most `max`): nothing waits to run
/// and a tick changes none. Returns how many.
pub fn still_water(server: &mut Server, max: u32) -> u32 {
    let mut ticks = 0;
    loop {
        let sent = server.flow.sent;
        server.tick();
        ticks += 1;
        if ticks >= max || (ticks > 5 && server.flow.is_empty() && server.flow.sent == sent) {
            return ticks;
        }
    }
}

#[test]
fn a_spring_fills_a_walled_pool_a_plate_over_it_and_stops() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let q = brickstead_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let floor = walled_pool(&mut server, at, 8, &[]);
    let (sx, sz) = (at.x / 10 + 3, at.z / 10 + 3);
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        Orientation::IDENTITY,
        at + I64Vec3::new(30, 4, 30),
        false,
    );
    let ticks = still_water(&mut server, 5000);
    assert!(ticks < 5000, "settles");
    let columns: Vec<(i64, i64)> = (0..8)
        .flat_map(|z| (0..8).map(move |x| (at.x / 10 + x, at.z / 10 + z)))
        .collect();
    let volume = |server: &Server| {
        columns
            .iter()
            .map(|&(x, z)| wet(server, x, z, floor))
            .sum::<i64>()
    };
    for &(x, z) in &columns {
        let w = wet(&server, x, z, floor);
        if (x, z) == (sx, sz) {
            // Over the spring, its cell: a plate.
            assert_eq!(w, 4 * q);
        } else {
            // Two plates deep, give or take the slope of a step a column
            // it settles at.
            assert!(
                (8 * q - 16..=8 * q).contains(&w),
                "{x},{z}: {w} after {ticks} ticks"
            );
        }
        assert!(
            server
                .world
                .water_spans(x, z, (floor + 8) * q, (floor + 200) * q)
                .is_empty(),
            "none over the spring's cell"
        );
    }
    eprintln!("filled in {ticks} ticks");
    // Full, it rests.
    let full = volume(&server);
    let sent = server.flow.sent;
    for _ in 0..200 {
        server.tick();
        assert!(server.flow.is_empty());
    }
    assert_eq!(server.flow.sent, sent, "nothing changes");
    assert_eq!(volume(&server), full);
}

/// On open ground, what a spring makes runs out to a film a step a column
/// thinner (or more) as it goes, and stops: a long trough a stud wide has
/// water up to 128 studs (two plates of steps) either side of the spring,
/// and none at its ends.
#[test]
fn what_a_spring_makes_stops_as_a_film() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let q = brickstead_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -1000);
    let _a = join(&mut server, (at + I64Vec3::new(0, 0, 1000)).as_dvec3());
    let id = Orientation::IDENTITY;
    let len = 320;
    for k in 0..len / 8 {
        put_piece(
            &mut server,
            "plate_1x8",
            c::DARK_GREY,
            id,
            at + I64Vec3::new(0, 0, k * 80),
            true,
        );
        for x in [-10, 10] {
            put_piece(
                &mut server,
                "brick_1x8",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x, 0, k * 80),
                true,
            );
        }
    }
    let floor = at.y + 4;
    let mid = len / 2;
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(0, 4, mid * 10),
        false,
    );
    let ticks = still_water(&mut server, 20_000);
    let levels: Vec<i64> = (0..len)
        .map(|k| wet(&server, at.x / 10, at.z / 10 + k, floor))
        .collect();
    assert!(ticks < 20_000, "settles");
    let reach = levels
        .iter()
        .enumerate()
        .filter(|(_, w)| **w > 0)
        .map(|(k, _)| (k as i64 - mid).abs())
        .max()
        .unwrap();
    let volume: i64 = levels.iter().sum();
    eprintln!(
        "reaches {reach} studs, {} units of water, after {ticks} ticks",
        volume / q
    );
    // Its floor's layer full beside it, and the next layer nearly.
    assert!(levels[mid as usize - 1] > 4 * q, "full beside the spring");
    // A step a column thinner (or more) from two plates' head.
    assert!(reach <= 8 * q + 8, "stops: reaches {reach}");
    assert!(
        levels[0] == 0 && levels[len as usize - 1] == 0,
        "dry at the ends"
    );
    let sent = server.flow.sent;
    for _ in 0..200 {
        server.tick();
        assert!(server.flow.is_empty());
    }
    assert_eq!(server.flow.sent, sent, "nothing changes");
    let again: i64 = (0..len)
        .map(|k| wet(&server, at.x / 10, at.z / 10 + k, floor))
        .sum();
    assert_eq!(again, volume, "stays put");
}

#[test]
fn a_drain_empties_a_pool_to_a_film() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let q = brickstead_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let floor = walled_pool(&mut server, at, 8, &[(0, 0)]);
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        Orientation::IDENTITY,
        at,
        false,
    );
    // Two plates of loose water over the floor, and over the drain set in
    // it.
    let columns: Vec<(i64, i64)> = (0..8)
        .flat_map(|z| (0..8).map(move |x| (at.x / 10 + x, at.z / 10 + z)))
        .collect();
    for &(x, z) in &columns {
        server.world.set_water(
            x,
            z,
            floor * q,
            (floor + 8) * q,
            &[(floor * q, (floor + 8) * q, false)],
        );
    }
    server.stir(WorldBox {
        min: I64Vec3::new(at.x, floor, at.z),
        max: I64Vec3::new(at.x + 80, floor + 8, at.z + 80),
    });
    let volume = |server: &Server| {
        columns
            .iter()
            .map(|&(x, z)| wet(server, x, z, floor))
            .sum::<i64>()
    };
    let poured = volume(&server);
    let ticks = still_water(&mut server, 20_000);
    assert!(ticks < 20_000, "settles");
    let left = volume(&server);
    let most = columns
        .iter()
        .map(|&(x, z)| wet(&server, x, z, floor))
        .max()
        .unwrap();
    eprintln!("{left} of {poured} steps left, at most {most} a column, after {ticks} ticks");
    // At most a step a column further from the drain.
    assert!(left * 10 < poured, "drained: {left} of {poured}");
    assert!(most <= q, "a film: {most}");
}

/// A spring on a pool's floor and a drain set in it at the opposite
/// corner: the water runs from one to the other and its level stays put,
/// never over the spring's cell.
#[test]
fn a_spring_and_a_drain_keep_a_pool_steady() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let q = brickstead_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let floor = walled_pool(&mut server, at, 8, &[(7, 7)]);
    let id = Orientation::IDENTITY;
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(0, 4, 0),
        false,
    );
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        id,
        at + I64Vec3::new(70, 0, 70),
        false,
    );
    let columns: Vec<(i64, i64)> = (0..8)
        .flat_map(|z| (0..8).map(move |x| (at.x / 10 + x, at.z / 10 + z)))
        .collect();
    let volume = |server: &Server| {
        columns
            .iter()
            .map(|&(x, z)| wet(server, x, z, floor))
            .sum::<i64>()
    };
    let mut seen = Vec::new();
    for t in 1..=3000 {
        server.tick();
        if t % 500 == 0 {
            seen.push(volume(&server));
        }
    }
    eprintln!("volume every 500 ticks: {seen:?}");
    for &(x, z) in &columns {
        assert!(
            server
                .world
                .water_spans(x, z, (floor + 8) * q, (floor + 200) * q)
                .is_empty(),
            "none over the spring's cell"
        );
    }
    let (a, b) = (seen[2], seen[5]);
    assert!(a > 0, "the spring runs");
    assert!((a - b).abs() * 10 <= a, "steady: {seen:?}");
    // What comes running into the drain's corner goes down it, and doesn't
    // fill that up.
    assert!(wet(&server, at.x / 10 + 6, at.z / 10 + 6, floor) < 4 * q);
}

/// A spring with a light pipe beside it runs only while the pipe is on: a
/// switch turns it on and off.
#[test]
fn a_switch_turns_a_spring_on_and_off() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::water::CELL;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    let v = |x, y, z| at + I64Vec3::new(x, y, z);
    put_piece(&mut server, "plate_4x4", c::COPPER, id, v(0, 0, 0), true);
    put_piece(&mut server, "battery_1x1", c::BLACK, id, v(0, 4, 0), false);
    let switch = put_piece(&mut server, "switch_off", c::RED, id, v(10, 4, 0), false);
    put_piece(&mut server, "pipe_1x4", c::WHITE, id, v(20, 4, 0), false);
    let spring = put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        v(30, 4, 10),
        false,
    );
    // A cup on top of it, so what it makes stays there.
    for (x, z) in [(20, 10), (40, 10), (30, 0), (30, 20)] {
        put_piece(
            &mut server,
            "plate_1x1",
            c::DARK_GREY,
            id,
            v(x, 8, z),
            false,
        );
    }
    let cell = (spring.pos.x / 10, (spring.pos.y + 4) / 4, spring.pos.z / 10);
    let held = |server: &Server| {
        let q = brickstead_common::water::Q;
        let base = cell.1 * 4 * q;
        server
            .world
            .water_spans(cell.0, cell.2, base, base + CELL)
            .iter()
            .map(|(lo, hi, _)| hi - lo)
            .sum::<i64>()
    };
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(held(&server), 0, "off while its pipe is");
    assert!(server.grid.taps().is_empty());
    a.send(ClientMsg::Toggle(WireBrick::new(&switch))).unwrap();
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(held(&server), CELL, "on with its pipe");
    assert_eq!(server.grid.taps().len(), 1);
    // Off again, it makes no more: take its water out and it stays dry.
    let mut on = switch;
    on.kind.shape = server.reg.by_name("switch_on").unwrap();
    a.send(ClientMsg::Toggle(WireBrick::new(&on))).unwrap();
    for _ in 0..30 {
        server.tick();
    }
    assert!(server.grid.taps().is_empty());
    let q = brickstead_common::water::Q;
    let base = cell.1 * 4 * q;
    server
        .world
        .set_water(cell.0, cell.2, base, base + CELL, &[]);
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(held(&server), 0, "off again");
}

/// Dev aid: builds springs and drains near spawn into a save, for
/// screenshots: `BRICKSTEAD_DEMO=dir cargo test -p brickstead-server
/// water_demo -- --ignored`, then run the client with
/// `BRICKSTEAD_SAVES=dir`. Up in the air 30 studs past spawn (towards
/// -z): a pool a spring fills, one a spring runs down to a drain set in
/// its floor, and a spring and drain at rest (a dark pipe beside the
/// spring) on a deck between.
#[test]
#[ignore]
fn water_demo() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let seed: u64 = std::env::var("BRICKSTEAD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let dir = root.join(format!("seed-{seed}"));
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    let spawn = server.spawn().floor().as_i64vec3();
    let (x0, z0) = (
        spawn.x.div_euclid(10) * 10 - 120,
        spawn.z.div_euclid(10) * 10 - 300,
    );
    let top = (0..=26)
        .flat_map(|i| (0..=8).map(move |j| (i, j)))
        .map(|(i, j)| server.wg.surface_height(x0 + i * 10, z0 + j * 10))
        .max()
        .unwrap();
    let y = (top.max(spawn.y) + 40).div_euclid(4) * 4;
    eprintln!("spawn {spawn:?}, pools at {x0},{y},{z0}");
    let at = I64Vec3::new(x0, y, z0);
    let id = Orientation::IDENTITY;
    walled_pool(&mut server, at, 8, &[]);
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(30, 4, 30),
        false,
    );
    let b = at + I64Vec3::new(180, 0, 0);
    walled_pool(&mut server, b, 8, &[(7, 7)]);
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        b + I64Vec3::new(0, 4, 0),
        false,
    );
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        id,
        b + I64Vec3::new(70, 0, 70),
        false,
    );
    // Between them, a deck with a spring held off and a drain.
    put_piece(
        &mut server,
        "plate_6x6",
        c::LIGHT_GREY,
        id,
        at + I64Vec3::new(100, 0, 10),
        true,
    );
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(120, 4, 30),
        false,
    );
    put_piece(
        &mut server,
        "pipe_1x2",
        c::WHITE,
        id,
        at + I64Vec3::new(110, 4, 30),
        false,
    );
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        id,
        at + I64Vec3::new(130, 4, 30),
        false,
    );
    for _ in 0..1500 {
        server.tick();
    }
    server.save();
    std::fs::write(
        dir.join("world.txt"),
        format!("name=Water (seed {seed})\nseed={seed}\n"),
    )
    .unwrap();
}

/// A world to look at running water in (`BRICKSTEAD_DEMO`: where to save it,
/// `BRICKSTEAD_SEED`): a river let into a channel that steps down between
/// ledges, over a cliff, and out through a drain.
#[test]
#[ignore]
fn stream_demo() {
    use brickstead_common::colour as c;
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let seed: u64 = std::env::var("BRICKSTEAD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let dir = root.join(format!("seed-{seed}"));
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    let id = brickstead_common::orientation::Orientation::IDENTITY;
    let spawn = server.spawn().floor().as_i64vec3();
    let at = I64Vec3::new(
        spawn.x.div_euclid(10) * 10,
        (spawn.y + 600).div_euclid(4) * 4,
        spawn.z.div_euclid(10) * 10,
    );
    let _a = join(&mut server, at.as_dvec3());
    server.load_around(WorldBox {
        min: at - I64Vec3::new(100, 400, 100),
        max: at + I64Vec3::new(700, 200, 200),
    });
    // The floor's top, in plates.
    let floor = |x: i64| match x {
        ..8 => 0,
        8..32 => -(x - 4) / 4,
        32..44 => -10 - (x - 32) / 6,
        _ => -52,
    };
    let mut put = |x: i64, y: i64, z: i64, colour| {
        let p = at + I64Vec3::new(x * 10, y * 4, z * 10);
        put_piece(&mut server, "plate_1x1", colour, id, p, true);
    };
    for x in -1..64i64 {
        let (here, next) = (floor(x), floor(x + 1).min(floor(x)));
        for z in -3..11i64 {
            let ledge = !(0..8).contains(&z);
            let wall = !(-2..10).contains(&z) || x == -1 || x == 63;
            let top = here
                + if wall {
                    12
                } else if ledge {
                    3
                } else {
                    0
                };
            for y in next - 1..top {
                put(x, y, z, if ledge { c::DARK_TAN } else { c::DARK_GREY });
            }
        }
    }
    let p = at + I64Vec3::new(620, floor(62) * 4, 40);
    put_piece(&mut server, "drain", c::DARK_BLUE, id, p, false);
    let river = WorldBox {
        min: at,
        max: at + I64Vec3::new(80, 12, 80),
    };
    server.world.flood(river);
    server.stir(river);
    for _ in 0..1800 {
        server.tick();
    }
    server.save();
    std::fs::write(
        dir.join("world.txt"),
        format!("name=Stream (seed {seed})\nseed={seed}\n"),
    )
    .unwrap();
    eprintln!("the river's corner: {at:?}");
}

/// A river let out over a beach into the sea: the water runs on for ever,
/// but steadily, so what's drawn of it (each column's water to the
/// nearest unit) soon hardly changes, and none hangs at the sea's edge.
#[test]
fn water_running_out_of_a_river_runs_steadily() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    let q = brickstead_common::water::Q;
    // Along x: the river (0..4), two plates up, the beach (4..14) and the
    // sea (14..20), 4 studs wide, walled round. The beach's floor tops out
    // at `f`, then
    // a plate lower from 9 on; the sea's lies two plates lower still,
    // full of natural water up to the beach's.
    let f = at.y + 4;
    for x in -1..21 {
        for z in -1..5 {
            let wall = x == -1 || x == 20 || z == -1 || z == 4;
            let y = match x {
                _ if wall => at.y + 8,
                ..4 => at.y + 8,
                9..14 => at.y - 4,
                14.. => at.y - 12,
                _ => at.y,
            };
            // Solid down to the sea's floor.
            for y in (at.y - 12..=y).step_by(4) {
                put_piece(
                    &mut server,
                    "plate_1x1",
                    c::DARK_GREY,
                    id,
                    at + I64Vec3::new(x * 10, y - at.y, z * 10),
                    true,
                );
            }
            if wall {
                for k in 0..3 {
                    put_piece(
                        &mut server,
                        "brick_1x1",
                        c::DARK_GREY,
                        id,
                        at + I64Vec3::new(x * 10, 12 + 12 * k, z * 10),
                        true,
                    );
                }
            }
        }
    }
    server.world.flood(WorldBox {
        min: I64Vec3::new(at.x + 140, f - 12, at.z),
        max: I64Vec3::new(at.x + 200, f - 4, at.z + 40),
    });
    server.world.flood(WorldBox {
        min: I64Vec3::new(at.x, f + 8, at.z),
        max: I64Vec3::new(at.x + 40, f + 16, at.z + 40),
    });
    server.stir(WorldBox {
        min: I64Vec3::new(at.x, f - 12, at.z),
        max: I64Vec3::new(at.x + 200, f + 16, at.z + 40),
    });
    // As a client has it (`water::steady`) and draws it: each span's ends
    // to the nearest unit.
    use brickstead_common::water::{Span, steady};
    let base = (f - 40) * q;
    let column = |server: &Server, x: i64, z: i64| -> Vec<Span> {
        server
            .world
            .water_spans(at.x / 10 + x, at.z / 10 + z, base, (f + 40) * q)
            .iter()
            .map(|&(lo, hi, natural)| Span {
                lo: (lo - base) as u16,
                hi: (hi - base) as u16,
                natural,
                fluid: Default::default(),
            })
            .collect()
    };
    let cols: Vec<(i64, i64)> = (0..4).flat_map(|z| (0..20).map(move |x| (x, z))).collect();
    let mut client: Vec<Vec<Span>> = vec![Vec::new(); cols.len()];
    let see = |server: &Server, client: &mut Vec<Vec<Span>>| -> Vec<Vec<(i64, i64)>> {
        cols.iter()
            .zip(client.iter_mut())
            .map(|(&(x, z), have)| {
                *have = steady(have, &column(server, x, z));
                have.iter()
                    .map(|s| {
                        (
                            (s.lo as i64 + q / 2).div_euclid(q),
                            (s.hi as i64 + q / 2).div_euclid(q),
                        )
                    })
                    .filter(|(lo, hi)| hi > lo)
                    .collect()
            })
            .collect()
    };
    for _ in 0..600 {
        server.tick();
        see(&server, &mut client);
    }
    let settled = see(&server, &mut client);
    let (mut last, mut changes) = (settled.clone(), 0);
    for _ in 0..60 {
        server.tick();
        let now = see(&server, &mut client);
        changes += last.iter().zip(&now).filter(|(a, b)| a != b).count();
        last = now;
    }
    // It reaches the sea.
    let reached = (0..4).any(|z| !settled[(z * 20 + 13) as usize].is_empty());
    assert!(reached, "runs over the beach: {:?}", &settled[..20]);
    // (Water that runs has slow waves, so now and then one does.)
    assert!(
        changes <= 8,
        "{changes} of {} columns drawn anew in 60 ticks: {:?}",
        cols.len(),
        &settled[..20]
    );
}

/// A shaft of open air over a plate, `w` studs square inside, walled in,
/// `h` plates tall and open at the top: the lowest open cell's corner.
pub fn shaft(server: &mut Server, at: I64Vec3, w: i64, h: i64) {
    use brickstead_common::colour as c;
    let id = brickstead_common::orientation::Orientation::IDENTITY;
    for y in 0..h {
        for z in -1..=w {
            for x in -1..=w {
                let wall = x < 0 || z < 0 || x == w || z == w;
                if wall || y == 0 {
                    let p = at + I64Vec3::new(x * 10, (y - 1) * 4, z * 10);
                    put_piece(server, "plate_1x1", c::DARK_GREY, id, p, true);
                }
            }
        }
    }
}

/// Aether rises from where it wells up, stands in a steady column, and is
/// gone twenty bricks up; under a ceiling it pools.
#[test]
fn aether_rises_and_fades_away() {
    use brickstead_common::water::{CELL, Fluid, Q, RISE};
    let mut server = Server::new(1, None);
    let spawn = server.spawn().floor().as_i64vec3();
    let _a = join(&mut server, spawn.as_dvec3());
    let at = I64Vec3::new(
        spawn.x.div_euclid(10) * 10,
        spawn.y.div_euclid(4) * 4 + 400,
        spawn.z.div_euclid(10) * 10,
    );
    shaft(&mut server, at, 1, 3);
    let (x, z, base) = (at.x / 10, at.z / 10, at.y * Q);
    // Everything up there is loaded.
    server.load_around(WorldBox {
        min: at - 50,
        max: at + I64Vec3::new(50, 2 * RISE, 50),
    });
    let source = [(base, base + CELL, true, Fluid::Aether)];
    server.world.set_fluid(x, z, base, base + CELL, &source);
    server.stir(WorldBox {
        min: at,
        max: at + I64Vec3::new(10, 4, 10),
    });
    let spans = |server: &Server, x: i64, z: i64| {
        server
            .world
            .fluid_spans(x, z, base - 100 * Q, base + 2 * RISE * Q)
    };
    let mut tops = Vec::new();
    for t in 0..600 {
        server.tick();
        if t >= 500 {
            tops.push(spans(&server, x, z).last().unwrap().1 - base);
        }
    }
    let (lo, hi) = (*tops.iter().min().unwrap(), *tops.iter().max().unwrap());
    assert!(hi <= RISE * Q, "gone by {}: {}", RISE, hi / Q);
    assert!(lo >= (RISE - 8) * Q, "and gets there: {}", lo / Q);
    let gap = spans(&server, x, z)
        .windows(2)
        .map(|w| w[1].0 - w[0].1)
        .max();
    assert!(gap < Some(CELL), "in a whole column: {gap:?}");
    let beside: usize = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .iter()
        .map(|d| spans(&server, x + d.0, z + d.1).len())
        .sum();
    assert_eq!(beside, 0, "straight up");
}

/// Lava runs, slower than water.
#[test]
fn lava_runs_slower_than_water() {
    use brickstead_common::water::{Fluid, Q};
    let run = |fluid: Fluid| {
        let mut server = Server::new(1, None);
        let spawn = server.spawn().floor().as_i64vec3();
        let _a = join(&mut server, spawn.as_dvec3());
        let at = I64Vec3::new(
            spawn.x.div_euclid(10) * 10,
            spawn.y.div_euclid(4) * 4 + 400,
            spawn.z.div_euclid(10) * 10,
        );
        shaft(&mut server, at, 4, 8);
        let (x, z, b) = (at.x / 10, at.z / 10, at.y * Q);
        let s = [(b, b + 16 * Q, false, fluid)];
        server.world.set_fluid(x, z, b, b + 16 * Q, &s);
        server.stir(WorldBox {
            min: at,
            max: at + I64Vec3::new(40, 32, 40),
        });
        let mut ticks = 0;
        while !server.flow.is_empty() && ticks < 4000 {
            server.tick();
            ticks += 1;
        }
        assert!(server.flow.is_empty(), "{fluid:?} settles");
        let mut sums = [0; 3];
        for (i, j) in (0..16).map(|k| (k % 4, k / 4)) {
            for s in server.world.fluid_spans(x + i, z + j, b, b + 32 * Q) {
                sums[s.3.index() as usize] += s.1 - s.0;
            }
        }
        (ticks, sums)
    };
    let (water, _) = run(Fluid::Water);
    let (lava, sums) = run(Fluid::Lava);
    assert_eq!(sums, [0, 16 * Q, 0]);
    assert!(lava > 3 * water, "{lava} ticks to {water}");
}

/// Where a heavenly city's water falls off its island, it stays as it is
/// when somebody builds beside it, and doesn't keep the server busy.
#[test]
fn a_citys_falls_stay_put_when_stirred() {
    use brickstead_common::orientation::Orientation;
    use brickstead_worldgen::realms::{Isle, Isles, Stack, Stuff, isles_round};
    let isles = isles_round(1, (0.0, 0.0), 60_000.0);
    let city = isles.into_iter().find(|i| i.0 == Isle::City).unwrap().1;
    let (cx, cz) = (city.x as i64, city.z as i64);
    let area = |v: i64| (v - 4000, v + 4000);
    let built = Isles::near(1, area(cx), area(cz)).cities(area(cx), area(cz));
    let mut stack = Stack::default();
    // The outermost column of a fall, and its foot and top.
    let (x, z, lo, hi) = (0..160_000i64)
        .map(|k| (cx + (k % 400 - 200) * 20 + 5, cz + (k / 400 - 200) * 20 + 5))
        .find_map(|(x, z)| {
            built.at(x, z, &mut stack);
            let mut falls = stack.runs.iter().filter(|r| r.2 == Stuff::Water);
            let fall = falls.find(|r| r.1 - r.0 > 500)?;
            Some((x, z, fall.0, fall.1))
        })
        .expect("a fall");
    let mut server = Server::new(1, None);
    let _a = join(&mut server, DVec3::new(x as f64, hi as f64, z as f64));
    let at = I64Vec3::new(x - 5, (lo + hi) / 2 / 12 * 12, z - 5);
    let r = I64Vec3::new(200, 900, 200);
    server.load_around(WorldBox {
        min: at - r,
        max: at + r,
    });
    let wet = |server: &Server| {
        let mut n = 0;
        for i in -20..20 {
            for j in -20..20 {
                let (x, z) = (at.x / 10 + i, at.z / 10 + j);
                let q = brickstead_common::water::Q;
                let spans = server
                    .world
                    .fluid_spans(x, z, (at.y - 900) * q, (at.y + 900) * q);
                n += spans.iter().map(|s| (s.1 - s.0) / q).sum::<i64>();
            }
        }
        n
    };
    let before = wet(&server);
    assert!(before > 10_000, "{before}");
    // In the fall itself.
    put_piece(
        &mut server,
        "brick_1x1",
        brickstead_common::colour::WHITE,
        Orientation::IDENTITY,
        at,
        true,
    );
    let mut worst = std::time::Duration::ZERO;
    for _ in 0..600 {
        let t = std::time::Instant::now();
        server.tick();
        worst = worst.max(t.elapsed());
    }
    let after = wet(&server);
    println!("{before} {after} worst {worst:?}");
    assert!((after - before).abs() < before / 20, "{before}, {after}");
}

/// A channel `wide` studs across that goes down a plate every six studs, from
/// a river three plates deep at its head, walled in and `long` studs long.
/// Returns the corner of its floor by the river.
pub fn channel(server: &mut Server, at: I64Vec3, wide: i64, long: i64) -> I64Vec3 {
    use brickstead_common::colour as c;
    let id = brickstead_common::orientation::Orientation::IDENTITY;
    server.load_around(WorldBox {
        min: at - I64Vec3::new(100, long / 6 * 4 + 50, 50),
        max: at + I64Vec3::new(long * 10 + 50, 100, wide * 10 + 50),
    });
    let floor = |x: i64| if x < 0 { 0 } else { -x.div_euclid(6) * 4 };
    for x in (-6..long).step_by(2) {
        for z in (0..wide).step_by(2) {
            let p = at + I64Vec3::new(x * 10, floor(x) - 4, z * 10);
            put_piece(server, "plate_2x2", c::DARK_GREY, id, p, true);
        }
        for z in [-2, wide] {
            for up in 0..3 {
                let p = at + I64Vec3::new(x * 10, floor(x) - 4 + up * 12, z * 10);
                put_piece(server, "brick_2x2", c::DARK_GREY, id, p, true);
            }
        }
    }
    for z in (0..wide).step_by(2) {
        for up in 0..3 {
            let p = at + I64Vec3::new(-80, -4 + up * 12, z * 10);
            put_piece(server, "brick_2x2", c::DARK_GREY, id, p, true);
        }
    }
    let river = WorldBox {
        min: at - I64Vec3::new(60, 0, 0),
        max: at + I64Vec3::new(0, 12, wide * 10),
    };
    server.world.flood(river);
    server.stir(river);
    at
}

/// How far (studs) down such a channel there's at least `deep` steps of water.
pub fn front(server: &Server, at: I64Vec3, wide: i64, long: i64, deep: i64) -> i64 {
    let q = brickstead_common::water::Q;
    let depth = |x: i64, z: i64| -> i64 {
        let f = at.y - x / 6 * 4;
        (server
            .world
            .water_spans(at.x / 10 + x, at.z / 10 + z, f * q, (f + 40) * q)
            .iter())
        .map(|s| s.1 - s.0)
        .sum()
    };
    (0..long)
        .rev()
        .find(|&x| (0..wide).any(|z| depth(x, z) >= deep))
        .unwrap_or(0)
}

/// How far a river let into a channel gets, and what a tick of it costs. To
/// measure: `cargo test --release -p brickstead-server what_a_flood_costs --
/// --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_a_flood_costs() {
    for wide in [8, 24, 48] {
        let mut server = Server::new(1, None);
        let at = I64Vec3::new(0, 4000, -400);
        let _a = join(&mut server, at.as_dvec3());
        let long = 300;
        channel(&mut server, at, wide, long);
        let (mut ms, mut far) = (Vec::new(), Vec::new());
        for t in 1..=600 {
            let began = std::time::Instant::now();
            server.flow();
            ms.push(began.elapsed().as_secs_f64() * 1e3);
            if [30, 150, 300, 600].contains(&t) {
                far.push(front(&server, at, wide, long, 16));
            }
        }
        let mean = ms.iter().sum::<f64>() / ms.len() as f64;
        ms.sort_by(f64::total_cmp);
        println!(
            "{wide} wide: {far:?} studs after 1, 5, 10, 20 s; mean {mean:.2} ms, 99% {:.2}, worst {:.2}; sent {}",
            ms[ms.len() * 99 / 100],
            ms[ms.len() - 1],
            server.flow.sent,
        );
    }
}

/// A river let into a channel runs down it, a wide one as well as a narrow.
#[test]
fn a_river_let_out_runs_far_however_wide_it_is() {
    for wide in [6, 30] {
        let mut server = Server::new(1, None);
        let at = I64Vec3::new(0, 4000, -400);
        let _a = join(&mut server, at.as_dvec3());
        channel(&mut server, at, wide, 120);
        for _ in 0..30 * 5 {
            server.flow();
        }
        let far = front(&server, at, wide, 120, 16);
        assert!(far > 80, "{wide} wide: {far} studs in 5 s");
    }
}

/// A world to look at water coming in (`BRICKSTEAD_DEMO`: where to save it):
/// a river behind a dam, at the head of a channel that ends in a cliff. Break
/// the dam (`B`) from the camera it says.
#[test]
#[ignore]
fn dam_demo() {
    use brickstead_common::colour as c;
    let dir = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap()).join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let spawn = server.spawn().floor().as_i64vec3();
    let at =
        (spawn + I64Vec3::Y * 600).div_euclid(I64Vec3::new(10, 4, 10)) * I64Vec3::new(10, 4, 10);
    let _a = join(&mut server, at.as_dvec3());
    let id = brickstead_common::orientation::Orientation::IDENTITY;
    for up in 0..3 {
        let p = at + I64Vec3::new(0, up * 12, 0);
        put_piece(&mut server, "brick_1x8", c::RED, id, p, true);
    }
    channel(&mut server, at, 8, 60);
    for _ in 0..30 {
        server.tick();
    }
    server.save();
    std::fs::write(dir.join("world.txt"), "name=Dam\nseed=1\n").unwrap();
    eprintln!("the dam's corner: {at:?}");
}
