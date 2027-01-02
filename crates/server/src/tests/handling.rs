//! How vehicles handle: how fast they get over what ground, whether they catch
//! on it, lean, shake and come to rest. Measures to take before and after a
//! change to how physics is solved (`how_vehicles_handle`).

use super::boating::{afloat, boat};
use super::hovering::press;
use super::showroom::vehicles;
use super::*;
use brickstead_common::craft::ready::NAMES;
use brickstead_common::power::Key;
use glam::DQuat;

/// What there is to drive over: how many plates high the ground is in each
/// square of 6 x 6 studs, `i` to the side and `j` ahead.
type Ground = fn(i64, i64) -> i64;

const GROUNDS: [(&str, Ground); 4] = [
    ("flat", |_, _| 0),
    // (No sine: any two numbers that don't go round together do.)
    ("rough", |i, j| {
        if j < 4 {
            0
        } else {
            (i * 7 + j * 5 + i * j) % 3
        }
    }),
    ("hill", |_, j| ((j - 4) * 2).max(0)),
    ("kerbs", |_, j| if j >= 5 && j % 5 == 0 { 2 } else { 0 }),
];

/// How something went.
#[derive(Default)]
struct Ran {
    was: Vec<(DVec3, DQuat)>,
}

impl Ran {
    fn run(&mut self, server: &mut Server, ticks: usize) {
        for _ in 0..ticks {
            server.tick();
            self.was
                .push(server.physics.pose(server.constructs[0].body));
        }
    }

    /// How far ahead, to the side and up it got; the fastest it went (units a
    /// second), and the most of that it lost in a tick; how much its going up
    /// and down changed from tick to tick; and how far it leant (degrees).
    fn did(&self) -> Did {
        let all = &self.was;
        let went = all[all.len() - 1].0 - all[0].0;
        let go: Vec<DVec3> = all.windows(2).map(|w| (w[1].0 - w[0].0) * 30.0).collect();
        let fast: Vec<f64> = go.iter().map(|v| v.with_y(0.0).length()).collect();
        let most = |of: &mut dyn Iterator<Item = f64>| of.fold(0.0, f64::max);
        let shake: f64 = go.windows(2).map(|w| (w[1].y - w[0].y).powi(2)).sum();
        let lean = |p: &(DVec3, DQuat)| (p.1 * DVec3::Y).y.clamp(-1.0, 1.0).acos();
        [
            -went.z,
            went.x,
            went.y,
            most(&mut fast.iter().copied()),
            most(&mut fast.windows(2).map(|w| w[0] - w[1])),
            (shake / go.len() as f64).sqrt(),
            most(&mut all.iter().map(lean)).to_degrees(),
        ]
    }
}

type Did = [f64; 7];

/// Print the middle and the furthest from it of each of what `all` did.
fn say(name: &str, all: &[Did]) {
    let what = ["ahead", "side", "up", "fastest", "lost", "shakes", "leans"];
    let mut line = format!("## {name:18}");
    for (k, what) in what.into_iter().enumerate() {
        let mut of: Vec<f64> = all.iter().map(|d| d[k]).collect();
        of.sort_by(f64::total_cmp);
        let (lo, mid, hi) = (of[0], of[of.len() / 2], of[of.len() - 1]);
        line += &format!(" {what} {mid:.1}");
        if of.len() > 1 {
            line += &format!(" ({lo:.1} to {hi:.1})");
        }
    }
    println!("{line}");
}

