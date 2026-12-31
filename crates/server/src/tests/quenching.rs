//! Fluids that meet (`quench.rs`).

use brickstead_common::colour as c;
use brickstead_common::water::{CELL, Fluid, Q};

use super::flowing::{shaft, still_water};
use super::*;

/// Studs along a side of the basin, and plates it's deep.
const WIDE: i64 = 12;
const DEEP: i64 = 8;

/// An empty basin high up in the air, and its lowest open cell's corner.
fn basin() -> (Server, ClientEnd, I64Vec3) {
    basin_of(WIDE, DEEP)
}

fn basin_of(wide: i64, deep: i64) -> (Server, ClientEnd, I64Vec3) {
    basin_in(Server::new(1, None), wide, deep)
}

fn basin_in(mut server: Server, wide: i64, deep: i64) -> (Server, ClientEnd, I64Vec3) {
    let spawn = server.spawn().floor().as_i64vec3();
    let at = I64Vec3::new(
        spawn.x.div_euclid(20) * 20,
        spawn.y.div_euclid(4) * 4 + 400,
        spawn.z.div_euclid(20) * 20,
    );
    // (Out of its way.)
    let a = join(&mut server, (at + I64Vec3::new(-60, 100, -60)).as_dvec3());
    shaft(&mut server, at, wide, deep);
    (server, a, at)
}

/// Fill the basin's studs `x` (all along z) with `plates` of `fluid` from
/// plate `from` on, and wake it.
fn pour(
    server: &mut Server,
    at: I64Vec3,
    x: std::ops::Range<i64>,
    (from, plates): (i64, i64),
    (natural, fluid): (bool, Fluid),
) {
    pour_in(server, at, (x, 0..WIDE), (from, plates), (natural, fluid));
}

fn pour_in(
    server: &mut Server,
    at: I64Vec3,
    (x, z): (std::ops::Range<i64>, std::ops::Range<i64>),
    (from, plates): (i64, i64),
    (natural, fluid): (bool, Fluid),
) {
    let lo = at.y * Q + from * CELL;
    let hi = lo + plates * CELL;
    for (i, j) in x.clone().flat_map(|i| z.clone().map(move |j| (i, j))) {
        let (i, j) = (at.x / 10 + i, at.z / 10 + j);
        let changed = server
            .world
            .set_fluid(i, j, lo, hi, &[(lo, hi, natural, fluid)]);
        server.water_changed(i, j, changed);
    }
    server.stir(WorldBox {
        min: at + I64Vec3::new(x.start * 10, from * 4, z.start * 10),
        max: at + I64Vec3::new(x.end * 10, (from + plates) * 4, z.end * 10),
    });
}

/// What has hardened in the basin, by colour: how many studs of plate.
fn made(server: &Server, at: I64Vec3) -> HashMap<u16, i64> {
    let inside = WorldBox {
        min: at - I64Vec3::Y * 8,
        max: at + I64Vec3::new(WIDE * 10, 4 * DEEP + 200, WIDE * 10),
    };
    let mut all = HashMap::new();
    server.world.query(&server.reg, inside, |_, b| {
        if b.kind.colour != c::DARK_GREY {
            let size = server
                .reg
                .get(b.kind.shape)
                .unwrap()
                .placed_bounds(b.orient);
            *all.entry(b.kind.colour.0).or_default() += (size.max.x / 10 * size.max.z / 10) as i64;
        }
    });
    all
}

fn volume(server: &Server, at: I64Vec3, fluid: Fluid) -> i64 {
    let (lo, hi) = (at.y * Q, (at.y + 200) * Q);
    (0..WIDE * WIDE)
        .flat_map(|k| {
            (server.world).fluid_spans(at.x / 10 + k % WIDE, at.z / 10 + k / WIDE, lo, hi)
        })
        .filter(|s| s.3 == fluid)
        .map(|s| s.1 - s.0)
        .sum()
}

const OWN: bool = true;
const LOOSE: bool = false;

