//! Boats tied up at jetties.

use super::*;

/// A harbour town's jetties (seed 55), where someone reported its boats
/// standing on posts.
const HARBOUR: DVec3 = DVec3::new(-117526.0, -58.0, 279672.0);

/// A city's port, with cargo ships at its piers, and its seed.
const PORT: (u64, DVec3) = (154415763, DVec3::new(-9329.0, -13.0, 129776.0));

/// How many bricks at least a ship has.
const SHIP: usize = 100;

/// A server with boats at `HARBOUR`, and someone there to see them.
fn harbour(saves: Option<Box<dyn Saves>>) -> (Server, ClientEnd) {
    boats_at((55, HARBOUR), saves)
}

/// The same anywhere.
fn boats_at((seed, at): (u64, DVec3), saves: Option<Box<dyn Saves>>) -> (Server, ClientEnd) {
    let mut server = Server::new(seed, saves);
    server.berths.on = true;
    let a = join(&mut server, at);
    wait_for_boats(&mut server, &a);
    (server, a)
}

/// Tick until the boats round `HARBOUR` are out, or away.
fn wait_for_boats(server: &mut Server, a: &ClientEnd) -> Vec<ServerMsg> {
    let mut msgs = Vec::new();
    for _ in 0..berths::INTERVAL * 4 {
        server.tick();
        msgs.extend(drain(a));
    }
    msgs
}

/// The berths whose boats lie there now, in order.
fn at_berths(server: &Server) -> Vec<(i64, i64)> {
    let mut all: Vec<_> = server.constructs.iter().filter_map(|c| c.berth).collect();
    all.sort_unstable();
    all
}

/// How the boats `at` a place fare in `weather` for a minute and a half, of
/// those with as many `bricks`: how upright the worst of them stays (1 is
/// quite), how far the furthest gets, and how much further than its rope lets
/// it (units).
fn moored(
    weather: brickstead_common::weather::Weather,
    at: (u64, DVec3),
    bricks: std::ops::Range<usize>,
) -> (f64, f64, f64) {
    let (mut server, a) = boats_at(at, None);
    server.forced = Some((weather.into(), u64::MAX));
    let start: HashMap<u32, DVec3> = (server.constructs.iter())
        .map(|c| (c.id, server.physics.pose(c.body).0))
        .collect();
    let of = |c: &&Construct| bricks.contains(&c.bricks.len());
    let count = server.constructs.iter().filter(of).count();
    assert!(count > 0, "{count} boats of {}", start.len());
    let (mut upright, mut far, mut over) = (1.0f64, 0.0f64, 0.0f64);
    let mut took = Vec::new();
    for _ in 0..TICK_HZ * 90 {
        let began = std::time::Instant::now();
        server.tick();
        took.push(began.elapsed().as_secs_f64() * 1e3);
        drain(&a);
        assert_eq!(server.constructs.len(), start.len(), "none lost");
        for c in server.constructs.iter().filter(of) {
            let (at, rot) = server.physics.pose(c.body);
            upright = upright.min((rot * DVec3::Y).y);
            far = far.max((at - start[&c.id]).with_y(0.0).length());
            for t in berths::ties(&c.ropes, c.centre) {
                over = over.max((at + rot * t.at).distance(t.to) - t.length);
            }
        }
    }
    took.sort_by(f64::total_cmp);
    eprintln!(
        "{weather:?}: {count} of {} boats, a tick takes {:.2} ms (at worst {:.1}); up {upright:.3}, {far:.0} off, ropes {over:.1} over",
        start.len(),
        took[took.len() / 2],
        took[took.len() - 1],
    );
    (upright, far, over)
}

/// Boats at jetties ride the swell on their ropes: upright, near where they
/// were put, and even a storm neither tips them over nor pulls them loose.
#[test]
fn harbour_boats_float_upright_and_stay_moored() {
    use brickstead_common::weather::Weather;
    let (upright, far, over) = moored(Weather::Clear, (55, HARBOUR), 0..SHIP);
    assert!(upright > 0.93 && far < 60.0 && over < 5.0);
    let (upright, far, over) = moored(Weather::Storm, (55, HARBOUR), 0..SHIP);
    assert!(upright > 0.4 && far < 160.0 && over < 10.0);
}

/// So do cargo ships at a city's piers, hardly leaning.
#[test]
fn ships_lie_at_their_piers_in_any_weather() {
    use brickstead_common::weather::Weather;
    let (upright, far, over) = moored(Weather::Clear, PORT, SHIP..usize::MAX);
    assert!(upright > 0.995 && far < 30.0 && over < 5.0);
    let (upright, far, over) = moored(Weather::Storm, PORT, SHIP..usize::MAX);
    assert!(upright > 0.95 && far < 60.0 && over < 10.0);
}

