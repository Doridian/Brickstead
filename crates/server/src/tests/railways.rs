//! Railways in a world: a loop of track with a hill, points and a siding, and
//! trains on it.

use brickstead_common::craft::ready;
use brickstead_common::power::{self, Input, Key};
use brickstead_common::rail::{self, Rail, Way};

use super::contraptions::time;
use super::*;

/// Once round: two sides 1000 units and more long, one with a hill, the other
/// with points to the left on to a siding.
fn round() -> Vec<(Rail, bool)> {
    let straight = (Rail::Straight, false);
    let bend = [(Rail::Curve, false), straight, (Rail::Curve, false)];
    let hill = [
        (Rail::Foot, false),
        (Rail::Head, false),
        (Rail::Head, true),
        (Rail::Foot, true),
    ];
    let points = [(Rail::LeftOn, false), (Rail::Short, false)];
    // (Both are 1120 long: seven straight ones, and 240 + 640 + 160 + 80.)
    let mut all = vec![straight; 7];
    all.extend(bend);
    all.extend(points);
    all.extend(hill);
    all.push(straight);
    all.extend([(Rail::Short, false); 2]);
    all.extend(bend);
    all
}

/// Lay a loop, whose track's start is at `at` and goes along +z, in the world.
/// Returns its points.
fn lay(server: &mut Server, at: DVec3) -> Brick {
    let from = Way {
        at,
        along: DVec3::Z,
    };
    let (mut end, mut points) = (from, None);
    for (r, back) in round() {
        let colour = brickstead_common::colour::BROWN;
        let (mut b, to) = rail::laid(&server.reg, (r, r.lines()[0], back), colour, end).unwrap();
        b.flags = BrickFlags::NATURAL;
        let reach = server.reach(&b);
        server.load_around(reach);
        let placed = server.world.place(&server.reg, b).expect("room");
        server.touched(placed.section);
        if r.is_points() {
            points = Some(b);
        }
        end = to;
    }
    assert!(
        end.at.distance(at) < 1e-3 && end.along.dot(DVec3::Z) > 0.9999,
        "{end:?}"
    );
    points.expect("it has some")
}

/// A ready vehicle standing loose on the track at `at`, its front along -z.
fn stand(server: &mut Server, name: &str, at: DVec3) -> (usize, Brick) {
    let k = ready::NAMES.iter().position(|n| *n == name).unwrap();
    let corner = at.as_i64vec3() - I64Vec3::new(30, 0, 60);
    let (_, bricks, cables, seat) = ready::vehicles(&server.reg, corner).swap_remove(k);
    (
        server.add_construct(bricks, cables, Default::default(), None),
        seat,
    )
}

/// A minecart with `wagons` behind it at the start of a loop that begins at
/// `at`, driven by `a`. Returns it.
fn train(server: &mut Server, a: &ClientEnd, at: DVec3, wagons: usize) -> u32 {
    let (k, seat) = stand(server, "minecart", at + DVec3::Z * 200.0);
    // (Its batteries are full.)
    let battery = server.reg.by_name("battery_2x2").unwrap();
    let c = &mut server.constructs[k];
    let full = c.bricks.iter().filter(|b| b.kind.shape == battery);
    c.fills = full.map(|b| (b.pos, 1.0)).collect();
    let id = c.id;
    for w in 0..wagons {
        stand(
            server,
            "wagon",
            at + DVec3::Z * (200 + 183 * (w + 1)) as f64,
        );
    }
    a.send(ClientMsg::Position(at + DVec3::new(0.0, 100.0, 200.0)))
        .unwrap();
    a.send(ClientMsg::BoardConstruct {
        id,
        seat: WireBrick::new(&seat),
    })
    .unwrap();
    server.tick();
    id
}

fn body(server: &Server, id: u32) -> crate::physics::BodyId {
    server.constructs.iter().find(|c| c.id == id).unwrap().body
}

fn high(server: &Server) -> DVec3 {
    (server.spawn() / 20.0).floor() * 20.0 + DVec3::Y * 1000.0
}

/// By its own motors, with W held; and Shift stops it where it is.
#[test]
fn a_minecart_is_driven_round_a_loop() {
    let mut server = Server::new(1, None);
    let at = high(&server);
    let a = join(&mut server, at);
    server.tick();
    lay(&mut server, at);
    let id = train(&mut server, &a, at, 2);
    let body = body(&server, id);
    let keys = |k: Key| ClientMsg::Drive(Input::keys(k.bit()));
    a.send(keys(Key::W)).unwrap();
    // (It goes -z, so first round the last bends.)
    let (mut far, mut back) = (0.0f64, false);
    for t in 0..900 {
        server.tick();
        drain(&a);
        let p = server.physics.pose(body).0;
        for c in &server.constructs {
            assert_eq!(server.physics.on_rails(c.body), 4, "tick {t}: {p}");
        }
        far = far.max((p - at).x.abs());
        back |= far > 300.0 && (p - at).x.abs() < 1.0;
    }
    assert!(back, "it's been round: {far}");
    a.send(keys(Key::SHIFT)).unwrap();
    for _ in 0..45 {
        server.tick();
    }
    assert!(server.physics.speed(body) < 3.0);
}

