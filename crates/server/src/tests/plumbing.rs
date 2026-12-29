//! Pumps, tanks and the pools they fill.

use brickstead_common::colour;
use brickstead_common::orientation::Orientation;
use brickstead_common::plumb::{self, Says};
use brickstead_common::water::{CELL, Fluid, Q};

use super::*;

const Y: i64 = 3000;

/// Put `name` with its low corner at `at`, turned by `yaw`.
fn put(server: &mut Server, name: &str, at: [i64; 3], yaw: u8) -> Brick {
    let colour = match name {
        n if n.starts_with("plate_1") => colour::COPPER,
        _ => colour::GLASS,
    };
    let orient = Orientation::yaw(yaw);
    put_piece(server, name, colour, orient, I64Vec3::from_array(at), false)
}

fn take(server: &mut Server, b: &Brick) {
    let r = server.world.find(&server.reg, b.key()).unwrap();
    server.world.remove(&server.reg, r).unwrap();
    server.touched(r.section);
    server.flow_into(b);
}

/// Have all of an aquarium loaded, as it is once somebody's near for long.
fn load_all(server: &mut Server) {
    server.load_around(WorldBox {
        min: I64Vec3::new(-10, Y - 10, -100),
        max: I64Vec3::new(150, Y + 100, 100),
    });
}

/// Use a pump or valve.
fn flip(server: &mut Server, b: &Brick) -> Brick {
    let new = brickstead_common::power::flipped(&server.reg, b).unwrap();
    let r = server.world.find(&server.reg, b.key()).unwrap();
    server.world.remove(&server.reg, r).unwrap();
    server.world.place(&server.reg, new).unwrap();
    server.touched(r.section);
    new
}

/// Loose water in all the world, in tanks and in mouths.
fn all_water(server: &Server) -> i64 {
    let mut out = server.plumber.waiting();
    for (_, s) in server.world.sections() {
        let spans = s.water().columns().flat_map(|c| c.2);
        let loose = spans.filter(|s| !s.natural);
        out += loose.map(|s| (s.hi - s.lo) as i64).sum::<i64>();
    }
    out + (server.grid.saved_tanks().iter()).map(|t| t.1).sum::<i64>()
}

/// A glass box of `wide` studs across inside and `high` bricks high, its
/// floor's top at `Y` and its inside from (10, 10) on, with a pipe in at the
/// foot of its wall to a mouth; a pump before it, with its battery, and the
/// biggest tank behind that. Returns the pump, the tank and the wall's
/// brick at the far side.
struct Aquarium {
    pump: Brick,
    tank: Brick,
    wall: Brick,
    wide: i64,
}

impl Aquarium {
    fn build(server: &mut Server, wide: i64, high: i64) -> Self {
        for x in 0..wide + 2 {
            for z in 0..wide + 2 {
                put(server, "tile_1x1", [x * 10, Y - 4, z * 10], 0);
            }
        }
        let mut wall = None;
        for k in 0..high {
            for a in 0..wide + 2 {
                for b in 0..wide + 2 {
                    let edge = a == 0 || b == 0 || a == wide + 1 || b == wide + 1;
                    if !edge || (a, b, k) == (1, 0, 0) {
                        continue;
                    }
                    let one = put(server, "brick_1x1", [a * 10, Y + 12 * k, b * 10], 0);
                    if (a, b, k) == (2, wide + 1, 0) {
                        wall = Some(one);
                    }
                }
            }
        }
        put(server, "water_pipe_1x1", [10, Y, 0], 0);
        put(server, "tile_1x1", [10, Y + 8, 0], 0);
        put(server, "water_mouth", [10, Y, 10], 0);
        let pump = put(server, "water_pump", [10, Y, -30], 0);
        put(server, "battery_1x1", [0, Y, -20], 0);
        let tank = put(server, "water_tank_6x6", [0, Y, -90], 0);
        Self {
            pump,
            tank,
            wall: wall.unwrap(),
            wide,
        }
    }

