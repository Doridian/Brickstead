//! Where in its cell a town goes, if there's room, and what kind it is.

use super::*;

pub(super) fn plan(seed: u64, tx: i64, tz: i64) -> Option<Town> {
    let h = hash2(seed ^ SALT, tx, tz);
    let tries = if (tx, tz) == (0, 0) { 16 } else { 1 };
    (0..tries).find_map(|t| try_town(seed, tx, tz, if t == 0 { h } else { rnd(h, 500 + t) }))
}

fn try_town(seed: u64, tx: i64, tz: i64, h: u64) -> Option<Town> {
    let (ox, oz) = (tx * TOWN, tz * TOWN);
    let mid = (ox + TOWN / 2, oz + TOWN / 2);
    let biome = biome::biome(seed, mid.0 as f64, mid.1 as f64).builds_as();
    if crate::city::near(seed, (ox, ox + TOWN), (oz, oz + TOWN)) {
        return None;
    }
    let roll = rnd(h, 7) % 100;
    let spawn = (tx, tz) == (0, 0);
    if !spawn && let Some(t) = by_sea(seed, (ox, oz), biome, h) {
        return Some(t);
    }
    let strip = !spawn && strip_may_be(seed, tx, tz);
    let kind = match biome {
        Biome::Temperate | Biome::Forest | Biome::Desert | Biome::Snowy | Biome::Tropical
            if strip =>
        {
            Kind::Airstrip
        }
        // (Always by spawn.)
        Biome::Temperate | Biome::Forest if spawn || roll < 80 => Kind::Village,
        Biome::Temperate | Biome::Forest => Kind::Castle,
        Biome::Rainforest if roll < 35 => Kind::Station,
        Biome::Jungle if roll < 30 => Kind::Resort,
        Biome::Jungle | Biome::Rainforest => Kind::Village,
        Biome::Magical => Kind::Magic,
        Biome::Desert if roll < 40 => Kind::Station,
        Biome::Snowy if roll < 40 => Kind::Station,
        Biome::Snowy if roll >= 70 => Kind::Castle,
        Biome::Desert | Biome::Snowy => Kind::Village,
        Biome::Tropical if roll < 65 => Kind::Resort,
        Biome::Tropical => Kind::Village,
        _ => unreachable!("built as another biome's"),
    };
    let place = |kind| on_land(seed, (ox, oz), kind, biome, h);
    match kind {
        Kind::Castle => place(kind).map(|t| wider(seed, (ox, oz), t)),
        // They take a lot of level land: where there isn't, a village.
        Kind::Airstrip => {
            let try_in = |studs| {
                (0..6).find_map(|k| {
                    let own = rnd(h, 800 + k);
                    square(seed, (ox, oz), (kind, studs), biome, own)
                })
            };
            let big = rnd(h, 790) % 10 < if by_city(seed, tx, tz) { 6 } else { 2 };
            (big.then(|| try_in(airstrip::AIRPORT)).flatten())
                .or_else(|| try_in(airstrip::STUDS))
                .or_else(|| place(Kind::Village))
        }
        _ => place(kind),
    }
}

/// How many cells round an airstrip's have none.
pub(super) const STRIPS_APART: i64 = 4;

/// How far from a town cell's middle a city still has it nearby.
const CITY_NEAR: i64 = 3 * TOWN / 2;

/// Whether a city is by cell (tx, tz), or in it.
fn by_city(seed: u64, tx: i64, tz: i64) -> bool {
    let (x, z) = (tx * TOWN + TOWN / 2, tz * TOWN + TOWN / 2);
    crate::city::near(
        seed,
        (x - CITY_NEAR, x + CITY_NEAR),
        (z - CITY_NEAR, z + CITY_NEAR),
    )
}

/// Whether the town in cell (tx, tz) may be an airstrip: of all the cells
/// with towns round it, it has the highest number drawn, so no two are near
/// each other. Those by a city draw twice, and one that's in it not at all.
fn strip_may_be(seed: u64, tx: i64, tz: i64) -> bool {
    let drawn = |x, z| {
        let (x0, z0) = (x * TOWN, z * TOWN);
        if crate::city::near(seed, (x0, x0 + TOWN), (z0, z0 + TOWN)) {
            return (0, x, z);
        }
        let h = hash2(seed ^ SALT ^ 0x57_21b5, x, z);
        let again = rnd(h, 1);
        let best = if again > h && by_city(seed, x, z) {
            again
        } else {
            h
        };
        (best, x, z)
    };
    let own = drawn(tx, tz);
    let r = STRIPS_APART;
    (tz - r..=tz + r)
        .flat_map(|z| (tx - r..=tx + r).map(move |x| (x, z)))
        .all(|(x, z)| !may_have_town(seed, x, z) || drawn(x, z) <= own)
}

