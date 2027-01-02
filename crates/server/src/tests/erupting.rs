//! Volcanoes that erupt (`erupting.rs`).

use brickstead_common::colour as c;
use brickstead_common::goals::{self, GOALS};
use brickstead_common::rules::{Eruptions, Mode, Rules};
use brickstead_common::shape::Colour;
use brickstead_common::survival::health::Harm;
use brickstead_common::water::COLS;
use brickstead_worldgen::eruption;
use brickstead_worldgen::volcano::Volcano;

use super::*;

const SEED: u64 = 55;
const SECOND: u64 = TICK_HZ as u64;

fn volcano() -> Volcano {
    eruption::nearest(SEED, 0.0, 0.0, 120_000).unwrap()
}

/// A world with somebody up at a volcano's rim, and the land there.
fn by_a_volcano(eruptions: Eruptions) -> (Server, ClientEnd, Volcano) {
    let mut server = Server::new(SEED, None);
    server.set_rules(Rules {
        eruptions,
        hostiles: false,
        ..Rules::new(Mode::Survival)
    });
    let v = volcano();
    // (When it won't by itself for a while.)
    let quiet = |server: &Server| {
        let secs = server.weather_secs();
        eruption::next(&v, secs).is_none_or(|e| e.from > secs + 1500.0)
    };
    while !quiet(&server) {
        server.ticks += 60 * SECOND;
    }
    let at = DVec3::new(v.x as f64, v.lava as f64 + 900.0, v.z as f64);
    let a = join(&mut server, at);
    let r = v.radius() * 3 / 4;
    server.load_around(WorldBox {
        min: I64Vec3::new(v.x - r, v.lava - 900, v.z - r),
        max: I64Vec3::new(v.x + r, v.lava + 500, v.z + r),
    });
    for _ in 0..SECOND {
        server.tick();
        drain(&a);
    }
    (server, a, v)
}

fn erupt(server: &mut Server) {
    server.have_erupt(0).unwrap();
}

/// How many cells of loose lava there are on the cone.
fn lava(server: &Server, v: &Volcano) -> usize {
    let on = |v: i64| v.div_euclid(SECTION_SIZE as i64) as i32;
    let r = v.radius() + 640;
    let mut n = 0;
    for x in on(v.x - r)..=on(v.x + r) {
        for z in on(v.z - r)..=on(v.z + r) {
            for y in on(v.lava - 2500)..=on(v.lava + 900) {
                let pos = SectionPos(IVec3::new(x, y, z));
                let all = (0..COLS * COLS).map(|k| (k % COLS, k / COLS));
                n += all.map(|c| server.lava_in(pos, c).len()).sum::<usize>();
            }
        }
    }
    n
}

fn plates(server: &Server, around: I64Vec3, by: i64, colour: Colour) -> Vec<Brick> {
    let mut all = Vec::new();
    let round = WorldBox {
        min: around - by,
        max: around + by,
    };
    server.world.query(&server.reg, round, |_, b| {
        let name = &server.reg.get(b.kind.shape).unwrap().name;
        if b.kind.colour == colour && name.starts_with("plate") {
            all.push(b);
        }
    });
    all
}

fn run(server: &mut Server, a: &ClientEnd, secs: u64) {
    for _ in 0..secs * SECOND {
        server.tick();
        drain(a);
    }
}

#[test]
fn lava_runs_down_an_erupting_volcano_and_goes_cold_as_rock_that_stays() {
    let (mut server, a, v) = by_a_volcano(Eruptions::Spare);
    assert_eq!(lava(&server, &v), 0);
    let top = I64Vec3::new(v.x, v.lava, v.z);
    let before = plates(&server, top, v.radius(), c::BASALT).len();
    erupt(&mut server);
    run(&mut server, &a, 20);
    assert_eq!(lava(&server, &v), 0, "it only rumbles so far");
    run(&mut server, &a, 60);
    let hot = lava(&server, &v);
    assert!(hot > 200, "{hot} cells of lava");
    assert!(server.hot_cells() > 200);
    run(&mut server, &a, 260);
    assert_eq!(lava(&server, &v), 0, "all of it's cold");
    assert_eq!(server.hot_cells(), 0);
    let left = plates(&server, top, v.radius(), c::BASALT);
    let made = left.len() - before;
    assert!((300..20_000).contains(&made), "{made} plates");
    assert!(left.iter().all(|b| b.flags == BrickFlags::NATURAL));
}

#[test]
fn where_the_rule_is_off_nothing_comes_out_and_nobody_can_ask() {
    let (mut server, a, v) = by_a_volcano(Eruptions::Off);
    assert!(server.have_erupt(0).is_err());
    run(&mut server, &a, 5);
    assert_eq!(lava(&server, &v), 0);
}

