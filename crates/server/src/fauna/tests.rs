use glam::I64Vec3;

use super::way::tests::land;
use super::*;

const NOON: f64 = 0.5;

/// Animals on made land, where only those put there are, and one player,
/// at `feet`.
struct Scene {
    f: Fauna,
    now: Now,
    feet: DVec3,
    /// They're neither flying nor riding.
    afoot: bool,
    /// Every blow they've had: when, and how they were pushed.
    blows: Vec<(u64, DVec3)>,
}

const ME: PlayerId = [7; 16];

impl Scene {
    fn new(map: Map, feet: DVec3) -> Self {
        let mut f = Fauna::new(5, None);
        (f.on, f.wild, f.map) = (true, false, map);
        let now = Now {
            tick: 0,
            seed: 5,
            day: NOON,
        };
        let mut s = Self {
            f,
            now,
            feet,
            afoot: true,
            blows: Vec::new(),
        };
        s.run(1);
        s
    }

    fn step(&mut self) {
        self.now.tick += 1;
        let mut w = Fauna::watcher(1, ME, self.feet, 0.0);
        w.afoot = self.afoot;
        self.f.see(w, 1.0 / 30.0, self.now.tick);
        self.f.tick(self.now);
        for (client, push) in self.f.take_shoves() {
            assert_eq!(client, 1);
            self.blows.push((self.now.tick, push));
        }
        assert!(self.f.finder.taken <= way::NODES);
    }

    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.step();
        }
    }

    /// The player stays in sight of `group`, but well away, wherever it
    /// goes.
    fn keep_up(&mut self, group: u16) {
        if let Some(a) = self.of(group).first() {
            self.feet = a.at.with_y(0.0) + DVec3::Z * 1900.0;
        }
    }

    /// A group of `species` at `p`, made again until it's as `wanted`.
    fn put(
        &mut self,
        species: Species,
        variant: u8,
        p: DVec3,
        wanted: impl Fn(&[&Animal]) -> bool,
    ) -> u16 {
        for _ in 0..80 {
            if let Some(g) = self.f.settle(self.now, species, variant, p) {
                if wanted(&self.of(g)) {
                    return g;
                }
                self.f.remove(|a| a.group == g);
            }
        }
        panic!("no such {species:?}");
    }

    fn of(&self, group: u16) -> Vec<&Animal> {
        (self.f.groups.get(&group).iter())
            .flat_map(|g| &g.members)
            .map(|m| &self.f.animals[self.f.slots[m]])
            .collect()
    }
}

/// A lake 1200 across, in meadows.
fn lake() -> Map {
    land(|x, z| {
        if x * x + z * z < 600 * 600 {
            (-60, Some(-4))
        } else {
            (0, None)
        }
    })
}

fn meadow() -> Map {
    land(|_, _| (0, None))
}

fn middle(all: &[&Animal]) -> DVec3 {
    all.iter().map(|a| a.at).sum::<DVec3>() / all.len() as f64
}

/// The furthest one is from the first.
fn spread(all: &[&Animal]) -> f64 {
    all.iter()
        .map(|a| a.at.distance(all[0].at))
        .fold(0.0, f64::max)
}

fn family(all: &[&Animal]) -> bool {
    all.iter().filter(|a| a.young).count() >= 3
}

#[test]
fn ducklings_follow_their_mother_in_a_line() {
    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Duck, 0, DVec3::ZERO, family);
    s.run(300);
    let (mut way, mut going, mut in_line) = (0.0, 0, 0);
    let mut was = s.of(g)[0].at;
    for _ in 0..30 * 180 {
        s.step();
        let all = s.of(g);
        way += all[0].at.distance(was);
        was = all[0].at;
        assert!(spread(&all) < 160.0, "{}", spread(&all));
        // (Afloat, all of them, unless they're ashore for a rest.)
        assert!(all.iter().all(|a| a.at.y >= -5.0), "none sinks");
        if all[0].speed > 18.0 {
            // Each a little way behind the one before.
            let young = &all[1..];
            let near = |w: &[&Animal]| w[0].at.distance(w[1].at) < 45.0;
            going += 1;
            in_line += (young.windows(2).filter(|w| w[1].young && w[0].young)).all(near) as u32;
        }
    }
    assert!(way > 500.0, "they went {way}");
    assert!(going > 200, "{going}");
    assert!(in_line * 10 > going * 8, "{in_line} of {going}");
}

#[test]
fn a_duck_family_flees_together_over_the_water() {
    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Duck, 0, DVec3::new(350.0, 0.0, 0.0), family);
    s.run(300);
    // Straight at them, but not as fast as they can go.
    let start = middle(&s.of(g));
    s.feet = start + DVec3::new(330.0, 0.0, 0.0);
    for _ in 0..30 * 6 {
        s.feet += (start - s.feet).normalize_or_zero() * 50.0 / 30.0;
        s.step();
        let all = s.of(g);
        assert!(spread(&all) < 220.0, "{}", spread(&all));
    }
    let all = s.of(g);
    let (went, off) = (middle(&all).distance(start), middle(&all).distance(s.feet));
    assert!(went > 100.0 && off > 150.0, "went {went}, {off} off");
    assert!(all.iter().all(|a| a.at.y > -5.0));
}

#[test]
fn lone_ducks_pair_up_and_have_ducklings() {
    let mut s = Scene::new(lake(), DVec3::new(1800.0, 0.0, 0.0));
    let one = |v: u8| move |a: &[&Animal]| a.len() == 1 && a[0].variant == v;
    s.put(Species::Duck, 0, DVec3::new(-300.0, 0.0, 0.0), one(0));
    s.put(Species::Duck, 0, DVec3::new(300.0, 0.0, 0.0), one(1));
    s.run(30 * 60);
    assert_eq!(s.f.groups.len(), 1, "a pair");
    let g = *s.f.groups.keys().next().unwrap();
    assert_eq!(
        s.of(g).iter().map(|a| a.variant).collect::<Vec<_>>(),
        [0, 1]
    );
    s.run(30 * 120);
    assert!(family(&s.of(g)), "and their ducklings");
}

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
    // Someone walks right up to them, wherever they go.
    for _ in 0..30 * 40 {
        let to = middle(&s.of(g));
        s.feet += (to - s.feet).with_y(0.0).normalize() * 140.0 / 30.0;
        s.step();
        for a in s.of(g) {
            // They may make as if to, but never come at anyone.
            assert!(a.at.distance(s.feet) > 40.0);
        }
    }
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

