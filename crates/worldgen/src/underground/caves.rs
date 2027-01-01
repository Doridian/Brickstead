//! Which caves a cave cell has, and what stands in them: water or lava.

use super::*;

static CAVES: Kept<Arc<Vec<Hollow>>> = Kept::new(1 << 13);
static DUG: Kept<Arc<Vec<Hollow>>> = Kept::new(1 << 13);

/// The caves and caverns of cave cell (cx, cz).
pub(super) fn caves(wg: &WorldGen, cx: i64, cz: i64) -> Arc<Vec<Hollow>> {
    CAVES.get((wg.seed, cx, cz), || {
        let mut out = (*dug(wg, cx, cz)).clone();
        melt(wg, cx, cz, &mut out);
        flood(wg, cx, cz, &mut out);
        Arc::new(out)
    })
}

/// The same before any of them are flooded.
fn dug(wg: &WorldGen, cx: i64, cz: i64) -> Arc<Vec<Hollow>> {
    DUG.get((wg.seed, cx, cz), || Arc::new(plan_caves(wg, cx, cz)))
}

/// Let water stand in some of cell (cx, cz)'s caves, more of those by a
/// river: partway up most, to the roof in some. It's laid as still water
/// (nothing runs until something's dug), so only where it's held in: each
/// system as high all through, under any way out into the open, and only
/// if no other cave, mine or vault runs into it under water.
pub(super) fn flood(wg: &WorldGen, cx: i64, cz: i64, caves: &mut [Hollow]) {
    let h = hash2(wg.seed ^ FLOOD_SALT, cx, cz);
    let mut systems: Vec<u64> = caves.iter().map(|c| c.system).collect();
    systems.dedup();
    for system in systems {
        let own: Vec<&Hollow> = caves.iter().filter(|c| c.system == system).collect();
        let set = |c: &&Hollow| c.wet || c.lava.is_some() || c.water.is_some();
        if system == 0 || own.iter().any(set) {
            continue;
        }
        let by_river = own.iter().any(|c| {
            let p = c.top_point();
            let near = [(0, 0), (300, 0), (-300, 0), (0, 300), (0, -300)];
            near.iter()
                .any(|&(dx, dz)| wg.river(p.x as i64 + dx, p.z as i64 + dz).is_some())
        });
        let odds = if by_river { 75 } else { 25 };
        if range(h, 3 * system, 0, 100) >= odds {
            continue;
        }
        let low = own.iter().map(|c| c.lo.y).fold(f64::MAX, f64::min);
        let high = own
            .iter()
            .filter(|c| !c.roofless)
            .map(|c| c.hi.y)
            .fold(f64::MIN, f64::max);
        let share = if range(h, 3 * system + 1, 0, 5) == 0 {
            1.0
        } else {
            range(h, 3 * system + 2, 25, 65) as f64 / 100.0
        };
        // (Under where it runs into others, too.)
        let brim = own.iter().map(|c| c.brim).fold(f64::MAX, f64::min);
        let mut level = (low + (high - low) * share).min(brim - 6.0) as i64;
        // Well under the ground anywhere over it or right beside it: by a
        // cliff, or under an overhang, that can be lower than its roof.
        const APART: i64 = 2 * STUD;
        let round =
            |lo: f64, hi: f64| ((lo as i64 - APART)..=(hi as i64 + APART)).step_by(APART as usize);
        for m in &own {
            for z in round(m.lo.z, m.hi.z) {
                for x in round(m.lo.x, m.hi.x) {
                    let by = [(0, 0), (APART, 0), (-APART, 0), (0, APART), (0, -APART)];
                    let bottom = (by.iter())
                        .filter_map(|&(dx, dz)| m.column((x + dx) as f64, (z + dz) as f64))
                        .map(|(bottom, _)| bottom)
                        .fold(f64::MAX, f64::min);
                    if bottom < level as f64 {
                        let c = wg.column(x, z);
                        let ground = c.carve.map_or(c.height, |(from, _)| from.min(c.height));
                        level = level.min(ground - 3 * COURSE);
                    }
                }
            }
        }
        let level = level.div_euclid(PLATE) * PLATE;
        if (level as f64) < low + 2.0 * COURSE as f64 {
            continue;
        }
        // Everything else that might run into it.
        let span = |f: fn(DVec3) -> f64| {
            let lo = own.iter().map(|c| f(c.lo)).fold(f64::MAX, f64::min);
            let hi = own.iter().map(|c| f(c.hi)).fold(f64::MIN, f64::max);
            (lo as i64 - 2 * STUD, hi as i64 + 2 * STUD)
        };
        let (x, z) = (span(|p| p.x), span(|p| p.z));
        let cells = |(a, b): (i64, i64)| (a - CAVE).div_euclid(CAVE)..=(b + CAVE).div_euclid(CAVE);
        let mut others: Vec<Hollow> = crate::city::hollows(wg.seed, x, z);
        for oz in cells(z) {
            for ox in cells(x) {
                let theirs = dug(wg, ox, oz);
                let apart = |o: &&Hollow| (ox, oz) != (cx, cz) || o.system != system;
                others.extend(theirs.iter().filter(apart).cloned());
            }
        }
        for (mx, mz) in mine_cells(x, z) {
            if let Some(m) = mine(wg, mx, mz).as_ref() {
                others.extend(m.hollows.iter().cloned());
            }
        }
        if own.iter().any(|c| others.iter().any(|o| c.meets(o, level))) {
            continue;
        }
        for c in caves.iter_mut().filter(|c| c.system == system) {
            c.water = Some(level);
        }
    }
}

