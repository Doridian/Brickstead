//! How high a railway runs: of all the ways to lay its pieces level, up and
//! down (a ramp begins and ends with a piece that eases into it), the one
//! that costs least in banks, cuttings, bridges and tunnels.

use std::collections::HashMap;

use super::*;
use crate::roads::{self, Class};
use crate::{biome, rivers, towns, tunnels};

/// The most it's banked up and cut into the land: further up there's a
/// bridge, further down a tunnel, or no way.
const FILL: i64 = 7 * COURSE;
const CUT: i64 = 24 * COURSE;
/// The same where there has to be ground: at stations.
const YARD: i64 = 13 * COURSE;
/// The tallest bridge.
const TALL: i64 = 75 * COURSE;
/// The way through over a road's tiles, its lamps and who drives there, and
/// what's over that up to the bottom of the track.
const CLEAR: i64 = 11 * COURSE;
const OVER: i64 = PLATE + CLEAR + DECK;
/// The same over the sea and a river's banks.
const DRY: i64 = 3 * COURSE + DECK;
/// Heights are so many units apart: what a piece up to a ramp climbs.
const RISE: i64 = brickstead_common::rail::EASE as i64;
/// What a bridge costs, going into a tunnel and each piece in one, and each
/// piece that climbs.
const BRIDGE: i64 = 110;
const PORTAL: i64 = 300;
const BORED: i64 = 90;
const CLIMB: i64 = 30;
/// Tunnels are at least this many pieces long.
const SHORTEST: usize = 3;
const NEVER: i64 = i64::MAX / 4;

/// What's known of the land under a piece.
#[derive(Clone, Copy)]
struct Under {
    /// The lowest and highest ground, and the least of it that's solid up
    /// to its top.
    lo: i64,
    hi: i64,
    solid: i64,
    /// The lowest a bridge over a road or water here may be: there has to be
    /// one.
    over: Option<i64>,
    /// Whether a pier may stand in the middle.
    pier: bool,
    /// Whether it has to be level (a bend, a short piece, by a station), lie
    /// on the ground (by a station), and may be in a tunnel.
    level: bool,
    grounded: bool,
    free: bool,
}

/// How a piece goes on from the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Go {
    Level,
    Tunnel,
    Foot,
    Ramp,
    Head,
    /// The same gone along from their ends.
    DownHead,
    DownRamp,
    DownFoot,
}

impl Go {
    const ALL: [Go; 8] = [
        Go::Level,
        Go::Tunnel,
        Go::Foot,
        Go::Ramp,
        Go::Head,
        Go::DownHead,
        Go::DownRamp,
        Go::DownFoot,
    ];

    /// How many `RISE` it goes up.
    fn up(self) -> i64 {
        match self {
            Go::Level | Go::Tunnel => 0,
            Go::Foot | Go::Head => 1,
            Go::Ramp => 2,
            Go::DownHead | Go::DownFoot => -1,
            Go::DownRamp => -2,
        }
    }

    /// Whether it begins level, and what it may come after.
    fn after(self, o: Go) -> bool {
        match self {
            Go::Tunnel => matches!(o, Go::Tunnel | Go::Level),
            Go::Level => matches!(o, Go::Tunnel | Go::Level | Go::Head | Go::DownFoot),
            Go::Foot | Go::DownHead => matches!(o, Go::Level | Go::Head | Go::DownFoot),
            Go::Ramp | Go::Head => matches!(o, Go::Foot | Go::Ramp),
            Go::DownRamp | Go::DownFoot => matches!(o, Go::DownHead | Go::DownRamp),
        }
    }

    fn rail(self) -> Option<Rail> {
        match self {
            Go::Level | Go::Tunnel => None,
            Go::Foot | Go::DownFoot => Some(Rail::Foot),
            Go::Ramp | Go::DownRamp => Some(Rail::Ramp),
            Go::Head | Go::DownHead => Some(Rail::Head),
        }
    }
}

