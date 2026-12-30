//! How they look, tested on the parts to be drawn.

use super::*;

/// Everything round the origin.
const ROUND: View = View {
    eye: DVec3::ZERO,
    ahead: DVec3::X,
    sin: 1.0,
    cos: -1.0,
};

fn told(all: &mut Animals, info: &Info, at: DVec3, act: Act, new: bool) {
    let here = if new { vec![info.clone()] } else { Vec::new() };
    let m = Place::new(at, 0.0, 0.0, act, false);
    all.told(News::come(here), vec![(info.id, m)], at);
}

fn info(species: Species, variant: u8, young: bool) -> Info {
    Info {
        id: 1,
        species,
        variant,
        young,
        bond: Bond::Wild,
        grade: 0,
        name: None,
    }
}

/// Every look has its parts (which fit their meshes: building one that
/// doesn't panics), none empty nor too much to draw many of.
#[test]
fn every_kind_has_its_parts() {
    let (all, meshes) = Animals::new(10);
    assert!(meshes.iter().all(|m| !m.free.is_empty()));
    assert!(all.rigs.iter().all(|r| r.first >= 10));
    for rig in &all.rigs {
        let own = &meshes[rig.first - 10..][..rig.parts.len()];
        let quads: usize = own.iter().map(|m| m.free.len()).sum();
        assert!(quads < 1500, "{quads}");
    }
    for s in Species::ALL {
        for v in 0..=s.variants().len() as u8 {
            for young in [false, true] {
                assert!(models::look(s, v, young) < models::looks(s));
            }
        }
    }
}

/// Between one word from the server and the next they glide, and end up
/// where they were said to be.
#[test]
fn they_glide_to_where_theyre_said_to_be() {
    let (mut all, _) = Animals::new(0);
    let fox = info(Species::Fox, 0, false);
    let start = DVec3::new(1e6, 40.0, -300.0);
    told(&mut all, &fox, start, Act::Idle, true);
    let mut was = start;
    for n in 1..=30 {
        told(
            &mut all,
            &fox,
            start + DVec3::X * 12.0 * n as f64,
            Act::Idle,
            false,
        );
        for _ in 0..6 {
            all.step(1.0 / 60.0, 0.0, start, None);
            let at = all.all[&1].at;
            assert!(at.x >= was.x && at.x - was.x < 4.0, "{}", at.x - was.x);
            was = at;
        }
    }
    for _ in 0..30 {
        all.step(1.0 / 60.0, 0.0, start, None);
    }
    let a = &all.all[&1];
    assert!(a.at.distance(start + DVec3::X * 360.0) < 0.3);
    assert!(a.speed < 5.0);
}

/// In a crowd those further off are told of rarely, and glide all the
/// same: no faster nor slower than they go, and without a jump.
#[test]
fn those_rarely_told_of_go_evenly() {
    for (far, crowd) in [(300.0, 1.0), (2500.0, 1.0), (1000.0, 4.0), (4000.0, 4.0)] {
        let (mut all, _) = Animals::new(0);
        let eye = DVec3::X * far;
        let every = told_every(far, crowd) as usize;
        let mut was = DVec3::ZERO;
        for frame in 0..60 * 12 {
            if frame % (6 * every) == 0 {
                // Round in a wide circle, 60 units a second.
                let turn = frame as f64 / 60.0 * 0.3;
                let at = DVec3::new(200.0 * turn.sin(), 0.0, 200.0 * turn.cos());
                let mut news = News::default();
                if frame == 0 {
                    news = News::come(vec![info(Species::Wolf, 0, false)]);
                }
                news.set_crowd(crowd);
                let place = Place::new(at, turn, 0.0, Act::Idle, false);
                all.told(news, vec![(1, place)], eye);
            }
            all.step(1.0 / 60.0, 0.0, eye, None);
            let at = all.all[&1].at;
            let speed = at.distance(was) * 60.0;
            was = at;
            if frame > 60 * 5 {
                assert!((45.0..70.0).contains(&speed), "{far} off: {speed}");
            }
        }
    }
}

