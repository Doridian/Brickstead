//! How caves hang together. Where there are caves at all, each cave cell has
//! a hub, where galleries from its neighbours' hubs meet: often a hall. Some
//! have ways up into the open, some a second hub further down, with
//! galleries of its own.
//!
//! A hub follows from its cell alone, and a gallery from the two it joins;
//! the cell with the lower coordinates plans it. So each cell's part can be
//! worked out without the others', and yet they meet.

use super::*;

const HUB_SALT: u64 = 0xca7e_0000_0000_0034;

/// The systems a cell's caves are, for `Hollow::system`: water stands as
/// high all through one, and one goes as a whole if anything's in its way.
pub(super) const HALL: u64 = 1;
/// (Two for each of the storeys.)
const GALLERY: u64 = 2;
const DESCENT: u64 = 6;
const TO_LAVA: u64 = 7;
const FISSURE: u64 = 8;
const MOUTH: u64 = 9;

/// How far under a gallery's middle its floor is, by its radius.
const FLOOR_AT: f64 = 0.62;
/// How wide galleries are where they meet.
const MEETING: f64 = 48.0;
/// No hub's lower than this: down there are the lava caverns.
const LOWEST: i64 = -1900;

/// Where the galleries of a cell meet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hub {
    pub at: DVec3,
    h: u64,
    /// Whether it's under the sea, and so all that's joined to it.
    pub wet: bool,
    /// The middle radii of the hall round it, if there's one.
    hall: Option<DVec3>,
    /// The one further down, if there is.
    pub lower: Option<DVec3>,
}

/// The hub of cave cell (cx, cz), if there are caves there: in patches a few
/// cells across, so that they make systems with an end.
pub(super) fn hub(wg: &WorldGen, cx: i64, cz: i64) -> Option<Hub> {
    static HUBS: Kept<Option<Hub>> = Kept::new(1 << 14);
    HUBS.get((wg.seed, cx, cz), || {
        let h = hash2(wg.seed ^ HUB_SALT, cx, cz);
        let patch = gradient2(
            wg.seed ^ HUB_SALT,
            cx as f64 / 3.7 + 0.31,
            cz as f64 / 3.7 + 0.57,
        );
        if patch + range(h, 1, -18, 19) as f64 / 100.0 < -0.06 {
            return None;
        }
        let (x, z) = (
            cx * CAVE + range(h, 2, 300, CAVE - 300),
            cz * CAVE + range(h, 3, 300, CAVE - 300),
        );
        let ground = wg.surface_height(x, z);
        let wet = ground < SEA_LEVEL;
        let hall = chance(h, 4, 45).then(|| {
            DVec3::new(
                range(h, 5, 160, 380) as f64,
                range(h, 6, 90, 170) as f64,
                range(h, 7, 160, 380) as f64,
            )
        });
        let depth = match hall {
            Some(r) => 330 + r.y as i64 + range(h, 8, 0, 250),
            None => range(h, 8, 280, 680),
        };
        let y = (ground - depth).max(LOWEST);
        // (Where that's not deep enough for a hall there's none.)
        let hall = hall.filter(|r| (ground - y) as f64 > 1.7 * r.y + ROOF as f64);
        let at = DVec3::new(x as f64, y as f64, z as f64);
        let mut hub = Hub {
            at,
            h,
            wet,
            hall,
            lower: None,
        };
        if chance(h, 9, 40) && y > LOWEST + 500 {
            hub.lower = hub.down().last().copied();
        }
        Some(hub)
    })
}

impl Hub {
    /// The way down to its lower one: round and round, as steep as one can
    /// walk.
    fn down(&self) -> Vec<DVec3> {
        winding(
            self.at,
            range(self.h, 10, 0, 16) as usize,
            range(self.h, 11, 3, 6),
        )
    }

    /// The hub of one of the storeys.
    fn on(&self, storey: u64) -> Option<DVec3> {
        if storey == 0 {
            Some(self.at)
        } else {
            self.lower
        }
    }
}

