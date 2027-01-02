//! Those of the backrooms who don't mind light, each in its own storey; and
//! whom one meets down there.

use brickstead_common::colour;
use brickstead_common::shape::ShapeRegistry;
use brickstead_worldgen::WorldGen;
use brickstead_worldgen::realms::rooms::{Floor, Kind};
use glam::IVec2;

use super::*;
use crate::fauna::foes::bath::Dive;
use crate::ground::{Changed, Lamp, Store, tile};

const SEED: u64 = 5;

/// The `nth` floor there is of that kind, from the top.
fn floor_of(kind: Kind, nth: usize) -> Floor {
    let all = (1..40).flat_map(|d| Floor::all(SEED, d));
    all.filter(|f| f.kind == kind).nth(nth).expect("a floor")
}

/// The map of floor `f` for `reach` columns round `p`.
fn map_round(f: Floor, p: DVec3, reach: i32) -> Map {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let store = Store::default();
    let (layer, mid) = way::tile_of(p.with_y(f.floor as f64 + 5.0));
    let mut map = Map::default();
    for d in (-reach..=reach).flat_map(|z| (-reach..=reach).map(move |x| IVec2::new(x, z))) {
        let changed = Changed {
            level: f.floor + 5,
            ..Changed::default()
        };
        let slab = (layer, mid + d);
        map.tiles
            .insert(slab, tile(&wg, &reg, &store, slab, changed));
    }
    map
}

/// The nearest place to `p` on the map that `suits`, looked for in a spiral.
fn nearest(f: &Fauna, p: DVec3, suits: impl Fn(DVec3) -> bool) -> DVec3 {
    let round = (0..20_000).map(|k| {
        let r = 9.0 * (k as f64).sqrt();
        p + way::ahead(k as f64 * 2.4) * r
    });
    let on_ground = |q: DVec3| Some(q.with_y(f.map.at(q)?.ground));
    let mut all = round.filter_map(on_ground);
    all.find(|&q| suits(q)).expect("such a place")
}

/// A player on a floor of `kind`, where it's lit and there's room.
fn in_a_lit(kind: Kind) -> Fighting {
    let f = floor_of(kind, 0);
    let p = DVec3::new(905.0, f.floor as f64, 905.0);
    let s = Fighting::new(map_round(f, p, 2), p);
    let m = medium(Species::Wireman);
    let at = nearest(&s.f, p, |q| {
        let look = Look::new(&s.f.map, q.y);
        let open = |k: i32| {
            let to = q + way::ahead(k as f64 * 0.785) * 90.0;
            way::straight(&look, &m, q, to, 0.0)
        };
        s.f.in_light(q) && (0..8).all(open)
    });
    let mut s = Fighting::new(s.f.map, at);
    s.step();
    s
}

/// A place from which there's a straight way for `species` to the player.
fn before(s: &Fighting, species: Species, far: f64) -> DVec3 {
    let m = medium(species);
    nearest(&s.f, s.feet, |q| {
        let look = Look::new(&s.f.map, s.feet.y);
        q.distance(s.feet) > far && way::straight(&look, &m, q, s.feet, 0.0)
    })
}

#[test]
fn a_papercut_does_not_mind_lamps() {
    let mut s = in_a_lit(Kind::Lobby);
    let from = before(&s, Species::Papercut, 120.0);
    s.put(Species::Papercut, from);
    s.run(12);
    assert!(s.f.in_light(s.feet) && !s.hurt().is_empty());
}

#[test]
fn a_papercut_gets_nobody_who_walks_on() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.put(Species::Papercut, DVec3::new(0.0, 0.0, 150.0));
    for _ in 0..15 * TICK_HZ {
        s.feet -= DVec3::Z * 140.0 / TICK_HZ as f64;
        s.step();
    }
    assert!(s.hurt().is_empty(), "{:?}", s.hurt());
}

