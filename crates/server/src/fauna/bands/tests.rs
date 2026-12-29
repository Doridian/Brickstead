//! Of bands, in a sea made to measure.

use brickstead_common::fauna::Who;
use brickstead_common::fauna::band::sea_variant;

use super::*;
use crate::fauna::way::tests::land;
use crate::fauna::way::{Look, Map};

const ME: [u8; 16] = [7; 16];

/// Water 600 deep with a hill in it that all but reaches the surface.
fn sea() -> Map {
    land(|x, z| {
        let off = (((x - 500) * (x - 500) + z * z) as f64).sqrt();
        ((-600 + (500 - off as i64).max(0)), Some(0))
    })
}

struct Scene {
    f: Fauna,
    now: Now,
    /// Where one player is, if they're there.
    feet: Option<DVec3>,
    prey: bool,
}

impl Scene {
    fn new() -> Self {
        let mut f = Fauna::new(5, None);
        (f.on, f.wild, f.map) = (true, false, sea());
        let now = Now {
            tick: 1000,
            seed: 5,
            day: 0.5,
            year: Default::default(),
        };
        Self {
            f,
            now,
            feet: Some(DVec3::new(0.0, -300.0, 1700.0)),
            prey: false,
        }
    }

    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.now.tick += 1;
            if let Some(feet) = self.feet {
                let mut w = Fauna::watcher(1, ME, feet, 0.0);
                (w.afoot, w.prey) = (true, self.prey);
                self.f.see(w, 1.0 / 30.0, self.now.tick);
            }
            self.f.tick(self.now);
        }
    }

    /// `many` of `kind` at `at`.
    fn band(&mut self, kind: Kind, at: DVec3, many: usize) -> u16 {
        let home = Home {
            kind,
            variant: sea_variant(kind, 0),
            at,
            own: 77,
        };
        let id = self.f.settle_band(&home, Some((9, 9, 0)), many, self.now);
        id.expect("room for them")
    }

    fn lot(&self, id: u16) -> &Lot {
        &self.f.bands.all[&id]
    }

    fn places(&self, id: u16) -> Vec<DVec3> {
        let (b, t) = (&self.lot(id).band, self.now.tick as f64);
        b.members().filter_map(|k| b.place(k, t)).collect()
    }

    fn who(&self, band: u16, member: u8) -> Who {
        let when = self.now.tick as f64;
        Who::Member { band, member, when }
    }
}

const HERE: DVec3 = DVec3::new(-300.0, -300.0, 0.0);

#[test]
fn everybody_sees_each_fish_where_the_server_has_it() {
    let mut s = Scene::new();
    let id = s.band(Kind::Herring, HERE, 48);
    let mut seen: Option<Band> = None;
    let mut bytes = 0;
    for t in 0..30 * 40 {
        // Somebody swims through them, twice.
        let x = -900.0 + (t % 600) as f64 * 2.0;
        s.feet = Some(DVec3::new(x, -310.0, 20.0));
        s.run(1);
        if t % 3 == 0
            && let Some(msg) = s.f.tell_bands(1, HERE, s.now.tick)
        {
            bytes += brickstead_common::protocol::to_wire(&msg).len();
            let ServerMsg::Bands(news) = msg else {
                unreachable!()
            };
            for (n, b) in news.come {
                assert_eq!(n, id);
                seen = Some(b);
            }
            for (_, c) in news.news {
                seen.as_mut().expect("told of first").change(c);
            }
            assert!(news.gone.is_empty());
        }
        // Even a few ticks after they last heard of it, and a bit late.
        let (seen, real) = (seen.as_mut().unwrap(), &s.lot(id).band);
        for late in [0.0, 2.5] {
            for k in real.members() {
                let when = s.now.tick as f64 - late;
                let (a, b) = (seen.place(k, when), real.place(k, when));
                let off = a.unwrap().distance(b.unwrap());
                assert!(off < 1e-9, "{k} is {off} off at {t}");
            }
        }
        if t % 100 == 0 {
            seen.forget(s.now.tick as u32);
        }
    }
    // Forty seconds of 48 fish.
    println!("{bytes} bytes");
    assert!(bytes < 12_000, "{bytes}");
}