/// So many stretches down from `p`, turning all the way.
fn winding(mut p: DVec3, heading: usize, n: i64) -> Vec<DVec3> {
    let mut out = vec![p];
    for k in 0..n as usize {
        let (dx, dz) = HEADINGS[(heading + 2 * k) % 16];
        p += DVec3::new(dx * 140.0, -115.0, dz * 140.0);
        out.push(p);
    }
    out
}

/// Tunnels along `points`, `radii` wide there.
fn tubes(points: &[DVec3], radii: &[f64], h: u64, system: u64) -> Vec<Hollow> {
    let ends = |p: DVec3, r: f64| p.y - r * FLOOR_AT;
    let last = points.len() - 1;
    let brim = ends(points[0], radii[0]).min(ends(points[last], radii[last]));
    (0..last)
        .map(|k| {
            let seed = rnd(h, 900 + k as u64);
            let mut t = Hollow::tube(points[k], points[k + 1], radii[k], radii[k + 1], seed);
            t.system = system;
            t.brim = brim;
            t
        })
        .collect()
}

/// A gallery from `a` to `b`: it swings from side to side, goes up and down,
/// is narrow here and wide there, and keeps well under the ground.
fn gallery(wg: &WorldGen, h: u64, a: DVec3, b: DVec3, system: u64) -> Vec<Hollow> {
    let flat = DVec3::new(b.x - a.x, 0.0, b.z - a.z);
    let long = flat.length().max(1.0);
    let side = DVec3::new(-flat.z, 0.0, flat.x) / long;
    let n = ((long / 135.0).ceil() as usize).max(2);
    // A big swing one way, or one way and then the other, and little ones.
    let swing = range(h, 1, -230, 231) as f64;
    let twice = chance(h, 2, 50);
    // Some sag, and hold water; some rise.
    let sag = match rnd(h, 3) % 5 {
        0 | 1 => range(h, 4, 90, 190) as f64,
        2 => -range(h, 4, 40, 120) as f64,
        _ => 0.0,
    };
    let squeeze = chance(h, 5, 35).then(|| range(h, 6, 1, n as i64) as usize);
    let mut points = Vec::with_capacity(n + 1);
    let mut radii = Vec::with_capacity(n + 1);
    for k in 0..=n {
        let t = k as f64 / n as f64;
        // (Nothing at both ends, and one in the middle.)
        let bow = 4.0 * t * (1.0 - t);
        let sway = if twice {
            bow * (1.0 - 2.0 * t) * 1.6
        } else {
            bow
        };
        let inner = k > 0 && k < n;
        let jog = |j: u64, by: i64| {
            if inner {
                range(h, j + 10 * k as u64, -by, by + 1) as f64
            } else {
                0.0
            }
        };
        let mut p = a.lerp(b, t) + side * (swing * sway + jog(101, 45));
        p.y += jog(102, 35) - sag * bow;
        let r = match squeeze {
            _ if !inner => MEETING,
            Some(at) if at == k => range(h, 7, 28, 34) as f64,
            _ => range(h, 103 + 10 * k as u64, 40, 86) as f64,
        };
        if inner {
            let ground = wg.surface_height(p.x as i64, p.z as i64);
            p.y = p.y.min(ground as f64 - cover(r));
        }
        points.push(p);
        radii.push(r);
    }
    // Down to where it can dive under a valley no steeper than one can walk.
    for k in 1..n {
        points[k].y = points[k]
            .y
            .min(points[k - 1].y + rise(points[k - 1], points[k]));
    }
    for k in (1..n).rev() {
        points[k].y = points[k]
            .y
            .min(points[k + 1].y + rise(points[k + 1], points[k]));
    }
    tubes(&points, &radii, h, system)
}

