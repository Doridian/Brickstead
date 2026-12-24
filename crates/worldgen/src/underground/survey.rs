//! How well caves hang together: how much of them can be got at from outside,
//! how far in one can go, and how many tunnels just miss each other.
//!
//! `cargo test --release -p superbrick-worldgen cave_survey -- --ignored
//! --nocapture` prints it for a few places, and where to look from.

use std::collections::VecDeque;

use superbrick_common::quick::Map;

use super::*;
use superbrick_common::shape::ShapeRegistry;

/// Someone fits through a gap this high, crouched, and gets up a step of up to
/// this much, or down one.
const GAP: i64 = 36;
const STEP: i64 = 30;

/// An open stretch of a stud column.
#[derive(Clone, Copy)]
struct Span {
    x: i64,
    z: i64,
    lo: i64,
    hi: i64,
    /// Whether it comes out into the open.
    out: bool,
    /// Whether it's under water, wholly.
    sunk: bool,
}

/// What of the ground round (`x`, `z`), `r` units each way, is hollow, by
/// column.
pub(super) struct Survey {
    spans: Vec<Span>,
    /// The first of each column's, and how many.
    at: Map<(i64, i64), (usize, usize)>,
}

impl Survey {
    pub(super) fn of(wg: &WorldGen, (x, z): (i64, i64), r: i64) -> Self {
        let (xs, zs) = ((x - r, x + r), (z - r, z + r));
        let carver = Carver::new(wg, xs, zs);
        let mut cells: Vec<(i64, i64, i64, bool)> = Vec::new();
        carver.each_open(
            xs,
            (super::super::FLOOR, 4000),
            zs,
            |x, z| carver.surface(x, z),
            |x, y, z, wet| cells.push((x, z, y, wet.is_some())),
        );
        cells.sort_unstable();
        cells.dedup_by_key(|c| (c.0, c.1, c.2));
        let mut spans: Vec<Span> = Vec::new();
        for (x, z, y, wet) in cells {
            let (lo, hi) = (y * PLATE, (y + 1) * PLATE);
            match spans.last_mut() {
                Some(s) if (s.x, s.z, s.hi) == (x, z, lo) => {
                    s.hi = hi;
                    s.sunk &= wet;
                }
                _ => spans.push(Span {
                    x,
                    z,
                    lo,
                    hi,
                    out: false,
                    sunk: wet,
                }),
            }
        }
        let mut at: Map<(i64, i64), (usize, usize)> = Map::default();
        for (i, s) in spans.iter_mut().enumerate() {
            s.out = s.hi + PLATE > carver.surface(s.x * STUD, s.z * STUD);
            at.entry((s.x, s.z)).or_insert((i, 0)).1 += 1;
        }
        Self { spans, at }
    }

    fn beside(&self, i: usize, walks: bool) -> impl Iterator<Item = usize> {
        let s = self.spans[i];
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .flat_map(move |(dx, dz)| {
                let (first, n) = self
                    .at
                    .get(&(s.x + dx, s.z + dz))
                    .copied()
                    .unwrap_or((0, 0));
                first..first + n
            })
            .filter(move |&j| {
                let o = self.spans[j];
                s.hi.min(o.hi) - s.lo.max(o.lo) >= GAP
                    && (!walks || (s.lo - o.lo).abs() <= STEP && !s.sunk && !o.sunk)
            })
    }

    /// Which piece each span's in, and each piece's volume (cubic metres).
    fn pieces(&self) -> (Vec<usize>, Vec<f64>) {
        let mut of = vec![usize::MAX; self.spans.len()];
        let mut sizes = Vec::new();
        for i in 0..self.spans.len() {
            if of[i] != usize::MAX {
                continue;
            }
            let k = sizes.len();
            let (mut size, mut todo) = (0.0, vec![i]);
            of[i] = k;
            while let Some(i) = todo.pop() {
                size += (self.spans[i].hi - self.spans[i].lo) as f64 * 1e-4;
                for j in self.beside(i, false) {
                    if of[j] == usize::MAX {
                        of[j] = k;
                        todo.push(j);
                    }
                }
            }
            sizes.push(size);
        }
        (of, sizes)
    }

