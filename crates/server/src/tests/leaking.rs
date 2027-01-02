//! Whether water stays in the slides of the pools, as the land has them.

use std::collections::BTreeMap;

use brickstead_common::slide::{self, BOWL, FUNNEL_MID, LONG, MID, Placed, Slide};
use brickstead_common::water::Q;
use brickstead_worldgen::realms::rooms::{self, Kind};

use super::*;

const SIZE: i64 = SECTION_SIZE as i64;

/// The springs of the slides of a seed's pools, in `n` × `n` blocks: the
/// middle of each four.
fn tops(seed: u64, n: i32) -> Vec<DVec3> {
    let server = Server::new(seed, None);
    let depth = (1..)
        .find(|&d| rooms::kind(seed, d) == Kind::Pools)
        .unwrap();
    let y = rooms::TOP / SIZE - depth;
    let spring = server.reg.by_name("spring").unwrap();
    let mut all = Vec::new();
    for (x, z) in (0..n).flat_map(|x| (0..n).map(move |z| (x, z))) {
        let pos = SectionPos(IVec3::new(x, y as i32, z));
        let built = server.wg.built(&server.reg, pos);
        let mut springs: Vec<DVec3> = (built.iter())
            .filter(|(_, b)| b.kind.shape == spring)
            .map(|(_, b)| (pos.origin() + b.pos.get().as_i64vec3()).as_dvec3())
            .collect();
        // (Side by side there are more, each with its own.)
        while let Some(&one) = springs.iter().min_by_key(|s| (s.x + s.z) as i64) {
            let (four, rest) = springs.iter().partition(|s| s.distance(one) < 35.0);
            let four: Vec<DVec3> = four;
            all.push(four.iter().sum::<DVec3>() / four.len() as f64 + DVec3::new(5.0, 0.0, 5.0));
            springs = rest;
        }
    }
    all
}

/// The pieces of the slide whose springs are at `top`, from there down.
fn pieces(server: &Server, top: DVec3) -> Vec<Placed> {
    let round = WorldBox {
        min: top.as_i64vec3() - 40,
        max: top.as_i64vec3() + 40,
    };
    let mut first = None;
    server.world.query(&server.reg, round, |_, b| {
        let p = Placed::of(&server.reg, &b).filter(|p| p.slide == Slide::Chute);
        first = first.or(p.filter(|p| p.to_world(p.slide.way(0.0).at).distance(top) < 40.0));
    });
    let mut all = vec![first.expect("a slide at its springs")];
    while let Some((p, _)) = slide::next(&server.reg, &server.world, &all[all.len() - 1], false) {
        all.push(p);
    }
    let last = all[all.len() - 1].slide;
    assert!(
        matches!(last, Slide::Chute | Slide::Funnel),
        "all of it's loaded"
    );
    // (What isn't is as a wall to water: it would fill up what's before it.)
    for p in &all {
        let shape = server.reg.get(p.brick.kind.shape).expect("its shape");
        let b = shape.placed_bounds(p.brick.orient).to_world(p.brick.pos);
        for (x, z) in [
            (b.min.x, b.max.z - 1),
            (b.max.x - 1, b.min.z),
            (b.max.x - 1, b.max.z - 1),
        ] {
            let pos = SectionPos::containing(I64Vec3::new(x, b.min.y, z));
            assert!(server.loaded.contains(&pos), "{:?} in {pos:?}", p.slide);
        }
    }
    all
}

/// A piece of a slide, and whether it's the first of it, or the last.
type Part = (Placed, bool, bool);

/// All pieces about those of `way`, those of others as well.
fn about(server: &Server, way: &[Placed]) -> Vec<Part> {
    // (Further off than water's looked for: its springs are before its first.)
    let (lo, hi) = corners(way);
    let (lo, hi) = (lo - 100, hi + 100);
    let mut all = Vec::new();
    server
        .world
        .query(&server.reg, WorldBox { min: lo, max: hi }, |_, b| {
            let next = |p, back| slide::next(&server.reg, &server.world, &p, back).is_none();
            all.extend(Placed::of(&server.reg, &b).map(|p| (p, next(p, true), next(p, false))));
        });
    all
}