#[test]
fn they_stay_in_the_water_whatever_frightens_them() {
    let mut s = Scene::new();
    let kinds = [
        (Kind::Herring, 48),
        (Kind::Anthias, 24),
        (Kind::Tuna, 9),
        (Kind::Stingray, 2),
        (Kind::Shark, 1),
        (Kind::Jelly, 8),
        (Kind::Octopus, 1),
        (Kind::Crab, 3),
    ];
    let mut all = Vec::new();
    for (k, (kind, many)) in kinds.into_iter().enumerate() {
        let at = DVec3::new(-1100.0 + 150.0 * k as f64, -300.0, -200.0);
        let look = Look::new(&s.f.map, at.y);
        let bottom = look.ground(at).unwrap();
        let y = match kind.swims() {
            Some(t) => (bottom + t.high.0 + 10.0).min(-60.0),
            None => bottom,
        };
        all.push((s.band(kind, at.with_y(y), many), kind));
    }
    let mut went = vec![0.0_f64; all.len()];
    let from: Vec<DVec3> = all.iter().map(|a| s.lot(a.0).at(s.now.tick)).collect();
    for t in 0..30 * 90 {
        let a = t as f64 * 0.01;
        s.feet = Some(DVec3::new(500.0 * a.sin(), -250.0, 300.0 * (1.7 * a).cos()));
        s.run(1);
        if t % 5 != 0 {
            continue;
        }
        let look = Look::new(&s.f.map, 0.0);
        for (n, &(id, kind)) in all.iter().enumerate() {
            went[n] = went[n].max(s.lot(id).at(s.now.tick).distance(from[n]));
            for p in s.places(id) {
                let ground = look.ground(p).expect("known land");
                // (By the map's own steps, a stud wide.)
                assert!(
                    p.y < 0.0 && p.y > ground - 22.0,
                    "{kind:?} at {p}: {ground}"
                );
            }
        }
    }
    for (n, (_, kind)) in all.iter().enumerate() {
        let moves = kind.swims().is_some_and(|t| t.roams > 300.0);
        assert!(!moves || went[n] > 100.0, "{kind:?} went {}", went[n]);
    }
}

#[test]
fn a_shoal_parts_round_a_swimmer_and_closes_up_again() {
    let mut s = Scene::new();
    let id = s.band(Kind::Herring, HERE, 48);
    s.run(60);
    let nearest = |s: &Scene, p: DVec3| {
        let off = s.places(id).into_iter().map(|f| f.distance(p));
        off.fold(f64::MAX, f64::min)
    };
    let wide = |s: &Scene| {
        let all = s.places(id);
        let mid = all.iter().sum::<DVec3>() / all.len() as f64;
        all.iter().map(|p| p.distance(mid)).sum::<f64>() / all.len() as f64
    };
    let before = wide(&s);
    // Right in the middle of them, all of a sudden.
    let mid = s.lot(id).at(s.now.tick);
    s.feet = Some(mid - DVec3::Y * 25.0);
    s.run(45);
    let (near, there) = (nearest(&s, mid), wide(&s));
    assert!(
        near > 35.0 && there > 1.1 * before,
        "{near}, {before} to {there}"
    );
    s.feet = Some(DVec3::new(0.0, -300.0, 1700.0));
    s.run(300);
    let after = wide(&s);
    assert!(after < 1.15 * before, "{before} to {after}");
}

#[test]
fn chasing_through_a_shoal_makes_no_more_than_a_few_animals() {
    let mut s = Scene::new();
    let id = s.band(Kind::Herring, HERE, 48);
    s.run(10);
    let mut out = 0;
    for k in 0..48 {
        out += s.f.split(id, k, 1, s.now).is_some() as usize;
    }
    assert_eq!((out, s.f.animals.len()), (8, 8));
    assert_eq!(s.lot(id).band.many(), 40);
    // Nor do many, all together.
    for client in 2..20 {
        for k in 0..48 {
            s.f.split(id, k, client, s.now);
        }
    }
    assert_eq!(s.f.animals.len(), 40);
}

