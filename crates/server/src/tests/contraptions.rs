//! What busy worlds cost a tick, to measure before and after a change:
//!
//! cargo test --release -p brickstead-server what_contraptions_cost -- --ignored --nocapture
//! cargo test --release -p brickstead-server what_crowds_cost -- --ignored --nocapture
//! cargo test --release -p brickstead-server what_networks_and_water_cost -- --ignored --nocapture

use std::time::Duration;

use brickstead_common::times::Steps;

use super::showroom::vehicles;
use super::*;

/// Ticks each case runs before it's timed, and then for.
const WARM: usize = 60;
const TIMED: usize = 150;

/// How long there is for each.
const PERIOD: std::time::Duration = std::time::Duration::from_millis(33);

/// Run `server`, `before` each tick, and say what ticks took.
pub fn time(
    name: &str,
    server: &mut Server,
    ends: &[ClientEnd],
    mut before: impl FnMut(&mut Server, usize),
) {
    let mut took = Vec::new();
    let mut sent = 0;
    for t in 0..WARM + TIMED {
        if t == WARM {
            server.times = Steps::new(true, Duration::MAX);
        }
        before(server, t);
        let began = std::time::Instant::now();
        server.tick();
        let ms = began.elapsed().as_secs_f64() * 1e3;
        let got: usize = ends.iter().map(|a| drain(a).len()).sum();
        // (What's done ahead has as long for it as it would.)
        std::thread::sleep(PERIOD.saturating_sub(began.elapsed()));
        if t >= WARM {
            took.push(ms);
            sent += got;
        }
    }
    let mean = took.iter().sum::<f64>() / took.len() as f64;
    took.sort_by(f64::total_cmp);
    println!(
        "{name:44} mean {mean:7.2} ms  median {:7.2}  99% {:7.2}  worst {:7.2}  {:6.0} messages a tick",
        took[took.len() / 2],
        took[took.len() * 99 / 100],
        took[took.len() - 1],
        sent as f64 / TIMED as f64,
    );
    let steps = server.times.sum_up();
    let mut steps: Vec<(f64, &str)> = (steps.split("longest: ").last().unwrap_or_default())
        .split(", ")
        .filter_map(|s| Some((s.rsplit_once(' ')?.1.split('/').next()?.parse().ok()?, s)))
        .collect();
    steps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let most: Vec<&str> = steps.iter().take(4).map(|s| s.1).collect();
    println!("    {}", most.join(", "));
}

/// A floor of natural plates, `span` units each way from `at`.
pub fn flat(server: &mut Server, at: I64Vec3, span: i64) {
    server.load_around(WorldBox {
        min: at - 50,
        max: at + I64Vec3::new(span, 1500, span),
    });
    for x in 0..span / 60 {
        for z in 0..span / 60 {
            let mut b = piece(
                &ShapeRegistry::builtin(),
                "plate_6x6",
                brickstead_common::colour::GREEN,
                Default::default(),
                at + I64Vec3::new(x * 60, 0, z * 60),
            );
            b.flags = BrickFlags::NATURAL;
            let r = server.world.place(&server.reg, b).expect("room");
            server.touched(r.section);
        }
    }
}

/// `n` builds of about `bricks` bricks each, `pitch` studs apart on a
/// floor, shoved about now and then. `ragged` ones have holes all over and
/// no two bricks of them make a box.
fn builds(n: usize, bricks: usize, pitch: i64, ragged: bool) {
    let mut server = Server::new(1, None);
    server.work_ahead();
    let reg = ShapeRegistry::builtin();
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    let side = (n as f64).sqrt().ceil() as i64;
    let span = (side + 2) * pitch * 10;
    let s = spawn.as_i64vec3();
    let corner = I64Vec3::new(
        s.x.div_euclid(60) * 60 - span / 120 * 60,
        0,
        s.z.div_euclid(60) * 60 - span / 120 * 60,
    );
    let ground = (0..span / 30)
        .flat_map(|i| (0..span / 30).map(move |j| (i, j)))
        .map(|(i, j)| {
            server
                .wg
                .surface_height(corner.x + i * 30, corner.z + j * 30)
        })
        .max()
        .unwrap();
    let floor = corner.with_y(ground + 300);
    flat(&mut server, floor, span);
    let (w, d) = if bricks > 100 { (8, 4) } else { (4, 2) };
    for k in 0..n as i64 {
        let at = floor + I64Vec3::new((k % side + 1) * pitch * 10, 60, (k / side + 1) * pitch * 10);
        let all: Vec<Brick> = (0..)
            .flat_map(|y| (0..w).flat_map(move |i| (0..d).map(move |j| (i, y, j))))
            .filter(|&(i, y, j)| !ragged || (i * 7 + y * 5 + j * 3 + k) % 4 != 0)
            .take(bricks)
            .map(|(i, y, j)| {
                let shift = y % 2 * 10;
                let name = if ragged && (i + y + j) % 2 == 0 {
                    "slope_2x2"
                } else {
                    "brick_2x2"
                };
                let at = at + I64Vec3::new(i * 20 + shift, y * 12, j * 20 + shift);
                piece(
                    &reg,
                    name,
                    brickstead_common::colour::RED,
                    Default::default(),
                    at,
                )
            })
            .collect();
        for b in &all {
            server.world.place(&reg, *b).expect("room");
        }
        server.lift_out(all, None);
    }
    let kind = if ragged { "ragged builds" } else { "builds" };
    let name = format!("{n} {kind} of {bricks} bricks, {pitch} studs apart");
    time(&name, &mut server, &[a], |server, t| {
        if t.is_multiple_of(15) {
            for (k, c) in server.constructs.iter().enumerate() {
                let a = k as f64 * 2.4 + t as f64;
                let v = DVec3::new(a.cos(), 0.0, a.sin()) * 150.0;
                server.physics.set_course(c.body, v);
            }
        }
    });
}

