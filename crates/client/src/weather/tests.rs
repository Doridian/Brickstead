//! Tests of `weather.rs`.

use super::*;

/// A roof over the camera shows in the heightmap; open ground beside
/// it is lower.
#[test]
fn roofs_are_found() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let place = |world: &mut World, x: i64, y: i64, z: i64| {
        world
            .place(
                &reg,
                brickstead_common::world::Brick {
                    kind: brickstead_common::shape::BrickKind {
                        shape: reg.by_name("plate_4x4").unwrap(),
                        colour: brickstead_common::colour::RED,
                    },
                    pos: glam::I64Vec3::new(x, y, z),
                    orient: Default::default(),
                    flags: Default::default(),
                    state: 0,
                },
            )
            .unwrap();
    };
    place(&mut world, 0, 0, 0);
    place(&mut world, 0, 300, 0);
    let mut w = WeatherState::new(1);
    let cam = DVec3::new(15.0, 100.0, 15.0);
    // There are two sections, and each update does one at least.
    let (origin, h) = (0..2)
        .find_map(|_| w.update(0.1, cam, None, Some((&reg, &world)), None).0.roofs)
        .expect("built by the second update");
    let at = |h: &[f32], x: f64, z: f64| {
        let i = ((x - origin.x) / ROOF_CELL as f64) as usize;
        let j = ((z - origin.z) / ROOF_CELL as f64) as usize;
        h[j * ROOF_CELLS + i]
    };
    assert_eq!(at(&h, 15.0, 15.0), 304.0);
    assert_eq!(at(&h, -15.0, 15.0), f32::MIN);
    // Not again straight away.
    assert!(
        w.update(0.1, cam, None, Some((&reg, &world)), None)
            .0
            .roofs
            .is_none()
    );
    // Nor later on, but for what's built or taken away.
    let mut later = |world: &World| {
        let (view, _) = w.update(1.0, cam, None, Some((&reg, world)), None);
        view.roofs.map(|(_, h)| at(&h, 15.0, 15.0))
    };
    assert_eq!(later(&world), None);
    place(&mut world, 0, 400, 0);
    assert_eq!(later(&world), Some(404.0));
    assert_eq!(later(&world), None);
    world.remove_section(brickstead_common::lattice::SectionPos::default());
    assert_eq!(later(&world), Some(f32::MIN));
}

/// Storms come in gusts: slack at times, hard at others, never all at
/// once.
#[test]
fn storms_come_in_gusts() {
    let all: Vec<f64> = (0..6000).map(|i| gusting(i as f64 * 0.05)).collect();
    let part = |f: fn(f64) -> bool| all.iter().filter(|&&g| f(g)).count() as f64 / 6000.0;
    assert!(part(|g| g < 0.2) > 0.1 && part(|g| g > 0.8) > 0.05);
    assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.12));
}

/// In a storm, lightning strikes before long, and its thunder follows
/// later the further it struck.
#[test]
fn storms_strike_and_thunder() {
    let mut w = WeatherState::new(3);
    let storm = Some((0.0, Some(Weather::Storm.into())));
    let (mut flashes, mut thunder) = (0, 0);
    for _ in 0..(60 * 30) {
        let (view, sounds) = w.update(1.0 / 30.0, DVec3::ZERO, storm, None, None);
        flashes += (!view.lightning.flashes.is_empty()) as u32;
        thunder += sounds
            .iter()
            .filter(|(s, ..)| matches!(s, Sound::Thunder { .. } | Sound::SkyThunder))
            .count();
        assert_eq!(view.here[3], 1.0);
    }
    assert!(flashes >= 3, "{flashes} flashes in a minute");
    assert!(thunder >= 2, "{thunder} thunder in a minute");
    // Clear: none.
    let mut w = WeatherState::new(3);
    let clear = Some((0.0, Some(Weather::Clear.into())));
    for _ in 0..(60 * 30) {
        let (view, sounds) = w.update(1.0 / 30.0, DVec3::ZERO, clear, None, None);
        assert_eq!(view.lightning.light, 0.0);
        assert!(
            !sounds
                .iter()
                .any(|(s, ..)| matches!(s, Sound::Thunder { .. }))
        );
        assert_eq!(heard(&w, view.here), [0.0; 4]);
    }
}

