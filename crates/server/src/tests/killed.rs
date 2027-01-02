//! A server killed at any moment, and started again: a process of its own,
//! as nothing else stops as suddenly. Players there build, take down, topple
//! and set down pieces of a colour the land hasn't got, die and pick up what
//! they dropped, and have a mod keep some of it, so there's always as much of
//! it: any that's missing was lost, and any more is there twice.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use brickstead_common::colour::PINK as OURS;
use brickstead_common::rules::{Death, Mode, Rules};
use brickstead_common::survival::health::Harm;
use brickstead_common::survival::material;

use super::*;
use crate::behind::Behind;
use crate::packs::Packs;

const PLAYERS: i64 = 4;
/// How much of it each has at first.
const EACH: u32 = 2000;
/// Which world the process that's killed runs.
const WORLD: &str = "BRICKSTEAD_TEST_KILLED";
const FLOOR: i64 = 6000;

fn place_of(k: i64) -> DVec3 {
    DVec3::new(
        (k % 2 * 100) as f64,
        (FLOOR + 64) as f64,
        (k / 2 * 100) as f64,
    )
}

/// Loose walls 1.2 km from there, and of how many bricks, that one player goes
/// near and leaves again: they're put away and fetched all the time.
const WALLS: [i64; 6] = [1, 5, 12, 30, 30, 30];

/// Where player `k` is at tick `now`.
fn is_at(k: i64, now: u64) -> DVec3 {
    let gone = k == 0 && now % 150 < 75;
    place_of(k) + DVec3::X * if gone { 110_000.0 } else { 0.0 }
}

fn id(k: i64) -> PlayerId {
    [k as u8 + 1; 16]
}

/// The mod that keeps things for players (mods/vault).
const VAULT: &str = "vault";

fn open(dir: &Path) -> Server {
    let packs = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs"));
    let saves = Box::new(Behind::open(dir).unwrap());
    Server::with_packs(1, Some(saves), Packs::read(packs))
}

/// A floor up in the air, and players with something to build with.
fn begin(dir: &Path) {
    let mut server = open(dir);
    server.set_rules(Rules {
        death: Death::Drop,
        breaking: false,
        ..Rules::new(Mode::Survival)
    });
    server.tell_mods("a test", &["allow", VAULT]);
    for (x, z) in (-8..8).flat_map(|x| (-8..8).map(move |z| (x * 80, z * 80))) {
        let at = I64Vec3::new(x, FLOOR, z);
        let white = brickstead_common::colour::WHITE;
        put_piece(
            &mut server,
            "plate_8x8",
            white,
            Default::default(),
            at,
            true,
        );
    }
    let mut in_walls = 0;
    for (k, n) in WALLS.into_iter().enumerate() {
        let at = |i: i64| I64Vec3::new(120_000, FLOOR + 12 * i, 400 * k as i64);
        let wall: Vec<Brick> = (0..n)
            .map(|i| piece(&server.reg, "brick_2x2", OURS, Default::default(), at(i)))
            .collect();
        in_walls += n as u32 * material::bulk(server.reg.get(wall[0].kind.shape).unwrap());
        server.add_construct(wall, Vec::new(), HashMap::new(), None);
    }
    for k in 0..PLAYERS {
        let bag = &mut server.lives.all.entry(id(k)).or_default().bag;
        bag.stuff
            .insert(OURS.0, EACH - if k == 0 { in_walls } else { 0 });
        let pos = place_of(k).to_array();
        server.seen.insert(id(k), Seen { pos, yaw: 0.0 });
    }
    (server.lives.unsaved, server.seen_unsaved) = (true, true);
}

fn bricks_about(server: &mut Server) -> Vec<Brick> {
    let round = WorldBox {
        min: I64Vec3::new(-1000, FLOOR - 200, -1000),
        max: I64Vec3::new(1000, FLOOR + 1000, 1000),
    };
    server.load_around(round);
    let mut out = Vec::new();
    server.world.query(&server.reg, round, |_, b| {
        if b.kind.colour == OURS {
            out.push(b);
        }
    });
    out
}

