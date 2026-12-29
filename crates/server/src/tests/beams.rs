//! The beams of lamps, as those are told who are far from their bricks.

use brickstead_common::colour as c;
use brickstead_common::protocol::{BeamOf, Shining};
use brickstead_worldgen::lighthouses::{self, Lighthouse};

use super::*;

const FAR: f64 = 30_000.0;
const SEED: u64 = 4;

/// What someone who's been told all this knows of beams.
fn known(msgs: &[ServerMsg], all: &mut HashMap<BeamOf, Shining>) {
    for (of, shows) in msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Beams(b) => Some(b),
            _ => None,
        })
        .flatten()
    {
        match shows {
            Shining::AsSeeded => all.remove(of),
            _ => all.insert(*of, *shows),
        };
    }
}

/// A server where it's night, that knows the lighthouses round the first
/// one it finds, and that one.
fn by_a_lighthouse(saves: Option<Box<dyn Saves>>) -> (Server, Lighthouse) {
    let mut server = Server::new(SEED, saves);
    server.beams.on = true;
    let square = lighthouses::square(8338, -18_481);
    let l = lighthouses::squares_round(square)
        .find_map(|at| lighthouses::in_square(&server.wg, at).first().copied())
        .expect("a lighthouse");
    server.want_square(lighthouses::square(l.lamp.x, l.lamp.z));
    (server, l)
}

fn ticks(server: &mut Server, n: u32, a: &ClientEnd, all: &mut HashMap<BeamOf, Shining>) {
    for _ in 0..n {
        server.tick();
        known(&drain(a), all);
    }
}

/// The brick `lamp` of the world.
fn lamp_of(server: &mut Server, l: &Lighthouse) -> Brick {
    let space = WorldBox {
        min: l.lamp,
        max: l.lamp + 1,
    };
    server.load_around(space);
    let mut out = None;
    server.world.query(&server.reg, space, |_, b| {
        if b.kind.colour == c::LAMP {
            out = Some(b);
        }
    });
    out.expect("its lamp")
}

#[test]
fn a_lighthouse_as_generated_is_never_told_of() {
    let (mut server, l) = by_a_lighthouse(None);
    let a = join(&mut server, l.at().as_dvec3() + DVec3::Y * 100.0);
    a.send(ClientMsg::Chat("/time midnight".into())).unwrap();
    let mut all = HashMap::new();
    ticks(&mut server, 200, &a, &mut all);
    assert!(server.grid.lit_lamps().contains(&l.lamp), "it's lit");
    assert_eq!(all, HashMap::new());
    // Nor once everybody's gone and its wires are forgotten.
    a.send(ClientMsg::Position(l.at().as_dvec3() + DVec3::X * FAR))
        .unwrap();
    ticks(&mut server, 10, &a, &mut all);
    for turn in 0..64 {
        server.forget_far(turn);
    }
    ticks(&mut server, 60, &a, &mut all);
    assert_eq!(all, HashMap::new());
}

/// To everyone, however far off, to who comes later, and after a restart; and
/// it shines again when it's mended.
#[test]
fn a_lighthouse_that_is_broken_is_dark_from_afar_till_it_is_mended() {
    let (dir, saves) = temp_saves("beams");
    let (mut server, l) = by_a_lighthouse(Some(saves()));
    let near = l.at().as_dvec3() + DVec3::Y * 60.0;
    let afar = l.at().as_dvec3() + DVec3::new(FAR, 300.0, 0.0);
    let a = join(&mut server, near);
    let b = join(&mut server, afar);
    let (mut told, mut later) = (HashMap::new(), HashMap::new());
    ticks(&mut server, 200, &b, &mut told);
    assert_eq!(told, HashMap::new());
    let lamp = lamp_of(&mut server, &l);
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&lamp))))
        .unwrap();
    ticks(&mut server, 20, &b, &mut told);
    let dark = HashMap::from([(BeamOf::Lamp(l.lamp.to_array()), Shining::Dark)]);
    assert_eq!(told, dark);
    let d = join(&mut server, afar);
    ticks(&mut server, 5, &d, &mut later);
    assert_eq!(later, dark);
    drop((a, b, d));
    drop(server);

    let (mut server, _) = by_a_lighthouse(Some(saves()));
    let b = join(&mut server, afar);
    let mut told = HashMap::new();
    ticks(&mut server, 40, &b, &mut told);
    assert_eq!(told, dark, "still, after a restart");
    let a = join(&mut server, near);
    ticks(&mut server, 200, &b, &mut told);
    assert_eq!(told, dark);
    a.send(ClientMsg::Edit(0, EditOp::Place(WireBrick::new(&lamp))))
        .unwrap();
    ticks(&mut server, 60, &b, &mut told);
    assert_eq!(told, HashMap::new(), "it's mended");
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// One changed before anyone kept note of beams.
#[test]
fn a_lighthouse_broken_in_an_old_world_is_dark_too() {
    let (dir, saves) = temp_saves("old-beams");
    let (mut server, l) = by_a_lighthouse(Some(saves()));
    let a = join(&mut server, l.at().as_dvec3() + DVec3::Y * 60.0);
    settle_in(&mut server, &a);
    let lamp = lamp_of(&mut server, &l);
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&lamp))))
        .unwrap();
    for _ in 0..20 {
        server.tick();
    }
    drop(a);
    drop(server);
    let file = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path());
    for f in file.filter(|f| f.ends_with(crate::saving::BEAMS_FILE)) {
        std::fs::remove_file(f).unwrap();
    }
    let (mut server, _) = by_a_lighthouse(Some(saves()));
    let b = join(&mut server, l.at().as_dvec3() + DVec3::X * FAR);
    let mut told = HashMap::new();
    ticks(&mut server, 100, &b, &mut told);
    let dark = HashMap::from([(BeamOf::Lamp(l.lamp.to_array()), Shining::Dark)]);
    assert_eq!(told, dark);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// A lamp shut in on five sides: whoever's far off sees its beam as long as