/// The lava lakes of cell (cx, cz)'s caverns, where nothing else runs into
/// them under the lava for it to pour out by: those are real lava.
pub(super) fn melt(wg: &WorldGen, cx: i64, cz: i64, caves: &mut [Hollow]) {
    for (k, own) in caves.iter_mut().enumerate() {
        let Some(level) = own.lava else { continue };
        let (x, z) = (
            (own.lo.x as i64 - 2 * STUD, own.hi.x as i64 + 2 * STUD),
            (own.lo.z as i64 - 2 * STUD, own.hi.z as i64 + 2 * STUD),
        );
        let cells = |(a, b): (i64, i64)| (a - CAVE).div_euclid(CAVE)..=(b + CAVE).div_euclid(CAVE);
        let clear = |o: &Hollow| {
            // (Water mustn't get at it from over it, either.)
            let to = if o.wet { SEA_LEVEL } else { level as i64 };
            !own.meets(o, to)
        };
        let mut held = crate::city::hollows(wg.seed, x, z).iter().all(clear);
        for oz in cells(z) {
            for ox in cells(x) {
                held = held
                    && dug(wg, ox, oz)
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| (ox, oz, i) != (cx, cz, k))
                        .all(|(_, o)| clear(o));
            }
        }
        for (mx, mz) in mine_cells(x, z) {
            if let Some(m) = mine(wg, mx, mz).as_ref() {
                held = held && m.hollows.iter().all(clear);
            }
        }
        own.molten = held;
    }
}

/// A cavern at `c` with main radii `r`: one to three more lobes round
/// it, a floor cut through at `flat` of the way down, from draws `k..`
/// of `h`.
pub(super) fn cavern(h: u64, k: u64, c: DVec3, r: DVec3, flat: f64, pillars: bool) -> Cavern {
    let mut lobes = [(DVec3::ZERO, r); LOBES];
    let n = 1 + (rnd(h, k) % 3) as usize + 1;
    for (i, lobe) in lobes.iter_mut().enumerate().take(n).skip(1) {
        let d = k + 10 * i as u64;
        let pct = |j: u64, lo: i64, hi: i64| range(h, d + j, lo, hi) as f64 / 100.0;
        let off = DVec3::new(
            r.x * pct(1, -85, 86),
            r.y * pct(2, -20, 30),
            r.z * pct(3, -85, 86),
        );
        let s = DVec3::new(pct(4, 35, 80), pct(5, 45, 90), pct(6, 35, 80));
        *lobe = (off, r * s);
    }
    Cavern {
        c,
        lobes,
        n,
        floor: c.y - r.y * flat,
        seed: rnd(h, k + 99),
        pillars,
    }
}

