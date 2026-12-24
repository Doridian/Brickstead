//! What piles up on a server that runs for months: measurements, run by
//! hand, in a release build:
//!
//! cargo test --release -p superbrick-server --lib -- --ignored
//! --nocapture --test-threads 1 months

use std::path::Path;
use std::time::{Duration, Instant};

use superbrick_common::colour as c;
use superbrick_common::rules::{Crashes, Death, Mode, Rules, Storms};
use superbrick_common::survival::bag::Bag;
use superbrick_common::weather::Forced;

use super::*;
use crate::behind::Behind;
use crate::saving::Stored;

/// Past this much memory a run stops: the machine's shared.
const MOST_MEMORY: u64 = 8 << 30;

fn redzone() -> Rules {
    Rules {
        crashes: Crashes::Everything,
        storms: Storms::Damage,
        death: Death::Drop,
        fighting: true,
        ..Rules::new(Mode::Survival)
    }
}

fn open(dir: &Path) -> Server {
    let mut server = Server::new(1, Some(Box::new(Behind::open(dir).unwrap())));
    server.set_rules(redzone());
    server.work_ahead();
    server
}

fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = status.split(' ').nth(1).and_then(|n| n.parse::<u64>().ok());
    let bytes = pages.unwrap_or(0) * 4096;
    assert!(bytes < MOST_MEMORY, "{bytes} bytes of memory: stopped");
    bytes
}

