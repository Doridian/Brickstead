//! Lava that creeps (`flow/creeping.rs`).

use brickstead_common::colour as c;
use brickstead_common::orientation::Orientation;
use brickstead_common::water::{CELL, Fluid, Q};

use super::*;

/// How wide and long the slope is (studs).
const WIDE: i64 = 9;
const LONG: i64 = 24;

/// A slope in the air, walled in, a plate down a stud along x, with somebody
/// there. `down`: how many plates each stud of it is down.
fn slope(down: i64) -> (Server, ClientEnd, I64Vec3) {
    let mut server = Server::new(1, None);
    let spawn = server.spawn().floor().as_i64vec3();
    let end = join(&mut server, spawn.as_dvec3());
    let at = I64Vec3::new(
        spawn.x.div_euclid(10) * 10,
        spawn.y.div_euclid(4) * 4 + 400,
        spawn.z.div_euclid(10) * 10,
    );
    let on = Orientation::IDENTITY;
    for (x, z) in (-1..=LONG).flat_map(|x| (-1..=WIDE).map(move |z| (x, z))) {
        let wall = x < 0 || z < 0 || x == LONG || z == WIDE;
        let low = -down * x - 1;
        for y in low..=if wall { low + 6 } else { low } {
            let p = at + I64Vec3::new(x * 10, y * 4, z * 10);
            put_piece(&mut server, "plate_1x1", c::DARK_GREY, on, p, true);
        }
    }
    (server, end, at)
}

/// How much lava (steps) is in column (x, z) from `at`.
fn deep(server: &Server, at: I64Vec3, (x, z): (i64, i64)) -> i64 {
    let (lo, hi) = ((at.y - 400) * Q, (at.y + 100) * Q);
    let spans = server
        .world
        .fluid_spans(at.x / 10 + x, at.z / 10 + z, lo, hi);
    (spans.iter().filter(|s| s.3 == Fluid::Lava))
        .map(|s| s.1 - s.0)
        .sum()
}

/// Let so many cells' worth of lava out at the top, in its middle three studs.
fn let_out(server: &mut Server, at: I64Vec3, cells: i64) {
    let mut left = cells * CELL;
    while left > 0 {
        for z in 3..6 {
            let c = (at.x / 10, at.y / 4, at.z / 10 + z);
            let held = server.held(c).0;
            let more = (CELL - held).min(left);
            if more > 0 {
                server.hold(c, held + more, Fluid::Lava);
                server.flow.wake(c);
                left -= more;
            }
        }
        server.tick();
    }
}

fn till_still(server: &mut Server) {
    for _ in 0..6000 {
        if server.flow.is_empty() {
            return;
        }
        server.tick();
    }
    panic!("it never comes to rest");
}

#[test]
fn lava_goes_down_a_slope_as_a_tongue_and_not_as_a_film() {
    let (mut server, _a, at) = slope(1);
    let_out(&mut server, at, 30);
    till_still(&mut server);
    let all = || (0..LONG).flat_map(|x| (0..WIDE).map(move |z| (x, z)));
    let wet: Vec<i64> = all()
        .map(|p| deep(&server, at, p))
        .filter(|d| *d > 0)
        .collect();
    assert_eq!(wet.iter().sum::<i64>(), 30 * CELL, "none's lost");
    let thick = wet.iter().filter(|d| **d >= CELL / 3).count();
    assert!(
        thick * 10 >= wet.len() * 9,
        "{thick} of {} thick",
        wet.len()
    );
    // All of it hangs together, from the top down.
    let far = all().filter(|p| deep(&server, at, *p) > 0).map(|p| p.0);
    let far = far.max().unwrap();
    assert!(far >= 5, "{far}");
    for x in 0..far {
        assert!((0..WIDE).any(|z| deep(&server, at, (x, z)) > 0), "{x}");
    }
}

#[test]
fn lava_let_into_a_hollow_comes_to_lie_level() {
    let (mut server, _a, at) = slope(0);
    let_out(&mut server, at, WIDE * LONG * 3 / 4);
    till_still(&mut server);
    for (x, z) in (0..LONG - 1).flat_map(|x| (0..WIDE - 1).map(move |z| (x, z))) {
        let here = deep(&server, at, (x, z));
        for beside in [(x + 1, z), (x, z + 1)] {
            let it = deep(&server, at, beside);
            // (It may not have come as far as the corners.)
            let level = here == 0 || it == 0 || (here - it).abs() <= 2;
            assert!(level, "{here} by {it} at {x} {z}");
        }
    }
}

#[test]
fn lava_is_told_to_run_while_it_does() {
    let (mut server, a, at) = slope(1);
    let_out(&mut server, at, 30);
    let top = |server: &Server| {
        let (x, z) = (at.x / 10 + 1, at.z / 10 + 4);
        let spans = server
            .world
            .fluid_spans(x, z, (at.y - 40) * Q, (at.y + 20) * Q);
        server.world.run_at(x, z, spans.last()?.1)
    };
    let run = top(&server).expect("it's told");
    assert!(run[0] > 10.0 && run[0] > 2.0 * run[1].abs(), "{run:?}");
    till_still(&mut server);
    drain(&a);
    assert_eq!(top(&server), None);
}
