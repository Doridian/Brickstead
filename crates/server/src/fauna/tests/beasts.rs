//! Those on four legs.

use super::*;

#[test]
fn wolves_go_together_and_keep_off_people() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 2300.0));
    s.now.day = 0.0;
    let g = s.put(Species::Wolf, 0, DVec3::ZERO, |a| a.len() >= 4);
    let mut howls = 0;
    let mut apart = 0;
    let ticks = 30 * 240;
    for _ in 0..ticks {
        s.step();
        let all = s.of(g);
        apart += (spread(&all) > 420.0) as usize;
        howls += all.iter().any(|a| a.act == Act::Howl) as usize;
    }
    assert!(apart * 20 < ticks, "apart {apart} of {ticks}");
    assert!(howls > 0, "never howled");
    let mut near = f64::MAX;
    // Someone walks right up to them, wherever they go. (Not so far that
    // they come to the edge of the land there is.)
    for _ in 0..30 * 20 {
        let to = middle(&s.of(g));
        s.feet += (to - s.feet).with_y(0.0).normalize() * 140.0 / 30.0;
        s.step();
        near = near.min(middle(&s.of(g)).distance(s.feet));
        for a in s.of(g) {
            // They may make as if to, but never come at anyone.
            assert!(a.at.distance(s.feet) > 40.0);
        }
    }
    assert!(near < 900.0, "{near}");
    assert!(s.blows.is_empty());
}

/// A fox by itself sits down some way off and barks at whoever's there;
/// two together don't, and nor does one that's come too near.
#[test]
fn a_lone_fox_sits_and_barks_from_afar() {
    let barks = |alone: bool, far: f64| {
        let mut s = Scene::new(meadow(), DVec3::new(far, 0.0, 0.0));
        s.now.day = 0.0;
        let g = s.put(Species::Fox, 0, DVec3::ZERO, |a| (a.len() == 1) == alone);
        let mut started = 0;
        let mut was = Act::Idle;
        for _ in 0..30 * 90 {
            s.step();
            let fox = s.of(g)[0];
            // Kept as far off as it was, wherever it goes.
            let (at, act) = (fox.at, fox.act);
            started += (act == Act::Bark && was != Act::Bark) as usize;
            if act == Act::Bark {
                assert!(fox.at.distance(s.feet) > 500.0);
            }
            was = act;
            s.feet = at + DVec3::X * far;
        }
        started
    };
    let alone = barks(true, 1400.0);
    assert!((4..40).contains(&alone), "{alone} barks");
    assert_eq!(barks(false, 1400.0), 0);
    assert_eq!(barks(true, 300.0), 0);
}

#[test]
fn deer_run_as_one_from_wolves_and_people() {
    let mut s = Scene::new(meadow(), DVec3::new(2500.0, 0.0, 0.0));
    let g = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 4);
    s.run(200);
    let start = middle(&s.of(g));
    s.feet = start + DVec3::new(500.0, 0.0, 0.0);
    s.run(75);
    let all = s.of(g);
    let went: Vec<_> = all.iter().map(|a| (a.act, a.at - start)).collect();
    assert!(all.iter().all(|a| a.at.distance(start) > 120.0), "{went:?}");
    assert!(all.iter().all(|a| a.at.x < start.x + 80.0), "the same way");
    assert!(spread(&all) < 320.0);
}

/// A bear's cubs stay by it; it shows it's seen you, and goes.
#[test]
fn a_bear_warns_and_leaves_with_its_cubs() {
    // (Whatever it was about, and wherever, when they came.)
    // (With cubs about it may walk right up to them, and then it means it.)
    let hits = (0..8).filter(|&dice| bear_leaves(dice)).count();
    assert!(hits < 3, "{hits} of 8 were hit");
}