/// `n` of the showroom's buggies and tricycles, each with someone at its
/// wheel, driving off every way over the hills round spawn, `pitch` units
/// apart to begin with.
fn traffic(n: usize, pitch: i64) {
    use brickstead_common::power::{Input, Key};
    let mut server = Server::new(1, None);
    server.work_ahead();
    let reg = ShapeRegistry::builtin();
    let spawn = server.spawn().as_i64vec3();
    let side = (n as f64).sqrt().ceil() as i64;
    let mut ends = Vec::new();
    for k in 0..n as i64 {
        let (x, z) = (k % side - side / 2, k / side - side / 2);
        let (x, z) = (spawn.x + x * pitch, spawn.z + z * pitch);
        let top = (0..12)
            .flat_map(|i| (0..12).map(move |j| (i, j)))
            .map(|(i, j)| server.wg.surface_height(x + i * 10, z + j * 10))
            .max()
            .unwrap();
        let near = I64Vec3::new(x, top, z);
        server.load_around(WorldBox {
            min: near - 300,
            max: near + 600,
        });
        // (Clear of the trees.)
        let (_, bricks, cables, seat) = (0..60)
            .map(|up| {
                vehicles(&reg, near + I64Vec3::Y * (24 + 12 * up)).swap_remove(1 + k as usize % 2)
            })
            .find(|v| (v.1.iter()).all(|b| server.world.overlapping(&reg, b).is_empty()))
            .expect("room above");
        for b in &bricks {
            server.world.place(&reg, *b).expect("room");
        }
        for c in &cables {
            server.world.add_cable(c).expect("strung");
        }
        let i = server.lift_out(bricks, None);
        let id = server.constructs[i].id;
        let a = join(&mut server, near.as_dvec3());
        let seat = WireBrick::new(&seat);
        a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
        ends.push(a);
    }
    let name = format!("{n} cars driven about the hills");
    time(&name, &mut server, &ends, |server, t| {
        for (k, a) in ends.iter().enumerate() {
            if t.is_multiple_of(10) {
                let turning = (t / 10 + k).is_multiple_of(4);
                let keys = Key::W.bit() | if turning { Key::A.bit() } else { 0 };
                a.send(ClientMsg::Drive(Input::keys(keys))).unwrap();
            }
            let c = &server.constructs[k];
            let at = server.physics.pose(c.body).0;
            a.send(ClientMsg::Position(at + DVec3::Y * 20.0)).unwrap();
        }
    });
}

/// `n` rafts out at sea in a storm.
fn fleet(n: i64) {
    let mut server = Server::new(1, None);
    server.work_ahead();
    server.forced = Some((Weather::Storm.into(), u64::MAX));
    let (x, z) = brickstead_worldgen::biome::Ocean::Any
        .nearest(1, 0.0, 0.0)
        .unwrap();
    let sea = (x as i64 / 10 * 10, z as i64 / 10 * 10);
    let a = join(&mut server, DVec3::new(sea.0 as f64, 100.0, sea.1 as f64));
    server.tick();
    let side = (n as f64).sqrt().ceil() as i64;
    for k in 0..n {
        raft(
            &mut server,
            sea.0 + (k % side) * 250,
            sea.1 + (k / side) * 250,
        );
    }
    let name = format!("{n} rafts at sea in a storm");
    time(&name, &mut server, &[a], |_, _| {});
}

