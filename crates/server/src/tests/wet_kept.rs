//! Water that's to stay as it is, or go on as it was: at rest and stirred,
//! saved as it falls, and left behind by everybody.

use super::wet::{Site, heap_of, held_in};
use super::*;
use brickstead_common::colour as c;
use brickstead_common::orientation::Orientation;
use brickstead_common::water::Q;

/// A tight box with any heap of bricks in it and a lot of water over that,
/// about to fall. Its corners, a good bit further out.
fn about_to_fall(server: &mut Server, at: I64Vec3, seed: u64) -> (I64Vec3, I64Vec3) {
    let mut site = Site::new(server, at);
    site.walls(c::DARK_GREY, ([-8, 0, -8], [18, 42, 18]));
    site.fill(c::DARK_GREY, ([-8, -1, -8], [18, 1, 18]));
    heap_of(&mut site, seed, false);
    for (x, z) in [(-7, -7), (6, 6), (-7, 6)] {
        site.water(([x, 30, z], [3, 6, 3]));
    }
    (site.world([-14, -10, -14]), site.world([16, 60, 16]))
}

/// Cells of water with neither water, a brick nor anything else under them.
fn hanging(server: &Server, (lo, hi): (I64Vec3, I64Vec3)) -> Vec<(i64, i64, i64)> {
    let mut solid = Default::default();
    let all = held_in(server, lo, hi);
    let mut out: Vec<_> = (all.keys())
        .map(|&(x, y, z)| (x, y - 1, z))
        .filter(|under| !all.contains_key(under) && !server.blocked(&mut solid, *under))
        .collect();
    out.sort_unstable();
    out
}

/// Let it run till there's nothing to do for it for a second.
fn rest(server: &mut Server) -> bool {
    let mut quiet = 0;
    for _ in 0..1800 {
        let sent = server.flow.sent;
        server.tick();
        quiet = if server.flow.sent == sent {
            quiet + 1
        } else {
            0
        };
        if quiet > 40 {
            return true;
        }
    }
    false
}

#[test]
fn water_at_rest_stays_as_it_is_whoever_stirs_it() {
    for seed in 0..6 {
        let mut server = Server::new(1, None);
        let at = I64Vec3::new(40 * seed, 4000 + 4 * seed, 30 * seed);
        let _a = join(&mut server, at.as_dvec3());
        let all = about_to_fall(&mut server, at, seed as u64);
        assert!(rest(&mut server), "{seed}");
        let was = held_in(&server, all.0, all.1);
        for k in 0..10 {
            server.stir(WorldBox {
                min: all.0,
                max: all.1,
            });
            for _ in 0..20 {
                server.tick();
            }
            let is = held_in(&server, all.0, all.1);
            let moved = was.iter().filter(|(c, n)| is.get(c) != Some(n)).count();
            assert_eq!(
                moved,
                0,
                "{seed}: of {} cells, stirred {k} times",
                was.len()
            );
        }
    }
}

