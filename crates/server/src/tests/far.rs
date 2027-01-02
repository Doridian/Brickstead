//! What's changed is told to whoever could see it from afar.

use brickstead_common::far::{LEVELS, Shown, level_at};
use brickstead_common::times::Steps;

use super::*;

const SIZE: f64 = SECTION_SIZE as f64;

/// A world without `ahead`, whose sections are looked at in the tick.
fn world(saves: Option<Box<dyn Saves>>) -> Server {
    let mut server = Server::new(1, saves);
    server.far.on = true;
    server
}

/// What `end` hears of sections from afar in some ticks.
fn heard(server: &mut Server, end: &ClientEnd, ticks: usize) -> HashMap<SectionPos, Option<Shown>> {
    let mut out = HashMap::new();
    for _ in 0..ticks {
        server.tick();
        for msg in drain(end) {
            if let ServerMsg::Far { section, shown } = msg {
                let shown = shown.map(|s| Shown::unpack(&s).expect("whole"));
                out.insert(section, shown);
            }
        }
    }
    out
}

/// So many columns from the spawn, high up.
fn off(server: &Server, columns: f64) -> DVec3 {
    server.spawn() + DVec3::new(columns * SIZE, 600.0, 0.0)
}

fn join_off(server: &mut Server, columns: f64) -> ClientEnd {
    let at = off(server, columns);
    join(server, at)
}

fn red(server: &Server, shape: &str, pos: I64Vec3) -> Brick {
    Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: server.reg.by_name(shape).expect("known"),
            colour: brickstead_common::colour::RED,
        },
        pos,
        orient: Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    }
}

fn put_up(server: &mut Server) -> (Brick, SectionPos) {
    let top = ground_top(server);
    let brick = red(server, "brick_2x4", I64Vec3::new(0, top + 48, 0));
    let r = server.world.place(&server.reg, brick).expect("room for it");
    server.touched(r.section);
    (brick, r.section)
}

fn is_red(shown: &Shown, pos: SectionPos, at: I64Vec3) -> bool {
    let cube = 10 << (shown.grid.level() - 1);
    let c = ((at - pos.origin()) / cube).as_usizevec3();
    shown.grid.get(c.x, c.y, c.z) == Some(brickstead_common::colour::RED)
}

#[test]
fn whats_built_is_told_to_those_far_off_as_finely_as_they_draw_it() {
    let mut server = world(None);
    let near = join_off(&mut server, 9.0);
    let far = join_off(&mut server, 100.0);
    let out = join_off(&mut server, 400.0);
    for end in [&near, &far, &out] {
        assert!(heard(&mut server, end, 30).is_empty());
    }
    let (brick, section) = put_up(&mut server);
    let mut all = [HashMap::new(), HashMap::new(), HashMap::new()];
    for _ in 0..60 {
        for (all, end) in all.iter_mut().zip([&near, &far, &out]) {
            all.extend(heard(&mut server, end, 1));
        }
    }
    let [near, far, out] = all;
    assert!(out.is_empty(), "nobody that far off draws it");
    let shown = near[&section].as_ref().expect("changed");
    assert_eq!(shown.grid.level(), level_at(9.0 - 8.0));
    assert!(is_red(shown, section, brick.pos + 5));
    let shown = far[&section].as_ref().expect("changed");
    assert!(shown.grid.level() > 3);
}

#[test]
fn coming_nearer_its_told_more_finely_and_going_away_its_forgotten() {
    let mut server = world(None);
    let (_, section) = put_up(&mut server);
    let end = join_off(&mut server, 200.0);
    let level = |all: &HashMap<SectionPos, Option<Shown>>| {
        all[&section].as_ref().expect("changed").grid.level()
    };
    assert_eq!(level(&heard(&mut server, &end, 90)), LEVELS);
    // (A server lets nobody go that far at once, so they come anew.)
    server.clients[0].pos = Some(off(&server, 3.0));
    assert_eq!(level(&heard(&mut server, &end, 60)), 1);
    server.clients[0].pos = Some(off(&server, 500.0));
    let mut forgot = false;
    for _ in 0..30 {
        server.tick();
        forgot |= drain(&end)
            .iter()
            .any(|m| matches!(m, ServerMsg::ForgetFar { .. }));
    }
    assert!(forgot);
}

