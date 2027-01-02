//! Water in slides.

use brickstead_common::colour as c;
use brickstead_common::orientation::Orientation;
use brickstead_common::slide::{FUNNEL_MID, MID, Placed, Slide};
use brickstead_common::water::Q;

use super::flowing::{still_water, wet};
use super::*;

/// Slides put up in the air, each where the one before ends, and where the
/// last does.
fn slides(server: &mut Server, top: DVec3, all: &[Slide]) -> (Vec<Placed>, DVec3) {
    slides_from(server, (top, 0), all)
}

/// The same, the first turned by so many quarters.
fn slides_from(
    server: &mut Server,
    (top, turn): (DVec3, u8),
    all: &[Slide],
) -> (Vec<Placed>, DVec3) {
    let reg = ShapeRegistry::builtin();
    let (mut at, mut q) = (top, turn);
    let mut out = Vec::new();
    for slide in all {
        let (begin, end) = slide.ends();
        let mut b = piece(
            &reg,
            slide.name(),
            c::RED,
            Orientation::yaw(q),
            I64Vec3::ZERO,
        );
        let off = at - Placed::of(&reg, &b).unwrap().to_world(begin.at);
        b.pos += off.round().as_i64vec3();
        server.load_around(WorldBox {
            min: b.pos - 400,
            max: b.pos + 400,
        });
        let p = Placed::of(&reg, &b).unwrap();
        let r = server.world.place(&server.reg, b).expect("there's room");
        server.touched(r.section);
        at = end.map_or(at, |end| p.to_world(end.at));
        q = (q as i32 + slide.turns() as i32).rem_euclid(4) as u8;
        out.push(p);
    }
    (out, at)
}

/// Shut the way in of a slide.
fn shut(server: &mut Server, first: &Placed) {
    let begin = first.slide.way(0.0).at;
    for k in 0..4 {
        let low = begin + DVec3::new(-20.0, 12.0 * k as f64 - MID as f64, -10.0);
        let ends = [low, low + DVec3::new(40.0, 0.0, 10.0)].map(|p| first.to_world(p));
        let wall = ends[0].min(ends[1]).round().as_i64vec3();
        let along_x = (ends[0].x - ends[1].x).abs() > 20.0;
        let turned = Orientation::yaw(u8::from(along_x));
        put_piece(server, "brick_1x4", c::DARK_GREY, turned, wall, false);
    }
}

/// Whether `p` is in one of them.
fn is_in(all: &[Placed], p: DVec3) -> bool {
    all.iter().any(|s| {
        let own = s.to_own(p);
        let along = s.slide.beside(own);
        (0.0..=s.slide.long()).contains(&along)
            && own.distance(s.slide.way(along).at) < MID as f64 + 2.0
    })
}

/// Water from a spring at the top of a slide runs down all of it, out at the
/// end, and nowhere else. Once the spring's shut it runs out.
#[test]
fn a_spring_runs_down_a_slide_and_none_gets_out_on_the_way() {
    let mut server = Server::new(1, None);
    let top = DVec3::new(0.0, 3000.0, -400.0);
    let _a = join(&mut server, top);
    let way = [
        Slide::Tube,
        Slide::Slope,
        Slide::Left,
        Slide::Right,
        Slide::Tube,
    ];
    let (all, at) = slides(&mut server, top, &way);
    // Poured in a little way down the first, which is shut behind.
    let first = all[0].way(0.0).at;
    shut(&mut server, &all[0]);
    let cell = first.round().as_i64vec3() + I64Vec3::new(5, 6 - MID as i64, 25);
    let mut ends = 0;
    for _ in 0..900 {
        let (x, z) = (cell.x.div_euclid(10), cell.z.div_euclid(10));
        let y = cell.y.div_euclid(4) * 4;
        let full = (y * Q, (y + 4) * Q);
        let held = (server.world).set_water(x, z, full.0, full.1, &[(full.0, full.1, false)]);
        server.water_changed(x, z, held);
        server.stir(WorldBox {
            min: cell,
            max: cell + 1,
        });
        server.tick();
        let out = at.round().as_i64vec3();
        let (x, z) = (out.x / 10, out.z.div_euclid(10) - 1);
        ends += (-2..2)
            .map(|k| wet(&server, x + k, z, out.y - 30))
            .sum::<i64>();
    }
    assert!(ends > 0, "none at the end");
    // What's anywhere but in them has come out of the end.
    let spans = |server: &Server| {
        let (lo, hi) = (top.y as i64 - 400, top.y as i64 + 100);
        let mut all = Vec::new();
        for (x, z) in (-60..60).flat_map(|z| (-60..60).map(move |x| (x, z - 40))) {
            for (a, b, ..) in server.world.water_spans(x, z, lo * Q, hi * Q) {
                let mid = |v: i64| v as f64 * 10.0 + 5.0;
                all.push((DVec3::new(mid(x), a as f64 / Q as f64 + 1.0, mid(z)), b - a));
            }
        }
        all
    };
    for (p, _) in spans(&server) {
        let inside = is_in(&all, p);
        let past = (p - at).with_y(0.0).length() < 120.0 && p.y < at.y;
        assert!(
            inside || past,
            "at {} from the end, {} from the top",
            p - at,
            p - first
        );
    }
    for _ in 0..1200 {
        server.tick();
    }
    let left: Vec<_> = (spans(&server).into_iter())
        .filter(|&(p, _)| is_in(&all, p))
        .collect();
    assert!(left.is_empty(), "{} left: {left:?}", left.len());
}

