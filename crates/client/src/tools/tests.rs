use std::f32::consts::{FRAC_PI_2, PI};

use brickstead_common::power::{Input, Key};
use brickstead_common::protocol::{Posture, ServerMsg, WireBrick};
use brickstead_common::survival::gear::Kit;
use glam::I64Vec3;

use super::*;
use crate::camera::{Camera, FlyController};

/// The floor's top.
const FLOOR: i64 = 1200;
const FRAME: f32 = 1.0 / 60.0;

/// Someone on foot with a tool in hand.
struct Someone {
    t: Terrain,
    fly: FlyController,
    camera: Camera,
    keys: u64,
    /// The longest way gone in a frame, and the most that changed from one
    /// frame to the next.
    fastest: f64,
    jolt: f64,
    last: DVec3,
}

impl Someone {
    /// Standing on the floor at (x, z), looking north (-Z), with `tool`.
    fn new(t: Terrain, x: f64, z: f64, tool: Tool) -> Self {
        let mut fly = FlyController::default();
        fly.walking = true;
        fly.gear.hold(Some(tool));
        let mut s = Self {
            t,
            fly,
            camera: Camera::new(DVec3::new(x, FLOOR as f64 + 50.0, z)),
            keys: 0,
            fastest: 0.0,
            jolt: 0.0,
            last: DVec3::ZERO,
        };
        s.go(0.2);
        s
    }

    fn keys(&mut self, keys: &[Key]) -> &mut Self {
        self.keys = keys.iter().map(|k| k.bit()).sum();
        self
    }

    fn at(&self) -> DVec3 {
        self.camera.pos
    }

    fn feet(&self) -> f64 {
        self.camera.pos.y - self.fly.posture().eye() - FLOOR as f64
    }

    fn climbing(&self) -> bool {
        self.fly.gear.climb.is_some()
    }

    /// On for `secs`, never into a brick.
    fn go(&mut self, secs: f64) -> &mut Self {
        self.go_at(secs, FRAME)
    }

    fn go_at(&mut self, secs: f64, frame: f32) -> &mut Self {
        for _ in 0..(secs / frame as f64).round() as usize {
            self.fly.set_pad(Input::keys(self.keys));
            let was = self.camera.pos;
            self.fly.update(&mut self.camera, frame, Some(&self.t));
            let went = self.camera.pos - was;
            self.fastest = self.fastest.max(went.length());
            self.jolt = self.jolt.max((went - self.last).length());
            self.last = went;
            let body = self.fly.body(&self.camera).expect("on foot");
            let inside = Aabb {
                min: body.min + 1e-4,
                max: body.max - 1e-4,
            };
            assert!(!solid(&self.t, &inside), "in a brick at {}", self.at());
            // Nor the view, however it sways.
            let view = self.camera.pos + self.fly.gear.swayed();
            let seen = Aabb {
                min: view - 1.5,
                max: view + 1.5,
            };
            assert!(!solid(&self.t, &seen), "looking from in a brick at {view}");
        }
        self
    }

    /// Take a new measure of how smoothly it goes.
    fn measure(&mut self) -> &mut Self {
        (self.fastest, self.jolt) = (0.0, 0.0);
        self
    }
}

/// A floor of 2 × 2 bricks, 16 by 24 of them round the middle.
fn floor() -> Terrain {
    let mut t = Terrain::new(1);
    for x in -8..8 {
        for z in -8..16 {
            let at = I64Vec3::new(x * 20, FLOOR - 12, z * 20);
            t.put("brick_2x2", colour::ROCK, at);
        }
    }
    t
}

/// 2 × 2 bricks at these places over the floor: x and z in twos of studs,
/// y in bricks.
fn pile(t: &mut Terrain, c: Colour, at: impl IntoIterator<Item = (i64, i64, i64)>) {
    for (x, y, z) in at {
        let at = I64Vec3::new(x * 20, FLOOR + y * 12, z * 20);
        t.put("brick_2x2", c, at);
    }
}

/// A wall to the north, its face at z = 0, 160 units wide and `high`
/// bricks tall.
fn wall(c: Colour, high: i64) -> Terrain {
    let mut t = floor();
    let all = (0..high).flat_map(|y| (-4..4).flat_map(move |x| [(x, y, -1), (x, y, -2)]));
    pile(&mut t, c, all);
    t
}

#[test]
fn picks_climb_a_wall_and_over_its_top() {
    for frame in [1.0 / 30.0, FRAME, 1.0 / 144.0] {
        let mut s = Someone::new(wall(colour::SNOW, 14), 3.0, 14.0, Tool::Picks);
        s.fly.gear.button(false, true);
        s.go_at(0.5, frame);
        assert!(s.climbing());
        s.keys(&[Key::W]).go_at(1.0, frame);
        let up = s.feet();
        assert!((40.0..110.0).contains(&up), "{up} up in a second");
        while s.climbing() || s.fly.gear.mantle.is_some() {
            s.go_at(0.1, frame);
        }
        s.keys(&[]).go_at(0.5, frame);
        // On top, further in, and on foot.
        assert!((s.feet() - 168.0).abs() < 0.01, "{}", s.feet());
        assert!(s.at().z < -4.0 && !s.climbing(), "{}", s.at());
    }
}