/// How deep the middle of a tunnel has to be for all of it to have a roof.
fn cover(r: f64) -> f64 {
    ROOF as f64 + r * (1.0 + hollow::TUBE_WOBBLE) + 12.0
}

/// The most a way from `a` to `b` goes up.
fn rise(a: DVec3, b: DVec3) -> f64 {
    0.85 * DVec2::new(b.x - a.x, b.z - a.z).length()
}

/// Whether the ground over any of `caves` is under the sea, or only of
/// some of them.
fn seas_over(wg: &WorldGen, caves: &[Hollow]) -> (bool, bool) {
    let wet = |p: DVec3| under_sea(wg, [p]);
    let mut over = caves.iter().flat_map(|c| match &c.kind {
        &Kind::Tube { a, b, .. } => vec![a, b],
        Kind::Cavern(c) => c.lobes[..c.n].iter().map(|&(o, _)| c.c + o).collect(),
        _ => vec![c.top_point()],
    });
    let first = over.next().is_some_and(wet);
    (first, over.any(|p| wet(p) != first))
}

/// All that cell (cx, cz) plans of the network, before what's in its way is
/// taken out.
pub(super) fn plan(wg: &WorldGen, (cx, cz): (i64, i64)) -> Vec<Hollow> {
    let Some(hub) = hub(wg, cx, cz) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    out.extend(hall(wg, &hub));
    // What's all under the sea or all under land, as its hub is: water
    // stands to the sea's level in the first, and mustn't by the second.
    let keep = |mut new: Vec<Hollow>, out: &mut Vec<Hollow>| {
        let (sea, both) = seas_over(wg, &new);
        let ok = hub.wet || !(sea || both);
        if ok {
            new.iter_mut().for_each(|t| t.wet = hub.wet);
            out.extend(new);
        }
        ok
    };
    let mut met = false;
    for (k, (dx, dz)) in [(1, 0), (0, 1)].into_iter().enumerate() {
        let k = k as u64;
        let Some(next) = self::hub(wg, cx + dx, cz + dz).filter(|n| n.wet == hub.wet) else {
            continue;
        };
        for storey in 0..2 {
            let g = rnd(hub.h, 20 + 2 * storey + k);
            let (Some(a), Some(b)) = (hub.on(storey), next.on(storey)) else {
                continue;
            };
            let system = GALLERY + 2 * storey + k;
            if !chance(g, 1, 82) || !keep(gallery(wg, rnd(g, 2), a, b, system), &mut out) {
                continue;
            }
            met |= storey == 0;
            // Now and then a second way, or one that goes off to nowhere.
            if chance(g, 3, 16) {
                keep(gallery(wg, rnd(g, 4), a, b, system), &mut out);
            } else if chance(g, 5, 22) {
                let from = out.iter().rev().find_map(|t| match t.kind {
                    Kind::Tube { b, .. } if t.system == system && b.distance(a) > 400.0 => Some(b),
                    _ => None,
                });
                let brim = out.last().map_or(f64::MAX, |t| t.brim);
                keep(
                    from.map_or(Vec::new(), |p| stub(wg, g, p, system, brim)),
                    &mut out,
                );
            }
        }
    }
    // (A neighbour's gallery may come to it too.)
    let comes = |dx: i64, dz: i64, k: u64| {
        self::hub(wg, cx + dx, cz + dz)
            .is_some_and(|n| n.wet == hub.wet && chance(rnd(n.h, 20 + k), 1, 82))
    };
    let joined = met || comes(-1, 0, 0) || comes(0, -1, 1);
    if hub.lower.is_some() {
        let down = hub.down();
        let mut radii: Vec<f64> = (0..down.len() as u64)
            .map(|k| range(hub.h, 30 + k, 42, 64) as f64)
            .collect();
        *radii.last_mut().expect("a way down") = MEETING;
        keep(tubes(&down, &radii, rnd(hub.h, 31), DESCENT), &mut out);
    }
    if joined || hub.hall.is_some() || hub.lower.is_some() {
        out.extend(way_out(wg, (cx, cz), &hub));
    }
    if chance(hub.h, 40, 45) {
        keep(vec![fissure(&hub, &out)], &mut out);
    }
    out
}

