//! The way one road takes: its legs, how high it runs, its bridges and
//! tunnels.

use std::cell::OnceCell;

use super::*;

/// Which way a road goes, before anything is known of its heights.
struct Way {
    legs: Vec<Leg>,
    /// The middles of the towns at its ends, and where it turns.
    ends: [(i64, i64); 2],
    corner: (i64, i64),
    /// Where it meets each end's ground (a square: its corner and side), and
    /// how high that is.
    meets: [(i64, i64, i64, i64); 2],
    /// From where to where along it it's out of any city it runs into.
    open: (i64, i64),
    /// How long it is, middle to middle.
    total: i64,
}

/// The way from `a` to `b`, along x first or z first.
fn way(seed: u64, a: &Town, b: &Town, x_first: bool) -> Option<Way> {
    let (pa, pb) = (middle(a), middle(b));
    let corner = if x_first { (pb.0, pa.1) } else { (pa.0, pb.1) };
    let mut legs = Vec::new();
    let mut s = 0;
    let mut meets = [a, b].map(|t| (t.x0, t.z0, t.size, t.ground));
    let mut open = (0, i64::MAX);
    for (p, q) in [(pa, corner), (corner, pb)] {
        let along_x = p.1 == q.1 && p.0 != q.0;
        if p == q {
            continue;
        }
        let (from, to, at) = if along_x {
            (p.0, q.0, p.1)
        } else {
            (p.1, q.1, p.0)
        };
        let len = (to - from).abs();
        // Clip off what's inside either town, walking it in steps of a
        // stud: what's left is one stretch (the towns are at its ends).
        let dir = (to - from).signum();
        let point = |t: i64| if along_x { (t, at) } else { (at, t) };
        // In a city its boulevard takes over, up to where that ends.
        let leave = |from: i64, dir: i64| crate::city::leave(seed, point(from), along_x, dir, len);
        if p == pa && a.kind == Kind::City {
            let (off, ground) = leave(from, dir)?;
            let (x, z) = point(from + dir * off);
            (meets[0], open.0) = ((x, z, 0, ground), s + off);
        }
        if q == pb && b.kind == Kind::City {
            let (off, ground) = leave(to, -dir)?;
            let (x, z) = point(to - dir * off);
            (meets[1], open.1) = ((x, z, 0, ground), s + len - off);
        }
        let outside = |t: i64| {
            let (x, z) = point(t);
            let along = s + (t - from).abs();
            !inside(a, x, z) && !inside(b, x, z) && (open.0..open.1).contains(&along)
        };
        let ts: Vec<i64> = (0..=len / STUD)
            .map(|k| from + dir * k * STUD)
            .filter(|&t| outside(t))
            .collect();
        if let (Some(&f), Some(&l)) = (ts.first(), ts.last()) {
            legs.push(Leg {
                along_x,
                at,
                lo: f.min(l),
                hi: f.max(l),
                s0: s + (f - from).abs(),
                from: f,
            });
        }
        s += len;
    }
    if legs.is_empty() {
        return None;
    }
    Some(Way {
        legs,
        ends: [pa, pb],
        corner,
        meets,
        open,
        total: s,
    })
}

/// Whether nothing's in the way of `legs`: no city, dock or other town.
fn clear_of_all(seed: u64, (a, b): (&Town, &Town), legs: &[Leg], open: (i64, i64)) -> bool {
    // No road through a city, or right by one.
    let room = Class::Freeway.width() * STUD;
    let clear = legs.iter().all(|l| {
        (l.lo..=l.hi).step_by(8 * STUD as usize).all(|t| {
            let along = l.s0 + (t - l.from).abs();
            let by_end = along < open.0 + room || along > open.1.saturating_sub(room);
            let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
            by_end || crate::city::clear(seed, x, z, room)
        })
    });
    if !clear {
        return false;
    }
    // Nor into a harbour town from the sea, over its jetties.
    let over_docks = legs.iter().any(|l| {
        [l.lo, l.hi].into_iter().any(|t| {
            let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
            a.at_sea(x, z) || b.at_sea(x, z)
        })
    });
    if over_docks {
        return false;
    }
    let r = (Class::Freeway.width() * STUD) / 2 + BANK;
    let through = legs.iter().any(|l| {
        let b_ = if l.along_x {
            (l.lo - r, l.hi + r, l.at - r, l.at + r)
        } else {
            (l.at - r, l.at + r, l.lo - r, l.hi + r)
        };
        blocked(seed, a, b, b_)
    });
    !through
}