/// Nothing in how water runs knows of slides: down a chute of plain bricks
/// it does the same.
#[test]
fn a_chute_built_of_bricks_runs_and_dries_as_a_slide_does() {
    const STEPS: i64 = 24;
    let mut server = Server::new(1, None);
    let top = I64Vec3::new(0, 3000, 0);
    let _a = join(&mut server, top.as_dvec3());
    server.load_around(WorldBox {
        min: top - 400,
        max: top + 400,
    });
    let still = Orientation::yaw(0);
    let mut put = |name: &str, x: i64, y: i64, z: i64| {
        let at = top + I64Vec3::new(10 * x, 4 * y, 10 * z);
        put_piece(&mut server, name, c::RED, still, at, true)
    };
    // Two studs wide and a stud to a step, between walls a brick high.
    for z in 0..STEPS {
        for x in 1..3 {
            put("plate_1x1", x, -z, z);
        }
        for x in [0, 3] {
            put("plate_1x1", x, -z, z);
            put("brick_1x1", x, 1 - z, z);
        }
    }
    for x in 1..3 {
        put("brick_1x1", x, 1, -1);
    }
    let pour = |server: &mut Server| {
        let (lo, hi) = ((top.y + 4) * Q, (top.y + 8) * Q);
        for x in 1..3 {
            let held = server.world.set_water(x, 0, lo, hi, &[(lo, hi, false)]);
            server.water_changed(x, 0, held);
        }
        server.stir(WorldBox {
            min: top + I64Vec3::new(10, 4, 0),
            max: top + I64Vec3::new(30, 8, 10),
        });
        server.tick();
    };
    let held = |server: &Server, z: i64| {
        let floor = top.y + 4 - 4 * z;
        (1..3).map(|x| wet(server, x, z, floor)).sum::<i64>()
    };
    for _ in 0..300 {
        pour(&mut server);
    }
    assert!((0..STEPS).all(|z| held(&server, z) > 0), "wet all the way");
    for z in 0..STEPS {
        let beside = [-1, 4].map(|x| wet(&server, x, z, top.y - 4 * z));
        assert_eq!(beside, [0, 0], "none over the walls at {z}");
    }
    for _ in 0..600 {
        server.tick();
    }
    let left: Vec<i64> = (0..STEPS).map(|z| held(&server, z)).collect();
    assert!(left.iter().all(|&h| h == 0), "{left:?}");
}

/// The slides of the pools are seen from further off than the land's loaded
/// round anybody: once one's been sent to somebody it's loaded and runs.
#[test]
fn slides_in_the_pools_run_before_one_gets_there() {
    let mut server = Server::new(192071750, None);
    let spring = I64Vec3::new(-3080, -28372, -4830);
    let pos = SectionPos::containing(spring);
    server.grid.want(pos);
    server.tick();
    assert_eq!(server.grid.taps().len(), 4);
    assert!(!server.loaded.contains(&pos));
    let _a = join(&mut server, spring.as_dvec3() + DVec3::X * 1400.0);
    for _ in 0..300 {
        server.tick();
    }
    assert!(server.loaded.contains(&pos));
    let (x, z) = (spring.x.div_euclid(10), spring.z.div_euclid(10));
    assert!(wet(&server, x, z, spring.y) > 0);
}

