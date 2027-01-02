//! How steady things are: whether what's piled up stands, sinks, creeps or
//! jitters, and how soon it rests. Measures to take before and after a change
//! to how physics is solved (`how_steady_things_are`).

use std::time::Instant;

use glam::DVec2;
use rapier3d::parry::query;

use super::*;

/// Places a little off those others have, to see what's luck.
const TRIES: u64 = 20;

/// A number from 0 to 1 by `k`.
fn chance(k: u64) -> f64 {
    let mut x = k.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Plates in a square `half` of them each way from the origin, their top at 4,
/// those `gone` says left out.
fn floor(half: i64, colour: Colour, gone: impl Fn(i64, i64) -> bool) -> World {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for i in -half..half {
        for j in -half..half {
            if !gone(i, j) {
                let mut b = plate(&reg, [i * 60, 0, j * 60]);
                b.kind.colour = colour;
                world.place(&reg, b).unwrap();
            }
        }
    }
    world
}

fn brick(reg: &ShapeRegistry, name: &str, at: [i64; 3]) -> Brick {
    let mut b = plate(reg, at);
    b.kind.shape = reg.by_name(name).unwrap();
    b
}

/// What's watched, and how it did.
struct Pile {
    s: Scene,
    all: Vec<BodyId>,
    was: Vec<DVec3>,
    ticks: u32,
    took: f64,
}

/// How a pile did: the furthest any of it went from where it was (units, along
/// the ground and down), the deepest two of it are in each other at the end and
/// ever were, the fastest any of it goes (units a second) over the last second,
/// how many are still awake, when all had gone to sleep (ticks), and how long a
/// tick took (ms).
#[derive(Clone, Copy, Debug)]
struct Did {
    crept: f64,
    sank: f64,
    deep: f64,
    deepest: f64,
    fast: f64,
    awake: usize,
    rest: u32,
    ms: f64,
}

impl Pile {
    fn new(world: World) -> Self {
        Self {
            s: Scene::new(world),
            all: Vec::new(),
            was: Vec::new(),
            ticks: 0,
            took: 0.0,
        }
    }

    /// Add what `bricks` make, moved by `off` from where they are.
    fn add(&mut self, bricks: &[Brick], off: DVec3) -> BodyId {
        let reg = self.s.p.reg.clone();
        let centre = bricks[0].pos;
        let id = (self.s.p).add_body(&reg, bricks, centre, DVec3::ZERO, DVec3::ZERO);
        let at = centre.as_dvec3() + off;
        self.s.p.place_asleep(id, at, DQuat::IDENTITY);
        self.s.p.wake(id);
        self.all.push(id);
        self.was.push(at);
        id
    }

    /// How deep any two things are in one another now (units).
    fn deep(&self) -> f64 {
        let mut most = 0.0f64;
        for y in self.s.p.yards.values() {
            let w = &y.rapier;
            for pair in w.narrow_phase.contact_pairs() {
                let [a, b] = [pair.collider1, pair.collider2].map(|c| &w.colliders[c]);
                let (p, q) = (a.position(), b.position());
                if let Ok(Some(c)) = query::contact(p, a.shape(), q, b.shape(), 0.0) {
                    most = most.max(-c.dist as f64 * UNITS_PER_METRE);
                }
            }
        }
        most
    }

    /// The same, of all there is: what sleeps isn't among the pairs.
    fn deep_at_rest(&self) -> f64 {
        let mut most = 0.0f64;
        for y in self.s.p.yards.values() {
            let w = &y.rapier;
            let all: Vec<_> = (w.colliders.iter())
                .map(|(_, c)| (c.compute_aabb(), c))
                .collect();
            for (i, (a, c)) in all.iter().enumerate() {
                for (b, d) in &all[i + 1..] {
                    let apart = c.parent() == d.parent() || !a.intersects(b);
                    if apart {
                        continue;
                    }
                    let (p, q) = (c.position(), d.position());
                    if let Ok(Some(c)) = query::contact(p, c.shape(), q, d.shape(), 0.0) {
                        most = most.max(-c.dist as f64 * UNITS_PER_METRE);
                    }
                }
            }
        }
        most
    }

    fn step(&mut self) {
        let began = Instant::now();
        self.s.step();
        self.took += began.elapsed().as_secs_f64() * 1e3;
        self.ticks += 1;
    }

    fn fastest(&self) -> f64 {
        let of = self.all.iter().map(|&b| self.s.p.speed(b));
        of.fold(0.0, f64::max)
    }

    fn awake(&self) -> usize {
        self.all.iter().filter(|&&b| !self.s.p.asleep(b)).count()
    }

    /// Run on for `ticks`, and say how it did.
    fn run(&mut self, ticks: u32) -> Did {
        let (mut rest, mut fast, mut deepest) = (0, 0.0f64, 0.0f64);
        self.took = 0.0;
        for t in 0..ticks {
            self.step();
            if self.awake() > 0 {
                rest = t + 1;
            }
            if t % 5 == 0 {
                deepest = deepest.max(self.deep());
            }
            if t + 30 >= ticks {
                fast = fast.max(self.fastest());
            }
        }
        let gone = self.all.iter().zip(&self.was);
        let gone = gone.map(|(&b, &was)| self.s.p.pose(b).0 - was);
        let (mut crept, mut sank) = (0.0f64, 0.0f64);
        for d in gone {
            crept = crept.max(DVec2::new(d.x, d.z).length());
            sank = sank.max(-d.y);
        }
        Did {
            crept,
            sank,
            deep: if ticks > 1 {
                self.deep_at_rest()
            } else {
                self.deep()
            },
            deepest,
            fast,
            awake: self.awake(),
            rest,
            ms: self.took / ticks as f64,
        }
    }
}

/// Say how `of` did, over its tries: the middle and the worst of each.
fn say(name: &str, of: &[Did]) {
    let two = |f: &dyn Fn(&Did) -> f64| {
        let mut all: Vec<f64> = of.iter().map(f).collect();
        all.sort_by(f64::total_cmp);
        format!("{:.2}/{:.2}", all[all.len() / 2], all[all.len() - 1])
    };
    println!(
        "## {name:24} crept {:>13} sank {:>11} deep {:>10} ever {:>11} fast {:>11} awake {:>9} rest {:>11} ms {:>9}",
        two(&|d| d.crept),
        two(&|d| d.sank),
        two(&|d| d.deep),
        two(&|d| d.deepest),
        two(&|d| d.fast),
        two(&|d| d.awake as f64),
        two(&|d| d.rest as f64),
        two(&|d| d.ms),
    );
}

fn tries(name: &str, one: impl Fn(u64) -> Did) {
    let all: Vec<Did> = (0..TRIES).map(one).collect();
    say(name, &all);
}

const GREEN: Colour = brickstead_common::colour::GREEN;

/// `n` loose bricks on one another, each put a little askew.
fn stack(name: &str, n: i64, askew: f64, k: u64) -> Pile {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(floor(4, GREEN, |_, _| false));
    for i in 0..n {
        let r = k * 100 + i as u64;
        let off = DVec2::new(chance(r), chance(r + 50)) * askew - askew / 2.0;
        let high = if name.starts_with("plate") { 4 } else { 12 };
        let b = brick(&reg, name, [0, 4 + high * i, 0]);
        p.add(&[b], DVec3::new(off.x, 0.02, off.y));
    }
    p
}

/// A wall of loose bricks in a bond, `long` by `high`.
fn wall(long: i64, high: i64, k: u64) -> Pile {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(floor(6, GREEN, |_, _| false));
    for y in 0..high {
        for x in 0..long {
            let at = [x * 20 - long * 10 + y % 2 * 10, 4 + 12 * y, 0];
            let r = k * 1000 + (y * long + x) as u64;
            let b = brick(&reg, "brick_2x2", at);
            p.add(&[b], DVec3::new(0.0, 0.02, chance(r) - 0.5));
        }
        // (Half a brick where the others hang over.)
        let end = if y % 2 == 0 { long * 10 } else { -long * 10 };
        let b = brick(&reg, "brick_1x2", [end, 4 + 12 * y, 0]);
        p.add(&[b], DVec3::Y * 0.02);
    }
    p
}

/// A block of `side` studs each way of 2 x 2 bricks, `high` of them.
fn block(reg: &ShapeRegistry, at: [i64; 3], side: i64, high: i64) -> Vec<Brick> {
    let each = (0..high).flat_map(|y| (0..side / 2).map(move |i| (y, i)));
    each.flat_map(|(y, i)| (0..side / 2).map(move |j| (y, i, j)))
        .map(|(y, i, j)| {
            let p = [at[0] + i * 20, at[1] + y * 12, at[2] + j * 20];
            brick(reg, "brick_2x2", p)
        })
        .collect()
}

/// A heavy block on `n` light bricks on one another.
fn heavy(n: i64, k: u64) -> Pile {
    let mut p = stack("brick_2x2", n, 1.0, k);
    let reg = ShapeRegistry::builtin();
    let b = block(&reg, [-40, 4 + 12 * n, -40], 10, 8);
    p.add(&b, DVec3::Y * 0.02);
    p
}

/// 200 builds let fall on a heap.
fn heap(k: u64) -> Pile {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(floor(12, GREEN, |_, _| false));
    for i in 0..200i64 {
        let (x, y, z) = (i % 5, i / 25, i / 5 % 5);
        let r = k * 1000 + i as u64;
        let mut bricks = block(&reg, [x * 60 - 150, 40 + y * 80, z * 60 - 150], 4, 2);
        // (No two of a kind.)
        bricks.retain(|b| {
            let of = (b.pos.x + b.pos.z * 7 + b.pos.y * 3) as u64;
            chance((r * 31).wrapping_add(of)) > 0.3
        });
        if bricks.is_empty() {
            continue;
        }
        let off = DVec3::new(chance(r), 0.0, chance(r + 7)) * 10.0;
        p.add(&bricks, off);
    }
    p
}

/// A tower in `parts` loose lengths, pushed over.
fn tower(parts: i64, k: u64) -> Pile {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(floor(16, GREEN, |_, _| false));
    for i in 0..parts {
        let b = block(&reg, [-20, 4 + i * 60, -20], 4, 5);
        let id = p.add(&b, DVec3::Y * 0.02);
        let push = (i + 1) as f64 * (40.0 + 8.0 * chance(k));
        p.s.p.send_off(id, DVec3::X * push);
    }
    p
}

/// Loose things on a plate going round, or up and down, as turntables and
/// lifts do. Returns how far they slipped on it (units), and how they did.
fn led(k: u64, goes: impl Fn(f64) -> (DVec3, DQuat)) -> Did {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(World::new());
    let mut plates = Vec::new();
    for x in -2..2 {
        for z in -2..2 {
            plates.push(plate(&reg, [x * 60, 2000, z * 60]));
        }
    }
    let centre = I64Vec3::new(0, 2000, 0);
    let led = (p.s.p).add_body(&reg, &plates, centre, DVec3::ZERO, DVec3::ZERO);
    p.s.p.set_kinematic(led);
    for (x, z, n) in [(30, 0, 1), (-60, 20, 3), (0, -70, 6)] {
        for i in 0..n {
            let b = brick(&reg, "brick_2x2", [x, 2004 + 12 * i, z]);
            let r = k * 10 + i as u64;
            p.add(&[b], DVec3::new(chance(r), 0.02, chance(r + 5)));
        }
    }
    let on = |p: &Pile| -> Vec<DVec3> {
        let (at, rot) = p.s.p.pose(led);
        let of = p.all.iter().map(|&b| p.s.p.pose(b).0);
        of.map(|b| rot.inverse() * (b - at)).collect()
    };
    let (mut did, mut first) = (None, Vec::new());
    let mut deepest = 0.0f64;
    for t in 0..300 {
        let (off, rot) = goes(t as f64 / 30.0);
        p.s.p.move_to(led, centre.as_dvec3() + off, rot);
        did = Some(p.run(1));
        deepest = deepest.max(p.deep());
        if t == 20 {
            first = on(&p);
        }
    }
    let mut did = did.expect("it ran");
    let gone = on(&p).into_iter().zip(first).map(|(a, b)| a - b);
    (did.crept, did.sank) = gone.fold((0.0, 0.0), |(c, s): (f64, f64), d| {
        (c.max(DVec2::new(d.x, d.z).length()), s.max(d.y.abs()))
    });
    did.deepest = deepest;
    did
}

/// A block hung from a point by `n` ropes, let go from aside.
fn hung(n: usize, k: u64) -> Did {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(World::new());
    let b = block(&reg, [0, 2000, 0], 8, 4);
    let id = p.add(&b, DVec3::ZERO);
    let top = DVec3::new(150.0 + 10.0 * chance(k), 2448.0, 0.0);
    let corners = [(0.0, 0.0), (80.0, 80.0), (80.0, 0.0), (0.0, 80.0)];
    let ties = (corners[..n].iter())
        .map(|&(x, z)| {
            let at = DVec3::new(x - 10.0, 48.0, z - 10.0);
            Tie {
                to: top,
                at,
                length: 400.0,
            }
        })
        .collect::<Vec<_>>();
    p.s.p.tie(id, ties.clone());
    let mut did = p.run(600);
    // How far its ropes stretched.
    let (at, rot) = p.s.p.pose(id);
    let over = ties
        .iter()
        .map(|t| (at + rot * t.at).distance(t.to) - 400.0);
    did.sank = over.fold(0.0, f64::max);
    did
}

/// 200 builds of 50 bricks side by side, shoved about now and then: what
/// `what_a_crowded_yard_costs` does, without all else a server does.
fn crowd(k: u64) -> Did {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(floor(18, GREEN, |_, _| false));
    for i in 0..200i64 {
        let (x, z) = (i % 15 * 90 - 700, i / 15 * 90 - 650);
        let layers = (0..7).flat_map(|y| (0..8).map(move |n| (y, n % 4, n / 4)));
        let bricks: Vec<_> = layers
            .take(50)
            .map(|(y, a, b)| {
                let shift = y % 2 * 10;
                let at = [x + a * 20 + shift, 6 + y * 12, z + b * 20 + shift];
                brick(&reg, "brick_2x2", at)
            })
            .collect();
        p.add(&bricks, DVec3::Y * chance(k));
    }
    let mut did = None;
    let (mut ms, mut deepest) = (0.0, 0.0f64);
    for t in 0..210u32 {
        if t.is_multiple_of(15) {
            for (i, &b) in p.all.iter().enumerate() {
                let a = i as f64 * 2.4 + t as f64 + k as f64;
                let v = DVec3::new(a.cos(), 0.0, a.sin()) * 150.0;
                p.s.p.set_course(b, v);
            }
        }
        let now = p.run(1);
        ms += now.ms / 210.0;
        deepest = deepest.max(now.deep);
        did = Some(now);
    }
    Did {
        ms,
        deepest,
        ..did.expect("it ran")
    }
}

/// Something sent over level ground whose boxes end every so often (holes
/// under it, and where blocks meet): `crept` is how far it gets, `sank` how
/// much more it goes up than it ought to, `deepest` how hard it's stopped (the
/// most speed lost in a tick, units a second).
fn slid(name: &str, colour: Colour, speed: f64, k: u64) -> Did {
    let reg = ShapeRegistry::builtin();
    let mut world = floor(24, colour, |_, _| false);
    // Posts under it, so it's in many boxes.
    for i in 0..400u64 {
        let at = [chance(i * 2), chance(i * 2 + 1)].map(|v| (v * 280.0) as i64 * 10 - 1400);
        let mut b = brick(&reg, "brick_2x2", [at[0], -12, at[1]]);
        b.kind.colour = colour;
        _ = world.place(&reg, b);
    }
    let mut p = Pile::new(world);
    let way = DVec3::new(1.0, 0.0, 0.3 * chance(k)).normalize();
    let b = brick(&reg, name, [-1300, 4, -300]);
    let id = p.add(&[b], DVec3::new(0.0, 0.05, 10.0 * chance(k + 9)));
    for _ in 0..10 {
        p.step();
    }
    p.was[0] = p.s.p.pose(id).0;
    p.s.p.send_off(id, way * speed);
    let (mut up, mut lost, mut was) = (0.0f64, 0.0f64, speed);
    let mut did = p.run(1);
    for _ in 0..90 {
        did = p.run(1);
        let now = p.s.p.speed(id);
        lost = lost.max(was - now);
        was = now;
        up = up.max(p.s.p.pose(id).0.y - p.was[0].y);
    }
    Did {
        sank: up,
        deepest: lost,
        ..did
    }
}

/// A door shut, or a brick built, where something lies: it's put out of it.
/// `sank` is how high it's thrown.
fn shut(k: u64) -> Did {
    let reg = ShapeRegistry::builtin();
    let mut p = Pile::new(floor(6, GREEN, |_, _| false));
    for i in 0..3 {
        let b = brick(&reg, "brick_2x2", [0, 4 + 12 * i, 0]);
        p.add(&[b], DVec3::new(chance(k) * 3.0, 0.02, 0.0));
    }
    p.run(60);
    for y in 0..4 {
        let b = brick(&reg, "brick_2x4", [12, 4 + 12 * y, -10]);
        p.s.world.place(&reg, b).unwrap();
    }
    p.all.clone().into_iter().for_each(|b| p.s.p.wake(b));
    let (mut up, mut fast) = (0.0f64, 0.0f64);
    for _ in 0..60 {
        p.step();
        up = up.max(p.s.p.pose(p.all[0]).0.y - p.was[0].y);
        fast = fast.max(p.fastest());
    }
    let did = p.run(240);
    Did {
        sank: up,
        deepest: fast,
        ..did
    }
}

/// A turntable going round once in 8 s, as they do.
fn turntable(k: u64) -> Did {
    led(k, |t| (DVec3::ZERO, DQuat::from_rotation_y(t * 0.8)))
}

fn lift(k: u64) -> Did {
    let high = |t: f64| 100.0 * (1.0 - (t * 1.2).cos());
    led(k, |t| (DVec3::Y * high(t), DQuat::IDENTITY))
}

/// What's loose on something that turns or goes up and down is carried, not
/// flung off it or left behind.
#[test]
fn what_lies_on_a_turntable_or_a_lift_stays_where_it_is_on_it() {
    for k in 0..2 {
        for did in [turntable(k), lift(k)] {
            assert!(did.crept < 10.0 && did.sank < 2.0, "{did:?}");
        }
    }
}

/// A wall of so many loose bricks that they're a crowd stands, and is at rest
/// before long.
#[test]
fn a_wall_of_loose_bricks_stands() {
    let did = wall(10, 12, 0).run(150);
    assert!(did.awake == 0 && did.rest < 100, "{did:?}");
    assert!(did.crept < 5.0 && did.sank < 6.0, "{did:?}");
    assert!(did.deepest < 4.0, "{did:?}");
}

#[test]
fn a_heap_of_builds_comes_to_rest() {
    let did = heap(0).run(450);
    assert!(did.awake == 0 && did.rest < 400, "{did:?}");
    assert!(did.deep < 5.0 && did.deepest < 15.0, "{did:?}");
}

/// It gets as far over ground that's many boxes as if it were one.
#[test]
fn what_slides_far_doesnt_catch_on_seams() {
    let did = slid("brick_2x4", GREEN, 2000.0, 0);
    assert!(did.crept > 1600.0 && did.sank < 1.0, "{did:?}");
}

/// A crowd takes half the rounds to solve, but what's driven in it as many as
/// ever; and so do they all once most of it sleeps.
#[test]
fn a_crowd_is_solved_in_fewer_rounds_but_what_is_driven_in_it() {
    let mut p = wall(10, 12, 0);
    let driven = p.all[0];
    (p.s.p).drive(driven, Drive::default(), DVec3::NEG_Z);
    let rounds = |p: &Pile, b: BodyId| {
        let y = p.s.p.yard(b);
        assert_eq!(y.bodies.len(), p.all.len(), "they're in one yard");
        let all = y.rapier.integration_parameters.num_solver_iterations;
        all + y.body(b).additional_solver_iterations()
    };
    p.step();
    assert_eq!(rounds(&p, p.all[1]), CROWDED);
    assert_eq!(rounds(&p, driven), ROUNDS);
    p.run(150);
    p.step();
    assert!(p.awake() < CROWD, "{}", p.awake());
    assert_eq!(rounds(&p, p.all[1]), ROUNDS);
    assert_eq!(rounds(&p, driven), ROUNDS);
}

/// Run with `--ignored --nocapture`, before and after.
#[test]
#[ignore]
fn how_steady_things_are() {
    use brickstead_common::colour::ICE;
    tries("stack of 10", |k| stack("brick_2x2", 10, 2.0, k).run(600));
    tries("stack of 20", |k| stack("brick_2x2", 20, 2.0, k).run(600));
    tries("stack of 40", |k| stack("brick_2x4", 40, 2.0, k).run(600));
    tries("plates, 20", |k| stack("plate_6x6", 20, 2.0, k).run(600));
    tries("wall 10 x 12", |k| wall(10, 12, k).run(600));
    tries("wall 16 x 20", |k| wall(16, 20, k).run(600));
    tries("heavy on one light", |k| heavy(1, k).run(600));
    tries("heavy on three", |k| heavy(3, k).run(600));
    tries("heap of 200", |k| heap(k).run(600));
    tries("crowd of 200 shoved", crowd);
    tries("tower of 1 falls", |k| tower(1, k).run(450));
    tries("tower of 6 falls", |k| tower(6, k).run(450));
    tries("turntable", turntable);
    tries("lift", lift);
    tries("swing bridge", |k| {
        led(k, |t| {
            let x = 100.0 * (1.0 - (t * 0.8).cos());
            (DVec3::X * x, DQuat::IDENTITY)
        })
    });
    tries("hung by one rope", |k| hung(1, k));
    tries("hung by four", |k| hung(4, k));
    tries("slid on rock, 600", |k| slid("brick_2x4", GREEN, 600.0, k));
    tries("slid on rock, 2000", |k| {
        slid("brick_2x4", GREEN, 2000.0, k)
    });
    tries("plate slid on rock", |k| {
        slid("plate_6x6", GREEN, 1500.0, k)
    });
    tries("slid on ice, 300", |k| slid("brick_2x4", ICE, 300.0, k));
    tries("slid on ice, 900", |k| slid("brick_2x2", ICE, 900.0, k));
    tries("plate on ice, 600", |k| slid("plate_6x6", ICE, 600.0, k));
    tries("shut in a door", shut);
}
