//! What grows over the ruined cities: red iron, ribbed like the steel in
//! concrete, and alive. It comes up in knots at crossings and out of fallen
//! houses, runs along the ground, climbs what still stands, hangs across the
//! streets and arches over them in ribs.
//!
//! All of it is limbs: straight stretches, round, one going on from the
//! other. They're drawn in the cells of the ground (`realms`), wherever no
//! building's in the way, so they go through walls and floors.

use super::*;
use crate::SIZE;
use superbrick_common::quick::Map;

/// A stretch of a growth.
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    pub from: DVec3,
    pub to: DVec3,
    /// How thick it is (its radius) at either end.
    pub thick: (f64, f64),
    /// How far along the growth it starts, for its ribs to go on.
    along: f64,
    /// Whether it glows from inside.
    hot: bool,
}

/// Any thinner, and it'd come apart into single cells.
const THIN: f64 = 7.4;
/// How far a stretch goes, about.
const STEP_LONG: f64 = 42.0;
/// No growth gets further than this (studs) from the district it's of.
const STRAY: i64 = 100;
/// How much a rib stands out.
const RIB: f64 = 3.2;

impl Limb {
    /// The box it's in.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        let r = self.thick.0.max(self.thick.1) + RIB;
        (self.from.min(self.to) - r, self.from.max(self.to) + r)
    }

    /// Its colour at `p`, if that's in it.
    pub fn at(&self, p: DVec3) -> Option<Colour> {
        let way = self.to - self.from;
        let k = ((p - self.from).dot(way) / way.length_squared().max(1.0)).clamp(0.0, 1.0);
        let off = (self.from + way * k).distance_squared(p);
        let r = self.thick.0 + (self.thick.1 - self.thick.0) * k;
        if off > (r + RIB) * (r + RIB) {
            return None;
        }
        // (Ribs go on through where limbs meet.)
        let s = self.along + way.length() * k;
        let rib = (s / 12.0).floor() as i64 % 2 == 0;
        if !rib && off > r * r {
            return None;
        }
        let vein = |long: f64| gradient3(SALT, p.x / long, p.y / long, p.z / long);
        Some(if self.hot && vein(34.0) > 0.3 {
            colour::MAGMA
        } else if !rib {
            colour::RUST_DARK
        } else if vein(150.0) > 0.12 {
            colour::DARK_RED
        } else {
            colour::RUST
        })
    }
}

/// The growths of a district, and which limbs are in which column of
/// sections.
pub(crate) struct Roots {
    limbs: Vec<Limb>,
    columns: Map<(i64, i64), Vec<u32>>,
}

static ROOTS: Kept<Arc<Roots>> = Kept::new(128);

/// The limbs in an area (units), each perhaps more than once.
pub(crate) fn roots(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(&Limb)) {
    let site = site(seed);
    let (xs, zs) = around(x, z, STRAY);
    for d in districts_in(site, xs, zs) {
        let key = (site.key(), d.at.x, d.at.z);
        let all = ROOTS.get(key, || Arc::new(Roots::of(seed, &d)));
        for cz in z.0.div_euclid(SIZE)..=(z.1 - 1).div_euclid(SIZE) {
            for cx in x.0.div_euclid(SIZE)..=(x.1 - 1).div_euclid(SIZE) {
                let here = all.columns.get(&(cx, cz)).into_iter().flatten();
                here.for_each(|&k| f(&all.limbs[k as usize]));
            }
        }
    }
}

/// `k`th draw of `h`, from `lo` to `hi`.
fn part(h: u64, k: u64, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * (rnd(h, k) & 0xffff) as f64 / 65535.0
}

/// Which way the `k`th draw of `h` points.
fn heading(h: u64, k: u64) -> DVec2 {
    DVec2::new(part(h, k, -1.0, 1.0), part(h, k + 500, -1.0, 1.0)).normalize_or(DVec2::X)
}

fn flat(v: DVec2, y: f64) -> DVec3 {
    DVec3::new(v.x, y, v.y)
}