/// Fill the cell at `cell` (as a spring does), a tick long.
pub(super) fn pour(server: &mut Server, cell: I64Vec3) -> i64 {
    let (x, z) = (cell.x.div_euclid(10), cell.z.div_euclid(10));
    let y = cell.y.div_euclid(4) * 4;
    let full = (y * Q, (y + 4) * Q);
    let had: i64 = (server.world.water_spans(x, z, full.0, full.1).iter())
        .map(|s| s.1 - s.0)
        .sum();
    let held = (server.world).set_water(x, z, full.0, full.1, &[(full.0, full.1, false)]);
    server.water_changed(x, z, held);
    server.stir(WorldBox {
        min: cell,
        max: cell + 1,
    });
    full.1 - full.0 - had
}

/// The water round `mid` (columns as far out as `reach`, units), from `lo`
/// to `hi`: where each column of it is from there, how much it is, and how it
/// runs.
fn swirl(
    server: &Server,
    mid: DVec3,
    reach: f64,
    (lo, hi): (i64, i64),
) -> Vec<(DVec3, f64, DVec3)> {
    let n = (reach / 10.0).ceil() as i64;
    let (cx, cz) = ((mid.x / 10.0).floor() as i64, (mid.z / 10.0).floor() as i64);
    let mut all = Vec::new();
    for (x, z) in (-n..=n).flat_map(|z| (-n..=n).map(move |x| (cx + x, cz + z))) {
        let at = DVec3::new(x as f64 * 10.0 + 5.0, 0.0, z as f64 * 10.0 + 5.0) - mid.with_y(0.0);
        if at.length() > reach {
            continue;
        }
        for (a, b, ..) in server.world.water_spans(x, z, lo * Q, hi * Q) {
            let run = server.world.run_at(x, z, b).unwrap_or_default();
            let run = DVec3::new(run[0] as f64, 0.0, run[1] as f64);
            all.push((at.with_y(a as f64 / Q as f64), (b - a) as f64, run));
        }
    }
    all
}

/// How often what comes into such a bowl goes round it before it's out, if
/// `came` steps of it do each tick: how long it's there, by how fast it turns.
fn turns(all: &[(DVec3, f64, DVec3)], came: f64) -> f64 {
    let round: f64 = (all.iter())
        .map(|(at, much, v)| {
            let r2 = at.with_y(0.0).length_squared().max(25.0);
            much * (at.z * v.x - at.x * v.z) / r2
        })
        .sum();
    round / came / crate::TICK_HZ as f64 / std::f64::consts::TAU
}

/// Pour water into `cells` for so long that it runs steadily round the bowl
/// whose hole is under `mid`: how often it goes round before it's out.
fn goes_round(server: &mut Server, cells: [I64Vec3; 4], mid: DVec3) -> f64 {
    const TICKS: u32 = 900;
    const STEADY: u32 = 600;
    let y = mid.y.round() as i64;
    let (mut came, mut sum) = (0.0, 0.0);
    for t in 0..TICKS {
        for c in cells {
            let c = pour(server, c);
            if t >= STEADY {
                came += c as f64;
            }
        }
        server.tick();
        if t >= STEADY {
            sum += turns(&swirl(server, mid, 118.0, (y, y + 100)), 1.0);
        }
    }
    sum / came
}

#[test]
fn water_goes_round_a_funnel_before_it_drops() {
    for turn in 0..4 {
        for way in [
            &[Slide::Tube, Slide::Slope, Slide::Funnel][..],
            &[Slide::Chute, Slide::Left, Slide::Left, Slide::Funnel],
        ] {
            let mut server = Server::new(1, None);
            let top = DVec3::new(0.0, 3000.0, -400.0);
            let _a = join(&mut server, top);
            let (all, _) = slides_from(&mut server, (top, turn), way);
            let first = all[0];
            shut(&mut server, &first);
            let from = first.slide.way(0.0).at + DVec3::new(0.0, 13.0 - MID as f64, 15.0);
            let cells = [-15.0, -5.0, 5.0, 15.0]
                .map(|x| first.to_world(from + DVec3::X * x).floor().as_i64vec3());
            let funnel = all[all.len() - 1];
            let mid = funnel.to_world(DVec3::new(FUNNEL_MID, 0.0, FUNNEL_MID));
            let turns = goes_round(&mut server, cells, mid);
            println!("{turns:.2} round");
            assert!(turns > 1.5, "{turns:.2} times round, turned by {turn}");
            // None's out over the rim (the pipe's over that).
            let y = mid.y.round() as i64;
            let out: Vec<_> = swirl(&server, mid, 250.0, (y - 300, y + 110))
                .into_iter()
                .map(|(at, much, _)| (at, much))
                .filter(|(at, _)| at.with_y(0.0).length() > 140.0)
                .filter(|(at, _)| !is_in(&all, *at + mid.with_y(0.0)))
                .collect();
            assert!(out.is_empty(), "out: {out:?}");
        }
    }
}

