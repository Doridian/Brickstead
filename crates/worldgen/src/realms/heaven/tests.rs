use std::collections::{HashMap, HashSet, VecDeque};

use superbrick_common::connect::unsupported;
use superbrick_common::world::{Brick, World};

use super::super::tests::wg;
use super::*;

/// The islands with cities nearest to the origin.
fn some(seed: u64, n: usize) -> Vec<Island> {
    let isles = Isles::near(seed, (-150_000, 150_000), (-150_000, 150_000));
    let mut all = isles.0;
    all.retain(|i| i.kind == Isle::City);
    all.sort_by(|a, b| a.c.length_squared().total_cmp(&b.c.length_squared()));
    all.truncate(n);
    assert_eq!(all.len(), n);
    all
}

/// The sections round (x, z) of it, `r` (units) each way.
fn build(at: DVec2, r: f64, y: i64) -> World {
    let (reg, wg) = wg();
    let mut world = World::new();
    let of = |v: f64| (v as i64).div_euclid(SIZE);
    for x in of(at.x - r)..=of(at.x + r) {
        for z in of(at.y - r)..=of(at.y + r) {
            for y in (y - 200).div_euclid(SIZE)..=(y + TALL).div_euclid(SIZE) {
                let pos = SectionPos(I64Vec3::new(x, y, z).as_ivec3());
                world.insert_section(pos, wg.generate(&reg, pos));
            }
        }
    }
    world
}

#[test]
fn the_nearest_city_is_found() {
    let i = &some(55, 1)[0];
    let at = nearest_city(55, 100.0, -300.0).expect("one");
    assert_eq!(DVec2::new(at.0, at.1), i.c);
}