#[test]
fn one_comes_out_right_where_it_was_and_goes_back_when_left_alone() {
    let mut s = Scene::new();
    let id = s.band(Kind::Perch, HERE, 5);
    s.run(100);
    let was = s.lot(id).band.place(2, s.now.tick as f64).unwrap();
    let one = s.f.split(id, 2, 1, s.now).unwrap();
    let a = &s.f.animals[s.f.slots[&one]];
    assert_eq!((a.at, a.sea()), (was, Some(Kind::Perch)));
    assert!(!s.lot(id).band.has(2) && s.lot(id).band.many() == 4);
    // It's no longer to be had where it was.
    assert!(s.f.sea_there(s.who(id, 2), was, 100.0, s.now).is_none());
    let mut last = was;
    for _ in 0..30 * 60 {
        s.run(1);
        let Some(&i) = s.f.slots.get(&one) else {
            let back = s.lot(id).band.place(2, s.now.tick as f64).unwrap();
            assert!(
                back.distance(last) < 25.0,
                "it's jumped from {last} to {back}"
            );
            assert!(s.lot(id).band.has(2) && s.f.animals.is_empty());
            return;
        };
        last = s.f.animals[i].at;
    }
    panic!("it never went back: it's at {last}");
}

#[test]
fn one_thats_hurt_never_goes_back() {
    let mut s = Scene::new();
    let id = s.band(Kind::Perch, HERE, 5);
    s.run(10);
    let who = s.who(id, 1);
    assert_eq!(s.f.strike_sea(1, who, HERE, s.now), Some(Kind::Perch));
    s.run(30 * 60);
    assert_eq!((s.f.animals.len(), s.lot(id).band.many()), (1, 4));
}

#[test]
fn a_fished_shoal_stays_smaller_and_grows_back() {
    let mut s = Scene::new();
    s.f.days = 10.0;
    let id = s.band(Kind::Herring, HERE, 40);
    s.run(10);
    for k in 0..6 {
        let who = s.who(id, k);
        assert_eq!(s.f.catch(ME, who, s.now), Ok(Kind::Herring));
    }
    assert_eq!(s.lot(id).band.many(), 34);
    // The world's closed, and opened again.
    let data = s.f.to_save().expect("something to save");
    let f = Fauna::new(5, Some(data));
    assert_eq!(f.bands.fished.missing((9, 9, 0), 10.0), 6);
    assert_eq!(f.bands.fished.missing((9, 9, 0), 10.5), 3);
    assert_eq!(f.bands.fished.missing((9, 9, 0), 12.0), 0);
    assert_eq!(f.bands.fished.missing((9, 9, 1), 10.0), 0);
}

#[test]
fn pets_saved_before_there_were_shoals_still_load() {
    // A cat called Tiger, in the form that 0.4.5 has.
    const OLD: &[u8] = &[
        83, 66, 65, 49, 1, 3, 67, 97, 116, 1, 1, 5, 84, 105, 103, 101, 114, 9, 7, 0, 0, 1, 0, 0, 0,
        0, 0, 0, 0, 36, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 52, 64,
    ];
    let f = Fauna::new(5, Some(OLD.to_vec()));
    assert_eq!(f.away.len(), 1);
    assert_eq!(f.away[0].kind, "Cat");
    assert_eq!(f.away[0].name.as_deref(), Some("Tiger"));
}