/// The line over `track`, or about where it can't go on.
pub(super) fn line(seed: u64, track: &[Part], seen: &mut Seen) -> Result<Line, (i64, i64)> {
    let mut under = seen.survey(seed, track)?;
    // (Each round bars a stretch from being a tunnel, or is the last.)
    loop {
        let (base, goes) = climb(track, &under)?;
        let parts = lay(track, &under, base, &goes);
        let mut tunnels = Vec::new();
        let mut sound = true;
        let mut k = 0;
        while k < parts.len() {
            let n = parts[k..].iter().take_while(|p| p.on == On::Tunnel).count();
            if n == 0 {
                k += 1;
                continue;
            }
            match bore(seed, &parts[k..k + n]) {
                Some(t) => tunnels.push(t),
                None => {
                    under[k..k + n].iter_mut().for_each(|u| u.free = false);
                    sound = false;
                }
            }
            k += n;
        }
        if sound {
            return Ok(whole(parts, tunnels));
        }
    }
}

fn whole(parts: Vec<Part>, tunnels: Vec<Tunnel>) -> Line {
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    let end = Rect::of(last.at, last.dir, (LONG, LONG), (0, 0));
    let stations = [
        Station::new(first.at, first.dir, first.y),
        Station::new((end.x.0, end.z.0), (last.dir + 2) % 4, last.y),
    ];
    let all = parts.iter().map(Part::ground);
    let all = all.chain(stations.iter().map(Station::ground));
    let bounds = all.reduce(Rect::with).expect("some track");
    Line {
        parts,
        tunnels,
        stations,
        // (And the fronts of tunnels, and banks.)
        bounds: bounds.grown(BANK + 20 * STUD),
    }
}

/// The tunnel that `parts`, all in a row, are in, if it can be.
fn bore(seed: u64, parts: &[Part]) -> Option<Tunnel> {
    if parts.len() < SHORTEST {
        return None;
    }
    let all = parts.iter().map(Part::bed).reduce(Rect::with)?;
    let p = parts[0];
    let along_x = step(p.dir).0 != 0;
    let (at, along) = if along_x {
        (p.at.1, all.x)
    } else {
        (p.at.0, all.z)
    };
    // (A sinkhole's cavern reaches this far.)
    let far = all.grown(800);
    if !rivers::sinks(seed, far.x, far.z).is_empty() {
        return None;
    }
    let floor = p.y - PLATE;
    Tunnel::new(Class::Rail, (along_x, at), along, |t| t, |_| floor)
}

/// How high the land is at (x, z), with towns and roads and a river's bed,
/// and how far up it's solid.
fn ground(seed: u64, x: i64, z: i64) -> (i64, i64) {
    let (xf, zf) = (x as f64, z as f64);
    let natural = biome::natural_relief(seed, xf, zf);
    let land = towns::flatten(seed, xf, zf, natural.height).floor() as i64;
    let land = roads::adjust(seed, x, z, land);
    let bed = rivers::shape(seed, xf, zf, land).map_or(land, |(bed, _)| bed.min(land));
    let solid = (natural.carve).map_or(bed, |(from, _)| bed.min(from.floor() as i64));
    (bed, solid)
}

/// What's known of the land under pieces that were looked at, by where they
/// are and whether they're by a station: most ways tried are much alike.
#[derive(Default)]
pub(super) struct Seen(HashMap<((i64, i64), u8, Rail, bool), Under>);

impl Seen {
    fn survey(&mut self, seed: u64, track: &[Part]) -> Result<Vec<Under>, (i64, i64)> {
        let n = track.len();
        let long = |k: usize| track.get(k).is_some_and(|p| p.rail == Rail::Straight);
        (0..n)
            .map(|k| {
                let p = &track[k];
                let by_station = k < station::PARTS || k + station::PARTS >= n;
                let key = (p.at, p.dir, p.rail, by_station);
                let mut under = match self.0.get(&key) {
                    Some(u) => *u,
                    None => {
                        let u = look(seed, p, by_station).ok_or(p.at)?;
                        self.0.insert(key, u);
                        u
                    }
                };
                under.free = !by_station && (k - 1..=k + 1).all(long);
                Ok(under)
            })
            .collect()
    }
}