#[test]
fn a_papercut_keeps_off_fire() {
    // A torch in hand.
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.light = HandLight::Torch;
    s.put(Species::Papercut, DVec3::new(0.0, 0.0, 500.0));
    s.run(25);
    assert!(s.hurt().is_empty());
    // Or one put up, but not a lamp.
    for (colour, safe) in [(colour::FLAME, true), (colour::LAMP, false)] {
        let mut s = in_a_lit(Kind::Lobby);
        let from = before(&s, Species::Papercut, 150.0);
        let at = s.feet.as_i64vec3() + glam::I64Vec3::new(20, 60, 0);
        let tile = s.f.map.tiles.get_mut(&way::tile_of(s.feet)).unwrap();
        tile.lamps.push(Lamp {
            at,
            powered: false,
            colour,
            on: true,
        });
        s.put(Species::Papercut, from);
        s.run(20);
        assert_eq!(s.hurt().is_empty(), safe, "{colour:?}");
    }
}

/// Edge on a blow does half, and unfolded double.
#[test]
fn a_papercut_is_best_hit_as_it_unfolds() {
    let blows = |open: bool| {
        let mut s = Fighting::new(plain(), DVec3::ZERO);
        let g = s.put(Species::Papercut, DVec3::new(0.0, 0.0, 200.0));
        let i = s.f.slots[&s.first(g).unwrap().id];
        if open {
            let now = s.now;
            s.f.wind_up(i, Blow::Rake, DVec3::ZERO, 25, now);
        }
        let f = s.f.animals[i].fight.as_ref().unwrap();
        f.takes(Species::Papercut, 3, s.now)
    };
    assert_eq!((blows(false), blows(true)), (2, 6));
}

/// A pool 60 units deep, in land as high as its brim is.
fn pool() -> Map {
    land(|x, _| {
        if x.abs() < 400 {
            (-60, Some(-4))
        } else {
            (0, None)
        }
    })
}

/// Somebody at `feet` with a bath duck 300 units off, for so many seconds.
fn with_a_duck(feet: DVec3, secs: usize) -> (Fighting, u16) {
    let mut s = Fighting::new(pool(), feet);
    let g = s.put(Species::BathDuck, DVec3::new(0.0, -4.0, 300.0));
    s.run(secs);
    (s, g)
}

#[test]
fn a_bath_duck_never_leaves_its_water() {
    for off in [470.0, 700.0] {
        let (mut s, g) = with_a_duck(DVec3::new(off, 0.0, 0.0), 0);
        for _ in 0..30 * TICK_HZ {
            s.step();
            assert!(s.first(g).unwrap().at.x < 400.0);
        }
        assert!(s.hurt().is_empty(), "{off}");
    }
    let (s, _) = with_a_duck(DVec3::new(0.0, -60.0, 0.0), 12);
    assert!(!s.hurt().is_empty());
}

/// It tips over, is under, and there are bubbles: that's 1.9 s at least.
#[test]
fn who_swims_on_when_a_bath_duck_dives_gets_away() {
    for swims in [false, true] {
        let (mut s, g) = with_a_duck(DVec3::new(0.0, -50.0, 0.0), 0);
        let (mut tipped, mut bubbles) = (None, 0u32);
        for _ in 0..12 * TICK_HZ {
            let a = s.first(g).unwrap();
            if a.act == Act::Dabble {
                tipped = tipped.or(Some(s.now.tick));
            }
            // (Out from where there are bubbles, a third of a second after
            // they've begun.)
            let strike = a.fight.as_ref().and_then(|f| f.strike.as_ref());
            let soon = strike.is_some_and(|s| matches!(s.blow, Blow::Dive(Dive::Bubbles)));
            bubbles = if soon { bubbles + 1 } else { 0 };
            if swims && bubbles > TICK_HZ / 3 {
                s.feet -= DVec3::Z * 90.0 / TICK_HZ as f64;
            }
            s.step();
        }
        let hit = s.hurt().first().map(|h| h.0);
        assert_eq!(hit.is_none(), swims);
        if let Some(hit) = hit {
            assert!(hit > tipped.unwrap() + 56, "{tipped:?} {hit}");
        }
    }
}

#[test]
fn a_bath_duck_whose_water_is_let_out_only_lies_there() {
    let (mut s, g) = with_a_duck(DVec3::new(0.0, -50.0, 0.0), 0);
    s.f.map = land(|x, _| (if x.abs() < 400 { -60 } else { 0 }, None));
    s.run(15);
    assert!(s.hurt().is_empty());
    assert!(
        s.first(g)
            .is_some_and(|a| a.act == Act::Huddle && a.at.y < -50.0)
    );
}