/// Whether anybody was hit.
fn bear_leaves(dice: u64) -> bool {
    let mut s = Scene::new(meadow(), DVec3::new(2000.0, 0.0, 0.0));
    s.f.rng = Rng::new(dice);
    let g = s.put(Species::Bear, 0, DVec3::ZERO, |a| a.len() == 3);
    s.run(300);
    s.feet = s.of(g)[0].at + DVec3::new(450.0, 0.0, 0.0);
    let mut stood = false;
    for _ in 0..150 {
        s.step();
        stood |= matches!(s.of(g)[0].act, Act::Rear | Act::Warn);
    }
    assert!(stood, "it lets them know");
    let at = s.of(g)[0].at;
    s.feet = at + DVec3::new(240.0, 0.0, 0.0);
    // (It may make as if to come at them first.)
    let gone = (0..45 * 30).any(|_| {
        s.step();
        s.of(g)[0].at.distance(s.feet) > 380.0
    });
    assert!(gone, "it stays, with dice {dice}");
    assert!(spread(&s.of(g)) < 330.0, "the cubs were left");
    !s.blows.is_empty()
}

#[test]
fn they_dont_stand_in_each_other() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1800.0));
    let pair = |a: &[&Animal]| a.len() == 2 && !a[1].young;
    let foxes = s.put(Species::Fox, 0, DVec3::ZERO, pair);
    let wolves = s.put(Species::Wolf, 0, DVec3::X * 900.0, |a| a.len() >= 4);
    s.run(150);
    let mut crowded = 0;
    for _ in 0..3000 {
        s.step();
        for g in [foxes, wolves] {
            let all = s.of(g);
            let long = all[0].species.traits().long;
            let close = |i: usize| (0..i).any(|j| all[i].at.distance(all[j].at) < long);
            // (At play they're all over each other.)
            let plays = s.f.groups[&g].mood == Mood::Play;
            crowded += (!plays && (0..all.len()).any(close)) as usize;
        }
    }
    assert!(crowded < 150, "{crowded} of 6000");
}

fn under_a_tree(s: &Scene, a: &Animal) -> bool {
    s.f.map.at(a.at).is_some_and(|s| s.roof < 1000.0)
}

/// In the rain deer go under the trees, not all in the same moment, stay
/// there, and come out when it's over. Ducks take no notice.
#[test]
fn in_the_rain_deer_go_under_trees_and_out_again() {
    // (Several herds: there's not always room for all under the one tree.)
    let (mut dry, mut of) = (0, 0);
    let mut last = None;
    for seed in 0..8 {
        let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 1900.0));
        s.f.rng = Rng::new(seed);
        let g = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 4);
        s.run(100);
        s.f.set_rain(1, true);
        s.run(30 * 45);
        let all = s.of(g);
        dry += all.iter().filter(|a| under_a_tree(&s, a)).count();
        of += all.len();
        last = Some((s, g));
    }
    assert!(dry * 4 >= of * 3, "{dry} of {of}");
    let (mut s, g) = last.expect("made");
    // Hunched up, most of the time.
    let (many, mut hunched) = (s.of(g).len(), 0);
    for _ in 0..30 * 20 {
        s.step();
        hunched += (s.of(g).iter().filter(|a| a.act == Act::Huddle)).count();
    }
    assert!(hunched * 5 > 2 * many * 30 * 20, "{hunched} of {many}");
    s.f.set_rain(1, false);
    let mut shook = 0;
    for _ in 0..30 * 60 {
        s.step();
        shook += s.of(g).iter().any(|a| a.act == Act::Shake) as usize;
    }
    assert!(shook > 20, "they shake themselves dry");
    assert_ne!(s.f.groups[&g].mood, Mood::Shelter);

    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Duck, 0, DVec3::ZERO, |a| a.len() == 2);
    s.f.set_rain(1, true);
    s.run(30 * 60);
    assert!(s.of(g).iter().all(|a| a.act != Act::Huddle));
}

/// Day animals sleep at night, under a tree where there is one, and don't
/// turn over every moment; one of a herd stays up.
#[test]
fn a_herd_sleeps_under_a_tree_with_one_awake() {
    // (Several herds, as above.)
    let (mut under, mut of) = (0, 0);
    for seed in 0..6 {
        let (dry, n) = one_herd_sleeps(seed);
        (under, of) = (under + dry, of + n);
    }
    assert!(under * 2 > of, "{under} of {of}");
}