/// On a calm sea boats at their berths rock only while somebody's near enough
/// to see it, and cost nothing else.
#[test]
fn boats_at_their_berths_lie_still_till_someone_comes() {
    use brickstead_common::weather::Weather;
    let (mut server, a) = harbour(None);
    let still = |s: &Server| {
        let mut all = s.constructs.iter();
        all.all(|c| s.physics.asleep(c.body))
    };
    let off = HARBOUR + DVec3::X * 1.8 * berths::ROCKS;
    for (weather, at, rests) in [
        (Weather::Clear, HARBOUR, false),
        (Weather::Clear, off, true),
        (Weather::Storm, off, false),
        (Weather::Clear, HARBOUR, false),
    ] {
        server.forced = Some((weather.into(), u64::MAX));
        a.send(ClientMsg::Position(at)).unwrap();
        wait_for_boats(&mut server, &a);
        assert!(server.constructs.len() >= 6);
        assert_eq!(still(&server), rests, "{weather:?}");
    }
}

/// Boats nobody has touched are put away once everyone's gone, not saved,
/// and there again (once each) for whoever comes next.
#[test]
fn untouched_harbour_boats_are_put_away_and_come_back() {
    let (dir, saves) = temp_saves("boats-away");
    let (mut server, a) = harbour(Some(saves()));
    let there = at_berths(&server);
    assert!(there.len() >= 6);
    a.send(ClientMsg::Position(HARBOUR + DVec3::X * 40_000.0))
        .unwrap();
    let msgs = wait_for_boats(&mut server, &a);
    assert!(at_berths(&server).iter().all(|b| !there.contains(b)));
    let gone = |m: &&ServerMsg| matches!(m, ServerMsg::ConstructGone { landed: None, .. });
    assert_eq!(msgs.iter().filter(gone).count(), there.len());
    a.send(ClientMsg::Position(HARBOUR)).unwrap();
    wait_for_boats(&mut server, &a);
    assert_eq!(at_berths(&server), there);
    drop((server, a));
    let (server, _a) = harbour(Some(saves()));
    assert_eq!(at_berths(&server), there);
    assert_eq!(server.constructs.len(), there.len());
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// A boat someone unties is theirs: it's saved, and its berth stays empty.
#[test]
fn a_boat_taken_from_its_berth_is_never_made_again() {
    let (dir, saves) = temp_saves("boats-taken");
    let (mut server, a) = harbour(Some(saves()));
    let there = at_berths(&server);
    let boat = &server.constructs[0];
    let (id, berth, ropes) = (boat.id, boat.berth.unwrap(), boat.ropes.clone());
    let at = server.physics.pose(boat.body).0;
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    for m in &ropes {
        a.send(ClientMsg::Untie { id, rope: m.rope }).unwrap();
    }
    server.tick();
    let last = drain(&a).into_iter().rev().find_map(|m| match m {
        ServerMsg::Moored { id: i, ropes } if i == id => Some(ropes),
        _ => None,
    });
    assert_eq!(last, Some(Vec::new()), "players are told");
    let left: Vec<_> = there.iter().copied().filter(|b| *b != berth).collect();
    wait_for_boats(&mut server, &a);
    assert_eq!(at_berths(&server), left);
    drop((server, a));

    let (server, _a) = harbour(Some(saves()));
    assert_eq!(at_berths(&server), left);
    let mine: Vec<_> = (server.constructs.iter())
        .filter(|c| c.berth.is_none())
        .collect();
    assert_eq!(mine.len(), 1, "the one taken's still there");
    assert_eq!((mine[0].id, mine[0].ropes.len()), (id, 0));
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Set into the world, a boat's bricks like any others: its berth's taken,
/// and stays so.
#[test]
fn a_boat_set_into_the_world_is_not_made_again() {
    let (mut server, a) = harbour(None);
    let boat = &server.constructs[0];
    let (id, berth, bricks) = (boat.id, boat.berth.unwrap(), boat.bricks.len());
    let (at, n) = (server.physics.pose(boat.body).0, server.constructs.len());
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    a.send(ClientMsg::Settle { id }).unwrap();
    server.tick();
    let placed = edits(&drain(&a))
        .into_iter()
        .filter(|(_, _, op)| matches!(op, EditOp::Place(_)))
        .count();
    assert_eq!(placed, bricks);
    wait_for_boats(&mut server, &a);
    assert_eq!(server.constructs.len(), n - 1);
    assert!(!at_berths(&server).contains(&berth));
}

/// With its bollard broken, a boat comes off that.
#[test]
fn breaking_a_bollard_lets_go_what_is_tied_to_it() {
    let (mut server, a) = harbour(None);
    let boat = &server.constructs[0];
    let (id, ropes) = (boat.id, boat.ropes.clone());
    let post = ropes[0].rope;
    let min = post.a() - I64Vec3::Y;
    let mut bollard = None;
    let at = WorldBox { min, max: min + 1 };
    server
        .world
        .query(&server.reg, at, |_, b| bollard = Some(b));
    let bollard = WireBrick::new(&bollard.expect("tied to something"));
    a.send(ClientMsg::Position(post.a().as_dvec3() + DVec3::Y * 100.0))
        .unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Remove(bollard))).unwrap();
    server.tick();
    let boat = server.constructs.iter().find(|c| c.id == id).unwrap();
    assert_eq!(boat.ropes, ropes[1..]);
    assert_eq!(boat.berth, None, "someone's");
}

