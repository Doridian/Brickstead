use glam::{DQuat, DVec3, I64Vec3};

use super::constructs::{Glide, SERVER_TICK, followers, roll};
use super::globals::WAVE_PERIOD;
use super::meshes::STUD_SIDES;
use super::see_through::CLOUD_BASE;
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
    use superbrick_common::{colour, water::Fluid};
    use superbrick_worldgen::waves;
    let (terrain, clouds) = (shaders::TERRAIN, shaders::CLOUDS);
    for (source, name, ours) in [
        (terrain, "WATER_COLOUR", Fluid::Water.colour().0 as f64),
        (terrain, "LAVA_COLOUR", Fluid::Lava.colour().0 as f64),
        (terrain, "AETHER_COLOUR", Fluid::Aether.colour().0 as f64),
        (terrain, "MAGMA_COLOUR", colour::MAGMA.0 as f64),
        (terrain, "LAVA_OPEN", crate::water::LAVA_OPEN as f64),
        (terrain, "WAVE_PERIOD", WAVE_PERIOD),
        (terrain, "WAVE_SIDE", waves::SIDE as f64),
        (terrain, "CURRENT_SIDE", crate::water::CURRENT_SIDE as f64),
        (terrain, "LIGHT_CELL", crate::light::CELL as f64),
        (terrain, "LIGHT_DIM", crate::light::DIM as f64),
        (terrain, "ICE_COLOUR", colour::ICE.0 as f64),
        (shaders::STUDS, "SEGMENTS", STUD_SIDES as f64),
        (clouds, "CLOUD_BASE", CLOUD_BASE),
    ] {
        assert_eq!(shader_const(source, name), ours, "{name}");
    }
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

#[test]
fn glides_reach_each_target_in_a_tick() {
    let mut g = Glide::new(DVec3::ZERO);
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
    let mut g = Glide::new(DVec3::new(10.0, 0.0, 0.0));
    let quarter = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    g.retarget(DVec3::ZERO, quarter);
    g.advance(1.0);
    let (at, rot) = g.place(DVec3::new(10.0, 5.0, 0.0));
    assert!((at - DVec3::new(5.0, 0.0, 0.0)).length() < 1e-9, "{at}");
    assert_eq!(rot, quarter);
}