/// How many of a herd are under the trees after a night's sleep, and of how
/// many.
fn one_herd_sleeps(seed: u64) -> (usize, usize) {
    let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 1900.0));
    s.f.rng = Rng::new(seed);
    s.now.day = 0.0;
    let g = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 4);
    s.run(30 * 120);
    let was: Vec<_> = s.of(g).iter().map(|a| a.act).collect();
    let (mut asleep, mut changes, mut was, ticks) = (0, 0, was, 30 * 180);
    for _ in 0..ticks {
        s.step();
        let all = s.of(g);
        asleep += all.iter().filter(|a| a.act == Act::Sleep).count();
        let now: Vec<_> = all.iter().map(|a| a.act).collect();
        changes += now.iter().zip(&was).filter(|(a, b)| a != b).count();
        was = now;
    }
    let n = s.of(g).len();
    let share = asleep as f64 / (n * ticks) as f64;
    assert!((0.5..0.98).contains(&share), "{share}");
    // (Twice for each time it's their turn to look out.)
    assert!(changes < 4 * n, "{changes} by {n} in three minutes");
    (s.of(g).iter().filter(|a| under_a_tree(&s, a)).count(), n)
}

/// Every kind that hunts creeps up on something, runs after it, never gets
/// it, and gives up; and nobody's fewer for it. (But for what's small, below.)
#[test]
fn hunters_stalk_and_chase_and_what_is_big_or_flies_gets_away() {
    for (hunter, prey, day) in [
        (Species::Wolf, Species::Deer, 0.0),
        (Species::Coyote, Species::Raccoon, 0.0),
        (Species::Fox, Species::Crow, 0.3),
        (Species::Cat, Species::Crow, 0.3),
        (Species::Cheetah, Species::Deer, 0.5),
        (Species::Lion, Species::Deer, 0.0),
        (Species::Panther, Species::Raccoon, 0.0),
    ] {
        let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 2300.0));
        let grown = |a: &[&Animal]| a.iter().all(|a| !a.young);
        s.now.day = day;
        let h = s.put(hunter, 0, DVec3::ZERO, grown);
        // Just out of its sight.
        let gap = mind::hunts(hunter, prey) + 180.0;
        let mut p = s.put(prey, 0, DVec3::X * gap, |_| true);
        let many = s.of(p).len();
        let mut close = 0;
        let (mut stalked, mut rushed, mut hunts, mut was) = (0, 0, 0, false);
        for _ in 0..30 * 900 {
            // As hungry as can be, every so often.
            let g = s.f.groups.get_mut(&h).unwrap();
            if g.hunt.is_none() {
                (g.needs.hungry, g.needs.tired) = (1.0, 0.0);
            }
            let hunt = g.hunt;
            if hunt.is_none() && middle(&s.of(h)).distance(middle(&s.of(p))) > gap + 300.0 {
                // Elsewhere by now: here come some others.
                s.f.remove(|a| a.group == p);
                p = s.put(prey, 0, s.of(h)[0].at + DVec3::X * gap, |a| a.len() == many);
            }
            let mid = 0.5 * (middle(&s.of(h)) + middle(&s.of(p)));
            s.feet = mid.with_y(0.0) + DVec3::Z * 1900.0;
            s.step();
            hunts += (hunt.is_some() && !was) as usize;
            was = hunt.is_some();
            stalked += s.of(h).iter().any(|a| a.act == Act::Stalk) as usize;
            rushed += hunt.is_some_and(|h| h.rush) as usize;
            for a in s.of(h) {
                for b in s.of(p) {
                    close += (hunt.is_some() && a.at.distance(b.at) < 12.0) as usize;
                }
            }
            // (Nor so far that the land ends.)
            if (hunts > 5 && rushed > 0) || hunts > 40 || mid.length() > 3600.0 {
                break;
            }
        }
        // (One may run right past them.)
        assert!(close < 30, "{hunter:?} got it: {close}");
        assert!(hunts > 0 && stalked > 60, "{hunter:?} {hunts} {stalked}");
        assert!(rushed > 0, "{hunter:?} only ever crept");
        assert_eq!(s.of(p).len(), many, "{prey:?} gone");
    }
}