#[test]
fn bath_ducks_come_in_deep_pools_lit_or_not() {
    let mut came = 0;
    for n in 0..4 {
        let f = floor_of(Kind::Pools, 0);
        let p = DVec3::new(905.0 + 3000.0 * n as f64, f.floor as f64, 905.0);
        let s = Fighting::new(map_round(f, p, 3), p);
        let m = medium(Species::Wireman);
        let at = nearest(&s.f, p, |q| s.f.map.at(q).is_some_and(|c| m.holds(&c)));
        let mut s = Fighting::new(s.f.map, at);
        s.f.wild = true;
        for _ in 0..180 * TICK_HZ {
            s.step();
            for a in s.f.animals.iter().filter(|a| a.born == s.now.tick) {
                let deep = s.f.map.at(a.at).is_some_and(|c| c.depth() >= DEEP);
                assert_eq!(deep, a.species == Species::BathDuck);
                came += deep as u32;
            }
        }
    }
    assert!(came > 0);
}

/// Somebody who looks away from a snatchbox 400 units off.
fn with_a_snatchbox() -> (Fighting, u16) {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.yaw = 0.0;
    let g = s.put(Species::Snatchbox, DVec3::new(0.0, 0.0, 400.0));
    (s, g)
}

fn snatched(s: &Fighting) -> Option<u64> {
    let is = |d: &&(u64, Deed)| matches!(d.1, Deed::Snatches { .. });
    s.deeds.iter().find(is).map(|d| d.0)
}

#[test]
fn a_snatchbox_that_is_looked_at_is_only_a_carton() {
    let (mut s, g) = with_a_snatchbox();
    s.yaw = std::f64::consts::PI;
    s.run(20);
    let a = s.first(g).unwrap();
    assert!(a.act == Act::Curl && a.at.z > 380.0, "{:?} {}", a.act, a.at);
    assert!(snatched(&s).is_none());
}

#[test]
fn a_snatchbox_rattles_before_it_snatches_and_hurts_nobody() {
    let (mut s, g) = with_a_snatchbox();
    let mut rattled = None;
    for _ in 0..12 * TICK_HZ {
        s.step();
        if s.first(g).unwrap().act == Act::Warn {
            rattled = rattled.or(Some(s.now.tick));
        }
    }
    assert!(snatched(&s).unwrap() >= rattled.unwrap() + 24);
    assert!(s.hurt().is_empty());
}

/// It makes off with what it's got, and can be caught up with: who runs is
/// faster than it is, and it stops for breath.
#[test]
fn who_runs_after_a_snatchbox_has_it_all_back() {
    for runs in [true, false] {
        let (mut s, g) = with_a_snatchbox();
        s.run(8);
        let id = s.first(g).unwrap().id;
        let now = s.now;
        s.f.has_snatched(id, Some((3, 200)), now);
        assert_eq!(s.first(g).unwrap().variant, 1);
        let mut struck = 0;
        for _ in 0..40 * TICK_HZ {
            let at = s.f.animals.iter().find(|a| a.id == id).map(|a| a.at);
            if let Some(at) = at.filter(|_| runs) {
                let d = (at - s.feet).with_y(0.0);
                s.feet += d.normalize_or_zero() * (224.0 / TICK_HZ as f64).min(d.length());
                s.yaw = way::towards(d);
                if d.length() < 90.0 && s.now.tick > struck + 15 {
                    struck = s.now.tick;
                    let now = s.now;
                    s.f.strike_foe(1, id, 3, 110.0, now);
                }
            }
            s.step();
        }
        let back = s.deeds.iter().find_map(|(_, d)| match d {
            Deed::Beaten { took, .. } => Some(*took),
            _ => None,
        });
        assert_eq!(back, runs.then_some(Some((3, 200))));
    }
}

#[test]
fn a_snatchbox_with_nothing_to_take_leaves_one_be() {
    let (mut s, g) = with_a_snatchbox();
    for _ in 0..15 * TICK_HZ {
        s.step();
        if snatched(&s) == Some(s.now.tick) {
            let (id, now) = (s.first(g).unwrap().id, s.now);
            s.f.has_snatched(id, None, now);
        }
    }
    let all = s
        .deeds
        .iter()
        .filter(|d| matches!(d.1, Deed::Snatches { .. }));
    assert_eq!(all.count(), 1);
}

