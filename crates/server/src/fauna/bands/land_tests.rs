//! Those with groups on land, those of the shore, and those high up.

use brickstead_common::fauna::band::air;
use brickstead_common::fauna::band::{Band, sea_variant};
use brickstead_common::fauna::{Act, Species, Who};
use brickstead_common::protocol::{PlayerId, ServerMsg};
use brickstead_worldgen::SEA_LEVEL;
use glam::{DVec3, I64Vec3};

use super::*;
use crate::fauna::way::tests::land;
use crate::fauna::way::{Map, tile_of};
use crate::fauna::{Animal, Mood};

const ME: PlayerId = [7; 16];

struct Scene {
    f: Fauna,
    now: Now,
    feet: DVec3,
}

impl Scene {
    fn new(map: Map, feet: DVec3) -> Self {
        let mut f = Fauna::new(5, None);
        (f.on, f.wild, f.map) = (true, false, map);
        let now = Now {
            tick: 100,
            seed: 5,
            day: 0.5,
            year: Default::default(),
        };
        let mut s = Self { f, now, feet };
        s.run(1);
        s
    }

    fn step(&mut self) {
        self.now.tick += 1;
        let w = Fauna::watcher(1, ME, self.feet, 0.0);
        self.f.see(w, 1.0 / 30.0, self.now.tick);
        self.f.tick(self.now);
    }

    fn run(&mut self, ticks: usize) {
        (0..ticks).for_each(|_| self.step());
    }

    /// A group at `p` with at least `few` others.
    fn put(&mut self, species: Species, variant: u8, p: DVec3, few: usize) -> u16 {
        for _ in 0..80 {
            if let Some(g) = self.f.settle(self.now, species, variant, p) {
                if self.others(g).len() >= few {
                    return g;
                }
                let with = self.f.groups[&g].with;
                with.and_then(|id| self.f.bands.with.remove(&id));
                self.f.remove(|a| a.group == g);
            }
        }
        panic!("never so many {species:?}");
    }

    fn band(&self, g: u16) -> &Band {
        let with = self.f.groups[&g].with.expect("some with it");
        &self.f.bands.with[&with].band
    }

    fn others(&self, g: u16) -> Vec<DVec3> {
        (self.f.groups.get(&g)).map_or(Vec::new(), |g| self.f.others_of(g, self.now.tick))
    }

    fn doing(&self, g: u16, act: Act) -> usize {
        let (b, t) = (self.band(g), self.now.tick as u32);
        let at_it = |k: &usize| b.seat(*k).is_some_and(|s| s.act == act && s.is_over(t));
        b.members().filter(at_it).count()
    }

    fn first(&self, g: u16) -> &Animal {
        &self.f.animals[self.f.slots[&self.f.groups[&g].members[0]]]
    }
}

fn meadow() -> Map {
    land(|_, _| (0, None))
}

#[test]
fn a_herd_runs_from_whoever_comes_and_settles_down_again() {
    let mut s = Scene::new(meadow(), DVec3::Z * 2500.0);
    let g = s.put(Species::Deer, 2, DVec3::ZERO, 12);
    s.run(600);
    let was = s.others(g);
    let mid = was.iter().sum::<DVec3>() / was.len() as f64;
    // (The bull might go for them first.)
    s.f.groups.get_mut(&g).unwrap().calm_until = u64::MAX;
    s.feet = mid + DVec3::Z * 60.0;
    s.run(30 * 6);
    let gone = s.others(g);
    let far = |p: &DVec3| p.distance(s.feet);
    let near = gone.iter().filter(|p| far(p) < 250.0).count();
    assert!(near <= gone.len() / 6, "{near} of {} stayed", gone.len());
    // And they're with the others of their herd, wherever that went.
    s.feet += DVec3::Z * 2200.0;
    s.run(30 * 60);
    let lead = s.first(g).at;
    let astray = s
        .others(g)
        .iter()
        .filter(|p| p.distance(lead) > 900.0)
        .count();
    assert!(astray <= 2, "{astray} astray");
    let settles = (0..30 * 60).any(|_| {
        s.step();
        2 * (s.doing(g, Act::Forage) + s.doing(g, Act::Sit)) > s.others(g).len()
    });
    assert!(settles, "they're still about");
}