#[test]
fn fish_keep_in_a_shoal_and_in_the_water() {
    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Fish, 2, DVec3::ZERO, |a| a.len() >= 6);
    s.run(200);
    let mut together = 0;
    for _ in 0..3000 {
        s.step();
        let all = s.of(g);
        for a in &all {
            let spot = s.f.map.at(a.at).unwrap();
            assert!(
                spot.water
                    .is_some_and(|w| a.at.y < w && a.at.y > spot.ground)
            );
        }
        together += (spread(&all) < 160.0) as usize;
    }
    assert!(together > 2700, "{together}");
}

/// A bear's cubs stay by it; it shows it's seen you, and goes.
#[test]
fn a_bear_warns_and_leaves_with_its_cubs() {
    let mut s = Scene::new(meadow(), DVec3::new(2000.0, 0.0, 0.0));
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
    let gone = (0..30 * 30).any(|_| {
        s.step();
        s.of(g)[0].at.distance(s.feet) > 380.0
    });
    assert!(gone, "it stays");
    assert!(s.blows.is_empty());
    assert!(spread(&s.of(g)) < 330.0, "the cubs were left");
}

/// A tree at the origin (a trunk 20 wide, 60 high), and flowers about.
fn orchard() -> Map {
    let mut map = land(|x, z| {
        let trunk = (-10..10).contains(&x) && (-10..10).contains(&z);
        (if trunk { 60 } else { 0 }, None)
    });
    let slab = tile_of(DVec3::ZERO);
    let tile = map.tiles.get_mut(&slab).unwrap();
    tile.trunks.push((I64Vec3::ZERO, 60));
    tile.flowers = (0..12)
        .map(|i| I64Vec3::new(100 + 40 * (i % 4), 4, 100 + 60 * (i / 4)))
        .collect();
    map
}

#[test]
fn bees_go_from_flower_to_flower_and_home_at_night() {
    let mut s = Scene::new(orchard(), DVec3::new(900.0, 0.0, 0.0));
    let g = s.put(Species::Bee, 0, DVec3::new(60.0, 0.0, 60.0), |a| {
        a.len() >= 4
    });
    let home = s.f.groups[&g].home;
    let (mut at_flowers, mut at_home) = (0, 0);
    for _ in 0..30 * 90 {
        s.step();
        for a in s.of(g).iter().filter(|a| a.species == Species::Bee) {
            at_flowers += (a.act == Act::Forage) as u32;
            at_home += (a.act == Act::Hide) as u32;
        }
    }
    assert!(at_flowers > 100 && at_home > 100, "{at_flowers} {at_home}");
    s.now.day = 0.0;
    s.run(30 * 40);
    for a in s.of(g) {
        assert!(a.at.distance(home) < 8.0, "{:?} at {}", a.species, a.at);
    }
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

#[test]
fn a_frightened_squirrel_goes_up_its_tree_on_the_far_side() {
    let mut s = Scene::new(orchard(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Squirrel, 0, DVec3::new(80.0, 0.0, 30.0), |a| {
        a.len() == 1
    });
    s.run(100);
    s.feet = s.of(g)[0].at.with_y(0.0) + DVec3::new(130.0, 0.0, 0.0);
    s.run(200);
    let a = s.of(g)[0];
    assert_eq!(a.mode, Mode::Trunk, "at {}", a.at);
    assert!(a.at.y > 15.0);
    let between = a.at.with_y(0.0).normalize().dot(s.feet.normalize());
    assert!(between < 0.0, "the trunk's between them: {}", a.at);
}

/// A meadow with a tree in the middle of every so many units: its trunk 20
/// wide, and leaves 140 across from 80 up.
fn park() -> Map {
    let mut map = meadow();
    for (slab, t) in map.tiles.iter_mut() {
        let mid = I64Vec3::new(slab.1.x as i64 * 640 + 320, 0, slab.1.y as i64 * 640 + 320);
        t.roofed(slab.1, |x, z| {
            let (dx, dz) = ((x + 5 - mid.x).abs(), (z + 5 - mid.z).abs());
            (dx < 70 && dz < 70).then_some((80, 130, dx < 10 && dz < 10))
        });
        t.trunks.push((mid, 80));
        t.perches.push(mid + I64Vec3::Y * 130);
    }
    map
}

fn under_a_tree(s: &Scene, a: &Animal) -> bool {
    s.f.map.at(a.at).is_some_and(|s| s.roof < 1000.0)
}

/// In the rain deer go under the trees, not all in the same moment, stay
/// there, and come out when it's over. Ducks take no notice.
#[test]
fn in_the_rain_deer_go_under_trees_and_out_again() {
    let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 4);
    s.run(100);
    s.f.set_rain(1, true);
    s.run(30 * 45);
    let all = s.of(g);
    let dry = all.iter().filter(|a| under_a_tree(&s, a)).count();
    assert!(dry * 4 >= all.len() * 3, "{dry} of {}", all.len());
    // Hunched up, most of the time.
    let (many, mut hunched) = (all.len(), 0);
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
    let mut s = Scene::new(park(), DVec3::new(0.0, 0.0, 1900.0));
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
    let all: Vec<_> = (s.of(g).iter())
        .map(|a| (a.at.round(), a.act, under_a_tree(&s, a)))
        .collect();
    let goal = s.f.groups[&g].goal;
    assert!(
        all.iter().filter(|a| a.2).count() * 2 > n,
        "{goal}: {all:?}"
    );
}

/// Every kind that hunts creeps up on something, runs after it, never gets
/// it, and gives up; and nobody's fewer for it.
#[test]
fn hunters_stalk_and_chase_and_never_catch_anything() {
    for (hunter, prey, day) in [
        (Species::Wolf, Species::Deer, 0.0),
        (Species::Coyote, Species::Raccoon, 0.0),
        (Species::Fox, Species::Crow, 0.3),
        (Species::Cat, Species::Crow, 0.3),
        (Species::Cheetah, Species::Deer, 0.5),
        (Species::Lion, Species::Deer, 0.0),
        (Species::Panther, Species::Raccoon, 0.0),
        (Species::Fox, Species::Rabbit, 0.2),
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
        for _ in 0..30 * 900 {
            s.keep_up(g);
            s.step();
            for a in s.of(g) {
                *acts.entry(format!("{:?}", a.act)).or_default() += 1;
            }
            let now = s.f.groups[&g].mood;
            if now != mood {
                // (Nobody's near to frighten them.)
                short += (s.now.tick - since < 45) as usize;
                (since, mood) = (s.now.tick, now);
            }
        }
        for what in ["Pounce", "Roll", "Bow", "Drink", "Forage", "Sit"] {
            let some = acts.get(what).is_some_and(|&n| n > 20);
            assert!(some, "{species:?}: no {what} in {acts:?}");
        }
        assert!(short < 3, "{species:?} dithers: {short}");
    }
}

/// Rough ground: hills in steps of a brick, boulders, walls with gaps in
/// them, and a pen.
fn rough() -> Map {
    land(|x, z| {
        let (cx, cz) = (x.div_euclid(10), z.div_euclid(10));
        // Low hills, a brick a step.
        let wave = |v: i64, long: f64| (v as f64 / long).sin();
        let hill = 30.0 * wave(x, 170.0) * wave(z, 130.0) + 22.0 * wave(x + z, 90.0);
        let mut y = (hill.max(0.0) / 12.0).floor() as i64 * 12;
        // Boulders and trunks, two or three studs wide.
        let (bx, bz) = (cx.div_euclid(17), cz.div_euclid(17));
        let lot = (bx * 7349 + bz * 9151).rem_euclid(97);
        let (ox, oz) = (lot % 13, lot * 5 % 13);
        let own = (cx.rem_euclid(17) - ox, cz.rem_euclid(17) - oz);
        if (0..2 + lot % 2).contains(&own.0) && (0..2 + lot % 2).contains(&own.1) {
            y += 36 + lot;
        }
        // Long walls, a stud thick, with a gap four studs wide every so
        // often.
        if cz.rem_euclid(48) == 0 && cx.rem_euclid(30) > 3 {
            y += 60;
        }
        (y, None)
    })
}

/// How deep in the land the worst of `a` is, as it's drawn: what of the
/// ground under it is higher than its belly there.
fn sunk(map: &Map, a: &Animal) -> f64 {
    let b = a.species.body(a.act, a.young).unwrap();
    let (dir, side) = (
        way::ahead(a.yaw),
        way::ahead(a.yaw - std::f64::consts::FRAC_PI_2),
    );
    let mut worst = 0.0f64;
    let mut s = 3.0 - b.rump;
    while s <= b.nose - 3.0 {
        let wide = if s > 1.3 * b.legs { b.brow } else { b.half };
        for w in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            // (It's rounder than that: a corner of it doesn't count.)
            let p = a.at + dir * s + side * w * (wide - 3.0);
            let own = a.at.y + s * a.lean.tan() + b.belly;
            worst = worst.max(map.at(p).map_or(0.0, |g| g.ground - own));
        }
        s += 3.0;
    }
    worst
}