/// The hall round `hub`: a quarter of them (all of them in magical woods)
/// full of crystals, and some with their floor so far down that a lake can
/// stand in it under the ways out.
fn hall(wg: &WorldGen, hub: &Hub) -> Option<Hollow> {
    let (h, r) = (hub.h, hub.hall?);
    let sunk = if chance(h, 50, 35) { 0.35 * r.y } else { 0.0 };
    let floor = hub.at.y - MEETING * FLOOR_AT - sunk;
    // (Its middle so that it's cut `flat` of the way down.)
    let flat = 0.55;
    let c = DVec3::new(hub.at.x, floor + r.y * flat, hub.at.z);
    let magic = wg.biome(c.x as i64, c.z as i64) == crate::Biome::Magical;
    let shade = if chance(h, 51, 50) {
        colour::PURPLE
    } else {
        colour::DARK_BLUE
    };
    let tint = (magic || chance(h, 52, 25)).then_some(shade);
    let mut hall = Hollow::cavern(cavern(h, 200, c, r, flat, chance(h, 53, 50)), tint);
    hall.system = HALL;
    hall.wet = hub.wet;
    hall.brim = hub.at.y - MEETING * FLOOR_AT;
    let (_, both) = seas_over(wg, std::slice::from_ref(&hall));
    (hub.wet || !both).then_some(hall)
}

/// A side way that ends blind, from `p` in a gallery.
fn stub(wg: &WorldGen, g: u64, p: DVec3, system: u64, brim: f64) -> Vec<Hollow> {
    let heading = range(g, 60, 0, 16) as usize;
    let mut points = vec![p];
    let mut radii = vec![40.0];
    for k in 0..range(g, 61, 2, 4) as u64 {
        let (dx, dz) = HEADINGS[(heading + range(g, 62 + k, 0, 3) as usize) % 16];
        let r = range(g, 66 + k, 30, 56) as f64;
        let mut q = points[k as usize] + DVec3::new(dx * 120.0, 0.0, dz * 120.0);
        let ground = wg.surface_height(q.x as i64, q.z as i64) as f64;
        q.y = (q.y + range(g, 70 + k, -60, 40) as f64).min(ground - cover(r));
        points.push(q);
        radii.push(r);
    }
    let mut out = tubes(&points, &radii, rnd(g, 63), system);
    out.iter_mut().for_each(|t| t.brim = brim);
    out
}

/// A tall crack in the rock, across one of the galleries or by the hub.
fn fissure(hub: &Hub, caves: &[Hollow]) -> Hollow {
    let h = hub.h;
    let along: Vec<DVec3> = (caves.iter())
        .filter(|t| (GALLERY..DESCENT).contains(&t.system))
        .filter_map(|t| match t.kind {
            Kind::Tube { b, .. } => Some(b),
            _ => None,
        })
        .collect();
    let mid = if along.is_empty() {
        hub.at
    } else {
        along[range(h, 41, 0, along.len() as i64) as usize]
    };
    let height = range(h, 42, 120, 320) as f64;
    let (dx, dz) = HEADINGS[range(h, 43, 0, 16) as usize];
    let len = range(h, 44, 300, 750) as f64;
    let dir = DVec3::new(dx, 0.0, dz);
    // More of it over the gallery than under it: down there one's stuck.
    let up = height * range(h, 45, 20, 70) as f64 / 100.0;
    let a = mid - dir * (len / 2.0) + DVec3::Y * up;
    let half = range(h, 46, 12, 26) as f64;
    let mut f = Hollow::fissure(a, dir, len, half, height, rnd(h, 47));
    f.system = FISSURE;
    f.brim = mid.y - 60.0;
    f
}

