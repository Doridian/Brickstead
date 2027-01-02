use brickstead_common::lattice::WorldBox;
use glam::{DQuat, DVec3, I64Vec3};

use super::constructs::{Glide, SERVER_TICK, followers, roll};
use super::deep_glass;
use super::globals::WAVE_PERIOD;
use super::meshes::STUD_SIDES;
use super::see_through::CLOUD_BASE;
use super::targets::HEAT_PART;
use crate::shaders;
/// The number a shader has as `const name`.
fn shader_const(source: &str, name: &str) -> f64 {
    let value = source
        .lines()
        .find_map(|l| l.strip_prefix(&format!("const {name} = ")))
        .unwrap_or_else(|| panic!("no const {name}"));
    let value = value.split(';').next().unwrap();
    value.trim_end_matches('u').parse().expect("a number")
}

/// What the shaders and the rest both go by is the same in both.
#[test]
fn shaders_agree_on_constants() {
    use brickstead_common::{colour, water::Fluid};
    use brickstead_worldgen::{swell, waves};
    let long = (0..swell::COUNT)
        .position(swell::is_long)
        .expect("long waves");
    let (terrain, clouds) = (shaders::TERRAIN, shaders::CLOUDS);
    for (source, name, ours) in [
        (terrain, "WATER_COLOUR", Fluid::Water.colour().0 as f64),
        (terrain, "LAVA_COLOUR", Fluid::Lava.colour().0 as f64),
        (terrain, "AETHER_COLOUR", Fluid::Aether.colour().0 as f64),
        (terrain, "MAGMA_COLOUR", colour::MAGMA.0 as f64),
        (terrain, "LAVA_OPEN", crate::water::LAVA_OPEN as f64),
        (terrain, "WAVE_PERIOD", WAVE_PERIOD),
        (terrain, "WAVE_SIDE", waves::SIDE as f64),
        (terrain, "SWELL_WAVES", swell::COUNT as f64),
        (terrain, "SWELL_SIZES", swell::SIZES as f64),
        (terrain, "LONG_WAVES", long as f64),
        (terrain, "CURRENT_SIDE", crate::water::CURRENT_SIDE as f64),
        (terrain, "LIGHT_CELL", crate::light::CELL as f64),
        (terrain, "SIGHT_SIDE", crate::sight::SIDE as f64),
        (terrain, "ICE_COLOUR", colour::ICE.0 as f64),
        (terrain, "LAVA_FADES", crate::glide::LAVA_FADES),
        (terrain, "COOLS", crate::cooling::COOLS),
        (shaders::STUDS, "SEGMENTS", STUD_SIDES as f64),
        (clouds, "CLOUD_BASE", CLOUD_BASE),
        (shaders::HEAT, "HEAT_PART", HEAT_PART as f64),
        (shaders::DEEP_GLASS, "LAYERS_PART", deep_glass::PART as f64),
        (shaders::DEEP_GLASS, "LAYERS_SEEN", deep_glass::SEEN as f64),
        (
            shaders::DEEP_GLASS,
            "LAYER_STEPS",
            4.0 * deep_glass::COUNTS as f64,
        ),
    ] {
        assert_eq!(shader_const(source, name), ours, "{name}");
    }
    // (Hulls come after what moving lights see.)
    let gaps = crate::sight::SIDE + 1;
    let hulls = format!("SIGHTS_AT + {} * {gaps} * {gaps};", crate::sight::MOST);
    assert!(terrain.contains(&format!("HULLS_AT = {hulls}")));
}