    /// How high the water stands over the floor in each column but the
    /// mouth's, lowest and highest (steps).
    fn level(&self, server: &Server) -> (i64, i64) {
        let mut out = (i64::MAX, 0);
        for x in 1..=self.wide {
            for z in 1..=self.wide {
                if (x, z) == (1, 1) {
                    continue;
                }
                let spans = server.world.fluid_spans(x, z, Y * Q, (Y + 400) * Q);
                let h: i64 = spans.iter().map(|s| s.1 - s.0).sum();
                out = (out.0.min(h), out.1.max(h));
            }
        }
        out
    }

    fn turn_round(&mut self, server: &mut Server) {
        self.pump = flip(server, &self.pump);
    }
}

fn start() -> (Server, ClientEnd) {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(40.0, Y as f64 + 60.0, 40.0));
    (server, a)
}

/// Have `amount` in `tank`, which was only just put down.
fn fill(server: &mut Server, tank: &Brick, amount: i64) {
    server.grid.put_fill(tank.pos, amount as f32);
    server.power();
    assert_eq!(server.grid.tank(tank.pos), amount);
}

/// Tick on, with no more or less water in the world than there was.
fn run(server: &mut Server, ticks: usize) {
    let all = all_water(server);
    for k in 0..ticks {
        server.tick();
        assert_eq!(all_water(server), all, "after {k} ticks");
    }
}

#[test]
fn a_pump_fills_a_glass_box_evenly_and_empties_it_turned_round() {
    let (mut server, _a) = start();
    let mut it = Aquarium::build(&mut server, 6, 3);
    let amount = 12_000;
    fill(&mut server, &it.tank, amount);
    run(&mut server, 40);
    assert_eq!(server.grid.says(it.pump.pos), Says::Pumping);
    run(&mut server, 500);
    assert_eq!(server.grid.tank(it.tank.pos), 0);
    assert_eq!(server.grid.says(it.pump.pos), Says::Dry);
    let (low, high) = it.level(&server);
    // (In 36 columns, less where the mouth is.)
    assert!(high - low <= 16 && low > 320, "from {low} to {high}");
    // It stays so, and nothing runs.
    let sent = server.flow.sent;
    run(&mut server, 100);
    assert_eq!(it.level(&server), (low, high));
    assert!(server.flow.sent - sent < 3 && server.flow.is_empty());
    // Round, and it's all back in the tank.
    it.turn_round(&mut server);
    run(&mut server, 700);
    assert!(server.grid.tank(it.tank.pos) > amount - 10);
    assert_eq!(it.level(&server).1, 0);
    assert_eq!(server.grid.says(it.pump.pos), Says::Dry);
}

#[test]
fn a_pool_is_full_at_its_rim_and_runs_out_of_a_hole() {
    let (mut server, _a) = start();
    let it = Aquarium::build(&mut server, 4, 1);
    fill(&mut server, &it.tank, 40_000);
    run(&mut server, 400);
    assert_eq!(server.grid.says(it.pump.pos), Says::Full);
    assert_eq!(it.level(&server), (3 * CELL, 3 * CELL));
    let left = server.grid.tank(it.tank.pos);
    run(&mut server, 300);
    assert!(left - server.grid.tank(it.tank.pos) < 2000);
    take(&mut server, &it.wall);
    for _ in 0..60 {
        server.tick();
    }
    assert!(it.level(&server).1 < 2 * CELL, "{:?}", it.level(&server));
}

