use glam::I64Vec3;

use super::way::tests::land;
use super::*;
use brickstead_common::fauna::{Known, News};
use brickstead_common::protocol::ServerMsg;

mod beasts;
mod birds;
mod bodies;
mod measures;
mod people;
mod skyborn;

pub(super) const NOON: f64 = 0.5;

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

pub(super) const ME: PlayerId = [7; 16];

impl Scene {
    fn new(map: Map, feet: DVec3) -> Self {
        let mut f = Fauna::new(5, None);
        (f.on, f.wild, f.map) = (true, false, map);
        let now = Now {
            tick: 0,
            seed: 5,
            day: NOON,
            year: Default::default(),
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
                // (And whoever's with them.)
                let with = self.f.groups.get(&g).and_then(|g| g.with);
                with.and_then(|id| self.f.bands.with.remove(&id));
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
fn everyone_is_told_of_the_same_animals() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 1500.0));
    s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 3);
    let eyes = [
        DVec3::new(0.0, 50.0, 1500.0),
        DVec3::new(-900.0, 50.0, 700.0),
    ];
    let mut known: [HashMap<u16, DVec3>; 2] = Default::default();
    let mut told: [Known; 2] = Default::default();
    let mut bytes = 0;
    for t in 0..900 {
        s.step();
        if t % 3 != 0 {
            continue;
        }
        for (k, eye) in eyes.iter().enumerate() {
            let msg = s.f.tell(k as u32 + 1, [k as u8; 16], *eye, s.now.tick);
            let Some(msg) = msg else { continue };
            bytes += brickstead_common::protocol::to_wire(&msg).len();
            let ServerMsg::Animals(news) = msg else {
                unreachable!()
            };
            let (moves, sense) = told[k].read(&news);
            assert!(sense);
            for i in &news.here {
                known[k].entry(i.id).or_insert(DVec3::NAN);
            }
            for (id, to) in moves {
                *known[k].get_mut(&id).expect("told of first") = to.at();
            }
            for g in news.gone {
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
    assert!(bytes < 16_000, "{bytes}");
    // Gone from the world, they're gone for both.
    s.f.remove(|_| true);
    for (k, eye) in eyes.iter().enumerate() {
        let told = s.f.tell(k as u32 + 1, [k as u8; 16], *eye, 3);
        let Some(ServerMsg::Animals(News { gone, .. })) = told else {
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
        t.base = brickstead_worldgen::SEA_LEVEL + 20;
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
        year: Default::default(),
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
