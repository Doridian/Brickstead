//! Overturned vehicles, and setting them upright.

use glam::DQuat;
use superbrick_common::power::Key;

use super::showroom::vehicles;
use super::*;

/// A server with a showroom vehicle on a floor high over the land, the
/// floor's top at the height given back; and somebody a little way off.
struct Scene {
    server: Server,
    a: ClientEnd,
    id: u32,
    seat: Brick,
    top: i64,
    /// Where the floor's middle is, over (0, 0, 0).
    mid: I64Vec3,
}

fn natural(server: &mut Server, name: &str, at: I64Vec3) {
    let green = superbrick_common::colour::GREEN;
    put_piece(server, name, green, Default::default(), at, true);
}

/// With vehicle `k`, turned by `rot`.
fn scene(k: usize, rot: DQuat) -> Scene {
    scene_at(I64Vec3::ZERO, k, rot)
}

/// The same with its middle over `mid`.
fn scene_at(mid: I64Vec3, k: usize, rot: DQuat) -> Scene {
    let mut server = Server::new(1, None);
    let floor = mid.with_y(server.wg.surface_height(mid.x, mid.z) + 1500);
    for x in -6..6 {
        for z in -6..6 {
            natural(&mut server, "plate_6x6", floor + I64Vec3::new(x, 0, z) * 60);
        }
    }
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) = vehicles(&reg, floor + I64Vec3::Y * 300).swap_remove(k);
    for b in &bricks {
        server.world.place(&reg, *b).expect("room");
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let top = floor.y + 4;
    server
        .physics
        .place_asleep(body, mid.with_y(top + 200).as_dvec3(), rot);
    // Down onto the floor as it's turned.
    let low = server.physics.bounds(body).min.y - top - 1;
    let at = mid.with_y(top + 200 - low).as_dvec3();
    server.physics.place_asleep(body, at, rot);
    server.physics.wake(body);
    let by = mid.with_y(top) + I64Vec3::new(0, 50, 250);
    let a = join(&mut server, by.as_dvec3());
    let mut s = Scene {
        server,
        a,
        id,
        seat,
        top,
        mid,
    };
    s.lay(rot);
    s.server.physics.wake(body);
    s.run(90);
    drain(&s.a);
    s
}