#[test]
fn water_poured_on_a_lava_lake_leaves_a_crust_of_obsidian() {
    let (mut server, a, at) = basin();
    pour(&mut server, at, 0..WIDE, (0, 2), (OWN, Fluid::Lava));
    still_water(&mut server, 100);
    drain(&a);
    pour(&mut server, at, 0..WIDE, (2, 2), (LOOSE, Fluid::Water));
    let took = still_water(&mut server, 2000);
    assert!(took < 2000, "it ends");
    // One plate deep all over, and the lava stays under it.
    let all = made(&server, at);
    assert_eq!(all, HashMap::from([(c::OBSIDIAN.0, WIDE * WIDE)]));
    assert_eq!(volume(&server, at, Fluid::Lava), WIDE * WIDE * CELL);
    let left = volume(&server, at, Fluid::Water);
    assert!(left > 0 && left < 2 * WIDE * WIDE * CELL, "some boiled off");
    // Players are told as of any edit, of the plate before the lava's gone.
    let msgs = drain(&a);
    assert_follow_on(&msgs);
    let plates = edits(&msgs).len() as i64;
    assert!(plates < WIDE * WIDE / 2, "mostly four at once: {plates}");
    let section = |m: &ServerMsg| matches!(m, ServerMsg::Edit { .. } | ServerMsg::Water { .. });
    let last = msgs.iter().rfind(|m| section(m)).unwrap();
    assert!(matches!(last, ServerMsg::Water { .. }));
}

#[test]
fn lava_that_runs_into_the_sea_ends_in_basalt() {
    let (mut server, _a, at) = basin();
    pour(&mut server, at, 6..WIDE, (0, 3), (OWN, Fluid::Water));
    let sea = volume(&server, at, Fluid::Water);
    pour(&mut server, at, 0..3, (0, 6), (LOOSE, Fluid::Lava));
    let took = still_water(&mut server, 6000);
    assert!(took < 6000, "it ends");
    let all = made(&server, at);
    assert!(all[&c::BASALT.0] >= WIDE, "{all:?}");
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(
        volume(&server, at, Fluid::Water) >= sea,
        "the sea never ends"
    );
}

#[test]
fn the_lands_own_lava_and_water_lie_side_by_side_for_good() {
    let (mut server, _a, at) = basin();
    pour(&mut server, at, 0..6, (0, 3), (OWN, Fluid::Lava));
    pour(&mut server, at, 6..WIDE, (0, 3), (OWN, Fluid::Water));
    let took = still_water(&mut server, 600);
    assert!(took < 100, "nothing to do: {took}");
    assert_eq!(made(&server, at), HashMap::new());
    assert_eq!(volume(&server, at, Fluid::Lava), 6 * WIDE * 3 * CELL);
}

#[test]
fn a_thin_film_of_lava_lies_beside_water_and_nothing_goes_on_for_ever() {
    let (mut server, _a, at) = basin();
    pour(&mut server, at, 6..WIDE, (0, 1), (OWN, Fluid::Water));
    let lo = at.y * Q;
    let film = [(lo, lo + CELL / 8 - 1, LOOSE, Fluid::Lava)];
    (server.world).set_fluid(at.x / 10 + 5, at.z / 10, lo, lo + CELL, &film);
    server.stir(WorldBox {
        min: at,
        max: at + 100,
    });
    assert!(still_water(&mut server, 1000) < 1000);
    assert_eq!(made(&server, at), HashMap::new());
}