/// `n` players flying off every way from spawn and building on the ground as
/// they go, in a world that's saved.
fn crowd(n: usize) {
    let (dir, saves) = temp_saves("crowd");
    let mut server = Server::new(1, Some(saves()));
    server.work_ahead();
    let spawn = server.spawn() + DVec3::Y * 400.0;
    let ends: Vec<_> = (0..n).map(|_| join(&mut server, spawn)).collect();
    let (reg, red) = (ShapeRegistry::builtin(), brickstead_common::colour::RED);
    let name = format!("{n} players flying about and building");
    time(&name, &mut server, &ends, |server, t| {
        for (k, a) in ends.iter().enumerate() {
            let way = k as f64 * 2.4;
            let at = spawn + DVec3::new(way.cos(), 0.0, way.sin()) * 20.0 * t as f64;
            a.send(ClientMsg::Position(at)).unwrap();
            a.send(ClientMsg::Look {
                yaw: (t + k) as f32 % 6.0,
                pitch: 0.0,
            })
            .unwrap();
            if (t + k).is_multiple_of(5) {
                let mut foot = at.as_i64vec3() / 20 * 20;
                foot.y = server.wg.surface_height(foot.x, foot.z);
                let mut b = piece(&reg, "brick_2x4", red, Default::default(), foot);
                // (In trees and in the ground too, and nothing holds it.)
                b.flags = BrickFlags::NATURAL;
                if let Ok(r) = server.world.place(&reg, b) {
                    server.touched(r.section);
                }
            }
        }
    });
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// A blinker, its corner at `at`: a NOT gate fed by itself through a ring of
/// light pipes, a lamp on that, and a deck of copper under them all, lit by
/// the sun.
pub fn blinker(reg: &ShapeRegistry, at: I64Vec3) -> Vec<Brick> {
    use brickstead_common::colour as c;
    let (flat, east) = (Default::default(), facing(Dir::PosX));
    let put = |name, colour, orient, (x, y, z)| {
        let mut b = piece(reg, name, colour, orient, at + I64Vec3::new(x, y, z));
        b.flags = BrickFlags::NATURAL;
        b
    };
    let mut all: Vec<_> = (0..6)
        .map(|i| put("plate_4x4", c::COPPER, flat, (i % 3 * 40, 0, i / 3 * 40)))
        .collect();
    let across = (0..5).map(|i| (i * 20, 4, 10));
    let back = [(10, 4, 30), (30, 4, 30), (70, 4, 30)];
    all.extend((across.chain(back)).map(|p| put("pipe_1x2", c::WHITE, east, p)));
    all.extend([0, 90].map(|x| put("pipe_1x2", c::WHITE, flat, (x, 4, 20))));
    all.extend([
        put("gate_not", c::DARK_GREY, east, (50, 4, 30)),
        put("round_brick_1x1", c::LAMP, flat, (100, 4, 10)),
        put("solar_panel_2x2", c::DARK_BLUE, flat, (20, 4, 50)),
    ]);
    all
}

/// `n` blinkers.
fn blinkers(n: i64) {
    let mut server = Server::new(1, None);
    server.work_ahead();
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    let reg = ShapeRegistry::builtin();
    let side = (n as f64).sqrt().ceil() as i64;
    let corner = I64Vec3::new(0, 6000, 0);
    let span = I64Vec3::new(side * 120 + 200, 100, side * 80 + 200);
    server.load_around(WorldBox {
        min: corner - 100,
        max: corner + span,
    });
    let mut changed = HashSet::new();
    for k in 0..n {
        let at = corner + I64Vec3::new(k % side * 120, 0, k / side * 80);
        for b in blinker(&reg, at) {
            changed.insert(server.world.place(&reg, b).expect("room").section);
        }
    }
    for s in changed {
        server.touched(s);
    }
    let name = format!("{n} blinkers");
    time(&name, &mut server, &[a], |_, _| {});
}

/// `n` springs up in the air, each running down over the land.
fn springs(n: i64) {
    let mut server = Server::new(1, None);
    server.work_ahead();
    let spawn = server.spawn().as_i64vec3();
    let a = join(&mut server, spawn.as_dvec3());
    server.tick();
    let side = (n as f64).sqrt().ceil() as i64;
    for k in 0..n {
        let (x, z) = (k % side - side / 2, k / side - side / 2);
        let (x, z) = (
            spawn.x.div_euclid(10) * 10 + x * 200,
            spawn.z.div_euclid(10) * 10 + z * 200,
        );
        let y = server.wg.surface_height(x, z).div_euclid(4) * 4 + 200;
        put_with(
            &mut server,
            "spring",
            brickstead_common::colour::WHITE,
            [x, y - 3000, z + 300],
            BrickFlags::NATURAL,
        );
    }
    let name = format!("{n} springs running down the hills");
    time(&name, &mut server, &[a], |_, _| {});
}

#[test]
#[ignore]
fn what_networks_and_water_cost() {
    blinkers(100);
    blinkers(1000);
    springs(20);
    springs(100);
}

#[test]
#[ignore]
fn what_crowds_cost() {
    crowd(10);
    crowd(50);
    crowd(100);
}

/// So many loose things in one yard that all of them are one thread's work.
#[test]
#[ignore]
fn what_a_crowded_yard_costs() {
    builds(200, 50, 9, false);
}

#[test]
#[ignore]
fn what_cars_cost() {
    traffic(60, 600);
}

#[test]
#[ignore]
fn what_contraptions_cost() {
    builds(200, 50, 24, false);
    builds(500, 50, 24, false);
    builds(200, 50, 9, false);
    builds(200, 500, 40, false);
    builds(100, 200, 40, true);
    traffic(20, 600);
    traffic(60, 600);
    fleet(100);
}
