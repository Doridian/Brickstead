//! Which towns are joined by road, and which roads reach a place.

use super::*;

type Found = Arc<Vec<Arc<Option<Road>>>>;

// (Those of a town's cell are kept by where it is, twice as far apart along
// x, with the freeway from there in between.)
static ROADS: Kept<Arc<Option<Road>>> = Kept::new(4096);
static DRAFTS: Kept<Arc<Draft>> = Kept::new(1 << 13);
static ENDS: Kept<End> = Kept::new(1 << 13);
/// The roads that can reach each town cell asked about lately.
static NEAR: Kept<Found> = Kept::new(4096);
thread_local! {
    static LAST_NEAR: Latest<Found> = const { Latest::new() };
}

fn key(seed: u64, tx: i64, tz: i64, city: bool) -> Key {
    (seed, 2 * tx + city as i64, tz)
}

/// Towns are joined to towns at most this many town cells away.
const REACH: i64 = 3;

/// Where roads that can reach town cell (tx, tz) start: (cell, whether
/// it's the freeway from there).
fn sources(seed: u64, tx: i64, tz: i64) -> impl Iterator<Item = (i64, i64, bool)> {
    // A road runs from its first town to one up to `REACH` cells further
    // on in x, and as far either way in z, staying in the cells between.
    (tz - REACH..=tz + REACH)
        .flat_map(move |sz| (tx - REACH..=tx).map(move |sx| (sx, sz)))
        .filter(move |&(sx, sz)| towns::may_have_town(seed, sx, sz))
        .flat_map(|(sx, sz)| [false, true].map(|city| (sx, sz, city)))
}

/// Every road that can reach town cell (tx, tz).
pub(super) fn roads_of_cell(seed: u64, tx: i64, tz: i64) -> Found {
    NEAR.get_near(&LAST_NEAR, (seed, tx, tz), || {
        Arc::new(find_roads(seed, tx, tz))
    })
}

fn find_roads(seed: u64, tx: i64, tz: i64) -> Vec<Arc<Option<Road>>> {
    let (x0, z0) = (tx * TOWN, tz * TOWN);
    let mut found = Vec::new();
    for (sx, sz, city) in sources(seed, tx, tz) {
        let r = road(seed, sx, sz, city);
        if let Some(road) = r.as_ref() {
            let (bx0, bx1, bz0, bz1) = road.bounds();
            if bx0 < x0 + TOWN && bx1 > x0 && bz0 < z0 + TOWN && bz1 > z0 {
                found.push(r.clone());
            }
        }
    }
    found.sort_by_key(|r| r.as_ref().as_ref().map(|r| r.class));
    found
}

/// Every road that can reach a point (x, z).
pub(super) fn roads_at(seed: u64, x: i64, z: i64) -> Found {
    roads_of_cell(seed, x.div_euclid(TOWN), z.div_euclid(TOWN))
}

/// The road from the town in cell (tx, tz) to the nearest town ahead of
/// it (further on in x, or in the same column further on in z), or with
/// `city` to the nearest ahead that a freeway joins it to; if it's worth building
/// and doesn't run through another town.
pub(super) fn road(seed: u64, tx: i64, tz: i64, city: bool) -> Arc<Option<Road>> {
    ROADS.get(key(seed, tx, tz, city), || {
        let draft = draft(seed, tx, tz, city);
        let bored = draft.road.as_ref().as_ref();
        match &draft.plain {
            Some(plain) if bored.is_some_and(|r| crossed(seed, r)) => plain.clone(),
            _ => draft.road.clone(),
        }
    })
}

/// Whether a freeway joins these: cities to each other, and to the
/// harbours and paved towns round them (most cities are too far from the
/// next for a road of their own there).
pub(super) fn by_freeway(a: Kind, b: Kind) -> bool {
    let busy = |k| matches!(k, Kind::City | Kind::Harbour | Kind::Station | Kind::Resort);
    (a == Kind::City && busy(b)) || (b == Kind::City && busy(a))
}