/// Of `tries` chases of `hunter` after rabbits, how many it gets one in; it
/// eats then, and never gets a young one, nor two at once.
fn rabbits_caught(hunter: Species, tries: usize, dice: u64) -> usize {
    let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 2300.0));
    s.now.day = 0.2;
    s.f.rng = Rng::new(dice);
    let h = s.put(hunter, 0, DVec3::ZERO, |a| a.iter().all(|a| !a.young));
    let (mut ran, mut caught, mut was) = (0, 0, false);
    let young = |s: &Scene, p| s.of(p).iter().filter(|a| a.young).count();
    let mut p = None;
    for _ in 0..30 * 60 * 90 {
        let at = s.of(h)[0].at;
        let away =
            p.is_none_or(|p| !s.f.groups.contains_key(&p) || middle(&s.of(p)).distance(at) > 900.0);
        let g = s.f.groups.get_mut(&h).unwrap();
        if g.hunt.is_none() && g.mood != Mood::Rest {
            (g.needs.hungry, g.needs.tired, g.hunts_at) = (1.0, 0.0, 0);
        }
        if g.hunt.is_none() && (away || at.length() > 2500.0) {
            // Back to the middle, and here come some others.
            for m in g.members.clone() {
                let i = s.f.slots[&m];
                s.f.animals[i].at = DVec3::new(20.0 * (m % 7) as f64, 0.0, 0.0);
            }
            if let Some(p) = p {
                s.f.remove(|a| a.group == p);
            }
            p = Some(s.put(Species::Rabbit, 0, DVec3::X * 460.0, |_| true));
        }
        // (Near enough for all of them to stay about.)
        s.feet = s.of(h)[0].at.with_y(0.0) + DVec3::Z * 1900.0;
        let (many, small) = p.map_or((0, 0), |p| (s.of(p).len(), young(&s, p)));
        s.step();
        let gone = many - p.map_or(0, |p| s.of(p).len());
        assert!(gone <= 1, "{gone} at once");
        if gone == 1 {
            caught += 1;
            assert_eq!(p.map_or(0, |p| young(&s, p)), small, "a young one");
            assert!(s.of(h).iter().any(|a| a.act == Act::Eat));
        }
        let rush = s.f.groups[&h].hunt.is_some_and(|h| h.rush);
        ran += (rush && !was) as usize;
        was = rush;
        if ran > tries {
            return caught;
        }
    }
    panic!("{hunter:?} ran after {ran} only");
}

#[test]
fn a_rabbit_is_caught_now_and_then() {
    for (hunter, least) in [(Species::Coyote, 20), (Species::Fox, 3)] {
        let caught: usize = std::thread::scope(|s| {
            let one = |dice| s.spawn(move || rabbits_caught(hunter, 30, dice));
            let all: Vec<_> = (0..4).map(one).collect();
            all.into_iter().map(|t| t.join().unwrap()).sum()
        });
        println!("{hunter:?}: {caught} of 120");
        assert!((least..80).contains(&caught), "{hunter:?}: {caught} of 120");
    }
}

/// At dusk a pack of coyotes yaps, all of them, one howling as others yip;
/// two of them don't, nor does a pack at noon.
#[test]
fn a_pack_of_coyotes_yaps_from_dusk_on() {
    let yaps = |day: f64, pack: bool| {
        let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 2300.0));
        s.now.day = day;
        let g = s.put(Species::Coyote, 0, DVec3::ZERO, |a| {
            (a.len() >= 3) == pack && a.len() != 1 && a.iter().all(|a| !a.young)
        });
        let (mut together, mut who) = (0, std::collections::BTreeSet::new());
        for _ in 0..30 * 240 {
            s.now.day = day;
            s.step();
            let all = s.of(g);
            let does = |what| all.iter().filter(|a| a.act == what).count();
            together += (does(Act::Howl) == 1 && does(Act::Bark) > 0) as usize;
            who.extend(all.iter().filter(|a| a.act == Act::Bark).map(|a| a.id));
        }
        (together, who.len())
    };
    let (together, who) = yaps(0.8, true);
    assert!(together > 300 && who >= 3, "{together} by {who}");
    assert_eq!(yaps(0.8, false).0, 0);
    assert_eq!(yaps(0.5, true).0, 0);
}

