//! Tests of wheels on rails.

use brickstead_common::craft::ready;
use brickstead_common::rail::{self, Rail, Way};

use super::super::drive::WheelDrive;
use super::super::*;
use super::By;

/// Track laid piece by piece, and what's on it.
struct Line {
    p: Physics,
    world: World,
    reg: ShapeRegistry,
    /// Where the next piece goes on.
    at: Way,
}

impl Line {
    fn new() -> Self {
        Self {
            p: Physics::new(30),
            world: World::new(),
            reg: ShapeRegistry::builtin(),
            at: Way {
                at: DVec3::new(0.0, 1000.0, 0.0),
                along: DVec3::Z,
            },
        }
    }

    /// Lay `rail` on from the last, going along its way `k` from its start, or
    /// from its end.
    fn lay(&mut self, rail: Rail, k: usize, back: bool) -> Brick {
        let colour = brickstead_common::colour::BROWN;
        let how = (rail, rail.lines()[k], back);
        let (brick, end) = rail::laid(&self.reg, how, colour, self.at).expect("it goes on");
        self.at = end;
        self.world.place(&self.reg, brick).unwrap();
        brick
    }

    fn all(&mut self, rails: &[(Rail, bool)]) {
        for &(r, back) in rails {
            self.lay(r, 0, back);
        }
    }

    /// Put ready vehicle `name` down on a rail at the start, `on` units on,
    /// going +z.
    fn cart(&mut self, name: &str, on: i64) -> BodyId {
        let k = ready::NAMES.iter().position(|n| *n == name).unwrap();
        let at = I64Vec3::new(0, 1000, on);
        let (_, bricks, ..) = ready::vehicles(&self.reg, at).swap_remove(k);
        let centre = at + I64Vec3::new(30, 20, 60);
        let b = self
            .p
            .add_body(&self.reg, &bricks, centre, DVec3::ZERO, DVec3::ZERO);
        // (Its middle over that of the track, whose start is at the origin.)
        self.p
            .place_asleep(b, (centre - I64Vec3::X * 30).as_dvec3(), DQuat::IDENTITY);
        self.p.wake(b);
        b
    }

    /// Have its two wheels on the left go so fast (units a second) along +z.
    fn drive(&mut self, b: BodyId, speed: f64, stick: f32) {
        let turns = (speed / rail::WHEEL as f64) as f32;
        let wheel = |x: f64, z: f64, speed| WheelDrive {
            at: DVec3::new(x, 0.0, z),
            axis: DVec3::X,
            radius: rail::WHEEL as f64,
            width: 20.0,
            speed,
            torque: 0.6,
        };
        let wheels = [(-40.0, Some(turns)), (40.0, None)]
            .into_iter()
            .flat_map(|(x, s)| [-40.0, 40.0].map(|z| wheel(x, z, s)));
        let drive = Drive {
            wheels: wheels.collect(),
            ..Default::default()
        };
        self.p.drive(b, drive, DVec3::Z);
        self.p.wake(b);
        self.p.steer(b, stick);
    }

    fn step(&mut self) {
        if self.p.arrange().is_some() {
            self.p.step(&self.world);
        }
    }

    fn run(&mut self, ticks: usize) {
        (0..ticks).for_each(|_| self.step());
    }
}

const STRAIGHT: (Rail, bool) = (Rail::Straight, false);

#[test]
fn a_cart_stands_on_level_track_and_falls_asleep() {
    let mut l = Line::new();
    l.all(&[STRAIGHT; 3]);
    for name in ["minecart", "wagon"] {
        let b = l.cart(name, 100);
        l.run(150);
        let (at, rot) = l.p.pose(b);
        assert_eq!(l.p.on_rails(b), 4, "{name} {at}");
        assert!((at.y - 1017.0).abs() < 1.0, "{name} {at}");
        assert!(
            (at.z - 160.0).abs() < 2.0 && (rot * DVec3::Y).y > 0.999,
            "{name} {at}"
        );
        assert!(l.p.asleep(b), "{name}: {}", l.p.speed(b));
        l.p.remove_body(b);
    }
}