impl Roots {
    fn of(seed: u64, d: &District) -> Self {
        let mut grow = Grow {
            seed,
            limbs: Vec::new(),
            home: d.at,
        };
        if let Some(y) = d.frame().crossing {
            let at = d.crossing();
            let h = hash2(seed ^ SALT ^ 20, at.x, at.z);
            if chance(h, 0, 38) {
                let (w, l) = (at.w * STUD, at.d * STUD);
                let mid = DVec2::new((at.x * STUD + w / 2) as f64, (at.z * STUD + l / 2) as f64);
                grow.knot(h, flat(mid, y as f64), part(h, 1, 38.0, 62.0));
            }
        }
        for s in streets(d) {
            grow.street(d, s);
        }
        for l in d.blocks.iter().flat_map(|b| &b.lots) {
            grow.lot(l, &Fate::of(seed, l));
        }
        for b in &d.blocks {
            if matches!(b.used, Use::Green | Use::Park(_) | Use::Square(_))
                && chance(b.hash, 210, 45)
            {
                let (x, z) = b.at.middle();
                if let Some(g) = ground(seed, x * STUD, z * STUD, false) {
                    let mid = DVec3::new((x * STUD) as f64, g.height as f64, (z * STUD) as f64);
                    let h = rnd(b.hash, 211);
                    // (A square has something in its middle already.)
                    let off = matches!(b.used, Use::Square(_)) as i32 as f64 * 90.0;
                    grow.knot(h, mid + off, part(h, 1, 40.0, 95.0));
                }
            }
        }
        let limbs = grow.limbs;
        let mut columns: Map<(i64, i64), Vec<u32>> = Map::default();
        for (k, l) in limbs.iter().enumerate() {
            let (lo, hi) = l.bounds();
            let cell = |v: f64| (v.floor() as i64).div_euclid(SIZE);
            for cz in cell(lo.z)..=cell(hi.z) {
                for cx in cell(lo.x)..=cell(hi.x) {
                    columns.entry((cx, cz)).or_default().push(k as u32);
                }
            }
        }
        Self { limbs, columns }
    }
}

struct Grow {
    seed: u64,
    limbs: Vec<Limb>,
    home: Rect,
}

impl Grow {
    /// A growth along `way`: points of it and how thick it is there.
    fn along(&mut self, way: impl IntoIterator<Item = (DVec3, f64)>, hot: bool) {
        let mut last: Option<(DVec3, f64)> = None;
        let mut along = 0.0;
        let far = ((STRAY - 5) * STUD) as f64;
        let lo = DVec2::new(self.home.x as f64, self.home.z as f64) * STUD as f64 - far;
        let size = DVec2::new(self.home.w as f64, self.home.d as f64) * STUD as f64;
        let hi = lo + size + 2.0 * far;
        for (to, thick) in way {
            let p = DVec2::new(to.x, to.z);
            if p.cmplt(lo).any() || p.cmpgt(hi).any() {
                return;
            }
            let thick = thick.max(THIN);
            if let Some((from, was)) = last {
                self.limbs.push(Limb {
                    from,
                    to,
                    thick: (was, thick),
                    along,
                    hot,
                });
                along += from.distance(to);
            }
            last = Some((to, thick));
        }
    }

    /// Along the ground from `from`, off towards `to`, `n` stretches.
    fn creep(&mut self, h: u64, from: DVec2, to: DVec2, n: i64, thick: f64) {
        let mut way = Vec::new();
        let (mut p, mut dir) = (from, to);
        for k in 0..=n {
            let Some(g) = ground(self.seed, p.x as i64, p.y as i64, false) else {
                break;
            };
            let r = thick * (1.0 - 0.75 * k as f64 / n as f64);
            // (Half sunk in, to be stepped over.)
            way.push((flat(p, g.height as f64 - 0.25 * r), r));
            dir = (dir + dir.perp() * part(h, k as u64, -0.5, 0.5)).normalize_or(to);
            p += dir * STEP_LONG;
        }
        self.along(way, false);
    }