    /// How far (units along studs) each span is on foot from the nearest way
    /// out.
    fn walked(&self) -> Vec<Option<u32>> {
        let mut far: Vec<Option<u32>> = vec![None; self.spans.len()];
        let mut todo: VecDeque<usize> = (0..self.spans.len())
            .filter(|&i| self.spans[i].out && !self.spans[i].sunk)
            .collect();
        todo.iter().for_each(|&i| far[i] = Some(0));
        while let Some(i) = todo.pop_front() {
            let d = far[i].unwrap_or(0) + STUD as u32;
            for j in self.beside(i, true) {
                if far[j].is_none() {
                    far[j] = Some(d);
                    todo.push_back(j);
                }
            }
        }
        far
    }
}

/// Points along a hollow's middle, and how wide it is there.
fn axis(h: &Hollow) -> Vec<(DVec3, f64)> {
    match &h.kind {
        &Kind::Tube { a, b, ra, rb, .. } => (0..=8)
            .map(|k| k as f64 / 8.0)
            .map(|t| (a + (b - a) * t, ra + (rb - ra) * t))
            .collect(),
        Kind::Cavern(c) => (c.lobes[..c.n].iter())
            .map(|&(o, r)| (c.c + o, r.min_element()))
            .collect(),
        &Kind::Fissure {
            a, dir, len, half, ..
        } => (0..=8)
            .map(|k| (a + dir * (len * k as f64 / 8.0), half))
            .collect(),
        Kind::Box => Vec::new(),
    }
}