#[test]
fn whats_saved_is_found_again_from_afar() {
    let (dir, saves) = temp_saves("far");
    let mut server = world(Some(saves()));
    let (brick, section) = put_up(&mut server);
    drop(server);
    let mut server = world(Some(saves()));
    let end = join_off(&mut server, 12.0);
    let all = heard(&mut server, &end, 120);
    let shown = all[&section].as_ref().expect("changed");
    assert!(is_red(shown, section, brick.pos + 5));
    assert!(!server.loaded.contains(&section), "nobody's near it");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn whats_taken_away_again_is_told_too() {
    let mut server = world(None);
    let end = join_off(&mut server, 9.0);
    let (brick, section) = put_up(&mut server);
    heard(&mut server, &end, 60);
    let r = server.world.find(&server.reg, brick.key()).expect("there");
    server.world.remove(&server.reg, r);
    server.touched(section);
    let all = heard(&mut server, &end, 120);
    let shown = all[&section].as_ref().expect("still kept track of");
    assert!(!is_red(shown, section, brick.pos + 5));
}

#[test]
fn whats_built_across_a_border_shows_on_both_sides_of_it() {
    let mut server = world(None);
    let end = join_off(&mut server, 9.0);
    let top = ground_top(&mut server);
    // Eight studs long, half of it over the border.
    let pos = I64Vec3::new(SECTION_SIZE as i64 - 40, top + 120, 0);
    let long = red(&server, "brick_2x8", pos);
    let lies = |o: &Orientation| {
        let shape = server.reg.get(long.kind.shape).expect("known");
        shape.placed_bounds(*o).max.x == 80
    };
    let orient = Orientation::all().find(lies).expect("along x");
    let brick = Brick { orient, ..long };
    let r = server.world.place(&server.reg, brick).expect("room for it");
    server.touched(r.section);
    let all = heard(&mut server, &end, 120);
    let over = SectionPos(r.section.0 + IVec3::X);
    let shown = all[&over].as_ref().expect("reached into");
    assert!(is_red(
        shown,
        over,
        over.origin().with_y(brick.pos.y + 5) + I64Vec3::new(5, 0, 5)
    ));
}

/// A lamp nobody has touched, whose power comes from the next section.
#[test]
fn a_lamp_that_players_cut_off_is_dark_from_afar() {
    use brickstead_common::colour as c;
    let mut server = world(None);
    let end = join(&mut server, DVec3::new(9.0 * SIZE, 3000.0, 0.0));
    let border = SECTION_SIZE as i64;
    put(&mut server, "plate_4x8", c::COPPER, [border - 40, 0, 0]);
    put(&mut server, "plate_4x8", c::COPPER, [border, 0, 0]);
    let battery = put(&mut server, "battery_1x1", c::BLACK, [border - 20, 4, 0]);
    let lamp = put(&mut server, "brick_1x1", c::LAMP, [border + 20, 4, 0]);
    let [ours, theirs] = [battery.pos, lamp.pos].map(SectionPos::containing);
    assert_ne!(ours, theirs);
    heard(&mut server, &end, 90);
    assert!(server.grid.lit_lamps().contains(&lamp.pos));
    // (As if it were the seed's.)
    server.modified.remove(&theirs);
    server.far.lose(theirs);
    let r = server
        .world
        .find(&server.reg, battery.key())
        .expect("there");
    server.world.remove(&server.reg, r);
    server.touched(ours);
    let all = heard(&mut server, &end, 120);
    let shown = all[&theirs].as_ref().expect("not as the seed has it");
    assert!(shown.lights.is_empty(), "it's out");
}

/// What it takes to tell somebody of a town (`town_world`) as they come
/// within sight of it. Run with `BRICKSTEAD_SAVES=DIR cargo test --release
/// -p brickstead-server -- --ignored --nocapture a_town_from_afar_costs`.
#[test]
#[ignore]
fn a_town_from_afar_costs() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let saves = RegionStore::new(FsBackend::new(root.join("seed-2")).unwrap());
    let mut server = Server::new(2, Some(Box::new(saves)));
    server.work_ahead();
    for columns in [200.0, 100.0, 40.0, 10.0] {
        let at = off(&server, columns);
        let end = join(&mut server, at);
        let (mut bytes, mut sections, mut worst) = (0, 0, 0.0f64);
        let (mut last, mut sum) = (0, 0.0);
        let start = std::time::Instant::now();
        for tick in 0..900 {
            let since = std::time::Instant::now();
            server.show_far();
            let took = since.elapsed().as_secs_f64() * 1000.0;
            (worst, sum) = (worst.max(took), sum + took);
            server.tick();
            for msg in drain(&end) {
                if let ServerMsg::Far { shown, .. } = msg {
                    bytes += shown.map_or(0, |s| s.len());
                    sections += 1;
                    last = tick;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        println!(
            "from {columns} columns: {sections} sections, {} kB, the last after {last} ticks; \
             {:.3} ms a tick, {worst:.2} at most ({:.0} s)",
            bytes / 1000,
            sum / 900.0,
            start.elapsed().as_secs_f64(),
        );
        server.clients.clear();
    }
}

/// What looking at a town's sections from afar takes one thread, and what of
/// that is making the coarser levels from the finest. Run as the next.
#[test]
#[ignore = "a measurement"]
fn a_towns_sections_cost() {
    use crate::far::cubes::{One, Store, Task, look};
    use crate::ground::Given;
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let mut town = RegionStore::new(FsBackend::new(root.join("seed-2")).unwrap());
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(2, &reg);
    let mut task = Task::default();
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        for pos in town.saved_in(x, z).unwrap() {
            let blob = town.load(pos).unwrap().expect("saved");
            task.given.insert(pos, Given::Saved(blob));
            let (opened, lit) = (true, None);
            task.todo.push(One { pos, opened, lit });
        }
    }
    let store = Store::default();
    let n = task.todo.len() as f64;
    let ms = |since: std::time::Instant| since.elapsed().as_secs_f64() * 1000.0 / n;
    let start = std::time::Instant::now();
    look(&wg, &reg, &store, task.clone());
    println!("{n} sections, each {:.2} ms the first time", ms(start));
    let start = std::time::Instant::now();
    let found = look(&wg, &reg, &store, task);
    println!(
        "  {:.2} ms again, with the land beside them made",
        ms(start)
    );
    let finest = |f: &crate::far::cubes::Found| {
        let levels = f.levels.as_ref().expect("opened");
        Shown::unpack(&levels[0]).expect("whole")
    };
    let finest: Vec<Shown> = found.iter().map(finest).collect();
    let start = std::time::Instant::now();
    let coarser = |s: &Shown| (1..LEVELS).fold(s.clone(), |s, _| s.halved());
    let all: Vec<Shown> = finest.iter().map(coarser).collect();
    println!("  {:.3} ms of it the coarser levels", ms(start));
    let start = std::time::Instant::now();
    std::hint::black_box((all, finest.iter().map(Shown::pack).collect::<Vec<_>>()));
    println!("  {:.3} ms of it packing the finest", ms(start));
}

/// How long a server that's just been started takes to work out how a world
/// with a great deal built looks from afar: `town_world`'s town many times
/// over. Run with `BRICKSTEAD_SAVES=DIR cargo test --release -p
/// brickstead-server -- --ignored --nocapture a_land_full_of_towns_costs`.
/// (What's on the windmills isn't copied, and is tried to start again and
/// again: "machines" says nothing here.)
#[test]
#[ignore = "a measurement"]
fn a_land_full_of_towns_costs() {
    for across in [1, 3, 6] {
        land_of_towns(across);
    }
}

/// So many towns along each side.
fn land_of_towns(across: i32) {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let open = |dir: &std::path::Path| RegionStore::new(FsBackend::new(dir).unwrap());
    let mut town = open(&root.join("seed-2"));
    let mut all = Vec::new();
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        for pos in town.saved_in(x, z).unwrap() {
            all.push((pos, town.load(pos).unwrap().expect("saved")));
        }
    }
    let of = |k: fn(&SectionPos) -> i32| all.iter().map(move |(p, _)| k(p));
    let wide = 2 + of(|p| p.0.x).max().unwrap() - of(|p| p.0.x).min().unwrap();
    let (dir, _) = temp_saves("land-of-towns");
    std::fs::create_dir_all(&dir).unwrap();
    let mut land = open(&dir);
    for k in 0..across * across {
        let by = IVec3::new(k % across - across / 2, 0, k / across - across / 2) * wide;
        let moved = all
            .iter()
            .map(|(p, b)| (SectionPos(p.0 + by), b.clone(), 1));
        Saves::save(&mut land, &moved.collect::<Vec<_>>()).unwrap();
    }
    let mut server = Server::new(2, Some(Box::new(land)));
    server.work_ahead();
    server.times = Steps::new(true, std::time::Duration::MAX);
    let at = off(&server, 0.0);
    let end = join(&mut server, at);
    let start = std::time::Instant::now();
    let (mut bytes, mut times, mut idle) = (0, Vec::new(), 0);
    while idle < 30 && start.elapsed().as_secs() < 60 {
        let since = std::time::Instant::now();
        server.show_far();
        times.push(since.elapsed().as_secs_f64() * 1000.0);
        server.tick();
        for msg in drain(&end) {
            if let ServerMsg::Far { shown, .. } = msg {
                bytes += shown.map_or(0, |s| s.len());
            }
        }
        let (known, left) = server.far.so_far();
        idle = if known > 0 && left == 0 { idle + 1 } else { 0 };
        std::thread::sleep(std::time::Duration::from_millis(33).saturating_sub(since.elapsed()));
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{} towns: {} sections saved, {} looked at in {:.1?}; {} kB told; ms a tick: {:.3}, 99% {:.2}, longest {:.2}",
        across * across,
        all.len() * (across * across) as usize,
        server.far.so_far().0,
        start.elapsed(),
        bytes / 1000,
        times.iter().sum::<f64>() / times.len() as f64,
        times[times.len() * 99 / 100],
        times[times.len() - 1],
    );
    println!("  meanwhile {}", server.times.sum_up());
    for _ in 0..600 {
        let since = std::time::Instant::now();
        server.tick();
        drain(&end);
        std::thread::sleep(std::time::Duration::from_millis(33).saturating_sub(since.elapsed()));
    }
    println!("  from then on {}", server.times.sum_up());
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