/// Down one slope, round a bend either way, up another and back.
#[test]
fn a_wagon_rolls_down_round_bends_and_up_again() {
    let mut l = Line::new();
    let (c, down) = (Rail::Curve, true);
    l.all(&[
        STRAIGHT,
        (Rail::Head, down),
        (Rail::Foot, down),
        STRAIGHT,
        (c, false),
        STRAIGHT,
        (c, true),
        (Rail::Wide, true),
        STRAIGHT,
    ]);
    l.all(&[
        (Rail::Foot, false),
        (Rail::Ramp, false),
        (Rail::Head, false),
    ]);
    l.all(&[STRAIGHT; 2]);
    let b = l.cart("wagon", 20);
    l.p.send_off(b, DVec3::Z * 100.0);
    let (mut far, mut low, mut fast) = (0.0f64, f64::MAX, 0.0f64);
    for t in 0..900 {
        l.step();
        let at = l.p.pose(b).0;
        assert_eq!(l.p.on_rails(b), 4, "tick {t}: {at}, {}", l.p.speed(b));
        (far, low) = (far.max(at.x.abs()), low.min(at.y));
        fast = fast.max(l.p.speed(b));
    }
    assert!(low < 1017.0 - 47.0, "{low}");
    assert!(fast > 250.0, "{fast}");
    assert!(far > 400.0, "{far}");
}

#[test]
fn a_motor_takes_a_cart_up_the_steepest_ramp_and_its_brakes_hold_it_there() {
    let mut l = Line::new();
    l.all(&[STRAIGHT, (Rail::Foot, false)]);
    l.all(&[(Rail::Ramp, false); 6]);
    let b = l.cart("minecart", 20);
    l.drive(b, 300.0, 0.0);
    l.run(75);
    let at = l.p.pose(b).0;
    assert!(at.y > 1080.0 && l.p.on_rails(b) == 4, "{at}");
    l.drive(b, 0.0, -1.0);
    l.run(20);
    let held = l.p.pose(b).0;
    l.run(60);
    assert!(
        l.p.pose(b).0.distance(held) < 2.0,
        "{held} {}",
        l.p.pose(b).0
    );
    // Left, it's parked.
    l.p.release(b);
    l.run(90);
    assert!(
        l.p.pose(b).0.distance(held) < 3.0,
        "{held} {}",
        l.p.pose(b).0
    );
    // Let go of with someone in it, it rolls back.
    l.drive(b, 0.0, 0.0);
    l.run(60);
    assert!(l.p.pose(b).0.y < held.y - 20.0);
}

#[test]
fn a_cart_comes_off_where_the_track_ends_or_goes_too_fast_for_a_bend() {
    let mut l = Line::new();
    l.all(&[STRAIGHT; 2]);
    let b = l.cart("minecart", 20);
    l.drive(b, 300.0, 0.0);
    l.run(90);
    let at = l.p.pose(b).0;
    assert!(l.p.on_rails(b) == 0 && at.y < 900.0, "{at}");

    for (speed, stays) in [(350.0, true), (1100.0, false)] {
        let mut l = Line::new();
        l.all(&[STRAIGHT, (Rail::Curve, false), STRAIGHT, STRAIGHT, STRAIGHT]);
        let b = l.cart("wagon", 20);
        l.p.send_off(b, DVec3::Z * speed);
        l.run(25);
        assert_eq!(l.p.on_rails(b) == 4, stays, "{speed}: {}", l.p.pose(b).0);
    }
}

#[test]
fn a_cart_goes_where_points_are_set_and_past_them_from_either_leg() {
    for (rail, turns) in [
        (Rail::LeftOn, 0.0),
        (Rail::LeftOff, 1.0),
        (Rail::RightOn, 0.0),
        (Rail::RightOff, -1.0),
    ] {
        let mut l = Line::new();
        l.lay(STRAIGHT.0, 0, false);
        l.lay(rail, 0, false);
        l.all(&[STRAIGHT; 3]);
        let b = l.cart("wagon", 20);
        l.p.send_off(b, DVec3::Z * 300.0);
        l.run(50);
        let at = l.p.pose(b).0;
        assert_eq!(l.p.on_rails(b), 4, "{rail:?} {at}");
        let side = if at.x.abs() < 1.0 { 0.0 } else { at.x.signum() };
        assert_eq!(side, turns, "{rail:?} {at}");
        // From the leg it isn't set to, it goes through all the same.
        let mut l = Line::new();
        l.lay(STRAIGHT.0, 0, false);
        l.lay(rail, 1, true);
        l.all(&[STRAIGHT; 3]);
        let b = l.cart("wagon", 20);
        l.p.send_off(b, DVec3::Z * 300.0);
        l.run(50);
        assert_eq!(l.p.on_rails(b), 4, "back over {rail:?} {}", l.p.pose(b).0);
    }
}