/// Mined over and over, the lava's edge gives obsidian once, then basalt.
#[test]
fn obsidian_comes_only_of_lava_that_has_always_been_there() {
    let (mut server, _a, at) = basin();
    pour(&mut server, at, 0..6, (0, 1), (OWN, Fluid::Lava));
    pour(&mut server, at, 6..7, (0, 1), (LOOSE, Fluid::Water));
    still_water(&mut server, 3000);
    let first = made(&server, at);
    assert!(first.contains_key(&c::OBSIDIAN.0) && !first.contains_key(&c::BASALT.0));
    let mut found = Vec::new();
    let inside = WorldBox {
        min: at,
        max: at + I64Vec3::new(WIDE * 10, 4, WIDE * 10),
    };
    server
        .world
        .query(&server.reg, inside, |_, b| found.push(b));
    assert!(found.iter().all(|b| b.flags == BrickFlags::NATURAL));
    // (The water's gone, for the lava to run in first.)
    let (lo, hi) = (at.y * Q, at.y * Q + 4 * CELL);
    for k in 0..WIDE * WIDE {
        let (x, z) = (at.x / 10 + k % WIDE, at.z / 10 + k / WIDE);
        let dry = server.world.set_fluid(x, z, lo, hi, &[]);
        server.water_changed(x, z, dry);
    }
    pour(&mut server, at, 0..2, (0, 1), (OWN, Fluid::Lava));
    server.take_out_all(&found);
    // It runs in where that was, and then there's water again.
    still_water(&mut server, 3000);
    pour(&mut server, at, 8..10, (1, 2), (LOOSE, Fluid::Water));
    still_water(&mut server, 3000);
    let mut again = Vec::new();
    (server.world).query(&server.reg, inside, |_, b| again.push(b));
    let basalt = again.iter().filter(|b| b.kind.colour == c::BASALT);
    assert!(basalt.clone().count() > 0);
    assert!(basalt.clone().all(|b| b.flags == BrickFlags::RESTING));
}

#[test]
fn nothing_hardens_round_whoever_stands_in_it_till_they_have_gone() {
    let (mut server, a, at) = basin();
    let walking = |y: f64| ClientMsg::Position(at.as_dvec3() + DVec3::new(55.0, y, 55.0));
    a.send(ClientMsg::Keep(Kept {
        walking: true,
        ..Kept::default()
    }))
    .unwrap();
    a.send(walking(24.0)).unwrap();
    server.tick();
    pour(&mut server, at, 0..WIDE, (0, 2), (OWN, Fluid::Lava));
    pour(&mut server, at, 0..WIDE, (2, 2), (LOOSE, Fluid::Water));
    for _ in 0..600 {
        server.tick();
    }
    let round = WorldBox {
        min: at + I64Vec3::new(50, 0, 50),
        max: at + I64Vec3::new(60, 60, 60),
    };
    let inside = |server: &Server| {
        let mut n = 0;
        server.world.query(&server.reg, round, |_, _| n += 1);
        n
    };
    assert_eq!(inside(&server), 0);
    assert!(made(&server, at)[&c::OBSIDIAN.0] > WIDE * WIDE / 2);
    a.send(walking(300.0)).unwrap();
    still_water(&mut server, 600);
    assert_eq!(inside(&server), 1, "closed once they've gone");
}

#[test]
fn nothing_hardens_in_what_floats_there() {
    let (mut server, _a, at) = basin();
    let on = Default::default();
    let raft = piece(
        &server.reg,
        "brick_2x4",
        c::RED,
        on,
        at + I64Vec3::new(40, 8, 40),
    );
    let k = server.add_construct(vec![raft], Vec::new(), HashMap::new(), None);
    pour(&mut server, at, 0..WIDE, (0, 3), (OWN, Fluid::Lava));
    pour(&mut server, at, 0..WIDE, (3, 1), (LOOSE, Fluid::Water));
    for _ in 0..300 {
        server.tick();
        let b = server.physics.bounds(server.constructs[k].body);
        let boxes = server.physics.boxes_in(b, None);
        server.world.query(&server.reg, b, |_, plate| {
            if plate.kind.colour != c::OBSIDIAN {
                return;
            }
            let (lo, hi) = (
                plate.pos.as_dvec3(),
                plate.pos.as_dvec3() + DVec3::new(10.0, 4.0, 10.0),
            );
            let into = |b: &(DVec3, DVec3)| (b.1.min(hi) - b.0.max(lo)).min_element();
            assert!(boxes.iter().all(|b| into(b) < 3.0), "in the raft");
        });
    }
    assert!(made(&server, at).contains_key(&c::OBSIDIAN.0));
}