/// Three huts right under the vents, of wood and of stone: how many of
/// their bricks still stand, and how many plates of rock are right by them.
fn huts(eruptions: Eruptions) -> ((usize, usize), usize) {
    let (mut server, a, _) = by_a_volcano(eruptions);
    erupt(&mut server);
    run(&mut server, &a, 2);
    let vents = server.vents_now();
    let v = volcano();
    let mut built = (Vec::new(), Vec::new());
    for &(x, _, z) in &vents {
        // (On down the slope.)
        let (dx, dz) = (x * 10 - v.x, z * 10 - v.z);
        let far = (dx as f64).hypot(dz as f64);
        let on = |by: f64| {
            (
                v.x + (dx as f64 * (1.0 + by / far)) as i64,
                v.z + (dz as f64 * (1.0 + by / far)) as i64,
            )
        };
        for (k, colour) in [c::PLANKS, c::ROCK].into_iter().enumerate() {
            for n in -3..3i64 {
                let (x, z) = on(150.0 + 60.0 * k as f64);
                let (x, z) = ((x + n * 40).div_euclid(10) * 10, z.div_euclid(10) * 10);
                let (top, _) = server.topmost(x, z, (v.lava - 1500, v.lava + 900)).unwrap();
                let b = piece(
                    &server.reg,
                    "brick_2x4",
                    colour,
                    Orientation::IDENTITY,
                    I64Vec3::new(x, top + 4, z),
                );
                if server.world.place(&server.reg, b).is_ok() {
                    if k == 0 {
                        built.0.push(b)
                    } else {
                        built.1.push(b)
                    };
                }
            }
        }
    }
    let beside = |server: &Server| -> usize {
        let all = built.0.iter().chain(&built.1);
        all.map(|b| plates(server, b.pos, 25, c::BASALT).len())
            .sum()
    };
    let before = beside(&server);
    run(&mut server, &a, 150);
    let stand = |all: &[Brick]| {
        let there = |b: &&Brick| server.world.find(&server.reg, b.key()).is_some();
        all.iter().filter(there).count()
    };
    assert!(built.0.len() > 4 && built.1.len() > 4);
    let by = beside(&server).saturating_sub(before);
    (
        (
            built.0.len() - stand(&built.0),
            built.1.len() - stand(&built.1),
        ),
        by,
    )
}

#[test]
fn lava_spares_what_is_built_unless_the_rule_says_damage() {
    let ((wood, stone), by) = huts(Eruptions::Spare);
    assert_eq!((wood, stone, by), (0, 0, 0));
    let ((wood, stone), _) = huts(Eruptions::Damage);
    assert!(wood > 0, "wood burns");
    assert!(stone < wood, "{stone} of stone, {wood} of wood");
}

#[test]
fn rocks_hurt_those_who_stand_where_they_land_only_where_they_may() {
    for (rule, hurts) in [(Eruptions::Spare, false), (Eruptions::Damage, true)] {
        let (mut server, a, v) = by_a_volcano(rule);
        erupt(&mut server);
        run(&mut server, &a, 60);
        let now = server.weather_secs();
        let e = eruption::now(&v, now, server.forced.map(|f| f.0)).unwrap();
        let rock = e.landing(&v, now + 1.0, now + 20.0).next().unwrap();
        let (x, z) = (rock.to.x as i64, rock.to.z as i64);
        let land = server.wg.surface_height(x, z) as f64;
        server.clients[0].pos = Some(rock.to.with_y(land + 30.0));
        let mut hurt = false;
        for _ in 0..21 * SECOND {
            server.tick();
            hurt |= drain(&a)
                .iter()
                .any(|m| matches!(m, ServerMsg::Health(_, Some(Harm::Eruption))));
        }
        assert_eq!(hurt, hurts, "{rule:?}");
    }
}