/// A pride lies about most of the day, and is up at night; the other big
/// cats are by themselves, or with their young.
#[test]
fn lions_laze_by_day_in_prides_and_other_big_cats_live_alone() {
    let awake = |day: f64| {
        let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 1900.0));
        s.now.day = day;
        let g = s.put(Species::Lion, 0, DVec3::ZERO, |a| a.len() >= 3);
        let grown = |v: u8| {
            s.of(g)
                .iter()
                .filter(|a| !a.young && a.variant == v)
                .count()
        };
        assert!(
            grown(1) > grown(0) && grown(0) == 1,
            "lionesses, and a lion"
        );
        let ticks = 30 * 1200;
        let lies = (0..ticks).filter(|_| {
            s.keep_up(g);
            s.step();
            s.f.groups[&g].mood.lies()
        });
        1.0 - lies.count() as f64 / ticks as f64
    };
    let (day, night) = (awake(0.5), awake(0.0));
    assert!(
        day < 0.45 && night > 0.6 && night > 1.6 * day,
        "{day} {night}"
    );
    for species in Species::ALL.into_iter().filter(|s| s.big_cat()) {
        if species == Species::Lion {
            continue;
        }
        let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1900.0));
        for _ in 0..12 {
            let g = s.put(species, 0, DVec3::ZERO, |_| true);
            assert_eq!(s.of(g).iter().filter(|a| !a.young).count(), 1);
            s.f.remove(|_| true);
        }
    }
}

/// A cheetah's faster than anything, but not for long, and sits a good
/// while afterwards.
#[test]
fn a_cheetah_sprints_faster_than_anyone_and_soon_tires() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1900.0));
    let h = s.put(Species::Cheetah, 0, DVec3::ZERO, |a| a.len() == 1);
    s.put(Species::Deer, 0, DVec3::X * 900.0, |a| a.len() > 3);
    let (mut most, mut ran, mut sat) = (0.0f64, 0, 0);
    for _ in 0..30 * 120 {
        let g = s.f.groups.get_mut(&h).unwrap();
        if g.hunt.is_none() && ran == 0 {
            (g.needs.hungry, g.needs.tired, g.hunts_at) = (1.0, 0.0, 0);
        }
        let rush = g.hunt.is_some_and(|h| h.rush);
        s.step();
        most = most.max(s.of(h)[0].speed);
        ran += rush as usize;
        sat += (ran > 0 && s.of(h)[0].act == Act::Sit) as usize;
    }
    assert!(most > Species::Deer.traits().run, "{most}");
    assert!((10..30 * 5).contains(&ran), "{ran}");
    assert!(sat > 30 * 6, "{sat}");
}

fn polar(s: &mut Scene, at: DVec3) -> u16 {
    s.put(Species::Bear, 2, at, |a| a.len() == 1)
}

/// It sees somebody from afar, stands up to look at them, comes at them,
/// hits hard, and has had enough after a few blows.
#[test]
fn a_polar_bear_stares_then_charges_and_hits_and_gives_up() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 900.0));
    let g = polar(&mut s, DVec3::ZERO);
    let (mut reared, mut charged, mut done) = (0, 0, 0);
    for t in 0..30 * 60 {
        s.step();
        if let Some((_, push)) = s.blows.last().filter(|b| b.0 == s.now.tick) {
            // Off, away from it, and up a bit.
            let a = s.of(g)[0];
            let away = (s.feet - a.at).with_y(0.0).normalize();
            assert!(push.with_y(0.0).normalize().dot(away) > 0.95);
            assert!((250.0..600.0).contains(&push.length()) && push.y > 50.0);
            assert_eq!(a.act, Act::Strike);
            s.feet += away * 150.0;
        }
        let a = s.of(g)[0];
        reared += (a.act == Act::Rear) as usize;
        if a.act == Act::Charge {
            assert!(reared > 30, "no warning");
            charged += 1;
        }
        if charged > 0 && s.f.groups[&g].charge.is_none() {
            done = t;
            break;
        }
    }
    assert!(charged > 30 && done > 0, "{charged} {done}");
    assert!((1..=3).contains(&s.blows.len()), "{:?}", s.blows);
    // Time to get up again in between.
    assert!(s.blows.windows(2).all(|w| w[1].0 - w[0].0 >= 60));
    // It goes its own way for a while then.
    let many = s.blows.len();
    s.run(30 * 10);
    assert_eq!(s.blows.len(), many);
}