#[test]
fn aether_turns_to_crystal_in_water_and_to_ice_once_it_has_run() {
    for (natural, colour) in [(OWN, c::CRYSTAL_CLEAR), (LOOSE, c::ICE)] {
        let (mut server, _a, at) = basin();
        pour(&mut server, at, 0..WIDE, (2, 1), (LOOSE, Fluid::Water));
        pour(&mut server, at, 0..WIDE, (0, 2), (natural, Fluid::Aether));
        let took = still_water(&mut server, 2000);
        assert!(took < 2000, "it ends");
        let all = made(&server, at);
        assert!(all[&colour.0] >= WIDE, "{natural}: {all:?}");
        assert_eq!(all.len(), 1, "{natural}: {all:?}");
    }
}

#[test]
fn a_storms_rain_hardens_lava_under_the_open_sky_only() {
    let (mut server, _a, at) = basin();
    pour(&mut server, at, 0..WIDE, (0, 2), (OWN, Fluid::Lava));
    put_piece(
        &mut server,
        "plate_6x6",
        c::DARK_GREY,
        Default::default(),
        at + I64Vec3::new(0, 40, 0),
        true,
    );
    still_water(&mut server, 100);
    for k in 0..WIDE * WIDE {
        let column = (at.x / 10 + k % WIDE, at.z / 10 + k / WIDE);
        server.rain_on(column, at.y as f64, CELL as f64);
    }
    still_water(&mut server, 100);
    let all = made(&server, at);
    assert_eq!(all, HashMap::from([(c::OBSIDIAN.0, WIDE * WIDE - 36)]));
}

/// A great front of lava let into a sea, and the slowest ticks of it. To
/// measure: `cargo test --release -p brickstead-server lava_front --
/// --ignored --nocapture`.
#[test]
#[ignore]
fn lava_front_meets_a_sea() {
    let side = 96;
    let (mut server, _a, at) = basin_of(side, 10);
    pour_in(
        &mut server,
        at,
        (48..side, 0..side),
        (0, 3),
        (OWN, Fluid::Water),
    );
    still_water(&mut server, 200);
    pour_in(
        &mut server,
        at,
        (0..46, 0..side),
        (0, 9),
        (LOOSE, Fluid::Lava),
    );
    let mut times = Vec::new();
    while times.len() < 3000 && !(times.len() > 50 && server.flow.is_empty()) {
        let t = std::time::Instant::now();
        server.flow();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let sum: f64 = times.iter().sum();
    let n = times.len();
    times.sort_by(f64::total_cmp);
    let mut plates = 0;
    let all = WorldBox {
        min: at,
        max: at + I64Vec3::new(side * 10, 80, side * 10),
    };
    (server.world).query(&server.reg, all, |_, b| {
        plates += (b.kind.colour != c::DARK_GREY) as usize;
    });
    println!(
        "{n} ticks, {plates} plates: {:.2} ms a tick, 99% under {:.2}, worst {:.2}",
        sum / n as f64,
        times[n * 99 / 100],
        times[n - 1]
    );
}

/// Dev aid: a save with lava about to run into water, for pictures, as
/// `water_demo` is: `BRICKSTEAD_DEMO=dir cargo test -p brickstead-server
/// quench_demo -- --ignored --nocapture`, which says where it is.
#[test]
#[ignore]
fn quench_demo() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let dir = root.join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let (mut server, _a, at) = basin_in(Server::new(1, Some(saves)), 24, 5);
    // (What's loose runs on once it's loaded.)
    for (x, plates, kind) in [
        (12..24, 3, (OWN, Fluid::Water)),
        (0..4, 5, (OWN, Fluid::Lava)),
        (4..6, 5, (LOOSE, Fluid::Lava)),
    ] {
        pour_in(&mut server, at, (x, 0..24), (0, plates), kind);
    }
    server.send_water();
    server.save();
    let world = "name=Quench (seed 1)\nseed=1\n";
    std::fs::write(dir.join("world.txt"), world).unwrap();
    println!("the basin's corner is at {at}");
}
