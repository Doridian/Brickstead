//! A town where a lot's been built and a lot goes on, to measure what
//! drawing it costs.

use std::time::Duration;

use brickstead_common::cable::CableKind;
use brickstead_common::colour as c;
use brickstead_common::times::Steps;

use super::contraptions::{blinker, flat};
use super::long_ticks::{run, settle_down};
use super::showroom::{crane, vehicles, windmill};
use super::*;

/// Lots along each side, how far apart (units), and the rows of them left
/// open for vehicles.
const SIDE: i64 = 18;
const PITCH: i64 = 200;
const PLAZA: std::ops::Range<i64> = 8..10;

/// What stands on a lot, but for its cables.
struct Lot {
    bricks: Vec<Brick>,
    cables: Vec<Cable>,
}

/// A house of some storeys, 12 studs a side: walls with windows, a lamp on
/// each floor, and on the roof more lamps and (last) a connector for the
/// wire to the next.
fn house(reg: &ShapeRegistry, at: I64Vec3, k: i64) -> Lot {
    let along = facing(Dir::NegX);
    let flat = Orientation::IDENTITY;
    let paint = [c::RED, c::WHITE, c::YELLOW, c::MEDIUM_BLUE, c::LIGHT_GREY][k as usize % 5];
    let mut b = Vec::new();
    let mut put = |name, colour, orient, x, y, z| {
        b.push(piece(reg, name, colour, orient, at + I64Vec3::new(x, y, z)));
    };
    let mut y = 0;
    for _ in 0..3 + k / 4 % 4 {
        for course in 0..5 {
            for i in 0..3 {
                let glass = i == 1 && (1..4).contains(&course);
                let colour = if glass { c::GLASS } else { paint };
                for z in [0, 100] {
                    put("brick_2x4", colour, along, i * 40, y, z);
                }
            }
            for (x, i) in [(0, 0), (0, 1), (100, 0), (100, 1)] {
                // (Every other house of smaller bricks.)
                if k % 2 == 0 {
                    put("brick_2x4", paint, flat, x, y, 20 + i * 40);
                } else {
                    put("brick_2x2", paint, flat, x, y, 20 + i * 40);
                    put("brick_2x2", paint, flat, x, y, 40 + i * 40);
                }
            }
            y += 12;
        }
        for (x, z) in [(0, 0), (60, 0), (0, 60), (60, 60)] {
            put("plate_6x6", c::DARK_GREY, flat, x, y, z);
        }
        y += 4;
        put("plate_2x2", c::COPPER, flat, 50, y, 50);
        put("battery_1x1", c::BLACK, flat, 50, y + 4, 50);
        put("round_brick_1x1", c::LAMP, flat, 60, y + 4, 60);
    }
    put("plate_4x4", c::COPPER, flat, 10, y, 10);
    put("solar_panel_2x2", c::DARK_BLUE, flat, 10, y + 4, 10);
    put("round_brick_1x1", c::LAMP, flat, 40, y + 4, 40);
    put("wire_connector", c::RED, flat, 30, y + 4, 10);
    Lot {
        bricks: b,
        cables: Vec::new(),
    }
}

/// Two motors, one turning gears, the other a pulley with a belt to a
/// bigger one over it.
fn works(reg: &ShapeRegistry, at: I64Vec3) -> Lot {
    let flat = Orientation::IDENTITY;
    let put = |name, colour, x, y: i64, z| {
        let mut b = piece(reg, name, colour, flat, at + I64Vec3::new(x, y + 24, z));
        b.flags = BrickFlags::NATURAL;
        b
    };
    let bricks = vec![
        put("pulley_small", c::MEDIUM_BLUE, 0, 4, 0),
        put("pulley_large", c::MEDIUM_BLUE, -10, 64, 0),
        put("plate_4x4", c::COPPER, 0, 0, 20),
        put("plate_4x4", c::COPPER, 40, 0, 20),
        put("motor", c::BLACK, 0, 4, 30),
        put("wire_connector", c::RED, 20, 4, 30),
        put("axle_1", c::BLACK, 0, 4, 10),
        put("battery_2x2", c::BLACK, 60, 4, 30),
        put("motor", c::BLACK, 40, 4, 30),
        put("axle_1", c::BLACK, 40, 4, 10),
        put("gear_small", c::BLACK, 40, 4, -10),
        put("gear_large", c::BLACK, 60, -16, -10),
    ];
    let end = |b: &Brick| {
        let (p, d, _) = cable::exit(reg, b).expect("a pulley takes a belt");
        (p, d)
    };
    let belt = Cable::new(
        end(&bricks[0]),
        end(&bricks[1]),
        CableKind::Belt,
        c::DARK_GREY,
    );
    Lot {
        bricks,
        cables: vec![belt],
    }
}

/// Where the town's floor begins, how far it goes, and how many bricks and
/// wires are on it.
pub(super) struct Town {
    pub floor: I64Vec3,
    pub span: i64,
    bricks: usize,
    wires: usize,
}