/// What's under `p`. None if a road's in its way.
fn look(seed: u64, p: &Part, by_station: bool) -> Option<Under> {
    let bend = p.rail == Rail::Wide;
    let wide = if by_station { 160 } else { 95 };
    let (along, across) = if bend {
        (WIDE + HALF, (-WIDE, HALF))
    } else {
        (p.long(), (-wide, wide))
    };
    let steps = |lo: i64, hi: i64, n: i64| (0..=n).map(move |i| lo + (hi - lo) * i / n);
    let mut u = Under {
        lo: i64::MAX,
        hi: i64::MIN,
        solid: i64::MAX,
        over: None,
        pier: p.rail != Rail::Short,
        level: p.rail != Rail::Straight || by_station,
        grounded: by_station,
        free: false,
    };
    let mut over = |h: i64| u.over = u.over.max(Some(h));
    for t in steps(0, along - 1, if bend { 6 } else { along / 40 }) {
        for a in steps(across.0, across.1, if bend { 6 } else { 4 }) {
            let at = Rect::of(p.at, p.dir, (t, t), (a, a));
            let (x, z) = (at.x.0, at.z.0);
            let (h, solid) = ground(seed, x, z);
            (u.lo, u.hi) = (u.lo.min(h), u.hi.max(h));
            u.solid = u.solid.min(solid);
            if h < SEA_LEVEL + COURSE {
                over(SEA_LEVEL + DRY);
            }
            let river = rivers::at(seed, x as f64, z as f64);
            if let Some(r) = river.filter(|r| r.off < r.width + 60.0) {
                over(r.bank.max(r.level) + DRY);
            }
        }
    }
    if bend {
        return Some(u);
    }
    let bed = p.bed();
    let (line, along) = if step(p.dir).0 != 0 {
        ((true, p.at.1), bed.x)
    } else {
        ((false, p.at.0), bed.z)
    };
    // (Wide of the widest's edge: what's beside it, too.)
    const BY: i64 = 90;
    for c in roads::crossings(seed, line, (along.0 - BY, along.1 + BY), 300)? {
        if c.at - c.half - 20 < along.1 && c.at + c.half + 20 > along.0 {
            over(c.h + OVER);
            u.pier = false;
            u.level = true;
        }
    }
    Some(u)
}

impl Under {
    /// What a piece lies on here that begins or ends at `y` at its lowest and
    /// goes up by `rise` from there, and what that costs.
    fn lies(&self, y: i64, rise: i64) -> Option<(On, i64)> {
        let (cut, fill) = (self.hi - y + PLATE, y + rise - PLATE - self.lo);
        if cut > CUT {
            return None;
        }
        let most = if self.grounded { YARD } else { FILL };
        if self.over.is_none() && fill <= most {
            return Some((On::Ground, fill.max(0) + cut.max(0) / 2));
        }
        let high = y - self.lo;
        let low = self.over.is_some_and(|over| y < over);
        if self.grounded || low || high > TALL {
            return None;
        }
        let pier = self.pier;
        Some((On::Bridge { pier }, BRIDGE + high.max(0) / 8 + cut.max(0)))
    }

    /// Whether a tunnel fits with its track at `y`.
    fn holds(&self, y: i64) -> bool {
        self.free && self.over.is_none() && self.solid >= y - PLATE + tunnels::needed(Class::Rail)
    }

    fn cost(&self, go: Go, y: i64) -> Option<i64> {
        match go {
            Go::Tunnel => self.holds(y).then_some(BORED),
            Go::Level => Some(self.lies(y, 0)?.1),
            _ if self.level => None,
            _ => {
                let rise = go.up().abs() * RISE;
                Some(self.lies(y, rise)?.1 + CLIMB)
            }
        }
    }

    /// Whether a tunnel may come right before or after it, at `y`.
    fn leads_in(&self, y: i64) -> bool {
        matches!(self.lies(y, 0), Some((On::Ground, _)))
    }
}