/// Ready vehicle `k` standing, going over `ground` for four seconds, and, where
/// it's flat, turning; and how long it took to rest then (ticks), and how far
/// it still went.
fn over(k: usize, ground: Ground, aside: i64) -> ([Did; 3], [f64; 2]) {
    let mut server = Server::new(1, None);
    let y = server.wg.surface_height(5, 5).div_euclid(4) * 4 + 600;
    let green = brickstead_common::colour::GREEN;
    let level = Orientation::IDENTITY;
    for i in -9..9 {
        for j in -5..40 {
            for n in 0..=ground(i + 9, j) {
                let at = I64Vec3::new(i * 60, y + 4 * n, -j * 60);
                put_piece(&mut server, "plate_6x6", green, level, at, true);
            }
        }
    }
    let at = I64Vec3::new(aside - 40, y + 4, 0);
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) = vehicles(&reg, at).swap_remove(k);
    let (_, id) = server.set_loose(&bricks, &cables, I64Vec3::ZERO, 1.0);
    let a = join(&mut server, at.as_dvec3() + DVec3::Y * 100.0);
    Ran::default().run(&mut server, 60);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let (mut stood, mut went, mut turned, mut stops) = Default::default();
    Ran::run(&mut stood, &mut server, 45);
    press(&a, &[Key::W]);
    Ran::run(&mut went, &mut server, 120);
    press(&a, &[Key::A]);
    Ran::run(&mut turned, &mut server, 20);
    a.send(ClientMsg::Leave).unwrap();
    Ran::run(&mut stops, &mut server, 1);
    let mut rest = 0;
    while !server.constructs[0].asleep && rest < 300 {
        stops.run(&mut server, 1);
        rest += 1;
    }
    let on = stops.was[0].0.distance(stops.was[stops.was.len() - 1].0);
    ([&stood, &went, &turned].map(Ran::did), [rest as f64, on])
}

/// The ready boat, and a raft with loose bricks on its deck in a storm.
fn at_sea() {
    let (mut server, a) = afloat(boat(), 1.0);
    let mut lies = Ran::default();
    lies.run(&mut server, 90);
    say("boat lies", &[lies.did()]);
    press(&a, &[Key::W]);
    let mut went = Ran::default();
    went.run(&mut server, 150);
    say("boat goes", &[went.did()]);
    let mut server = Server::new(1, None);
    server.forced = Some((Weather::Storm.into(), u64::MAX));
    let _a = join(&mut server, DVec3::new(3000.0, 0.0, -3000.0));
    let (_, body) = raft(&mut server, 3000, -3000);
    let mut lies = Ran::default();
    lies.run(&mut server, 120);
    let at = server.physics.pose(body).0;
    let reg = ShapeRegistry::builtin();
    let red = brickstead_common::colour::RED;
    for (x, z) in [(-20, -40), (10, -40), (-20, -10)] {
        let p = (at + DVec3::new(x as f64, 30.0, z as f64)).as_i64vec3();
        let b = piece(&reg, "brick_2x2", red, Default::default(), p);
        server.add_construct(vec![b], Vec::new(), Default::default(), None);
    }
    lies.run(&mut server, 45);
    let on = |server: &Server| -> Vec<DVec3> {
        let (at, rot) = server.physics.pose(body);
        let of = server.constructs[1..].iter();
        of.map(|c| rot.inverse() * (server.physics.pose(c.body).0 - at))
            .collect()
    };
    let was = on(&server);
    let mut lies = Ran::default();
    lies.run(&mut server, 300);
    say("raft in a storm", &[lies.did()]);
    let slid = on(&server).into_iter().zip(was).map(|(a, b)| a.distance(b));
    let slid: Vec<String> = slid.map(|d| format!("{d:.1}")).collect();
    println!("##   loose bricks slid on it: {}", slid.join(", "));
}

/// Run with `--ignored --nocapture`, before and after.
#[test]
#[ignore]
fn how_vehicles_handle() {
    std::thread::scope(|s| {
        for k in [0, 1, 2, 4] {
            s.spawn(move || {
                for (name, ground) in GROUNDS {
                    let all: Vec<_> = (0..5).map(|n| over(k, ground, n * 10)).collect();
                    let of = |n: usize| all.iter().map(|a| a.0[n]).collect::<Vec<Did>>();
                    let name = format!("{} {name}", NAMES[k]);
                    if name.ends_with("flat") {
                        say(&format!("{} stands", NAMES[k]), &of(0));
                    }
                    say(&name, &of(1));
                    if name.ends_with("flat") {
                        say(&format!("{} turns", NAMES[k]), &of(2));
                    }
                    let rest: Vec<_> = all.iter().map(|a| a.1[0]).collect();
                    println!("## {name} rests after {rest:?}");
                }
            });
        }
    });
    at_sea();
}