/// The system a sinkhole's caverns are.
pub(super) const SUNKEN: u64 = 16;
/// How far from its sinkhole one can reach.
pub(super) const SUNKEN_REACH: i64 = 700;

/// What's hollow round sinkhole `s`: its pit (first, as a room: the land
/// itself is dug out there), and the flooded cavern its pool runs on
/// into, if the ground around holds it in.
pub(super) fn sunken(wg: &WorldGen, s: &crate::rivers::Sink) -> Vec<Hollow> {
    let h = mix(s.at.x.to_bits() ^ s.at.y.to_bits().rotate_left(17));
    let out = s.radius * 1.2 + STUD as f64;
    let pit = Hollow::room(
        I64Vec3::new((s.at.x - out) as i64, s.bed(), (s.at.y - out) as i64),
        I64Vec3::new((s.at.x + out) as i64, s.lip, (s.at.y + out) as i64),
        false,
        None,
    );
    let r = DVec3::new(
        range(h, 1, 210, 330) as f64,
        range(h, 2, 100, 135) as f64,
        range(h, 3, 210, 330) as f64,
    );
    // Off to a side, but with all of the pit's pool in it.
    let (dx, dz) = HEADINGS[range(h, 4, 0, 16) as usize];
    let c = DVec3::new(s.at.x + dx * 60.0, s.pool as f64 + 25.0, s.at.y + dz * 60.0);
    let tint = (h >> 20 & 3 == 0).then_some(colour::DARK_BLUE);
    let mut cav = Hollow::cavern(cavern(h, 10, c, r, 0.8, h >> 22 & 1 == 0), tint);
    cav.water = Some(s.pool);
    cav.system = SUNKEN;
    let held = (cav.lo.z as i64..cav.hi.z as i64).step_by(40).all(|z| {
        (cav.lo.x as i64..cav.hi.x as i64).step_by(40).all(|x| {
            let in_pit = DVec2::new(x as f64, z as f64).distance(s.at) < out;
            in_pit || wg.surface_height(x, z) > s.pool + ROOF
        })
    });
    let mut out = vec![pit];
    out.extend(held.then_some(cav));
    out
}

/// Whether the ground over any of `points` is under the sea.
pub(super) fn under_sea(wg: &WorldGen, points: impl IntoIterator<Item = DVec3>) -> bool {
    points
        .into_iter()
        .any(|p| wg.surface_height(p.x as i64, p.z as i64) < SEA_LEVEL)
}