/// A way up from `hub` to the open, or to the sea from one that's under it:
/// most have one, if there's somewhere for it to come out. From far down it
/// winds up first.
fn way_out(wg: &WorldGen, cell: (i64, i64), hub: &Hub) -> Vec<Hollow> {
    if !chance(hub.h, 80, 65) {
        return Vec::new();
    }
    let first = range(hub.h, 81, 0, 16) as usize;
    let r = range(hub.h, 82, 42, 74) as f64;
    let deep = wg.surface_height(hub.at.x as i64, hub.at.z as i64) as f64 - hub.at.y;
    let n = (((deep - 400.0) / 115.0) as i64).clamp(0, 5);
    for turn in [0, 5, 11] {
        let heading = (first + turn) % 16;
        let up: Vec<DVec3> = (winding(DVec3::ZERO, heading, n).iter())
            .map(|&p| hub.at + DVec3::new(p.x, -p.y, p.z))
            .collect();
        let from = *up.last().expect("where it starts");
        let mut all = if n > 0 {
            tubes(&up, &vec![r; up.len()], rnd(hub.h, 83), MOUTH)
        } else {
            Vec::new()
        };
        let roofed = |t: &Hollow| match t.kind {
            Kind::Tube { b, .. } => {
                let ground = wg.surface_height(b.x as i64, b.z as i64);
                b.y < ground as f64 - cover(r) && (ground < SEA_LEVEL) == hub.wet
            }
            _ => true,
        };
        if !all.iter().all(roofed) {
            continue;
        }
        let way = HEADINGS[(heading + 2 * n as usize) % 16];
        let last = if hub.wet {
            sea_mouth(wg, cell, from, way, r).map(|m| vec![m])
        } else {
            mouth(wg, cell, from, way, r)
        };
        let Some(last) = last else { continue };
        all.extend(last);
        for t in &mut all {
            t.system = MOUTH;
            t.wet = hub.wet;
            t.brim = f64::MIN;
        }
        return all;
    }
    Vec::new()
}

/// A way down to the lava cavern `deep` from the lowest that cell (cx, cz)
/// has: it comes out over the lake.
pub(super) fn to_lava(wg: &WorldGen, (cx, cz): (i64, i64), deep: &Hollow) -> Vec<Hollow> {
    let (Some(hub), Kind::Cavern(c), Some(lake)) = (hub(wg, cx, cz), &deep.kind, deep.lava) else {
        return Vec::new();
    };
    if hub.wet {
        return Vec::new();
    }
    let from = hub.lower.unwrap_or(hub.at);
    let to = lake + 75.0;
    let n = ((from.y - to) / 115.0).floor() as i64;
    if n < 1 {
        return Vec::new();
    }
    let h = rnd(hub.h, 90);
    let mut points = winding(from, range(h, 1, 0, 16) as usize, n);
    // The last of the way's level, to well inside.
    let end = *points.last().expect("a way down");
    let in_there = DVec3::new(c.c.x, to, c.c.z);
    let way = (in_there - end).with_y(0.0);
    let steps = (way.length() / 150.0).ceil().max(1.0);
    points.extend((1..=steps as i64).map(|k| (end + way * (k as f64 / steps)).with_y(to)));
    let inside = points.iter().position(|&p| deep.contains(p));
    points.truncate(inside.map_or(points.len(), |k| k + 1));
    let radii: Vec<f64> = (0..points.len() as u64)
        .map(|k| range(h, 10 + k, 40, 62) as f64)
        .collect();
    let mut out = tubes(&points, &radii, rnd(h, 2), TO_LAVA);
    // (Nothing stands in it: it's all steep, or by the lava.)
    out.iter_mut().for_each(|t| t.brim = f64::MIN);
    let dry = seas_over(wg, &out) == (false, false);
    let own = out.iter().all(|t| found(t, (cx, cz)));
    if dry && own { out } else { Vec::new() }
}