/// A bowl of plain bricks, a plate lower each stud to the hole in its middle
/// at `at`, and a channel that comes down into it along its side: where at the
/// top of that water can be let in.
fn bowl_of_bricks(server: &mut Server, at: I64Vec3) -> [I64Vec3; 4] {
    let mut brick = |x: i64, y: i64, z: i64| {
        let at = at + I64Vec3::new(x * 10, y * 4, z * 10);
        let id = Orientation::IDENTITY;
        put_piece(server, "brick_1x1", c::DARK_GREY, id, at, true);
    };
    for (x, z) in (-30..14).flat_map(|z| (-14..14).map(move |x| (x, z))) {
        let r = (x as f64 + 0.5).hypot(z as f64 + 0.5);
        let bowl = r < 12.0;
        let channel = !bowl && z < -4 && (7..12).contains(&x);
        // How high the floor is there (plates), and whether a wall's on it.
        let (floor, wall) = if bowl {
            ((r - 2.5).floor() as i64, false)
        } else if channel {
            (9 + (-z - 5).max(0) / 2, x == 7 || x == 11 || z == -30)
        } else {
            (9, r < 13.5)
        };
        if floor < 0 || !bowl && !channel && !wall {
            continue;
        }
        brick(x, floor - 3, z);
        for up in (0..if wall { 12 } else { 0 }).step_by(3) {
            brick(x, floor + up, z);
        }
    }
    let high = 9 + 24 / 2;
    [(8, -29), (9, -29), (10, -29), (9, -28)]
        .map(|(x, z)| at + I64Vec3::new(x * 10 + 5, high * 4 + 1, z * 10 + 5))
}

/// The same of plain bricks: nothing in how water runs knows of slides.
#[test]
fn water_goes_round_a_bowl_of_bricks_before_it_drops() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let cells = bowl_of_bricks(&mut server, at);
    let turns = goes_round(&mut server, cells, at.as_dvec3());
    assert!(turns.abs() > 1.5, "{turns:.2} times round");
}

/// A world to look at that in (`BRICKSTEAD_DEMO`: where to save it), with
/// springs at the top of the channel.
#[test]
#[ignore]
fn bowl_demo() {
    let dir = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap()).join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let spawn = server.spawn().floor().as_i64vec3();
    let unit = I64Vec3::new(10, 4, 10);
    let at = (spawn + I64Vec3::Y * 600).div_euclid(unit) * unit;
    let _a = join(&mut server, at.as_dvec3());
    for cell in bowl_of_bricks(&mut server, at) {
        let on = cell.div_euclid(unit) * unit;
        let id = Orientation::IDENTITY;
        put_piece(&mut server, "spring", c::MEDIUM_BLUE, id, on, false);
    }
    for _ in 0..900 {
        server.tick();
    }
    server.save();
    std::fs::write(dir.join("world.txt"), "name=Bowl\nseed=1\n").unwrap();
    eprintln!("the bowl's hole: {at:?}");
}

/// What goes round in a bowl without a hole slows down once no more comes,
/// and lies still: nothing of it is worked through any more, and none runs.
#[test]
fn a_pool_that_was_stirred_comes_to_rest() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    for (x, z) in (-1..17).flat_map(|z| (-1..17).map(move |x| (x, z))) {
        let edge = x == -1 || z == -1 || x == 16 || z == 16;
        for y in (0..if edge { 12 } else { 3 }).step_by(3) {
            let at = at + I64Vec3::new(x * 10, y * 4, z * 10);
            let id = Orientation::IDENTITY;
            put_piece(&mut server, "brick_1x1", c::DARK_GREY, id, at, true);
        }
    }
    let corner = at + I64Vec3::new(5, 7 * 4 + 1, 5);
    for _ in 0..200 {
        pour(&mut server, corner);
        pour(&mut server, corner + I64Vec3::X * 10);
        server.tick();
    }
    let mid = at.as_dvec3() + DVec3::new(80.0, 0.0, 80.0);
    let all = |server: &Server| swirl(server, mid, 130.0, (at.y, at.y + 60));
    let runs = |server: &Server| all(server).iter().any(|a| a.2 != DVec3::ZERO);
    assert!(runs(&server), "it runs while more comes");
    let ticks = still_water(&mut server, 3000);
    assert!(ticks < 1000, "it lies still after {ticks} ticks");
    assert!(server.flow.is_empty() && !runs(&server));
    let tops: Vec<f64> = all(&server)
        .iter()
        .map(|a| a.0.y + a.1 / Q as f64)
        .collect();
    let (lo, hi) = tops
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), &t| (l.min(t), h.max(t)));
    assert!(hi - lo <= 2.0, "level to a step a column: {lo}..{hi}");
}