/// Walls 90 apart with gaps, and a cliff.
#[test]
fn a_herd_stays_out_of_walls_and_off_cliffs() {
    let walled = |x: i64, z: i64| {
        let wall = z.rem_euclid(400) < 12 && x.rem_euclid(300) > 90;
        match () {
            _ if x > 700 => (-600, None),
            _ if wall => (90, None),
            _ => (0, None),
        }
    };
    let mut s = Scene::new(land(walled), DVec3::new(0.0, 0.0, 1800.0));
    let g = s.put(Species::Deer, 2, DVec3::new(0.0, 0.0, 200.0), 10);
    for t in 0..30 * 120 {
        // (Somebody runs about among them now and then.)
        s.feet = match t / 900 % 2 {
            0 => DVec3::new(0.0, 0.0, 1800.0),
            _ => s.first(g).at + DVec3::X * 200.0,
        };
        s.step();
        for p in s.others(g) {
            let (x, z) = (p.x.floor() as i64, p.z.floor() as i64);
            assert_eq!(walled(x, z).0, 0, "at {p}, {t}");
            assert!(p.y.abs() < 12.0, "{p}");
        }
    }
}

#[test]
fn a_herd_lies_down_to_sleep_with_one_awake() {
    let mut s = Scene::new(meadow(), DVec3::Z * 1500.0);
    s.now.day = 0.97;
    let g = s.put(Species::Deer, 2, DVec3::ZERO, 12);
    s.f.groups.get_mut(&g).unwrap().mood = Mood::Sleep;
    let mut slept = 0;
    for _ in 0..30 * 180 {
        s.step();
        if s.f.groups[&g].mood == Mood::Sleep {
            slept = slept.max(s.doing(g, Act::Sleep));
        }
    }
    assert!(slept * 2 > s.others(g).len(), "{slept}");
    // No two in one place.
    let all = s.others(g);
    for (k, a) in all.iter().enumerate() {
        assert!(all[..k].iter().all(|b| a.distance(*b) > 15.0));
    }
}

#[test]
fn a_herd_lines_up_to_drink() {
    let lake = land(|x, _| if x > 500 { (-40, Some(-4)) } else { (0, None) });
    let mut s = Scene::new(lake, DVec3::new(-1500.0, 0.0, 0.0));
    let g = s.put(Species::Deer, 2, DVec3::new(250.0, 0.0, 0.0), 10);
    let mut drank = 0;
    for _ in 0..30 * 90 {
        let group = s.f.groups.get_mut(&g).unwrap();
        (group.mood, group.until) = (Mood::Drink, s.now.tick + 900);
        group.think_at = s.now.tick + 900;
        (group.goal, group.water) = (DVec3::new(485.0, 0.0, 0.0), DVec3::new(520.0, -4.0, 0.0));
        s.step();
        drank = drank.max(s.doing(g, Act::Drink));
        let b = s.band(g);
        for k in b.members() {
            let seat = b.seat(k).unwrap();
            let at = b.place(k, s.now.tick as f64).unwrap();
            if seat.act == Act::Drink && seat.is_over(s.now.tick as u32) {
                assert!((440.0..=505.0).contains(&at.x), "drinks at {at}");
            }
        }
    }
    assert!(drank >= 4, "{drank}");
}

#[test]
fn one_of_a_herd_thats_fed_comes_out_and_is_back_among_them_later() {
    let mut s = Scene::new(meadow(), DVec3::Z * 1500.0);
    let g = s.put(Species::Deer, 0, DVec3::ZERO, 5);
    s.run(300);
    let (n, id) = (s.others(g).len(), s.f.groups[&g].with.unwrap());
    let k = s.band(g).members().next().unwrap();
    let at = s.band(g).place(k, s.now.tick as f64).unwrap();
    let who = |when: f64| Who::Member {
        band: id,
        member: k as u8,
        when,
    };
    let when = s.now.tick as f64;
    // (Only from near by, and only what was there lately.)
    assert!(
        s.f.other_there(who(when), at + DVec3::X * 900.0, 480.0, s.now)
            .is_none()
    );
    for wrong in [f64::NAN, when + 900.0, when - 900.0] {
        assert!(s.f.other_there(who(wrong), at, 480.0, s.now).is_none());
    }
    assert!(s.f.other_there(who(when), at, 480.0, s.now).is_some());
    s.feet = at + DVec3::X * 60.0;
    let w = Fauna::watcher(1, ME, s.feet, 0.0);
    s.f.see(w, 1.0 / 30.0, s.now.tick);
    let animals = s.f.animals.len();
    let said = s.f.feed_other(1, id, k as u8, s.now).unwrap();
    assert!(!said.is_empty());
    assert_eq!(s.others(g).len(), n - 1);
    assert_eq!(s.f.animals.len(), animals + 1);
    let one = s.f.animals.last().unwrap();
    assert!(one.at.distance(at) < 1.0 && one.act == Act::Eat);
    // It isn't there to be fed again.
    assert!(s.f.feed_other(1, id, k as u8, s.now).is_none());
    s.feet += DVec3::Z * 2500.0;
    s.run(30 * 90);
    assert_eq!(s.others(g).len(), n);
    assert_eq!(s.f.animals.len(), animals);
}

