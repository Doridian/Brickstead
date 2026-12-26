use super::*;

/// Dev aid (`--ignored --nocapture`): how many roads and tunnels there
/// are, and cameras by each.
#[test]
#[ignore]
fn tunnel_cameras() {
    let seed = std::env::var("SEED").map_or(54, |s| s.parse().unwrap());
    let r = 14;
    let (mut roads, mut plain, mut bored, mut kept, mut cut) = (0, 0, 0, 0, 0);
    for (tx, tz) in (-r..=r).flat_map(|tz| (-r..=r).map(move |tx| (tx, tz))) {
        for city in [false, true] {
            let d = draft(seed, tx, tz, city);
            let has = d.road.as_ref().as_ref().map_or(0, |r| r.tunnels.len());
            bored += has;
            let it = road(seed, tx, tz, city);
            let old = d.plain.as_ref().unwrap_or(&d.road);
            plain += old.is_some() as usize;
            let Some(road) = it.as_ref() else { continue };
            roads += 1;
            kept += road.tunnels.len();
            cut += (has > 0 && road.tunnels.is_empty()) as usize;
            for t in &road.tunnels {
                let mid = (t.t0 + t.t1) / 2;
                let (x, z) = if t.along_x { (mid, t.at) } else { (t.at, mid) };
                let over = solid(seed, x, z) - t.floors[t.floors.len() / 2];
                let s = |d: i64, up: i64, yaw: i64| {
                    let (x, z) = if t.along_x { (d, t.at) } else { (t.at, d) };
                    format!("@{x},{},{z},{yaw},-8", t.floors[0] + up)
                };
                let yaw = if t.along_x { 270 } else { 180 };
                println!(
                    "{:?} {} long, {over} deep, {} to {}: {} {}",
                    road.class,
                    t.t1 - t.t0,
                    t.floors[0],
                    t.floors.last().unwrap(),
                    s(t.t0 - 350, 90, yaw),
                    s(t.t0 + 200, 60, yaw),
                );
            }
        }
    }
    println!("{roads} roads ({plain} without), {kept} tunnels of {bored}, {cut} roads crossed");
}

/// No road jumps up a cliff or between bridges at different heights,
/// and there are still plenty of roads.
/// All of a bridge is within what's streamed of its columns, and the
/// sections up there have it, however far over the land it stands.
#[test]
fn bridges_are_within_their_columns() {
    let reg = brickstead_common::shape::ShapeRegistry::builtin();
    let wg = WorldGen::new(55, &reg);
    let mut n = 0;
    for (what, p) in bridge_sample(55, 6) {
        let col = |v: i64| v.div_euclid(crate::SIZE);
        for (cx, cz) in [-1, 0, 1]
            .into_iter()
            .flat_map(|j| [-1, 0, 1].map(|i| (col(p.x) + i, col(p.z) + j)))
        {
            let size = crate::SIZE;
            let (x, z) = ((cx * size, (cx + 1) * size), (cz * size, (cz + 1) * size));
            let top = pieces_in(&wg, x, z).iter().map(|b| b.0.y).max();
            let Some(top) = top else { continue };
            n += 1;
            let hi = wg.column_bounds(cx as i32, cz as i32).1 as i64;
            assert!(col(top) <= hi, "{what} at {p}: {top} over {hi}");
            // What `generate` goes by to leave a section empty.
            let steps = |(a, b): (i64, i64)| (a..=b).step_by(40);
            let land = steps(z)
                .flat_map(|z| steps(x).map(move |x| (x, z)))
                .map(|(x, z)| wg.surface_height(x, z))
                .max()
                .unwrap();
            let over =
                (land + crate::structures::MAX_HEIGHT).max(top_in(55, x, z).unwrap_or(i64::MIN));
            assert!(top < over, "{what}: {top}, {over}");
        }
    }
    assert!(n > 20, "{n}");
}

#[test]
fn roads_climb_gently() {
    for seed in [1, 4, 55] {
        let mut roads = 0;
        for (tx, tz) in (-14..14).flat_map(|tz| (-14..14).map(move |tx| (tx, tz))) {
            for city in [false, true] {
                let r = road(seed, tx, tz, city);
                let Some(r) = r.as_ref() else { continue };
                roads += 1;
                for l in &r.legs {
                    for s in (l.s0..l.s0 + l.hi - l.lo).step_by(STEP as usize) {
                        let climb = (r.height(s + STEP) - r.height(s)).abs();
                        assert!(climb <= STEEPEST + PLATE, "{climb} at {s} of {l:?}");
                    }
                }
            }
        }
        eprintln!("seed {seed}: {roads} roads");
        assert!(roads > 40, "{roads} roads");
    }
}