#[test]
fn wheels_roll_the_way_they_go() {
    // Rolling a quarter of its rim along: a quarter turn, and the
    // point at the bottom (where it touches) stays where it was.
    let r = 30.0;
    let moved = DVec3::new(-r * std::f64::consts::FRAC_PI_2, 0.0, 0.0);
    let a = roll(moved, DVec3::Z, r);
    assert!((a - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    // The point that'll touch next, a quarter turn back: ahead of the
    // axle, at its height.
    let ahead = DVec3::new(-r, 0.0, 0.0);
    let after = moved + DQuat::from_axis_angle(DVec3::Z, a) * ahead;
    assert!(
        (after - DVec3::new(moved.x, -r, 0.0)).length() < 1e-9,
        "{after}"
    );
    assert_eq!(roll(DVec3::new(0.0, 0.0, 5.0), DVec3::Z, r), 0.0);
}

/// Of something 60 wide, 40 high and 120 long around `centre`.
fn glide(centre: DVec3) -> Glide {
    let (mid, half) = (centre.as_i64vec3(), I64Vec3::new(30, 20, 60));
    let bounds = WorldBox {
        min: mid - half,
        max: mid + half,
    };
    Glide::new(centre, bounds)
}

#[test]
fn glides_reach_each_target_in_a_tick() {
    let mut g = glide(DVec3::ZERO);
    g.retarget(DVec3::new(0.0, -30.0, 0.0), DQuat::IDENTITY);
    assert_eq!(g.now().0.y, 0.0);
    g.advance(SERVER_TICK / 2.0);
    assert!((g.now().0.y + 15.0).abs() < 1e-9);
    g.advance(SERVER_TICK);
    assert_eq!(g.now().0.y, -30.0);
    // A new target mid-glide starts from where it's drawn.
    g.retarget(DVec3::new(0.0, -90.0, 0.0), DQuat::IDENTITY);
    g.advance(SERVER_TICK / 2.0);
    assert!((g.now().0.y + 60.0).abs() < 1e-9);
}

#[test]
fn gears_turn_with_the_wheel_they_drive() {
    let (a, b) = (I64Vec3::ZERO, I64Vec3::X);
    let parts = [
        // A train with a motor, a small gear, a medium gear turning
        // half as fast the other way, and a wheel on its axle; one
        // with only a propeller and an axle; a gear alone.
        (Some((a, 1.0)), false, false),
        (Some((a, 1.0)), false, false),
        (Some((a, -0.5)), false, false),
        (Some((a, -0.5)), true, false),
        (Some((b, 1.0)), false, true),
        (Some((b, 1.0)), false, false),
        (None, false, false),
    ];
    assert_eq!(
        followers(&parts),
        vec![
            Some((3, -2.0)),
            Some((3, -2.0)),
            Some((3, 1.0)),
            None,
            None,
            Some((4, 1.0)),
            None
        ]
    );
}

#[test]
fn a_turned_construct_turns_around_its_centre() {
    let mut g = glide(DVec3::new(10.0, 0.0, 0.0));
    let quarter = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    g.retarget(DVec3::ZERO, quarter);
    g.advance(1.0);
    let (at, rot) = g.place(DVec3::new(10.0, 5.0, 0.0));
    assert!((at - DVec3::new(5.0, 0.0, 0.0)).length() < 1e-9, "{at}");
    assert_eq!(rot, quarter);
}

/// Joining, or made anew of what broke: it doesn't fly in from where it was
/// built.
#[test]
fn a_construct_is_where_its_first_said_to_be_at_once() {
    let there = (DVec3::new(9000.0, -50.0, 3.0), DQuat::from_rotation_z(1.5));
    let mut g = glide(DVec3::ZERO);
    g.retarget(there.0, there.1);
    assert_eq!(g.now(), there);
    // From there it glides, and so does what falls from where it was built.
    g.advance(SERVER_TICK);
    g.retarget(there.0 + DVec3::X * 90.0, there.1);
    assert_eq!(g.now(), there);
    let mut g = glide(DVec3::ZERO);
    g.retarget(DVec3::Y * -2.0, DQuat::from_rotation_z(0.1));
    assert_eq!(g.now().0, DVec3::ZERO);
}

/// From its side or its roof, by the short way and over its edges, and it
/// takes a moment, whatever little's said of it meanwhile.
#[test]
fn whats_set_upright_turns_over_the_ground() {
    use std::f64::consts::{FRAC_PI_2, PI};
    let corners = |g: &Glide| {
        let at = |k: i32, s: f64| if k == 0 { -s } else { s };
        (0..8)
            .map(|k| DVec3::new(at(k & 1, 30.0), at(k & 2, 20.0), at(k & 4, 60.0)))
            .map(|p| g.place(p).0.y)
            .fold(f64::MAX, f64::min)
    };
    for (turn, high) in [
        (FRAC_PI_2, 30.0),
        (-FRAC_PI_2, 30.0),
        (PI, 20.0),
        (1.2, 40.0),
    ] {
        for yaw in [0.0, 2.5, -2.5] {
            let heading = DQuat::from_rotation_y(yaw);
            let mut g = glide(DVec3::ZERO);
            g.retarget(
                DVec3::new(500.0, high, 0.0),
                heading * DQuat::from_rotation_z(turn),
            );
            let ground = corners(&g);
            g.advance(5.0);
            let up = DVec3::new(510.0, 20.0, 0.0);
            // (The same way round, said by the other quaternion for it.)
            g.retarget(up, -heading);
            let (mut before, mut went) = (g.now().1, 0.0);
            for frame in 1..=20 {
                g.advance(1.0 / 60.0);
                if frame % 2 == 0 {
                    g.retarget(up - DVec3::Y * 0.01, -heading);
                }
                let now = g.now().1;
                let step = before.angle_between(now);
                assert!(step < 0.35, "{turn} {yaw}: {step} in a frame");
                went += step;
                before = now;
                let low = corners(&g) - ground.min(0.0);
                assert!(low > -0.1, "{turn} {yaw}: {low} at frame {frame}");
            }
            assert!((went - turn.abs()).abs() < 0.01, "{turn}: went {went}");
            assert!(g.now().0.distance(up) < 0.1);
        }
    }
}

/// How something going 500 units a second is drawn, frame by frame (units a
/// second), from its second second on: told of every tick, but that `held`
/// says how many ticks late what's said in one comes. What's said later
/// doesn't overtake it.
fn drawn_speeds(held: impl Fn(u32) -> u32) -> Vec<f64> {
    let mut g = glide(DVec3::ZERO);
    let mut out = Vec::new();
    let (mut tick, mut free) = (0, 0.0f64);
    for frame in 0..600 {
        let now = frame as f64 / 60.0;
        loop {
            let comes = free.max((tick + held(tick)) as f64 * SERVER_TICK);
            if comes > now {
                break;
            }
            free = comes;
            let at = DVec3::X * 500.0 * tick as f64 * SERVER_TICK;
            g.retarget(at, DQuat::IDENTITY);
            tick += 1;
        }
        let was = g.now().0.x;
        g.advance(1.0 / 60.0);
        if now > 2.0 {
            out.push((g.now().0.x - was) * 60.0);
        }
    }
    out
}

/// Near, all's as prompt as ever; and with packets lost, what comes late and
/// in heaps is no standing still and jumping.
#[test]
fn a_vehicle_goes_evenly_with_the_network_slow() {
    let near = drawn_speeds(|_| 0);
    assert!(near.iter().all(|v| (v - 500.0).abs() < 1.0), "{near:?}");
    let slow = drawn_speeds(|t| if t % 30 == 0 { 6 } else { 0 });
    let still = slow.iter().filter(|v| **v < 20.0).count();
    let most = slow.iter().copied().fold(0.0, f64::max);
    let of = slow.len();
    assert!(still * 20 < of && most < 600.0, "{still} of {of}, {most}");
}