    /// Up out of the ground at `from`, leaning off towards `to`, `tall` all
    /// told, its tip bending over.
    fn shoot(&mut self, h: u64, from: DVec3, to: DVec2, tall: f64, thick: f64, hot: bool) {
        let n = (tall / STEP_LONG).ceil().max(3.0);
        let mut p = from;
        let mut way = vec![(p, thick)];
        let mut side = to;
        for k in 0..n as u64 {
            let t = (k + 1) as f64 / n;
            side = (side + side.perp() * part(h, k, -0.45, 0.45)).normalize_or(to);
            let lean = 0.25 + 0.3 * part(h, 90 + k, -1.0, 1.0) + 1.5 * t * t * t;
            let dir = flat(side * lean, 1.15 - 1.5 * t * t * t).normalize_or(DVec3::Y);
            p += dir * STEP_LONG;
            way.push((p, thick * (1.0 - 0.8 * t)));
        }
        self.along(way, hot);
    }

    /// A knot at `at`, `r` across from its middle: it glows, roots run out
    /// from it and shoots stand up out of it.
    fn knot(&mut self, h: u64, at: DVec3, r: f64) {
        for k in 0..range(h, 2, 5, 9) as u64 {
            let hk = rnd(h, 10 + k);
            let to = heading(hk, 0) * part(hk, 1, 0.2, 0.9) * r;
            let up = part(hk, 2, -0.2, 0.75) * r;
            let own = part(hk, 3, 0.35, 0.62) * r;
            let a = at + flat(to, up);
            let b = at + flat(to.perp() * part(hk, 4, -0.8, 0.8), up * 0.4);
            self.along([(a, own), (b, own * 0.9)], true);
        }
        for k in 0..range(h, 3, 6, 11) as u64 {
            let hk = rnd(h, 30 + k);
            let to = heading(hk, 0);
            let from = DVec2::new(at.x, at.z) + to * r * 0.5;
            let thick = part(hk, 1, 11.0, 17.0);
            self.creep(hk, from, to, range(hk, 2, 7, 20), thick);
        }
        for k in 0..range(h, 4, 3, 8) as u64 {
            let hk = rnd(h, 50 + k);
            let to = heading(hk, 0);
            let tall = r * part(hk, 1, 2.5, 8.5);
            let from = at + flat(to * r * 0.3, r * 0.2);
            self.shoot(
                hk,
                from,
                to,
                tall,
                0.12 * r + part(hk, 2, 6.0, 13.0),
                k == 0,
            );
        }
    }

    /// What grows on a lot: up what stands, or out of what's fallen in.
    fn lot(&mut self, l: &Lot, fate: &Fate) {
        let h = rnd(l.hash, 220);
        let mid = DVec2::new(
            (l.at.x * STUD + l.at.w * STUD / 2) as f64,
            (l.at.z * STUD + l.at.d * STUD / 2) as f64,
        );
        let ground = l.y as f64;
        let stands = fate.crown(mid);
        if stands < 170.0 {
            if chance(h, 0, 42) {
                let r = part(h, 1, 30.0, 75.0);
                self.knot(rnd(h, 2), flat(mid, ground), r);
            }
            return;
        }
        // Up through the floors, and out over what's left.
        if stands > 300.0 && chance(h, 3, 30) {
            for k in 0..range(h, 4, 1, 4) as u64 {
                let hk = rnd(h, 40 + k);
                let to = heading(hk, 0);
                let tall = stands * part(hk, 1, 0.9, 1.25) + 160.0;
                let from = flat(mid + to * 25.0, ground - 10.0);
                self.shoot(hk, from, to, tall, part(hk, 2, 17.0, 27.0), false);
            }
        }
        if !chance(h, 5, 40) {
            return;
        }
        let mut walls = Vec::new();
        l.masses(|m| walls.push(m));
        for k in 0..range(h, 6, 1, 5) as u64 {
            self.climb(rnd(h, 60 + k), &walls, l.y, fate);
        }
    }