/// The caves of cell (cx, cz), before any have water or lava in them.
pub(super) fn plan_caves(wg: &WorldGen, cx: i64, cz: i64) -> Vec<Hollow> {
    let h = hash2(wg.seed ^ CAVE_SALT, cx, cz);
    let (ox, oz) = (cx * CAVE, cz * CAVE);
    let mut out = network::plan(wg, (cx, cz));
    // Rarely, far down in the deep layers, a great cavern with a lake of
    // lava across its floor: where there are caves for a way down to it.
    if h >> 48 & 7 == 0 && network::hub(wg, cx, cz).is_some() {
        let (x, z) = (
            ox + range(h, 60, 200, CAVE - 200),
            oz + range(h, 61, 200, CAVE - 200),
        );
        let r = DVec3::new(
            range(h, 62, 400, 800) as f64,
            range(h, 63, 220, 340) as f64,
            range(h, 64, 400, 800) as f64,
        );
        let c = DVec3::new(x as f64, range(h, 65, -2700, -2300) as f64, z as f64);
        let mut cav = Hollow::cavern(cavern(h, 300, c, r, 0.85, true), None);
        let level = (c.y - r.y * 0.4) as i64;
        cav.lava = Some(level.div_euclid(PLATE) as f64 * PLATE as f64);
        out.extend(network::to_lava(wg, (cx, cz), &cav));
        out.push(cav);
    }
    // Sinkholes: what would run into one isn't there.
    let near = crate::rivers::sinks(
        wg.seed,
        (ox - 2 * CAVE, ox + 3 * CAVE),
        (oz - 2 * CAVE, oz + 3 * CAVE),
    );
    for s in near {
        let mut hollows = sunken(wg, &s);
        let mut gone: Vec<u64> = Vec::new();
        for c in &out {
            if c.system != 0 && hollows.iter().any(|h| c.meets(h, s.lip)) {
                gone.push(c.system);
            }
        }
        out.retain(|c| !gone.contains(&c.system));
        if (s.at.x as i64).div_euclid(CAVE) == cx && (s.at.y as i64).div_euclid(CAVE) == cz {
            out.extend(hollows.drain(1..));
        }
    }
    // Nor what would run into a road's or a railway's tunnel.
    // (Asked only of the ground they're in: finding roads is slow.)
    let round = |of: fn(&DVec3) -> f64| {
        let lo = out.iter().map(|c| of(&c.lo)).fold(f64::MAX, f64::min);
        let hi = out.iter().map(|c| of(&c.hi)).fold(f64::MIN, f64::max);
        (lo.floor() as i64 - 40, hi.ceil() as i64 + 40)
    };
    let bored = if out.is_empty() {
        Vec::new()
    } else {
        let (x, z) = (round(|p| p.x), round(|p| p.z));
        let mut all = crate::roads::bored(wg.seed, x, z);
        all.extend(crate::railways::bored(wg.seed, x, z));
        all
    };
    if !bored.is_empty() {
        let into = |c: &Hollow| bored.iter().any(|b| c.meets(b, i64::MAX));
        let gone: Vec<u64> = out.iter().filter(|c| into(c)).map(|c| c.system).collect();
        out.retain(|c| !gone.contains(&c.system));
    }
    out
}

/// Whether hollow `h`, open to the sky, would cut into a river's bed or
/// the banks that hold it in (its water's laid still: it wouldn't run in).
pub(super) fn cuts_river(wg: &WorldGen, h: &Hollow) -> bool {
    // Its banks, and a stud beyond.
    let edge = 3 * STUD;
    let studs = |lo: f64, hi: f64| {
        let from = (lo as i64 - edge).div_euclid(STUD) * STUD + STUD / 2;
        (from..hi as i64 + edge).step_by(STUD as usize)
    };
    studs(h.lo.z, h.hi.z).any(|z| {
        studs(h.lo.x, h.hi.x).any(|x| {
            let Some(r) = wg.river(x, z) else {
                return false;
            };
            // Under it, with rock between, is fine.
            let over = || {
                let bed = wg.surface_height(x, z).min(r.level) - ROOF;
                [(0, 0), (edge, 0), (-edge, 0), (0, edge), (0, -edge)]
                    .iter()
                    .filter_map(|&(dx, dz)| h.column((x + dx) as f64, (z + dz) as f64))
                    .any(|(_, top)| top.min(h.hi.y) > bed as f64)
            };
            r.wet() && over()
        })
    })
}

/// Whether hollow `h` of cave cell `cell` keeps within `CAVE` of it: what
/// goes further isn't found by all it reaches.
pub(super) fn found(h: &Hollow, (cx, cz): (i64, i64)) -> bool {
    let within =
        |lo: f64, hi: f64, c: i64| lo > ((c - 1) * CAVE) as f64 && hi < ((c + 2) * CAVE) as f64;
    within(h.lo.x, h.hi.x, cx) && within(h.lo.z, h.hi.z, cz)
}