#[test]
fn nobody_reaches_what_isnt_there_or_too_far_off() {
    let mut s = Scene::new();
    let id = s.band(Kind::Herring, HERE, 40);
    s.run(200);
    let t = s.now.tick as f64;
    let at = s.lot(id).band.place(3, t).unwrap();
    let there = |who, eye| s.f.sea_there(who, eye, 480.0, s.now).is_some();
    let member = |band, member, when| Who::Member { band, member, when };
    assert!(there(member(id, 3, t), at + DVec3::X * 100.0));
    assert!(!there(member(id, 3, t), at + DVec3::X * 900.0));
    assert!(!there(member(id, 63, t), at) && !there(member(id, 255, t), at));
    assert!(!there(member(id + 1, 3, t), at));
    for when in [f64::NAN, f64::INFINITY, -1.0, t + 100.0, t - 1000.0] {
        assert!(!there(member(id, 3, when), at), "{when}");
    }
    assert!(!there(Who::One(1), at));
    assert!(!there(member(id, 3, t), DVec3::NAN));
}

#[test]
fn a_shark_goes_for_somebody_only_where_the_rules_have_it() {
    for prey in [false, true] {
        let mut s = Scene::new();
        s.prey = prey;
        s.feet = Some(HERE + DVec3::X * 200.0);
        s.band(Kind::Shark, HERE, 1);
        let mut bites = Vec::new();
        for _ in 0..30 * 90 {
            s.run(1);
            bites.extend(s.f.take_stings().iter().map(|_| s.now.tick));
        }
        assert_eq!(!bites.is_empty(), prey, "{bites:?}");
        // And lets them be for a while after that.
        assert!(bites.windows(2).all(|b| b[1] - b[0] > 200), "{bites:?}");
    }
}

#[test]
fn a_jellyfish_stings_who_touches_it_and_nobody_else() {
    let mut s = Scene::new();
    let id = s.band(Kind::Jelly, HERE, 8);
    s.run(30);
    s.feet = Some(HERE + DVec3::X * 400.0);
    s.run(60);
    assert!(s.f.take_stings().is_empty());
    s.feet = Some(s.places(id)[0] - DVec3::Y * 25.0);
    s.run(20);
    let stings = s.f.take_stings();
    assert_eq!(stings.len(), 1, "once, and not each tick");
    assert_eq!((stings[0].client, stings[0].halves), (1, 2));
    // Its tentacles do, too: whoever's head is well under it.
    s.run(60);
    s.f.take_stings();
    let mut stung = [0, 0];
    for (k, under) in [68.0, 95.0].into_iter().enumerate() {
        for _ in 0..120 {
            let b = &s.lot(id).band;
            let at = b.place(b.members().next().unwrap(), s.now.tick as f64);
            s.feet = Some(at.unwrap() - DVec3::Y * under);
            s.run(1);
            stung[k] += s.f.take_stings().len();
        }
    }
    assert!(stung[0] > 0 && stung[1] == 0, "{stung:?}");
}

#[test]
fn those_who_feed_them_have_them_round() {
    let mut s = Scene::new();
    let id = s.band(Kind::Tang, HERE, 8);
    s.run(10);
    s.feet = Some(HERE + DVec3::new(150.0, -30.0, 0.0));
    s.run(5);
    let said = s.f.feed_band(1, id, 0, s.now);
    assert!(said.is_some());
    s.run(150);
    let off = s.lot(id).at(s.now.tick).distance(s.feet.unwrap());
    assert!(off < 150.0, "{off}");
}