/// Big animals going about among walls, boulders and hills stay out of
/// them, nose, flanks and rump, but for a stud or so underfoot. And they
/// do get about.
#[test]
fn big_animals_stay_out_of_walls_as_they_are_drawn() {
    // (Without room for their bodies it was 200 to 370 in 1000.)
    let kinds = [Species::Bear, Species::Lion, Species::Deer, Species::Wolf];
    let runs = kinds
        .iter()
        .flat_map(|k| (1..=3).map(move |seed| (*k, seed)));
    for (species, seed) in runs {
        let mut s = Scene::new(rough(), DVec3::new(0.0, 0.0, 2300.0));
        s.f.rng = Rng::new(seed);
        s.now.day = if species.nocturnal() { 0.0 } else { 0.5 };
        let g = s.put(species, 0, DVec3::new(200.0, 0.0, 200.0), |a| !a.is_empty());
        let (mut all, mut deep, mut worst) = (0, 0, 0.0f64);
        let mut been = std::collections::HashSet::new();
        for _ in 0..30 * 300 {
            s.keep_up(g);
            s.step();
            for a in s.of(g) {
                let d = sunk(&s.f.map, a);
                all += 1;
                deep += (d > 13.0) as usize;
                worst = worst.max(d);
                been.insert((a.at / 200.0).floor().as_ivec3().with_y(0));
            }
        }
        let part = 1000.0 * deep as f64 / all as f64;
        println!(
            "{species:?}: {part:.1}, at worst {worst:.0}, {} places",
            been.len()
        );
        assert!(part < 20.0, "{species:?}: {part:.1}, at worst {worst:.0}");
        assert!(been.len() > 7, "{species:?} got to {} places", been.len());
    }
}