#[test]
fn a_herd_whose_leaders_are_gone_follows_another() {
    let mut s = Scene::new(meadow(), DVec3::Z * 1500.0);
    let g = s.put(Species::Deer, 2, DVec3::ZERO, 8);
    let n = s.others(g).len();
    s.f.remove(|a| a.group == g);
    s.run(2);
    assert_eq!((s.f.animals.len(), s.f.groups.len()), (1, 1));
    let new = *s.f.groups.keys().next().unwrap();
    assert_eq!(s.others(new).len(), n - 1);
    // With nobody there, they're just gone.
    s.feet = DVec3::Z * 9000.0;
    s.run(60);
    assert!(s.f.bands.with.is_empty());
}

/// A tree at the origin, and flowers about.
fn orchard() -> Map {
    let mut map = land(|x, z| {
        let trunk = (-10..10).contains(&x) && (-10..10).contains(&z);
        (if trunk { 60 } else { 0 }, None)
    });
    let tile = map.tiles.get_mut(&tile_of(DVec3::ZERO)).unwrap();
    tile.trunks.push((I64Vec3::ZERO, 60));
    tile.flowers = (0..24)
        .map(|i| I64Vec3::new(100 + 40 * (i % 6), 4, 100 + 60 * (i / 6)))
        .collect();
    map
}

#[test]
fn a_swarm_goes_from_flower_to_flower_and_home_at_night() {
    let mut s = Scene::new(orchard(), DVec3::new(900.0, 0.0, 900.0));
    let g = s.put(Species::Bee, 0, DVec3::new(0.0, 40.0, 0.0), 6);
    let home = s.f.groups[&g].home;
    let mut out = 0;
    for _ in 0..30 * 60 {
        s.step();
        out = out.max(s.doing(g, Act::Forage));
    }
    assert!(out >= 2, "{out} at flowers");
    s.now.day = 0.98;
    s.run(30 * 60);
    assert!(s.others(g).iter().all(|p| p.distance(home) < 7.0));
    assert_eq!(s.doing(g, Act::Hide), s.others(g).len());
}

#[test]
fn butterflies_sit_on_flowers_by_day_and_moths_by_night() {
    for (species, day) in [(Species::Butterfly, 0.5), (Species::Moth, 0.95)] {
        let mut s = Scene::new(orchard(), DVec3::new(900.0, 0.0, 900.0));
        s.now.day = day;
        let g = s.put(species, 0, DVec3::new(200.0, 0.0, 200.0), 4);
        let (mut sat, mut went) = (0, 0);
        for _ in 0..30 * 60 {
            s.step();
            sat = sat.max(s.doing(g, Act::Sit));
            let (b, t) = (s.band(g), s.now.tick as u32);
            let off = |k: &usize| b.seat(*k).is_some_and(|s| !s.is_over(t));
            went = went.max(b.members().filter(off).count());
            assert!(s.others(g).iter().all(|p| p.y > -1.0), "under ground");
        }
        assert!(sat >= 2 && went >= 1, "{species:?}: {sat}, {went}");
    }
}

#[test]
fn songbirds_go_where_the_others_go() {
    let mut s = Scene::new(meadow(), DVec3::Z * 1500.0);
    let g = s.put(Species::Songbird, 0, DVec3::ZERO, 6);
    s.run(200);
    for x in [600.0, -300.0] {
        let group = s.f.groups.get_mut(&g).unwrap();
        (group.goal, group.until) = (DVec3::X * x, s.now.tick + 9000);
        group.think_at = s.now.tick + 9000;
        s.run(30 * 15);
        let there = |p: &&DVec3| (p.x - x).abs() < 260.0;
        let all = s.others(g);
        assert_eq!(all.iter().filter(there).count(), all.len(), "at {x}");
    }
}

