//! The chimneys in the deep: one winds up from every shaft in hell's roof,
//! some with arms. Most end low, some half way, and a few get up to where
//! mines and caves are; some of those run into a cave.
//!
//! Each is a path of short stretches of tunnel: slopes one can climb,
//! drops short enough to survive with a ledge under each, near-level bends
//! that catch who falls, and now and then a hall.

use super::*;
use crate::kept::Kept;
use crate::underground::{self, HEADINGS};

const SALT: u64 = 0xdee9_0000_0000_0064;

/// How far from its shaft one keeps, and how far one goes to a cave.
const STRAY: f64 = 2400.0;
const DETOUR: f64 = 1500.0;
/// How far arms near the top do: so that wide apart as the high chimneys
/// are, there's one's arm below most places.
const ARMS_STRAY: f64 = STRAY + DETOUR - 100.0;
/// How many in a hundred of a high chimney's stretches have an arm, up where
/// miners get to. This is what sets how often they meet one: more arms, more
/// often (`a_digger_meets_one_now_and_then` tells how long it takes).
const ARMS_NEAR_TOP: u64 = 27;
/// The same further down, and how far over hell's roof "near the top" begins.
const ARMS_BELOW: u64 = 4;
const NEAR_TOP: f64 = THICK - 6000.0;
/// How thick the deep is.
const THICK: f64 = (FLOOR - HELL_TOP) as f64;
/// No chimney reaches up here.
pub const TOP_OF_ALL: f64 = -200.0;

/// A stretch of tunnel, a bit narrower or wider here and there.
#[derive(Clone, Copy, Debug)]
pub struct Stretch {
    pub a: DVec3,
    pub b: DVec3,
    pub ra: f64,
    pub rb: f64,
    pub seed: u64,
}

impl Stretch {
    /// How far `p` is from its walls, about: less than nothing inside.
    pub fn off(&self, p: DVec3) -> f64 {
        let ab = self.b - self.a;
        let t = ((p - self.a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
        p.distance(self.a + ab * t) - (self.ra + (self.rb - self.ra) * t)
    }

    pub(super) fn hollow(&self) -> Hollow {
        Hollow::tube(self.a, self.b, self.ra, self.rb, self.seed)
    }

    /// The furthest its walls get from its axis.
    fn most(&self) -> f64 {
        self.ra.max(self.rb) * (1.0 + underground::TUBE_WOBBLE)
    }

    /// Whether any of it may be within `near` of the box from `lo` to `hi`.
    pub(super) fn comes_within(&self, near: f64, lo: DVec3, hi: DVec3) -> bool {
        let (lo, hi) = (lo - near - self.most(), hi + near + self.most());
        // Its axis against each pair of the box's sides.
        let (mut from, mut to) = (0.0f64, 1.0f64);
        let along = self.b - self.a;
        for k in 0..3 {
            if along[k].abs() < 1e-9 {
                if self.a[k] < lo[k] || self.a[k] > hi[k] {
                    return false;
                }
                continue;
            }
            let (s, t) = (
                (lo[k] - self.a[k]) / along[k],
                (hi[k] - self.a[k]) / along[k],
            );
            from = from.max(s.min(t));
            to = to.min(s.max(t));
        }
        from <= to
    }
}

/// How one ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// In a crack too narrow to go on.
    Blind,
    /// In a cave of the ground's.
    Cave,
}

#[derive(Clone, Debug)]
pub struct Chimney {
    pub all: Vec<Stretch>,
    /// How many of them are its own, and not its arms'.
    pub trunk: usize,
    /// The box it's in.
    pub lo: DVec3,
    pub hi: DVec3,
    pub end: End,
}

/// The chimney over the shaft in a cell of the grid those are on.
pub fn chimney(wg: &WorldGen, gx: i64, gz: i64) -> Arc<Chimney> {
    static KEPT: Kept<Arc<Chimney>> = Kept::new(1024);
    KEPT.get((wg.seed, gx, gz), || Arc::new(plan(wg, gx, gz)))
}

/// The chimneys that may come into the area from `lo` to `hi` (x, z).
pub fn chimneys(wg: &WorldGen, lo: DVec2, hi: DVec2) -> impl Iterator<Item = Arc<Chimney>> {
    super::super::hell::ways(lo, hi, STRAY + DETOUR + 250.0).map(move |(x, z)| chimney(wg, x, z))
}

/// The stretches of them that may reach into a box.
pub(super) fn stretches(wg: &WorldGen, lo: I64Vec3, hi: I64Vec3) -> Vec<Stretch> {
    let (lo, hi) = (lo.as_dvec3(), hi.as_dvec3());
    let mut out = Vec::new();
    if lo.y > TOP_OF_ALL {
        return out;
    }
    for c in chimneys(wg, lo.xz(), hi.xz()) {
        if c.lo.cmplt(hi).all() && c.hi.cmpgt(lo).all() {
            out.extend(c.all.iter().filter(|s| s.comes_within(0.0, lo, hi)));
        }
    }
    out
}

/// What's hollow of them in the ground over the deep, for the ground's own
/// list.
pub(crate) fn above(wg: &WorldGen, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let bottom = brickstead_common::layer::GROUND_FROM as i64 * SIZE;
    let lo = I64Vec3::new(x.0, bottom, z.0);
    let hi = I64Vec3::new(x.1, TOP_OF_ALL as i64, z.1);
    stretches(wg, lo, hi).iter().map(Stretch::hollow).collect()
}

/// One on its way up.
struct Climb {
    h: u64,
    k: u64,
    /// The shaft's middle, which it keeps near.
    home: DVec2,
    stray: f64,
    p: DVec3,
    r: f64,
    heading: usize,
    out: Vec<Stretch>,
}

impl Climb {
    fn draw(&mut self) -> u64 {
        self.k += 1;
        rnd(self.h, self.k)
    }