fn survey(wg: &WorldGen, at: (i64, i64), r: i64, cameras: bool) {
    let s = Survey::of(wg, at, r);
    let (of, sizes) = s.pieces();
    let mut out = vec![0usize; sizes.len()];
    // Ways out: patches of open ground, so many studs apart.
    let mut mouths: Vec<(i64, i64, usize)> = Vec::new();
    for (i, p) in s.spans.iter().enumerate().filter(|(_, p)| p.out) {
        let near = |m: &&(i64, i64, usize)| (m.0 - p.x).abs().max((m.1 - p.z).abs()) < 30;
        if !mouths.iter().any(|m| m.2 == of[i] && near(&m)) {
            mouths.push((p.x, p.z, of[i]));
            out[of[i]] += 1;
        }
    }
    let all: f64 = sizes.iter().sum();
    let real = |k: &usize| sizes[*k] > 2.0;
    let count = |f: &dyn Fn(usize) -> bool| (0..sizes.len()).filter(real).filter(|&k| f(k)).count();
    let share = |f: &dyn Fn(usize) -> bool| {
        100.0
            * (0..sizes.len())
                .filter(|&k| f(k))
                .map(|k| sizes[k])
                .sum::<f64>()
            / all
    };
    let far = s.walked();
    let walked = far.iter().flatten().max().copied().unwrap_or(0);
    let mut furthest = vec![0u32; sizes.len()];
    for (i, d) in far.iter().enumerate() {
        furthest[of[i]] = furthest[of[i]].max(d.unwrap_or(0));
    }
    let mut each: Vec<u32> = (0..sizes.len())
        .filter(|&k| out[k] > 0 && sizes[k] > 2.0)
        .map(|k| furthest[k])
        .collect();
    each.sort_unstable();
    let foot: f64 = (s.spans.iter().zip(&far))
        .filter(|(_, d)| d.is_some())
        .map(|(p, _)| (p.hi - p.lo) as f64 * 1e-4)
        .sum();
    println!(
        "{at:?}: {:.0} m³ hollow in {} pieces; {} have no way out ({:.0} %), {} one, {} more ({:.0} %); biggest {:.0} %",
        all,
        count(&|_| true),
        count(&|k| out[k] == 0),
        share(&|k| out[k] == 0),
        count(&|k| out[k] == 1),
        count(&|k| out[k] > 1),
        share(&|k| out[k] > 1),
        100.0 * sizes.iter().copied().fold(0.0, f64::max) / all,
    );
    println!(
        "  on foot from outside: {:.0} % of it, {:.0} m in at most, {:.0} m median",
        100.0 * foot / all,
        walked as f64 / 100.0,
        each.get(each.len() / 2).copied().unwrap_or(0) as f64 / 100.0,
    );
    // Ends of tunnels that lead nowhere, and tunnels that nearly meet.
    let all = hollows(
        wg,
        (at.0 - r + 700, at.0 + r - 700),
        (at.1 - r + 700, at.1 + r - 700),
    );
    let caves: Vec<&Hollow> = all.iter().filter(|h| !h.is_room()).collect();
    let (mut ends, mut dead, mut round) = (0, 0, 0);
    let mut tubes = 0;
    for (i, h) in caves.iter().enumerate() {
        let &Kind::Tube { a, b, .. } = &h.kind else {
            continue;
        };
        tubes += 1;
        for p in [a, b] {
            let out = h.roofless && p.y >= wg.surface_height(p.x as i64, p.z as i64) as f64 - 60.0;
            let met = all
                .iter()
                .enumerate()
                .any(|(j, o)| j != caves.len() + i && !std::ptr::eq(o, *h) && o.contains(p));
            ends += 1;
            dead += (!out && !met) as usize;
        }
        // Whether there's another way round it.
        round += s.has_way_round(h, &of) as usize;
    }
    let piece = |h: &Hollow| {
        axis(h).iter().find_map(|(p, _)| {
            let (x, z) = ((p.x as i64).div_euclid(STUD), (p.z as i64).div_euclid(STUD));
            let (first, n) = s.at.get(&(x, z)).copied()?;
            (first..first + n)
                .find(|&i| (s.spans[i].lo - 10..s.spans[i].hi + 10).contains(&(p.y as i64)))
                .map(|i| of[i])
        })
    };
    let named: Vec<(&Hollow, usize)> = caves.iter().filter_map(|h| Some((*h, piece(h)?))).collect();
    let mut misses: Vec<(usize, usize)> = Vec::new();
    for (i, (a, ka)) in named.iter().enumerate() {
        for (b, kb) in &named[i + 1..] {
            if ka == kb || (a.lo - 150.0).cmpgt(b.hi).any() || (b.lo - 150.0).cmpgt(a.hi).any() {
                continue;
            }
            let near = axis(a).iter().any(|(p, ra)| {
                axis(b)
                    .iter()
                    .any(|(q, rb)| p.distance(*q) - ra - rb < 150.0)
            });
            let key = (*ka.min(kb), *ka.max(kb));
            if near && !misses.contains(&key) {
                misses.push(key);
            }
        }
    }
    println!(
        "  {tubes} stretches: {:.0} % of their ends dead, {:.0} % with another way round; {} pairs of pieces under 1.5 m apart",
        100.0 * dead as f64 / ends.max(1) as f64,
        100.0 * round as f64 / tubes.max(1) as f64,
        misses.len(),
    );
    if cameras {
        // (Looking out of a mouth and into it, `picture.sh`'s cameras.)
        for h in caves.iter().filter(|h| h.roofless).take(8) {
            let &Kind::Tube { a, b, .. } = &h.kind else {
                continue;
            };
            let (low, top) = if a.y < b.y { (a, b) } else { (b, a) };
            let d = (top - low).normalize();
            let yaw = (-d.x).atan2(-d.z).to_degrees();
            let eye = low + d * 40.0;
            let out = top + DVec3::new(d.x, 0.6, d.z) * 260.0;
            println!(
                "  out @{:.0},{:.0},{:.0},{yaw:.0},20  in @{:.0},{:.0},{:.0},{:.0},-22",
                eye.x,
                eye.y,
                eye.z,
                out.x,
                out.y,
                out.z,
                yaw + 180.0
            );
        }
        for &(x, z, k) in mouths.iter().filter(|m| sizes[m.2] > 10.0).take(12) {
            println!(
                "  mouth @{},{},{} of {:.0} m³, {} ways out, {:.0} m in",
                x * STUD,
                wg.surface_height(x * STUD, z * STUD),
                z * STUD,
                sizes[k],
                out[k],
                furthest[k] as f64 / 100.0
            );
        }
    }
}