/// How much the mod says it holds.
fn kept(server: &Server) -> u32 {
    let ours = brickstead_common::colour::get(OURS).unwrap().name;
    let all = server.mods.kept_by(VAULT).values();
    let all = all.flat_map(|v| std::str::from_utf8(v).unwrap().lines());
    all.filter_map(|l| l.strip_prefix(ours)?.trim().parse::<u32>().ok())
        .sum()
}

/// How much of it there is: in bags, in the world, loose, and with the mod.
fn all_there_is(server: &mut Server) -> [u32; 4] {
    server.fetch_all();
    let lives = &server.lives;
    let bags = (lives.all.values().map(|l| &l.bag)).chain(lives.dropped_bags());
    let carried = bags.map(|b| b.has(OURS)).sum();
    let standing = bricks_about(server);
    let of = |all: &mut dyn Iterator<Item = &Brick>| {
        all.map(|b| material::bulk(server.reg.get(b.kind.shape).unwrap()))
            .sum()
    };
    let mut loose = server.constructs.iter().flat_map(|c| &c.bricks);
    [
        carried,
        of(&mut standing.iter()),
        of(&mut loose),
        kept(server),
    ]
}

/// What players do in a tick.
fn do_something(server: &mut Server, ends: &[ClientEnd], rng: &mut u64) {
    let mut below = |n: u64| {
        *rng = brickstead_worldgen::noise::mix(*rng);
        *rng % n
    };
    let k = below(PLAYERS as u64) as usize;
    let end = &ends[k];
    let seq = server.ticks as u32;
    match below(70) {
        0..45 => {
            // On the floor, or on something there already.
            let all = bricks_about(server);
            let at = if all.is_empty() || below(4) == 0 {
                let mut stud = || below(12) as i64 * 20 - 60;
                I64Vec3::new(stud(), FLOOR + 4, stud())
            } else {
                let on = all[below(all.len() as u64) as usize].pos;
                on + I64Vec3::new(10 * below(2) as i64, 12, 10 * below(2) as i64)
            };
            let id = Default::default();
            let w = WireBrick::new(&piece(&server.reg, "brick_2x2", OURS, id, at));
            end.send(ClientMsg::Edit(seq, EditOp::Place(w))).unwrap();
        }
        45..52 => {
            let all = bricks_about(server);
            if !all.is_empty() {
                let w = WireBrick::new(&all[below(all.len() as u64) as usize]);
                end.send(ClientMsg::Mine(Some(w))).unwrap();
                end.send(ClientMsg::Edit(seq, EditOp::Remove(w))).unwrap();
            }
        }
        52..58 => {
            let n = server.constructs.len() as u64;
            if n > 0 {
                let id = server.constructs[below(n) as usize].id;
                end.send(ClientMsg::Settle { id }).unwrap();
            }
        }
        60.. => {
            let ours = brickstead_common::colour::get(OURS).unwrap().name;
            let way = ["put", "get"][below(2) as usize];
            let words = format!("{way} {ours} {}", 1 + below(90));
            server.command_mod(k, VAULT, words);
        }
        _ => {
            server.hurt(k, Harm::Fall, 40);
            end.send(ClientMsg::Rise).unwrap();
        }
    }
    // (Who's got up elsewhere comes back, for what they dropped.)
    for (k, c) in server.clients.iter_mut().enumerate() {
        c.at_work.was = None;
        c.pos = Some(is_at(k as i64, server.ticks));
    }
}