/// From where to where what runs out of them is looked for.
fn corners(all: &[Placed]) -> (I64Vec3, I64Vec3) {
    let ends = all.iter().map(|p| p.brick.pos);
    let (lo, hi) = ends.fold((I64Vec3::MAX, I64Vec3::MIN), |(l, h), p| {
        (l.min(p), h.max(p))
    });
    let wide = I64Vec3::new(150, 40, 150);
    (lo - wide, hi + wide.with_y(110) + I64Vec3::new(200, 0, 200))
}

/// Where water at `p` has no business: in none of the pieces, nor where it
/// falls from the last of a slide.
fn is_out(all: &[Part], p: DVec3) -> bool {
    !all.iter().any(|&(s, first, last)| {
        let own = s.to_own(p);
        let along = s.slide.beside(own);
        let off = own - s.slide.way(along).at;
        // (It begins in the basin of its springs.)
        let begins = if first { -20.0 } else { 0.0 };
        let on = (begins..=s.slide.long()).contains(&along);
        let in_pipe = on && off.length() < MID as f64 + 3.0;
        if s.slide == Slide::Funnel {
            let r = (own.x - FUNNEL_MID).hypot(own.z - FUNNEL_MID);
            let rim = BOWL[BOWL.len() - 1].0 as f64 + 4.0;
            return in_pipe
                || r < rim && own.y > slide::bowl(r).0 - 8.0
                || r < 45.0 && own.y < 20.0
                // (By the walls where the pipe comes in over the rim.)
                || own.z < 80.0 && off.x.abs() < 30.0 && own.y > 76.0;
        }
        let past = own.z > LONG as f64 - 1.0 && own.y < 30.0 && last && off.x.abs() < 120.0;
        in_pipe || past
    })
}

/// Loose water that's out, by where and how much (units), about slide `all`.
fn out(server: &Server, all: &[Placed]) -> Vec<(DVec3, f64)> {
    let (lo, hi) = corners(all);
    let parts = about(server, all);
    let mut found = Vec::new();
    for (x, z) in (lo.z / 10..hi.z / 10).flat_map(|z| (lo.x / 10..hi.x / 10).map(move |x| (x, z))) {
        for (a, b, natural) in server.world.water_spans(x, z, lo.y * Q, hi.y * Q) {
            let p = DVec3::new(
                x as f64 * 10.0 + 5.0,
                a as f64 / Q as f64 + 1.0,
                z as f64 * 10.0 + 5.0,
            );
            if !natural && is_out(&parts, p) {
                found.push((p, (b - a) as f64 / Q as f64));
            }
        }
    }
    found
}

/// Which of its pieces have no water running in the middle of them.
fn dry(server: &Server, all: &[Placed]) -> Vec<(usize, Slide)> {
    let is_dry = |p: &Placed| {
        let at = p.way(p.slide.long() / 2.0).at;
        let (x, z) = ((at.x / 10.0).floor() as i64, (at.z / 10.0).floor() as i64);
        let (lo, hi) = (at.y as i64 - 32, at.y as i64);
        let round = (-2..=2).flat_map(|v| (-2..=2).map(move |u| (x + u, z + v)));
        let mut spans = round.flat_map(|(x, z)| server.world.water_spans(x, z, lo * Q, hi * Q));
        !spans.any(|s| !s.2)
    };
    let all = all.iter().enumerate().filter(|(_, p)| is_dry(p));
    all.map(|(k, p)| (k, p.slide)).collect()
}

/// How one slide fared: what of its water was out, in the mean and at most, and
/// where it hadn't got to in the end.
struct Fared {
    dry: Vec<(usize, Slide)>,
    way: String,
    mean: f64,
    most: f64,
    at: Vec<(DVec3, f64)>,
    all: Vec<Placed>,
}