fn size(dir: &Path) -> u64 {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .map(|f| {
            let is_dir = f.file_type().is_ok_and(|t| t.is_dir());
            let own = f.metadata().map_or(0, |m| m.len());
            if is_dir { size(&f.path()) } else { own }
        })
        .sum()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// The median and the longest of `n` ticks that save nothing, then how long
/// saving takes of a tick once what's near has moved.
fn paces(server: &mut Server, ends: &[ClientEnd], n: usize) -> (f64, f64, f64) {
    let mut took = Vec::new();
    while took.len() < n {
        let saves = (server.ticks + 1).is_multiple_of(SAVE_INTERVAL);
        let since = Instant::now();
        server.tick();
        if !saves {
            took.push(since.elapsed());
        }
        ends.iter().for_each(|e| drop(drain(e)));
    }
    took.sort();
    server.constructs_unsaved = true;
    server.seen_unsaved = true;
    server.lives.unsaved = true;
    let since = Instant::now();
    server.save();
    (ms(took[n / 2]), ms(took[n - 1]), ms(since.elapsed()))
}

/// Player `k` comes back to where they were, `off` from the middle.
fn comes(server: &mut Server, k: usize, off: i64) -> ClientEnd {
    let mut id = [9; 16];
    id[..8].copy_from_slice(&(k as u64).to_le_bytes());
    // (Someone else elsewhere: whoever's been there comes back to that.)
    id[8..].copy_from_slice(&off.to_le_bytes());
    let (x, z) = ((k % 8) as i64 * 100 - 400 + off, (k / 8) as i64 * 100 - 400);
    let y = server.wg.surface_height(x, z) + 300;
    join_as(server, I64Vec3::new(x, y, z).as_dvec3(), id)
}

/// All there is to know of how `server` does: what it costs, once it's been
/// closed and opened again too, with players `off` from the middle.
fn takes_stock(what: &str, server: Server, dir: &Path, off: i64) -> Server {
    drop(server);
    let before = memory();
    let since = Instant::now();
    let mut server = open(dir);
    let opened = since.elapsed();
    let mut ends: Vec<ClientEnd> = (0..10).map(|k| comes(&mut server, k, off)).collect();
    for _ in 0..300 {
        server.tick();
        ends.iter().for_each(|e| drop(drain(e)));
    }
    server.times = superbrick_common::times::Steps::new(true, Duration::MAX);
    let (median, longest, save) = paces(&mut server, &ends, 300);
    let steps = server.times.sum_up();
    ends.push(comes(&mut server, 10, off));
    let since = Instant::now();
    server.tick();
    let joining = since.elapsed();
    server.save();
    // Somebody goes 200 m, past what's there: things come and go.
    let from = server.clients[0].pos.unwrap();
    let mut longest_going = Duration::ZERO;
    for k in 0..300 {
        server.clients[0].pos = Some(from + DVec3::X * f64::from(k) * 67.0);
        let saves = (server.ticks + 1).is_multiple_of(SAVE_INTERVAL);
        let since = Instant::now();
        server.tick();
        if !saves {
            longest_going = longest_going.max(since.elapsed());
        }
        ends.iter().for_each(|e| drop(drain(e)));
    }
    let going = server.times.sum_up();
    let since = Instant::now();
    server.save();
    let went = since.elapsed();
    println!(
        "{what}: {} constructs, and {} away; opened in {:.0} ms; ticks {median:.2} \
         (longest {longest:.1}, {:.1} while one goes 200 m), saving {save:.1} ({:.1} then), \
         one joining {:.1}; {} MB of memory ({} before it was opened), {} kB on disk",
        server.constructs.len(),
        server.away.all().count(),
        ms(opened),
        ms(longest_going),
        ms(went),
        ms(joining),
        memory() >> 20,
        before >> 20,
        size(dir) >> 10,
    );
    println!("  {steps}\n  going: {going}");
    drop(ends);
    server
}

/// A wall of about `n` bricks, come loose, that lies at (x, z).
pub(super) fn wreck(server: &mut Server, (x, z): (i64, i64), n: i64) {
    let up = server.wg.surface_height(x, z) + 8;
    let reg = server.physics.reg.clone();
    let bricks = (0..n)
        .map(|k| {
            let at = I64Vec3::new(20 * (k % 5) + k / 5 % 2 * 10, 12 * (k / 5), 0);
            let at = at + I64Vec3::new(x, up, z);
            piece(&reg, "brick_2x2", c::RED, Orientation::IDENTITY, at)
        })
        .collect();
    server.add_construct(bricks, Vec::new(), HashMap::new(), None);
}

/// What lies about for good, by how much of it there is.
#[test]
#[ignore = "a measurement"]
fn what_wreckage_costs() {
    let (dir, _) = temp_saves("months-wreckage");
    std::fs::create_dir_all(&dir).unwrap();
    let mut server = open(&dir);
    let mut made = 0;
    for many in [0, 500, 2000, 8000] {
        while made < many {
            // All over 2 km by 2 km.
            let (x, z) = (made * 7919 % 200_000, made * 104_729 % 200_000);
            wreck(&mut server, (x - 100_000, z - 100_000), 40);
            made += 1;
        }
        server = takes_stock("wreckage", server, &dir, 0);
    }
    server = takes_stock("all of it far away", server, &dir, 1_000_000);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Everybody who's ever been there is kept, with what they carry.
#[test]
#[ignore = "a measurement"]
fn what_visitors_cost() {
    let (dir, _) = temp_saves("months-visitors");
    std::fs::create_dir_all(&dir).unwrap();
    let mut server = open(&dir);
    let reg = ShapeRegistry::builtin();
    let mut made = 0u64;
    for many in [0, 1000, 10_000, 50_000] {
        while made < many {
            let mut id = [3; 16];
            id[..8].copy_from_slice(&made.to_le_bytes());
            let seen = Seen {
                pos: [made as f64, 500.0, 0.0],
                yaw: 0.0,
            };
            server.seen.insert(id, seen);
            let mut bag = Bag::default();
            for colour in 0..20 {
                bag.gather(
                    &reg,
                    superbrick_common::shape::BrickKind {
                        shape: reg.by_name("brick_2x4").unwrap(),
                        colour: superbrick_common::shape::Colour(colour),
                    },
                );
            }
            server.lives.all.entry(id).or_default().bag = bag;
            made += 1;
        }
        server = takes_stock(&format!("{many} visitors"), server, &dir, 0);
    }
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// How many constructs there are, of them those that will be cleared by
/// themselves, and all their bricks.
fn lying(server: &Server) -> (usize, usize, usize) {
    let crumbs = server.constructs.iter().filter(|c| c.crumb.is_some());
    let bricks = server.constructs.iter().map(|c| c.bricks.len()).sum();
    (server.constructs.len(), crumbs.count(), bricks)
}

/// Tick for `secs`, as fast as it goes.
fn pass(server: &mut Server, ends: &[ClientEnd], secs: u32) {
    for _ in 0..secs * TICK_HZ {
        server.tick();
        ends.iter().for_each(|e| drop(drain(e)));
    }
    memory();
}

/// A vehicle of the showroom, `up` over the land at (x, z), going at `speed`
/// (metres a second).
fn send(server: &mut Server, n: usize, (x, z): (i64, i64), up: i64, speed: glam::Vec3) {
    let reg = server.physics.reg.clone();
    let y = server.wg.surface_height(x, z).div_euclid(4) * 4 + up;
    let mut all = super::showroom::vehicles(&reg, I64Vec3::new(x, y, z));
    let (_, bricks, cables, _) = all.swap_remove(n % 4);
    let k = server.add_construct(bricks, cables, HashMap::new(), None);
    let body = server.constructs[k].body;
    let (at, rot) = server.physics.pose(body);
    let motion = crate::physics::Motion {
        at,
        speed,
        spin: glam::Vec3::ZERO,
    };
    server.physics.go_on(body, at, rot, motion);
}

/// Fell up to `n` trees within a few sections of (x, z): the lowest wood of
/// each goes.
fn fell(server: &mut Server, (x, z): (i64, i64), n: usize) -> usize {
    use superbrick_common::survival::material::Material;
    let y = server.wg.surface_height(x, z);
    let round = WorldBox {
        min: I64Vec3::new(x - 1000, y - 300, z - 1000),
        max: I64Vec3::new(x + 1000, y + 600, z + 1000),
    };
    server.load_around(round);
    let mut trunks: Vec<Brick> = Vec::new();
    server.world.query(&server.reg, round, |_, b| {
        if !b.flags.contains(BrickFlags::NATURAL) && Material::of(b.kind.colour) == Material::Wood {
            trunks.push(b);
        }
    });
    trunks.sort_by_key(|b| b.pos.y);
    let mut felled: Vec<Brick> = Vec::new();
    for b in trunks {
        let near = |o: &Brick| (o.pos - b.pos).with_y(0).as_dvec3().length() < 150.0;
        if felled.len() < n && !felled.iter().any(near) {
            felled.push(b);
        }
    }
    for b in &felled {
        server.break_bricks(&[*b]);
    }
    felled.len()
}

/// What lies about, by how big it is: how many, their bricks, and what they
/// take on the disk.
fn by_size(server: &Server) {
    let near = (server.constructs.iter()).filter(|c| c.crumb.is_none());
    let near = near.map(|c| c.stored(&server.physics, &server.reg));
    let all: Vec<Stored> = near.chain(server.away.all().cloned()).collect();
    let mut from = 0;
    for to in [6, 12, 24, 50, 100, 300, 1_000_000] {
        let (mut n, mut debris, mut bricks, mut bytes) = (0, 0, 0, 0);
        for it in &all {
            let many = it.read(&server.reg).unwrap().bricks.len();
            if (from + 1..=to).contains(&many) {
                (n, debris) = (n + 1, debris + usize::from(it.debris));
                (bricks, bytes) = (bricks + many, bytes + it.bytes());
            }
        }
        println!("  up to {to} bricks: {n} ({debris} debris), {bricks} bricks, {bytes} bytes");
        from = to;
    }
}

/// Days of it, each somewhere else: vehicles that crash and are left, trees
/// felled, buildings that fall, a tornado, and everyone goes home.
#[test]
#[ignore = "a measurement"]
fn what_days_leave_behind() {
    let days: i64 = std::env::var("DAYS").map_or(8, |d| d.parse().unwrap());
    let (dir, _) = temp_saves("months-days");
    std::fs::create_dir_all(&dir).unwrap();
    let mut server = open(&dir);
    let anywhere = Rules {
        mode: Mode::Creative,
        ..redzone()
    };
    for day in 0..days {
        server.set_rules(anywhere);
        // (Not the same land twice.)
        let (x, z) = ((day % 8) * 20_000, (day / 8) * 20_000);
        let y = server.wg.surface_height(x, z) + 300;
        let ends: Vec<ClientEnd> = (0..4)
            .map(|k| join(&mut server, I64Vec3::new(x + 200 * k, y, z).as_dvec3()))
            .collect();
        pass(&mut server, &ends, 10);
        let mut was = lying(&server);
        let mut told = format!("day {day}, over land at {}:", y - 300);
        let mut so_far = |server: &Server, what: &str| {
            let now = lying(server);
            let more = |a: usize, b: usize| a as i64 - b as i64;
            let (n, crumbs) = (more(now.0, was.0), more(now.1, was.1));
            told += &format!(" {what} +{n} ({crumbs} crumbs) of {},", more(now.2, was.2));
            was = now;
        };
        for k in 0..12usize {
            let turn = k as f32 * 0.7;
            let speed = glam::Vec3::new(18.0 * turn.cos(), -2.0, 18.0 * turn.sin());
            let at = (x + (k as i64 % 4) * 400 - 600, z + (k as i64 / 4) * 400);
            send(&mut server, k, at, 500, speed);
        }
        pass(&mut server, &ends, 20);
        so_far(&server, "12 crashes");
        let felled = fell(&mut server, (x, z), 15);
        pass(&mut server, &ends, 15);
        so_far(&server, &format!("{felled} trees"));
        let up = server.wg.surface_height(x, z).div_euclid(4) * 4 + 100;
        for k in 0..3 {
            let at = I64Vec3::new(x - 900 + 500 * k, up, z - 900);
            let post = super::long_ticks::on_a_post(&mut server, at, 300, 2);
            server.break_bricks(&[post]);
        }
        pass(&mut server, &ends, 20);
        so_far(&server, "3 buildings");
        let mut forced = Forced::from(Weather::Tornado);
        forced.since = server.weather_secs() - 100.0;
        use superbrick_worldgen::weather::whirl::twisters;
        let there = twisters(1, 0.0, 0.0, server.weather_secs() + 30.0, Some(forced));
        (forced.x, forced.z) = (x as f64 - there[0].x, z as f64 - there[0].z);
        server.forced = Some((forced, server.ticks + 60 * TICK_HZ as u64));
        pass(&mut server, &ends, 60);
        so_far(&server, "tornado");
        pass(&mut server, &ends, 150);
        so_far(&server, "2 minutes later");
        println!("{told}");
        drop(ends);
        pass(&mut server, &[], 3);
        if (day + 1) % 8 == 0 || day + 1 == days {
            by_size(&server);
            server = takes_stock(&format!("after {} days", day + 1), server, &dir, 0);
        }
    }
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