/// it is.
#[test]
fn a_lamp_players_have_shut_in_shines_for_those_far_off() {
    let mut server = Server::new(SEED, None);
    server.beams.on = true;
    server.want_square(lighthouses::square(0, -300));
    let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
    let b = join(&mut server, DVec3::new(FAR, 3000.0, -300.0));
    put(&mut server, "plate_6x6", c::COPPER, [0, 0, 0]);
    put(&mut server, "battery_1x1", c::BLACK, [0, 4, 0]);
    let lamp = put(&mut server, "brick_1x1", c::LAMP, [20, 4, 20]);
    for at in [[10, 4, 20], [20, 4, 10], [20, 4, 30], [20, 16, 20]] {
        put(&mut server, "brick_1x1", c::ROCK, at);
    }
    let mut told = HashMap::new();
    ticks(&mut server, 40, &b, &mut told);
    let of = BeamOf::Lamp(lamp.pos.to_array());
    let Some(Shining::Beam(beam)) = told.get(&of) else {
        panic!("{told:?}");
    };
    assert_eq!((beam.along, beam.mirror), ([1.0, 0.0, 0.0], false));
    // What shuts it in goes: it lights all round, and there's no beam.
    let shut = Brick {
        pos: lamp.pos - I64Vec3::X * 10,
        kind: brickstead_common::shape::BrickKind {
            colour: c::ROCK,
            ..lamp.kind
        },
        ..lamp
    };
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&shut))))
        .unwrap();
    ticks(&mut server, 40, &b, &mut told);
    assert_eq!(told, HashMap::new());
}

/// Clients have no bricks of a construct that's put away.
#[test]
fn headlamps_of_a_buggy_left_behind_shine_for_those_far_off() {
    let (dir, saves) = temp_saves("left-beams");
    let mut server = Server::new(1, Some(saves()));
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    let up = server.wg.surface_height(400, 0).div_euclid(4) * 4 + 340;
    let floor = I64Vec3::new(400, up, 0);
    for k in 0..4 {
        let to = floor + I64Vec3::new(80 * (k % 2), 0, 80 * (k / 2));
        put_piece(
            &mut server,
            "plate_8x8",
            c::RED,
            Orientation::IDENTITY,
            to,
            true,
        );
    }
    let to = floor + I64Vec3::new(40, 8, 30);
    let (_, bricks, ..) = showroom::vehicles(&ShapeRegistry::builtin(), to).swap_remove(1);
    server.lift_out(bricks, None);
    let id = server.constructs[0].id;
    let mut told = HashMap::new();
    ticks(&mut server, 200, &a, &mut told);
    assert_eq!(
        told,
        HashMap::new(),
        "whoever has its bricks needn't be told"
    );
    let away = DVec3::new(2.0 * FAR, 0.0, 0.0);
    a.send(ClientMsg::Position(spawn + away)).unwrap();
    ticks(&mut server, 300, &a, &mut told);
    assert!(server.constructs.is_empty(), "it's away");
    let Some(Shining::Beam(beam)) = told.get(&BeamOf::Away(id, 0)) else {
        panic!("{told:?}");
    };
    assert!(
        beam.at().distance(to.as_dvec3()) < 200.0 && beam.along[2] < -0.99,
        "{beam:?}"
    );
    let before = told.clone();
    drop(a);
    drop(server);

    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, spawn + away);
    let mut told = HashMap::new();
    ticks(&mut server, 40, &a, &mut told);
    assert_eq!(told, before, "still, after a restart");
    a.send(ClientMsg::Position(spawn)).unwrap();
    ticks(&mut server, 300, &a, &mut told);
    assert_eq!(server.constructs.len(), 1);
    assert_eq!(told, HashMap::new(), "its own bricks say so");
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// What a tick with as many lamps to look at as there can be takes: `cargo
/// test --release -p brickstead-server sixty_four_lamps -- --ignored
/// --nocapture`.
#[test]
#[ignore]
fn looking_at_sixty_four_lamps() {
    let mut server = Server::new(SEED, None);
    server.beams.on = true;
    // (On both sides of an edge.)
    server.want_square(lighthouses::square(0, -300));
    server.want_square(lighthouses::square(0, 0));
    let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
    for k in 0..64 {
        let (x, z) = (60 * (k % 8), 60 * (k / 8));
        put(&mut server, "plate_6x6", c::COPPER, [x, 0, z]);
        put(&mut server, "battery_1x1", c::BLACK, [x, 4, z]);
        put(&mut server, "brick_1x1", c::LAMP, [x + 20, 4, z + 20]);
        for (i, y, j) in [(10, 4, 20), (20, 4, 10), (20, 4, 30), (20, 16, 20)] {
            put(&mut server, "brick_1x1", c::ROCK, [x + i, y, z + j]);
        }
    }
    settle_in(&mut server, &a);
    let sections: Vec<_> = server.world.sections().map(|s| s.0).collect();
    for _ in 0..3 {
        sections.iter().for_each(|&s| server.beams.look_at(s));
        let (mut most, mut n) = (std::time::Duration::ZERO, 0);
        while n < 60 {
            let start = std::time::Instant::now();
            server.tend_beams(&Default::default());
            most = most.max(start.elapsed());
            n += 1;
        }
        println!("{most:?} at most in a tick");
    }
}

