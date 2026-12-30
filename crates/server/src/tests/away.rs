//! Loose things nobody's near: put away, fetched again, and cleared away
//! where the rules say so.

use super::showroom::showroom;
use super::*;

const FAR: f64 = 60_000.0;

/// The showroom's vehicles and, by them, a plate on a stack of others, all
/// at rest.
fn things(saves: Option<Box<dyn Saves>>) -> (Server, ClientEnd, u32) {
    let mut server = Server::new(1, saves);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    showroom(&mut server);
    let up = server.wg.surface_height(400, 0).div_euclid(4) * 4 + 340;
    let floor = I64Vec3::new(400, up, 0);
    let (id, red) = (Orientation::IDENTITY, brickstead_common::colour::RED);
    put_piece(&mut server, "plate_8x8", red, id, floor, true);
    for k in 0..4 {
        let at = floor + I64Vec3::new(20, 5 + 13 * k, 20);
        let b = piece(&server.physics.reg.clone(), "brick_2x4", red, id, at);
        server.lift_out(vec![b], None);
    }
    let top = server.constructs.last().unwrap().id;
    for _ in 0..240 {
        server.tick();
    }
    drain(&a);
    (server, a, top)
}

type What = (u32, Vec<Brick>, Vec<Cable>, DVec3);

fn what_there_is(server: &Server) -> Vec<What> {
    let mut all: Vec<What> = (server.constructs.iter())
        .map(|c| {
            let at = server.physics.pose(c.body).0;
            // (Axles and the like have their own colour, whatever they're
            // made with.)
            let bricks = c
                .bricks
                .iter()
                .map(|b| WireBrick::new(b).brick(&server.reg));
            (c.id, bricks.flatten().collect(), c.cables.clone(), at)
        })
        .collect();
    all.sort_by_key(|c| c.0);
    all
}

fn assert_same(now: &[What], were: &[What]) {
    assert_eq!(now.len(), were.len());
    for (n, w) in now.iter().zip(were) {
        assert_eq!((n.0, &n.1, &n.2), (w.0, &w.1, &w.2));
        assert!(
            n.3.distance(w.3) < 2.0,
            "{} went from {} to {}",
            n.0,
            w.3,
            n.3
        );
    }
}

fn go(server: &mut Server, a: &ClientEnd, by: f64) -> Vec<ServerMsg> {
    let at = server.spawn() + DVec3::X * by;
    a.send(ClientMsg::Position(at)).unwrap();
    let mut msgs = Vec::new();
    for _ in 0..150 {
        server.tick();
        msgs.extend(drain(a));
    }
    msgs
}

#[test]
fn what_everyone_has_left_is_put_away_and_is_as_it_was_when_someone_comes() {
    let (mut server, a, _) = things(None);
    let were = what_there_is(&server);
    let msgs = go(&mut server, &a, FAR);
    assert!(server.constructs.is_empty());
    let gone = |m: &&ServerMsg| matches!(m, ServerMsg::ConstructGone { landed: None, .. });
    assert_eq!(msgs.iter().filter(gone).count(), were.len());
    let msgs = go(&mut server, &a, 0.0);
    let new = |m: &&ServerMsg| matches!(m, ServerMsg::ConstructSpawn { .. });
    assert_eq!(msgs.iter().filter(new).count(), were.len());
    assert_same(&what_there_is(&server), &were);
}