    /// Round and up the `walls` of a building, from a root in the street.
    fn climb(&mut self, h: u64, walls: &[Mass], ground: i64, fate: &Fate) {
        let thick = part(h, 0, 10.0, 19.0);
        let sign = if chance(h, 1, 50) { 1.0 } else { -1.0 };
        let steep = part(h, 2, 0.35, 2.2);
        let mut s = part(h, 3, 0.0, 4000.0);
        let mut y = ground as f64;
        let n = 60;
        let mut way: Vec<(DVec3, f64)> = Vec::new();
        for k in 0..n {
            let at = |m: &&Mass| m.min.y as f64 <= y && y < m.max.y as f64 + 10.0;
            // (The one furthest up of those there: what's set back.)
            let Some(m) = walls.iter().rev().find(at) else {
                break;
            };
            let p = round(m, s, thick * 0.45);
            let r = thick * (1.0 - 0.6 * k as f64 / n as f64);
            if fate.over(p, y - 25.0) {
                break;
            }
            way.push((flat(p, y), r));
            let turn = part(h, 100 + k, -0.8, 0.8);
            let rise = (steep + turn).max(0.05);
            let len = (1.0 + rise * rise).sqrt();
            s += sign * STEP_LONG / len;
            y += STEP_LONG * rise / len;
            // A twig off it.
            if way.len() > 2 && chance(h, 200 + k, 14) {
                self.twig(rnd(h, 300 + k), walls, (s, y), -sign, r * 0.62, fate);
            }
        }
        let Some(&(foot, r)) = way.first() else {
            return;
        };
        let m = &walls[0];
        let mid = (m.min + m.max).as_dvec3() / 2.0;
        let out = DVec2::new(foot.x - mid.x, foot.z - mid.z).normalize_or(DVec2::X);
        self.creep(
            rnd(h, 4),
            DVec2::new(foot.x, foot.z),
            out,
            range(h, 5, 3, 9),
            r,
        );
        // Its tip lets go of the wall.
        if let Some(&(tip, r)) = way.last() {
            let out = DVec2::new(tip.x - mid.x, tip.z - mid.z).normalize_or(DVec2::X);
            self.shoot(rnd(h, 6), tip, out, part(h, 7, 90.0, 260.0), r, false);
        }
        self.along(way, false);
    }

    /// Off a climber at `s` along the walls and `y` up, on the way `sign`.
    fn twig(
        &mut self,
        h: u64,
        walls: &[Mass],
        (mut s, mut y): (f64, f64),
        sign: f64,
        thick: f64,
        fate: &Fate,
    ) {
        let n = range(h, 0, 3, 9);
        let mut way = Vec::new();
        for k in 0..n {
            let at = |m: &&Mass| m.min.y as f64 <= y && y < m.max.y as f64;
            let Some(m) = walls.iter().rev().find(at) else {
                break;
            };
            let p = round(m, s, 3.0);
            if fate.over(p, y) {
                break;
            }
            way.push((flat(p, y), thick * (1.0 - 0.5 * k as f64 / n as f64)));
            let rise = part(h, 1 + k as u64, -0.3, 1.6);
            let len = (1.0 + rise * rise).sqrt();
            s += sign * STEP_LONG / len;
            y += STEP_LONG * rise / len;
        }
        self.along(way, false);
    }