/// How loud the patter, the downpour, the drumming on the roof and the
/// wind are.
fn heard(w: &WeatherState, here: [f32; 4]) -> [f32; 4] {
    let mut mix = [0.0; Ambience::ALL.len()];
    w.ambience(here, &mut mix);
    use Ambience::*;
    [Patter, Downpour, Roof, Wind].map(|a| mix[a as usize])
}

/// Rain patters and pours, and drums on a roof instead; snow only has
/// wind.
#[test]
fn rain_and_snow_are_heard_apart() {
    let mut w = WeatherState::new(3);
    let [patter, pour, roof, wind] = heard(&w, [1.0, 1.0, 0.0, 0.0]);
    assert!(patter > 0.6 && pour > 0.9 && roof == 0.0 && wind < 0.2);
    let [patter, pour, ..] = heard(&w, [1.0, 0.2, 0.0, 0.0]);
    assert!(patter > 5.0 * pour);
    for snow in [0.5, 1.0] {
        let [patter, pour, _, wind] = heard(&w, [1.0, 1.0, snow, 0.0]);
        assert!(patter == 0.0 && pour == 0.0 && wind > 0.3);
    }
    w.muffled = 1.0;
    let [patter, pour, roof, _] = heard(&w, [1.0, 1.0, 0.0, 0.0]);
    assert!(patter < 0.2 && pour < 0.4 && roof > 0.6);
    assert_eq!(heard(&w, [0.0; 4]), [0.0; 4]);
}

/// The realms have no weather, to see or hear, whatever it does in the
/// world between them.
#[test]
fn realms_have_no_weather() {
    let storm = Some((0.0, Some(Weather::Storm.into())));
    for y in [realms::LAVA_LEVEL as f64 + 100.0, 53_000.0] {
        let mut w = WeatherState::new(3);
        // Thunder and rain on their way as we leave the world.
        for _ in 0..(20 * 30) {
            w.update(1.0 / 30.0, DVec3::ZERO, storm, None, None);
        }
        for _ in 0..(60 * 30) {
            let (view, sounds) = w.update(1.0 / 30.0, DVec3::Y * y, storm, None, None);
            assert_eq!(view.here, [0.0; 4], "at {y}");
            assert!(
                view.lightning.light == 0.0 && view.lightning.flashes.is_empty(),
                "at {y}"
            );
            assert!(sounds.is_empty(), "at {y}: {sounds:?}");
            assert_eq!(heard(&w, view.here), [0.0; 4], "at {y}");
        }
    }
}

/// Whatever time a server says it is, and since when there's weather: it's
/// worked out as fast as ever, and comes to numbers.
#[test]
fn odd_times_from_a_server_are_no_trouble() {
    use crate::session::sane;
    let odd = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MAX,
        f64::MIN,
        1e18,
        -1e18,
        f64::MIN_POSITIVE,
        -1.0,
    ]
    .map(sane);
    let since = std::time::Instant::now();
    for secs in odd {
        for forced in std::iter::once(None).chain(Weather::ALL.iter().copied().map(Some)) {
            let forced = forced.map(|kind| Forced {
                kind,
                x: secs,
                z: -secs,
                since: -secs,
            });
            let mut w = WeatherState::new(3);
            w.year = brickstead_common::season::year(secs, true);
            for _ in 0..3 {
                let cam = DVec3::new(0.0, 300.0, 0.0);
                let (view, _) = w.update(0.1, cam, Some((secs, forced)), None, None);
                assert!(view.here.iter().all(|x| x.is_finite()), "{secs} {forced:?}");
                assert!(
                    w.air(cam, 0.5, (secs, forced)).is_finite(),
                    "{secs} {forced:?}"
                );
            }
        }
    }
    println!("{:?}", since.elapsed());
}