/// The town in cell (tx, tz), or where roads come into the city there.
type End = Arc<Option<(Town, [bool; 2])>>;

pub(super) fn end(seed: u64, tx: i64, tz: i64) -> End {
    if !towns::may_have_town(seed, tx, tz) {
        return Arc::new(None);
    }
    ENDS.get((seed, tx, tz), || {
        let town = towns::town(seed, tx, tz);
        Arc::new(match town.as_ref() {
            Some(t) => Some((t.clone(), [true; 2])),
            None => crate::city::gate(seed, tx * TOWN, tz * TOWN, TOWN),
        })
    })
}

/// Whether two ends are of one city: no need of a road between.
fn one_city(seed: u64, a: (i64, i64), b: (i64, i64)) -> bool {
    (1..4).all(|k| {
        let at = |a: i64, b: i64| (a + (b - a) * k / 4) as f64;
        crate::city::urban(seed, at(a.0, b.0), at(a.1, b.1)) > 0.0
    })
}

/// A road as planned from its towns alone, and if it has tunnels, what it
/// is without, should another road be in their way.
#[derive(Default)]
pub(super) struct Draft {
    pub(super) road: Arc<Option<Road>>,
    pub(super) plain: Option<Arc<Option<Road>>>,
}

pub(super) fn draft(seed: u64, tx: i64, tz: i64, city: bool) -> Arc<Draft> {
    DRAFTS.get(key(seed, tx, tz, city), || {
        Arc::new(find_road(seed, tx, tz, city).unwrap_or_default())
    })
}

/// Whether any other road, as it may turn out, is in the way of `road`'s
/// tunnels.
pub(super) fn crossed(seed: u64, road: &Road) -> bool {
    let cells = |(a, b): (i64, i64)| a.div_euclid(TOWN)..=(b - 1).div_euclid(TOWN);
    road.tunnels.iter().any(|t| {
        let (x, z) = t.ground(BANK + Class::Freeway.width() * STUD / 2);
        cells(z).any(|tz| {
            cells(x).any(|tx| {
                sources(seed, tx, tz).any(|(sx, sz, city)| {
                    let other = draft(seed, sx, sz, city);
                    let ways = [Some(&other.road), other.plain.as_ref()];
                    ways.into_iter()
                        .flatten()
                        .filter_map(|r| r.as_ref().as_ref())
                        // (Not itself: no two roads join the same towns.)
                        .filter(|r| r.ends != road.ends)
                        .any(|r| r.meets(t))
                })
            })
        })
    })
}

fn find_road(seed: u64, tx: i64, tz: i64, city: bool) -> Option<Draft> {
    let a = end(seed, tx, tz);
    let (a, ways_a) = a.as_ref().as_ref()?;
    let pa = middle(a);
    let mut best: Option<(i64, End)> = None;
    for dx in 0..=REACH {
        for dz in -REACH..=REACH {
            if dx == 0 && dz <= 0 {
                continue;
            }
            let b = end(seed, tx + dx, tz + dz);
            let Some((t, _)) = b.as_ref() else { continue };
            if city && !by_freeway(a.kind, t.kind) {
                continue;
            }
            let pb = middle(t);
            if (a.kind, t.kind) == (Kind::City, Kind::City) && one_city(seed, pa, pb) {
                continue;
            }
            let d = (pb.0 - pa.0).pow(2) + (pb.1 - pa.1).pow(2);
            if best.as_ref().is_none_or(|(e, _)| d < *e) {
                best = Some((d, b.clone()));
            }
        }
    }
    let (_, b) = best?;
    let (b, ways_b) = b.as_ref().as_ref().expect("a town");
    // Where a freeway goes, that does.
    if !city && by_freeway(a.kind, b.kind) {
        return None;
    }
    // (Both ways are looked at once at most, and mostly only the first.)
    let surveys = [true, false].map(|x_first| (x_first, std::cell::OnceCell::new()));
    let way = |bored: bool| {
        let plan = |x_first: bool| {
            let (x_first, survey) = &surveys[!x_first as usize];
            let survey = survey.get_or_init(|| route::survey(seed, a, b, *x_first));
            plan(seed, (a, b), survey.as_ref()?, bored)
        };
        // (Into a city only the way its boulevard there goes.)
        let x_first = (ways_a[0] && ways_b[1]).then(|| plan(true)).flatten();
        x_first.or_else(|| (ways_a[1] && ways_b[0]).then(|| plan(false)).flatten())
    };
    let road = way(true);
    let plain = road
        .as_ref()
        .is_some_and(|r| !r.tunnels.is_empty())
        .then(|| Arc::new(way(false)));
    Some(Draft {
        road: Arc::new(road),
        plain,
    })
}