/// Points are thrown by hand, but not while something's on them.
#[test]
fn points_are_not_thrown_under_a_cart() {
    let mut server = Server::new(1, None);
    let at = high(&server);
    let a = join(&mut server, at);
    server.tick();
    let points = lay(&mut server, at);
    let set = |s: &Server| s.world.find(&s.reg, points.key()).is_some();
    assert!(server.toggle(WireBrick::new(&points)) && !set(&server));
    let other = power::flipped(&server.reg, &points).unwrap();
    assert!(server.toggle(WireBrick::new(&other)) && set(&server));
    let b = server.reach(&points);
    let middle = (b.min + b.max).as_dvec3() / 2.0;
    stand(&mut server, "wagon", middle.with_y(at.y));
    server.tick();
    drain(&a);
    assert!(!server.toggle(WireBrick::new(&points)) && set(&server));
}

/// Set down in the world with G, a minecart stands on the track, and goes on
/// from there once it's boarded again.
#[test]
fn a_cart_set_down_on_its_track_goes_on_from_there() {
    let mut server = Server::new(1, None);
    let at = high(&server);
    let a = join(&mut server, at);
    server.tick();
    lay(&mut server, at);
    let on = at + DVec3::Z * 507.0;
    let (k, _) = stand(&mut server, "minecart", on);
    let id = server.constructs[k].id;
    for _ in 0..60 {
        server.tick();
    }
    let landed = settle(&mut server, &a, id, on);
    assert!(!landed.is_empty());
    let seat = server.reg.by_name("seat_2x2").unwrap();
    let seat = landed
        .iter()
        .find(|b| b.brick(&server.reg).unwrap().kind.shape == seat);
    a.send(ClientMsg::Board(*seat.unwrap())).unwrap();
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(server.constructs.len(), 1);
    let c = &server.constructs[0];
    let (p, n) = (server.physics.pose(c.body).0, c.bricks.len());
    assert_eq!(n, landed.len(), "the track isn't part of it");
    assert_eq!(server.physics.on_rails(c.body), 4, "{p}");
}

/// What trains cost a tick, each a minecart with four wagons going round a
/// loop of its own:
///
/// cargo test --release -p brickstead-server what_trains_cost -- --ignored --nocapture
#[test]
#[ignore]
fn what_trains_cost() {
    for n in [0, 1, 20] {
        let mut server = Server::new(1, None);
        server.work_ahead();
        let at = high(&server);
        let ends: Vec<_> = (0..n.max(1)).map(|_| join(&mut server, at)).collect();
        server.tick();
        for (k, a) in ends.iter().enumerate() {
            let at = at + DVec3::new((k % 5) as f64 * 1000.0, 0.0, (k / 5) as f64 * 2000.0);
            lay(&mut server, at);
            if n > 0 {
                train(&mut server, a, at, 4);
                a.send(ClientMsg::Drive(Input::keys(Key::W.bit()))).unwrap();
            }
        }
        time(
            &format!("{n} trains of five"),
            &mut server,
            &ends,
            |_, _| {},
        );
        let on = |c: &crate::constructs::Construct| server.physics.on_rails(c.body) == 4;
        assert!(server.constructs.iter().all(on));
        let fast = server
            .constructs
            .iter()
            .map(|c| server.physics.speed(c.body));
        println!(
            "slowest at {:.0} units a second",
            fast.fold(f64::MAX, f64::min)
        );
    }
}

/// Writes a world with a loop, a minecart and wagons by the spawn to
/// `$BRICKSTEAD_SAVES/seed-<BRICKSTEAD_SEED>` (default 2), to look at. It
/// won't touch a world that's already there.
#[test]
#[ignore]
fn railway_world() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let seed = std::env::var("BRICKSTEAD_SEED").map_or(2, |s| s.parse().unwrap());
    let dir = root.join(format!("seed-{seed}"));
    assert!(!dir.exists(), "{} is already there", dir.display());
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    let at = high(&server) - DVec3::Y * 800.0;
    let a = join(&mut server, at);
    server.tick();
    lay(&mut server, at);
    train(&mut server, &a, at, 2);
    a.send(ClientMsg::Drive(Input::keys(Key::W.bit()))).unwrap();
    for _ in 0..75 {
        server.tick();
    }
    a.send(ClientMsg::Leave).unwrap();
    for _ in 0..90 {
        server.tick();
    }
    for c in &server.constructs {
        println!("{} at {}", c.id, server.physics.pose(c.body).0);
    }
    println!("loop from {at}");
    server.save();
    let about = format!("name=Railway (seed {seed})\nseed={seed}\n");
    std::fs::write(dir.join("world.txt"), about).unwrap();
}