/// Have the slide at `top` run for `ticks`, if it has all of `only` in its way.
fn fares(seed: u64, top: DVec3, ticks: usize, only: &str) -> Option<Fared> {
    const LOOKS: usize = 20;
    let mut server = Server::new(seed, None);
    let a = join(&mut server, top - DVec3::Y * 200.0);
    // (All of it's loaded by itself: one section in so many ticks.)
    for _ in 0..90 {
        server.tick();
    }
    let all = pieces(&server, top);
    let of = |p: &Placed| match p.slide {
        Slide::Slope => "S".to_owned(),
        Slide::Steep => "D".to_owned(),
        Slide::Long => "G".to_owned(),
        Slide::SwayLeft => "<".to_owned(),
        Slide::SwayRight => ">".to_owned(),
        s => format!("{s:?}")[..1].to_owned(),
    };
    let way: String = all.iter().map(of).collect();
    if !only.chars().all(|c| way.contains(c)) {
        return None;
    }
    let (mut mean, mut most, mut at) = (0.0, 0.0, Vec::new());
    for t in 1..=ticks {
        server.tick();
        drain(&a);
        if t % LOOKS == 0 {
            let o = out(&server, &all);
            let sum: f64 = o.iter().map(|o| o.1).sum();
            mean += sum / (ticks / LOOKS) as f64;
            if sum > most {
                (most, at) = (sum, o);
            }
        }
    }
    at.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(Fared {
        dry: dry(&server, &all),
        way,
        mean,
        most,
        at,
        all,
    })
}