/// Told that it leans, up a slope, it's the head that goes up.
#[test]
fn going_uphill_their_heads_are_higher() {
    let (mut all, _) = Animals::new(0);
    let high = |all: &mut Animals, lean: f64| {
        all.clear();
        let m = Place::new(DVec3::ZERO, 1.0, lean, Act::Idle, false);
        let here = vec![info(Species::Bear, 0, false)];
        all.told(News::come(here), vec![(1, m)], DVec3::ZERO);
        all.step(1.0 / 30.0, 0.0, DVec3::ZERO, None);
        let rig = &all.rigs[all.all[&1].rig];
        let head = rig.parts.iter().position(|p| p.0 == Role::Head).unwrap();
        let placed = all.seen_in(ROUND).nth(head).unwrap();
        placed.1.y
    };
    let (up, level, down) = (
        high(&mut all, 0.4),
        high(&mut all, 0.0),
        high(&mut all, -0.4),
    );
    assert!(
        up > level + 2.0 && down < level - 2.0,
        "{up} {level} {down}"
    );
}

/// On a slope, up or down, all four feet are on it still.
#[test]
fn their_feet_are_on_the_slope() {
    let (mut all, meshes) = Animals::new(0);
    let kinds = Species::ALL.into_iter().filter(|s| s.legs(false).is_some());
    for (species, lean) in kinds.flat_map(|s| [-0.7, -0.35, 0.35, 0.7].map(|l| (s, l))) {
        all.clear();
        let m = Place::new(DVec3::ZERO, 0.0, lean, Act::Idle, false);
        let here = vec![info(species, 0, false)];
        all.told(News::come(here), vec![(1, m)], DVec3::ZERO);
        for _ in 0..60 {
            all.step(1.0 / 30.0, 0.0, DVec3::ZERO, None);
        }
        let placed: Vec<_> = all.seen_in(ROUND).collect();
        let rig = &all.rigs[all.all[&1].rig];
        for (part, at, size, rot) in placed {
            let role = rig.parts[part - rig.first].0;
            // (Some have arms there, that hang.)
            let arms = matches!(species, Species::Snowman | Species::Colossus);
            if !matches!(role, Role::Leg(k) if !arms || k > 1) {
                continue;
            }
            let corners = meshes[part].free.iter().flat_map(|q| q.corners);
            let over = corners.map(|c| {
                let c = [c, c >> 10, c >> 20].map(|c| (c & 1023) as f64);
                let p = at + rot * DVec3::from_array(c) * (size * crate::avatar::SCALE) as f64;
                // (It faces -Z, up the slope or down it.)
                p.y + p.z * m.lean().tan()
            });
            let low = over.fold(f64::MAX, f64::min);
            // (The edge of a flat paw is in a steep slope a little.)
            // (A large one's the more.)
            let paw = if species == Species::Colossus {
                1.6
            } else {
                1.0
            };
            let least = paw * if lean.abs() > 0.5 { -7.0 } else { -4.0 };
            assert!(
                (least..2.5).contains(&low),
                "{species:?}, {lean}: {role:?} {low}"
            );
        }
    }
}