/// Up steps as steep as a roof, along the top and down again, their backs go
/// with the ground, smoothly; and one plate hardly shows.
#[test]
fn they_lean_with_the_slope_they_are_on() {
    // A brick up every two studs, from z = 0 to -400; down from -700.
    let stairs = |z: i64| ((-z).clamp(0, 400) - (-z - 700).clamp(0, 400)).div_euclid(20) * 12;
    for species in [Species::Bear, Species::Deer, Species::Fox, Species::Rabbit] {
        let mut a = one(land(|_, z| (stairs(z), None)), species, DVec3::Z * 60.0);
        let (mut up, mut top, mut down) = (Vec::new(), Vec::new(), Vec::new());
        for tick in 0..30 * 60 {
            let s = &mut a.0;
            let b = &mut s.f.animals[a.1];
            (b.aim, b.pace) = (Some(DVec3::Z * -1300.0), species.traits().walk);
            let was = b.lean;
            b.advance(&s.f.map, 1.0 / 30.0, tick);
            assert!((b.lean - was).abs() < 0.22, "{species:?} jerks");
            match -b.at.z as i64 {
                60..340 => up.push(b.lean),
                450..650 => top.push(b.lean),
                760..1040 => down.push(b.lean),
                1200.. => break,
                _ => {}
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let (up, top, down) = (mean(&up), mean(&top), mean(&down));
        println!("{species:?} leans {up:.2}, {top:.2}, {down:.2}");
        // (12 in 20 is 0.54.)
        assert!((0.4..0.7).contains(&up), "{species:?} {up}");
        assert!(top.abs() < 0.02, "{species:?} {top}");
        assert!((-0.7..-0.4).contains(&down), "{species:?} {down}");
        let mut a = one(
            land(|_, z| ((z < 0) as i64 * 4, None)),
            species,
            DVec3::Z * 60.0,
        );
        for tick in 0..30 * 6 {
            let s = &mut a.0;
            let b = &mut s.f.animals[a.1];
            (b.aim, b.pace) = (Some(DVec3::Z * -900.0), species.traits().walk);
            b.advance(&s.f.map, 1.0 / 30.0, tick);
            assert!(b.lean.abs() < 0.45, "{species:?} {}", b.lean);
        }
    }
}

/// Only one of `species`, at `from`, facing -Z; and which animal it is.
fn one(map: Map, species: Species, from: DVec3) -> (Scene, usize) {
    let mut s = Scene::new(map, DVec3::new(0.0, 0.0, 2300.0));
    let g = s.put(species, 0, from, |a| !a.is_empty());
    let id = s.of(g)[0].id;
    s.f.remove(|a| a.id != id);
    let i = s.f.slots[&id];
    let a = &mut s.f.animals[i];
    (a.at, a.yaw, a.course) = (from, 0.0, 0.0);
    (s, i)
}

/// One bear or lion, sent through `map` from `from` to `to`: how long it
/// took (seconds), and how deep it was in anything.
fn sent(map: Map, species: Species, from: DVec3, to: DVec3) -> Option<(f64, f64)> {
    let (mut s, i) = one(map, species, from);
    let id = s.f.animals[i].id;
    let mut worst = 0.0f64;
    for tick in 0..30 * 60 {
        let a = &mut s.f.animals[i];
        if a.at.distance(to) < 45.0 {
            return Some((tick as f64 / 30.0, worst));
        }
        if a.way.is_empty() && a.stuck > 36 {
            let (m, wide) = (medium(species), body::width(&a.body().unwrap()));
            a.stuck = 0;
            s.f.finder.ask(id, m, wide, a.at, to);
        }
        (a.aim, a.pace) = (Some(to), species.traits().walk);
        if let Some((_, way)) = s.f.finder.step(&s.f.map) {
            s.f.animals[i].way = way;
        }
        let a = &mut s.f.animals[i];
        a.advance(&s.f.map, 1.0 / 30.0, tick);
        worst = worst.max(sunk(&s.f.map, a));
    }
    None
}

/// Narrow is all right, if it's as wide as they are.
#[test]
fn big_animals_go_through_gaps_and_lanes_they_fit() {
    for species in [Species::Bear, Species::Lion] {
        for (name, wall) in [
            // A gap four studs wide in a wall, off to the side; a lane of
            // that width, 200 long; and a dead end to back out of.
            (
                "gap",
                (|x, z| (-10..0).contains(&z) && !(60..100).contains(&x)) as fn(i64, i64) -> bool,
            ),
            ("lane", |x, z| {
                (-200..0).contains(&z) && !(-20..20).contains(&x)
            }),
            ("dead end", |x, z| {
                (20..30).contains(&x.abs()) && (-30..150).contains(&z)
                    || (-40..-30).contains(&z) && x.abs() < 30
            }),
        ] {
            let map = land(|x, z| (if wall(x, z) { 72 } else { 0 }, None));
            let (from, to) = (DVec3::new(0.0, 0.0, 60.0), DVec3::new(0.0, 0.0, -300.0));
            let took = sent(map, species, from, to);
            println!("{species:?}, {name}: {took:?}");
            let (_, worst) = took.unwrap_or_else(|| panic!("{species:?} is stuck: {name}"));
            assert!(
                name == "dead end" || worst < 13.0,
                "{species:?}, {name}: {worst}"
            );
        }
    }
}

/// Crows feed on the ground and look out from trees, posts and roofs; they
/// caw, and are up and away when somebody comes.
#[test]
fn crows_go_between_the_ground_and_the_heights() {
    let mut map = park();
    for (slab, t) in map.tiles.iter_mut() {
        // A lamp post.
        let p = I64Vec3::new(slab.1.x as i64 * 640 + 100, 90, slab.1.y as i64 * 640 + 100);
        t.roofed(slab.1, |x, z| {
            ((x, z) == (p.x, p.z)).then_some((0, 90, true))
        });
        t.lookouts.push(p + I64Vec3::new(5, 0, 5));
    }
    let mut s = Scene::new(map, DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Crow, 0, DVec3::ZERO, |a| a.len() >= 3);
    let (mut low, mut high, mut caws, mut flights) = (0, 0, 0, 0);
    let mut flew = false;
    for _ in 0..30 * 300 {
        s.keep_up(g);
        s.step();
        let a = s.of(g)[0];
        low += (a.mode == Mode::Foot && a.at.y < 5.0) as usize;
        high += (a.mode == Mode::Foot && a.at.y > 60.0) as usize;
        caws += (a.act == Act::Bark) as usize;
        flights += (a.act == Act::Fly && !flew) as usize;
        flew = a.act == Act::Fly;
    }
    assert!(low > 1500 && high > 1500, "{low} {high}");
    assert!(caws > 45, "{caws}");
    assert!((5..60).contains(&flights), "{flights}");
    while s.of(g).iter().any(|a| a.at.y > 5.0 || a.mode != Mode::Foot) {
        s.keep_up(g);
        s.step();
    }
    let at = s.of(g)[0].at;
    s.feet = at + DVec3::X * 200.0;
    s.run(60);
    assert!(s.of(g).iter().all(|a| a.act == Act::Fly || a.at.y > 50.0));
}

/// The sea for x below 0, a beach that rises from it, and a jetty with posts
/// along it, out from (0, 200).
fn coast() -> Map {
    let mut map = land(|x, _| match x {
        ..-60 => (-90, Some(0)),
        -60..0 => (-20, Some(0)),
        _ => ((x / 60 * 4).min(60), None),
    });
    for (slab, t) in map.tiles.iter_mut() {
        t.roofed(slab.1, |x, z| {
            let jetty = (-600..0).contains(&x) && (200..240).contains(&z);
            jetty.then_some((30, 40, false))
        });
        let o = slab.1 * 640;
        for x in (-600..0).step_by(60) {
            let p = I64Vec3::new(x + 5, 40, 205);
            let inside = |v: i64, o: i32| (o as i64..o as i64 + 640).contains(&v);
            if inside(p.x, o.x) && inside(p.z, o.y) {
                t.lookouts.push(p);
            }
        }
    }
    map
}

/// Gulls keep to the shore, and do all that gulls do there; those standing
/// about have their beaks to the wind.
#[test]
fn gulls_live_by_the_sea() {
    use superbrick_common::weather::WIND;
    let mut s = Scene::new(coast(), DVec3::new(600.0, 40.0, 0.0));
    let g = s.put(Species::Gull, 0, DVec3::X * 40.0, |a| a.len() >= 4);
    let mut did: HashMap<&str, usize> = HashMap::new();
    let (mut stood, mut upwind) = (0, 0);
    let wind = DVec3::new(WIND.0, 0.0, WIND.1).normalize();
    for _ in 0..30 * 900 {
        s.step();
        let mood = s.f.groups[&g].mood;
        for a in s.of(g) {
            assert!(a.at.x < 1100.0 && a.at.length() < 4200.0, "{}", a.at);
            let what = match a.mode {
                Mode::Air if a.act == Act::Pounce => "dives",
                Mode::Air => "flies",
                _ if a.perched => "sits up on something",
                _ if a.afloat => "swims",
                _ if a.act == Act::Stamp => "treads for worms",
                _ if a.act == Act::Warn => "squabbles",
                _ => "is on the beach",
            };
            *did.entry(what).or_default() += 1;
            if a.perched {
                assert!(a.at.y > 30.0, "{} on a jetty over water", a.at);
            }
            if mood == Mood::Rest && a.mode == Mode::Foot && a.speed < 1.0 && now_settled(a, s.now)
            {
                stood += 1;
                upwind += (way::ahead(a.yaw).dot(wind) < -0.85) as usize;
            }
        }
    }
    println!("{did:?}, {upwind} of {stood} upwind");
    assert_eq!(did.len(), 7, "{did:?}");
    assert!(did["flies"] > 3000 && did["swims"] > 3000 && did["is on the beach"] > 3000);
    assert!(
        stood > 1000 && upwind * 10 > stood * 8,
        "{upwind} of {stood}"
    );
}

/// It's had time to turn since it landed.
fn now_settled(a: &Animal, now: Now) -> bool {
    a.act != Act::Idle || a.until > now.tick + 60
}

/// Someone running at them has them all in the air at once, screaming; at
/// night they sleep, up on something or by the water.
#[test]
fn gulls_go_up_together_and_sleep_at_night() {
    let mut s = Scene::new(coast(), DVec3::new(700.0, 40.0, 0.0));
    let g = s.put(Species::Gull, 0, DVec3::X * 40.0, |a| a.len() >= 4);
    while !s
        .of(g)
        .iter()
        .all(|a| a.mode == Mode::Foot && a.speed < 1.0)
    {
        s.step();
    }
    let mid = middle(&s.of(g));
    let (mut screams, mut up) = (0, false);
    for k in 0..90 {
        s.feet = mid + DVec3::X * (600.0 - 10.0 * k as f64).max(60.0);
        s.step();
        screams += s.of(g).iter().any(|a| a.act == Act::Flee) as usize;
        up |= s.of(g).iter().all(|a| a.mode == Mode::Air);
    }
    assert!(up && screams > 20, "{screams}");
    s.feet = DVec3::new(1500.0, 40.0, 0.0);
    s.now.day = 0.95;
    s.run(30 * 150);
    let all = s.of(g);
    let asleep = all.iter().filter(|a| a.act == Act::Sleep).count();
    assert!(asleep * 2 > all.len(), "{asleep} of {}", all.len());
    assert!(all.iter().all(|a| a.mode == Mode::Foot));
}

/// Fed, they come after whoever did it, wherever they go; and nobody's
/// theirs for it.
#[test]
fn gulls_follow_whoever_feeds_them() {
    let mut s = Scene::new(coast(), DVec3::new(700.0, 40.0, 0.0));
    let g = s.put(Species::Gull, 0, DVec3::X * 40.0, |a| a.len() >= 4);
    let one = s.of(g)[0];
    let (id, at) = (one.id, one.at);
    s.feet = at + DVec3::X * 150.0;
    s.step();
    let said = s.f.greet(1, id, s.now).unwrap();
    assert!(said.contains("eats out of your hand"), "{said}");
    let mut near = 0;
    for k in 0..30 * 30 {
        s.feet += DVec3::Z * 1.5;
        s.step();
        near += (k > 150 && middle(&s.of(g)).distance(s.feet) < 350.0) as usize;
    }
    assert!(near > 600, "{near}");
    s.run(30 * 40);
    assert!(s.f.groups[&g].treat.is_none());
}

/// Up in a tree they stay up in it, tick by tick.
#[test]
fn birds_dont_fall_out_of_trees() {
    let mut map = meadow();
    for (slab, t) in map.tiles.iter_mut() {
        let p = I64Vec3::new(slab.1.x as i64 * 640 + 100, 90, slab.1.y as i64 * 640 + 100);
        t.roofed(slab.1, |x, z| {
            ((x - p.x).abs() < 40 && (z - p.z).abs() < 40).then_some((50, 90, false))
        });
        t.perches.push(p);
    }
    let mut s = Scene::new(map, DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Songbird, 0, DVec3::ZERO, |_| true);
    let mut sat = 0;
    for _ in 0..30 * 120 {
        s.keep_up(g);
        let was: Vec<_> = s.of(g).iter().map(|a| (a.mode, a.at)).collect();
        s.step();
        for (a, was) in s.of(g).iter().zip(was) {
            if was.0 == Mode::Foot && a.mode == Mode::Foot {
                assert!((a.at.y - was.1.y).abs() < 15.0, "{} from {}", a.at, was.1);
                sat += (a.at.y > 80.0) as usize;
            }
        }
    }
    assert!(sat > 1000, "{sat}");
}

/// Someone running straight at them is let less near than someone running
/// past.
#[test]
fn running_at_them_frightens_more_than_running_past() {
    let flees = |way: DVec3, from: DVec3| {
        let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 2600.0));
        let g = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 3);
        s.run(30);
        let mid = middle(&s.of(g));
        (0..60).any(|k| {
            s.feet = mid + from + way * 300.0 * (k as f64 - 60.0) / 30.0;
            s.step();
            s.f.groups[&g].alarm.is_some()
        })
    };
    assert!(flees(DVec3::NEG_X, DVec3::X * 1150.0));
    assert!(!flees(DVec3::Z, DVec3::X * 1150.0));
}