/// Who flies, rides, or stands behind a wall can't be got at; who runs is
/// followed so far and no further.
#[test]
fn nobody_is_hit_flying_or_up_on_something_and_running_helps() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 600.0));
    s.afoot = false;
    let g = polar(&mut s, DVec3::ZERO);
    s.run(30 * 40);
    assert!(s.blows.is_empty(), "flying");

    // On a block too high for it.
    let block = land(|x, z| {
        let on = x.abs() < 60 && (z - 600).abs() < 60;
        (if on { 70 } else { 0 }, None)
    });
    let mut s = Scene::new(block, DVec3::new(0.0, 70.0, 600.0));
    polar(&mut s, DVec3::ZERO);
    s.run(30 * 60);
    assert!(s.blows.is_empty(), "{:?}", s.blows);
    let _ = g;

    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 700.0));
    let g = polar(&mut s, DVec3::ZERO);
    let mut charged = false;
    for _ in 0..30 * 60 {
        charged |= s.f.groups[&g].charge.is_some();
        if charged {
            // (A sprint.)
            s.feet.z += 224.0 / 30.0;
        }
        s.step();
        if charged && s.f.groups[&g].charge.is_none() {
            break;
        }
    }
    assert!(charged && s.blows.is_empty(), "{:?}", s.blows);
    assert!(s.f.groups[&g].charge.is_none(), "it's still at it");
    assert!(s.of(g)[0].at.z < 2200.0);
}

/// By day a lion that's walked up to only makes as if to; at night it
/// means it.
#[test]
fn a_lion_bluffs_by_day_and_hits_at_night() {
    let blows = |day: f64| {
        let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1500.0));
        s.now.day = day;
        let g = s.put(Species::Lion, 1, DVec3::ZERO, |a| a.len() == 4);
        let mut charged = false;
        for _ in 0..30 * 60 {
            let to = (middle(&s.of(g)) - s.feet).with_y(0.0);
            s.feet += to.normalize_or_zero() * 140.0 / 30.0;
            s.step();
            charged |= s.f.groups[&g].charge.is_some();
        }
        assert!(charged, "at {day}");
        s.blows.len()
    };
    assert_eq!(blows(0.5), 0);
    assert!(blows(0.0) > 0);
}

/// A bear by herself makes off; with cubs she comes at whoever's near
/// them, and they get behind her.
#[test]
fn a_mother_bear_stands_up_for_her_cubs() {
    let charged = |cubs: bool| {
        let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 900.0));
        let g = s.put(Species::Bear, 0, DVec3::ZERO, |a| (a.len() > 1) == cubs);
        (0..30 * 12).any(|_| {
            let to = (middle(&s.of(g)) - s.feet).with_y(0.0);
            s.feet += to.normalize_or_zero() * 120.0 / 30.0;
            s.step();
            s.f.groups[&g].charge.is_some()
        })
    };
    assert!(charged(true));
    assert!(!charged(false));
}