/// Wherever they are, whoever's told of them has them in the same places; and
/// is told little.
#[test]
fn everyone_sees_the_same_herd() {
    let mut s = Scene::new(meadow(), DVec3::Z * 1200.0);
    let g = s.put(Species::Deer, 2, DVec3::ZERO, 20);
    let id = s.f.groups[&g].with.unwrap();
    let mut known: Option<Band> = None;
    let mut bytes = 0;
    let t = 30 * 60;
    for t in 0..t {
        // (Off once, all of them.)
        s.feet = DVec3::Z
            * if (900..1000).contains(&t) {
                100.0
            } else {
                1200.0
            };
        s.step();
        if t % 3 == 0
            && let Some(msg) = s.f.tell_bands(1, s.feet, s.now.tick)
        {
            bytes += brickstead_common::protocol::to_wire(&msg).len();
            let ServerMsg::Bands(news) = msg else {
                unreachable!()
            };
            known = (news.come.into_iter().find(|b| b.0 == id).map(|b| b.1)).or(known);
            for (_, change) in news.news.into_iter().filter(|n| n.0 == id) {
                known.as_mut().unwrap().change(change);
            }
            let (mine, theirs) = (&s.f.bands.with[&id].band, known.as_ref().unwrap());
            for k in mine.members() {
                let t = s.now.tick as f64;
                assert_eq!(mine.place(k, t), theirs.place(k, t));
            }
        }
    }
    let each = bytes as f64 / (t / 30) as f64 / s.others(g).len() as f64;
    // (An animal by itself takes some 30 a second.)
    assert!(each < 12.0, "{each} bytes a second each");
}

#[test]
fn flocks_pass_over_the_same_for_everyone() {
    let mut s = Scene::new(meadow(), DVec3::ZERO);
    for kind in air::Kind::ALL {
        let n = s.f.summon_flight(1, kind as u8, s.now).unwrap();
        let t = kind.traits();
        assert!((t.many.0..=t.many.1).contains(&(n as u64)));
    }
    let ids: Vec<u16> = s.f.bands.flights.keys().copied().collect();
    let mut nearest = f64::MAX;
    for _ in 0..30 * 12 {
        s.step();
        for id in &ids {
            let Some(f) = s.f.bands.flights.get(id) else {
                continue;
            };
            nearest = nearest.min((f.at(s.now.tick) - s.feet).with_y(0.0).length());
            for k in f.band.members() {
                let t = s.now.tick as f64;
                let (a, b) = (f.band.place(k, t), f.band.place(k, t + 1.0));
                let (a, b) = (a.unwrap(), b.unwrap());
                assert!(a.y > SEA_LEVEL as f64 + 100.0, "{a}");
                assert!(a.distance(b) < 40.0, "a jump of {}", a.distance(b));
            }
        }
    }
    assert!(nearest < 1000.0, "{nearest}");
    s.run(30 * 60);
    assert!(s.f.bands.flights.is_empty());
}

#[test]
fn geese_fly_in_a_v() {
    let mut s = Scene::new(meadow(), DVec3::ZERO);
    let goose = air::Kind::Goose;
    s.f.summon_flight(1, goose as u8, s.now).unwrap();
    s.run(60);
    let f = s.f.bands.flights.values().next().unwrap();
    let t = s.now.tick as f64;
    let lead = f.band.lead(t).unwrap();
    let way = lead.vel.with_y(0.0).normalize();
    let side = way.cross(DVec3::Y);
    for k in 1..f.band.many() {
        let off = f.band.place(k, t).unwrap() - lead.at;
        let (back, out) = (-off.dot(way), off.dot(side).abs());
        let room = goose.traits().room;
        assert!(
            (back - out).abs() < 0.8 * room,
            "{k}: {back} back, {out} out"
        );
        assert!(back > 0.4 * room);
    }
}