/// Every slide of `SEEDS` seeds' pools, each in `BLOCKS` × `BLOCKS` blocks, for
/// `TICKS`. With `ONLY=F` only those with a funnel: what goes round in one may
/// slop over after a thousand ticks.
#[test]
#[ignore = "takes minutes"]
fn leaks_of_many_slides() {
    let env = |n: &str, d: u64| {
        std::env::var(n)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let only = std::env::var("ONLY").unwrap_or_default();
    let (from, seeds) = (env("FROM", 192071750), env("SEEDS", 2));
    let jobs: Vec<(u64, DVec3)> = (from..from + seeds)
        .flat_map(|s| {
            tops(s, env("BLOCKS", 9) as i32)
                .into_iter()
                .map(move |t| (s, t))
        })
        .collect();
    println!("{} slides", jobs.len());
    let jobs = std::sync::Mutex::new(jobs);
    let kinds = std::sync::Mutex::new(BTreeMap::<String, [f64; 5]>::new());
    let work = || {
        loop {
            let Some((seed, top)) = jobs.lock().unwrap().pop() else {
                break;
            };
            let Some(f) = fares(seed, top, env("TICKS", 1500) as usize, &only) else {
                continue;
            };
            let show = |(p, h): &(DVec3, f64)| {
                let far = |s: &Placed| {
                    let own = s.to_own(*p);
                    own.distance(s.slide.way(s.slide.beside(own)).at)
                };
                let nearest =
                    (f.all.iter().enumerate()).min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
                let (k, s) = nearest.unwrap();
                format!("{k}:{:?} {:.0} ({h:.1})", s.slide, s.to_own(*p))
            };
            let some: Vec<String> = f.at.iter().take(4).map(show).collect();
            println!(
                "{seed} {top:.0} {} dry {:?} out {:.1} most {:.1} in {} {some:?}",
                f.way,
                f.dry,
                f.mean,
                f.most,
                f.at.len()
            );
            let mut k = kinds.lock().unwrap();
            // (The long ones are hardly ever the same.)
            let way = match f.way.contains(['L', 'R']) {
                true => f.way,
                false => format!("straight, to {}", &f.way[f.way.len() - 1..]),
            };
            let e = k.entry(way).or_default();
            e[0] += 1.0;
            e[1] += f64::from(u8::from(f.most > 0.0));
            e[4] += f64::from(u8::from(!f.dry.is_empty()));
            e[2] += f.mean;
            e[3] = e[3].max(f.most);
        }
    };
    std::thread::scope(|s| {
        (0..5).for_each(|_| {
            s.spawn(work);
        });
    });
    for (w, [n, l, mean, most, dry]) in &*kinds.lock().unwrap() {
        let mean = mean / n;
        println!(
            "{w}: {l} of {n} leak, {dry} are dry somewhere, {mean:.1} in the mean, {most:.1} at most"
        );
    }
}

/// Some of them, with and without a funnel: none gets out of any. Two go over
/// the border of a section right at their end, one in a funnel and one to a pool:
/// that's loaded as well, or it'd be a wall.
#[test]
fn water_stays_in_the_slides_of_the_pools() {
    let seed = 192071750;
    let some = tops(seed, 6);
    assert!(some.len() >= 3, "{}", some.len());
    std::thread::scope(|s| {
        let over = [
            (3018, DVec3::new(3510.0, -28372.0, 245.0)),
            (1001, DVec3::new(2450.0, -28372.0, 2235.0)),
        ];
        let some = some.iter().take(4).map(|&t| (seed, t));
        let all: Vec<_> = (some.chain(over))
            .map(|(seed, t)| s.spawn(move || fares(seed, t, 700, "")))
            .collect();
        for f in all.into_iter().filter_map(|j| j.join().unwrap()) {
            println!("{}", f.way);
            assert!(f.dry.is_empty(), "{}: dry in {:?}", f.way, f.dry);
            assert!(
                f.most == 0.0,
                "{}: {:.1} at {:?}",
                f.way,
                f.most,
                f.at.first()
            );
        }
    });
}

/// What a spring adds is at rest: on the level, water's no faster than it gets
/// by running down from as high as it stands there.
#[test]
fn a_spring_gives_water_no_more_speed_than_its_height_does() {
    use brickstead_common::colour as c;
    const LONG: i64 = 30;
    let still = Orientation::yaw(0);
    let mut server = Server::new(1, None);
    let top = I64Vec3::new(0, 3000, 0);
    let _a = join(&mut server, top.as_dvec3());
    server.load_around(WorldBox {
        min: top - 400,
        max: top + 400,
    });
    // Level, two studs wide, between walls two bricks high; open at the end.
    let mut put = |name: &str, x: i64, y: i64, z: i64| {
        let at = top + I64Vec3::new(10 * x, 4 * y, 10 * z);
        put_piece(&mut server, name, c::RED, still, at, true)
    };
    for z in 0..LONG {
        for x in 0..4 {
            put("plate_1x1", x, 0, z);
        }
        for (x, y) in [(0, 1), (0, 4), (3, 1), (3, 4)] {
            put("brick_1x1", x, y, z);
        }
    }
    for (x, y) in [(1, 1), (2, 1), (1, 4), (2, 4)] {
        put("brick_1x1", x, y, -1);
    }
    let floor = top.y + 4;
    // How much of it there was at each stud along it, and how much of that ran
    // how fast.
    let (mut high, mut all) = (0.0f64, [(0.0f64, 0.0f64); LONG as usize]);
    for t in 0..600 {
        // (Four plates deep, as in the basin over a slide.)
        for (x, y) in (1..3).flat_map(|x| (0..4).map(move |y| (x, y))) {
            let cell = I64Vec3::new(10 * x + 5, floor + 4 * y, 5);
            super::sliding::pour(&mut server, cell);
        }
        server.tick();
        if t < 200 {
            continue;
        }
        for (x, z) in (1..3).flat_map(|x| (0..LONG).map(move |z| (x, z))) {
            for (a, b, _) in server.world.water_spans(x, z, floor * Q, (floor + 60) * Q) {
                high = high.max(b as f64 / Q as f64 - floor as f64);
                let run = server.world.run_at(x, z, b).unwrap_or_default();
                let much = (b - a) as f64;
                let (sum, ran) = &mut all[z as usize];
                *sum += much;
                *ran += much * f64::from(run[1]);
            }
        }
    }
    let fast = (all.iter().map(|(sum, ran)| ran / sum.max(1.0))).fold(0.0, f64::max);
    let can = (2.0 * 981.0 * high).sqrt();
    println!("{fast:.0} units/s, {high:.1} high: {can:.0}");
    assert!(fast > 0.4 * can, "it runs: {fast:.0} of {can:.0}");
    assert!(fast < 1.1 * can, "{fast:.0} of {can:.0} units/s");
}