/// Boats left floating where nobody is lie still, and cost next to nothing.
#[test]
fn a_loose_boat_far_from_everyone_is_held_still() {
    let (mut server, a) = harbour(None);
    let boat = &server.constructs[0];
    let (id, rope) = (boat.id, boat.ropes[0].rope);
    let at = server.physics.pose(boat.body).0;
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    a.send(ClientMsg::Untie { id, rope }).unwrap();
    wait_for_boats(&mut server, &a);
    a.send(ClientMsg::Position(HARBOUR + DVec3::X * 6000.0))
        .unwrap();
    wait_for_boats(&mut server, &a);
    let where_is = |s: &Server| {
        let c = s.constructs.iter().find(|c| c.id == id).unwrap();
        (s.physics.pose(c.body), s.physics.asleep(c.body))
    };
    let before = where_is(&server);
    assert!(before.1);
    let mut took = Vec::new();
    for _ in 0..TICK_HZ {
        let began = std::time::Instant::now();
        server.step_constructs();
        took.push(began.elapsed().as_secs_f64() * 1e6);
        drain(&a);
    }
    took.sort_by(f64::total_cmp);
    eprintln!("stepping it takes {:.1} us", took[took.len() / 2]);
    assert_eq!(where_is(&server), before);
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    wait_for_boats(&mut server, &a);
    let after = where_is(&server);
    assert!(!after.1 && after.0 != before.0, "afloat again");
}

/// What a tick costs where boats lie, in clear weather, with all of them,
/// without the ships, with none, and with all of them and nobody near:
/// `cargo test --release -p brickstead-server what_harbours_cost --
/// --ignored --nocapture`.
#[test]
#[ignore]
fn what_harbours_cost() {
    use brickstead_common::weather::Weather;
    for (what, at) in [("harbour", (55, HARBOUR)), ("port", PORT)] {
        for (most, off) in [(usize::MAX, 0.0), (SHIP, 0.0), (0, 0.0), (usize::MAX, 2.2)] {
            let (mut server, a) = boats_at(at, None);
            server.forced = Some((Weather::Clear.into(), u64::MAX));
            server.berths.on = false;
            for k in (0..server.constructs.len()).rev() {
                if server.constructs[k].bricks.len() >= most {
                    let c = server.constructs.remove(k);
                    server.take_away(&c);
                }
            }
            a.send(ClientMsg::Position(at.1 + DVec3::X * off * berths::ROCKS))
                .unwrap();
            let mut took = Vec::new();
            for t in 0..TICK_HZ * 40 {
                let began = std::time::Instant::now();
                server.tick();
                if t > TICK_HZ * 10 {
                    took.push(began.elapsed().as_secs_f64() * 1e3);
                }
                drain(&a);
            }
            took.sort_by(f64::total_cmp);
            let asleep = (server.constructs.iter())
                .filter(|c| server.physics.asleep(c.body))
                .count();
            eprintln!(
                "{what}: {} boats ({asleep} still), a tick {:.2} ms (at worst {:.1})",
                server.constructs.len(),
                took[took.len() / 2],
                took[took.len() - 1],
            );
        }
    }
}

/// Somebody by the hangar of an airstrip, and the jet in it (its index).
fn by_a_hangar() -> (Server, ClientEnd, brickstead_worldgen::towns::Town, usize) {
    use brickstead_worldgen::towns;
    let seed = 55;
    let mut server = Server::new(seed, None);
    let strip = (0..40i64)
        .flat_map(|r| (-r..=r).flat_map(move |x| (-r..=r).map(move |z| (x, z))))
        .find_map(|(x, z)| {
            let t = towns::town(seed, x, z);
            let t = t.as_ref().as_ref()?;
            (t.kind == towns::Kind::Airstrip).then(|| t.clone())
        })
        .expect("an airstrip");
    let square = |v: i64| (v, v + strip.size);
    let berth = (server
        .wg
        .berths(&server.reg, square(strip.x0), square(strip.z0)))
    .remove(0);
    let stud = UNITS_PER_STUD as i64;
    let at = I64Vec3::new(berth.at.0 * stud, strip.ground + 120, berth.at.1 * stud);
    server.berths.on = true;
    let a = join(&mut server, at.as_dvec3());
    wait_for_boats(&mut server, &a);
    let k = (server
        .constructs
        .iter()
        .position(|c| c.berth == Some(berth.at)))
    .expect("a jet in the hangar");
    (server, a, strip, k)
}