#[test]
fn a_fish_let_go_in_a_tank_swims_in_it_and_is_saved() {
    let mut s = Scene::new();
    let pool = (DVec3::new(0.0, 100.0, 0.0), DVec3::new(60.0, 140.0, 40.0));
    let at = DVec3::new(30.0, 120.0, 20.0);
    s.feet = Some(DVec3::new(0.0, 60.0, 200.0));
    s.run(2);
    assert_eq!(s.f.free(ME, Kind::Clown, at, Some(pool), s.now), Some(true));
    let mut went: f64 = 0.0;
    for _ in 0..30 * 40 {
        s.run(1);
        let p = s.f.animals[0].at;
        assert!(p.cmpge(pool.0).all() && p.cmple(pool.1).all(), "{p}");
        went = went.max(p.distance(at));
    }
    assert!(went > 12.0, "it went {went}");
    // Nobody else takes it.
    let id = s.f.animals[0].id;
    assert!(s.f.catch([8; 16], Who::One(id), s.now).is_err());
    let data = s.f.to_save().unwrap();
    let f = Fauna::new(5, Some(data));
    assert_eq!((f.away.len(), f.away[0].kind.as_str()), (1, "Sea"));
    assert!((f.away[0].at[1] - s.f.animals[0].at.y).abs() < 2.0);
    // Its water's gone: it lies there.
    s.f.set_pool(id, None);
    s.run(30);
    let there = s.f.animals[0].at;
    s.run(60);
    assert_eq!(s.f.animals[0].at, there);
    assert_eq!(s.f.catch(ME, Who::One(id), s.now), Ok(Kind::Clown));
}

/// What a tick costs with as many bands and players as there may be.
/// `cargo test --release -p brickstead-server --lib -- --ignored --nocapture
/// what_bands_cost`
#[test]
#[ignore = "a measurement"]
fn what_bands_cost() {
    println!("players | bands | members | ms a tick, mean (99%, worst) | bytes a second each");
    for (players, bands) in [(1, 0), (15, 0), (1, 26), (15, 100), (15, 400), (40, 600)] {
        let mut f = Fauna::new(5, None);
        (f.on, f.wild, f.map) = (true, false, sea());
        let mut s = Scene {
            f,
            now: Now {
                tick: 1000,
                seed: 5,
                day: 0.5,
                year: Default::default(),
            },
            feet: None,
            prey: false,
        };
        let mut rng = crate::fauna::Rng::new(3);
        let mut members = 0;
        while s.f.bands.all.len() < bands {
            let kind = Kind::ALL[rng.below(Kind::ALL.len())];
            let at = DVec3::new(
                rng.range(-1700.0, 1700.0),
                -300.0,
                rng.range(-1700.0, 1700.0),
            );
            let look = Look::new(&s.f.map, 0.0);
            let bottom = look.ground(at).unwrap();
            let y = if kind.swims().is_some() {
                -200.0
            } else {
                bottom
            };
            let home = Home {
                kind,
                variant: sea_variant(kind, 0),
                at: at.with_y(y),
                own: rng.below(1 << 30) as u64 * 0x1_0001_0001,
            };
            let many = homes::many(&home);
            if s.f.settle_band(&home, None, many, s.now).is_some() {
                members += many;
            }
        }
        let (mut took, mut bytes) = (Vec::new(), 0);
        for t in 0..1800 {
            s.now.tick += 1;
            for c in 0..players {
                let a = c as f64 + t as f64 * 0.004;
                let at = DVec3::new(1500.0 * a.sin(), -250.0, 1500.0 * (1.3 * a).cos());
                let mut w = Fauna::watcher(c, [c as u8; 16], at, a);
                (w.afoot, w.prey) = (true, true);
                s.f.see(w, 1.0 / 30.0, s.now.tick);
            }
            let from = std::time::Instant::now();
            s.f.tick(s.now);
            for c in (0..players).filter(|c| (s.now.tick + *c as u64).is_multiple_of(3)) {
                let eye = s.f.watchers.iter().find(|w| w.client == c).unwrap().feet;
                if let Some(msg) = s.f.tell_bands(c, eye, s.now.tick) {
                    bytes += brickstead_common::protocol::to_wire(&msg).len();
                }
            }
            took.push(from.elapsed().as_secs_f64() * 1e3);
        }
        let took = &mut took[200..];
        let mean = took.iter().sum::<f64>() / took.len() as f64;
        took.sort_by(f64::total_cmp);
        println!(
            "{players} | {bands} | {members} | {mean:.3} ({:.3}, {:.3}) | {}",
            took[took.len() * 99 / 100],
            took[took.len() - 1],
            bytes / 60 / players as usize
        );
    }
}