/// Castle `t` in the cell at (ox, oz) as big as its seed and the land let it
/// be, about the same middle, so that roads come to it the same way. Its
/// corners are cut off where the land goes up or down most, and some anyway.
fn wider(seed: u64, (ox, oz): (i64, i64), t: Town) -> Town {
    let h = rnd(t.seed, 30);
    let most = [1, 1, 1, 2, 2, 2, 2, 3, 3, 3][(h % 10) as usize];
    let mut out = (0..=most)
        .rev()
        .find_map(|k| {
            let size = castle::SIZES[k] * STUD;
            let by = (size - t.size) / 2;
            let (x0, z0) = (t.x0 - by, t.z0 - by);
            let fits =
                |v: i64, o: i64| v >= o + FALL + 8 * STUD && v + size + FALL + 8 * STUD <= o + TOWN;
            if !fits(x0, ox) || !fits(z0, oz) {
                return None;
            }
            // (One may stand out into shallow water a little.)
            let wet = -6 * COURSE;
            let ground = level(seed, (x0, z0), size, (420.0, wet))?;
            Some(Town {
                x0,
                z0,
                size,
                ground,
                ..t.clone()
            })
        })
        .unwrap_or(t);
    let studs = out.size / STUD;
    // All alike, or each as it comes.
    let whole = match rnd(h, 1) % 5 {
        0 => studs * 3 / 10,
        1 => studs / 6,
        _ => 0,
    };
    for k in 0..4 {
        let corner = |v: i64, high: bool| (v + if high { out.size } else { 0 }) as f64;
        let (x, z) = (corner(out.x0, k % 2 == 1), corner(out.z0, k / 2 == 1));
        let off = (biome::natural_height(seed, x, z) - out.ground as f64).abs();
        let own = if off > 150.0 {
            studs / 4
        } else if rnd(h, 10 + k as u64).is_multiple_of(4) {
            studs / 8
        } else {
            0
        };
        out.cut[k] = whole.max(own) / 2 * 2;
    }
    out
}

/// A town of `kind` in the cell at (ox, oz), if the land's level enough
/// where it would go.
fn on_land(seed: u64, (ox, oz): (i64, i64), kind: Kind, biome: Biome, h: u64) -> Option<Town> {
    let studs = match kind {
        Kind::Magic => 88,
        Kind::Station => 64,
        Kind::Resort | Kind::Castle => 80,
        Kind::Village => 72,
        Kind::City | Kind::Harbour | Kind::Airstrip => unreachable!("planned elsewhere"),
    };
    square(seed, (ox, oz), (kind, studs), biome, h)
}

/// The same, so many studs wide.
fn square(
    seed: u64,
    (ox, oz): (i64, i64),
    (kind, studs): (Kind, i64),
    biome: Biome,
    h: u64,
) -> Option<Town> {
    let size = studs * STUD;
    let margin = FALL + 100;
    let snap = |v: i64| v.div_euclid(8 * STUD) * 8 * STUD;
    let x0 = snap(ox + range(h, 1, margin, TOWN - margin - size));
    let z0 = snap(oz + range(h, 2, margin, TOWN - margin - size));
    // How far the land may go up and down there: a strip's long, and cut in.
    let rough = if kind == Kind::Airstrip { 640.0 } else { 360.0 };
    let ground = level(seed, (x0, z0), size, (rough, COURSE))?;
    Some(Town {
        kind,
        x0,
        z0,
        size,
        ground,
        biome,
        seed: h,
        cut: [0; 4],
        docks: None,
    })
}

/// How high a square of land is levelled to, if it's nowhere lower than
/// `over` the sea, goes up and down no more than `rough`, and isn't by a
/// volcano.
fn level(seed: u64, (x0, z0): (i64, i64), size: i64, (rough, over): (f64, i64)) -> Option<i64> {
    if crate::volcano::covers(seed, (x0, x0 + size), (z0, z0 + size), FALL + 200) {
        return None;
    }
    let (mut lo, mut hi, mut sum, mut n) = (f64::MAX, f64::MIN, 0.0, 0.0);
    for x in (x0..=x0 + size).step_by(80) {
        for z in (z0..=z0 + size).step_by(80) {
            let v = biome::natural_height(seed, x as f64, z as f64);
            lo = lo.min(v);
            hi = hi.max(v);
            sum += v;
            n += 1.0;
        }
    }
    if lo < (SEA_LEVEL + over) as f64 || hi - lo > rough {
        return None;
    }
    let ground = ((sum / n) / COURSE as f64).round() as i64 * COURSE;
    Some(ground.max(SEA_LEVEL + 2 * COURSE))
}

impl Town {
    /// Where a road runs into a city at (x, z), `ground` high.
    pub(crate) fn gate(x: i64, z: i64, ground: i64) -> Self {
        Self {
            kind: Kind::City,
            x0: x,
            z0: z,
            size: 0,
            ground,
            biome: Biome::City,
            seed: 0,
            cut: [0; 4],
            docks: None,
        }
    }

    /// Whether what's built of it, docks and all, is in x.0..x.1, z.0..z.1.
    pub(super) fn meets(&self, x: (i64, i64), z: (i64, i64)) -> bool {
        let (mut lo, mut hi) = (
            (self.x0, self.z0),
            (self.x0 + self.size, self.z0 + self.size),
        );
        if let Some((f, _)) = &self.docks {
            let (a, b) = (f.place(0, 0), f.place(f.w - 1, f.d - 1));
            lo = (lo.0.min(a.0.min(b.0) * STUD), lo.1.min(a.1.min(b.1) * STUD));
            hi = (
                hi.0.max((a.0.max(b.0) + 1) * STUD),
                hi.1.max((a.1.max(b.1) + 1) * STUD),
            );
        }
        lo.0 < x.1 && hi.0 > x.0 && lo.1 < z.1 && hi.1 > z.0
    }