/// Play, saving far more often than a server does, for `ticks`. Returns how
/// many bags lay about at most, and how many constructs were away.
fn play(server: &mut Server, ticks: u64, rng: &mut u64) -> (usize, [usize; 2]) {
    let mut bags = 0;
    let (mut least, mut most) = (usize::MAX, 0);
    let ends: Vec<ClientEnd> = (0..PLAYERS)
        .map(|k| join_as(server, place_of(k), id(k)))
        .collect();
    server.tick();
    // (Else nothing hurts them for a while.)
    for c in &mut server.clients {
        c.at_work = Default::default();
    }
    let until = server.ticks + ticks;
    while server.ticks < until {
        server.saving |= server.ticks.is_multiple_of(7);
        do_something(server, &ends, rng);
        server.tick();
        ends.iter().for_each(|e| drop(drain(e)));
        bags = bags.max(server.lives.dropped_bags().count());
        let away = server.away.all().count();
        (least, most) = (least.min(away), most.max(away));
    }
    (bags, [least, most])
}

/// Run by the test below, in a process it kills.
#[test]
#[ignore = "only a part of another test"]
fn the_one_that_is_killed() {
    let Ok(dir) = std::env::var(WORLD) else {
        return;
    };
    let mut server = open(Path::new(&dir));
    let mut rng = server.ticks + u64::from(std::process::id());
    let since = Instant::now();
    // (Should nobody kill it.)
    while since.elapsed() < Duration::from_secs(60) {
        play(&mut server, 100, &mut rng);
    }
}

#[test]
fn a_server_killed_at_any_moment_loses_nothing_and_has_nothing_twice() {
    let (dir, _) = temp_saves("killed");
    begin(&dir);
    let times: u64 = std::env::var("KILLS").map_or(4, |n| n.parse().unwrap());
    let all = PLAYERS as u32 * EACH;
    let mut most = [0; 4];
    let mut last = 0;
    for k in 0..times {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tests::killed::the_one_that_is_killed",
            ])
            .env(WORLD, &dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // Once some more has gone on there, by the last save.
        let clock = || {
            let data = std::fs::read(dir.join("clock.bin")).unwrap_or_default();
            let read = data.strip_prefix(CLOCK_MAGIC).map(bitcode::decode);
            read.and_then(|c| c.ok()).map_or(0, |c: SavedClock| c.ticks)
        };
        let random = brickstead_worldgen::noise::mix(k);
        let (until, since) = (last + 60 + random % 200, Instant::now());
        while clock() < until && since.elapsed() < Duration::from_secs(50) {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_micros(random / 200 % 50_000));
        child.kill().unwrap();
        child.wait().unwrap();
        let mut server = open(&dir);
        assert!(server.ticks > last, "it went on from where it was");
        last = server.ticks;
        let there = all_there_is(&mut server);
        assert_eq!(there.iter().sum::<u32>(), all, "after {k} kills: {there:?}");
        most = std::array::from_fn(|i| most[i].max(there[i]));
        let put_aside = |f: std::fs::DirEntry| f.file_name().into_string().unwrap();
        for f in std::fs::read_dir(&dir).unwrap().flatten().map(put_aside) {
            assert!(!f.starts_with("unreadable"), "{f}");
        }
    }
    println!("at most {most:?} carried, standing, loose and with the mod");
    assert!(
        most[1] > 0 && most[2] > 0 && most[3] > 0,
        "nothing went on there"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Or the test above would find fault with what no kill did.
#[test]
fn playing_makes_no_more_or_less_of_anything() {
    let (dir, _) = temp_saves("not-killed");
    begin(&dir);
    let mut server = open(&dir);
    let (mut bags, mut gone) = (0, Vec::new());
    for k in 0..5 {
        let (lay, away) = play(&mut server, 200, &mut (k + 1));
        bags = bags.max(lay);
        gone.push(away);
        let there = all_there_is(&mut server);
        assert_eq!(
            there.iter().sum::<u32>(),
            PLAYERS as u32 * EACH,
            "{there:?}"
        );
    }
    assert!(bags > 0, "nobody died");
    let both = |g: &[usize; 2]| *g == [0, WALLS.len()];
    assert!(gone.iter().all(both), "put away and fetched: {gone:?}");
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