#[test]
fn a_hedgehog_rolls_up_when_anything_comes_near_and_out_again() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 900.0));
    s.now.day = 0.0;
    let g = s.put(Species::Hedgehog, 0, DVec3::ZERO, |_| true);
    s.run(60);
    assert_ne!(s.of(g)[0].act, Act::Curl);
    s.feet = s.of(g)[0].at + DVec3::Z * 60.0;
    s.run(45);
    let at = s.of(g)[0].at;
    for _ in 0..90 {
        s.step();
        // (Somebody walking round it.)
        s.feet = at + way::ahead(s.now.tick as f64 * 0.03) * 60.0;
        assert_eq!(s.of(g)[0].act, Act::Curl);
        assert!(s.of(g)[0].at.distance(at) < 2.0);
    }
    s.feet = at + DVec3::Z * 1200.0;
    s.run(30 * 12);
    assert_ne!(s.of(g)[0].act, Act::Curl);
    // A fox will do as well.
    let at = s.of(g)[0].at;
    let f = s.put(Species::Fox, 0, at + DVec3::X * 50.0, |a| a.len() == 1);
    s.run(20);
    assert_eq!(s.of(g)[0].act, Act::Curl);
    let _ = f;
}

/// It stamps its feet, then turns its back; and nothing that hunts stays
/// near it.
#[test]
fn a_skunk_stamps_then_sprays_and_the_fox_is_off() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 700.0));
    s.now.day = 0.0;
    let g = s.put(Species::Skunk, 0, DVec3::ZERO, |a| a.len() == 1);
    let f = s.put(Species::Fox, 0, DVec3::X * 300.0, |a| a.len() == 1);
    let (mut stamped, mut sprayed) = (0, 0);
    for _ in 0..30 * 25 {
        let to = (s.of(g)[0].at - s.feet).with_y(0.0);
        s.feet += to.normalize_or_zero() * 60.0 / 30.0;
        s.step();
        let a = s.of(g)[0];
        match a.act {
            Act::Stamp => stamped += 1,
            Act::Spray => {
                assert!(stamped > 10, "no warning");
                sprayed += 1;
            }
            _ => {}
        }
        if sprayed == 40 {
            // Its back to them.
            let to = (s.feet - a.at).with_y(0.0).normalize();
            assert!(way::ahead(a.yaw).dot(to) < -0.5);
            break;
        }
    }
    assert!(sprayed == 40, "{stamped} {sprayed}");
    s.run(90);
    let off = s.of(f)[0].at.distance(s.of(g)[0].at);
    assert!(off > 400.0, "{off}");
}

/// Seen, they keep still and one thumps; come any nearer, they're off, to
/// and fro, and gone; and out again once it's quiet.
#[test]
fn rabbits_freeze_and_thump_then_bolt_to_their_holes() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1500.0));
    s.now.day = 0.3;
    let g = s.put(Species::Rabbit, 0, DVec3::ZERO, |a| a.len() >= 3);
    s.run(60);
    let (mut thumped, mut hidden) = (false, 0);
    let (mut left, mut right) = (false, false);
    for _ in 0..30 * 30 {
        let to = (middle(&s.of(g)) - s.feet).with_y(0.0);
        if to.length() > 180.0 {
            s.feet += to.normalize() * 60.0 / 30.0;
        }
        s.step();
        let goal = s.f.groups[&g].alarm.map(|a| a.1);
        for a in s.of(g) {
            thumped |= a.act == Act::Stamp;
            if let Some(goal) = goal.filter(|_| a.act == Act::Flee && a.speed > 150.0) {
                let off = way::wrapped(a.yaw - way::towards(goal - a.at));
                left |= off > 0.3;
                right |= off < -0.3;
            }
        }
        hidden = s.of(g).iter().filter(|a| a.act == Act::Hide).count();
        if hidden == s.of(g).len() {
            break;
        }
    }
    assert!(thumped, "no thump");
    assert!(left && right, "straight on");
    assert_eq!(hidden, s.of(g).len(), "not all gone");
    s.feet = middle(&s.of(g)) + DVec3::Z * 1500.0;
    s.run(30 * 25);
    assert!(s.of(g).iter().all(|a| a.act != Act::Hide));
}

/// What frightens the deer frightens the rabbits next to them.
#[test]
fn those_who_graze_together_flee_together() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1800.0));
    s.now.day = 0.3;
    let d = s.put(Species::Deer, 0, DVec3::ZERO, |_| true);
    let r = s.put(Species::Rabbit, 0, DVec3::X * -500.0, |_| true);
    s.run(30);
    s.feet = middle(&s.of(d)) + DVec3::X * 370.0;
    assert!(s.feet.distance(middle(&s.of(r))) > 2.0 * Species::Rabbit.traits().shy);
    s.run(45);
    assert!(s.f.groups[&d].alarm.is_some() && s.f.groups[&r].alarm.is_some());
}