/// The heights along a road, a step apart: the land's smoothed, kept above
/// the sea, and easing to each town's own ground at its ends.
fn eased(
    raw: &[i64],
    meets: &[(i64, i64, i64, i64); 2],
    at: impl Fn(i64) -> (i64, i64),
) -> Vec<i64> {
    let w = (SMOOTH / STEP) as usize;
    (0..raw.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(w), (i + w).min(raw.len() - 1));
            let avg = raw[lo..=hi].iter().sum::<i64>() / (hi - lo + 1) as i64;
            let h = avg.max(SEA_LEVEL + COURSE);
            // Meet each town at its own ground, easing away from it.
            let (x, z) = at(i as i64 * STEP);
            let (d, ground) = meets
                .iter()
                .map(|&(x0, z0, size, ground)| {
                    let dx = (x0 - x).max(x - (x0 + size)).max(0);
                    let dz = (z0 - z).max(z - (z0 + size)).max(0);
                    (dx.max(dz), ground)
                })
                .min()
                .expect("two towns");
            let k = (d as f64 / SMOOTH as f64).min(1.0);
            let k = k * k * (3.0 - 2.0 * k);
            (ground as f64 + (h - ground) as f64 * k).floor() as i64
        })
        .collect()
}

/// The land along the way a road may go.
pub(super) struct Survey {
    class: Class,
    way: Way,
    x_first: bool,
    /// How high the land is, every `STEP` along it.
    raw: Vec<i64>,
    /// How high the banks are of the river it crosses there, once asked for.
    rivers: OnceCell<Vec<Option<i64>>>,
}

impl Way {
    /// How far along it turns.
    fn turn(&self) -> i64 {
        let [pa, _] = self.ends;
        (self.corner.0 - pa.0).abs() + (self.corner.1 - pa.1).abs()
    }

    /// The point `d` units along it.
    fn at(&self, d: i64) -> (i64, i64) {
        let ([pa, pb], first) = (self.ends, self.turn());
        let d = d.clamp(0, self.total);
        let (p, q, d) = if d <= first {
            (pa, self.corner, d)
        } else {
            (self.corner, pb, d - first)
        };
        (
            p.0 + (q.0 - p.0).signum() * d,
            p.1 + (q.1 - p.1).signum() * d,
        )
    }
}

/// The land from `a` to `b`, along x first (or z first); none if no road goes
/// there.
pub(super) fn survey(seed: u64, a: &Town, b: &Town, x_first: bool) -> Option<Survey> {
    let paved = |k: Kind| matches!(k, Kind::Station | Kind::Resort | Kind::Airstrip);
    let class = match (a.kind, b.kind) {
        (p, q) if by_freeway(p, q) => Class::Freeway,
        (Kind::City, _) | (_, Kind::City) => Class::Road,
        (p, q) if paved(p) && paved(q) => Class::Road,
        _ => Class::Lane,
    };
    let way = way(seed, a, b, x_first)?;
    if !clear_of_all(seed, (a, b), &way.legs, way.open) {
        return None;
    }
    // Heights along the whole L.
    let raw: Vec<i64> = (0..=way.total / STEP + 1)
        .map(|k| {
            let (x, z) = way.at(k * STEP);
            land(seed, x, z)
        })
        .collect();
    if sea_in_the_way(&raw, |k| {
        let (x, z) = way.at(k as i64 * STEP);
        inside(a, x, z) || inside(b, x, z)
    }) {
        return None;
    }
    Some(Survey {
        class,
        way,
        x_first,
        raw,
        rivers: OnceCell::new(),
    })
}

impl Survey {
    /// Where it crosses a river, how high its banks are. (For that the rivers
    /// all along it are planned, which takes longer than all else about it:
    /// ask when nothing else is in the way.)
    fn rivers(&self, seed: u64) -> &[Option<i64>] {
        let (way, n) = (&self.way, self.raw.len() as i64);
        self.rivers.get_or_init(|| {
            (0..n)
                .map(|i| {
                    let (x, z) = way.at(i * STEP);
                    let away = (way.open.0..way.open.1).contains(&(i * STEP));
                    if !away || towns::at(seed, x, z, true).is_some_and(|t| t.is_some()) {
                        return None;
                    }
                    crate::rivers::at(seed, x as f64, z as f64)
                        .filter(|r| r.off < r.width + STEP as f64)
                        .map(|r| r.bank)
                })
                .collect()
        })
    }
}