/// The room the server keeps for them (`Species::body`) is what they
/// take as they're drawn, whatever they're doing.
#[test]
fn they_are_no_larger_than_the_server_thinks() {
    use Act::*;
    let (mut all, meshes) = Animals::new(0);
    // (Not in the air, nor up a tree.)
    let acts = [
        Idle, Alert, Forage, Sit, Sleep, Rear, Warn, Howl, Wash, Eat, Bark, Stalk, Flee, Roll,
        Swat, Drink, Huddle, Shake, Charge, Strike, Stamp, Spar, Spin,
    ];
    for species in Species::ALL {
        for act in acts {
            let Some(body) = species.body(act, false) else {
                continue;
            };
            let never = match species {
                Species::Deer => matches!(act, Howl | Bark),
                Species::Unicorn => matches!(act, Howl | Bark | Wash),
                _ => false,
            };
            if never {
                continue;
            }
            // (Nor do foes do any of what's done at ease. Winding up, they're
            // off the ground or on the spot.)
            let stalks = act == Stalk && species == Species::RustHound;
            if species.hostile() && !stalks && !matches!(act, Idle | Alert) {
                continue;
            }
            // How far ahead, behind and to either side, and how low.
            let (mut nose, mut rump, mut tail, mut wide) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
            let mut low = f64::MAX;
            // (And any way it sleeps.)
            let naps = if act == Sleep { 12 } else { 1 };
            for (v, nap) in
                (0..species.variants().len() as u8).flat_map(|v| (0..naps).map(move |n| (v, n)))
            {
                all.clear();
                told(&mut all, &info(species, v, false), DVec3::ZERO, act, true);
                all.all.get_mut(&1).unwrap().naps = nap;
                for k in 0..150 {
                    all.step(1.0 / 30.0, 0.0, DVec3::ZERO, None);
                    if k < 45 || k % 3 > 0 {
                        continue;
                    }
                    let placed: Vec<_> = all.seen_in(ROUND).collect();
                    let rig = &all.rigs[all.all[&1].rig];
                    for (part, at, size, rot) in placed {
                        let role = rig.parts[part - rig.first].0;
                        for c in meshes[part].free.iter().flat_map(|q| q.corners) {
                            let c = [c, c >> 10, c >> 20].map(|c| (c & 1023) as f64);
                            let size = (size * crate::avatar::SCALE) as f64;
                            let p = at + rot * DVec3::from_array(c) * size;
                            if role == Role::Tail {
                                tail = tail.max(p.z);
                                continue;
                            }
                            (nose, rump) = (nose.max(-p.z), rump.max(p.z));
                            wide = wide.max(p.x.abs());
                            if role == Role::Body {
                                low = low.min(p.y);
                            }
                        }
                    }
                }
            }
            let took = format!("{species:?} {act:?}: {nose:.1} {rump:.1} {tail:.1} {wide:.1}");

            assert!(nose < body.nose + 3.5, "{took}, {body:?}");
            assert!(rump < body.rump + 4.5, "{took}, {body:?}");
            assert!(tail < body.tail.max(body.rump) + 4.5, "{took}, {body:?}");
            assert!(wide < body.half.max(body.brow) + 3.5, "{took}, {body:?}");
            if act == Idle {
                // Nor much smaller, or they'd keep off things for nothing.
                assert!(nose > body.nose - 8.0 && rump > body.rump - 4.0, "{took}");
                assert!((low - body.belly).abs() < 2.0, "{took}, {low:.1} up");
            }
        }
    }
}

/// Standing, their feet are on the ground, and sitting they stay there.
#[test]
fn feet_stay_on_the_ground() {
    let (mut all, meshes) = Animals::new(0);
    for (species, act) in [
        (Species::Bear, Act::Idle),
        (Species::Wolf, Act::Howl),
        (Species::Fox, Act::Sit),
        (Species::Fox, Act::Bark),
        (Species::Deer, Act::Forage),
        (Species::Unicorn, Act::Idle),
        (Species::Unicorn, Act::Forage),
        (Species::Duck, Act::Idle),
        (Species::Coyote, Act::Idle),
        (Species::Coyote, Act::Howl),
        (Species::Coyote, Act::Bow),
        (Species::Fox, Act::Roll),
        (Species::Wolf, Act::Roll),
        (Species::Cat, Act::Stalk),
        (Species::Fox, Act::Huddle),
        (Species::Deer, Act::Huddle),
        (Species::Bear, Act::Drink),
        (Species::Lion, Act::Idle),
        (Species::Lion, Act::Sleep),
        (Species::Bear, Act::Sleep),
        (Species::Fox, Act::Sleep),
        (Species::Cat, Act::Sleep),
        (Species::Wolf, Act::Spar),
        (Species::Cheetah, Act::Sit),
        (Species::SnowLeopard, Act::Stalk),
        (Species::Tiger, Act::Huddle),
        (Species::Crow, Act::Idle),
        (Species::Gull, Act::Idle),
        (Species::Rabbit, Act::Idle),
        (Species::Rabbit, Act::Sit),
        (Species::Hedgehog, Act::Forage),
        (Species::Hedgehog, Act::Curl),
        (Species::Skunk, Act::Spray),
        (Species::Bear, Act::Strike),
    ] {
        all.clear();
        told(&mut all, &info(species, 0, false), DVec3::ZERO, act, true);
        for _ in 0..200 {
            all.step(1.0 / 60.0, 0.0, DVec3::ZERO, None);
        }
        let lowest = (all.seen_in(ROUND))
            .flat_map(|(part, at, size, rot)| {
                let corners = meshes[part].free.iter().flat_map(|q| q.corners);
                corners
                    .map(move |c| {
                        let p = DVec3::new(
                            (c & 1023) as f64,
                            (c >> 10 & 1023) as f64,
                            (c >> 20 & 1023) as f64,
                        );
                        (at + rot * p * (size * crate::avatar::SCALE) as f64).y
                    })
                    .collect::<Vec<_>>()
            })
            .fold(f64::MAX, f64::min);
        let tall = species.traits().tall;
        assert!(lowest.abs() < 0.12 * tall, "{species:?} {act:?}: {lowest}");
    }
}

