//! Water in slides.

use brickstead_common::colour as c;
use brickstead_common::orientation::Orientation;
use brickstead_common::slide::{MID, Placed, Slide};
use brickstead_common::water::Q;

use super::flowing::wet;
use super::*;

/// Slides put up in the air, each where the one before ends, and where the
/// last does.
fn slides(server: &mut Server, top: DVec3, all: &[Slide]) -> (Vec<Placed>, DVec3) {
    let reg = ShapeRegistry::builtin();
    let (mut at, mut q) = (top, 0);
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
        at = p.to_world(end.unwrap().at);
        q = (q as i32 + slide.turns() as i32).rem_euclid(4) as u8;
        out.push(p);
    }
    (out, at)
}

/// Shut the way in of a slide that begins at `first` and goes on towards +z.
fn shut(server: &mut Server, first: DVec3) {
    for k in 0..4 {
        let wall = first.round().as_i64vec3() + I64Vec3::new(-20, 12 * k - MID as i64, -10);
        let turned = Orientation::yaw(1);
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
    shut(&mut server, first);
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