/// Of those who come, only some do where it's lit, and not at once.
#[test]
fn where_it_is_lit_only_those_come_who_do_not_mind_lamps() {
    let mut s = in_a_lit(Kind::Lobby);
    s.f.wild = true;
    let mut came = None;
    for _ in 0..240 * TICK_HZ {
        s.step();
        // (Of a few who come together, the others may stand a bit off.)
        let leads = |a: &&Animal| s.f.groups[&a.group].members.first() == Some(&a.id);
        let new = s.f.animals.iter().filter(|a| a.born == s.now.tick);
        for a in new.filter(leads).filter(|a| s.f.in_light(a.at)) {
            assert_eq!(a.species, Species::Papercut);
            came = came.or(Some(a.born));
        }
    }
    assert!(came.is_some_and(|t| t > 35 * TICK_HZ as u64), "{came:?}");
}

/// What somebody does about them, who's there for ten minutes.
#[derive(Clone, Copy, Debug)]
enum Does {
    Stands,
    Walks,
    HitsBack,
}

/// Whom one meets in ten minutes in each kind of storey, in the light and in
/// the dark, and what it costs (docs/survival.md §8 has the table): `cargo
/// test --release -p brickstead-server --lib -- --ignored --nocapture
/// whom_one_meets_in_the_rooms`
#[test]
#[ignore = "a measurement"]
fn whom_one_meets_in_the_rooms() {
    use std::collections::BTreeMap;
    const PLACES: usize = 6;
    let one = |kind: Kind, lit: bool, does: Does, n: usize| {
        let f = floor_of(kind, n % 3);
        let p = DVec3::new(9000.0 * n as f64 + 905.0, f.floor as f64, 4000.0 * n as f64);
        let map = map_round(f, p, 4);
        let s = Fighting::new(map, p);
        let m = medium(Species::Wireman);
        let holds = |s: &Fighting, q: DVec3| s.f.map.at(q).is_some_and(|c| m.holds(&c));
        let at = nearest(&s.f, p, |q| {
            let level = (q.y - f.floor as f64).abs() < 1.0;
            level && holds(&s, q) && s.f.in_light(q) == lit
        });
        let mut s = Fighting::new(s.f.map, at);
        s.f.wild = true;
        s.f.rng = Rng::new(31 * n as u64 + 7);
        let (mut met, mut told) = (Vec::new(), BTreeMap::<String, usize>::new());
        let (mut yaw, mut struck) = (0.0, 0);
        for t in 0..600 * TICK_HZ as u64 {
            if matches!(does, Does::Walks) {
                // On and on, the way that's free, and not out of the map.
                if t % 150 == 0 {
                    let home = (at - s.feet).with_y(0.0);
                    let turn = 1.6 * (t as f64 * 0.37).sin();
                    yaw = if home.length() > 900.0 {
                        way::towards(home)
                    } else {
                        yaw + turn
                    };
                }
                let look = Look::new(&s.f.map, s.feet.y);
                if let Some((y, _)) = way::steer(&look, &m, s.feet, yaw, 40.0, 1.0, 0.0) {
                    let to = s.feet + way::ahead(y) * 140.0 / TICK_HZ as f64;
                    if let Some(c) = look.at(to).filter(|c| m.holds(c)) {
                        (s.feet, s.yaw) = (to.with_y(c.ground), y);
                    }
                }
            }
            if matches!(does, Does::HitsBack) {
                let near = s.f.targets().filter(|a| a.at.distance(s.feet) < 160.0);
                let a = near.min_by_key(|a| a.at.distance(s.feet) as i64);
                if let Some((id, p)) = a.map(|a| (a.id, a.at)) {
                    s.yaw = way::towards(p - s.feet);
                    if t >= struck + 15 {
                        let now = s.now;
                        s.f.strike_foe(1, id, 3, 110.0, now);
                        struck = t;
                    }
                }
            }
            s.step();
            // (There's always something in their bag.)
            let (now, last) = (s.now, s.deeds.last());
            if let Some(&(t, Deed::Snatches { by, .. })) = last
                && t == now.tick
            {
                s.f.has_snatched(by, Some((1, 200)), now);
            }
            for a in s.f.animals.iter().filter(|a| a.fight.is_some()) {
                if !met.contains(&a.id) {
                    met.push(a.id);
                    *told
                        .entry(a.species.called(a.variant, false).into())
                        .or_default() += 1;
                }
            }
        }
        let mut lost = BTreeMap::<&str, f64>::new();
        for (_, d) in &s.deeds {
            match d {
                Deed::Hurt { by, halves, .. } => {
                    *lost.entry(by.called(0, false)).or_default() += *halves as f64 / 2.0;
                }
                Deed::Snatches { .. } => *lost.entry("(thefts)").or_default() += 1.0,
                _ => {}
            }
        }
        (told, lost)
    };
    for kind in Kind::ALL {
        for lit in [true, false] {
            for does in [Does::Stands, Does::Walks, Does::HitsBack] {
                let all: Vec<_> = std::thread::scope(|t| {
                    let run = |n| t.spawn(move || one(kind, lit, does, n));
                    let all: Vec<_> = (0..PLACES).map(run).collect();
                    all.into_iter().map(|r| r.join().expect("ran")).collect()
                });
                let mut told = BTreeMap::<String, usize>::new();
                for (k, n) in all.iter().flat_map(|a| &a.0) {
                    *told.entry(k.clone()).or_default() += n;
                }
                let mut lost = BTreeMap::<&str, f64>::new();
                for (k, n) in all.iter().flat_map(|a| &a.1) {
                    *lost.entry(k).or_default() += n;
                }
                println!(
                    "{kind:?}, lit {lit}, {does:?}: in {PLACES} places {told:?}, hearts lost {lost:?}"
                );
            }
        }
    }
}