/// Whether a road over land with the heights `raw` would need a bridge over
/// too much sea, or too deep, whatever else there is: see [`bridges`].
pub(super) fn sea_in_the_way(raw: &[i64], in_town: impl Fn(usize) -> bool) -> bool {
    let mut wide = 0;
    (0..raw.len()).any(|k| {
        let sea = raw[k] < SEA_LEVEL && !in_town(k);
        wide = if sea { wide + STEP } else { 0 };
        sea && (wide > MAX_SPAN || raw[k] < DEEPEST)
    })
}

/// A road from `a` to `b` the way that was surveyed, with tunnels through
/// hills if `bored`.
pub(super) fn plan(
    seed: u64,
    (a, b): (&Town, &Town),
    survey: &Survey,
    bored: bool,
) -> Option<Road> {
    let Survey {
        class,
        way,
        x_first,
        raw,
        ..
    } = survey;
    let (class, x_first) = (*class, *x_first);
    let (at, turn) = (|d: i64| way.at(d), way.turn());
    // Smoothed, and kept above the sea.
    let mut heights = eased(raw, &way.meets, at);
    let in_town = |k: usize| {
        let (x, z) = at(k as i64 * STEP);
        inside(a, x, z) || inside(b, x, z)
    };
    let mut bores = Vec::new();
    // Where tunnels can be: clear of the towns and their edges, and of the
    // corner.
    let mut free: Vec<bool> = (0..raw.len())
        .map(|k| {
            let s = k as i64 * STEP;
            let (x, z) = at(s);
            let apart = |t: &Town| {
                let dx = (t.x0 - x).max(x - (t.x0 + t.size));
                let dz = (t.z0 - z).max(z - (t.z0 + t.size));
                dx.max(dz) > towns::FALL.max(SMOOTH) + STEP
            };
            let round = class.width() * STUD / 2 + BANK + 2 * STEP;
            let out = round + STEP;
            // (Nor by a city, whose streets lie as they do.)
            bored
                && (s - turn).abs() > round
                && apart(a)
                && apart(b)
                && !crate::city::covers(seed, (x - out, x + out), (z - out, z + out))
        })
        .collect();
    let deep = |k: usize, h: i64| {
        let s = k as i64 * STEP;
        // (A sinkhole's cavern reaches this far.)
        const FAR: i64 = 800;
        let (x, z) = at(s);
        if k.is_multiple_of(4)
            && !crate::rivers::sinks(seed, (x - FAR, x + FAR), (z - FAR, z + FAR)).is_empty()
        {
            return false;
        }
        let out = class.width() * STUD / 2 + 4 * STUD;
        [s, s + STEP / 2].into_iter().all(|s| {
            let (x, z) = at(s);
            let along_x = (s < turn) == x_first;
            [-out, -out / 2, 0, out / 2, out].into_iter().all(|p| {
                let (x, z) = if along_x { (x, z + p) } else { (x + p, z) };
                // (On a hillside a corner of it may show.)
                let shows = if p.abs() == out { 2 * COURSE } else { 0 };
                solid(seed, x, z) >= h - shows
            })
        })
    };
    let own = heights.clone();
    let bridges = loop {
        heights.clone_from(&own);
        if free.contains(&true) {
            bores = tunnels::bore(raw, &mut heights, STEP, class, &free, deep);
        }
        let inside_hill = |k: usize| bores.iter().any(|b: &tunnels::Bore| b.covers(k));
        if (0..raw.len()).any(|k| raw[k] - heights[k] > MAX_CUT && !inside_hill(k)) {
            return None;
        }
        let level = heights.clone();
        // (If it can't be without the rivers, it can't be with them.)
        let dry = vec![None; raw.len()];
        bridges(raw, &dry, &mut level.clone(), turn, in_town)?;
        let rivers = survey.rivers(seed);
        // (A river over a tunnel runs on as it is.)
        let crossed: Vec<Option<i64>> = (0..raw.len())
            .map(|k| rivers[k].filter(|_| !inside_hill(k)))
            .collect();
        let bridges = bridges(raw, &crossed, &mut heights, turn, in_town)?;
        // No tunnel where a bridge's way up would be.
        let mut spoilt = false;
        for k in 0..raw.len() {
            if inside_hill(k) && heights[k] != level[k] {
                free[k] = false;
                spoilt = true;
            }
        }
        if !spoilt {
            break bridges;
        }
    };
    // Up a cliff, or from one bridge to another far above it: no road goes
    // there.
    let on = |k: usize| {
        let s = k as i64 * STEP;
        (way.legs.iter()).any(|l| (l.s0..=l.s0 + l.hi - l.lo).contains(&s))
    };
    if (1..heights.len())
        .any(|k| (on(k) || on(k - 1)) && (heights[k] - heights[k - 1]).abs() > STEEPEST)
    {
        return None;
    }
    let mut road = Road {
        class,
        legs: way.legs.clone(),
        heights,
        ends: [(a.x0, a.z0, a.size), (b.x0, b.z0, b.size)],
        corner: way.corner,
        bridges,
        tunnels: Vec::new(),
    };
    for b in &bores {
        let ends = [b.first, b.last].map(|k| road.locate(k as i64 * STEP));
        let [Some((l, t0)), Some((_, t1))] = ends else {
            continue;
        };
        let tunnel = Tunnel::new(
            class,
            (l.along_x, l.at),
            (t0.min(t1), t0.max(t1)),
            |t| l.s0 + (t - l.from).abs(),
            |s| road.height(s),
        );
        road.tunnels.extend(tunnel);
    }
    Some(road)
}

