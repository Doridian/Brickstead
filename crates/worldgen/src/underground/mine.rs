//! Old mines: a stairway down from a hillside, then corridors.

use super::*;

/// An old mine: a stairway down from a hillside, then corridors.
pub struct Mine {
    pub(super) hollows: Vec<Hollow>,
    /// The stairway's footprint, which structures keep clear of.
    pub(super) entrance: (i64, i64, i64, i64),
    /// Corridors as (x0, z0, x1, z1, floor, along x).
    pub(super) corridors: Vec<(i64, i64, i64, i64, i64, bool)>,
    /// Stair slices as (x0, z0, x1, z1, floor, along x).
    pub(super) steps: Vec<(i64, i64, i64, i64, i64, bool)>,
    /// Dead ends, where chests stand: (x, z) of a 4 × 2 spot, and floor.
    pub(super) ends: Vec<(i64, i64, i64)>,
    pub(super) seed: u64,
}

/// Whether mine cell (mx, mz) is one that might have a mine (cheap).
pub(super) fn may_have_mine(wg: &WorldGen, mx: i64, mz: i64) -> bool {
    (mx, mz) == HOME_MINE || hash2(wg.seed ^ MINE_SALT, mx, mz) % 100 < MINE_CHANCE
}

static MINES: Kept<Arc<Option<Mine>>> = Kept::new(4096);

/// The mine in mine cell (mx, mz), if there is one.
pub fn mine(wg: &WorldGen, mx: i64, mz: i64) -> Arc<Option<Mine>> {
    if !may_have_mine(wg, mx, mz) {
        return Arc::new(None);
    }
    MINES.get((wg.seed, mx, mz), || Arc::new(plan_mine(wg, mx, mz)))
}

impl Mine {
    /// The stairway's footprint.
    pub fn entrance(&self) -> (i64, i64, i64, i64) {
        self.entrance
    }

    /// The middle of the cavern the mine broke into, if it did.
    pub fn cavern(&self) -> Option<DVec3> {
        self.hollows.iter().find_map(|h| match &h.kind {
            Kind::Cavern(c) => Some(c.c),
            _ => None,
        })
    }

    /// Points along the mine, a corridor's middle and dead end each.
    pub fn places(&self) -> Vec<(i64, i64)> {
        self.corridors
            .iter()
            .flat_map(|&(x0, z0, x1, z1, _, _)| {
                [((x0 + x1) / 2, (z0 + z1) / 2), (x0, z0), (x1, z1)]
            })
            .collect()
    }
}

/// The floor rectangle `from..from + len` studs along `dir` of a corridor
/// whose start edge is centred on (x, z).
pub(super) fn rect(x: i64, z: i64, dir: (i64, i64), from: i64, len: i64) -> (i64, i64, i64, i64) {
    let half = WIDE / 2 * STUD;
    let (a, b) = (from * STUD, (from + len) * STUD);
    match dir {
        (1, 0) => (x + a, z - half, x + b, z + half),
        (-1, 0) => (x - b, z - half, x - a, z + half),
        (0, 1) => (x - half, z + a, x + half, z + b),
        _ => (x - half, z - b, x + half, z - a),
    }
}

/// The mine in mine cell (mx, mz), if there is one.
pub(super) fn plan_mine(wg: &WorldGen, mx: i64, mz: i64) -> Option<Mine> {
    let h = hash2(wg.seed ^ MINE_SALT, mx, mz);
    // The mine by the origin tries harder to find a place.
    let tries = if (mx, mz) == HOME_MINE { 24 } else { 1 };
    (0..tries).find_map(|t| try_mine(wg, mx, mz, if t == 0 { h } else { rnd(h, 1000 + t) }))
}