/// What floats goes round with the water it's in, and whoever comes by later
/// is told how that runs as well. (The bowl of bricks, with its hole shut, so
/// that it fills.)
#[test]
fn a_whirlpool_carries_what_floats_and_is_told_to_all() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let cells = bowl_of_bricks(&mut server, at);
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        let on = at + I64Vec3::new(x * 10, -4, z * 10);
        let id = Orientation::IDENTITY;
        put_piece(&mut server, "brick_1x1", c::DARK_GREY, id, on, true);
    }
    let run = |server: &mut Server| {
        for c in cells {
            pour(server, c);
        }
        server.tick();
    };
    for _ in 0..1200 {
        run(&mut server);
    }
    let on = at + I64Vec3::new(50, 48, 0);
    let id = Orientation::IDENTITY;
    let raft = piece(&server.reg, "plate_2x2", c::RED, id, on);
    let k = server.lift_out(vec![raft], None);
    let body = server.constructs[k].body;
    let (mut angle, mut round) = (None::<f64>, 0.0);
    for _ in 0..TICK_HZ * 20 {
        run(&mut server);
        let p = server.physics.pose(body).0 - at.as_dvec3();
        let new = p.z.atan2(p.x);
        let by = angle.map_or(0.0, |old| new - old);
        round += (by + 3.0 * std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        angle = Some(new);
    }
    let round = round / std::f64::consts::TAU;
    // (It rubs along the rim, so it's slower than the water.)
    assert!(
        round > 0.4,
        "{round:.2} times round, the way the water goes"
    );

    let b = join(&mut server, at.as_dvec3());
    let mut told = std::collections::HashMap::new();
    for _ in 0..TICK_HZ * 3 {
        run(&mut server);
        for m in drain(&b) {
            if let ServerMsg::Water {
                section, columns, ..
            } = m
            {
                told.extend(columns.into_iter().map(|c| ((section, c.index), c.runs)));
            }
        }
    }
    let (mut runs, mut knows) = (0, 0);
    let round = [(-1, -1), (-1, 0), (0, -1), (0, 0)].map(|(x, z)| at + I64Vec3::new(x, 1, z) * 20);
    let sections: std::collections::HashSet<_> = round.map(SectionPos::containing).into();
    for pos in sections {
        let water = server.world.section(pos).unwrap().water();
        for (x, z) in water.running() {
            let index = (x + z * brickstead_common::water::COLS) as u16;
            runs += 1;
            knows += usize::from(told.get(&(pos, index)).is_some_and(|r| !r.is_empty()));
        }
    }
    // (What changed this tick may not be out yet.)
    assert!(
        runs > 100 && knows * 10 > runs * 9,
        "{knows} of {runs} told"
    );
}

/// What the slides of the pools cost a tick, with somebody at each of nine
/// places there. To measure: `cargo test --release -p brickstead-server
/// what_slides_in_the_pools_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn what_slides_in_the_pools_cost() {
    let (mut all, mut means) = (Vec::new(), Vec::new());
    for (x, z) in (0..9).map(|k| (k % 3, k / 3)) {
        let mut server = Server::new(192071750, None);
        let at = DVec3::new(x as f64, 0.0, z as f64) * 1900.0;
        let _a = join(&mut server, DVec3::new(-2797.0, -28507.0, -4876.0) + at);
        for _ in 0..30 * 40 {
            server.tick();
        }
        let mut ms = Vec::new();
        for _ in 0..300 {
            let began = std::time::Instant::now();
            server.flow();
            ms.push(began.elapsed().as_secs_f64() * 1e3);
        }
        means.push(ms.iter().sum::<f64>() / ms.len() as f64);
        all.extend(ms);
    }
    let mean = means.iter().sum::<f64>() / means.len() as f64;
    let most = means.iter().copied().fold(0.0, f64::max);
    all.sort_by(f64::total_cmp);
    let (near, worst) = (all[all.len() * 99 / 100], all[all.len() - 1]);
    println!(
        "the pools: mean {mean:.2} ms, {most:.2} at the busiest place, 99% {near:.2}, worst {worst:.2}"
    );
}