/// What the animals' share of a tick is with as many of a kind as there may
/// be, all after somebody, and twenty players with them: `cargo test --release
/// -p brickstead-server --lib -- --ignored --nocapture
/// what_those_of_the_rooms_cost`
#[test]
#[ignore = "a measurement"]
fn what_those_of_the_rooms_cost() {
    for (species, kind) in [
        (None, Kind::Lobby),
        (Some(Species::Grin), Kind::Lobby),
        (Some(Species::Wireman), Kind::Lobby),
        (Some(Species::Papercut), Kind::Lobby),
        (Some(Species::BathDuck), Kind::Pools),
        (Some(Species::Snatchbox), Kind::Stores),
    ] {
        let f = floor_of(kind, 0);
        let p = DVec3::new(905.0, f.floor as f64, 905.0);
        let s = Fighting::new(map_round(f, p, 4), p);
        let m = medium(species.unwrap_or(Species::Papercut));
        let holds = |q: DVec3| s.f.map.at(q).is_some_and(|c| m.holds(&c));
        let feet: Vec<DVec3> = (0..20)
            .map(|k| {
                let q = p + way::ahead(k as f64 * 2.4) * 320.0 * (k as f64).sqrt();
                nearest(&s.f, q, holds)
            })
            .collect();
        let mut s = Fighting::new(s.f.map, feet[0]);
        s.f.foes.staged = true;
        let mut took = Vec::new();
        for t in 0..60 * TICK_HZ as u64 {
            s.now.tick += 1;
            for (k, &p) in feet.iter().enumerate() {
                // (They make a noise, and look about.)
                let p = p + DVec3::X * if t / 10 % 2 == 0 { 0.0 } else { 9.0 };
                let mut w = Fauna::watcher(k as u32, [k as u8; 16], p, t as f64 * 0.01);
                w.prey = true;
                s.f.see(w, 1.0 / 30.0, s.now.tick);
            }
            if let Some(species) = species
                && s.f.foes_about() < MOST
            {
                let at = feet[t as usize % feet.len()] + way::ahead(t as f64) * 250.0;
                if let Some(c) = s.f.map.at(at).filter(|c| m.holds(c)) {
                    s.f.settle(s.now, species, 0, at.with_y(surface(species, &c)));
                }
            }
            let from = std::time::Instant::now();
            s.f.tick(s.now);
            took.push(from.elapsed());
            s.f.foes.deeds.clear();
        }
        let late = &mut took[30 * TICK_HZ as usize..];
        late.sort();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        let mean = ms(late.iter().sum()) / late.len() as f64;
        let most = ms(late[late.len() * 99 / 100]);
        let n = s.f.foes_about();
        println!("{n} of {species:?}: {mean:.3} ms a tick, 99% {most:.3}");
    }
}