pub(super) fn try_mine(wg: &WorldGen, mx: i64, mz: i64, h: u64) -> Option<Mine> {
    let (ox, oz) = (mx * MINE, mz * MINE);
    let snap = |v: i64| v.div_euclid(STUD) * STUD;
    let (ex, ez) = (
        snap(ox + range(h, 1, 700, MINE - 700)),
        snap(oz + range(h, 2, 700, MINE - 700)),
    );
    let ground = wg.surface_height(ex, ez);
    if ground < SEA_LEVEL + BEACH_HEIGHT {
        return None;
    }
    // Dig into the hill: towards the highest ground nearby.
    let dirs = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let dir = *dirs
        .iter()
        .max_by_key(|(dx, dz)| wg.surface_height(ex + dx * 300, ez + dz * 300))
        .expect("four directions");
    let lowest = (-6..=6)
        .flat_map(|j| (-6..=6).map(move |i| (i, j)))
        .map(|(i, j)| wg.surface_height(ex + i * 200, ez + j * 200))
        .min()
        .expect("samples");
    let top = (ground - PLATE).div_euclid(COURSE) * COURSE;
    let floor = (lowest - MINE_DEPTH).div_euclid(COURSE) * COURSE;
    if floor >= top {
        return None;
    }
    let inside = |(x0, z0, x1, z1): (i64, i64, i64, i64)| {
        x0 >= ox + 100 && z0 >= oz + 100 && x1 <= ox + MINE - 100 && z1 <= oz + MINE - 100
    };
    let mut m = Mine {
        hollows: Vec::new(),
        entrance: (0, 0, 0, 0),
        corridors: Vec::new(),
        steps: Vec::new(),
        ends: Vec::new(),
        seed: h,
    };
    // The stairway: one course down every two studs.
    let n = (top - floor) / COURSE;
    let along_x = dir.1 == 0;
    let whole = rect(ex, ez, dir, 0, 2 * n);
    if !inside(whole) {
        return None;
    }
    m.entrance = whole;
    // Not into a river: the way in is open to the sky all along.
    let way = |y: i64| I64Vec3::new(whole.0, y, whole.1);
    let way = Hollow::room(
        way(floor),
        I64Vec3::new(whole.2, top + 4 * COURSE, whole.3),
        true,
        None,
    );
    if cuts_river(wg, &way) {
        return None;
    }
    // Nor anywhere near a sinkhole.
    let sinks = |near: i64| {
        crate::rivers::sinks(
            wg.seed,
            (ox - near, ox + MINE + near),
            (oz - near, oz + MINE + near),
        )
    };
    if !sinks(600).is_empty() {
        return None;
    }
    // Not into a town or a city, nor through a road.
    let round = (
        (whole.0 - 200, whole.2 + 200),
        (whole.1 - 200, whole.3 + 200),
    );
    if crate::towns::covers(wg.seed, round.0, round.1)
        || crate::city::covers(wg.seed, round.0, round.1)
        || crate::roads::covers(wg.seed, round.0, round.1)
        || crate::railways::covers(wg.seed, round.0, round.1)
    {
        return None;
    }
    for k in 0..n {
        let (x0, z0, x1, z1) = rect(ex, ez, dir, 2 * k, 2);
        let y = top - k * COURSE;
        m.steps.push((x0, z0, x1, z1, y, along_x));
        // Open to the sky above the step, so the way in is a cutting.
        m.hollows.push(Hollow::room(
            I64Vec3::new(x0, y, z0),
            I64Vec3::new(x1, y + TALL.max(top + 4 * COURSE - y), z1),
            true,
            None,
        ));
    }
    // The main corridor carries on, and branches leave it to both sides.
    let start = 2 * n;
    let mut len = range(h, 3, 40, 100);
    while len > 10 && !inside(rect(ex, ez, dir, start, len)) {
        len -= 10;
    }
    if len <= 10 {
        return None;
    }
    let corridor = |m: &mut Mine, r: (i64, i64, i64, i64), along_x: bool| {
        m.corridors.push((r.0, r.1, r.2, r.3, floor, along_x));
        m.hollows.push(Hollow::room(
            I64Vec3::new(r.0, floor, r.1),
            I64Vec3::new(r.2, floor + TALL, r.3),
            false,
            None,
        ));
    };
    corridor(&mut m, rect(ex, ez, dir, start, len), along_x);
    let (dx, dz) = dir;
    let end = (
        ex + dx * (start + len) * STUD,
        ez + dz * (start + len) * STUD,
    );
    m.ends.push(chest_spot(end, dir, floor));
    let mut ends = vec![(end, dir)];
    for b in 0..range(h, 4, 1, 4) {
        let at = start + range(h, 10 + b as u64, 4, len - WIDE / 2);
        let side = if rnd(h, 20 + b as u64) & 1 == 0 {
            (-dz, dx)
        } else {
            (dz, -dx)
        };
        let (cx, cz) = (ex + dx * at * STUD, ez + dz * at * STUD);
        let mut blen = range(h, 30 + b as u64, 20, 70);
        while blen > 8 && !inside(rect(cx, cz, side, WIDE / 2, blen)) {
            blen -= 8;
        }
        if blen <= 8 {
            continue;
        }
        corridor(&mut m, rect(cx, cz, side, WIDE / 2, blen), side.1 == 0);
        let bend = (
            cx + side.0 * (WIDE / 2 + blen) * STUD,
            cz + side.1 * (WIDE / 2 + blen) * STUD,
        );
        m.ends.push(chest_spot(bend, side, floor));
        ends.push((bend, side));
    }
    // Half the mines (and the one by the origin) broke into a crystal
    // cavern at one of their dead ends.
    if (mx, mz) == HOME_MINE || h >> 50 & 1 == 0 {
        let ((x, z), d) = ends[(rnd(h, 60) % ends.len() as u64) as usize];
        let r = DVec3::new(260.0, 130.0, 260.0);
        let c = DVec3::new(
            (x + d.0 * 240) as f64,
            (floor + 90) as f64,
            (z + d.1 * 240) as f64,
        );
        let tint = if h >> 52 & 1 == 0 {
            colour::PURPLE
        } else {
            colour::DARK_BLUE
        };
        // Its floor level with the corridor's.
        let cav = cavern(h, 400, c, r, 90.0 / r.y, rnd(h, 53).is_multiple_of(2));
        m.hollows.push(Hollow::cavern(cav, Some(tint)));
    }
    // Nor into the flooded cavern of one further off.
    let into = |s: &crate::rivers::Sink| {
        let theirs = sunken(wg, s);
        (m.hollows.iter()).any(|h| theirs.iter().any(|o| h.meets(o, s.lip)))
    };
    if sinks(MINE_REACH + SUNKEN_REACH).iter().any(into) {
        return None;
    }
    // Nor into a road's or a railway's tunnel.
    let near = MINE_REACH;
    let (x, z) = ((ox - near, ox + MINE + near), (oz - near, oz + MINE + near));
    let mut bored = crate::roads::bored(wg.seed, x, z);
    bored.extend(crate::railways::bored(wg.seed, x, z));
    if (m.hollows.iter()).any(|h| bored.iter().any(|b| h.meets(b, i64::MAX))) {
        return None;
    }
    Some(m)
}