#[test]
fn what_is_put_away_is_saved_once() {
    let (dir, saves) = temp_saves("away");
    let (mut server, a, _) = things(Some(saves()));
    let were = what_there_is(&server);
    // (Saved in the world, then away, then not looked at at all.)
    server.save();
    go(&mut server, &a, FAR);
    drop((server, a));
    drop(Server::new(1, Some(saves())));
    let mut server = Server::new(1, Some(saves()));
    let at = server.spawn();
    let _a = join(&mut server, at);
    for _ in 0..150 {
        server.tick();
    }
    assert_same(&what_there_is(&server), &were);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_turns_with_nobody_there_is_not_put_away() {
    let (mut server, a, top) = things(None);
    let k = server.constructs.iter().position(|c| c.id == top).unwrap();
    let at = server.constructs[k].centre;
    server.constructs[k].rotor = Some(crate::rotor::Rotor {
        hub: at,
        pivot: at,
        axis: 1,
        angle: 0.0,
        last: 1.0,
    });
    server.clients[0].pos = Some(server.spawn() + DVec3::X * FAR);
    server.ticks = 60;
    server.tend_away();
    let left: Vec<u32> = server.constructs.iter().map(|c| c.id).collect();
    // (Nor what it touches.)
    assert!(left.contains(&top) && left.len() <= 4, "{left:?}");
    drop(a);
}

/// How much debris and how many others there are after so many hours in
/// which nobody has touched any but the last.
fn after(hours: u64, near: bool, debris: &str) -> (usize, usize) {
    let (mut server, a, top) = things(None);
    // (A pillar of more than a few bricks, that isn't a vehicle.)
    let up = server.wg.surface_height(-600, 0) + 200;
    let (id, red) = (Orientation::IDENTITY, brickstead_common::colour::RED);
    let at = |k: i64| I64Vec3::new(-600, up + 12 * k, 0);
    let bricks = (0..13).map(|k| piece(&server.reg, "brick_2x4", red, id, at(k)));
    server.add_construct(bricks.collect(), Vec::new(), HashMap::new(), None);
    let said = server.rule(Some("me"), &["debris", debris]);
    assert_eq!(said, format!("debris is {debris}"));
    if !near {
        go(&mut server, &a, FAR);
    }
    let more = hours * 3600 * TICK_HZ as u64;
    server.ticks = (server.ticks + more).next_multiple_of(300) - 1;
    if let Some(c) = server.constructs.iter_mut().find(|c| c.id == top) {
        c.tended = server.ticks;
    }
    server.tick();
    server.fetch_all();
    let big = |c: &&crate::constructs::Construct| c.bricks.len() > 1;
    let big = server.constructs.iter().filter(big).count();
    (server.constructs.len() - big, big)
}

#[test]
fn only_debris_is_ever_cleared_away_and_only_if_the_rule_says_so() {
    assert_eq!(after(9000, false, "stays"), (4, 5));
    assert_eq!(after(23, false, "24"), (4, 5));
    assert_eq!(after(9000, false, "24"), (0, 5));
    // The one that was pushed stays.
    assert_eq!(after(9000, true, "24"), (1, 5));
}

/// The form of 0.2.6 and those before it: a plate on a seat, and a piece
/// there's no shape for any more.
#[test]
fn what_is_left_of_a_construct_with_pieces_long_gone_is_still_there() {
    // Bricks of shapes 2, 1 and 0 of `no_such_piece`, `plate_2x2`, `seat_2x2`.
    let hex = "5342433103029d086e6f5f737563685f7069656365706c6174655f327832736561745f327832\
        01040703020805020a070400002003000000004803000000005c0300000a00040a00040a0034\
        030a000000000000000049400000000000208c400000000000003ec000000000000000000000\
        000000000000000000000000000000000000000000f03f000001040000480300000000003f00\
        01060300fcffffffffffffff";
    let byte = |k| u8::from_str_radix(&hex[k..k + 2], 16).unwrap();
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(byte).collect();
    let (dir, saves) = temp_saves("first-constructs");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("constructs.bin"), bytes).unwrap();
    for _ in 0..2 {
        let mut server = Server::new(1, Some(saves()));
        assert_eq!(server.away.all().count(), 1);
        assert!(server.away.all().all(|it| !it.debris && it.tended == 0));
        server.fetch_all();
        let c = &server.constructs[0];
        let names: Vec<&str> = (c.bricks.iter())
            .map(|b| &*server.reg.get(b.kind.shape).unwrap().name)
            .collect();
        assert_eq!((c.id, &names[..]), (7, &["seat_2x2", "plate_2x2"][..]));
        let at = server.physics.pose(c.body).0;
        assert!(at.distance(DVec3::new(50.0, 900.0, -30.0)) < 1e-3);
        assert!(server.berths.taken().contains(&(3, -4)));
        // (Written anew in the form there is.)
        server.constructs_unsaved = true;
    }
    assert!(!dir.join("unreadable.constructs.bin").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// What 0.2.6 itself wrote (its own tests, at a harbour): a boat tied to its
/// jetty by the one rope left, a buggy on its wheels, and an arm on a
/// turntable.
#[test]
fn a_boat_a_buggy_and_a_turntable_saved_by_0_2_6_are_as_they_were() {
    let file = include_bytes!("saved/constructs-0.2.6.bin");
    are_as_they_were(&[("constructs.bin", file)]);
}

/// The same, loaded and saved again by 0.4.5, which put two of them away.
#[test]
fn a_boat_a_buggy_and_a_turntable_saved_by_0_4_5_are_as_they_were() {
    let near = include_bytes!("saved/constructs-0.4.5.bin");
    let away = include_bytes!("saved/away.24-0.4.5.bin");
    are_as_they_were(&[("constructs.bin", near), ("away.24.bin", away)]);
}

fn are_as_they_were(files: &[(&str, &[u8])]) {
    let (dir, saves) = temp_saves("constructs-saved");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, data) in files {
        std::fs::write(dir.join(name), data).unwrap();
    }
    // (Read as it is, then in the form it's written in anew.)
    for _ in 0..2 {
        let mut server = Server::new(55, Some(saves()));
        let ids = |s: &Server| s.constructs.iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(&server), [14], "what turns isn't put away");
        assert!(server.away.all().all(|it| !it.debris));
        server.fetch_all();
        assert_eq!(ids(&server), [14, 1, 13]);
        assert_eq!(server.berths.taken(), [(-11757, 27934)]);
        let of = |k: usize, name: &str| {
            let is = |b: &&Brick| server.reg.get(b.kind.shape).unwrap().name == name;
            server.constructs[k].bricks.iter().filter(is).count()
        };
        let has = |k: usize| {
            let c = &server.constructs[k];
            let turns = c.rotor.is_some();
            (c.bricks.len(), c.cables.len(), c.ropes.len(), turns)
        };
        assert_eq!((has(0), of(0, "brick_2x4")), ((1, 0, 0, true), 1));
        assert_eq!((has(1), of(1, "brick_1x4")), ((43, 0, 1, false), 10));
        assert_eq!((has(2), of(2, "seat_2x2")), ((31, 14, 0, false), 1));
        assert_eq!((of(2, "wheel"), of(2, "key_sensor")), (4, 8));
        let at = [
            DVec3::new(-117_545.0, 1514.0, 279_345.0),
            DVec3::new(-117_645.906, -135.151, 279_370.21),
            DVec3::new(-117_135.072, -54.115, 279_371.809),
        ];
        for (c, at) in server.constructs.iter().zip(at) {
            let is = server.physics.pose(c.body).0;
            assert!(is.distance(at) < 0.01, "{}: {is}", c.id);
        }
        server.constructs_unsaved = true;
        server.save();
    }
    for (name, _) in files {
        assert!(!dir.join(format!("unreadable.{name}")).exists());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Players see loose things however far they are, so none may come or go
/// while it's more than a few pixels.
#[test]
fn big_things_are_seen_from_further_off_than_small_ones() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    let up = server.wg.surface_height(0, 0) + 300;
    let reg = server.physics.reg.clone();
    let mut make = |n: i64, z: i64| {
        let red = brickstead_common::colour::RED;
        let at = |k| I64Vec3::new(0, up + 12 * k, z);
        let bricks = (0..n).map(|k| piece(&reg, "brick_2x4", red, Orientation::IDENTITY, at(k)));
        let k = server.add_construct(bricks.collect(), Vec::new(), HashMap::new(), None);
        server.constructs[k].id
    };
    // (A metre high, and ten.)
    let (_small, big) = (make(8, 0), make(80, 400));
    // Metres off, and which are there: going, and coming back.
    let there = |server: &Server| -> Vec<u32> { server.constructs.iter().map(|c| c.id).collect() };
    for (off, are) in [
        (240.0, 2),
        (300.0, 1),
        (1400.0, 1),
        (2600.0, 0),
        (1600.0, 0),
        (1400.0, 1),
        (300.0, 1),
        (190.0, 2),
    ] {
        go(&mut server, &a, off * 100.0);
        assert_eq!(there(&server).len(), are, "{off} m off");
        assert!(are == 0 || there(&server).contains(&big));
    }
}

/// However many are away, only the files with one more or less are written,
/// and one that's in two of them, as when a browser's closed between, is
/// there once.
#[test]
fn only_the_files_of_what_has_come_or_gone_are_written() {
    let (dir, saves) = temp_saves("away-files");
    let (mut server, a, _) = things(Some(saves()));
    let were = what_there_is(&server);
    server.save();
    let files = || -> Vec<String> {
        let names = std::fs::read_dir(&dir).unwrap().flatten();
        let names = names.map(|f| f.file_name().into_string().unwrap());
        names.filter(|n| n.starts_with("away.")).collect()
    };
    assert!(files().is_empty(), "nothing's away");
    go(&mut server, &a, FAR);
    server.save();
    let written = files();
    assert!((1..=4).contains(&written.len()), "{written:?}");
    assert_eq!(server.away.unsaved, 0);
    // Fetched, it's in both for a save.
    let near = server.spawn();
    server.clients[0].pos = Some(near);
    server.ticks = 6;
    server.tend_away();
    assert_same(&what_there_is(&server), &were);
    server.save();
    let mut again = Server::new(1, Some(saves()));
    assert_eq!(again.away.all().count(), were.len());
    again.fetch_all();
    assert_same(&what_there_is(&again), &were);
    // Then only where it is.
    server.save();
    drop((server, a));
    std::fs::remove_file(dir.join("constructs.bin")).unwrap();
    assert_eq!(Server::new(1, Some(saves())).away.all().count(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// Someone comes to a thing that was put away, and takes it apart before the
/// next save: it doesn't come back out of the file it was fetched from.
#[test]
fn what_is_gone_soon_after_it_was_fetched_stays_gone() {
    let (dir, saves) = temp_saves("away-gone");
    let (mut server, a, _) = things(Some(saves()));
    go(&mut server, &a, FAR);
    server.save();
    server.save();
    // (Not so long that it saves by itself.)
    a.send(ClientMsg::Position(server.spawn())).unwrap();
    while server.constructs.is_empty() {
        server.tick();
    }
    let gone = server.constructs.remove(0);
    server.take_away(&gone);
    server.constructs_unsaved = true;
    // (Stopping saves once.)
    drop((server, a));
    let mut server = Server::new(1, Some(saves()));
    server.fetch_all();
    assert!(server.constructs.iter().all(|c| c.id != gone.id));
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Stacks of three bricks each, close together: more than are fetched, put
/// away or let go of in a tick, and one's half there after the first.
const STACKS: i64 = 80;

fn stacks(saves: Option<Box<dyn Saves>>) -> (Server, ClientEnd) {
    let mut server = Server::new(1, saves);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 1000;
    let (id, red) = (Orientation::IDENTITY, brickstead_common::colour::RED);
    for k in 0..STACKS {
        let floor = I64Vec3::new(k % 10 * 100, up, k / 10 * 100);
        put_piece(&mut server, "plate_8x8", red, id, floor, true);
        for n in 0..3 {
            let at = floor + I64Vec3::new(20, 4 + 12 * n, 20);
            let b = piece(&server.reg, "brick_2x4", red, id, at);
            server.add_construct(vec![b], Vec::new(), HashMap::new(), None);
        }
    }
    for _ in 0..240 {
        server.tick();
    }
    drain(&a);
    (server, a)
}

fn held(server: &Server) -> usize {
    let held = |c: &&crate::constructs::Construct| server.physics.is_held(c.body);
    server.constructs.iter().filter(held).count()
}

#[test]
fn many_things_come_and_go_a_few_a_tick_and_stacks_of_them_stay_as_they_were() {
    let (mut server, a) = stacks(None);
    let were = what_there_is(&server);
    let spawn = server.spawn();
    a.send(ClientMsg::Position(spawn + DVec3::X * FAR)).unwrap();
    let mut left = were.len();
    while left > 0 {
        server.tick();
        let now = server.constructs.len();
        assert!(left - now <= 100, "{left}, then {now}");
        assert_eq!(now + server.away.all().count(), were.len());
        left = now;
    }
    a.send(ClientMsg::Position(spawn)).unwrap();
    let (mut had, mut waited, mut ticks) = (0, 0, 0);
    while had < were.len() || waited > 0 {
        server.tick();
        ticks += 1;
        assert!(ticks < 60, "{had} there, {waited} of them held");
        let (now, still) = (server.constructs.len(), held(&server));
        assert!(now - had <= 100, "{had}, then {now}");
        if now < were.len() {
            assert_eq!(still, now, "what others lie on isn't there yet");
        }
        let loose = (now - still) - (had - waited);
        assert!(loose <= 8, "{loose} let go");
        // None that's still away is nearer than one that's there.
        let off = |at: DVec3| (at - spawn).with_y(0.0).length();
        let there = server.constructs.iter();
        let furthest = there.map(|c| off(server.physics.pose(c.body).0));
        let away = server.away.all().map(|it| off(DVec3::from_array(it.at)));
        let next = away.fold(f64::INFINITY, f64::min);
        assert!(furthest.fold(0.0, f64::max) <= next + 1.0);
        (had, waited) = (now, still);
    }
    for _ in 0..240 {
        server.tick();
    }
    assert_same(&what_there_is(&server), &were);
}

/// Stopped while only some of them have come, or have gone.
#[test]
fn a_server_stopped_while_many_things_come_or_go_has_each_once() {
    let (dir, saves) = temp_saves("away-many");
    let (mut server, a) = stacks(Some(saves()));
    let were = what_there_is(&server);
    server.save();
    let some = |s: &Server| (1..were.len()).contains(&s.constructs.len());
    a.send(ClientMsg::Position(server.spawn() + DVec3::X * FAR))
        .unwrap();
    while !some(&server) {
        server.tick();
    }
    drop((server, a));
    let mut server = Server::new(1, Some(saves()));
    let near = server.spawn();
    let a = join(&mut server, near);
    while !some(&server) {
        server.tick();
    }
    // (Saved on the way in, and once more as it stops.)
    server.save();
    server.tick();
    drop((server, a));
    let mut server = Server::new(1, Some(saves()));
    server.fetch_all();
    assert_same(&what_there_is(&server), &were);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
