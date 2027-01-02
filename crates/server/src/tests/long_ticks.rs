//! What makes single ticks long: measurements, run by hand, in a release
//! build:
//!
//! cargo test --release -p brickstead-server --lib -- --ignored
//! --nocapture --test-threads 1 long_ticks

use std::time::{Duration, Instant};

use brickstead_common::colour as c;
use brickstead_common::craft::Craft;
use brickstead_common::plan::MAX_CABLES;
use brickstead_common::protocol::works::{PART, Task, Work};
use brickstead_common::rules::{Crashes, Mode, Rules, Storms};
use brickstead_common::shape::Colour;
use brickstead_common::times::Steps;
use brickstead_common::weather::Forced;

use super::*;

/// As they come on the anarchy server.
fn rules() -> Rules {
    Rules {
        breaking: true,
        crashes: Crashes::Everything,
        storms: Storms::Damage,
        ..Rules::new(Mode::Creative)
    }
}

/// A world with threads of its own as a server has, and `n` players round
/// `at` who have all there is to be sent.
fn world(seed: u64, saves: Option<Box<dyn Saves>>, n: usize) -> (Server, Vec<ClientEnd>) {
    let mut server = Server::new(seed, saves);
    server.set_rules(rules());
    server.work_ahead();
    let ends: Vec<ClientEnd> = (0..n).map(|k| comes(&mut server, k)).collect();
    settle_down(&mut server, &ends);
    (server, ends)
}

/// Player `k` joins, in their place in a square round the start.
fn comes(server: &mut Server, k: usize) -> ClientEnd {
    let (x, z) = ((k % 8) as i64 * 100 - 400, (k / 8) as i64 * 100 - 400);
    let y = server.wg.surface_height(x, z) + 300;
    let mut id = [7; 16];
    id[..8].copy_from_slice(&(k as u64).to_le_bytes());
    join_as(server, I64Vec3::new(x, y, z).as_dvec3(), id)
}

/// Tick, no faster than a server does, until nobody's sent any more land.
pub(super) fn settle_down(server: &mut Server, ends: &[ClientEnd]) {
    for _ in 0..3000 {
        server.tick();
        ends.iter().for_each(|e| drop(drain(e)));
        std::thread::sleep(Duration::from_millis(5));
        if server.clients.iter().all(|c| c.pending.is_empty()) && server.ticks > 300 {
            break;
        }
    }
    server.times = Steps::new(true, Duration::MAX);
}

/// How long this thread has been running on a processor: what it does itself,
/// whoever else keeps the machine busy. (To a millisecond or so.)
pub fn worked() -> Duration {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    let ns = stat.split(' ').next().and_then(|n| n.parse().ok());
    Duration::from_nanos(ns.unwrap_or(0))
}

/// Run for `n` ticks and say how long they took, and of the longest what in
/// it did.
pub(super) fn run(what: &str, server: &mut Server, ends: &[ClientEnd], n: u32) {
    run_with(what, server, ends, n, |_, _| ());
}

