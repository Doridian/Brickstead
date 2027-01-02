//! More water running than one message may say.

use brickstead_common::protocol::{Bounded, to_wire};
use brickstead_common::water::{COLS, HEIGHT};

use super::*;

#[test]
fn a_section_that_runs_from_top_to_bottom_is_told_bit_by_bit() {
    let mut server = Server::new(1, None);
    let at = DVec3::new(0.0, 3000.0, 0.0);
    let a = join(&mut server, at);
    for _ in 0..30 {
        server.tick();
    }
    let pos = SectionPos::containing(at.as_i64vec3());
    assert!(
        server.clients[0]
            .sent
            .contains_key(&brickstead_common::layer::slab(pos))
    );
    drain(&a);
    let (side, high) = (COLS as i64, HEIGHT as i64);
    let (x0, lo, z0) = (
        pos.0.x as i64 * side,
        pos.0.y as i64 * high,
        pos.0.z as i64 * side,
    );
    for (x, z) in (0..side).flat_map(|x| (0..side).map(move |z| (x, z))) {
        let all = [(lo, lo + high, false)];
        (server.world).set_water(x0 + x, z0 + z, lo, lo + high, &all);
        let runs = (0..160).map(|k| (k, [x as i8, ((z + k as i64) % 100) as i8]));
        let runs = runs.collect();
        server.world.set_runs(pos, (x as usize, z as usize), runs);
    }
    server.tell_runs(pos);
    let (mut told, mut times, mut next) = (std::collections::HashSet::new(), 0, None);
    while times < 20 && told.len() < COLS * COLS {
        times += 1;
        server.send_water();
        server.send_all();
        for msg in drain(&a) {
            let wire = to_wire(&msg);
            assert!(
                wire.len() <= ServerMsg::most(wire[0]),
                "{} bytes",
                wire.len()
            );
            let ServerMsg::Water {
                from_version,
                columns,
                ..
            } = msg
            else {
                continue;
            };
            // Each goes on from the last.
            assert!(next.is_none_or(|n| n == from_version));
            next = Some(from_version + 1);
            told.extend(columns.iter().map(|c| c.index));
        }
    }
    assert_eq!((told.len(), times), (COLS * COLS, 4));
}