fn fed_until_tame(s: &mut Scene, species: Species) -> u16 {
    let g = s.put(species, 0, DVec3::ZERO, |a| a.len() == 1 && !a[0].young);
    let id = s.of(g)[0].id;
    let need = species.traits().trusts_after.unwrap();
    for n in 0..need {
        s.feet = s.f.animals[s.f.slots[&id]].at + DVec3::new(150.0, 0.0, 0.0);
        let said = s.f.greet(1, id, s.now).unwrap();
        assert_eq!(said.contains("yours"), n + 1 == need, "{said}");
        // Not all at once.
        assert!(n + 1 == need || s.f.greet(1, id, s.now).unwrap().contains("still eating"));
        s.run(100);
    }
    id
}

#[test]
fn a_fox_fed_often_enough_is_a_pet_follows_and_stays() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 300.0));
    let id = fed_until_tame(&mut s, Species::Fox);
    // It comes along, behind.
    for _ in 0..300 {
        s.feet.x += 140.0 / 30.0;
        s.step();
    }
    s.run(60);
    let at = |s: &Scene| s.f.animals[s.f.slots[&id]].at;
    assert!(at(&s).distance(s.feet) < 200.0, "{} {}", at(&s), s.feet);
    // Told to, it waits.
    s.f.greet(1, id, s.now);
    s.run(30);
    let there = at(&s);
    for _ in 0..300 {
        s.feet.x -= 140.0 / 30.0;
        s.step();
    }
    assert!(at(&s).distance(there) < 5.0);
    // And it's nobody else's.
    let w = Fauna::watcher(2, [9; 16], there, 0.0);
    s.f.see(w, 0.1, s.now.tick);
    assert!(s.f.greet(2, id, s.now).unwrap().contains("somebody else"));
}