impl Survey {
    /// Whether one can get from one end of the tunnel `h` to the other
    /// without going through its middle.
    fn has_way_round(&self, h: &Hollow, of: &[usize]) -> bool {
        let &Kind::Tube { a, b, ra, rb, .. } = &h.kind else {
            return false;
        };
        let find = |p: DVec3| {
            let (x, z) = ((p.x as i64).div_euclid(STUD), (p.z as i64).div_euclid(STUD));
            let (first, n) = self.at.get(&(x, z)).copied()?;
            (first..first + n)
                .find(|&i| (self.spans[i].lo..self.spans[i].hi).contains(&(p.y as i64)))
        };
        let (Some(from), Some(to)) = (find(a + (b - a) * 0.1), find(a + (b - a) * 0.9)) else {
            return false;
        };
        if of[from] != of[to] {
            return false;
        }
        let (mid, dir) = ((a + b) / 2.0, (b - a).normalize());
        let r = ra.max(rb) * 1.3 + 20.0;
        let shut = |s: &Span| {
            let p = DVec3::new(
                (s.x * STUD) as f64 + 5.0,
                (s.lo.max(mid.y as i64 - r as i64)) as f64,
                (s.z * STUD) as f64 + 5.0,
            );
            let q = p.with_y(mid.y);
            let flat = DVec3::new(dir.x, 0.0, dir.z).normalize_or_zero();
            (q - mid).dot(flat).abs() < 12.0
                && q.distance(mid) < r
                && (s.lo as f64) < mid.y + r
                && (s.hi as f64) > mid.y - r
        };
        let mut seen: superbrick_common::quick::Set<usize> = Default::default();
        let mut todo = VecDeque::from([from]);
        while let Some(i) = todo.pop_front() {
            if i == to {
                return true;
            }
            for j in self.beside(i, false) {
                if !shut(&self.spans[j]) && seen.insert(j) {
                    todo.push_back(j);
                }
            }
        }
        false
    }
}

#[test]
#[ignore]
fn cave_survey() {
    let reg = ShapeRegistry::builtin();
    for (seed, at) in [
        (0x5eed, (0, 0)),
        (55, (20_000, 0)),
        (1, (0, -30_000)),
        (99_848_938, (-267_000, -251_400)),
    ] {
        println!("seed {seed}");
        survey(&WorldGen::new(seed, &reg), at, 5000, true);
    }
}

/// Most of what's hollow can be got at from outside, on by-ways as well as
/// one way, and far in on foot.
#[test]
fn caves_hang_together() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    let s = Survey::of(&wg, (0, -30_000), 3500);
    let (of, sizes) = s.pieces();
    let mut out = vec![false; sizes.len()];
    s.spans.iter().zip(&of).for_each(|(s, &k)| out[k] |= s.out);
    let open: f64 = (sizes.iter().zip(&out))
        .filter(|(_, o)| **o)
        .map(|(v, _)| v)
        .sum();
    let all: f64 = sizes.iter().sum();
    assert!(open > 0.7 * all, "{open:.0} of {all:.0} m³ have a way out");
    let far = s.walked().into_iter().flatten().max().unwrap_or(0) / 100;
    assert!(far > 40, "only {far} m in on foot");
}