#[test]
fn a_cart_falls_when_the_track_is_taken_from_under_it() {
    let mut l = Line::new();
    let first = l.lay(STRAIGHT.0, 0, false);
    let b = l.cart("wagon", 20);
    l.run(60);
    assert_eq!(l.p.on_rails(b), 4);
    let at = l.world.find(&l.reg, first.key()).unwrap();
    l.world.remove(&l.reg, at).unwrap();
    l.p.wake(b);
    l.run(30);
    assert!(l.p.on_rails(b) == 0 && l.p.pose(b).0.y < 950.0);
}

/// A train of a cart and four wagons stays together round bends and over a
/// hill, and its last wagon comes off if what it's on is held.
#[test]
fn wagons_hold_on_to_a_cart_and_follow_it() {
    let mut l = Line::new();
    l.all(&[STRAIGHT; 6]);
    l.all(&[(Rail::Curve, false), (Rail::Curve, true)]);
    l.all(&[(Rail::Foot, false), (Rail::Head, false)]);
    l.all(&[(Rail::Head, true), (Rail::Foot, true)]);
    l.all(&[STRAIGHT; 8]);
    let train: Vec<BodyId> = (0..5)
        .map(|k| {
            let name = if k == 4 { "minecart" } else { "wagon" };
            l.cart(name, 20 + 183 * k)
        })
        .collect();
    l.run(150);
    assert!(train.iter().all(|&b| l.p.asleep(b)), "they come to rest");
    l.drive(train[4], 300.0, 0.0);
    for t in 0..260 {
        l.step();
        for w in train.windows(2) {
            let d = l.p.pose(w[0]).0.distance(l.p.pose(w[1]).0);
            assert!((150.0..200.0).contains(&d), "tick {t}: {d}");
        }
        assert!(train.iter().all(|&b| l.p.on_rails(b) == 4), "tick {t}");
    }
    assert!(l.p.pose(train[0]).0.x.abs() > 200.0);
}

/// How far (units) any wheel of body `b` that's on rails is from where it
/// belongs on them, sideways and up or down.
fn astray(p: &Physics, b: BodyId) -> (f64, f64) {
    let (at, rot) = p.pose(b);
    let wheels = p.loose(b).rails.iter().flat_map(|r| &r.trucks);
    (wheels.filter_map(|t| {
        let on = t.on?;
        let by = By::of(&on.track, on.line, at + rot * t.at)?;
        Some((by.astray(on.side).abs(), by.high.abs()))
    }))
    .fold((0.0, 0.0), |a: (f64, f64), b| (a.0.max(b.0), a.1.max(b.1)))
}

/// How a train of five goes round bends and over a hill, to take before and
/// after a change to how physics is solved.
#[test]
#[ignore]
fn how_trains_run() {
    for speed in [200.0, 400.0] {
        let mut l = Line::new();
        l.all(&[STRAIGHT; 6]);
        l.all(&[(Rail::Curve, false), (Rail::Curve, true)]);
        l.all(&[(Rail::Foot, false), (Rail::Head, false)]);
        l.all(&[(Rail::Head, true), (Rail::Foot, true)]);
        l.all(&[STRAIGHT; 14]);
        let train: Vec<BodyId> = (0..5)
            .map(|k| l.cart(if k == 4 { "minecart" } else { "wagon" }, 20 + 183 * k))
            .collect();
        let mut rest = 0;
        for t in 0..200 {
            l.step();
            if !train.iter().all(|&b| l.p.asleep(b)) {
                rest = t + 1;
            }
        }
        let from = l.p.pose(train[4]).0;
        l.drive(train[4], speed, 0.0);
        let (mut near, mut far, mut side, mut high) = (f64::MAX, 0.0f64, 0.0f64, 0.0f64);
        let (mut off, mut fast) = (0, 0.0f64);
        for _ in 0..260 {
            l.step();
            for w in train.windows(2) {
                let d = l.p.pose(w[0]).0.distance(l.p.pose(w[1]).0);
                (near, far) = (near.min(d), far.max(d));
            }
            for &b in &train {
                let (s, h) = astray(&l.p, b);
                (side, high) = (side.max(s), high.max(h));
                off += 4 - l.p.on_rails(b);
                fast = fast.max(l.p.speed(b));
            }
        }
        let went = l.p.pose(train[4]).0.distance(from);
        println!(
            "## train at {speed}: rests after {rest}, went {went:.1}, fastest {fast:.1}, \
             apart {near:.2} to {far:.2}, off the rails by {side:.3} sideways and {high:.3} up, \
             {off} wheels off"
        );
    }
}