#[test]
fn pets_are_saved_and_come_back() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 300.0));
    let id = fed_until_tame(&mut s, Species::Cat);
    s.f.pet_command(1, &["name", "Tom"]);
    let data = s.f.to_save().expect("something to save");
    s.f.has_saved(data.clone());
    assert_eq!(s.f.to_save(), None, "nothing new");
    let _ = id;
    // Another day; its owner's back, and others have come.
    let mut f = Fauna::new(5, Some(data));
    (f.on, f.wild, f.map) = (true, false, meadow());
    let mut now = s.now;
    for _ in 0..40 {
        now.tick += 1;
        f.see(Fauna::watcher(3, [1; 16], s.feet, 0.0), 0.03, now.tick);
        f.tick(now);
    }
    assert!(f.animals.is_empty(), "it follows its owner, who isn't here");
    for _ in 0..40 {
        now.tick += 1;
        f.see(Fauna::watcher(4, ME, s.feet, 0.0), 0.03, now.tick);
        f.tick(now);
    }
    assert_eq!(f.animals.len(), 1);
    let pet = f.animals[0].pet.as_ref().unwrap();
    assert_eq!((pet.owner, pet.name.as_deref()), (ME, Some("Tom")));
    assert_eq!(f.animals[0].species, Species::Cat);
    // What isn't a list of pets is no harm.
    assert!(
        Fauna::new(5, Some(b"SBA1nonsense".to_vec()))
            .away
            .is_empty()
    );
}

#[test]
fn everyone_is_told_of_the_same_animals() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1500.0));
    s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 3);
    let eyes = [
        DVec3::new(0.0, 50.0, 1500.0),
        DVec3::new(-900.0, 50.0, 700.0),
    ];
    let mut known: [HashMap<u16, DVec3>; 2] = Default::default();
    let mut bytes = 0;
    for t in 0..900 {
        s.step();
        if t % 3 != 0 {
            continue;
        }
        for (k, eye) in eyes.iter().enumerate() {
            let msg = s.f.tell(k as u32 + 1, [k as u8; 16], *eye, s.now.tick);
            let Some(msg) = msg else { continue };
            bytes += superbrick_common::protocol::to_wire(&msg).len();
            let ServerMsg::Animals {
                from,
                here,
                gone,
                moves,
            } = msg
            else {
                unreachable!()
            };
            for i in &here {
                known[k].entry(i.id).or_insert(DVec3::NAN);
            }
            for m in moves {
                *known[k].get_mut(&m.id).expect("told of first") = m.place(from.into());
            }
            for g in gone {
                known[k].remove(&g);
            }
        }
    }
    assert_eq!(known[0].len(), s.f.animals.len());
    for a in &s.f.animals {
        for k in &known {
            assert!(k[&a.id].distance(a.at) < 30.0, "{} {}", k[&a.id], a.at);
        }
    }
    // Half a minute of a herd, to two players.
    assert!(bytes < 40_000, "{bytes}");
    // Gone from the world, they're gone for both.
    s.f.remove(|_| true);
    for (k, eye) in eyes.iter().enumerate() {
        let told = s.f.tell(k as u32 + 1, [k as u8; 16], *eye, 3);
        let Some(ServerMsg::Animals { gone, .. }) = told else {
            panic!()
        };
        assert_eq!(gone.len(), known[k].len());
    }
}

/// However many players there are and however long it goes on, there are
/// only so many animals; and once nobody's there, none.
#[test]
fn there_are_never_too_many() {
    let mut map = lake();
    for t in map.tiles.values_mut() {
        t.base = superbrick_common::worldgen::SEA_LEVEL + 20;
    }
    // Trees and flowers all over.
    for (s, t) in map.tiles.iter_mut() {
        for k in 0..4 {
            let p = I64Vec3::new(
                s.1.x as i64 * 640 + 150 * k,
                t.base,
                s.1.y as i64 * 640 + 300,
            );
            t.trunks.push((p, 60));
            t.flowers.extend([p + I64Vec3::X * 30, p + I64Vec3::Z * 40]);
            t.perches.push(p + I64Vec3::Y * 90);
        }
    }
    let mut f = Fauna::new(5, None);
    (f.on, f.map) = (true, map);
    let mut now = Now {
        tick: 0,
        seed: 5,
        day: NOON,
    };
    let at = |k: u32| {
        DVec3::new(
            [-2900.0, 0.0, 2900.0][k as usize % 3],
            -140.0,
            [-2900.0, 0.0, 2900.0][k as usize / 3],
        )
    };
    let mut most = 0;
    for _ in 0..30 * 90 {
        now.tick += 1;
        for k in 0..9 {
            f.see(Fauna::watcher(k, [k as u8; 16], at(k), 0.0), 0.03, now.tick);
        }
        f.tick(now);
        most = most.max(f.animals.len());
        assert!(f.animals.len() <= TOTAL);
        if now.tick.is_multiple_of(50) {
            for k in 0..9 {
                // Those nearer them than anyone else. (Some wander over from
                // the next.)
                let theirs = |a: &&Animal| {
                    let off = |k| a.at.distance_squared(at(k));
                    (0..9).all(|o| off(k) <= off(o))
                };
                let n = f.animals.iter().filter(theirs).count();
                assert!(n <= PER_PLAYER + 10, "{n}");
            }
        }
    }
    assert!(most > 60, "{most}");
    // Not even if someone wants them all.
    for k in 0..2000 {
        let p = at(k % 9) + DVec3::new((k % 40) as f64 * 9.0, 0.0, 700.0);
        f.settle(now, Species::Wolf, 0, p);
    }
    let n = f.animals.len();
    assert!((TOTAL / 2 - 12..=TOTAL).contains(&n), "{n}");
    for k in 0..9 {
        let near = f.animals.iter().filter(|a| a.at.distance(at(k)) < 1500.0);
        assert!(near.count() <= PER_PLAYER);
    }
    // Everyone goes elsewhere.
    f.keep_clients(|_| false);
    f.tick(now);
    assert!(f.animals.is_empty() && f.groups.is_empty());
}