/// How high the first piece lies, and how each goes on.
fn climb(track: &[Part], under: &[Under]) -> Result<(i64, Vec<Go>), (i64, i64)> {
    let first = &under[..station::PARTS];
    let mean = |f: fn(&Under) -> i64| first.iter().map(f).sum::<i64>() / first.len() as i64;
    let base = ((mean(|u| u.lo) + mean(|u| u.hi)) / 2).div_euclid(PLATE) * PLATE + PLATE;
    // Heights from the lowest to the highest there's any use in.
    let low = under.iter().map(|u| u.lo).min().unwrap_or(base).min(base) - 4 * RISE;
    let high = under.iter().map(|u| u.hi.max(u.over.unwrap_or(u.hi))).max();
    let high = high.unwrap_or(base).max(base) + 6 * RISE;
    let (down, n) = ((base - low) / RISE + 1, (high - low) / RISE + 2);
    let y = |q: i64| base + (q - down) * RISE;
    let at = |q: i64, go: Go| 8 * q as usize + go as usize;
    // What it costs to get to the end of a piece at each height, and how the
    // one before it went.
    let mut cost = vec![NEVER; 8 * n as usize];
    cost[at(down, Go::Level)] = 0;
    let mut came: Vec<Vec<u8>> = Vec::with_capacity(under.len());
    for (k, u) in under.iter().enumerate() {
        let mut next = vec![NEVER; cost.len()];
        let mut from = vec![0; cost.len()];
        for q in 0..n {
            if (0..8).all(|g| cost[8 * q as usize + g] >= NEVER) {
                continue;
            }
            for go in Go::ALL {
                let to = q + go.up();
                if !(0..n).contains(&to) {
                    continue;
                }
                let Some(own) = u.cost(go, y(q.min(to))) else {
                    continue;
                };
                for before in Go::ALL.into_iter().filter(|&b| go.after(b)) {
                    let had = cost[at(q, before)];
                    if had >= NEVER {
                        continue;
                    }
                    // In and out of tunnels from what's on the ground.
                    let portal = (go == Go::Tunnel) != (before == Go::Tunnel);
                    if portal {
                        let open = if go == Go::Tunnel { k - 1 } else { k };
                        if !under[open].leads_in(y(q)) {
                            continue;
                        }
                    }
                    let all = had + own + if portal { PORTAL } else { 0 };
                    if all < next[at(to, go)] {
                        next[at(to, go)] = all;
                        from[at(to, go)] = before as u8;
                    }
                }
            }
        }
        if next.iter().all(|&c| c >= NEVER) {
            return Err(track[k].at);
        }
        cost = next;
        came.push(from);
    }
    let end = (0..n).min_by_key(|&q| cost[at(q, Go::Level)]);
    let mut q = end.filter(|&q| cost[at(q, Go::Level)] < NEVER);
    let mut go = Go::Level;
    let mut goes = Vec::with_capacity(under.len());
    for from in came.iter().rev() {
        let here = q.ok_or(track[track.len() - 1].at)?;
        goes.push(go);
        let before = Go::ALL[from[at(here, go)] as usize];
        q = Some(here - go.up());
        go = before;
    }
    goes.reverse();
    Ok((base, goes))
}

/// The pieces of `track` as they go.
fn lay(track: &[Part], under: &[Under], base: i64, goes: &[Go]) -> Vec<Part> {
    let mut y = base;
    (track.iter().zip(under).zip(goes))
        .map(|((p, u), &go)| {
            let from = y;
            y += go.up() * RISE;
            let low = from.min(y);
            let on = match go {
                Go::Tunnel => On::Tunnel,
                _ => u.lies(low, y.max(from) - low).map_or(On::Ground, |l| l.0),
            };
            let (at, dir) = if go.up() < 0 {
                let end = Rect::of(p.at, p.dir, (LONG, LONG), (0, 0));
                ((end.x.0, end.z.0), (p.dir + 2) % 4)
            } else {
                (p.at, p.dir)
            };
            Part {
                rail: go.rail().unwrap_or(p.rail),
                at,
                dir,
                y: low,
                on,
            }
        })
        .collect()
}