#[test]
fn the_sea_gives_and_takes_without_end_and_lava_nothing() {
    let (mut server, _a) = start();
    let mut it = Aquarium::build(&mut server, 4, 2);
    let sea = |server: &mut Server, fluid| {
        for x in 1..=4 {
            for z in 1..=4 {
                let spans = [(Y * Q, (Y + 16) * Q, true, fluid)];
                server.world.set_fluid(x, z, Y * Q, (Y + 16) * Q, &spans);
            }
        }
    };
    sea(&mut server, Fluid::Water);
    it.turn_round(&mut server);
    for _ in 0..1700 {
        server.tick();
    }
    let holds = plumb::fixture("water_tank_6x6").unwrap().holds();
    assert_eq!(server.grid.tank(it.tank.pos), holds);
    assert_eq!(server.grid.says(it.pump.pos), Says::Full);
    it.turn_round(&mut server);
    for _ in 0..1700 {
        server.tick();
    }
    assert_eq!(server.grid.tank(it.tank.pos), 0);
    sea(&mut server, Fluid::Lava);
    server
        .grid
        .set_tank(it.tank.pos, plumb::fixture("water_tank_6x6").unwrap(), 500);
    for _ in 0..40 {
        server.tick();
    }
    assert_eq!(server.grid.says(it.pump.pos), Says::Hot);
    assert_eq!(server.grid.tank(it.tank.pos), 500);
}

#[test]
fn a_broken_tank_spills_what_was_in_it() {
    let (mut server, _a) = start();
    let it = Aquarium::build(&mut server, 4, 2);
    take(&mut server, &it.pump);
    fill(&mut server, &it.tank, 9_000);
    run(&mut server, 5);
    assert_eq!(server.grid.tank(it.tank.pos), 9_000);
    let all = all_water(&server);
    take(&mut server, &it.tank);
    server.power();
    server.plumb();
    assert_eq!(all_water(&server), all);
    assert_eq!(server.grid.tank(it.tank.pos), 0);
}

