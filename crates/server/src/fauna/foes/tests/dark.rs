//! Those of the backrooms, on the map of real ones.

use brickstead_common::shape::ShapeRegistry;
use brickstead_worldgen::WorldGen;
use brickstead_worldgen::realms::rooms::{Floor, Kind};
use glam::IVec2;

use super::*;
use crate::ground::{Changed, Store, tile};

/// A car park, which has few walls, round a place where the lamps are out,
/// and one where they're on.
fn car_park() -> (Map, DVec3) {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(5, &reg);
    let f = Floor::all(5, 3).next().unwrap();
    assert_eq!(f.kind, Kind::Garage);
    // (Where the one goes over into the other: +x and round there it's dark.)
    let mut along = (0..9000).map(|k| {
        let (x, z) = (k % 300, k / 300);
        DVec3::new(
            x as f64 * 100.0 + 5.0,
            f.floor as f64,
            z as f64 * 700.0 + 305.0,
        )
    });
    let all = |mid: DVec3, r: i32, dark: bool| {
        let round = (-r..=r).flat_map(|z| (-r..=r).map(move |x| (x as f64, z as f64)));
        let mut each = round.map(|(x, z)| f.is_dark(mid.x + 80.0 * x, mid.z + 80.0 * z));
        each.all(|d| d == dark)
    };
    let at =
        along.find(|&p| all(p + DVec3::X * 600.0, 6, true) && all(p - DVec3::X * 500.0, 3, false));
    let at = at.expect("an edge");
    let (layer, mid) = way::tile_of(at);
    let mut map = Map::default();
    let store = Store::default();
    for d in (-3..=3).flat_map(|z| (-3..=3).map(move |x| IVec2::new(x, z))) {
        let changed = Changed {
            level: f.floor + 5,
            ..Changed::default()
        };
        map.tiles.insert(
            (layer, mid + d),
            tile(&wg, &reg, &store, (layer, mid + d), changed),
        );
    }
    (map, at)
}

/// The nearest place to `p` that's light, or isn't, with room round it.
fn nearest(s: &Fighting, p: DVec3, light: bool) -> DVec3 {
    let round = (0..4000).map(|k| {
        let r = 12.0 * (k as f64).sqrt();
        p + way::ahead(k as f64 * 2.4) * r
    });
    let m = medium(Species::Wireman);
    let look = Look::new(&s.f.map, p.y);
    let mut free = round.filter(|q| {
        let open = |k: i32| {
            let to = *q + way::ahead(k as f64 * 0.785) * 60.0;
            way::straight(&look, &m, *q, to, 0.0) && s.f.in_light(to) == light
        };
        s.f.in_light(*q) == light && (0..8).all(open)
    });
    free.next().expect("such a place")
}

#[test]
fn it_is_light_by_the_lamps_and_nowhere_else() {
    let (map, at) = car_park();
    let mut s = Fighting::new(map, at);
    let f = Floor::at(5, at.y as i64 + 5).unwrap();
    let (mut lit, mut dark, mut wrong) = (0, 0, 0);
    for (x, z) in (-40..40).flat_map(|z| (-40..40).map(move |x| (x, z))) {
        let p = at + DVec3::new(x as f64 * 40.0, 0.0, z as f64 * 40.0);
        // (Well within what's lit, or isn't.)
        let same = |d: &DVec3| f.is_dark(p.x + d.x, p.z + d.z) == f.is_dark(p.x, p.z);
        let round = (0..8).map(|k| way::ahead(k as f64 * 0.785) * 230.0);
        if !round.collect::<Vec<_>>().iter().all(same) || s.f.map.at(p).is_none() {
            continue;
        }
        let light = s.f.in_light(p);
        *(if light { &mut lit } else { &mut dark }) += 1;
        wrong += (light == f.is_dark(p.x, p.z)) as i32;
    }
    assert!(lit > 50 && dark > 50, "{lit} {dark}");
    assert!(wrong * 10 < lit + dark, "{wrong} of {lit} and {dark}");
    // One that needs power is one only while it has some.
    let spot = nearest(&s, at, true);
    for lamp in s.f.map.tiles.values_mut().flat_map(|t| &mut t.lamps) {
        lamp.powered = true;
    }
    s.f.mind_lamps(|_| false);
    assert!(!s.f.in_light(spot));
    s.f.mind_lamps(|_| true);
    assert!(s.f.in_light(spot));
}