/// Saved as it falls and runs, it goes on from there when it's loaded.
#[test]
fn water_saved_as_it_falls_goes_on_falling() {
    for (seed, ticks) in [(0, 3), (1, 8), (2, 15), (3, 30), (4, 45)] {
        let (dir, saves) = temp_saves("wet-falls");
        let mut server = Server::new(1, Some(saves()));
        let at = I64Vec3::new(40 * seed, 4000 + 4 * seed, 30 * seed);
        let a = join(&mut server, at.as_dvec3());
        let all = about_to_fall(&mut server, at, seed as u64);
        for _ in 0..ticks {
            server.tick();
        }
        let whole = |s: &Server| held_in(s, all.0, all.1).values().sum::<i64>();
        let begun = whole(&server);
        server.save();
        drop((a, server));

        let mut server = Server::new(1, Some(saves()));
        let _a = join(&mut server, at.as_dvec3());
        server.load_around(WorldBox {
            min: all.0,
            max: all.1,
        });
        assert_eq!(whole(&server), begun, "{seed}: as much as there was");
        assert!(rest(&mut server), "{seed}: comes to rest");
        assert_eq!(hanging(&server, all), [], "{seed}: none hangs in the air");
        assert!(whole(&server) > begun / 2, "{seed}");
        drop(server);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// Everybody goes as it falls; it waits for somebody, and goes on then.
#[test]
fn water_left_as_it_falls_goes_on_when_somebody_comes_back() {
    let (dir, saves) = temp_saves("wet-left");
    let mut server = Server::new(1, Some(saves()));
    let at = I64Vec3::new(0, 4000, 0);
    let a = join(&mut server, at.as_dvec3());
    let all = about_to_fall(&mut server, at, 2);
    for _ in 0..10 {
        server.tick();
    }
    drop(a);
    let _b = join(&mut server, DVec3::new(60_000.0, 3000.0, 0.0));
    for _ in 0..400 {
        server.tick();
    }
    assert!(!server.loaded.contains(&SectionPos::containing(at)));
    let _c = join(&mut server, at.as_dvec3());
    assert!(rest(&mut server));
    server.load_around(WorldBox {
        min: all.0,
        max: all.1,
    });
    assert!(held_in(&server, all.0, all.1).len() > 50);
    assert_eq!(hanging(&server, all), []);
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A brick asleep on a dry floor floats up once water's let in, and lies down
/// again as it's let out, as a boat in a dock does.
#[test]
fn what_sleeps_in_a_dry_dock_floats_when_its_filled() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 4000, 0);
    let _a = join(&mut server, at.as_dvec3() + DVec3::new(0.0, 100.0, 200.0));
    let mut site = Site::new(&mut server, at);
    site.basin(c::DARK_GREY, ([0, 0, 0], [8, 24, 8]));
    let id = Orientation::IDENTITY;
    let on = site.world([2, 1, 2]);
    let raft = piece(&server.reg, "brick_4x4", c::RED, id, on);
    let k = server.lift_out(vec![raft], None);
    let body = server.constructs[k].body;
    let all = ([0, 0, 0], [8, 20, 8]);
    for round in 0..2 {
        for (filled, high) in [(false, 6.0), (true, 40.0)] {
            let mut site = Site::new(&mut server, at);
            match filled {
                true => site.water(([0, 0, 0], [8, 10, 8])),
                false => site.empty(all),
            }
            for _ in 0..TICK_HZ * 15 {
                server.tick();
            }
            // (On the studs of the floor, or thereabouts.)
            let y = server.physics.pose(body).0.y - at.y as f64;
            assert!(
                (y - high).abs() < 5.0,
                "{round}: to be at {high}, is at {y}"
            );
            assert!(filled || server.physics.asleep(body), "{round}");
        }
    }
}

/// Where four sections meet, it goes on falling whichever of them loads first,
/// as somebody comes from one side or from the other: none gets lost, none is
/// made, and none stays hanging at their borders.
#[test]
fn falling_water_goes_on_whichever_side_it_loads_from() {
    for (seed, ticks) in [(0, 8), (1, 20), (2, 35)] {
        let (dir, saves) = temp_saves("wet-sides");
        let mut server = Server::new(1, Some(saves()));
        let at = I64Vec3::new(640, 5120 - 60, 640);
        let a = join(&mut server, at.as_dvec3());
        let all = about_to_fall(&mut server, at, seed);
        for _ in 0..ticks {
            server.tick();
        }
        let whole = |s: &Server| held_in(s, all.0, all.1).values().sum::<i64>();
        let begun = whole(&server);
        server.save();
        drop((a, server));

        // (Not saved again, so each finds the same.)
        let mut ends = Vec::new();
        for from in [[-1, -1], [1, 1], [1, -1]] {
            let mut server = Server::new(1, Some(saves()));
            let off = DVec3::new(from[0] as f64, 0.0, from[1] as f64) * 1500.0;
            let _a = join(&mut server, at.as_dvec3() + off);
            assert!(rest(&mut server), "{seed}: comes to rest");
            server.load_around(WorldBox {
                min: all.0,
                max: all.1,
            });
            assert!(rest(&mut server), "{seed}: comes to rest");
            assert_eq!(hanging(&server, all), [], "{seed}: none hangs in the air");
            ends.push(whole(&server));
        }
        let same = ends.iter().all(|&n| n == ends[0]);
        assert!(same && ends[0] <= begun, "{seed}: {begun} became {ends:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// A film that comes and goes lets what lies in it sleep.
#[test]
fn what_sleeps_isnt_woken_by_a_film() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 4000, 0);
    let _a = join(&mut server, at.as_dvec3() + DVec3::new(0.0, 100.0, 200.0));
    let mut site = Site::new(&mut server, at);
    site.fill(c::DARK_GREY, ([0, -1, 0], [8, 1, 8]));
    let id = Orientation::IDENTITY;
    let on = site.world([2, 1, 2]);
    let raft = piece(&server.reg, "brick_4x4", c::RED, id, on);
    let k = server.lift_out(vec![raft], None);
    let body = server.constructs[k].body;
    for _ in 0..TICK_HZ * 15 {
        server.tick();
    }
    assert!(server.constructs[k].asleep);
    let column = ([server.physics.pose(body).0]).map(|p| p.floor().as_i64vec3())[0];
    let (x, z) = (column.x.div_euclid(10), column.z.div_euclid(10));
    for t in 0..60 {
        let film = [(at.y * Q, at.y * Q + 8, false)];
        let wet = if t % 2 == 0 { &film[..] } else { &[] };
        server.world.set_water(x, z, at.y * Q, (at.y + 4) * Q, wet);
        let pos = SectionPos::containing(I64Vec3::new(column.x, at.y, column.z));
        let side = brickstead_common::water::COLS as i64;
        let own = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        let mut changed = crate::lifted::Changed::default();
        changed.entry(pos).or_default().insert(own);
        server.lift_sleepers(&changed);
        assert!(server.physics.asleep(body), "{t}");
    }
}