/// A jet stands in every airstrip's hangar, still and in one piece; whoever
/// gets in flies it, and from then on it's theirs: another isn't put there.
#[test]
fn the_jet_in_a_hangar_can_be_flown_out() {
    use brickstead_common::power::{Input, Key};
    let (mut server, a, _, k) = by_a_hangar();
    let berth = server.constructs[k].berth.unwrap();
    let whole = server.constructs[k].bricks.len();
    let jet = |s: &Server| s.constructs.iter().position(|c| c.berth == Some(berth));
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let parked = server.physics.pose(body).0;
    for _ in 0..TICK_HZ * 5 {
        server.tick();
    }
    let still = server.physics.pose(body).0;
    assert!(still.distance(parked) < 5.0, "{parked} to {still}");
    let k = jet(&server).expect("still there");
    let count = server.constructs[k].bricks.len();
    assert_eq!(count, whole);
    let seat = (server.constructs[k].bricks.iter())
        .find(|b| (server.reg.get(b.kind.shape)).is_some_and(|s| s.is_seat()))
        .map(WireBrick::new)
        .expect("a seat");
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let bits = Key::W.bit();
    a.send(ClientMsg::Drive(Input::keys(bits))).unwrap();
    for _ in 0..TICK_HZ * 2 {
        server.tick();
    }
    let out = server.physics.pose(body).0 - parked;
    assert!(out.with_y(0.0).length() > 300.0, "it goes: {out}");
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    assert_eq!(
        (c.berth, c.bricks.len()),
        (None, count),
        "theirs, and whole"
    );
    assert_eq!(server.berths.taken(), [berth]);
    wait_for_boats(&mut server, &a);
    assert!(jet(&server).is_none(), "no other in its place");
}

/// Taxied from its hangar round to the end of the runway, clear of the lamps
/// along it, the jet gets off on what its battery came with.
#[test]
fn the_jet_in_a_hangar_has_power_to_fly() {
    use brickstead_common::power::{Input, Key};
    let (mut server, a, strip, k) = by_a_hangar();
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let seat = (server.constructs[k].bricks.iter())
        .find(|b| (server.reg.get(b.kind.shape)).is_some_and(|s| s.is_seat()))
        .copied()
        .unwrap();
    // (Its bricks lie as it stands: their way ahead is the hangar's.)
    let nose = seat.orient.apply_dir(Dir::NegZ).vec().as_dvec3();
    let along = if nose.x == 0.0 { DVec3::X } else { DVec3::Z };
    let corner = DVec3::new(strip.x0 as f64, 0.0, strip.z0 as f64);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let start = server.physics.pose(body).0.y;
    // By studs along the runway and across it.
    let mut ways = vec![(96.0, 110.0), (32.0, 114.0), (22.0, 160.0), (900.0, 166.0)];
    ways.reverse();
    let mut highest = start;
    for _ in 0..TICK_HZ * 60 {
        let (at, rot) = server.physics.pose(body);
        highest = highest.max(at.y);
        let moves = server.physics.motion_of(body);
        let speed = moves.speed.length();
        let (faces, from) = (rot * nose, (at - corner) / UNITS_PER_STUD as f64);
        let &(mut i, j) = ways.last().unwrap();
        if ways.len() == 1 {
            // Along the middle of the runway, not just to its far end: there
            // are lamps at its edges.
            i = from.dot(along) + 40.0;
        }
        let to = along * (i - from.dot(along)) + nose * (j - from.dot(nose));
        if to.length() < 8.0 {
            ways.pop();
            continue;
        }
        // (Letting go before it's in line, as it turns on for a bit.)
        let off = faces.cross(to.normalize()).y - 0.3 * moves.spin.y as f64;
        let ahead = faces.dot(to.normalize()) > 0.9;
        let runs = ways.len() == 1 && ahead;
        let mut keys = 0;
        if off.abs() > if runs { 0.12 } else { 0.05 } {
            keys |= if off > 0.0 {
                Key::A.bit()
            } else {
                Key::D.bit()
            };
        }
        if runs || ahead && speed < 1.5 {
            keys |= Key::W.bit();
        } else if speed > 2.0 {
            keys |= Key::S.bit();
        }
        if runs && speed > 8.0 {
            keys |= Key::SPACE.bit();
        }
        a.send(ClientMsg::Drive(Input::keys(keys))).unwrap();
        server.tick();
        if highest > start + 300.0 {
            break;
        }
    }
    assert!(highest > start + 300.0, "it flies: {start} to {highest}");
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    let left = c.fills_now().values().copied().fold(1.0, f32::min);
    assert!(left > 0.5, "with power left: {left}");
}