    /// What hangs across a street, and the ribs over one.
    fn street(&mut self, d: &District, s: &Street) {
        let h = hash2(self.seed ^ SALT ^ 21, s.at.x * 2 + s.along_x as i64, s.at.z);
        let w = s.width();
        let at = |t: i64, a: f64| {
            let (x, z) = s.place(t, 0);
            let p = DVec2::new((x * STUD) as f64, (z * STUD) as f64);
            let a = a * STUD as f64;
            p + if s.along_x {
                DVec2::new(0.0, a)
            } else {
                DVec2::new(a, 0.0)
            }
        };
        if w >= 12 && s.len() > 90 && chance(h, 0, 45) {
            let n = range(h, 1, 5, 11);
            let from = range(h, 2, 4, s.len() - 10 * n.min(8) - 4);
            let high = part(h, 3, 150.0, 290.0);
            for k in 0..n {
                let t = from + 10 * k;
                if t >= s.len() || !s.is_live(t) || s.deck(t).is_some() {
                    continue;
                }
                let hk = rnd(h, 10 + k as u64);
                let hump = 1.0 - (2.0 * (k as f64 + 0.5) / n as f64 - 1.0).powi(2);
                let high = high * (0.55 + 0.45 * hump) * part(hk, 0, 0.9, 1.1);
                let y = s.height(t) as f64;
                let lean = part(hk, 1, -3.0, 3.0);
                let mid = w as f64 / 2.0;
                for side in [-1.0, 1.0] {
                    // From the kerb out over it and in to the middle, some
                    // broken off half way.
                    let foot = at(t, mid + side * (mid - 0.6));
                    let knee = at(t, mid + side * (mid + 2.0));
                    let tip = at(t, mid + side * part(hk, 3, 0.2, 2.2));
                    let along = at(t + 1, 0.0) - at(t, 0.0);
                    let tip = tip + along * lean;
                    let to = if chance(hk, 4 + (side > 0.0) as u64, 18) {
                        0.55
                    } else {
                        1.0
                    };
                    let (a, b, c) = (
                        flat(foot, y - 14.0),
                        flat(knee, y + high * 0.95),
                        flat(tip, y + high),
                    );
                    const N: i64 = 7;
                    self.along(
                        (0..=N).map(|i| {
                            let t = to * i as f64 / N as f64;
                            (a.lerp(b, t).lerp(b.lerp(c, t), t), 13.0 - 6.0 * t)
                        }),
                        false,
                    );
                }
            }
        }
        for k in 0..s.len() / 20 {
            let hk = rnd(h, 50 + k as u64);
            let t = k * 20 + range(hk, 0, 0, 20);
            if !chance(hk, 1, 24) || !s.is_live(t) {
                continue;
            }
            // How high what's left either side is there.
            let end = |a: i64| {
                let (x, z) = s.place(t, a);
                let Some(Found::Block(b)) = d.find_near(x, z) else {
                    return None;
                };
                let lot = b.lots.iter().find(|l| l.at.holds(x, z))?;
                let p = DVec2::new((x * STUD) as f64, (z * STUD) as f64);
                let stands = Fate::of(self.seed, lot).crown(p);
                (stands > 170.0).then_some((p, lot.y as f64, stands))
            };
            let (Some(a), Some(b)) = (end(-7), end(w + 6)) else {
                continue;
            };
            let up = |(p, y, stands): (DVec2, f64, f64), k: u64| {
                flat(p, y + (stands * part(hk, k, 0.3, 0.95)).min(1100.0))
            };
            let (a, b) = (up(a, 2), up(b, 3));
            let sag = a.distance(b) * part(hk, 4, 0.12, 0.4);
            let thick = part(hk, 5, THIN, 13.0);
            const N: i64 = 9;
            self.along(
                (0..=N).map(|i| {
                    let t = i as f64 / N as f64;
                    let down = 4.0 * t * (1.0 - t) * sag;
                    (a.lerp(b, t) - DVec3::Y * down, thick)
                }),
                false,
            );
        }
    }
}

/// The place `s` along the foot of a wall round `m`, `out` off it.
fn round(m: &Mass, s: f64, out: f64) -> DVec2 {
    let lo = DVec2::new(m.min.x as f64, m.min.z as f64) - out;
    let hi = DVec2::new(m.max.x as f64, m.max.z as f64) + out;
    let size = hi - lo;
    let s = s.rem_euclid(2.0 * (size.x + size.y));
    if s < size.x {
        lo + DVec2::new(s, 0.0)
    } else if s < size.x + size.y {
        DVec2::new(hi.x, lo.y + s - size.x)
    } else if s < 2.0 * size.x + size.y {
        DVec2::new(hi.x - (s - size.x - size.y), hi.y)
    } else {
        DVec2::new(lo.x, hi.y - (s - 2.0 * size.x - size.y))
    }
}