/// A stag sees off one cougar, but a pack of wolves he runs from.
#[test]
fn a_stag_stands_up_to_one_hunter_not_to_a_pack() {
    let stood = |hunter: Species, many: usize| {
        (0..12).any(|k| {
            let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 2200.0));
            s.f.rng = Rng::new(k);
            let d = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() > 3);
            let h = s.put(hunter, 0, DVec3::X * 200.0, |a| a.len() >= many);
            let stands = (0..60).any(|_| {
                s.step();
                s.f.groups[&d].charge.is_some()
            });
            if stands {
                s.run(30);
                assert!(s.f.groups[&h].alarm.is_some(), "it doesn't mind");
            }
            assert!(s.blows.is_empty());
            stands
        })
    };
    assert!(stood(Species::Cougar, 1));
    assert!(!stood(Species::Wolf, 3));
}

#[test]
fn crows_come_down_to_what_hunters_leave() {
    let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 1800.0));
    let g = s.put(Species::Crow, 0, DVec3::X * 1300.0, |_| true);
    let f = s.put(Species::Fox, 0, DVec3::X * -1200.0, |_| true);
    s.run(30);
    for id in [g, f] {
        s.f.groups.get_mut(&id).unwrap().mood = Mood::Feed;
    }
    s.f.leavings(DVec3::ZERO, s.now);
    let to = s.f.groups[&f].goal.length();
    assert!((450.0..700.0).contains(&to), "a fox waits its turn: {to}");
    s.run(30 * 14);
    let near = s.of(g).iter().filter(|a| a.at.length() < 260.0).count();
    assert!(near * 2 > s.of(g).len(), "{near}");
}

/// Kits, and a pack that's in the mood, chase, pounce and roll about.
#[test]
fn they_play_and_drink_and_do_a_bit_of_everything() {
    use std::collections::BTreeMap;
    // Half of it lake.
    let shore = || land(|x, _| if x < 0 { (-60, Some(-4)) } else { (0, None) });
    for species in [
        Species::Wolf,
        Species::Fox,
        Species::Coyote,
        Species::Bear,
        Species::Lion,
    ] {
        let mut s = Scene::new(shore(), DVec3::new(300.0, 0.0, 2300.0));
        s.now.day = if species.nocturnal() { 0.0 } else { 0.5 };
        let g = s.put(species, 0, DVec3::new(200.0, 0.0, 0.0), |a| a.len() > 2);
        let mut acts: BTreeMap<String, usize> = BTreeMap::new();
        let (mut since, mut mood, mut short) = (0, s.f.groups[&g].mood, 0);
        let (mut boxing, mut alone) = (0, 0);
        for _ in 0..30 * 900 {
            s.keep_up(g);
            s.step();
            let all = s.of(g);
            for a in all.iter().filter(|a| a.act == Act::Spar) {
                boxing += 1;
                let near = |o: &&&Animal| {
                    o.id != a.id && o.at.distance(a.at) < 1.6 * species.traits().long + 10.0
                };
                alone += usize::from(all.iter().filter(near).count() == 0);
            }
            for a in all {
                *acts.entry(format!("{:?}", a.act)).or_default() += 1;
            }
            let now = s.f.groups[&g].mood;
            if now != mood {
                // (Nobody's near to frighten them.)
                short += (s.now.tick - since < 45) as usize;
                (since, mood) = (s.now.tick, now);
            }
        }
        for what in ["Pounce", "Roll", "Bow", "Drink", "Forage", "Sit", "Spar"] {
            let some = acts.get(what).is_some_and(|&n| n > 20);
            assert!(some, "{species:?}: no {what} in {acts:?}");
        }
        assert!(short < 3, "{species:?} dithers: {short}");
        assert!(alone * 4 < boxing, "{species:?}: {alone} of {boxing} alone");
    }
}