/// Where a 4 × 2 chest goes at the dead end (x, z) of a corridor heading
/// `dir`: against the end wall, in the middle.
pub(super) fn chest_spot((x, z): (i64, i64), dir: (i64, i64), floor: i64) -> (i64, i64, i64) {
    match dir {
        (1, 0) => (x - 4 * STUD, z - STUD, floor),
        (-1, 0) => (x, z - STUD, floor),
        (0, 1) => (x - 2 * STUD, z - 2 * STUD, floor),
        _ => (x - 2 * STUD, z, floor),
    }
}

/// How far past its cell a mine can reach (its cavern, beyond a dead end
/// near the cell's edge).
pub(super) const MINE_REACH: i64 = 600;

/// The mine cells whose mines can reach into an area.
pub(super) fn mine_cells(x: (i64, i64), z: (i64, i64)) -> impl Iterator<Item = (i64, i64)> {
    let r = MINE_REACH;
    let (mx0, mx1) = ((x.0 - r).div_euclid(MINE), (x.1 - 1 + r).div_euclid(MINE));
    let (mz0, mz1) = ((z.0 - r).div_euclid(MINE), (z.1 - 1 + r).div_euclid(MINE));
    (mz0..=mz1).flat_map(move |mz| (mx0..=mx1).map(move |mx| (mx, mz)))
}