/// Dev aid: a dark room with a lamp shut in at one end, a pillar before it,
/// and by it a buggy facing a wall, high over spawn, to look at by night:
/// `BRICKSTEAD_DEMO=dir cargo test -p brickstead-server lamps_world --
/// --ignored --nocapture` says where, then `BRICKSTEAD_SAVES=dir`.
#[test]
#[ignore]
fn lamps_world() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let dir = root.join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let spawn = server.spawn().as_i64vec3();
    let at = I64Vec3::new(spawn.x, spawn.y.div_euclid(4) * 4 + 600, spawn.z);
    let mut put = |name: &str, colour, x: i64, y: i64, z: i64, natural| {
        let to = at + I64Vec3::new(x, y, z);
        put_piece(
            &mut server,
            name,
            colour,
            Orientation::IDENTITY,
            to,
            natural,
        )
    };
    for x in 0..14 {
        for z in 0..10 {
            put("plate_6x6", c::LIGHT_GREY, 60 * x, 0, 60 * z, true);
        }
    }
    // The room: 48 studs by 24, eight courses high.
    for k in 0..8 {
        let y = 4 + 12 * k;
        for x in 0..12 {
            for z in [0, 220] {
                put("brick_2x2", c::TAN, 40 * x, y, z, false);
                put("brick_2x2", c::TAN, 40 * x + 20, y, z, false);
            }
        }
        for z in 1..11 {
            for x in [0, 460] {
                put("brick_2x2", c::TAN, x, y, 20 * z, false);
            }
        }
        if k < 6 {
            put("brick_2x2", c::BLUE, 280, y, 100, false);
        }
    }
    for x in 0..8 {
        for z in 0..4 {
            put("plate_6x6", c::DARK_RED, 60 * x, 100, 60 * z, true);
        }
    }
    // Its lamp, on a battery's copper: a wall of bricks round it.
    put("battery_2x2", c::BLACK, 20, 4, 180, false);
    for z in 0..8 {
        put("plate_2x2", c::COPPER, 40, 4, 60 + 20 * z, false);
        put("plate_2x2", c::COPPER, 60, 4, 60 + 20 * z, false);
    }
    for y in [8, 20, 32] {
        put("brick_2x2", c::COPPER, 60, y, 100, false);
        put("brick_2x2", c::METAL, 40, y, 100, false);
        for z in [80, 120] {
            put("brick_2x2", c::RED, 60, y, z, false);
        }
    }
    put("brick_2x2", c::LAMP, 60, 44, 100, false);
    put("brick_2x2", c::METAL, 40, 44, 100, false);
    for z in [80, 120] {
        put("brick_2x2", c::RED, 60, 44, z, false);
    }
    for z in [80, 100, 120] {
        put("brick_2x2", c::RED, 60, 56, z, false);
        put("brick_2x2", c::RED, 40, 56, z, false);
    }
    // A wall for the buggy to light.
    for k in 0..8 {
        for x in 0..14 {
            put("brick_2x2", c::WHITE, 520 + 20 * x, 4 + 12 * k, 60, false);
        }
    }
    let reg = ShapeRegistry::builtin();
    let to = at + I64Vec3::new(600, 8, 380);
    let (_, bricks, ..) = showroom::vehicles(&reg, to).swap_remove(1);
    server.lift_out(bricks, None);
    let a = join(&mut server, (at + I64Vec3::new(300, 150, 200)).as_dvec3());
    settle_in(&mut server, &a);
    eprintln!("BRICKSTEAD_SAVES={} BRICKSTEAD_SEED=1", root.display());
    eprintln!("the room at {at}");
}
