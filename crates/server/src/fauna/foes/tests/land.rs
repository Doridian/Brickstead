//! The foes of the land, and that they're stronger further out.

use brickstead_worldgen::danger;
use glam::IVec2;

use super::*;

const NIGHT: f64 = 0.0;
const LAND: [Species; 4] = [
    Species::Bramble,
    Species::Scarecrow,
    Species::Snowman,
    Species::Colossus,
];

/// The plain, put down where it's as dangerous as `how` all about, and
/// somebody standing in it.
fn out(how: u8, day: f64, wilds: bool) -> Fighting {
    let is = |c: IVec2| {
        let round = [(0, 0), (5, 0), (-5, 0), (0, 5), (0, -5)];
        round.iter().all(|&(x, z)| {
            let p = (c + IVec2::new(x, z)).as_dvec2() * 640.0;
            danger::danger(5, DVec3::new(p.x, 0.0, p.y)) == how
        })
    };
    let spiral = (0..600).flat_map(|k| {
        let far = 12 * k;
        [(far, 0), (0, far), (-far, 0), (0, -far), (far, far)]
    });
    let at = (spiral.map(|(x, z)| IVec2::new(x, z)))
        .find(|c| is(*c))
        .expect("there's such a place");
    let mut map = Map::default();
    for ((l, c), tile) in plain().tiles {
        map.tiles.insert((l, at + c), tile);
    }
    let feet = DVec3::new(at.x as f64 * 640.0, 0.0, at.y as f64 * 640.0);
    let mut s = Fighting::new(map, feet);
    (s.danger, s.now.day) = (how, day);
    s.f.have_wilds(wilds);
    s
}

/// How many there were at most at once in `secs`, and which.
fn met(s: &mut Fighting, secs: usize) -> (usize, Vec<Species>) {
    s.f.wild = true;
    let (mut most, mut all) = (0, Vec::new());
    let mut known: std::collections::HashSet<u16> = Default::default();
    for _ in 0..secs * TICK_HZ as usize {
        s.step();
        let foes = s.f.animals.iter().filter(|a| a.fight.is_some());
        let mut here = 0;
        for a in foes {
            here += 1;
            if known.insert(a.id) {
                all.push(a.species);
                assert!(a.at.distance(s.feet) > 1500.0, "one came near by");
            }
        }
        most = most.max(here);
    }
    (most, all)
}

#[test]
fn they_come_by_night_and_more_the_further_out() {
    let mut before = 0;
    for how in 0..=danger::MOST {
        let (most, all) = met(&mut out(how, NIGHT, true), 540);
        assert_eq!(all.is_empty(), how == 0, "{how}: {all:?}");
        assert!(most <= [0, 3, 4, 5, 6, 8][how as usize], "{how}: {most}");
        assert!(all.iter().all(|s| LAND.contains(s) || how >= 3), "{all:?}");
        let colossi = all.iter().filter(|s| **s == Species::Colossus).count();
        assert!(how >= 4 || colossi == 0);
        if how == 1 || how == danger::MOST {
            assert!(all.len() > before, "{how}: {} not over {before}", all.len());
            before = all.len();
        }
    }
}

#[test]
fn the_days_are_quiet_near_by_and_so_is_everything_without_the_rule() {
    for (how, day, wilds) in [(1, NOON, true), (2, NOON, true), (5, NIGHT, false)] {
        let (most, _) = met(&mut out(how, day, wilds), 300);
        assert_eq!(most, 0, "{how} {day} {wilds}");
    }
}

#[test]
fn none_come_where_somebody_has_built() {
    let mut s = out(5, NIGHT, true);
    for t in s.f.map.tiles.values_mut() {
        t.touched = true;
    }
    assert_eq!(met(&mut s, 300).0, 0);
}

/// Nor do they go there by themselves.
#[test]
fn they_wander_round_what_is_built() {
    let mut s = out(3, NIGHT, true);
    s.prey = false;
    let mid = way::tile_of(s.feet).1;
    for ((_, c), t) in s.f.map.tiles.iter_mut() {
        t.touched = (*c - mid).abs().max_element() <= 1;
    }
    let g = s.put(Species::Bramble, s.feet + DVec3::X * 2600.0);
    for _ in 0..240 * TICK_HZ {
        s.step();
        let goal = s.f.groups[&g].goal;
        assert!(!s.f.is_built_at(goal), "{goal}");
    }
}

#[test]
fn those_of_the_night_are_gone_by_day_and_leave_nothing() {
    let mut s = out(1, NIGHT, true);
    let mut waited = 0;
    s.f.wild = true;
    while s.f.foes_about() == 0 {
        s.step();
        waited += 1;
        assert!(waited < 300 * TICK_HZ);
    }
    s.deeds.clear();
    s.now.day = NOON;
    s.run(60);
    assert_eq!(s.f.foes_about(), 0);
    let beaten = |d: &(u64, Deed)| matches!(d.1, Deed::Beaten { .. });
    assert!(!s.deeds.iter().any(beaten));
}

