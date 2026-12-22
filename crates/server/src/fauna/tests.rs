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
        let mut s = Self { f, now, feet };
        s.run(1);
        s
    }

    fn step(&mut self) {
        self.now.tick += 1;
        let w = Fauna::watcher(1, ME, self.feet, 0.0);
        self.f.see(w, 1.0 / 30.0, self.now.tick);
        self.f.tick(self.now);
        assert!(self.f.finder.taken <= way::NODES);
    }

    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.step();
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
    for _ in 0..30 * 5 {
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
            // They never come at anyone.
            assert!(a.at.distance(s.feet) > 60.0);
        }
    }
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
    s.run(150);
    let all = s.of(g);
    assert!(
        all[0].at.distance(s.feet) > 380.0,
        "{}",
        all[0].at.distance(s.feet)
    );
    assert!(spread(&all) < 200.0, "{}", spread(&all));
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
            crowded += (0..all.len()).any(close) as usize;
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
                // (Those round one player wander over to the next.)
                assert!(f.round_player(at(k)) <= PER_PLAYER + 24);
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