/// Pumps turned and valves opened as it comes, pieces broken and put back,
/// and the server started again: never a drop more or less.
#[test]
fn no_water_is_made_or_lost_whatever_is_done() {
    let (dir, saves) = temp_saves("plumbing");
    let mut server = Server::new(1, Some(saves()));
    let at = DVec3::new(40.0, Y as f64 + 60.0, 40.0);
    let mut _a = join(&mut server, at);
    let mut it = Aquarium::build(&mut server, 4, 3);
    // A second tank beside the first, a valve between.
    let mut valve = put(&mut server, "water_valve_open", [60, Y, -70], 1);
    let second = put(&mut server, "water_tank_4x4", [70, Y, -90], 0);
    fill(&mut server, &it.tank, 14_000);
    let all = all_water(&server);
    let mut dice = 7u64;
    for round in 0..60 {
        dice = dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        match dice >> 40 & 7 {
            0..=2 => it.turn_round(&mut server),
            3 | 4 => valve = flip(&mut server, &valve),
            5 => {
                // The pump gone, and a new one.
                take(&mut server, &it.pump);
                server.tick();
                let name = server.reg.get(it.pump.kind.shape).unwrap().name.clone();
                it.pump = put(&mut server, &name, [10, Y, -30], 0);
            }
            6 => {
                server.save();
                drop(server);
                server = Server::new(1, Some(saves()));
                _a = join(&mut server, at);
                load_all(&mut server);
                for _ in 0..30 {
                    server.tick();
                }
            }
            _ => {}
        }
        for _ in 0..(dice >> 50) % 150 {
            server.tick();
        }
        assert_eq!(all_water(&server), all, "round {round}");
    }
    assert!(
        server.grid.tank(second.pos) > 0,
        "the valve let some through"
    );
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signals_saved_before_there_was_plumbing_still_load() {
    let (dir, saves) = temp_saves("plumbing-before");
    let at = [120, 3000, -40];
    let mut data = b"SBS1".to_vec();
    data.extend(bitcode::encode(&crate::saving::SignalsBefore {
        pipes: vec![([1, 2, 3], 70)],
        batteries: vec![(at, 0.25)],
    }));
    saves().save_signals(&data).unwrap();
    let read = crate::saving::read_signals(&mut Some(saves()));
    assert_eq!(read.pipes, [([1, 2, 3], 70)]);
    assert_eq!(read.batteries, [(at, 0.25)]);
    assert!(read.tanks.is_empty() && read.mouths.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// (Pumped out, it lies on the floor, and swims again in new water.)
#[test]
fn a_fish_let_go_in_a_pumped_aquarium_stays_in_it_and_lives() {
    use brickstead_common::fauna::Touch;
    let (mut server, a) = start();
    (server.fauna.on, server.fauna.wild) = (true, false);
    // (Animals are only where the ground's known.)
    let layer = crate::fauna::layer_of(DVec3::new(60.0, Y as f64, 60.0));
    for k in 0..9 {
        let c = glam::IVec2::new(k % 3 - 1, k / 3 - 1);
        let tile = crate::ground::Tile::made(c, |_, _| (Y - 900, None));
        server.fauna.map.tiles.insert((layer, c), tile);
    }
    let mut it = Aquarium::build(&mut server, 10, 5);
    let water = 100 * 4 * CELL;
    fill(&mut server, &it.tank, water);
    run(&mut server, 1500);
    let (low, high) = it.level(&server);
    assert!(low > 0 && high - low <= 16, "from {low} to {high}");
    let piece = server.reg.by_name("fish_clown").unwrap().0;
    let at = [60.0, Y as f64 + 14.0, 60.0];
    drain(&a);
    a.send(ClientMsg::Touch(Touch::Free { piece, at })).unwrap();
    server.tick();
    let msgs = drain(&a);
    assert_eq!(server.fauna.animals.len(), 1, "{msgs:?}");
    let glass = |p: DVec3| p.x > 10.0 && p.x < 110.0 && p.z > 10.0 && p.z < 110.0;
    let mut been = (DVec3::MAX, DVec3::MIN);
    for k in 0..3600 {
        server.tick();
        let p = server.fauna.animals[0].at;
        assert!(glass(p) && server.world.wet_at(p), "{p} after {k}");
        been = (been.0.min(p), been.1.max(p));
    }
    assert!(
        (been.1 - been.0).length() > 40.0,
        "it swims about: {been:?}"
    );
    it.turn_round(&mut server);
    for _ in 0..2500 {
        server.tick();
    }
    assert_eq!(it.level(&server).1, 0);
    let p = server.fauna.animals[0].at;
    assert!(
        glass(p) && (p.y - Y as f64).abs() < 12.0,
        "on the floor: {p}"
    );
    it.turn_round(&mut server);
    for _ in 0..2500 {
        server.tick();
    }
    let p = server.fauna.animals[0].at;
    assert!(glass(p) && server.world.wet_at(p), "{p}");
}

/// With nobody near the pool isn't there to be filled, and the pump waits.
#[test]
fn a_pump_waits_while_its_pool_is_not_loaded() {
    let (dir, saves) = temp_saves("plumbing-far");
    let mut server = Server::new(1, Some(saves()));
    let at = DVec3::new(40.0, Y as f64 + 60.0, 40.0);
    let a = join(&mut server, at);
    let it = Aquarium::build(&mut server, 8, 3);
    fill(&mut server, &it.tank, 40_000);
    run(&mut server, 60);
    let all = all_water(&server);
    drop(a);
    let _b = join(&mut server, DVec3::new(60_000.0, 3000.0, 0.0));
    for _ in 0..400 {
        server.tick();
    }
    let pool = SectionPos::containing(it.wall.pos);
    assert!(!server.loaded.contains(&pool));
    assert_eq!(server.grid.says(it.pump.pos), Says::Far);
    let left = server.grid.tank(it.tank.pos);
    assert!(left > 0);
    for _ in 0..100 {
        server.tick();
    }
    assert_eq!(server.grid.tank(it.tank.pos), left);
    // Somebody comes back, and it goes on by itself.
    let _c = join(&mut server, at);
    for _ in 0..60 {
        server.tick();
    }
    assert!(server.loaded.contains(&pool));
    assert_eq!(server.grid.says(it.pump.pos), Says::Pumping);
    load_all(&mut server);
    assert_eq!(all_water(&server), all);
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

/// String a hose from a piece to another.
fn hose(server: &mut Server, a: &Brick, b: &Brick, colour: brickstead_common::shape::Colour) {
    use brickstead_common::cable::{self, CableKind};
    let ends = [a, b].map(|b| cable::exits_of(&server.reg, b, CableKind::Hose).unwrap());
    let c = cable::string(
        &ends[0],
        &ends[1],
        CableKind::Hose,
        colour,
        |x, z, lo, hi| cable::column_top(&server.reg, &server.world, x, z, lo, hi),
    )
    .unwrap();
    let section = server.world.add_cable(&c).unwrap();
    server.touched(section);
}

/// Dev aid: plumbing to take pictures of, up in the air by the origin:
/// `BRICKSTEAD_DEMO=dir cargo test -p brickstead-server plumbing_demo --
/// --ignored`, then run the client with `BRICKSTEAD_SAVES=dir
/// BRICKSTEAD_SEED=1` and the camera about `@40,3100,200,0,-15`.
#[test]
#[ignore]
fn plumbing_demo() {
    let dir = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap()).join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let _a = join(&mut server, DVec3::new(40.0, Y as f64 + 60.0, 40.0));
    let grey = colour::LIGHT_GREY;
    let id = Orientation::IDENTITY;
    let it = Aquarium::build(&mut server, 10, 5);
    for at in [[0, 0], [60, 0], [0, 60], [60, 60]] {
        let at = I64Vec3::new(at[0], Y - 8, at[1]);
        put_piece(&mut server, "plate_6x6", colour::SANDSTONE, id, at, true);
    }
    for x in 0..5 {
        for z in 0..3 {
            let at = I64Vec3::new(-60 + 60 * x, Y - 8, -240 + 60 * z);
            put_piece(&mut server, "plate_6x6", grey, id, at, true);
        }
    }
    let mut tanks = vec![(it.tank, 100 * 7 * CELL + 6000)];
    for k in 0..5 {
        let t = put(
            &mut server,
            "water_tank_2x2",
            [-50 + 30 * k, Y - 4, -230],
            0,
        );
        tanks.push((t, plumb::fixture("water_tank_2x2").unwrap().holds() * k / 4));
    }
    let big = put(&mut server, "water_tank_4x4", [110, Y - 4, -230], 0);
    tanks.push((big, 11_000));
    // A corner, a tee, a cross and one going up, with a valve and a mouth.
    for at in [
        [-40, -170],
        [-40, -130],
        [0, -170],
        [40, -150],
        [40, -130],
        [30, -140],
        [50, -140],
    ] {
        put(&mut server, "water_pipe_1x1", [at[0], Y - 4, at[1]], 0);
    }
    put(&mut server, "water_pipe_1x1", [40, Y - 4, -140], 0);
    put(&mut server, "water_pipe_1x2", [-40, Y - 4, -160], 0);
    put(&mut server, "water_valve_open", [-40, Y - 4, -140], 0);
    put(&mut server, "water_pipe_1x2", [-30, Y - 4, -130], 1);
    put(&mut server, "water_mouth", [-10, Y - 4, -130], 0);
    put(&mut server, "water_valve_shut", [10, Y - 4, -170], 1);
    put(&mut server, "water_mouth_down", [0, Y + 4, -170], 0);
    let end = put(&mut server, "water_pipe_1x4", [80, Y - 4, -160], 0);
    let pump = put(&mut server, "water_pump", [110, Y - 4, -170], 0);
    put(&mut server, "battery_1x1", [120, Y - 4, -160], 0);
    hose(&mut server, &pump, &end, colour::DARK_GREEN);
    hose(&mut server, &end, &big, colour::RED);
    for (t, amount) in &tanks {
        server.grid.put_fill(t.pos, *amount as f32);
    }
    for _ in 0..1800 {
        server.tick();
    }
    eprintln!(
        "{:?}, {:?}",
        it.level(&server),
        server.grid.says(it.pump.pos)
    );
    server.save();
}

/// How long 200 pumps take a tick, 50 of them filling one pool of 100 × 100
/// studs: `cargo test --release -p brickstead-server plumbing::how_long --
/// --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn how_long_pumps_take() {
    use std::time::{Duration, Instant};
    let (mut server, _a) = start();
    server.load_around(WorldBox {
        min: I64Vec3::new(-200, Y - 100, -1400),
        max: I64Vec3::new(3400, Y + 200, 1200),
    });
    let reg = ShapeRegistry::builtin();
    let mut touched = HashSet::new();
    let mut lay = |server: &mut Server, name: &str, x: i64, y: i64, z: i64| {
        let at = I64Vec3::new(x, Y + y, z);
        let b = piece(&reg, name, colour::GLASS, Orientation::IDENTITY, at);
        let r = server.world.place(&server.reg, b);
        touched.insert(
            r.unwrap_or_else(|e| panic!("{name} at {at}: {e:?}"))
                .section,
        );
        b
    };
    for x in 0..102 {
        for z in 0..102 {
            lay(&mut server, "tile_1x1", x * 10, -4, z * 10);
            if x == 0 || z == 0 || x == 101 || z == 101 {
                for k in 0..2 {
                    if z > 0 || k > 0 || x % 2 == 0 || x > 100 {
                        lay(&mut server, "brick_1x1", x * 10, 12 * k, z * 10);
                    }
                }
            }
        }
    }
    let mut full = Vec::new();
    let mut empty = Vec::new();
    for k in 0..50 {
        let x = 10 + 20 * k;
        lay(&mut server, "water_pipe_1x1", x, 0, 0);
        lay(&mut server, "tile_1x1", x, 8, 0);
        lay(&mut server, "water_mouth", x, 0, 10);
        lay(&mut server, "water_pump", x, 0, -30);
        lay(&mut server, "battery_1x1", x + 10, 0, -20);
        full.push(lay(&mut server, "water_tank_2x2", x, 0, -50));
    }
    for k in 0..150 {
        let (x, z) = (20 * (k % 50), -200 - 100 * (k / 50));
        lay(&mut server, "water_pump", x, 0, z);
        lay(&mut server, "battery_1x1", x + 10, 0, z + 10);
        full.push(lay(&mut server, "water_tank_2x2", x, 0, z - 20));
        empty.push(lay(&mut server, "water_tank_2x2", x, 0, z + 30));
    }
    for s in touched {
        server.touched(s);
    }
    let f = plumb::fixture("water_tank_2x2").unwrap();
    for _ in 0..30 {
        server.tick();
    }
    for on in [false, true] {
        let (mut all, mut most, mut whole) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let mut slow = 0;
        const TICKS: u32 = 900;
        for _ in 0..TICKS {
            for t in &full {
                server
                    .grid
                    .set_tank(t.pos, f, if on { f.holds() } else { 0 });
            }
            for t in &empty {
                server.grid.set_tank(t.pos, f, 0);
            }
            let from = Instant::now();
            server.plumb();
            let took = from.elapsed();
            server.tick();
            whole += from.elapsed();
            all += took;
            slow += (took > Duration::from_millis(5)) as u32;
            most = most.max(took);
        }
        let spans = server.world.fluid_spans(50, 50, Y * Q, (Y + 50) * Q);
        eprintln!(
            "pumping {on}: {:?} a tick, at most {most:?}, {slow} over 5 ms; whole ticks {:?}; pool {spans:?}",
            all / TICKS,
            whole / TICKS,
        );
    }
}