#[test]
fn hanging_is_still_and_letting_go_falls() {
    let mut s = Someone::new(wall(colour::ICE, 20), 3.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(1.5);
    s.keys(&[]).go(1.0);
    let at = s.at();
    s.go(5.0);
    assert!(s.at().distance(at) < 0.05, "{at} {}", s.at());
    // A menu opening doesn't make them fall, till the button's used again.
    s.fly.release_all();
    s.go(1.0);
    assert!(s.at().distance(at) < 0.05);
    s.fly.gear.button(false, true);
    s.go(0.2);
    assert!(s.climbing());
    s.fly.gear.button(false, false);
    s.go(1.0);
    assert!(s.feet().abs() < 0.01, "{}", s.feet());
}

#[test]
fn climbing_is_smooth_over_steps_and_lips() {
    // Stepped a stud back every two bricks, then out again over that.
    let mut t = floor();
    for y in 0..24 {
        let back = [0, 0, 10, 10, 20, 20, 10, 10, 0, 0, -10, -10, 0, 0][y as usize % 14];
        for x in -4..4 {
            for z in [-1, -2, -3] {
                let at = I64Vec3::new(x * 20, FLOOR + y * 12, z * 20 - back);
                t.put("brick_2x2", colour::ROCK, at);
            }
        }
    }
    let mut s = Someone::new(t, 3.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[]).go(0.5);
    s.keys(&[Key::W]).measure();
    while s.climbing() && s.feet() < 220.0 {
        s.go(0.1);
    }
    let up = s.at();
    assert!(s.feet() > 219.0, "{}", s.feet());
    assert!(s.fastest < 3.5, "{} in a frame", s.fastest);
    assert!(s.jolt < 1.6, "{} from one frame to the next", s.jolt);
    // And down it all again, to stand at the bottom.
    let mut s2 = Someone::new(wall(colour::ROCK, 3), 100.0, 14.0, Tool::Picks);
    s2.t = s.t;
    s2.camera.pos = up;
    s = s2;
    s.fly.gear.button(false, true);
    s.go(0.5);
    s.keys(&[Key::S]);
    while s.climbing() {
        s.go(0.1);
    }
    s.keys(&[]).go(0.2);
    assert!(s.feet().abs() < 0.01, "{}", s.feet());
}

#[test]
fn a_deep_roof_stops_the_climb() {
    let mut t = wall(colour::ROCK, 10);
    let roof = (-4..4).flat_map(|x| (-2..4).map(move |z| (x, 10, z)));
    pile(&mut t, colour::ROCK, roof);
    let mut s = Someone::new(t, 3.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(5.0);
    assert!(s.climbing());
    assert!((s.feet() + 56.0 - 120.0).abs() < 0.1, "{}", s.feet());
}

#[test]
fn a_fall_is_caught_and_slid_to_a_stop() {
    let mut s = Someone::new(wall(colour::SNOW, 60), 3.0, 14.0, Tool::Picks);
    s.camera.pos.y += 640.0;
    s.go(0.5);
    let from = s.feet();
    s.fly.gear.button(false, true);
    s.go(FRAME as f64);
    assert!(s.climbing());
    s.go(2.0);
    let slid = from - s.feet();
    assert!((40.0..320.0).contains(&slid), "slid {slid}");
    let at = s.at();
    s.go(1.0);
    assert!(s.at().distance(at) < 0.05);
}

#[test]
fn picks_slip_slowly_on_glass_and_metal() {
    for c in [colour::GLASS, colour::METAL, colour::LAMP] {
        let mut s = Someone::new(wall(c, 30), 3.0, 14.0, Tool::Picks);
        s.camera.pos.y += 200.0;
        s.fly.gear.button(false, true);
        s.go(0.5);
        let from = s.feet();
        s.keys(&[Key::W]).go(2.0);
        let slid = from - s.feet();
        assert!((20.0..70.0).contains(&slid), "{c:?}: slid {slid}");
    }
}

#[test]
fn each_climbing_tool_holds_in_more_than_the_last() {
    let walls = [
        (colour::ICE, [true, true, true]),
        (colour::BARK, [true, true, true]),
        (colour::RED, [false, true, true]),
        (colour::WHITE, [false, true, true]),
        (colour::GLASS, [false, false, true]),
        (colour::METAL, [false, false, true]),
        (colour::LAMP, [false, false, true]),
    ];
    for (c, holds) in walls {
        for (tool, holds) in [Tool::Picks, Tool::Claws, Tool::Gloves]
            .into_iter()
            .zip(holds)
        {
            // From the floor.
            let mut s = Someone::new(wall(c, 14), 3.0, 14.0, tool);
            s.fly.gear.button(false, true);
            s.keys(&[Key::W]);
            let mut up = 0.0f64;
            for _ in 0..50 {
                up = up.max(s.go(0.1).feet());
            }
            assert_eq!(up > 160.0, holds, "{tool:?} on {c:?}: {up}");
            // Where it doesn't, it's said why, and what would do.
            let why = s.fly.gear.take_word();
            assert_eq!(why.is_none(), holds, "{tool:?} on {c:?}: {why:?}");
            if let Some(why) = why {
                let better = if c == colour::RED || c == colour::WHITE {
                    "climbing claws do"
                } else {
                    "gecko gloves do"
                };
                assert!(why.ends_with(better), "{why}");
                // But not over and over.
                s.fly.gear.button(false, false);
                s.go(0.1);
                s.fly.gear.button(false, true);
                s.go(0.1);
                assert_eq!(s.fly.gear.take_word(), None);
            }
        }
    }
}

/// The building in seed 55 whose windows a player couldn't get past with
/// ice picks: brick, with a band of glass round it.
#[test]
fn a_real_building_can_be_climbed_with_gloves() {
    let start = DVec3::new(-21985.0, -14.0, 237796.0);
    let climb = |tool: Tool| {
        let mut t = Terrain::new(55);
        t.lay_land(start.as_i64vec3(), 2);
        let mut s = Someone::new(t, 0.0, 0.0, tool);
        s.camera.pos = start;
        s.camera.yaw = 201.8f32.to_radians();
        s.go(0.5);
        let from = s.at().y;
        s.fly.gear.button(false, true);
        s.keys(&[Key::W]).go(12.0);
        (s.at().y - from, s.fly.gear.take_word())
    };
    let (up, why) = climb(Tool::Picks);
    assert!(up < 60.0 && why.is_some(), "{up}");
    let (up, why) = climb(Tool::Gloves);
    assert!(up > 200.0 && why.is_none(), "{up}: {why:?}");
}

#[test]
fn an_arm_goes_with_the_view_and_the_other_holds() {
    let mut s = Someone::new(wall(colour::ROCK, 20), 3.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(1.0);
    s.keys(&[]).go(1.5);
    let hands = |s: &mut Someone, yaw: f32| {
        s.camera.yaw = yaw.rem_euclid(2.0 * PI);
        for _ in 0..90 {
            s.go(FRAME as f64);
            s.fly
                .gear
                .first_person(&s.camera, 0, Kit::default(), FRAME as f64);
        }
        s.fly.gear.hands.now.map(|h| h.expect("held").0)
    };
    let [right, left] = hands(&mut s, 0.0);
    // Right and left, the nearly dug in one staying where it is.
    let [r, l] = hands(&mut s, 1.3);
    assert!(r.distance(right) < 1.0, "{r} {right}");
    assert!(l.distance(left) > 8.0 && l.x < left.x - 5.0, "{l} {left}");
    // Further round it doesn't change arms, nor go any further.
    let [r, far] = hands(&mut s, 3.0);
    assert!(
        r.distance(right) < 1.0 && far.distance(l) < 8.0,
        "{far} {l}"
    );
    let [r, far] = hands(&mut s, 3.4);
    assert!(
        r.distance(right) < 1.0 && far.distance(l) < 8.0,
        "{far} {l}"
    );
    // The other way, by way of the wall.
    hands(&mut s, 0.0);
    let [r, l] = hands(&mut s, -1.3);
    assert!(l.distance(left) < 1.0 && r.x > right.x + 5.0, "{r} {l}");
    // To climb it takes both.
    s.keys(&[Key::W]);
    let [r, _] = hands(&mut s, -1.3);
    assert!(r.x < right.x + 5.0, "{r} {right}");
}

#[test]
fn a_leap_goes_off_away_from_the_wall() {
    let mut s = Someone::new(wall(colour::ROCK, 30), 3.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(2.0);
    let at = s.at();
    s.keys(&[Key::SPACE]).go(0.2);
    s.fly.gear.button(false, false);
    s.keys(&[]).go(0.1);
    assert!(
        s.at().z > at.z + 30.0 && s.at().y > at.y + 10.0,
        "{}",
        s.at()
    );
    s.go(2.0);
    assert!(s.feet().abs() < 0.01);
}

#[test]
fn climbing_sideways_goes_round_corners() {
    // Round the outside of a tower to the right, facing it all the way.
    let mut t = floor();
    let tower = (0..12).flat_map(|y| (-2..2).flat_map(move |x| (-4..0).map(move |z| (x, y, z))));
    pile(&mut t, colour::ROCK, tower);
    let mut s = Someone::new(t, 0.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(0.8);
    s.keys(&[Key::D]).go(1.6);
    let c = s.fly.gear.climb.as_ref().expect("still on it");
    assert_eq!(c.into, DVec3::NEG_X, "{}", s.at());
    assert!(s.at().z < -10.0 && s.at().x > 40.0, "{}", s.at());
    let turned = s.camera.yaw - FRAC_PI_2;
    assert!(turned.abs() < 0.05, "{turned}");
    // And back again.
    s.keys(&[Key::A]).go(1.6);
    let c = s.fly.gear.climb.as_ref().expect("still on it");
    assert_eq!(c.into, DVec3::NEG_Z, "{}", s.at());

    // Into the corner of two walls, and along the other.
    let mut t = wall(colour::ROCK, 12);
    let other = (0..12).flat_map(|y| (0..6).map(move |z| (3, y, z)));
    pile(&mut t, colour::ROCK, other);
    let mut s = Someone::new(t, 20.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(0.8);
    s.keys(&[Key::D]).go(2.0);
    let c = s.fly.gear.climb.as_ref().expect("still on it");
    assert_eq!(c.into, DVec3::X, "{}", s.at());
    assert!(s.at().z > 25.0, "{}", s.at());
}

#[test]
fn a_wall_taken_away_drops_its_climber() {
    let mut s = Someone::new(wall(colour::ROCK, 12), 3.0, 14.0, Tool::Picks);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(0.8);
    for y in 0..12 {
        for x in -4..4 {
            s.t.take(I64Vec3::new(x * 20, FLOOR + y * 12, -20));
            s.t.take(I64Vec3::new(x * 20, FLOOR + y * 12, -40));
        }
    }
    s.keys(&[]).go(1.0);
    assert!(!s.climbing() && s.feet().abs() < 0.01);
}

#[test]
fn a_flier_who_digs_in_is_on_foot() {
    let mut s = Someone::new(wall(colour::ROCK, 20), 3.0, 14.0, Tool::Picks);
    s.fly.walking = false;
    s.camera.pos.y += 80.0;
    s.fly.gear.button(false, true);
    s.fly.update(&mut s.camera, FRAME, Some(&s.t));
    assert!(s.fly.walking && s.climbing());
    // Not where there's nothing to dig into.
    s.fly.gear.button(false, false);
    s.fly.walking = false;
    s.fly.gear.let_go();
    s.camera.yaw = PI;
    s.fly.gear.button(false, true);
    s.fly.update(&mut s.camera, FRAME, Some(&s.t));
    assert!(!s.fly.walking);
}

/// How it went for someone who only ever goes on ahead, digging in where
/// they can.
#[derive(Default, Debug)]
struct Roamed {
    climbs: u32,
    /// How far they climbed up, all told.
    up: f64,
    /// Where they hung or stood for two seconds without getting any
    /// further, if they did.
    stuck: Option<DVec3>,
    /// What they were told about it.
    told: Option<String>,
}

/// On ahead from `start` for `secs`, or to the end of the land there is.
fn roam(t: Terrain, start: DVec3, yaw: f32, secs: f64) -> (Terrain, Roamed) {
    let mut fly = FlyController::default();
    fly.walking = true;
    fly.gear.hold(Some(Tool::Picks));
    let mut s = Someone {
        t,
        fly,
        camera: Camera::new(start),
        keys: 0,
        fastest: 0.0,
        jolt: 0.0,
        last: DVec3::ZERO,
    };
    s.camera.yaw = yaw;
    s.go(1.0);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]);
    let mut r = Roamed::default();
    let (mut from, mut still, mut on, mut y) = (s.at(), 0, false, s.at().y);
    for _ in 0..(secs * 4.0) as u32 {
        s.go(0.25);
        if !s.t.has_section(s.at()) || !s.t.has_section(s.at() - DVec3::Y * 51.0) {
            break;
        }
        let climbs = s.climbing() || s.fly.gear.mantle.is_some();
        r.climbs += (climbs && !on) as u32;
        if climbs {
            r.up += (s.at().y - y).max(0.0);
        }
        (on, y) = (climbs, s.at().y);
        if s.at().distance(from) > 6.0 {
            (from, still) = (s.at(), 0);
        } else {
            still += 1;
        }
        if still >= 8 {
            r.stuck = Some(s.at());
            r.told = s.fly.gear.take_word();
            break;
        }
    }
    (s.t, r)
}

/// The snowy cliffs of seed 55 that a player hung about at, wishing for
/// ice picks.
#[test]
fn a_real_cliff_can_be_climbed() {
    let mut t = Terrain::new(55);
    let (x, z) = (44_500, 317_300);
    let wg = brickstead_worldgen::WorldGen::new(55, t.registry());
    let start = I64Vec3::new(x, wg.surface_height(x, z) + 60, z).as_dvec3();
    t.lay_land(start.as_i64vec3(), 3);
    // Every way: also out over the drop, where they fall first and then
    // climb what's down there. (So what counts is what they climb, not
    // how much higher than here they get.)
    for k in 0..8 {
        let r;
        (t, r) = roam(t, start, k as f32 * PI / 4.0, 24.0);
        assert!(r.stuck.is_none() && r.up > 250.0, "way {k}: {r:?}");
    }
}

/// Nobody gets stuck for good on real land: a volcano's gullies and
/// layers, bare ice, banded rock, snowy woods.
#[test]
fn climbers_get_on_over_all_kinds_of_land() {
    use brickstead_worldgen::biome::{self, Biome};
    use brickstead_worldgen::{WorldGen, volcano};
    let seed = 55;
    let v = (0..9i64)
        .flat_map(|r| (-r..=r).flat_map(move |a| [(a, -r), (a, r), (-r, a), (r, a)]))
        .filter_map(|(x, z)| volcano::of_cell(seed, x, z))
        .find(|v| !v.underwater)
        .expect("a volcano");
    let mut places = vec![
        ("crater", v.x + v.radius() / 3, v.z),
        ("volcano", v.x, v.z + v.radius() * 6 / 10),
    ];
    for b in [Biome::Arctic, Biome::Badlands, Biome::Taiga] {
        let (x, z) = biome::nearest(seed, 0.0, 0.0, b).expect("some of each");
        places.push((b.name(), x as i64, z as i64));
    }
    for (name, x, z) in places {
        let mut t = Terrain::new(seed);
        let wg = WorldGen::new(seed, t.registry());
        t.lay_land(I64Vec3::new(x, wg.surface_height(x, z), z), 2);
        let (mut up, mut stopped) = (0.0, 0);
        for k in 0..36i64 {
            let (x, z) = (x + (k / 4 % 3 - 1) * 390 + 3, z + (k / 12 - 1) * 410 + 4);
            let start = I64Vec3::new(x, wg.surface_height(x, z) + 60, z).as_dvec3();
            if solid(&t, &crate::camera::crouching(start, Posture::Standing)) {
                continue;
            }
            let r;
            (t, r) = roam(t, start, k as f32 * FRAC_PI_2 + 0.2, 15.0);
            // (The badlands' pillars have bands of plain orange and red
            // bricks, not told apart from a building's: there they're told
            // what would do.)
            assert!(
                r.stuck.is_none() || r.told.is_some() && name == "badlands",
                "{name}, {k}: {r:?}"
            );
            stopped += r.stuck.is_some() as u32;
            up += r.up;
        }
        assert!(up > 300.0, "{name}: only {up} climbed");
        assert!(stopped <= 2, "{name}: {stopped} stopped");
    }
}

#[test]
fn a_tree_is_climbed_round_its_crown() {
    let mut t = floor();
    pile(&mut t, colour::BARK, (0..12).map(|y| (0, y, 0)));
    // Two studs further out all round than the trunk, then narrower.
    for (y, r) in [(12, 2), (13, 2), (14, 1)] {
        let all = (-r..=r).flat_map(|x| (-r..=r).map(move |z| (x, y, z)));
        pile(&mut t, colour::GREEN, all);
    }
    let r = up_from_the_floor(t, DVec3::new(10.0, 0.0, 40.0), 8.0, Tool::Picks);
    assert!((r - 180.0).abs() < 1.0, "{r}");
}

#[test]
fn a_house_is_climbed_round_its_eaves() {
    let mut t = wall(colour::RED, 10);
    let roof = (-4..4).flat_map(|x| (-3..2).map(move |z| (x, 10, z)));
    pile(&mut t, colour::DARK_RED, roof);
    let r = up_from_the_floor(t, DVec3::new(3.0, 0.0, 14.0), 6.0, Tool::Claws);
    assert!((r - 132.0).abs() < 1.0, "{r}");
}

#[test]
fn claws_hold_by_a_window_frame() {
    // A pane two studs wide, three bricks high, brick all round.
    let mut t = floor();
    for y in 0..14 {
        for x in -4..4 {
            let pane = x == 0 && (4..7).contains(&y);
            let c = if pane { colour::GLASS } else { colour::RED };
            pile(&mut t, c, [(x, y, -1), (x, y, -2)]);
        }
    }
    let r = up_from_the_floor(t, DVec3::new(10.0, 0.0, 14.0), 6.0, Tool::Claws);
    assert!((r - 168.0).abs() < 1.0, "{r}");
}

#[test]
fn picks_climb_ice_out_of_a_gully() {
    // A slot in the ice three studs wide with its back stepping in and
    // out, and ice behind the climber as well.
    let mut t = floor();
    for y in 0..20 {
        let back = [0, 10, 20, 10][y as usize / 2 % 4];
        for z in [-1, -2, -3] {
            let at = I64Vec3::new(0, FLOOR + y * 12, z * 20 - back);
            t.put("brick_2x2", colour::ICE, at);
        }
        let sides = (-3..3).flat_map(|z| [(-2, y, z), (2, y, z)]);
        pile(&mut t, colour::ICE, sides);
        if y < 8 {
            pile(&mut t, colour::ICE, [(0, y, 2)]);
        }
    }
    let r = up_from_the_floor(t, DVec3::new(10.0, 0.0, 14.0), 9.0, Tool::Picks);
    assert!(r > 239.0, "{r}");
}

/// How high the feet get in `secs`, always up (looking north) from
/// `at`.
fn up_from_the_floor(t: Terrain, at: DVec3, secs: f64, tool: Tool) -> f64 {
    let mut s = Someone::new(t, at.x, at.z, tool);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]);
    let mut most: f64 = 0.0;
    for _ in 0..(secs * 10.0) as u32 {
        s.go(0.1);
        if s.fly.gear.climb.is_none() && s.fly.gear.mantle.is_none() {
            most = most.max(s.feet());
        }
    }
    most
}

#[test]
fn a_rope_keeps_its_length_and_swings() {
    // A beam high over the floor.
    let mut t = floor();
    pile(&mut t, colour::PLANKS, (-3..3).map(|x| (x, 30, 0)));
    let mut s = Someone::new(t, 3.0, 100.0, Tool::Hook);
    let up = DVec3::new(10.0, FLOOR as f64 + 360.0, 10.0) - s.at();
    s.camera.pitch = (up.y / up.with_y(0.0).length()).atan() as f32;
    s.fly.gear.button(false, true);
    s.go(FRAME as f64);
    s.fly.gear.button(false, false);
    s.go(0.6);
    let hook = |s: &Someone| {
        let h = s.fly.gear.hook.as_ref().expect("thrown");
        (h.caught().expect("caught"), h.shown(DVec3::ZERO).2)
    };
    let (at, _) = hook(&s);
    // On the ground it pays out.
    s.keys(&[Key::S]).go(0.3);
    s.keys(&[]);
    assert!((hook::hand(s.at()).distance(at) - hook(&s).1).abs() < 3.0);
    // Pulled off it, it's as long as it is, and swings to and fro.
    s.fly.gear.button(false, true);
    s.go(0.6);
    s.fly.gear.button(false, false);
    let length = hook(&s).1;
    let (mut near, mut far) = (f64::MAX, f64::MIN);
    let mut top = f64::MIN;
    for k in 0..360 {
        s.go(FRAME as f64);
        let d = hook::hand(s.at()).distance(at);
        assert!(d < length + 0.5, "{d} of {length}");
        assert!((hook(&s).1 - length).abs() < 1e-9);
        (near, far) = (near.min(s.at().z), far.max(s.at().z));
        if k > 60 {
            top = top.max(s.at().y);
        }
    }
    assert!(near < at.z - 20.0 && far > at.z + 20.0, "{near} {far}");
    assert!(top < at.y, "it doesn't gain by swinging");
    // Let go on the way, it flies on.
    while s.last.z.abs() < 1.0 {
        s.go(FRAME as f64);
    }
    let way = s.last.z.signum();
    let from = s.at().z;
    s.keys(&[Key::SPACE]).go(0.3);
    assert!((s.at().z - from) * way > 10.0);
}

#[test]
fn a_hook_pulls_up_a_wall_not_through_it() {
    let mut s = Someone::new(wall(colour::ROCK, 26), 3.0, 80.0, Tool::Hook);
    // Near the top of the face, and hold on.
    s.camera.pitch = (250.0f32 / 80.0).atan();
    s.fly.gear.button(false, true);
    s.go(0.5);
    assert!(
        s.fly
            .gear
            .hook
            .as_ref()
            .is_some_and(|h| h.caught().is_some())
    );
    s.go(3.0);
    s.fly.gear.button(false, false);
    s.go(1.0);
    // Up over the edge.
    assert!((s.feet() - 312.0).abs() < 0.1, "{} {}", s.feet(), s.at());
}

#[test]
fn a_hook_pulls_past_low_ledges_not_onto_them() {
    // Knee-high steps at the foot of the face, and it's caught well above.
    let mut t = wall(colour::ROCK, 26);
    pile(
        &mut t,
        colour::SNOW,
        (-4..4).flat_map(|x| [(x, 0, 0), (x, 1, 0)]),
    );
    let mut s = Someone::new(t, 3.0, 30.0, Tool::Hook);
    s.camera.pitch = 1.3;
    s.fly.gear.button(false, true);
    s.go(0.4);
    assert!(
        s.fly
            .gear
            .hook
            .as_ref()
            .is_some_and(|h| h.caught().is_some())
    );
    s.go(1.0);
    assert!(s.fly.gear.mantle.is_none());
    assert!(
        s.fly
            .gear
            .hook
            .as_ref()
            .is_some_and(|h| h.caught().is_some())
    );
    assert!(s.feet() > 60.0, "{}", s.feet());
}

#[test]
fn a_hook_with_nothing_to_catch_comes_back() {
    let mut s = Someone::new(floor(), 3.0, 14.0, Tool::Hook);
    s.camera.pitch = 1.2;
    s.fly.gear.button(false, true);
    s.go(0.2);
    assert!(s.fly.gear.hook.is_some());
    s.fly.gear.button(false, false);
    s.go(1.5);
    assert!(s.fly.gear.hook.is_none());
    assert!(s.feet().abs() < 0.01);
}

#[test]
fn a_hook_does_not_hold_loose_things() {
    let mut t = floor();
    let brick = brickstead_common::world::Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: t.registry().by_name("brick_2x2").unwrap(),
            colour: colour::RED,
        },
        pos: I64Vec3::new(-10, FLOOR + 44, -60),
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    let spawn = ServerMsg::ConstructSpawn {
        id: 7,
        bricks: vec![WireBrick::new(&brick)],
        centre: [0, FLOOR + 50, -50],
        cables: Vec::new(),
    };
    t.handle(spawn, &mut |_| {});
    let mut s = Someone::new(t, 0.0, 14.0, Tool::Hook);
    s.fly.gear.button(false, true);
    s.go(0.1);
    assert!(
        s.fly
            .gear
            .hook
            .as_ref()
            .is_none_or(|h| h.caught().is_none())
    );
    s.fly.gear.button(false, false);
    s.go(0.5);
    assert!(s.fly.gear.hook.is_none());
}

#[test]
fn a_glider_goes_far_and_gains_nothing() {
    let mut t = floor();
    t.know(I64Vec3::new(0, FLOOR + 600, 0));
    let mut s = Someone::new(t, 0.0, 150.0, Tool::Glider);
    s.camera.pos.y += 500.0;
    s.go(0.3);
    let from = s.at();
    s.fly.gear.button(false, true);
    s.go(1.0);
    let v = s.fly.gear.gliding().expect("spread");
    assert!(v.z < -120.0 && v.y > -140.0 && v.y < 0.0, "{v}");
    assert!(from.z - s.at().z > 60.0);
    // Down and up again and again gets one no higher.
    let mut g = Gear::default();
    g.hold(Some(Tool::Glider));
    g.button(false, true);
    let empty = Terrain::new(1);
    let mut body = Body {
        at: s.fly.body(&s.camera).unwrap(),
        fall: 0.0,
        on_ground: false,
    };
    let start = body.at.min.y;
    let mut top = f64::MIN;
    for k in 0..60 * 40 {
        let pitch: f64 = if k / 90 % 2 == 0 { -0.7 } else { 0.6 };
        let wants = Wants {
            look: DVec3::new(0.0, pitch.sin(), -pitch.cos()),
            ..Wants::default()
        };
        body.at.min.y += 1e5;
        body.at.max.y += 1e5;
        g.carry(&empty, &mut body, &wants, DVec3::ZERO, FRAME as f64);
        body.at.min.y -= 1e5;
        body.at.max.y -= 1e5;
        if k > 180 {
            top = top.max(body.at.min.y);
        }
    }
    assert!(top < start, "{} over {start}", top - start);
}

/// High over the floor under a spread glider, and going well.
fn gliding() -> Someone {
    let mut t = floor();
    for k in 0..200 {
        t.know(I64Vec3::new(k % 10 - 5, k / 100 + 2, k / 10 % 10 - 5) * 640);
    }
    let mut s = Someone::new(t, 0.0, 150.0, Tool::Glider);
    s.camera.pos.y += 900.0;
    s.go(0.1);
    s.fly.gear.button(false, true);
    s.go(3.0);
    s.fly.gear.button(false, false);
    s
}

/// `a` to `b`, as an angle from -π to π.
fn between(a: f64, b: f64) -> f64 {
    (b - a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

#[test]
fn a_glider_never_turns_on_the_spot() {
    let way = |s: &Someone| {
        let v = s.fly.gear.gliding().expect("spread");
        (-v.x).atan2(-v.z)
    };
    // However fast the mouse goes (pixels a frame).
    for mouse in [5.0, 50.0, 1000.0, 1e6] {
        let mut s = gliding();
        let (mut was, mut view, mut turned) = (way(&s), s.camera.yaw as f64, 0.0);
        let mut at = s.at();
        let mut gone = 0.0;
        for _ in 0..75 {
            s.fly.mouse_motion(&mut s.camera, -mouse, 0.0);
            s.go(FRAME as f64);
            let now = way(&s);
            let round = between(was, now) / FRAME as f64;
            assert!(round.abs() < 1.7, "{mouse}: {round} a second");
            turned += round * FRAME as f64;
            was = now;
            // The view keeps close to it, whatever.
            let nose = s.fly.gear.glide.as_ref().unwrap().yaw;
            let ahead = between(nose, s.camera.yaw as f64);
            assert!(ahead.abs() < 0.67, "{mouse}: {ahead} ahead");
            view = s.camera.yaw as f64;
            gone += (s.at() - at).with_y(0.0).length();
            at = s.at();
        }
        assert!(view.is_finite());
        if mouse >= 50.0 {
            // Round it does come, along a bend with some room in it.
            assert!(turned > 0.8, "{mouse}: only {turned}");
            assert!(gone / turned > 90.0, "{mouse}: {}", gone / turned);
        }
    }
}

#[test]
fn turning_costs_a_glider_speed_and_tips_the_view() {
    let speed = |s: &Someone| s.fly.gear.gliding().unwrap().with_y(0.0).length();
    let mut on = gliding();
    let mut round = gliding();
    for _ in 0..120 {
        on.go(FRAME as f64);
        round.fly.mouse_motion(&mut round.camera, -200.0, 0.0);
        round.go(FRAME as f64);
    }
    assert!(speed(&round) < speed(&on) - 25.0);
    // Over to the left, the way it turns, and level again after.
    assert!((0.1..0.35).contains(&round.fly.gear.roll()));
    assert_eq!(on.fly.gear.roll(), 0.0);
    round.keys(&[Key::SPACE]).go(1.5);
    assert_eq!(round.fly.gear.roll(), 0.0);
    // And then the mouse is as light as ever.
    let was = round.camera.yaw;
    round.fly.mouse_motion(&mut round.camera, -100.0, 0.0);
    assert!((round.camera.yaw - was - 0.25).abs() < 1e-4);
}

/// Someone on foot with nothing in hand.
fn walker(t: Terrain, x: f64, z: f64) -> Someone {
    let mut s = Someone::new(t, x, z, Tool::Glider);
    s.fly.gear.hold(None);
    s
}

/// How far someone goes on in the second after letting go of W, having held
/// it for two, on a floor of `c`; and how far they'd got in the first fifth.
fn coasts(c: Colour) -> (f64, f64) {
    let mut t = Terrain::new(1);
    for (x, z) in (-4..4).flat_map(|x| (-40..8).map(move |z| (x, z))) {
        let at = I64Vec3::new(x * 20, FLOOR - 12, z * 20);
        t.put("brick_2x2", c, at);
    }
    let mut s = walker(t, 3.0, 14.0);
    let from = s.at().z;
    s.keys(&[Key::W]).go(0.2);
    let off = from - s.at().z;
    s.go(1.8);
    let there = s.at().z;
    s.keys(&[]).go(2.0);
    let on = there - s.at().z;
    let end = s.at().z;
    s.go(1.0);
    assert!((s.at().z - end).abs() < 1e-6, "it ends");
    (off, on)
}

#[test]
fn one_slides_on_ice_and_is_slow_to_get_going() {
    let (off, on) = coasts(colour::ICE);
    let (firm_off, firm_on) = coasts(colour::ROCK);
    assert!(on > 50.0 && firm_on < 3.0, "{on} on ice, {firm_on} on rock");
    assert!(off < 0.3 * firm_off, "{off} on ice, {firm_off} on rock");
}

/// A way through to the north, so many units high, under a wall.
fn gap(high: i64) -> Terrain {
    let mut t = floor();
    for y in 0..6 {
        for x in -4..4 {
            let at = I64Vec3::new(x * 20, FLOOR + high + y * 12, -40);
            t.put("brick_2x2", colour::ROCK, at);
            t.put("brick_2x2", colour::ROCK, at + I64Vec3::Z * 20);
        }
    }
    t
}

#[test]
fn one_gets_through_a_gap_as_low_as_one_goes() {
    use Posture::{Crouched, Prone, Standing};
    let least = [(56, Standing), (36, Crouched), (24, Prone), (12, Prone)];
    for (high, needs) in least {
        for how in [Standing, Crouched, Prone] {
            let mut s = walker(gap(high), 3.0, 14.0);
            let held = if how == Crouched {
                vec![Key::SHIFT]
            } else {
                Vec::new()
            };
            if how == Prone {
                s.fly.lie();
            }
            s.keys(&held).go(0.5);
            assert_eq!(s.fly.posture(), how);
            assert!(s.feet().abs() < 0.01, "{}", s.feet());
            let on: Vec<Key> = held.into_iter().chain([Key::W]).collect();
            s.keys(&on).go(4.0);
            let through = how.height() <= needs.height() && high > 12;
            assert_eq!(
                s.at().z < -45.0,
                through,
                "{how:?} under {high}: {}",
                s.at()
            );
        }
    }
}

#[test]
fn getting_up_waits_for_room() {
    for (high, stays) in [(24, Posture::Prone), (36, Posture::Crouched)] {
        let mut s = walker(gap(high), 3.0, 14.0);
        s.fly.lie();
        s.keys(&[Key::W]).go(0.8);
        assert!((-36.0..-4.0).contains(&s.at().z), "{}", s.at());
        // Up, but there's something overhead: as far as it lets them.
        s.fly.lie();
        s.keys(&[]).go(0.5);
        assert_eq!(s.fly.posture(), stays);
        s.keys(&[Key::W]);
        for _ in 0..40 {
            if s.fly.posture() != Posture::Standing {
                s.go(0.1);
            }
        }
        s.go(0.2);
        assert_eq!(s.fly.posture(), Posture::Standing);
        assert!(s.at().z < -45.0 && s.feet().abs() < 0.01);
    }
}

#[test]
fn going_down_and_up_is_smooth() {
    let mut s = walker(floor(), 3.0, 14.0);
    let eye = |s: &Someone| s.at().y + s.fly.lag();
    let mut was = eye(&s);
    let from = was;
    let step = |s: &mut Someone, was: &mut f64| {
        for _ in 0..60 {
            s.go(FRAME as f64);
            let now = eye(s);
            assert!((now - *was).abs() < 6.0, "{was} to {now}");
            *was = now;
        }
    };
    s.fly.lie();
    step(&mut s, &mut was);
    assert!((from - was - 36.0).abs() < 0.1, "{}", from - was);
    // Space gets up, and isn't a jump till it's pressed again.
    s.keys(&[Key::SPACE]);
    step(&mut s, &mut was);
    assert_eq!(s.fly.posture(), Posture::Standing);
    assert!((from - was).abs() < 0.1, "{}", from - was);
    s.keys(&[]).go(0.1);
    s.keys(&[Key::SPACE]).go(0.1);
    assert!(s.feet() > 10.0);
}

#[test]
fn crouched_nobody_goes_over_an_edge() {
    // The floor ends at x = 160 and z = -160.
    for (low, falls) in [(false, true), (true, false)] {
        let mut s = walker(floor(), 100.0, -100.0);
        s.camera.yaw = -0.6;
        s.keys(if low {
            &[Key::W, Key::SHIFT]
        } else {
            &[Key::W]
        });
        s.go(6.0);
        assert_eq!(s.feet() < -1.0, falls, "{}", s.at());
        if low {
            // Right up to it, in the corner.
            assert!(s.at().x > 160.0 && s.at().z < -160.0, "{}", s.at());
        }
    }
    // A step down isn't an edge.
    let mut t = floor();
    pile(&mut t, colour::ROCK, (-2..2).map(|x| (x, 0, -1)));
    let mut s = walker(t, 3.0, 14.0);
    s.keys(&[Key::W, Key::SHIFT]).go(2.0);
    assert!(s.at().z < -40.0 && s.feet().abs() < 0.01, "{}", s.at());
}

#[test]
fn a_gamepads_b_crouches_and_held_lies_down() {
    let mut s = walker(floor(), 3.0, 14.0);
    let mut press = |secs: f64| {
        s.keys(&[Key::PAD_B]).go(secs);
        s.keys(&[]).go(0.2);
        s.fly.posture()
    };
    assert_eq!(press(0.1), Posture::Crouched);
    assert_eq!(press(0.1), Posture::Standing);
    assert_eq!(press(0.6), Posture::Prone);
    assert_eq!(press(0.1), Posture::Standing);
}

#[test]
fn using_a_tool_gets_one_up() {
    let mut s = Someone::new(wall(colour::ROCK, 14), 3.0, 14.0, Tool::Picks);
    s.fly.lie();
    s.go(0.5);
    assert_eq!(s.fly.posture(), Posture::Prone);
    s.fly.gear.button(false, true);
    s.keys(&[Key::W]).go(1.0);
    assert!(s.climbing() && s.fly.posture() == Posture::Standing);
    // Not where there's no room: nothing's thrown from under there.
    let mut s = Someone::new(gap(24), 3.0, 14.0, Tool::Hook);
    s.fly.lie();
    s.keys(&[Key::W]).go(0.8);
    s.keys(&[]);
    s.fly.gear.button(false, true);
    s.go(0.5);
    assert!(s.fly.gear.hook.is_none() && s.fly.posture() == Posture::Prone);
}

#[test]
fn every_tool_is_a_piece_and_says_how_it_works() {
    let reg = brickstead_common::shape::ShapeRegistry::builtin();
    for tool in Tool::ALL {
        assert!(reg.by_name(tool.name()).is_some());
        assert_eq!(Tool::of(tool.name()), Some(tool));
        assert!(!tool.hint(&Default::default(), false).is_empty());
    }
    assert_eq!(Tool::of("brick_2x4"), None);
}

#[test]
fn a_glider_rises_with_the_air_and_goes_with_the_wind() {
    let after = |air: DVec3| {
        let mut s = gliding();
        let from = s.at();
        for _ in 0..(4.0 / FRAME as f64) as usize {
            s.fly.air = air;
            s.go(FRAME as f64);
        }
        s.at() - from
    };
    let (still, up) = (after(DVec3::ZERO), after(DVec3::Y * 220.0));
    assert!(still.y < 0.0 && up.y > 300.0, "{still} {up}");
    // Down again where it sinks, and along with a wind.
    assert!(after(DVec3::Y * -80.0).y < still.y - 100.0);
    assert!((after(DVec3::X * 400.0) - still).x > 300.0);
    // Not even a tornado throws one through the sky without end.
    let wild = after(DVec3::new(9000.0, 9000.0, 0.0));
    assert!(wild.length() < 4.0 * 2500.0, "{wild}");
}

#[test]
fn a_tornado_drags_one_along_and_a_breeze_does_not() {
    let after = |air: DVec3| {
        let mut s = gliding();
        s.fly.gear = Default::default();
        s.fly.walking = true;
        let from = s.at();
        for _ in 0..60 {
            s.fly.air = air;
            s.go(FRAME as f64);
        }
        s.at() - from
    };
    let still = after(DVec3::ZERO);
    assert!((after(DVec3::X * 400.0) - still).length() < 1.0);
    assert!((after(DVec3::X * 2000.0) - still).x > 100.0);
}