#[test]
fn hot_lava_is_known_again_after_a_restart() {
    let (dir, saves) = temp_saves("hot-lava");
    let mut server = Server::new(SEED, Some(saves()));
    server.hot_again(&[(1, 2, 3), (-4, 5, 6)]);
    server.save();
    drop(server);
    let server = Server::new(SEED, Some(saves()));
    assert_eq!(server.hot_cells(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// `cargo test --release -p brickstead-server -- --ignored --nocapture what_an_eruption_costs`
#[test]
#[ignore]
fn what_an_eruption_costs() {
    let (mut server, a, v) = by_a_volcano(Eruptions::Spare);
    let ms = |server: &mut Server, secs: u64, what: &str| {
        let mut all: Vec<f64> = (0..secs * SECOND)
            .map(|_| {
                let t = std::time::Instant::now();
                server.tick();
                let ms = t.elapsed().as_secs_f64() * 1e3;
                drain(&a);
                ms
            })
            .collect();
        all.sort_by(f64::total_cmp);
        let mean = all.iter().sum::<f64>() / all.len() as f64;
        eprintln!(
            "{what}: {mean:.2} ms in the mean, 99%: {:.2}, worst {:.2}; {} hot cells",
            all[all.len() * 99 / 100],
            all[all.len() - 1],
            server.hot_cells()
        );
    };
    let top = I64Vec3::new(v.x, v.lava, v.z);
    let before = plates(&server, top, v.radius(), c::BASALT);
    let before: HashSet<I64Vec3> = before.iter().map(|b| b.pos).collect();
    ms(&mut server, 10, "quiet");
    erupt(&mut server);
    ms(&mut server, 29, "rumbling");
    for k in 0..8 {
        ms(&mut server, 30, &format!("erupting, {} s", 30 * k));
    }
    for k in 0..5 {
        ms(&mut server, 30, "after");
        eprintln!("  {k}: {} cells of lava in all", lava(&server, &v));
    }
    let mut left = plates(&server, top, v.radius(), c::BASALT);
    left.retain(|b| !before.contains(&b.pos));
    let far = |b: &Brick| ((b.pos.x - v.x) as f64).hypot((b.pos.z - v.z) as f64);
    let most = left.iter().map(far).fold(0.0, f64::max);
    eprintln!(
        "{} plates, out to {most:.0} of {} units (rim {}); lava left: {}",
        left.len(),
        v.radius(),
        v.rim(),
        lava(&server, &v)
    );
}

/// How lava lies on the cone as it runs: whether in tongues, or in bits. Run it
/// before and after changing what it does.
#[test]
#[ignore]
fn how_lava_lies_together() {
    let (mut server, a, v) = by_a_volcano(Eruptions::Spare);
    erupt(&mut server);
    run(&mut server, &a, 30);
    for k in 1..=9 {
        run(&mut server, &a, 15);
        // Each column's top, and how much (plates) is in it.
        let mut columns: HashMap<(i64, i64), (i64, f64)> = HashMap::new();
        for c in server.hot_list() {
            let held = server.held(c).0 as f64 / brickstead_common::water::CELL as f64;
            // (Those it has run out of are still in the list for a while.)
            if held == 0.0 {
                continue;
            }
            let it = columns.entry((c.0, c.2)).or_insert((c.1, 0.0));
            *it = (it.0.max(c.1), it.1 + held);
        }
        let out = |c: &(i64, i64)| ((c.0 * 10 - v.x) as f64).hypot((c.1 * 10 - v.z) as f64);
        let far = 100.0 * columns.keys().map(out).fold(0.0, f64::max) / v.radius() as f64;
        // (Clients draw it in whole units, a quarter of a plate: of less than
        // half of one nothing's seen.)
        let seen = columns.values().filter(|c| c.1 >= 0.125).count();
        let (all, deep) = (columns.len(), columns.values().map(|c| c.1).sum::<f64>());
        // Those that touch, a few plates up or down.
        let mut bits: Vec<usize> = Vec::new();
        while let Some(&first) = columns.keys().next() {
            let mut next = vec![(first, columns.remove(&first).unwrap().0)];
            let mut n = 0;
            while let Some(((x, z), y)) = next.pop() {
                n += 1;
                for to in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (x + dx, z + dz))) {
                    if columns.get(&to).is_some_and(|c| (c.0 - y).abs() <= 6) {
                        next.push((to, columns.remove(&to).unwrap().0));
                    }
                }
            }
            bits.push(n);
        }
        bits.sort_unstable_by(|a, b| b.cmp(a));
        let big: usize = bits.iter().filter(|n| **n >= 40).sum();
        eprintln!(
            "{} s: {all} columns, {seen} of them seen, {:.2} plates deep, out to {far:.0}% of the way; in {} bits, {:.0}% in those of 40 or more; the biggest {:?}",
            15 * k,
            deep / all.max(1) as f64,
            bits.len(),
            100.0 * big as f64 / all.max(1) as f64,
            &bits[..bits.len().min(4)]
        );
    }
}

/// The server has none of it loaded while somebody only looks on.
#[test]
fn lava_runs_on_land_nobody_has_touched_and_on_past_what_was_loaded() {
    let v = volcano();
    for ahead in [false, true] {
        let mut server = Server::new(SEED, None);
        if ahead {
            server.work_ahead();
        }
        let from = DVec3::new(v.x as f64, 1500.0, v.z as f64 + 1600.0);
        let a = join(&mut server, from);
        run(&mut server, &a, 5);
        erupt(&mut server);
        for _ in 0..70 * SECOND {
            server.tick();
            drain(&a);
            if ahead {
                std::thread::sleep(std::time::Duration::from_micros(300));
            }
        }
        assert!(server.hot_cells() > 1000, "{}", server.hot_cells());
        let low = server.hot_lowest();
        assert!(low < v.lava - 50, "down to {low} from {}", v.lava);
    }
}

#[test]
fn who_sees_one_erupt_has_done_that_goal_and_can_ask_when_the_next_is() {
    let (mut server, a, v) = by_a_volcano(Eruptions::Spare);
    let done = |server: &Server| {
        let player = server.clients[0].player.unwrap();
        let goal = &GOALS[goals::by_name("eruption").unwrap()];
        server.lives.all[&player].goals.is_done(goal)
    };
    assert!(server.told_of(&v).starts_with("is quiet"));
    erupt(&mut server);
    assert_eq!(server.told_of(&v), "is about to erupt");
    run(&mut server, &a, 20);
    assert!(!done(&server), "it only rumbles");
    run(&mut server, &a, 30);
    assert_eq!(server.told_of(&v), "is erupting");
    assert!(done(&server));
    a.send(ClientMsg::Chat("/find volcano".into())).unwrap();
    server.tick();
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Chat(s) if s.contains("is erupting"));
    assert!(drain(&a).iter().any(told));
}