/// Every building of a city holds, and every bridge.
#[test]
fn heavenly_cities_stand() {
    let (reg, _) = wg();
    let i = &some(55, 1)[0];
    let city = City::of(i).unwrap();
    let mut seen = HashSet::new();
    for w in &city.works {
        if !seen.insert(w.what) {
            continue;
        }
        let at = city.c + w.at;
        let r = w.what.reach();
        let world = build(at, r + 40.0, city.y);
        let mut built = Vec::new();
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let p = pos.origin() + b.pos.get().as_i64vec3();
                let off = DVec2::new(p.x as f64, p.z as f64) - at;
                if off.length() < r && !b.flags.contains(BrickFlags::NATURAL) {
                    built.push(Brick {
                        kind: b.kind,
                        pos: p,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        assert!(built.len() > 50, "{:?}: {} bricks", w.what, built.len());
        let falling = unsupported(&reg, &world, &built);
        let some: Vec<_> = falling
            .iter()
            .take(6)
            .map(|g| {
                let b = &g[0];
                let p = b.pos.as_dvec3() - DVec3::new(at.x, w.y as f64, at.y);
                (g.len(), p, b.kind.colour)
            })
            .collect();
        assert!(
            falling.is_empty(),
            "{:?}: {} loose, {some:?}",
            w.what,
            falling.len()
        );
    }
}

/// A column is the same whichever area it's asked for in: with only what's
/// near, or with everything.
#[test]
fn a_column_is_the_same_from_any_area() {
    let i = &some(55, 1)[0];
    let isles = Isles(vec![*i]);
    let (cx, cz) = (i.c.x as i64, i.c.y as i64);
    let wide = isles.cities((cx - 3000, cx + 3000), (cz - 3000, cz + 3000));
    let (mut a, mut b) = (Stack::default(), Stack::default());
    for k in 0..400i64 {
        let (sx, sz) = (
            (cx + k * 977 % 5000 - 2500) / SIZE,
            (cz + k * 613 % 5000 - 2500) / SIZE,
        );
        let (x, z) = (sx * SIZE, sz * SIZE);
        let near = isles.cities((x, x + SIZE), (z, z + SIZE));
        for (dx, dz) in [(5, 5), (635, 5), (315, 325), (635, 635), (5, 635)] {
            wide.at(x + dx, z + dz, &mut a);
            near.at(x + dx, z + dz, &mut b);
            a.runs.sort_by_key(|r| r.0);
            b.runs.sort_by_key(|r| r.0);
            assert_eq!(a.runs, b.runs, "{x} {z}");
        }
    }
}

/// Somebody on foot, who takes one brick at a step: where they can stand in
/// a column, two studs wide as they are.
struct Walk {
    built: Built,
    columns: HashMap<(i64, i64), Vec<(i64, i64)>>,
}

const TALL_AS: i64 = 56;

impl Walk {
    /// What's solid at a stud, from below.
    fn solid(&mut self, x: i64, z: i64) -> &[(i64, i64)] {
        self.columns.entry((x, z)).or_insert_with(|| {
            let mut s = Stack::default();
            self.built
                .far(x * STUD + STUD / 2, z * STUD + STUD / 2, &mut s);
            let mut runs: Vec<_> = (s.runs.iter())
                .filter(|r| matches!(r.2, Stuff::Brick(_) | Stuff::Ground(_)))
                .map(|r| (r.0, r.1))
                .collect();
            runs.sort();
            runs.dedup_by(|b, a| {
                let on = b.0 <= a.1;
                if on {
                    a.1 = a.1.max(b.1);
                }
                on
            });
            runs
        })
    }

    /// How high they stand on (x, z) and the studs beside it, coming from
    /// `y`; none if they can't.
    fn step(&mut self, (x, z): (i64, i64), y: i64) -> Option<i64> {
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|d| (x + d.0, z + d.1));
        let mut floor = i64::MIN;
        for (x, z) in four {
            let under = self.solid(x, z).iter().filter(|r| r.0 < y + COURSE);
            floor = floor.max(under.map(|r| r.1).max()?);
        }
        if floor > y + COURSE || floor < y - 2 * COURSE {
            return None;
        }
        let free = four.into_iter().all(|(x, z)| {
            let mut runs = self.solid(x, z).iter();
            !runs.any(|r| r.1 > floor && r.0 < floor + TALL_AS)
        });
        free.then_some(floor)
    }
}

/// From the foot of a way up one gets on foot, without a jump, into every
/// building, up every tower and home, and along the skywalk.
#[test]
fn one_can_walk_everywhere_in_a_city() {
    for i in some(55, 2) {
        let city = City::of(&i).unwrap();
        let built = Isles(vec![i]).cities(
            ((i.c.x - 3000.0) as i64, (i.c.x + 3000.0) as i64),
            ((i.c.y - 3000.0) as i64, (i.c.y + 3000.0) as i64),
        );
        eprintln!(
            "city {} {} r {} {:?}",
            city.c,
            city.y,
            city.r,
            city.works
                .iter()
                .map(|w| (w.what, w.at.as_i64vec2(), w.y - city.y, w.tall))
                .collect::<Vec<_>>()
        );
        let mut walk = Walk {
            built,
            columns: HashMap::new(),
        };
        let stud = |v: DVec2| {
            let p = ((city.c + v) / STUD as f64).floor();
            (p.x as i64, p.y as i64)
        };
        let start = stud(DVec2::new(0.93 * city.r, 0.0));
        let mut seen: HashSet<((i64, i64), i64)> = HashSet::new();
        let mut next = VecDeque::from([(start, city.y)]);
        while let Some((at, y)) = next.pop_front() {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let to = (at.0 + dx, at.1 + dz);
                let far = (DVec2::new(to.0 as f64, to.1 as f64) * STUD as f64).distance(city.c);
                if far > city.r - 20.0 {
                    continue;
                }
                if let Some(up) = walk.step(to, y)
                    && seen.insert((to, up))
                {
                    next.push_back((to, up));
                }
            }
        }
        // By building: somewhere this far from its middle, and this high.
        let been = |w: &Work, r: (f64, f64), up: i64| {
            seen.iter().any(|&((x, z), y)| {
                let p = DVec2::new(x as f64, z as f64) * STUD as f64 - city.c;
                (r.0..r.1).contains(&p.distance(w.at)) && (y - w.y - up).abs() <= 2 * PLATE
            })
        };
        let mut missed = Vec::new();
        for (k, w) in city.works.iter().enumerate() {
            let spots: Vec<((f64, f64), i64)> = match w.what {
                What::Hall => vec![((70.0, 130.0), 16), ((150.0, 200.0), 124)],
                What::Tower => vec![
                    ((20.0, 76.0), 0),
                    ((20.0, 76.0), SKYWALK),
                    ((100.0, 135.0), w.tall),
                    // Out on the skywalk.
                    ((200.0, 300.0), SKYWALK),
                ],
                What::Home => {
                    let floors = w.tall / (7 * COURSE);
                    let floors = 0..=floors;
                    floors.map(|k| ((10.0, 90.0), k * 7 * COURSE)).collect()
                }
                What::Baths => vec![((125.0, 135.0), 28), ((60.0, 100.0), 4)],
                What::Library => vec![((20.0, 32.0), 8), ((100.0, 120.0), 8)],
                What::Theatre => vec![((0.0, 50.0), 12), ((150.0, 180.0), 60)],
                What::Glasshouse => vec![((50.0, 80.0), 0)],
                What::Pavilion => vec![((10.0, 24.0), 8)],
                What::Sail => vec![((60.0, 160.0), 0)],
            };
            for (r, up) in spots {
                if !been(w, r, up) {
                    missed.push((k, w.what, up));
                }
            }
        }
        assert!(
            missed.is_empty(),
            "{} spots, never at {missed:?}",
            seen.len()
        );
    }
}

/// Its water has banks all along, but where it falls.
#[test]
fn a_citys_water_keeps_to_its_beds() {
    for i in some(55, 3) {
        let isles = Isles(vec![i]);
        let (cx, cz) = (i.c.x as i64, i.c.y as i64);
        let built = isles.cities((cx - 4000, cx + 4000), (cz - 4000, cz + 4000));
        let mut stack = Stack::default();
        // What's there of water, and of anything else.
        let mut runs = |x: i64, z: i64| {
            built.at(x, z, &mut stack);
            let of = |water: bool| {
                let runs = stack.runs.iter();
                let runs = runs.filter(move |r| (r.2 == Stuff::Water) == water);
                runs.filter(|r| r.2 != Stuff::Air)
                    .map(|r| (r.0, r.1))
                    .collect::<Vec<_>>()
            };
            (of(true), of(false))
        };
        let mut seen = 0;
        for j in -330..330i64 {
            for k in -330..330i64 {
                let (x, z) = (cx + j * STUD + 5, cz + k * STUD + 5);
                for (lo, hi) in runs(x, z).0 {
                    if hi - lo > DEEP {
                        continue;
                    }
                    seen += 1;
                    for (dx, dz) in [(STUD, 0), (-STUD, 0), (0, STUD), (0, -STUD)] {
                        let (water, solid) = runs(x + dx, z + dz);
                        let ground = isles.at(x + dx, z + dz);
                        let mut held = water.into_iter().chain(solid);
                        let held = held.any(|r| r.0 < hi && r.1 >= hi)
                            || ground.iter().any(|s| s.bottom < lo && s.top >= hi);
                        assert!(
                            held,
                            "at {}, {}: {lo} to {hi}, {ground:?}",
                            x + dx - cx,
                            z + dz - cz
                        );
                    }
                }
            }
        }
        assert!(seen > 3000, "{seen}");
    }
}

/// What a city's sections cost to make, by those of the great islands
/// (`--ignored --nocapture`, release).
#[test]
#[ignore = "a measurement"]
fn what_a_city_costs() {
    let (reg, wg) = wg();
    let isles = Isles::near(55, (-60_000, 60_000), (-60_000, 60_000)).0;
    for city in [true, false] {
        let of = |i: &&Island| {
            if city {
                i.kind == Isle::City
            } else {
                i.great.is_some()
            }
        };
        let mut took = Vec::new();
        let mut bricks = 0;
        for i in isles.iter().filter(of).take(4) {
            let r = i.r as i64 + SIZE;
            let (x, z, y) = (i.c.x as i64, i.c.y as i64, i.y as i64);
            for x in (x - r).div_euclid(SIZE)..=(x + r).div_euclid(SIZE) {
                for z in (z - r).div_euclid(SIZE)..=(z + r).div_euclid(SIZE) {
                    for y in (y - 1500).div_euclid(SIZE)..=(y + TALL).div_euclid(SIZE) {
                        let pos = SectionPos(I64Vec3::new(x, y, z).as_ivec3());
                        let t = std::time::Instant::now();
                        let n = wg.generate(&reg, pos).len();
                        if n > 0 {
                            took.push(t.elapsed().as_secs_f64() * 1000.0);
                            bricks += n;
                        }
                    }
                }
            }
        }
        took.sort_by(f64::total_cmp);
        let n = took.len();
        println!(
            "city {city}: {n} sections with anything in them, {} bricks each, {:.2} ms each, middle {:.2}, 99% {:.2}, worst {:.2}",
            bricks / n,
            took.iter().sum::<f64>() / n as f64,
            took[n / 2],
            took[n * 99 / 100],
            took[n - 1]
        );
    }
}