impl Scene {
    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.server.tick();
        }
    }

    fn pose(&self) -> (DVec3, DQuat) {
        self.server.physics.pose(self.body())
    }

    fn body(&self) -> crate::physics::BodyId {
        let c = self.server.constructs.iter().find(|c| c.id == self.id);
        c.expect("it's loose").body
    }

    /// Have it lie on the floor turned by `rot`, asleep.
    fn lay(&mut self, rot: DQuat) {
        let (body, top) = (self.body(), self.top);
        let physics = &mut self.server.physics;
        let high = self.mid.with_y(top + 200).as_dvec3();
        physics.place_asleep(body, high, rot);
        let down = (physics.bounds(body).min.y - top - 1) as f64;
        physics.place_asleep(body, high - DVec3::Y * down, rot);
    }

    fn up(&self) -> f64 {
        (self.pose().1 * DVec3::Y).y
    }

    /// Press E on its seat: whether that has them in it, and what's said.
    /// (Long after the last time.)
    fn press(&mut self) -> (bool, String) {
        self.server.clients[0].righted = None;
        let (id, seat) = (self.id, WireBrick::new(&self.seat));
        self.a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
        self.answer().1
    }

    fn answer(&mut self) -> (Vec<ServerMsg>, (bool, String)) {
        self.server.tick();
        let all = drain(&self.a);
        let riding = all.iter().any(|m| matches!(m, ServerMsg::Riding(Some(_))));
        let said = (all.iter())
            .filter_map(|m| match m {
                ServerMsg::Chat(t) => Some(t.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("; ");
        (all, (riding, said))
    }

    /// Lay a wall or a roof of the world's own plates: `n` one over another
    /// from `at` over the floor's middle, each 60 units square.
    fn pile(&mut self, at: I64Vec3, n: i64) {
        let from = self.mid + at.with_y(at.y + self.top);
        for k in 0..n {
            natural(&mut self.server, "plate_6x6", from + I64Vec3::Y * 4 * k);
        }
    }
}

const SIDE: f64 = std::f64::consts::FRAC_PI_2;

/// How far apart two headings are (radians).
fn turned(a: DVec3, b: DVec3) -> f64 {
    a.with_y(0.0).angle_between(b.with_y(0.0))
}

#[test]
fn an_overturned_buggy_is_set_upright_and_then_driven() {
    let yaw = DQuat::from_rotation_y(0.4);
    let over = [
        ("its left side", DQuat::from_rotation_z(SIDE)),
        ("its right side", DQuat::from_rotation_z(-SIDE)),
        ("its roof", DQuat::from_rotation_z(2.0 * SIDE)),
        ("its nose", DQuat::from_rotation_x(-SIDE)),
    ];
    for (on, rot) in over {
        let mut s = scene(1, yaw * rot);
        if s.up() > 0.5 {
            // (It rolled back onto its wheels: caught just before.)
            s.lay(yaw * rot);
        }
        assert!(s.up() < 0.5, "it lies on {on}");
        let (was, lay) = s.pose();
        let (riding, said) = s.press();
        assert!(!riding && said.contains("upright"), "{on}: {said}");
        let (at, rot) = s.pose();
        assert!(s.up() > 0.99, "{on}: {rot}");
        assert!(
            (at - was).with_y(0.0).length() < 100.0,
            "{on}: where it was"
        );
        if (lay * DVec3::NEG_Z).y.abs() < 0.3 {
            let off = turned(lay * DVec3::NEG_Z, rot * DVec3::NEG_Z);
            assert!(off < 0.1, "{on}: heads as it did, not {off} off");
        }
        // It wasn't thrown, and stays.
        s.run(60);
        let (rests, _) = s.pose();
        assert!(rests.distance(at) < 6.0, "{on}: {at}, then {rests}");
        assert!(s.up() > 0.99, "{on}");
        // Nobody's in it till they press again; then it goes.
        assert!(s.press().0, "{on}: in");
        let input = superbrick_common::power::Input::keys(Key::W.bit());
        s.a.send(ClientMsg::Drive(input)).unwrap();
        s.run(60);
        assert!(s.pose().0.distance(rests) > 200.0, "{on}: it drives");
    }
}

/// A way from the middle of the world too, and 100 km out: on the floor, and
/// not in a wall beside it.
#[test]
fn it_is_set_upright_wherever_it_lies() {
    for mid in [(420, -780), (-30_000, 45_000), (10_000_000, -10_000_000)] {
        let mid = I64Vec3::new(mid.0, 0, mid.1);
        for wall in [false, true] {
            let mut s = scene_at(mid, 1, DQuat::from_rotation_z(SIDE));
            let body = s.body();
            let edge = s.server.physics.bounds(body).max.x - mid.x;
            let edge = edge + 10 - edge.rem_euclid(10);
            for z in (-4..4).filter(|_| wall) {
                s.pile(I64Vec3::new(edge, 0, z * 60), 60);
            }
            let was = s.pose().0;
            let (riding, said) = s.press();
            assert!(!riding && said.contains("press E again"), "{mid}: {said}");
            s.run(30);
            assert!(s.up() > 0.99, "{mid}");
            assert!(s.pose().0.distance(was) < 100.0, "{mid}: where it was");
            let bounds = s.server.physics.bounds(body);
            let low = bounds.min.y - s.top;
            assert!((-2..6).contains(&low), "{mid}: {low} over the floor");
            assert!(!wall || bounds.max.x <= mid.x + edge + 1, "{mid}: in it");
        }
    }
}

#[test]
fn every_vehicle_can_be_set_upright() {
    for k in 0..4 {
        let mut s = scene(k, DQuat::from_rotation_z(2.0 * SIDE));
        if s.up() > 0.5 {
            s.lay(DQuat::from_rotation_z(2.0 * SIDE));
        }
        let (riding, said) = s.press();
        assert!(!riding && said.contains("press E again"), "{k}: {said}");
        s.run(60);
        assert!(s.up() > 0.95, "{k}");
        assert!(s.press().0, "{k}");
    }
}

/// As steep as wheels hold on and a bit more.
#[test]
fn one_that_only_leans_is_boarded_as_ever() {
    let mut s = scene(1, DQuat::IDENTITY);
    let body = s.body();
    let (at, _) = s.server.physics.pose(body);
    let lean = DQuat::from_rotation_x(50f64.to_radians());
    s.server.physics.place_asleep(body, at, lean);
    assert!(s.press().0, "in at once");
}

#[test]
fn whats_only_a_seat_and_bricks_is_boarded_as_ever() {
    let mut s = scene(1, DQuat::IDENTITY);
    let reg = ShapeRegistry::builtin();
    let id = Orientation::IDENTITY;
    let at = I64Vec3::new(120, s.top + 40, 120);
    let red = superbrick_common::colour::RED;
    s.seat = piece(&reg, "seat_2x2", red, id, at + I64Vec3::Y * 12);
    let bricks = vec![piece(&reg, "brick_2x2", red, id, at), s.seat];
    let k = s.server.lift_out(bricks, None);
    s.id = s.server.constructs[k].id;
    let body = s.server.constructs[k].body;
    let over = DQuat::from_rotation_z(SIDE);
    s.server.physics.place_asleep(body, at.as_dvec3(), over);
    assert!(s.press().0);
}

/// A mast on a wheel, lying under a roof lower than it's high: it isn't put
/// through that, nor on top.
#[test]
fn it_isnt_put_through_a_roof() {
    let mut s = scene(1, DQuat::IDENTITY);
    let reg = ShapeRegistry::builtin();
    let old = s.server.constructs.remove(0);
    s.server.physics.remove_body(old.body);
    let red = superbrick_common::colour::RED;
    let at = |y: i64| I64Vec3::new(0, s.top + 400 + y, 0);
    let mut bricks: Vec<Brick> = (0..10)
        .map(|k| piece(&reg, "brick_2x2", red, Orientation::IDENTITY, at(12 * k)))
        .collect();
    let seat = piece(&reg, "seat_2x2", red, Orientation::IDENTITY, at(120));
    let wheel = piece(&reg, "wheel", red, Orientation::IDENTITY, at(-60));
    bricks.extend([seat, wheel]);
    let k = s.server.lift_out(bricks, None);
    (s.id, s.seat) = (s.server.constructs[k].id, seat);
    let over = DQuat::from_rotation_z(SIDE);
    s.lay(over);
    for x in -5..5 {
        for z in -5..5 {
            s.pile(I64Vec3::new(x * 60, 80, z * 60), 1);
        }
    }
    s.a.send(ClientMsg::Position(DVec3::new(
        0.0,
        s.top as f64 + 50.0,
        250.0,
    )))
    .unwrap();
    s.server.tick();
    let was = s.pose().0;
    let (riding, said) = s.press();
    assert!(!riding && said.contains("no room"), "{said}");
    assert!(s.pose().0.distance(was) < 5.0 && s.up() < 0.5);
    // With no roof there it's stood up.
    let mut open = Vec::new();
    let above = WorldBox {
        min: I64Vec3::new(-300, s.top + 81, -300),
        max: I64Vec3::new(300, s.top + 83, 300),
    };
    s.server.world.query(&reg, above, |r, _| open.push(r));
    assert_eq!(open.len(), 100);
    for r in open {
        s.server.world.remove(&reg, r);
    }
    let said = s.press().1;
    assert!(said.contains("press E again"), "{said}");
    assert!(s.up() > 0.9);
}

/// On its side by a wall it's set down a little off, on its own side of it.
#[test]
fn by_a_wall_it_stands_up_beside_it() {
    let mut s = scene(1, DQuat::from_rotation_z(SIDE));
    let body = s.body();
    let edge = s.server.physics.bounds(body).max.x;
    let wall = edge + 10 - edge.rem_euclid(10);
    for z in -4..4 {
        s.pile(I64Vec3::new(wall, 0, z * 60), 60);
    }
    let (riding, said) = s.press();
    assert!(!riding && said.contains("press E again"), "{said}");
    s.run(30);
    assert!(s.up() > 0.99);
    let bounds = s.server.physics.bounds(body);
    assert!(bounds.max.x <= wall + 1, "{bounds:?} by {wall}");
    assert!(bounds.min.y < s.top + 6, "on the floor, not up the wall");
}

/// Walled in as tightly as it lies, it's left.
#[test]
fn with_no_room_its_left_and_says_so() {
    let mut s = scene(1, DQuat::from_rotation_z(SIDE));
    let body = s.body();
    let b = s.server.physics.bounds(body);
    let (east, west) = (
        b.max.x + 10 - b.max.x.rem_euclid(10),
        b.min.x - b.min.x.rem_euclid(10) - 60,
    );
    for z in -4..4 {
        for x in [east, west] {
            s.pile(I64Vec3::new(x, 0, z * 60), 60);
        }
    }
    let was = s.pose().0;
    let (riding, said) = s.press();
    assert!(!riding && said.contains("no room"), "{said}");
    assert!(s.pose().0.distance(was) < 3.0);
    assert!(s.up() < 0.5);
}

/// It's never put on anybody.
#[test]
fn whoever_stands_there_is_in_the_way() {
    let mut s = scene(1, DQuat::from_rotation_z(2.0 * SIDE));
    let mut crowd = Vec::new();
    for x in -4..=4 {
        for z in -4..=4 {
            let feet = DVec3::new(x as f64 * 45.0, s.top as f64, z as f64 * 45.0);
            crowd.push(join(&mut s.server, feet + DVec3::Y * 50.0));
        }
    }
    s.server.tick();
    drain(&s.a);
    let (riding, said) = s.press();
    assert!(!riding && said.contains("somebody's in the way"), "{said}");
    assert!(s.up() < 0.5);
    for c in &crowd {
        c.send(ClientMsg::Position(DVec3::new(
            0.0,
            s.top as f64 + 50.0,
            300.0,
        )))
        .unwrap();
    }
    s.server.tick();
    drain(&s.a);
    assert!(s.press().1.contains("press E again"));
}

#[test]
fn one_still_tumbling_isnt_caught() {
    let mut s = scene(1, DQuat::from_rotation_z(SIDE));
    let body = s.body();
    s.server.physics.set_course(body, DVec3::X * 600.0);
    let (riding, said) = s.press();
    assert!(!riding && said.contains("lies still"), "{said}");
    assert!(s.up() < 0.5);
}

/// Tied up, it stays within its ropes.
#[test]
fn ropes_dont_throw_it() {
    use superbrick_common::cable::{CableKind, Mooring};
    let mut s = scene(1, DQuat::from_rotation_z(SIDE));
    let k = s.server.constructs.iter().position(|c| c.id == s.id);
    let k = k.unwrap();
    let c = &s.server.constructs[k];
    // From a stud on its seat's back, which is higher or lower once it
    // stands.
    let stud = (s.seat.pos + I64Vec3::new(5, 16, 15), Dir::PosY);
    let (at, rot) = s.server.physics.pose(c.body);
    let end = at + rot * (stud.0 - c.centre).as_dvec3();
    let post = (I64Vec3::new(200, s.top, 0), Dir::PosY);
    let rope = Cable::new(post, stud, CableKind::Rope, superbrick_common::colour::RED);
    let taut = post.0.as_dvec3().distance(end);
    for (length, goes) in [(taut * 0.5, false), (taut + 200.0, true)] {
        // (Only what `moor` keeps counts here: the rope is let go of by the
        // physics, or the short one would drag it off.)
        let length = length as f32;
        s.server.constructs[k].ropes = vec![Mooring { rope, length }];
        let (riding, said) = s.press();
        assert!(!riding);
        assert_eq!(said.contains("press E again"), goes, "{length}: {said}");
        assert!(goes || said.contains("tied up"), "{said}");
    }
}

/// Set into the world on its side with G, E on its seat has it out again
/// and upright, all of it, and it drives.
#[test]
fn one_set_down_on_its_side_is_set_upright_too() {
    let mut s = scene(1, DQuat::from_rotation_z(SIDE));
    let near = s.pose().0;
    let n = s.server.constructs[0].bricks.len();
    let placed = settle(&mut s.server, &s.a, s.id, near);
    assert_eq!(placed.len(), n);
    let shape = s.server.reg.by_name("seat_2x2").unwrap().0;
    let seat = *placed.iter().find(|w| w.shape == shape).unwrap();
    s.a.send(ClientMsg::Position(near + DVec3::new(0.0, 50.0, 200.0)))
        .unwrap();
    s.a.send(ClientMsg::Board(seat)).unwrap();
    let (msgs, (riding, said)) = s.answer();
    assert!(!riding && said.contains("press E again"), "{said}");
    // What's told last is what there is.
    let (id, bricks) = (msgs.iter().rev())
        .find_map(|m| match m {
            ServerMsg::ConstructSpawn { id, bricks, .. } => Some((*id, bricks.clone())),
            _ => None,
        })
        .expect("a construct");
    assert_eq!(bricks.len(), n, "all of it");
    s.id = id;
    let seat = *bricks.iter().find(|w| w.shape == shape).unwrap();
    s.seat = seat.brick(&s.server.reg).unwrap();
    assert_eq!(s.seat.orient.apply(IVec3::Y), IVec3::Y);
    s.run(60);
    assert!(s.up() > 0.99);
    let from = s.pose().0;
    assert!(s.press().0, "in");
    let input = superbrick_common::power::Input::keys(Key::W.bit());
    s.a.send(ClientMsg::Drive(input)).unwrap();
    s.run(60);
    assert!(s.pose().0.distance(from) > 200.0, "its wires came too");
}

/// On uneven ground it's put down over what's highest under it, not in it.
#[test]
fn on_steps_it_stands_on_the_highest_under_it() {
    let mut s = scene(1, DQuat::from_rotation_z(2.0 * SIDE));
    for z in -3..3 {
        s.pile(I64Vec3::new(60, 0, z * 60), 3);
    }
    let (_, said) = s.press();
    assert!(said.contains("press E again"), "{said}");
    let bottom = s.server.physics.bounds(s.body()).min.y;
    assert!((bottom - s.top - 12).abs() <= 2, "{bottom} over {}", s.top);
    s.run(60);
    assert!(s.up() > 0.9);
}

/// A capsized boat is set on the water, where it lies.
#[test]
fn a_capsized_boat_floats_the_right_way_up() {
    use superbrick_worldgen::SEA_LEVEL;
    let mut server = Server::new(1, None);
    let (x, z) = (-1900, -600);
    let a = join(&mut server, DVec3::new(x as f64, 100.0, z as f64 + 300.0));
    let reg = ShapeRegistry::builtin();
    let corner = I64Vec3::new(x, SEA_LEVEL + 400, z);
    let (_, bricks, _, seat) = vehicles(&reg, corner).swap_remove(0);
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let at = DVec3::new(x as f64, SEA_LEVEL as f64 + 40.0, z as f64);
    let over = DQuat::from_rotation_z(2.0 * SIDE);
    server.physics.place_asleep(body, at, over);
    server.physics.wake(body);
    for _ in 0..150 {
        server.tick();
    }
    let (was, rot) = server.physics.pose(body);
    assert!((rot * DVec3::Y).y < 0.5, "it stays capsized: {rot}");
    drain(&a);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    let (at, rot) = server.physics.pose(body);
    assert!((rot * DVec3::Y).y > 0.98, "{:?}", drain(&a));
    assert!((at - was).with_y(0.0).length() < 30.0);
    assert!(
        (at.y - SEA_LEVEL as f64).abs() < 100.0,
        "on the water: {at}"
    );
}

/// The buggy, and one of the biggest vehicles there can be, nowhere two
/// bricks side by side, on broken ground and tied too short to stand.
/// Looking for a place takes a while, and a game may ask as often as it likes.
#[test]
fn a_place_is_looked_for_once_however_often_its_asked_for() {
    let mut s = scene(1, DQuat::from_rotation_z(SIDE));
    let red = superbrick_common::colour::RED;
    let ends = [I64Vec3::Y * (s.top + 9000), s.seat.pos].map(|p| (p, Dir::PosY));
    let rope = Cable::new(ends[0], ends[1], cable::CableKind::Rope, red);
    let k = s.server.constructs.iter().position(|c| c.id == s.id);
    s.server.constructs[k.unwrap()].ropes = vec![cable::Mooring { rope, length: 0.0 }];
    let (id, seat) = (s.id, WireBrick::new(&s.seat));
    for _ in 0..20 {
        s.a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    }
    let (_, (_, said)) = s.answer();
    assert_eq!(said.matches("tied up").count(), 1, "{said}");
}

#[test]
#[ignore = "a measurement: run it in a release build"]
fn how_long_setting_upright_takes() {
    for big in [false, true] {
        let mut s = scene(1, DQuat::from_rotation_z(SIDE));
        if big {
            let reg = ShapeRegistry::builtin();
            let red = superbrick_common::colour::RED;
            let at = I64Vec3::new(0, s.top + 900, 0);
            let mut bricks: Vec<Brick> = (0..crate::driving::MAX_VEHICLE_BRICKS as i64 - 2)
                .map(|k| I64Vec3::new(k % 13 * 40, k / 169 * 24, k / 13 % 13 * 40))
                .map(|by| piece(&reg, "brick_1x1", red, Orientation::IDENTITY, at + by))
                .collect();
            let up = at + I64Vec3::Y * 400;
            s.seat = piece(&reg, "seat_2x2", red, Orientation::IDENTITY, up);
            let wheel = piece(
                &reg,
                "wheel",
                red,
                Orientation::IDENTITY,
                at - I64Vec3::Y * 60,
            );
            bricks.extend([s.seat, wheel]);
            let old = s.server.constructs.remove(0);
            s.server.physics.remove_body(old.body);
            let k = s.server.lift_out(bricks, None);
            s.id = s.server.constructs[k].id;
            s.lay(DQuat::from_rotation_z(SIDE));
        }
        for x in -6..6 {
            for z in -6..6 {
                if (x + z) % 2 == 0 {
                    s.pile(I64Vec3::new(x * 60, 400, z * 60), 4);
                    s.pile(I64Vec3::new(x * 60, 700, z * 60), 4);
                }
                s.pile(I64Vec3::new(x * 60, 100, z * 60), 1);
            }
        }
        // Tied far too short, so every place is tried and none will do.
        let red = superbrick_common::colour::RED;
        let ends = [I64Vec3::Y * (s.top + 9000), s.seat.pos].map(|p| (p, Dir::PosY));
        let rope = Cable::new(ends[0], ends[1], cable::CableKind::Rope, red);
        for _ in 0..5 {
            let k = s.server.constructs.iter().position(|c| c.id == s.id);
            let seat = s.seat;
            s.server.constructs[k.unwrap()].ropes = vec![cable::Mooring { rope, length: 0.0 }];
            s.server.clients[0].righted = None;
            let from = std::time::Instant::now();
            s.server.set_upright(0, k.unwrap(), &seat);
            eprintln!("big {big}: {:?}, up {}", from.elapsed(), s.up());
        }
    }
}