/// The minecart that waits at a generated station is driven by who gets in all
/// the way to the other city, over bridges, up and down ramps and round a
/// bend, on what its batteries came with; and from then on it's theirs.
#[test]
fn the_cart_at_a_station_goes_to_the_next_city() {
    // (Two lines: one with ramps and bridges, the other with a bend as well.)
    let lines = [
        (
            99,
            DVec3::new(-67200.0, 0.0, 34400.0),
            DVec3::new(-67200.0, 0.0, 47200.0),
        ),
        (
            1,
            DVec3::new(-32000.0, 0.0, -42400.0),
            DVec3::new(-23210.0, 0.0, -40010.0),
        ),
    ];
    for (seed, from, to) in lines {
        let mut server = Server::new(seed, None);
        let carts = [from, to].map(|at| {
            let round = |v: f64| (v as i64 - 400, v as i64 + 400);
            let mut all = server.wg.berths(&server.reg, round(at.x), round(at.z));
            assert_eq!(all.len(), 1, "a minecart by {at}");
            all.remove(0)
        });
        let stud = UNITS_PER_STUD as i64;
        let middle = |b: &brickstead_worldgen::Berth| {
            let y = b.bricks[0].pos.y;
            I64Vec3::new(b.at.0 * stud, y, b.at.1 * stud).as_dvec3()
        };
        let [start, end] = carts.each_ref().map(middle);
        server.berths.on = true;
        let a = join(&mut server, start + DVec3::Y * 80.0);
        for _ in 0..60 {
            server.tick();
            drain(&a);
        }
        let waiting = |s: &Server| {
            s.constructs
                .iter()
                .position(|c| c.berth == Some(carts[0].at))
        };
        let k = waiting(&server).expect("it's put out");
        let (id, body) = (server.constructs[k].id, server.constructs[k].body);
        assert_eq!(server.physics.on_rails(body), 4);
        let parked = server.physics.pose(body).0;
        assert!(parked.distance(start) < 60.0, "{parked} from {start}");
        let seat = (server.constructs[k].bricks.iter())
            .find(|b| (server.reg.get(b.kind.shape)).is_some_and(|s| s.is_seat()))
            .map(WireBrick::new)
            .expect("a seat");
        a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
        a.send(ClientMsg::Drive(Input::keys(Key::W.bit()))).unwrap();
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        let mut there = false;
        for t in 0..TICK_HZ * 120 {
            server.tick();
            drain(&a);
            let p = server.physics.pose(body).0;
            (low, high) = (low.min(p.y), high.max(p.y));
            assert_eq!(server.physics.on_rails(body), 4, "tick {t}: {p}");
            if t % 10 == 0 {
                a.send(ClientMsg::Position(p + DVec3::Y * 50.0)).unwrap();
            }
            // (There another waits.)
            there = p.with_y(0.0).distance(end.with_y(0.0)) < 400.0;
            if there {
                break;
            }
        }
        let p = server.physics.pose(body).0;
        assert!(there, "seed {seed}: it's at {p}, going to {end}");
        assert!(high - low > 90.0, "up and down: {low} to {high}");
        assert!(waiting(&server).is_none(), "it's theirs");
    }
}

/// Whichever way it's set down, W is the way its seat faces, and S is back.
#[test]
fn a_minecart_goes_the_way_it_faces() {
    use brickstead_common::craft::Craft;
    let all = [Dir::NegZ, Dir::PosX, Dir::PosZ, Dir::NegX];
    let ways = all.into_iter().flat_map(|d| [(d, Key::W), (d, Key::S)]);
    for (dir, key) in ways {
        let mut server = Server::new(1, None);
        let at = high(&server);
        let a = join(&mut server, at);
        server.tick();
        let to = dir.vec().as_dvec3();
        let mut end = Way {
            at: at - to * 800.0,
            along: to,
        };
        for _ in 0..10 {
            let piece = (Rail::Straight, Rail::Straight.lines()[0], false);
            let colour = brickstead_common::colour::BROWN;
            let (mut b, next) = rail::laid(&server.reg, piece, colour, end).unwrap();
            b.flags = BrickFlags::NATURAL;
            let reach = server.reach(&b);
            server.load_around(reach);
            let placed = server.world.place(&server.reg, b).expect("room");
            server.touched(placed.section);
            end = next;
        }
        let k = ready::NAMES.iter().position(|n| *n == "minecart").unwrap();
        let (_, bricks, cables, _) = ready::vehicles(&server.reg, I64Vec3::ZERO).swap_remove(k);
        let cart = Craft::new(&bricks, &cables);
        let cart = cart.set_at(&server.reg, at, facing(dir)).unwrap();
        let bricks: Vec<_> = (cart.bricks.iter())
            .filter_map(|b| b.brick(&server.reg))
            .collect();
        let seat = (bricks.iter())
            .find(|b| (server.reg.get(b.kind.shape)).is_some_and(|s| s.is_seat()))
            .copied()
            .unwrap();
        let k = server.add_construct(bricks, cart.cables, Default::default(), None);
        let (id, body) = (server.constructs[k].id, server.constructs[k].body);
        a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
        let seat = WireBrick::new(&seat);
        a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
        a.send(ClientMsg::Drive(Input::keys(key.bit()))).unwrap();
        for _ in 0..30 {
            server.tick();
            drain(&a);
        }
        let gone = (server.physics.pose(body).0 - at).dot(to);
        let gone = if key == Key::W { gone } else { -gone };
        assert!(gone > 50.0, "{dir:?}, {key:?}: {gone}");
    }
}