    fn pick(&mut self, lo: f64, hi: f64) -> f64 {
        self.k += 1;
        pick(self.h, self.k, lo, hi)
    }

    /// On `run` to where it's heading and `up`, to where it's `r` wide.
    fn go(&mut self, run: f64, up: f64, r: f64) {
        let (dx, dz) = HEADINGS[self.heading];
        let to = self.p + DVec3::new(dx * run, up, dz * run);
        self.to(to, r);
    }

    fn to(&mut self, to: DVec3, r: f64) {
        let seed = self.draw();
        self.out.push(Stretch {
            a: self.p,
            b: to,
            ra: self.r,
            rb: r,
            seed,
        });
        (self.p, self.r) = (to, r);
    }

    fn turn(&mut self) {
        let home = self.home - self.p.xz();
        if home.length() > self.stray - 700.0 {
            // Back towards where it came up.
            let by = |k: &usize| home.dot(DVec2::new(HEADINGS[*k].0, HEADINGS[*k].1));
            let best = (0..HEADINGS.len()).max_by(|a, b| by(a).total_cmp(&by(b)));
            self.heading = best.unwrap_or(0);
        } else {
            self.heading = (self.heading + 13 + (self.draw() % 7) as usize) % HEADINGS.len();
        }
    }

    /// A bend that's near level, and narrow at its far end.
    fn bend(&mut self) {
        let (run, up, r) = (
            self.pick(150.0, 280.0),
            self.pick(15.0, 70.0),
            self.pick(27.0, 42.0),
        );
        self.go(run, up, r);
    }

    /// Up to `top`, or nearly.
    fn up_to(&mut self, top: f64) {
        while self.p.y < top {
            self.turn();
            match self.draw() % 12 {
                0..=5 => {
                    let up = self.pick(140.0, 330.0);
                    let run = up * self.pick(0.6, 1.1);
                    let r = self.pick(38.0, 88.0);
                    self.go(run, up, r);
                }
                // A drop, onto a bend.
                6 | 7 => {
                    self.bend();
                    let (run, up, r) = (
                        self.pick(0.0, 30.0),
                        self.pick(170.0, 300.0),
                        self.pick(36.0, 62.0),
                    );
                    self.go(run, up, r);
                    self.bend();
                }
                8..=10 => self.bend(),
                _ => {
                    let wide = self.pick(105.0, 160.0);
                    let run = self.pick(130.0, 220.0);
                    self.go(run, 40.0, wide);
                    self.turn();
                    let run = self.pick(130.0, 220.0);
                    self.go(run, 60.0, 50.0);
                }
            }
        }
    }