#[test]
fn in_the_dark_they_come_for_one_and_in_the_light_they_stay_off() {
    for species in [Species::Grin, Species::Wireman] {
        let (map, at) = car_park();
        let mut s = Fighting::new(map, at);
        let dark = nearest(&s, at + DVec3::X * 500.0, false);
        s.feet = dark;
        s.step();
        let g = s.put(species, nearest(&s, dark + DVec3::X * 260.0, false));
        for k in 0..25 * TICK_HZ as u64 {
            // (Somebody who's still makes no noise.)
            s.feet = dark + DVec3::Z * if k % 20 < 10 { 0.0 } else { 45.0 };
            s.step();
        }
        assert!(!s.hurt().is_empty(), "{species:?} never got there");
        // And by a lamp, with them near.
        let lit = nearest(&s, dark, true);
        (s.feet, s.deeds) = (lit, Vec::new());
        s.f.set_on(g, 1, s.now);
        for k in 0..20 * TICK_HZ as u64 {
            s.feet = lit + DVec3::Z * if k % 20 < 10 { 0.0 } else { 20.0 };
            s.step();
        }
        assert!(s.hurt().len() <= 1, "{species:?}: {:?}", s.hurt());
    }
}

#[test]
fn a_wireman_does_not_hear_who_stands_still() {
    let (map, at) = car_park();
    let mut s = Fighting::new(map, at);
    let dark = nearest(&s, at + DVec3::X * 500.0, false);
    s.feet = dark;
    // (Having come there is a noise.)
    s.run(2);
    s.put(
        Species::Wireman,
        nearest(&s, dark + DVec3::X * 350.0, false),
    );
    for _ in 0..5 * TICK_HZ {
        s.step();
    }
    assert!(s.hurt().is_empty());
    assert!(s.f.groups.values().all(|g| g.after.is_none()));
}

#[test]
fn a_grin_covers_its_eyes_before_a_flashlight() {
    let (map, at) = car_park();
    let mut s = Fighting::new(map, at);
    let dark = nearest(&s, at + DVec3::X * 500.0, false);
    s.feet = dark;
    s.step();
    let g = s.put(Species::Grin, nearest(&s, dark + DVec3::X * 200.0, false));
    // (Only the one: the others would come round.)
    let one = s.first(g).unwrap().id;
    s.f.remove(|a| a.id != one);
    s.light = HandLight::Flashlight;
    for _ in 0..15 * TICK_HZ {
        if let Some(a) = s.first(g) {
            s.yaw = way::towards(a.at - s.feet);
        }
        s.step();
    }
    assert!(s.hurt().is_empty());
}

/// Nobody's there at first, and it isn't long until somebody is.
#[test]
fn they_come_to_whoever_is_in_the_dark() {
    let (map, at) = car_park();
    let mut s = Fighting::new(map, at);
    s.f.wild = true;
    s.feet = nearest(&s, at + DVec3::X * 500.0, false);
    let came = (0..90 * TICK_HZ).position(|_| {
        s.step();
        s.f.foes_about() > 0
    });
    assert!(came.is_some_and(|t| t > 10 * TICK_HZ as usize), "{came:?}");
    let all = s.f.animals.iter().filter(|a| a.fight.is_some());
    assert!(
        all.clone()
            .all(|a| crate::fauna::foes::dark::is_dark(a.species) && !s.f.in_light(a.at))
    );
}