#[test]
fn crabs_live_on_the_shore_too_and_put_their_claws_up() {
    let sea = SEA_LEVEL;
    let beach = land(move |x, _| (sea + 6 - x.max(0) / 8, (x > 48).then_some(sea)));
    let mut s = Scene::new(beach, DVec3::new(-1500.0, sea as f64, 0.0));
    let home = Home {
        kind: Kind::Crab,
        variant: sea_variant(Kind::Crab, 1),
        at: DVec3::new(-100.0, sea as f64 + 6.0, 0.0),
        own: 0x1234_5678_9abc,
    };
    let id = s.f.settle_band(&home, None, 4, s.now).unwrap();
    let at = |s: &Scene| -> Vec<DVec3> {
        let b = &s.f.bands.all[&id].band;
        let t = s.now.tick as f64;
        b.members().filter_map(|k| b.place(k, t)).collect()
    };
    for _ in 0..600 {
        s.step();
        for p in at(&s) {
            assert!(p.y > sea as f64 - 26.0 && p.y < sea as f64 + 14.0, "{p}");
        }
    }
    let mut seen = [0; 3];
    for t in 0..900 {
        // (Somebody walks up to them, and off again.)
        let near = 60.0 + 3.0 * ((t % 240) as f64 - 120.0).abs();
        s.feet = at(&s)[t / 240] + DVec3::Z * (near - 40.0);
        s.step();
        let b = &s.f.bands.all[&id].band;
        for k in b.members() {
            match b.seat(k).unwrap().act {
                Act::Warn => seen[0] += 1,
                Act::Hide => seen[1] += 1,
                _ => seen[2] += 1,
            }
        }
    }
    assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
    // Food brings them.
    let said = s.f.feed_band(1, id, 0, s.now).unwrap();
    assert!(said.contains("eats"), "{said}");
    let eats = (0..400).any(|_| {
        s.step();
        let b = &s.f.bands.all[&id].band;
        (0..4).any(|k| b.seat(k).is_some_and(|s| s.act == Act::Eat))
    });
    assert!(eats);
}

/// What so many reindeer cost, as animals by themselves and as the others of
/// their herds, a quarter of the time frightened: `cargo test --release -p
/// brickstead-server --lib -- --ignored --nocapture what_a_herd_costs`
#[test]
#[ignore = "a measurement"]
fn what_a_herd_costs() {
    println!("herds | leading | with them | ms a tick, mean (99%, worst) | bytes a second");
    for with in [false, true] {
        let mut s = Scene::new(meadow(), DVec3::ZERO);
        s.f.limits.total = 2000;
        s.f.limits.per_player = 2000;
        // As many in all, either way.
        for k in 0.. {
            let p = DVec3::new((k % 4) as f64 * 700.0, 0.0, (k / 4 % 4) as f64 * 700.0)
                - DVec3::new(1050.0, 0.0, 1050.0);
            let g = s.f.settle(s.now, Species::Deer, 2, p);
            if !with {
                s.f.bands.with.clear();
                g.and_then(|g| s.f.groups.get_mut(&g))
                    .iter_mut()
                    .for_each(|g| g.with = None);
            }
            let more: usize = s.f.bands.with.values().map(|f| f.band.many()).sum();
            if s.f.animals.len() + more >= 150 {
                break;
            }
        }
        let more: usize = s.f.bands.with.values().map(|f| f.band.many()).sum();
        let (herds, lead) = (s.f.groups.len(), s.f.animals.len());
        let (mut took, mut bytes) = (Vec::new(), 0);
        for t in 0..30 * 120 {
            s.feet = if t % 900 < 225 {
                DVec3::X * (t % 225) as f64 * 6.0
            } else {
                DVec3::new(0.0, 0.0, 2000.0)
            };
            let from = std::time::Instant::now();
            s.step();
            took.push(from.elapsed().as_secs_f64() * 1e3);
            if t % 3 == 0 {
                let news = [
                    s.f.tell(1, ME, s.feet, s.now.tick),
                    s.f.tell_bands(1, s.feet, s.now.tick),
                ];
                let of = |m: &ServerMsg| brickstead_common::protocol::to_wire(m).len();
                bytes += news.iter().flatten().map(of).sum::<usize>();
            }
        }
        let mean = took.iter().sum::<f64>() / took.len() as f64;
        took.sort_by(f64::total_cmp);
        println!(
            "{herds} | {lead} | {more} | {mean:.3} ({:.3}, {:.3}) | {}",
            took[took.len() * 99 / 100],
            took[took.len() - 1],
            bytes / 120
        );
    }
}