/// The deepest water a bridge can stand in.
const DEEPEST: i64 = SEA_LEVEL - 24 * COURSE;

/// Bridges along a road with the land's heights `raw`, the levels of the
/// `rivers` it crosses and its own
/// `heights` (every `STEP`), which are raised to each deck and ramp up to
/// it; `turn` is how far along the road turns its corner, and `in_town`
/// says which samples are in a town. None if the road would need too long
/// a bridge, one over too deep water, or more bridge than road.
pub(super) fn bridges(
    raw: &[i64],
    rivers: &[Option<i64>],
    heights: &mut [i64],
    turn: i64,
    in_town: impl Fn(usize) -> bool,
) -> Option<Vec<Bridge>> {
    let n = raw.len();
    // Water, or ground well below the road.
    let low: Vec<bool> = (0..n)
        .map(|i| {
            let deep = raw[i] < SEA_LEVEL || raw[i] < heights[i] - 5 * COURSE;
            !in_town(i) && (deep || rivers[i].is_some())
        })
        .collect();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut total = 0;
    while i < n {
        if !low[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && low[j + 1] {
            j += 1;
        }
        let len = (j - i + 1) as i64 * STEP;
        let deepest = raw[i..=j].iter().min().copied().unwrap_or(0);
        if len > MAX_SPAN || deepest < DEEPEST {
            return None;
        }
        total += len;
        // From the dry samples either side.
        let (a, b) = (i.saturating_sub(1), (j + 1).min(n - 1));
        let river = rivers[i..=j].iter().flatten().max();
        let h = heights[a]
            .max(heights[b])
            .max(river.map_or(SEA_LEVEL, |&r| r + COURSE) + 3 * COURSE);
        let h = (h + PLATE - 1).div_euclid(PLATE) * PLATE;
        spans.push((a, b, h));
        i = j + 1;
    }
    if total * 2 > n as i64 * STEP {
        return None;
    }
    // Ramps up to each deck, 1 in 3, then the decks themselves.
    for &(a, b, h) in &spans {
        for d in 1..=(3 * 16 * COURSE / STEP) as usize {
            let rise = h - d as i64 * STEP / 3;
            for k in [a.checked_sub(d), Some(b + d).filter(|&k| k < n)]
                .into_iter()
                .flatten()
            {
                if !in_town(k) {
                    heights[k] = heights[k].max(rise);
                }
            }
        }
    }
    for &(a, b, h) in &spans {
        heights[a..=b].iter_mut().for_each(|v| *v = h);
    }
    Some(
        spans
            .into_iter()
            .map(|(a, b, h)| {
                let (s0, s1) = (a as i64 * STEP, b as i64 * STEP);
                let len = s1 - s0;
                // A suspension bridge's towers need it to run straight.
                let straight = turn <= s0 || turn >= s1;
                let style = if len < ARCHED {
                    Style::Beam
                } else if len < SUSPENDED || !straight {
                    Style::Arch
                } else {
                    Style::Suspension
                };
                Bridge { s0, s1, h, style }
            })
            .collect(),
    )
}