/// Build a town on a floor over spawn: 144 houses with lamps on wires,
/// blinkers, belts and gears, 108 windmills and cranes to turn, and 36
/// vehicles parked on a plaza.
pub(super) fn build(server: &mut Server) -> Town {
    let reg = ShapeRegistry::builtin();
    let spawn = server.spawn().as_i64vec3();
    let span = SIDE * PITCH + 120;
    let corner = |v: i64| (v - span / 2).div_euclid(60) * 60;
    let (x0, z0) = (corner(spawn.x), corner(spawn.z));
    let ground = (0..span / 30)
        .flat_map(|i| (0..span / 30).map(move |j| (i, j)))
        .map(|(i, j)| server.wg.surface_height(x0 + i * 30, z0 + j * 30))
        .max()
        .unwrap();
    let floor = I64Vec3::new(x0, (ground + 300).div_euclid(4) * 4, z0);
    flat(server, floor, span);
    let (mut bricks, mut wires) = (0, 0);
    let mut last_roof: Option<Brick> = None;
    for k in 0..SIDE * SIDE {
        let (i, j) = (k % SIDE, k / SIDE);
        let at = floor + I64Vec3::new(60 + i * PITCH, 4, 60 + j * PITCH);
        if i == 0 {
            last_roof = None;
        }
        if PLAZA.contains(&j) {
            let up = at + I64Vec3::Y * 8;
            let (name, all, cables, _) = vehicles(&reg, up).swap_remove(k as usize % 4);
            for b in &all {
                (server.world.place(&reg, *b)).unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
            }
            for cable in &cables {
                server.world.add_cable(cable).expect("strung");
            }
            server.lift_out(all, None);
            continue;
        }
        let bare = |bricks| Lot {
            bricks,
            cables: Vec::new(),
        };
        let lot = match k % 8 {
            0..=3 => house(&reg, at, k),
            4 | 5 => bare(windmill(&reg, at)),
            6 => bare(crane(&reg, at)),
            _ if k % 16 == 7 => bare(blinker(&reg, at)),
            _ => works(&reg, at),
        };
        for b in &lot.bricks {
            let r = (server.world.place(&reg, *b)).unwrap_or_else(|e| panic!("{k}: {b:?}: {e:?}"));
            server.touched(r.section);
        }
        bricks += lot.bricks.len();
        for cable in &lot.cables {
            let section = server.world.add_cable(cable).expect("strung");
            server.touched(section);
        }
        if k % 8 < 4 {
            let roof = *lot.bricks.last().unwrap();
            if let Some(from) = last_roof.replace(roof) {
                let ends = [&from, &roof].map(|b| cable::exits(&reg, b).unwrap().0);
                let wire = cable::string(
                    &ends[0],
                    &ends[1],
                    CableKind::Wire,
                    c::BLACK,
                    |x, z, lo, hi| cable::column_top(&reg, &server.world, x, z, lo, hi),
                );
                // (Some have a taller house in the way.)
                if let Ok(wire) = wire {
                    let section = server.world.add_cable(&wire);
                    server.touched(section.expect("strung"));
                    wires += 1;
                }
            }
        }
    }
    server.set_day(0.5);
    Town {
        floor,
        span,
        bricks,
        wires,
    }
}

/// Not a test: writes a town to `$BRICKSTEAD_SAVES/seed-<BRICKSTEAD_SEED>`
/// (default 2), with its windmills and cranes turning. It won't touch a world
/// that's already there. Prints where to put the camera.
#[test]
#[ignore]
fn town_world() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let seed: u64 = std::env::var("BRICKSTEAD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let dir = root.join(format!("seed-{seed}"));
    assert!(!dir.exists(), "{} is already there", dir.display());
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    let Town {
        floor,
        span,
        bricks,
        wires,
    } = build(&mut server);
    for _ in 0..300 {
        server.tick();
    }
    let turning = server.constructs.iter().filter(|c| c.rotor.is_some());
    let mid = floor + I64Vec3::new(span / 2, 0, span / 2);
    eprintln!(
        "{bricks} bricks, {wires} wires, {} constructs, {} of them turning; on the plaza \
         BRICKSTEAD_CAMERA=\"@{},{},{},0,-8\", over it \"@{},{},{},0,-35\"",
        server.constructs.len(),
        turning.count(),
        mid.x,
        mid.y + 60,
        mid.z + 100,
        mid.x,
        mid.y + 900,
        mid.z + 1700,
    );
    server.save();
    std::fs::write(
        dir.join("world.txt"),
        format!("name=Town (seed {seed})\nseed={seed}\n"),
    )
    .unwrap();
}

/// What a tick takes as all that turns in a town starts to, and with 40 and
/// 80 players in the middle of it.
#[test]
#[ignore = "a measurement"]
fn what_a_town_costs() {
    let (dir, saves) = temp_saves("town");
    let mut server = Server::new(2, Some(saves()));
    let town = build(&mut server);
    for _ in 0..300 {
        server.tick();
    }
    drop(server);
    let mut server = Server::new(2, Some(saves()));
    server.work_ahead();
    server.times = Steps::new(true, Duration::MAX);
    let mid = town.floor + I64Vec3::new(town.span / 2, 100, town.span / 2);
    let mut ends = vec![join(&mut server, mid.as_dvec3())];
    run("somebody comes to a town", &mut server, &ends, 300);
    for n in [40, 80] {
        while ends.len() < n {
            let at = I64Vec3::new(ends.len() as i64 % 8, 0, ends.len() as i64 / 8);
            ends.push(join(&mut server, (mid + at * 100).as_dvec3()));
        }
        settle_down(&mut server, &ends);
        for _ in 0..300 {
            let began = std::time::Instant::now();
            server.tick();
            ends.iter().for_each(|e| drop(drain(e)));
            std::thread::sleep(Duration::from_millis(33).saturating_sub(began.elapsed()));
        }
        println!("{n} in a town: {}", server.times.sum_up());
    }
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