/// A pack that howls together is one sound, a crow's caw its own.
#[test]
fn coyotes_howl_as_one_and_crows_caw() {
    let (mut all, _) = Animals::new(0);
    let mut one = |id: u16, species: Species, act: Act, new: bool| {
        let mut i = info(species, 0, false);
        i.id = id;
        told(&mut all, &i, DVec3::X * 40.0 * id as f64, act, new);
        all.step(0.02, 0.0, DVec3::ZERO, None);
        all.take_heard()
    };
    let mut heard = Vec::new();
    for (act, new) in [(Act::Idle, true), (Act::Howl, false)] {
        for id in 0..4 {
            heard.extend(one(id, Species::Coyote, act, new));
        }
    }
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].0, Sound::Coyote);
    one(9, Species::Crow, Act::Idle, true);
    assert_eq!(one(9, Species::Crow, Act::Bark, false)[0].0, Sound::Crow);
}

#[test]
fn foxes_bark_by_day_and_scream_at_night_too() {
    let screams = |hour: f64| {
        let (mut all, _) = Animals::new(0);
        all.set_hour(hour);
        let fox = info(Species::Fox, 0, false);
        let mut heard = Vec::new();
        for k in 0..200 {
            let act = [Act::Sit, Act::Bark][k % 2];
            told(&mut all, &fox, DVec3::X * 40.0, act, k == 0);
            all.step(0.02, 0.0, DVec3::ZERO, None);
            heard.extend(all.take_heard());
        }
        assert_eq!(heard.len(), 100);
        heard.iter().filter(|h| h.0 == Sound::FoxScream).count()
    };
    assert_eq!(screams(0.5), 0);
    assert!((20..60).contains(&screams(0.0)));
}

/// One cloud for each time a skunk turns its back, and out behind it.
#[test]
fn a_skunk_sprays_once_and_backwards() {
    let (mut all, _) = Animals::new(0);
    let skunk = info(Species::Skunk, 0, false);
    told(&mut all, &skunk, DVec3::ZERO, Act::Idle, true);
    all.step(0.1, 0.0, DVec3::ZERO, None);
    told(&mut all, &skunk, DVec3::ZERO, Act::Spray, false);
    let mut puffs = Vec::new();
    for _ in 0..90 {
        all.step(1.0 / 60.0, 0.0, DVec3::ZERO, None);
        puffs.extend(all.take_puffs());
    }
    assert_eq!(puffs.len(), 1);
    // (It faces -z.)
    assert!(puffs[0].1.z > 0.9 && puffs[0].0.z > 0.0, "{puffs:?}");
}

#[test]
fn whats_aimed_at_is_found_and_says_what_e_does() {
    let (mut all, _) = Animals::new(0);
    let at = DVec3::new(0.0, 0.0, -200.0);
    told(&mut all, &info(Species::Cat, 0, false), at, Act::Sit, true);
    all.step(0.1, 0.0, DVec3::ZERO, None);
    let eye = DVec3::new(0.0, 50.0, 0.0);
    let dir = (at + DVec3::Y * 7.0 - eye).normalize();
    assert_eq!(all.aimed(eye, dir, 480.0), Some(Who::One(1)));
    assert_eq!(all.aimed(eye, dir, 100.0), None, "behind something");
    assert_eq!(all.aimed(eye, DVec3::X, 480.0), None);
    assert_eq!(
        all.labels(Some(Who::One(1)), eye)[0].1,
        "wild cat (E: feed)"
    );
}