#[test]
fn turning_the_rule_off_rids_the_land_of_them() {
    let mut s = out(2, NIGHT, true);
    s.put(Species::Bramble, s.feet + DVec3::X * 1900.0);
    s.f.have_wilds(false);
    assert_eq!(s.f.foes_about(), 0);
}

#[test]
fn the_further_out_the_stronger() {
    let mean = |how: u8| {
        let mut s = out(how, NIGHT, true);
        let feet = s.feet;
        let all: u32 = (0..400).map(|_| s.f.grade_at(feet, 5) as u32).sum();
        all as f64 / 400.0
    };
    let all: Vec<f64> = (0..=danger::MOST).map(mean).collect();
    assert_eq!((all[0], all[1]), (0.0, 0.0));
    assert!(all.windows(2).skip(1).all(|w| w[1] > w[0]), "{all:?}");
    // And everything about a stronger one is.
    for species in Species::ALL.into_iter().filter(|s| s.hostile()) {
        let health = |g| Fight::new(species, g).health;
        assert!(health(0) < health(1) && health(1) < health(2));
    }
    for halves in 2..=6 {
        assert!(harder(halves, 0) == halves);
        assert!(harder(halves, 1) <= harder(halves, 2) && harder(halves, 2) > halves);
        // (Nobody who's well is dead of one blow, nor of two.)
        assert!(harder(halves, 2) <= 10);
    }
}

/// Looked at, a scarecrow stands still, and its rake doesn't come down.
#[test]
fn a_scarecrow_only_moves_behind_ones_back() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    let g = s.put(Species::Scarecrow, DVec3::new(0.0, 0.0, 700.0));
    s.run(3);
    assert!(s.f.groups[&g].after.is_some());
    // (They turn round to it.)
    s.yaw = std::f64::consts::PI;
    s.run(1);
    let at = |s: &Fighting| s.f.animals.iter().map(|a| a.at).collect::<Vec<_>>();
    let was = at(&s);
    s.run(10);
    let moved = was.iter().zip(at(&s)).any(|(a, b)| a.distance(b) > 1.0);
    assert!(!moved && s.hurt().is_empty());
    // Till it's right behind them with its rake up.
    s.yaw = 0.0;
    let mut ticks = 0;
    let raised = |a: &Animal| a.fight.as_ref().unwrap().strike.is_some();
    while !s.f.animals.iter().any(raised) {
        s.step();
        ticks += 1;
        assert!(ticks < 40 * TICK_HZ);
    }
    s.yaw = std::f64::consts::PI;
    s.run(3);
    assert!(s.hurt().is_empty(), "{:?}", s.hurt());
}

/// A bramble that's missed lies there dizzy, and a colossus that has put its
/// foot down is stuck, and open.
#[test]
fn they_are_got_at_when_they_have_missed() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    let g = s.put(Species::Colossus, DVec3::new(0.0, 0.0, 110.0));
    let id = s.first(g).unwrap().id;
    let now = s.now;
    let full = nature(Species::Colossus).health;
    assert!(s.f.strike_foe(1, id, 4, 400.0, now));
    assert_eq!(s.first(g).unwrap().fight.as_ref().unwrap().health, full - 2);
    let mut ticks = 0;
    while s.first(g).unwrap().act != Act::Huddle {
        s.step();
        ticks += 1;
        assert!(ticks < 20 * TICK_HZ);
    }
    assert_eq!(s.hurt().len(), 1, "it was felt right by it");
    let now = s.now;
    assert!(s.f.strike_foe(1, id, 4, 400.0, now));
    assert_eq!(
        s.first(g).unwrap().fight.as_ref().unwrap().health,
        full - 10
    );

    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.put(Species::Bramble, DVec3::new(0.0, 0.0, 300.0));
    let mut dizzy = 0;
    for _ in 0..30 * TICK_HZ {
        // (Off to the side as soon as one rolls.)
        let rolls = s.f.animals.iter().any(|a| a.act == Act::Charge);
        s.feet.x += if rolls { 4.0 } else { 0.0 };
        s.step();
        dizzy += s.f.animals.iter().any(|a| a.act == Act::Huddle) as u32;
    }
    assert!(dizzy > TICK_HZ, "{dizzy}");
}

/// Whoever's in the air as its foot comes down doesn't feel it.
#[test]
fn a_colossus_is_jumped_over() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.put(Species::Colossus, DVec3::new(0.0, 0.0, 110.0));
    for _ in 0..8 * TICK_HZ {
        let due = |a: &Animal| {
            let strike = a.fight.as_ref().unwrap().strike;
            strike.is_some_and(|b| b.lands < s.now.tick + 8)
        };
        s.feet.y = if s.f.animals.iter().any(due) {
            40.0
        } else {
            0.0
        };
        s.step();
    }
    let came_down = |d: &(u64, Deed)| matches!(d.1, Deed::Falls(b) if b.how == How::Stomp);
    assert!(s.deeds.iter().any(came_down) && s.hurt().is_empty());
}