    /// Whether (x, z) is straight out to sea off a harbour's quay.
    pub(crate) fn at_sea(&self, x: i64, z: i64) -> bool {
        // (The docks' front is on the land's side.)
        self.docks.as_ref().is_some_and(|(f, _)| match f.turn {
            0 => z >= self.z0 + self.size,
            1 => x >= self.x0 + self.size,
            2 => z < self.z0,
            _ => x < self.x0,
        })
    }
}

/// A harbour town on the shore in the cell at (ox, oz), if there's a good
/// place for one: its square on land, with deep enough water off one side.
fn by_sea(seed: u64, (ox, oz): (i64, i64), biome: Biome, h: u64) -> Option<Town> {
    const SIZE: i64 = 64 * STUD;
    let land = |x: i64, z: i64| biome::land_height(seed, x as f64, z as f64) - SEA_LEVEL as f64;
    // Most cells are all land or all sea.
    let grid = |k: i64| (ox + k % 4 * TOWN / 3, oz + k / 4 * TOWN / 3);
    let wet = (0..16)
        .filter(|&k| land(grid(k).0, grid(k).1) < 0.0)
        .count();
    if !(2..15).contains(&wet) {
        return None;
    }
    let margin = FALL + 100;
    let (lo, hi) = (margin, TOWN - margin);
    (0..12).find_map(|k| {
        let hk = rnd(h, 700 + k);
        // The way the sea is, as the docks' front faces land: they go on
        // out to high z, high x, low z, low x.
        let turn = (hk % 4) as u8;
        let (dx, dz) = [(0, 1), (1, 0), (0, -1), (-1, 0)][turn as usize];
        let across = range(hk, 1, lo + SIZE / 2, hi - SIZE / 2);
        let point = |t: i64, off: i64| {
            let t = if dx + dz > 0 { t } else { TOWN - t };
            if dx != 0 {
                (ox + t, oz + across + off)
            } else {
                (ox + across + off, oz + t)
            }
        };
        // Along that way, where land ends in sea.
        let (first, last) = (lo + SIZE, hi - OUT * STUD);
        let shore = (first..last).step_by(80).find(|&t| {
            let ((x0, z0), (x1, z1)) = (point(t - 80, 0), point(t, 0));
            land(x0, z0) >= 0.0 && land(x1, z1) < 0.0
        })?;
        // Deep enough for boats all along, a little way out?
        let deep = [-SIZE / 3, SIZE / 3].into_iter().all(|off| {
            let (x, z) = point(shore + 16 * STUD, off);
            land(x, z) < (-2 * COURSE) as f64
        });
        if !deep {
            return None;
        }
        // The middle of the square, a little inland of it.
        let (mx, mz) = point(shore - SIZE / 2 + 20, 0);
        let snap = |v: i64| (v - SIZE / 2 + 4 * STUD).div_euclid(8 * STUD) * 8 * STUD;
        let (x0, z0) = (snap(mx), snap(mz));
        if crate::volcano::covers(seed, (x0, x0 + SIZE), (z0, z0 + SIZE), FALL + 200) {
            return None;
        }
        let mut sum = 0.0;
        for k in 0..81 {
            let (x, z) = (x0 + k % 9 * SIZE / 8, z0 + k / 9 * SIZE / 8);
            let v = biome::natural_height(seed, x as f64, z as f64);
            sum += v;
            let fits = (SEA_LEVEL - 14 * COURSE) as f64..=(SEA_LEVEL + 40 * COURSE) as f64;
            if !fits.contains(&v) {
                return None;
            }
        }
        // No higher than boats can be got at from.
        let quay = harbour::quay(seed, mx as f64, mz as f64);
        let ground = (sum / 81.0).clamp(quay, quay + (3 * COURSE) as f64);
        let ground = (ground / COURSE as f64).round() as i64 * COURSE;
        let (s, out) = (SIZE / STUD, OUT);
        let (x, z) = (x0 / STUD, z0 / STUD);
        let (x, z) = match turn {
            0 => (x, z + s),
            1 => (x + s, z),
            2 => (x, z - out),
            _ => (x - out, z),
        };
        let frame = Frame {
            x,
            z,
            w: s,
            d: out,
            turn,
        };
        let plan = |light| Docks::plan(seed, frame, ground, Trade::Fishing, light, hk);
        let docks = Pier::new(rnd(hk, 2) % 5 < 2, rnd(hk, 5), plan);
        if docks.plain().jetties() < 2 {
            return None;
        }
        Some(Town {
            kind: Kind::Harbour,
            x0,
            z0,
            size: SIZE,
            ground,
            biome,
            seed: hk,
            cut: [0; 4],
            docks: Some((frame, Arc::new(docks))),
        })
    })
}