/// What a frame's share of them costs, up to a zoo of thousands within
/// 24 m, all round whoever looks: `cargo test --release
/// -p brickstead-client --lib -- --ignored --nocapture what_animals`
#[test]
#[ignore = "a measurement"]
fn what_animals_cost_a_frame() {
    let camera = Camera::new(DVec3::ZERO);
    println!("animals | in view | parts drawn | faces | step, ms | parts, ms");
    let views = [("all", ROUND), ("70°", View::new(&camera, 1.78))];
    for (n, (name, view)) in [64u16, 1000, 4000]
        .into_iter()
        .flat_map(|n| views.map(|v| (n, v)))
    {
        let (mut all, meshes) = Animals::new(0);
        let mut places = Vec::new();
        for k in 0..n {
            let mut i = info(Species::ALL[k as usize % Species::ALL.len()], 0, false);
            i.id = k;
            // (Evenly all over the round.)
            let (r, turn) = (2400.0 * (k as f64 / n as f64).sqrt(), 2.4 * k as f64);
            let at = DVec3::new(r * turn.sin(), -50.0, r * turn.cos());
            places.push((i, at));
        }
        for (i, at) in &places {
            told(&mut all, i, *at, Act::Idle, true);
        }
        let (mut step, mut parts, mut faces, mut place) = (0.0, 0, 0, 0.0);
        let frames = 60_000 / n as usize;
        let mut out: Vec<Placed> = Vec::new();
        for f in 0..frames {
            if f % 20 == 0 {
                // Half of them walk.
                for (i, at) in places.iter_mut().filter(|p| p.0.id % 2 == 0) {
                    *at += DVec3::X * 4.0;
                    told(&mut all, i, *at, Act::Idle, false);
                }
            }
            let t = std::time::Instant::now();
            all.step(1.0 / 200.0, 0.0, DVec3::ZERO, None);
            step += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            out.clear();
            out.extend(all.seen_in(view));
            out.sort_by_key(|p| p.0);
            place += t.elapsed().as_secs_f64();
            parts += out.len();
            faces += out.iter().map(|p| meshes[p.0].free.len()).sum::<usize>();
        }
        let ms = 1e3 / frames as f64;
        println!(
            "{n:7} | {name:7} | {:11} | {:6} | {:.3} | {:.3}",
            parts / frames,
            faces / frames,
            step * ms,
            place * ms
        );
    }
    // As many others of herds as there may be, a third of them on their way.
    use brickstead_common::fauna::band::{Band, BandNews, Change};
    let (mut all, _) = Animals::new(0);
    let mut band = Band::new((Species::Deer, 2), 5, DVec3::ZERO, 0, 0.0);
    for k in 0..64u8 {
        let at = DVec3::new((k % 8) as f64 * 90.0, 0.0, (k / 8) as f64 * 90.0);
        let to = at + DVec3::X * if k % 3 == 0 { 900.0 } else { 0.0 };
        band.change(Change::Seat(k, band.trip(100, at, to, 600, 0.0)));
    }
    band.change(Change::Here(u64::MAX));
    all.told_of_bands(&BandNews {
        tick: 100,
        come: vec![(1, band.clone()), (2, band)],
        ..BandNews::default()
    });
    let t = std::time::Instant::now();
    for f in 0..2000 {
        all.step(1.0 / 200.0, 100.0 + 0.15 * f as f64, DVec3::ZERO, None);
    }
    let ms = t.elapsed().as_secs_f64() * 1e3 / 2000.0;
    println!("128 in bands: {ms:.4} ms to step");
}

/// Going from one place to another as a witch does, there are bits at both
/// ends; and one that's beaten comes apart, once.
#[test]
fn a_witch_is_gone_in_bits_and_one_beaten_comes_apart() {
    let (mut all, _) = Animals::new(0);
    let witch = info(Species::Witch, 0, false);
    told(&mut all, &witch, DVec3::ZERO, Act::Idle, true);
    all.step(0.1, 0.0, DVec3::ZERO, None);
    let there = DVec3::X * 600.0;
    told(&mut all, &witch, there, Act::Idle, false);
    assert_eq!(all.take_bits().len(), 2);
    all.step(0.01, 0.0, DVec3::ZERO, None);
    assert!(all.all[&1].at.distance(there) < 1.0);
    for _ in 0..3 {
        told(&mut all, &witch, there, Act::Crumble, false);
        all.step(0.1, 0.0, DVec3::ZERO, None);
    }
    assert_eq!(all.take_bits().len(), 1);
    // Nobody hits what's been beaten.
    let eye = there + DVec3::new(-80.0, 22.0, 0.0);
    assert_eq!(all.foe(eye, DVec3::X, 170.0), None);
    told(&mut all, &witch, there, Act::Idle, false);
    assert_eq!(all.foe(eye, DVec3::X, 170.0), Some(1));
    assert_eq!(all.aimed(eye, DVec3::X, 170.0), None, "nor feeds it");
}

