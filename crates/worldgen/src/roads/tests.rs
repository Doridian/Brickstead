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

/// What a road is given up for before its rivers are looked for would stop it
/// with them, too.
#[test]
fn no_road_is_given_up_that_its_rivers_would_have_let_be() {
    let mut given_up = [0; 2];
    for n in 0..4000u64 {
        let r = |k: u64, lo: i64, hi: i64| crate::noise::range(n, k, lo, hi);
        // Land that goes up and down by as much as its own hilliness, by the sea.
        let (hills, len) = (r(0, 1, 60), r(1, 20, 400) as usize);
        let mut h = SEA_LEVEL + r(2, -10, 300);
        let raw: Vec<i64> = (0..len)
            .map(|k| {
                h = (h + r(10 + k as u64, -hills, hills + 1)).max(SEA_LEVEL - 400);
                h
            })
            .collect();
        let own: Vec<i64> = raw.iter().map(|&h| h.max(SEA_LEVEL + COURSE)).collect();
        let river = |k: usize| (r(1000 + k as u64, 0, 9) == 0).then_some(raw[k] + 20);
        let rivers: Vec<Option<i64>> = (0..len).map(river).collect();
        let in_town = |k: usize| k < 5 || k + 5 > len;
        let built = |rivers: &[Option<i64>]| {
            let turn = len as i64 / 2 * STEP;
            bridges(&raw, rivers, &mut own.clone(), turn, in_town).is_some()
        };
        for (n, no) in given_up
            .iter_mut()
            .zip([sea_in_the_way(&raw, in_town), !built(&vec![None; len])])
        {
            *n += no as u32;
            assert!(!no || !built(&rivers), "{raw:?}");
        }
    }
    assert!(given_up.iter().all(|&n| n > 100), "{given_up:?}");
}