    /// Come to nothing.
    fn shut(&mut self) {
        self.turn();
        let up = self.pick(60.0, 180.0);
        self.go(up, up, 11.0);
    }
}

/// How high (over hell's roof) the `h`th goes: most of them not far, some
/// half way, a few nearly out of the deep.
fn height(h: u64) -> f64 {
    let share = pick(h, 2, 0.0, 1.0);
    match rnd(h, 1) % 100 {
        0..50 => 700.0 + 0.14 * THICK * share * share,
        50..72 => (0.2 + 0.39 * share) * THICK,
        _ => NEAR_TOP + 5080.0 * share.max(pick(h, 3, 0.0, 1.0)),
    }
}

fn plan(wg: &WorldGen, gx: i64, gz: i64) -> Chimney {
    let (at, r) = super::super::hell::way_in(wg.seed, gx, gz);
    let h = cell(wg.seed ^ SALT, gx, 0, gz);
    let top = HELL_TOP as f64 + height(h);
    let mut c = Climb {
        h: rnd(h, 5),
        k: 0,
        home: at,
        stray: STRAY,
        p: DVec3::new(at.x, HELL_TOP as f64 - 150.0, at.y),
        r: r * 0.85,
        heading: (rnd(h, 4) % 16) as usize,
        out: Vec::new(),
    };
    c.go(40.0, 330.0, 70.0);
    c.bend();
    c.up_to(top);
    let mut end = End::Blind;
    let high = top > (FLOOR - 4500) as f64;
    if high && rnd(h, 6) % 100 < 60 && into_cave(wg, &mut c) {
        end = End::Cave;
    } else {
        c.shut();
    }
    let trunk = c.out.len();

    // Arms, off to a side: more of them near the top, like roots.
    let mut arms = Vec::new();
    for (k, s) in c.out[2..trunk - 1].iter().enumerate() {
        let g = rnd(h, 100 + k as u64);
        let up = s.b.y - HELL_TOP as f64;
        // (None up in the ground.)
        let room = FLOOR as f64 - 400.0 - s.b.y;
        let arms_here = if up > NEAR_TOP {
            ARMS_NEAR_TOP
        } else {
            ARMS_BELOW
        };
        if g % 100 >= arms_here || room < 400.0 {
            continue;
        }
        let near_top = up > NEAR_TOP;
        let share = pick(g, 1, 0.0, 1.0);
        let mut arm = Climb {
            h: rnd(g, 2),
            k: 0,
            home: at,
            stray: if near_top { ARMS_STRAY } else { STRAY },
            p: s.b,
            r: s.rb * 0.8,
            heading: (rnd(g, 3) % 16) as usize,
            out: Vec::new(),
        };
        let rise = if near_top {
            1000.0 + 4200.0 * share
        } else {
            400.0 + 4200.0 * share * share
        };
        arm.up_to(s.b.y + rise.min(room));
        arm.shut();
        arms.extend(arm.out);
    }
    let mut all = c.out;
    all.extend(arms);
    let lo = |s: &Stretch| s.a.min(s.b) - s.most();
    let hi = |s: &Stretch| s.a.max(s.b) + s.most();
    Chimney {
        lo: all.iter().map(lo).fold(DVec3::MAX, DVec3::min),
        hi: all.iter().map(hi).fold(DVec3::MIN, DVec3::max),
        all,
        trunk,
        end,
    }
}

/// Take `c` on to a dry cave that's near, if there's one it can get to
/// without running into water or lava. Whether it did.
fn into_cave(wg: &WorldGen, c: &mut Climb) -> bool {
    let from = c.p;
    let reach = DETOUR as i64;
    let round = |v: f64| (v as i64 - reach, v as i64 + reach);
    let caves = underground::caves_in(wg, round(from.x), round(from.z));
    let wet = |o: &&Hollow| o.is_filled();
    let mut near: Vec<DVec3> = (caves.iter())
        .filter(|o| !wet(o) && !o.roofless)
        .map(Hollow::middle)
        .filter(|p| p.xz().distance(from.xz()) < DETOUR - 200.0 && p.y < TOP_OF_ALL - 200.0)
        .collect();
    near.sort_by(|a, b| a.distance(from).total_cmp(&b.distance(from)));
    for to in near.into_iter().take(6) {
        let (k, r, had) = (c.k, c.r, c.out.len());
        let n = (from.distance(to) / 260.0).ceil().max(1.0) as u64;
        for i in 1..=n {
            // Swinging from side to side, or it'd be a pipe; every other
            // one of them nearly level.
            let t = i as f64 / n as f64;
            let mut p = from.lerp(to, t);
            if i < n {
                let side = way(c.h, c.k + 50) * 170.0;
                p += DVec3::new(side.x, if i % 2 == 0 { -90.0 } else { 40.0 }, side.y);
            }
            let r = c.pick(30.0, 52.0);
            c.to(p, r);
        }
        let new: Vec<Hollow> = c.out[had..].iter().map(Stretch::hollow).collect();
        let clear = |o: &Hollow| !new.iter().any(|s| s.meets(o, i64::MAX));
        if caves.iter().filter(wet).all(clear) {
            return true;
        }
        c.out.truncate(had);
        (c.k, c.p, c.r) = (k, from, r);
    }
    false
}