/// The whole way, as players do it: feeding over the wire, and the world
/// closed and opened again.
#[test]
fn a_tamed_cat_is_there_when_the_world_is_opened_again() {
    use superbrick_common::protocol::{ClientEnd, ClientMsg};
    use superbrick_common::region::{FsBackend, RegionStore};
    use superbrick_common::worldgen::GEN_VERSION;

    let dir = std::env::temp_dir().join(format!("superbrick-pets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let eye = DVec3::new(0.0, EYE, 0.0);
    let open = |dir: &std::path::Path| {
        let saves = Box::new(RegionStore::new(FsBackend::new(dir).unwrap()));
        let mut server = crate::Server::new(5, Some(saves));
        (server.fauna.on, server.fauna.wild, server.fauna.map) = (true, false, meadow());
        let end = server.connect();
        let gen_version = GEN_VERSION;
        end.send(ClientMsg::Hello {
            gen_version,
            player: ME,
        })
        .unwrap();
        end.send(ClientMsg::Position(eye)).unwrap();
        (server, end)
    };
    let yours = |end: &ClientEnd| {
        std::iter::from_fn(|| end.try_recv().ok().flatten())
            .filter_map(|m| match m {
                ServerMsg::Animals { here, .. } => Some(here),
                _ => None,
            })
            .flatten()
            .filter(|i| i.bond == Bond::Yours)
            .last()
    };
    let (mut server, end) = open(&dir);
    for _ in 0..6 {
        server.tick();
    }
    let now = server.fauna_now();
    let p = DVec3::new(0.0, 0.0, -200.0);
    server.fauna.settle(now, Species::Cat, 1, p).unwrap();
    let animal = server.fauna.animals[0].id;
    for _ in 0..Species::Cat.traits().trusts_after.unwrap() {
        end.send(ClientMsg::Greet { animal }).unwrap();
        for _ in 0..100 {
            server.tick();
        }
    }
    assert_eq!(yours(&end).unwrap().id, animal);
    end.send(ClientMsg::Chat("/pet name Tiger".into())).unwrap();
    server.tick();
    drop((server, end));
    let (mut server, end) = open(&dir);
    for _ in 0..30 {
        server.tick();
    }
    let cat = yours(&end).expect("it's back");
    assert_eq!((cat.species, cat.variant), (Species::Cat, 1));
    assert_eq!(cat.name.as_deref(), Some("Tiger"));
    drop((server, end));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The whole way to the client: who walks is told of the blow, who flies
/// isn't.
#[test]
fn a_blow_reaches_the_client_of_someone_walking_only() {
    use superbrick_common::protocol::{ClientMsg, Hotbar, Kept};
    use superbrick_common::worldgen::GEN_VERSION;

    let shoved = |walking: bool| {
        let mut server = crate::Server::new(5, None);
        (server.fauna.on, server.fauna.wild, server.fauna.map) = (true, false, meadow());
        let kept = Kept {
            pitch: 0.0,
            walking,
            speed: 30.0,
            hotbar: Hotbar {
                pages: Vec::new(),
                page: 0,
                selected: 0,
                empty: true,
                orient: 0,
            },
        };
        server.kept.insert(ME, kept);
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: ME,
        })
        .unwrap();
        let eye = DVec3::new(0.0, EYE, 0.0);
        end.send(ClientMsg::Position(eye)).unwrap();
        for _ in 0..6 {
            server.tick();
        }
        let now = server.fauna_now();
        let p = DVec3::new(0.0, 0.0, -300.0);
        while server.fauna.animals.len() != 1 {
            server.fauna.remove(|_| true);
            server.fauna.settle(now, Species::Bear, 2, p).unwrap();
        }
        (0..30 * 15).any(|_| {
            server.tick();
            std::iter::from_fn(|| end.try_recv().ok().flatten())
                .any(|m| matches!(m, ServerMsg::Shove(v) if v[2] > 200.0 && v[1] > 50.0))
        })
    };
    assert!(shoved(true));
    assert!(!shoved(false));
}

/// What a tick costs with animals about, on real land, and which come
/// where. `cargo test --release -p superbrick-server -- --ignored
/// --nocapture what_animals_cost`
#[test]
#[ignore = "a measurement"]
fn what_animals_cost() {
    use std::time::{Duration, Instant};

    use superbrick_common::protocol::ClientMsg;
    use superbrick_common::worldgen::Biome;
    use superbrick_common::worldgen::GEN_VERSION;

    let seed = 55;
    let mut spots: Vec<(String, f64, f64)> = Biome::ALL
        .iter()
        .filter_map(|b| {
            let (x, z) = biome::nearest(seed, 0.0, 0.0, *b)?;
            Some((format!("{b:?}"), x, z))
        })
        .collect();
    spots.truncate(16);
    for on in [false, true] {
        let mut server = crate::Server::new(seed, None);
        server.work_ahead();
        server.fauna.on = on;
        server.set_day(0.45);
        let mut ends = Vec::new();
        for (k, (_, x, z)) in spots.iter().enumerate() {
            let y = server.wg.surface_height(*x as i64, *z as i64) as f64 + 50.0;
            let end = server.connect();
            let player = [k as u8 + 1; 16];
            end.send(ClientMsg::Hello {
                gen_version: GEN_VERSION,
                player,
            })
            .unwrap();
            end.send(ClientMsg::Position(DVec3::new(*x, y, *z)))
                .unwrap();
            ends.push(end);
        }
        let mut bytes = 0;
        let mut drain = |ends: &[superbrick_common::protocol::ClientEnd]| {
            for e in ends {
                while let Ok(Some(m)) = e.try_recv() {
                    if matches!(m, ServerMsg::Animals { .. }) {
                        bytes += superbrick_common::protocol::to_wire(&m).len();
                    }
                }
            }
            std::mem::take(&mut bytes)
        };
        // Land and animals come first.
        let t = Instant::now();
        while on && server.fauna.map.tiles.len() < 81 * spots.len() && t.elapsed().as_secs() < 90 {
            server.tick();
            drain(&ends);
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("the map took {:.1} s", t.elapsed().as_secs_f64());
        for _ in 0..30 * 60 {
            server.tick();
            drain(&ends);
            std::thread::sleep(Duration::from_millis(3));
        }
        // As many as there may be.
        let now = server.fauna_now();
        for k in 0..if on { 20_000 } else { 0 } {
            let (_, x, z) = &spots[k % spots.len()];
            let mut rng = Rng::new(k as u64);
            let p = DVec3::new(*x, 0.0, *z) + rng.way() * rng.range(500.0, 3000.0);
            let species = Species::ALL[k / spots.len() % Species::ALL.len()];
            if let Some(s) = server.fauna.map.at(p)
                && medium(species).holds(&s)
            {
                (server.fauna).settle(now, species, 0, p.with_y(s.ground));
            }
        }
        let mut took: Vec<Duration> = (0..30 * 60)
            .map(|_| {
                let t = Instant::now();
                server.tick();
                t.elapsed()
            })
            .collect();
        let sent = drain(&ends);
        // Their own share of it.
        let t = Instant::now();
        for _ in 0..3000 {
            server.ticks += 1;
            server.animals();
        }
        let own = t.elapsed().as_secs_f64() / 3.0;
        println!("animals {on}: {own:.4} ms a tick by themselves");
        let all: Duration = took.iter().sum();
        took.sort();
        println!(
            "animals {on}: {} of them, {} groups, {} players; a tick {:.3} ms, middle {:.3}, 99% {:.3}, worst {:.3}; {:.2} kB/s a player",
            server.fauna.animals.len(),
            server.fauna.groups.len(),
            ends.len(),
            all.as_secs_f64() * 1000.0 / took.len() as f64,
            took[took.len() / 2].as_secs_f64() * 1000.0,
            took[took.len() * 99 / 100].as_secs_f64() * 1000.0,
            took[took.len() - 1].as_secs_f64() * 1000.0,
            sent as f64 / 60.0 / 1000.0 / ends.len() as f64,
        );
        println!(
            "  the map: {} tiles, {} on their way, of {} watchers",
            server.fauna.map.tiles.len(),
            server.fauna.asking.len(),
            server.fauna.watchers.len()
        );
        for (name, x, z) in spots.iter().filter(|_| on) {
            let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
            for a in &server.fauna.animals {
                if (a.at - DVec3::new(*x, a.at.y, *z)).length() < GONE {
                    *kinds
                        .entry(a.species.called(a.variant, a.young))
                        .or_default() += 1;
                }
            }
            println!("  {name}: {kinds:?}");
        }
    }
}

/// How many gulls there are at a harbour and elsewhere, a day and a night
/// after somebody's come: `cargo test --release -p superbrick-server --lib
/// -- --ignored --nocapture where_gulls`
#[test]
#[ignore = "a measurement"]
fn where_gulls_live() {
    use superbrick_common::protocol::ClientMsg;
    use superbrick_common::worldgen::GEN_VERSION;

    let seed = 55;
    let mut spots = vec![("harbour".to_string(), 83498.0, 227713.0)];
    for b in [
        Biome::Forest,
        Biome::Meadow,
        Biome::Snowy,
        Biome::Arctic,
        Biome::Desert,
    ] {
        let (x, z) = biome::nearest(seed, 0.0, 0.0, b).unwrap();
        spots.push((format!("{b:?}"), x, z));
    }
    for (name, x, z) in spots {
        let mut out = Vec::new();
        for (day, player) in [(0.45, 1), (0.45, 2), (0.45, 3), (0.95, 4)] {
            let mut server = crate::Server::new(seed, None);
            server.work_ahead();
            server.fauna.on = true;
            server.fauna.rng = Rng::new(player as u64);
            let y = server.wg.surface_height(x as i64, z as i64) as f64 + 50.0;
            let end = server.connect();
            let gen_version = GEN_VERSION;
            let player = [player; 16];
            end.send(ClientMsg::Hello {
                gen_version,
                player,
            })
            .unwrap();
            end.send(ClientMsg::Position(DVec3::new(x, y, z))).unwrap();
            let (mut n, mut near) = (0, 0);
            while n < 30 * 150 {
                server.set_day(day);
                server.tick();
                while let Ok(Some(_)) = end.try_recv() {}
                // (The land first.)
                n += (server.fauna.map.tiles.len() >= 81) as usize;
                let by = |a: &&Animal| a.at.distance(DVec3::new(x, y, z)) < 900.0;
                let gulls = server
                    .fauna
                    .animals
                    .iter()
                    .filter(|a| a.species == Species::Gull);
                near += gulls.filter(by).count() * (n > 30 * 30) as usize;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let gulls: Vec<_> = (server.fauna.animals.iter())
                .filter(|a| a.species == Species::Gull)
                .collect();
            let up = gulls.iter().filter(|a| a.perched).count();
            let of = server.fauna.animals.len();
            let near = near as f64 / (30.0 * 120.0);
            out.push(format!(
                "{} of {of}, {up} perched, {near:.1} near",
                gulls.len()
            ));
        }
        println!("{name}: {}", out.join("; "));
    }
}

/// They let someone crouched nearer than someone walking up to them, and
/// someone crawling nearer still; crouching doesn't hide a run.
#[test]
fn the_lower_one_goes_the_nearer_they_let_one() {
    use superbrick_common::protocol::Posture;
    let near = |posture, speed| {
        let mut w = Fauna::watcher(1, ME, DVec3::ZERO, 0.0);
        (w.posture, w.speed) = (posture, speed);
        mind::manner(&w, DVec3::X * 200.0)
    };
    let walking = near(Posture::Standing, 140.0);
    let crouched = near(Posture::Crouched, 63.0);
    let crawling = near(Posture::Prone, 35.0);
    assert!(crawling < crouched && crouched < 0.5 * walking);
    assert!(near(Posture::Crouched, 300.0) > crouched);
}