/// A way from `start` up towards heading (dx, dz) to a cave mouth, the last
/// of it open to the sky: to the first point on a slope of about 1 in 2
/// that's in the open, a little above the ground, and not in a town or
/// under the sea; or none within reach.
pub(super) fn mouth(
    wg: &WorldGen,
    cell: (i64, i64),
    start: DVec3,
    (dx, dz): (f64, f64),
    r: f64,
) -> Option<Vec<Hollow>> {
    const STEP: f64 = 50.0;
    let at = |step: i64| {
        let run = step as f64 * STEP;
        start + DVec3::new(dx * run, run * 0.55, dz * run)
    };
    // The last step so far that's deep enough to have a roof.
    let mut deep = 0;
    for step in 1..=24 {
        let q = at(step);
        let (x, z) = (q.x as i64, q.z as i64);
        let ground = wg.surface_height(x, z);
        if q.y < (ground + r as i64 / 3) as f64 {
            if deep == step - 1 && ground as f64 - q.y > ROOF as f64 + 1.4 * r {
                deep = step;
            }
            continue;
        }
        let wet = ground < SEA_LEVEL + BEACH_HEIGHT;
        let built = crate::towns::at(wg.seed, x, z, true).is_some()
            || crate::roads::covers(wg.seed, (x - 200, x + 200), (z - 200, z + 200))
            || crate::railways::covers(wg.seed, (x - 200, x + 200), (z - 200, z + 200))
            || crate::city::covers(wg.seed, (x - 200, x + 200), (z - 200, z + 200));
        if wet || built {
            return None;
        }
        let seed = mix(start.x.to_bits() ^ q.z.to_bits());
        // Bent where it's deep, off to a side.
        let mut points = vec![start];
        if deep >= 4 {
            let by = range(seed, 1, -110, 111) as f64;
            points.push(at(deep / 2) + DVec3::new(-dz * by, -20.0, dx * by));
        }
        if deep >= 2 {
            points.push(at(deep));
        }
        points.push(q);
        let last = points.len() - 2;
        let ways: Vec<Hollow> = (0..=last)
            .map(|k| {
                let end = if k == last { r * 0.8 } else { r };
                let mut h = Hollow::tube(points[k], points[k + 1], r, end, rnd(seed, k as u64));
                h.roofless = k == last;
                h
            })
            .collect();
        let ok = |h: &Hollow| found(h, cell) && !(h.roofless && cuts_river(wg, h));
        return ways.iter().all(ok).then_some(ways);
    }
    None
}

/// A way up from `start` towards heading (dx, dz) to the seabed: the
/// first point on a slope of about 1 in 2 past the seabed, still under
/// the sea; or none within reach.
pub(super) fn sea_mouth(
    wg: &WorldGen,
    cell: (i64, i64),
    start: DVec3,
    (dx, dz): (f64, f64),
    r: f64,
) -> Option<Hollow> {
    for step in 1..=40 {
        let run = step as f64 * 50.0;
        let q = start + DVec3::new(dx * run, run * 0.55, dz * run);
        let ground = wg.surface_height(q.x as i64, q.z as i64);
        if ground >= SEA_LEVEL {
            return None;
        }
        if q.y > ground as f64 + r / 3.0 {
            // Not under jetties, whose piles stand there.
            let (x, z) = (q.x as i64, q.z as i64);
            let (xs, zs) = ((x - 200, x + 200), (z - 200, z + 200));
            if crate::towns::covers(wg.seed, xs, zs) || crate::city::covers(wg.seed, xs, zs) {
                return None;
            }
            let seed = mix(q.x.to_bits() ^ start.z.to_bits());
            return Some(Hollow::tube(start, q, r, r, seed)).filter(|h| found(h, cell));
        }
    }
    None
}
