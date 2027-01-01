//! What the roads are to another way across the land (a railway's): where it
//! crosses them, and where they're in it.

use super::*;

/// A road right across a way: where along it, and how far to either side of
/// there it reaches and how high it is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crossed {
    pub at: i64,
    pub half: i64,
    pub h: i64,
}

/// The roads that the line along x (or z) at `at` crosses between `lo` and
/// `hi`. None if there's one in its way: along it nearer than `room`, or one
/// it would cross within `room` of its end, its corner, a bridge or a tunnel
/// of it.
pub(crate) fn crossings(
    seed: u64,
    (along_x, at): (bool, i64),
    (lo, hi): (i64, i64),
    room: i64,
) -> Option<Vec<Crossed>> {
    let (along, across) = ((lo - room, hi + room), (at - room, at + room));
    let (x, z) = if along_x {
        (along, across)
    } else {
        (across, along)
    };
    let mut out = Vec::new();
    for r in roads_in(seed, x, z) {
        let road = r.as_ref().as_ref().expect("only roads");
        for l in &road.legs {
            if l.along_x == along_x {
                let beside = (l.at - at).abs() < room + road.deck_half();
                if beside && l.lo < hi + room && l.hi > lo - room {
                    return None;
                }
                continue;
            }
            if !(lo..hi).contains(&l.at) || at < l.lo - room || at > l.hi + room {
                continue;
            }
            if at < l.lo + room || at > l.hi - room {
                return None;
            }
            let s = l.s0 + (at - l.from).abs();
            let near = |s0: i64, s1: i64| s0 < s + room && s1 > s - room;
            if road.bridges.iter().any(|b| near(b.s0, b.s1))
                || road.tunnels.iter().any(|t| near(t.s0, t.s1))
            {
                return None;
            }
            let round = (-3..=3).map(|k| road.height(s + k * STEP));
            out.push(Crossed {
                at: l.at,
                half: road.half(),
                h: round.max().expect("some"),
            });
        }
    }
    out.sort_by_key(|c| (c.at, c.h));
    Some(out)
}

/// Whether any road, or a tunnel of one, is in x.0..x.1, z.0..z.1.
pub(crate) fn any_in(seed: u64, x: (i64, i64), z: (i64, i64)) -> bool {
    roads_in(seed, x, z).iter().any(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let half = road.deck_half();
        road.legs.iter().any(|l| {
            let (along, across) = if l.along_x { (x, z) } else { (z, x) };
            l.lo < along.1 && l.hi > along.0 && l.at - half < across.1 && l.at + half > across.0
        })
    })
}