/// The same, with something done before each tick.
fn run_with(
    what: &str,
    server: &mut Server,
    ends: &[ClientEnd],
    n: u32,
    mut before: impl FnMut(&Server, u32),
) {
    let mut sent = 0;
    let mut ticks = Vec::new();
    for k in 0..n {
        before(server, k);
        let (since, busy) = (Instant::now(), worked());
        server.tick();
        let (took, busy) = (since.elapsed(), worked() - busy);
        ticks.push((took, busy, k, server.times.sum_up()));
        sent += ends.iter().map(|e| drain(e).len()).sum::<usize>();
        std::thread::sleep(Duration::from_millis(33).saturating_sub(took));
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let mut own: Vec<Duration> = ticks.iter().map(|t| t.1).collect();
    own.sort();
    ticks.sort_by_key(|t| std::cmp::Reverse(t.0));
    let long = (ticks.iter()).filter(|t| t.0 > Duration::from_millis(33));
    println!(
        "{what}: {sent} messages; of {n} ticks, {} over 33 ms; median {:.1}, longest {:.1}, \
         of the thread's own {:.1}",
        long.count(),
        ms(ticks[ticks.len() / 2].0),
        ms(ticks[0].0),
        ms(own[own.len() - 1]),
    );
    for (took, busy, k, steps) in ticks.iter().take(3) {
        let steps = steps.split("longest: ").last().unwrap_or_default();
        // (Mean and longest are the same, of one.)
        let steps: Vec<&str> = (steps.split(", "))
            .filter(|s| (s.rsplit('/').next()).is_some_and(|t| !t.starts_with("0.0")))
            .map(|s| s.split('/').next().unwrap_or_default())
            .collect();
        println!(
            "  tick {k}: {:.1} ({:.1} own): {}",
            ms(*took),
            ms(*busy),
            steps.join(", ")
        );
    }
}

/// Put `name` at `at` as built (or natural, to hold up what's on it).
fn lay(server: &mut Server, name: &str, colour: Colour, at: I64Vec3, natural: bool) -> Brick {
    let mut b = piece(
        &ShapeRegistry::builtin(),
        name,
        colour,
        Orientation::IDENTITY,
        at,
    );
    if natural {
        b.flags = BrickFlags::NATURAL;
    }
    let reach = server.reach(&b);
    server.load_around(reach);
    server.flatten(&b);
    // (Not where something's in the way, a tree perhaps.)
    if let Ok(r) = server.world.place(&server.reg, b) {
        server.touched(r.section);
    }
    b
}

/// A building of about `n` bricks at `at`, `wide` by `wide` rooms to a
/// storey, all on one post, which it returns.
pub(super) fn on_a_post(server: &mut Server, at: I64Vec3, n: usize, wide: i64) -> Brick {
    lay(server, "plate_8x8", c::DARK_GREY, at, true);
    let post = lay(
        server,
        "brick_2x2",
        c::RED,
        at + I64Vec3::new(30, 4, 30),
        false,
    );
    let storeys = n as i64 / (9 * wide * wide) + 1;
    for storey in 0..=storeys {
        let up = 16 + 16 * storey;
        // Each floor half a plate on from the last, one way or the other, so
        // all hangs together.
        let on = 40 * I64Vec3::new(storey % 2, 0, storey / 2 % 2);
        for k in 0..wide * wide {
            let at = at + I64Vec3::new(80 * (k % wide), up, 80 * (k / wide));
            let at = at + on;
            lay(server, "plate_8x8", c::WHITE, at, false);
            for j in 0..8 {
                let at = at + I64Vec3::new(20 * (j % 4), 4, 40 * (j / 4));
                lay(server, "brick_2x4", c::RED, at, false);
            }
        }
    }
    post
}

#[test]
#[ignore = "a measurement"]
fn a_big_building_falls() {
    for (n, wide) in [(200, 2), (1000, 1), (1000, 4), (2500, 5), (3500, 6)] {
        let (mut server, ends) = world(1, None, 40);
        let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 200;
        let post = on_a_post(&mut server, I64Vec3::new(0, up, 0), n, wide);
        run("before", &mut server, &ends, 60);
        let op = EditOp::Remove(WireBrick::new(&post));
        ends[0].send(ClientMsg::Edit(1, op)).unwrap();
        run(
            &format!("{n} bricks, {wide} wide, come loose"),
            &mut server,
            &ends,
            1,
        );
        run("they fall", &mut server, &ends, 60);
        let most = server.constructs.iter().map(|c| c.bricks.len()).max();
        println!("{} constructs, of up to {most:?}", server.constructs.len());
        run("and lie there", &mut server, &ends, 240);
        println!("{} constructs", server.constructs.len());
    }
}

/// Buildings in rows, all of whose posts go at once.
#[test]
#[ignore = "a measurement"]
fn many_buildings_fall() {
    for (many, n, apart) in [(12, 300, 300), (40, 90, 200)] {
        let (mut server, ends) = world(1, None, 40);
        let posts: Vec<Brick> = (0..many)
            .map(|k| {
                let (x, z) = ((k % 6) * apart - 600, (k / 6) * apart - 450);
                let up = server.wg.surface_height(x, z).div_euclid(4) * 4 + 100;
                on_a_post(&mut server, I64Vec3::new(x, up, z), n, 2)
            })
            .collect();
        run("before", &mut server, &ends, 60);
        for (k, post) in posts.iter().enumerate() {
            let op = EditOp::Remove(WireBrick::new(post));
            ends[k].send(ClientMsg::Edit(1, op)).unwrap();
        }
        let what = format!("{many} of {n} bricks come loose");
        run(&what, &mut server, &ends, 1);
        run("they fall", &mut server, &ends, 60);
        println!("{} constructs", server.constructs.len());
        run("and lie there", &mut server, &ends, 240);
        println!("{} constructs", server.constructs.len());
    }
}

/// A slab of 2000 bricks lying about is set down.
#[test]
#[ignore = "a measurement"]
fn something_big_is_set_down() {
    let (mut server, ends) = world(1, None, 40);
    let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 400;
    let bricks = (0..2000)
        .map(|k| {
            let (x, y, z) = (k % 20, k / 400, k / 20 % 20);
            let at = I64Vec3::new(20 * x + y % 2 * 10, up + 12 * y, 20 * z);
            let reg = &server.physics.reg;
            piece(reg, "brick_2x2", c::RED, Orientation::IDENTITY, at)
        })
        .collect();
    server.add_construct(bricks, Vec::new(), HashMap::new(), None);
    server.tick();
    server.times.sum_up();
    let since = Instant::now();
    assert!(server.land(0));
    println!("set down in {:.1?}", since.elapsed());
    run("2000 bricks set down", &mut server, &ends, 60);
}

/// 144 huts whose roofs aren't held by much.
fn town(server: &mut Server) {
    for k in 0..144 {
        let (x, z) = ((k % 12) * 130 - 780, (k / 12) * 130 - 780);
        let up = server.wg.surface_height(x, z).div_euclid(4) * 4 + 60;
        let at = |dx, dy, dz| I64Vec3::new(x + dx, up + dy, z + dz);
        lay(server, "plate_8x8", c::DARK_GREY, at(0, 0, 0), true);
        for storey in 0..4 {
            for (dx, dz) in [(0, 0), (60, 0), (0, 40), (60, 40)] {
                let at = at(dx, 4 + 12 * storey, dz);
                lay(server, "brick_2x4", c::RED, at, false);
            }
        }
        lay(server, "plate_8x8", c::WHITE, at(0, 52, 0), false);
        lay(server, "brick_1x1", c::WHITE, at(0, 56, 0), false);
        lay(server, "plate_4x4", c::BLUE, at(0, 68, 0), false);
    }
}

#[test]
#[ignore = "a measurement"]
fn storms_tear_at_a_town() {
    for kind in [Weather::Tornado, Weather::Hurricane] {
        let (mut server, ends) = world(1, None, 40);
        town(&mut server);
        run("a quiet town", &mut server, &ends, 90);
        let mut forced = Forced::from(kind);
        forced.since = server.weather_secs() - 100.0;
        if kind == Weather::Tornado {
            use brickstead_worldgen::weather::whirl::twisters;
            let there = twisters(1, 0.0, 0.0, server.weather_secs() + 15.0, Some(forced));
            (forced.x, forced.z) = (-there[0].x, -there[0].z);
        }
        server.forced = Some((forced, u64::MAX));
        for _ in 0..4 {
            run(&format!("{kind:?}"), &mut server, &ends, 300);
            println!("{} constructs", server.constructs.len());
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn many_join_at_once() {
    let (mut server, mut ends) = world(1, None, 1);
    town(&mut server);
    // With things lying about.
    let up = server.wg.surface_height(0, 0) + 1500;
    for k in 0..300 {
        let at = I64Vec3::new((k % 20) * 100 - 1000, up, (k / 20) * 100 - 800);
        let b = piece(
            &server.physics.reg.clone(),
            "brick_2x4",
            c::RED,
            Orientation::IDENTITY,
            at,
        );
        server.add_construct(vec![b; 1], Vec::new(), HashMap::new(), None);
    }
    run("one player", &mut server, &ends, 300);
    ends.extend((1..60).map(|k| comes(&mut server, k)));
    run("59 more join", &mut server, &ends, 1);
    run("and are sent the land", &mut server, &ends, 150);
}

#[test]
#[ignore = "a measurement"]
fn much_has_been_built() {
    let (dir, _) = temp_saves("much-built");
    std::fs::create_dir_all(&dir).unwrap();
    let saves = Box::new(crate::behind::Behind::open(&dir).unwrap());
    let (mut server, ends) = world(1, Some(saves), 40);
    run("nothing built", &mut server, &ends, 300);
    // Sections up in the air, far and wide, a brick in each.
    for far in 1..=4 {
        for k in 0..5000i64 {
            let at = I64Vec3::new(k % 100, 20 + far, k / 100 + 100) * SECTION_SIZE as i64;
            let pos = SectionPos::containing(at);
            server.loaded.insert(pos);
            put_at(&mut server, at);
        }
        run("5000 sections more changed", &mut server, &ends, 160);
        run("later", &mut server, &ends, 300);
    }
    // All go somewhere they haven't been.
    for (k, e) in ends.iter().enumerate() {
        let at = DVec3::new(20_000.0 + 3000.0 * k as f64, 3000.0, -20_000.0);
        e.send(ClientMsg::Position(at)).unwrap();
    }
    run("everyone goes elsewhere", &mut server, &ends, 300);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Walls and bits of them lie close together, `n` in all, and one player of
/// 40 comes back to them from far off: at once, then flying.
#[test]
#[ignore = "a measurement"]
fn someone_comes_near_many_loose_things() {
    const HERE: i64 = 100_000;
    for n in [0i64, 100, 400, 1200] {
        let (mut server, ends) = world(1, None, 40);
        // (Bits broken off would keep the others from being put away.)
        server.set_rules(Rules {
            breaking: false,
            ..Rules::new(Mode::Creative)
        });
        let go = |server: &Server, off: f64| {
            let y = server.wg.surface_height(HERE, 0) as f64 + 600.0;
            let at = DVec3::new(HERE as f64 + off, y, 0.0);
            ends[0].send(ClientMsg::Position(at)).unwrap();
        };
        go(&server, 0.0);
        settle_down(&mut server, &ends);
        for k in 0..n {
            let (x, z) = (HERE + (k % 20) * 150 - 1500, (k / 20) * 100 - 1500);
            let bricks = [2, 6, 12, 40][k as usize % 4];
            super::months::wreck(&mut server, (x, z), bricks);
        }
        run("they come to rest", &mut server, &ends, 900);
        // (Units a second.)
        for speed in [f64::INFINITY, 2000.0] {
            go(&server, 100_000.0);
            run("nobody there", &mut server, &ends, 900);
            assert_eq!(server.constructs.len(), 0, "all are away");
            let what = format!("somebody comes to {n} things, at {speed}");
            let far = if speed.is_finite() { 30_000.0 } else { 0.0 };
            run_with(&what, &mut server, &ends, 540, |server, k| {
                let gone = f64::from(k) / f64::from(TICK_HZ);
                let off = if far > 0.0 { far - speed * gone } else { 0.0 };
                go(server, off.max(0.0));
            });
            assert_eq!(server.constructs.len(), n as usize);
        }
    }
}

/// Blocks of pieces are laid, painted and taken down again, by one of 40
/// players and by ten of them at once.
#[test]
#[ignore = "a measurement"]
fn much_is_built_at_once() {
    let sizes = [("brick_1x1", 10, 10), ("brick_2x4", 20, 40)];
    for (name, w, d) in sizes {
        for (who, n) in [(1, 20_000), (10, 5000)] {
            let (mut server, ends) = world(1, None, 40);
            let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 400;
            let jobs: Vec<Vec<WireBrick>> = (0..who)
                .map(|k| {
                    let at = I64Vec3::new(k % 5 * 340 - 800, up, k / 5 * 340);
                    for q in 0..16 {
                        let at = at + I64Vec3::new(q % 4 * 80, 0, q / 4 * 80);
                        lay(&mut server, "plate_8x8", c::DARK_GREY, at, true);
                    }
                    block(&server.reg, name, (w, d), at + I64Vec3::Y * 4, n)
                })
                .collect();
            run("before", &mut server, &ends, 60);
            for (job, task) in [(1, Task::Lay), (2, Task::Paint), (3, Task::Take)] {
                for (end, bricks) in ends.iter().zip(&jobs) {
                    say(end, job, task, bricks);
                }
                let what = format!("{who} x {n} {name}, {task:?}");
                run(&format!("{what}: said"), &mut server, &ends, 1);
                while server.clients.iter().any(|c| !c.works_are_none()) {
                    run(&what, &mut server, &ends, 300);
                }
                run("  after", &mut server, &ends, 30);
            }
        }
    }
}

/// As many cables as a plan may have, by one of 40 players and by five of them
/// at once; and taken down again. (Those too long or with a plug in the way,
/// half of them, are left out.)
#[test]
#[ignore = "a measurement"]
fn as_many_cables_as_a_plan_has_are_strung() {
    /// Two rows of plugs face each other, and all of one are tied to all of the
    /// other.
    /// (A section keeps 512 cables, so there are sixteen such pairs.)
    const LONG: i64 = 24;
    for who in [1i64, 5] {
        let (mut server, ends) = world(1, None, 40);
        let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 400;
        let mut jobs = Vec::new();
        for k in 0..who {
            let mut bank = |pair: i64, side: i64| -> Vec<Brick> {
                let size = SECTION_SIZE as i64;
                let up = up.div_euclid(size) + 1 + k;
                let at = I64Vec3::new(pair % 4 - 2, up, pair / 4 - 2) * size;
                let at = at + I64Vec3::new(80, 100, 300);
                (0..LONG)
                    .map(|x| {
                        let at = at + I64Vec3::new(x * 20, 0, side * 200);
                        lay(&mut server, "brick_1x1", c::DARK_GREY, at, true);
                        let (up, at) = (Orientation::IDENTITY, at + I64Vec3::Y * 12);
                        piece(&server.reg, "wire_connector", c::METAL, up, at)
                    })
                    .collect()
            };
            let banks: Vec<_> = (0..16).map(|n| (bank(n, -1), bank(n, 1))).collect();
            let exit = |b: &Brick, to: Dir| {
                let all = cable::all_exits(&server.reg, b);
                all.into_iter().find(|e| e.1 == to).unwrap()
            };
            let mut cables: Vec<Cable> = Vec::new();
            for (near, far) in &banks {
                let all = near.iter().flat_map(|a| far.iter().map(move |b| (a, b)));
                cables.extend(all.take(MAX_CABLES / 16).map(|(a, b)| {
                    let (a, b) = (exit(a, Dir::PosZ), exit(b, Dir::NegZ));
                    Cable::new(a, b, cable::CableKind::Wire, c::RED)
                }));
            }
            let bricks: Vec<_> = (banks.iter())
                .flat_map(|(near, far)| near.iter().chain(far))
                .map(WireBrick::new)
                .collect();
            assert_eq!(cables.len(), MAX_CABLES);
            jobs.push((bricks, cables));
        }
        let size = |cables: &[Cable]| {
            let cables = cables.to_vec();
            bitcode::encode(&ClientMsg::Work(Work::Cables { job: 1, cables })).len()
        };
        let all = &jobs[0].1;
        println!(
            "{} B said at once, {} B a part",
            size(all),
            size(&all[..PART])
        );
        run("before", &mut server, &ends, 60);
        for (end, (bricks, cables)) in ends.iter().zip(&jobs) {
            let work = |w| end.send(ClientMsg::Work(w)).unwrap();
            work(Work::Begin {
                job: 1,
                task: Task::Lay,
                bricks: bricks.len() as u32,
            });
            for part in cables.chunks(PART) {
                let cables = part.to_vec();
                work(Work::Cables { job: 1, cables });
            }
            for part in bricks.chunks(PART) {
                let bricks = part.to_vec();
                work(Work::More { job: 1, bricks });
            }
        }
        for what in ["strung", "taken down"] {
            let what = format!("{who} x {MAX_CABLES} cables, {what}");
            run(&format!("{what}: said"), &mut server, &ends, 1);
            for _ in 0..20 {
                if server.clients.iter().all(|c| c.works_are_none()) {
                    break;
                }
                run(&what, &mut server, &ends, 300);
            }
            assert!(server.clients.iter().all(|c| c.works_are_none()), "stuck");
            let there: usize = server.world.sections().map(|(_, s)| s.cables().len()).sum();
            println!("{there} there");
            for end in ends.iter().take(who as usize) {
                end.send(ClientMsg::Work(Work::Undo { job: 1 })).unwrap();
            }
        }
    }
}

/// The biggest thing there may be is set down loose, by one and by ten.
#[test]
#[ignore = "a measurement"]
fn the_biggest_things_are_set_down_loose() {
    for who in [1usize, 10] {
        let (mut server, ends) = world(1, None, 40);
        let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 400;
        run("before", &mut server, &ends, 60);
        for (k, end) in ends.iter().enumerate().take(who) {
            let k = k as i64;
            let at = I64Vec3::new(k % 5 * 340 - 800, up, k / 5 * 340);
            // (Bonded, or it's so many columns.)
            let mut bricks = block(&server.reg, "brick_2x4", (20, 40), at, 2048);
            for b in &mut bricks {
                let layer = (b.pos[1] - at.y) / 12;
                b.pos[0] += layer % 2 * 10;
                b.pos[2] += layer % 2 * 10;
            }
            say(end, 1, Task::Loose, &bricks);
        }
        let what = format!("{who} x 2048, loose");
        for _ in 0..20 {
            run(&what, &mut server, &ends, 30);
        }
        assert!(server.clients.iter().all(|c| c.works_are_none()), "stuck");
        println!("{} there", server.constructs.len());
        run("  after", &mut server, &ends, 60);
        // What the longest tick is made of.
        let bricks = server.constructs[0].bricks.clone();
        let wire: Vec<WireBrick> = bricks.iter().map(WireBrick::new).collect();
        let craft = Craft {
            bricks: wire,
            cables: Vec::new(),
        };
        let mut from = Instant::now();
        let mut took = |what: &str| {
            println!("  {what}: {:.1} ms", from.elapsed().as_secs_f64() * 1000.0);
            from = Instant::now();
        };
        assert!(craft.sound(&server.reg).is_some());
        took("is it one thing");
        brickstead_common::plan::Bill::of(&server.reg, &craft.bricks);
        took("what it takes");
        server.clear_over(&bricks);
        took("is there room");
        server.set_loose(&bricks, &[], I64Vec3::Y * 2000, 0.0);
        took("there");
    }
}

/// `n` pieces of `name`, so `wide` and `deep`, packed on a square of 32
/// studs from `at` up.
fn block(
    reg: &ShapeRegistry,
    name: &str,
    (wide, deep): (i64, i64),
    at: I64Vec3,
    n: i64,
) -> Vec<WireBrick> {
    let (row, rows) = (320 / wide, 320 / deep);
    (0..n)
        .map(|k| {
            let (x, z, y) = (k % row, k / row % rows, k / (row * rows));
            let at = at + I64Vec3::new(x * wide, 12 * y, z * deep);
            WireBrick::new(&piece(reg, name, c::RED, Orientation::IDENTITY, at))
        })
        .collect()
}

/// Ask for a job as a client does, blue if it's painting.
fn say(end: &ClientEnd, job: u32, task: Task, bricks: &[WireBrick]) {
    let send = |w| end.send(ClientMsg::Work(w)).unwrap();
    send(Work::Begin {
        job,
        task,
        bricks: bricks.len() as u32,
    });
    for part in bricks.chunks(PART) {
        let mut bricks = part.to_vec();
        if task == Task::Paint {
            bricks.iter_mut().for_each(|b| b.colour = c::BLUE.0);
        }
        send(Work::More { job, bricks });
    }
}