/// Where roads come in to town `t`: at which sides (low z, high z, low x,
/// high x), and where along them their middles are. That's by the side's
/// middle, or some way off if a road had to keep clear of something.
pub(crate) fn arrivals(seed: u64, t: &Town) -> Vec<(usize, i64)> {
    let mut found = Vec::new();
    let (mx, mz) = middle(t);
    let near = |a: i64, b: i64| (a - b).abs() <= 2 * STUD;
    for r in roads_at(seed, mx, mz).iter() {
        let Some(r) = r.as_ref() else { continue };
        if !r.ends.contains(&(t.x0, t.z0, t.size)) {
            continue;
        }
        for l in &r.legs {
            // Across the side it comes in at: its own line, `at`.
            let (lo_edge, hi_edge, across) = if l.along_x {
                (t.x0, t.x0 + t.size, (t.z0..t.z0 + t.size).contains(&l.at))
            } else {
                (t.z0, t.z0 + t.size, (t.x0..t.x0 + t.size).contains(&l.at))
            };
            if !across {
                continue;
            }
            let k = if l.along_x { 2 } else { 0 };
            if near(l.hi + STUD, lo_edge) {
                found.push((k, l.at));
            }
            if near(l.lo, hi_edge) {
                found.push((k + 1, l.at));
            }
        }
    }
    found
}

/// Which sides of town `t` roads come in at (see [`arrivals`]).
pub(crate) fn sides_reached(seed: u64, t: &Town) -> [bool; 4] {
    let mut sides = [false; 4];
    for (side, _) in arrivals(seed, t) {
        sides[side] = true;
    }
    sides
}

/// The middle of a town, on the stud grid.
pub(super) fn middle(t: &Town) -> (i64, i64) {
    let m = |v: i64| v.div_euclid(2 * STUD) * 2 * STUD;
    (m(t.x0 + t.size / 2), m(t.z0 + t.size / 2))
}

pub(super) fn inside(t: &Town, x: i64, z: i64) -> bool {
    (t.x0..t.x0 + t.size).contains(&x) && (t.z0..t.z0 + t.size).contains(&z)
}

/// Whether any town but `a` and `b` is in x0..x1, z0..z1.
pub(super) fn blocked(
    seed: u64,
    a: &Town,
    b: &Town,
    (x0, x1, z0, z1): (i64, i64, i64, i64),
) -> bool {
    if crate::volcano::covers(seed, (x0, x1), (z0, z1), 0) {
        return true;
    }
    for tz in (z0 - TOWN).div_euclid(TOWN)..=(z1 + TOWN).div_euclid(TOWN) {
        for tx in (x0 - TOWN).div_euclid(TOWN)..=(x1 + TOWN).div_euclid(TOWN) {
            let t = towns::town(seed, tx, tz);
            if let Some(t) = t.as_ref()
                && (t.x0, t.z0) != (a.x0, a.z0)
                && (t.x0, t.z0) != (b.x0, b.z0)
                && t.x0 < x1
                && t.x0 + t.size > x0
                && t.z0 < z1
                && t.z0 + t.size > z0
            {
                return true;
            }
        }
    }
    false
}