/// A stronger foe is larger, and doesn't look like a plain one.
#[test]
fn grades_are_told_apart_by_looking() {
    let (all, meshes) = Animals::new(0);
    for species in Species::ALL.into_iter().filter(|s| s.hostile()) {
        let looks = models::looks(species);
        let colours = |grade: usize| {
            let rig = &all.rigs[all.first[&species] + grade * looks];
            let own = &meshes[rig.first..][..rig.parts.len()];
            let quads = own.iter().flat_map(|m| m.free.iter());
            quads.map(|q| q.colour_edges & 0xffff).collect::<Vec<_>>()
        };
        let (plain, hard, dread) = (colours(0), colours(1), colours(2));
        assert!(hard.len() > plain.len() && dread.len() > hard.len());
        let same = plain.iter().zip(&dread).filter(|(a, b)| a == b).count();
        assert!(
            4 * same < plain.len(),
            "{species:?}: {same} of {}",
            plain.len()
        );
        let gold = brickstead_common::colour::GOLD.0 as u32;
        assert!(dread.contains(&gold), "{species:?} has its crown");
    }
}

/// Those the server only says a band of are animals like any other: where they
/// should be, facing the way they go, and there to be fed.
#[test]
fn the_others_of_a_herd_are_seen_as_animals() {
    use brickstead_common::fauna::band::{Band, BandNews, Change};

    let (mut all, _) = Animals::new(0);
    let mut band = Band::new((Species::Deer, 2), 5, DVec3::ZERO, 0, 0.0);
    for k in 0..6u8 {
        let at = DVec3::X * 90.0 * k as f64;
        let s = band.trip(100, at, at, 0, 0.0);
        band.change(Change::Seat(k, s.then(Act::Forage, Some(1.0))));
    }
    band.change(Change::Here(0b11_1111));
    let news = |come, gone, news| BandNews {
        tick: 100,
        come,
        gone,
        news,
    };
    all.told_of_bands(&news(vec![(7, band.clone())], vec![], vec![]));
    let step = |all: &mut Animals, from: usize, to: usize| {
        for t in from..to {
            all.step(1.0 / 30.0, t as f64, DVec3::Z * 300.0, None);
        }
    };
    step(&mut all, 100, 130);
    assert_eq!(all.everyone().count(), 6);
    assert!(all.everyone().all(|(_, a)| a.act == Act::Forage));
    // One goes off at a run, along Z.
    let from = DVec3::X * 90.0;
    let s = band.trip(130, from, from + DVec3::Z * 500.0, 60, 0.0);
    let change = Change::Seat(1, s.then(Act::Alert, None));
    all.told_of_bands(&news(vec![], vec![], vec![(7, change.clone())]));
    band.change(change);
    step(&mut all, 130, 175);
    let find = |all: &Animals, n: u8| {
        let is = |w: Who| matches!(w, Who::Member { member, .. } if member == n);
        let found = all.everyone().find(|(w, _)| is(*w));
        found.map(|(w, a)| (w, a.act, a.at, a.yaw))
    };
    let (_, act, at, yaw) = find(&all, 1).unwrap();
    assert_eq!(act, Act::Flee);
    assert!(at.distance(band.place(1, 174.0).unwrap()) < 1.0);
    assert!(wrapped(yaw - PI).abs() < 0.2, "{yaw}");
    step(&mut all, 175, 200);
    assert_eq!(find(&all, 1).unwrap().1, Act::Alert);
    // Aimed at, it's offered food, and said to be the one it is.
    let there = find(&all, 3).unwrap().2 + DVec3::Y * 20.0;
    let eye = there + DVec3::new(0.0, 10.0, 150.0);
    let who = all.aimed(eye, (there - eye).normalize(), 480.0);
    assert!(
        matches!(
            who,
            Some(Who::Member {
                band: 7,
                member: 3,
                ..
            })
        ),
        "{who:?}"
    );
    assert!(all.labels(who, eye).iter().any(|l| l.1.contains("E: feed")));
    // Gone so far that it's another band, they're the same animals still.
    let ages: f64 = all.everyone().map(|(_, a)| a.age).sum();
    all.told_of_bands(&news(vec![(8, band)], vec![7], vec![]));
    assert_eq!(all.everyone().map(|(_, a)| a.age).sum::<f64>(), ages);
    all.told_of_bands(&news(vec![], vec![8], vec![]));
    assert!(all.is_empty());
}
