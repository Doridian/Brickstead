//! How the ground and the weather are to drive on.

use super::showroom::vehicles;
use super::*;
use brickstead_common::colour as c;
use brickstead_common::power::{Input, Key};
use brickstead_common::shape::Colour;
use brickstead_common::water::{Fluid, Q};
use glam::Vec3;

/// The ready buggy on ground of `colour` high over the land, in `weather`, if
/// asked with a roof over it or with `deep` units of water, and somebody at its
/// wheel. Which body it is.
fn buggy(colour: Colour, weather: Weather, roof: bool, deep: i64) -> (Server, ClientEnd, usize) {
    let mut server = Server::new(1, None);
    server.forced = Some((weather.into(), u64::MAX));
    let y = server.wg.surface_height(5, 5).div_euclid(4) * 4 + 1000;
    for x in -12..12 {
        for z in -20..6 {
            let at = I64Vec3::new(x * 60, y, z * 60);
            let level = Default::default();
            put_piece(&mut server, "plate_6x6", colour, level, at, true);
            if roof {
                let at = at + I64Vec3::Y * 400;
                put_piece(&mut server, "plate_6x6", c::ROCK, level, at, true);
            }
        }
    }
    let (from, to) = ((y + 4) * Q, (y + 4 + deep) * Q);
    if deep > 0 {
        for (x, z) in (-60..60).flat_map(|x| (-110..30).map(move |z| (x, z))) {
            let water = [(from, to, false, Fluid::Water)];
            server.world.set_fluid(x, z, from, to, &water);
        }
    }
    let reg = ShapeRegistry::builtin();
    let at = I64Vec3::new(-40, y + 34, -60);
    let (_, bricks, cables, seat) = vehicles(&reg, at).swap_remove(1);
    let (_, id) = server.set_loose(&bricks, &cables, I64Vec3::ZERO, 1.0);
    let a = join(&mut server, at.as_dvec3() + DVec3::Y * 100.0);
    for _ in 0..60 {
        server.tick();
    }
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    for _ in 0..15 {
        server.tick();
    }
    let k = server.constructs.iter().position(|c| c.id == id).unwrap();
    assert!(server.constructs[k].ride.is_some());
    (server, a, k)
}

/// How far (units) it gets in 3 s from standing.
fn goes(colour: Colour, weather: Weather, roof: bool, deep: i64) -> f64 {
    let (mut server, a, k) = buggy(colour, weather, roof, deep);
    let body = server.constructs[k].body;
    let from = server.physics.pose(body).0;
    a.send(ClientMsg::Drive(Input::keys(Key::W.bit()))).unwrap();
    for _ in 0..3 * TICK_HZ {
        server.tick();
    }
    server.physics.pose(body).0.distance(from)
}

/// How far it slides, sent off sideways at `speed` (metres a second).
fn slides(colour: Colour, weather: Weather, deep: i64, speed: f32) -> f64 {
    let (mut server, _a, k) = buggy(colour, weather, false, deep);
    let body = server.constructs[k].body;
    let (at, rot) = server.physics.pose(body);
    let (speed, spin) = (Vec3::X * speed, Vec3::ZERO);
    server
        .physics
        .go_on(body, at, rot, crate::physics::Motion { at, speed, spin });
    for _ in 0..2 * TICK_HZ {
        server.tick();
    }
    server.physics.pose(body).0.distance(at)
}

#[test]
fn mud_snow_and_sand_are_slower_than_a_road() {
    let dry = |colour| goes(colour, Weather::Clear, false, 0);
    let wet = |colour| goes(colour, Weather::Rain, false, 0);
    let (road, sand, snow) = (dry(c::ASPHALT), dry(c::SAND), dry(c::SNOW));
    let (earth, mud) = (dry(c::SOIL), wet(c::SOIL));
    println!(
        "in 3 s: road {road:.0}, earth {earth:.0}, sand {sand:.0}, snow {snow:.0}, mud {mud:.0}"
    );
    println!(
        "wet road {:.0}, turf {:.0} dry and {:.0} wet",
        wet(c::ASPHALT),
        dry(c::TURF),
        wet(c::TURF)
    );
    assert!(road > 500.0, "{road}");
    assert!(sand < 0.85 * road && snow < 0.9 * road, "{sand} {snow}");
    assert!(mud < 0.75 * earth, "{mud}, {earth}");
    // Under a roof it's dry.
    let kept = goes(c::SOIL, Weather::Rain, true, 0);
    assert!((kept - earth).abs() < 0.05 * earth, "{kept}, {earth}");
}

#[test]
fn a_wet_road_holds_worse_and_water_on_it_lets_wheels_ride_up() {
    let [dry, wet, icy] = [
        (c::ASPHALT, Weather::Clear),
        (c::ASPHALT, Weather::Rain),
        (c::ICE, Weather::Clear),
    ]
    .map(|(on, w)| slides(on, w, 0, 3.0));
    println!("sideways at 3 m/s: {dry:.0} on a dry road, {wet:.0} on a wet one, {icy:.0} on ice");
    assert!(wet > 1.2 * dry && icy > wet, "{dry} {wet} {icy}");
    let [road, puddle] = [0, 4].map(|deep| slides(c::ASPHALT, Weather::Rain, deep, 8.0));
    println!("at 8 m/s: {road:.0} on a wet road, {puddle:.0} on one under water");
    assert!(puddle > 1.2 * road, "{road} {puddle}");
}

#[test]
fn water_slows_wheels_the_deeper_it_is() {
    let [dry, shallow, deep] = [0, 4, 12].map(|d| goes(c::ASPHALT, Weather::Clear, false, d));
    println!(
        "in 3 s: {dry:.0} on dry land, {shallow:.0} through a plate of water, {deep:.0} through three"
    );
    assert!(
        shallow < 0.97 * dry && deep < 0.85 * shallow,
        "{dry} {shallow} {deep}"
    );
}

/// Whatever the weather over it, nothing's wet or snowed on under wheels in
/// space or the backrooms.
#[test]
fn it_never_rains_on_wheels_in_space_or_the_backrooms() {
    use brickstead_worldgen::realms::{rooms, space};
    let mut server = Server::new(1, None);
    for weather in [Weather::Rain, Weather::Snowstorm] {
        server.forced = Some((weather.into(), u64::MAX));
        for y in [space::FLOATS_FROM, 1e6, rooms::TOP as f64 - 100.0, -1e6] {
            let here = server.weathered(DVec3::new(50.0, y, 50.0), None);
            assert_eq!((here.wet, here.snow), (0.0, 0.0), "{weather:?} at {y}");
        }
    }
}
