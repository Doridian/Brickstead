//! The bridges between islands that are near each other.

use super::*;

/// The longest gap one spans, and the longest stone does.
const SPAN: f64 = 1700.0;
const ARCHED: f64 = 800.0;
/// Half how wide a rope bridge's deck is, and how far apart its posts are.
const DECK: f64 = 25.0;
const POSTS: f64 = 60.0;

/// A way from one island to another.
#[derive(Clone, Copy, Debug)]
pub struct Bridge {
    /// Its ends: on the ground, a little in from the islands' edges.
    pub(super) a: DVec3,
    pub(super) b: DVec3,
    pub(super) kind: Way,
    /// What's on top of it, and what it's made of.
    top: [Colour; 2],
    rock: [Colour; 2],
    seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// Planks hung from ropes.
    Rope,
    /// An arch of rock or crystal that grew there.
    Arch,
}

pub(super) type Bridges = Arc<Vec<Bridge>>;
/// The bridges of each cell's islands, before and after those that run into
/// others are taken out.
static PLANNED: [Kept<Bridges>; 4] = [const { Kept::new(20_000) }; 4];
static BRIDGES: [Kept<Bridges>; 4] = [const { Kept::new(20_000) }; 4];

/// Every bridge that reaches into an area.
pub fn bridges(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Bridge> {
    let lo = DVec2::new(x.0 as f64, z.0 as f64);
    let hi = DVec2::new(x.1 as f64, z.1 as f64);
    bridges_by((lo, hi), |grid, x, z| {
        BRIDGES[grid as usize].get((seed, x, z), || {
            let mut out = planned(seed, grid, x, z).as_ref().clone();
            out.retain(|b| {
                let (lo, hi) = (b.a.xz().min(b.b.xz()), b.a.xz().max(b.b.xz()));
                let near = bridges_by((lo, hi), |grid, x, z| planned(seed, grid, x, z));
                !near.iter().any(|o| o.seed < b.seed && o.meets(b))
            });
            Arc::new(out)
        })
    })
}

/// The bridges from a cell's islands to others, whatever other bridges
/// there are.
fn planned(seed: u64, grid: Grid, x: i64, z: i64) -> Bridges {
    PLANNED[grid as usize].get((seed, x, z), || {
        let from = grid.left(seed, x, z);
        Arc::new(from.iter().flat_map(|i| i.bridges(seed)).collect())
    })
}

/// Those that reach into a box, of what `of` says each cell has.
fn bridges_by((lo, hi): (DVec2, DVec2), of: impl Fn(Grid, i64, i64) -> Bridges) -> Vec<Bridge> {
    let mut out = Vec::new();
    for grid in Grid::ALL {
        let (size, out_of, biggest) = grid.size();
        cells(lo, hi, out_of + RAGGED * biggest + SPAN, size, |x, z| {
            out.extend(of(grid, x, z).iter().filter(|b| {
                let (a, b) = (b.a.xz(), b.b.xz());
                let r = 2.0 * DECK + 20.0;
                (a.min(b) - r).cmplt(hi).all() && (a.max(b) + r).cmpgt(lo).all()
            }));
        });
    }
    out
}

impl Island {
    /// Those it might have a bridge to, nearest first (by about how wide
    /// the gap is).
    fn neighbours(&self, seed: u64) -> Vec<(f64, Island)> {
        let mut out: Vec<(f64, Island)> = Grid::all(seed, (self.c, self.c), self.r + SPAN, 1.0)
            .into_iter()
            .filter(|j| j.seed != self.seed)
            .map(|j| (self.c.distance(j.c) - self.r - j.r, j))
            .filter(|(gap, j)| *gap > 0.0 && (j.y - self.y).abs() < 0.5 * (gap + 300.0))
            .collect();
        out.sort_by(|a, b| {
            (a.0, a.1.seed)
                .partial_cmp(&(b.0, b.1.seed))
                .expect("numbers")
        });
        out
    }

    /// The bridges to neighbours that aren't theirs to find: each of the
    /// two is among the other's nearest.
    fn bridges(&self, seed: u64) -> Vec<Bridge> {
        let most = |i: &Island| {
            if i.great.is_some() || i.kind == Isle::City {
                8
            } else {
                3
            }
        };
        let (mine, me) = (self.neighbours(seed), self);
        mine.iter()
            .take(most(me))
            .filter(|(_, j)| me.seed < j.seed)
            .filter(|(_, j)| {
                let theirs = j.neighbours(seed);
                theirs.iter().take(most(j)).any(|(_, i)| i.seed == me.seed)
            })
            .filter_map(|(_, j)| Bridge::between(seed, me, j))
            .collect()
    }

    /// Where a bridge off towards `to` would start: some way in from its
    /// edge, on open ground.
    fn landing(&self, to: DVec2) -> Option<DVec3> {
        const STEP: f64 = 10.0;
        let d = (to - self.c).normalize();
        let mut t = self.r * RAGGED;
        while t > 0.0 && self.out(self.c + d * t) >= 1.0 {
            t -= STEP;
        }
        let p = self.c + d * (t - 35.0);
        let mut top = None;
        self.sheets(p, |_, y, _| top = Some(y));
        let wet = [0.0, 60.0]
            .iter()
            .any(|&k| self.aether(p + d * k).is_some());
        if wet || t < 60.0 {
            return None;
        }
        let y = (top? + PLATE / 2).div_euclid(PLATE) * PLATE;
        Some(DVec3::new(p.x, y as f64, p.y))
    }
}

impl Bridge {
    fn between(seed: u64, i: &Island, j: &Island) -> Option<Self> {
        let h = mix(i.seed ^ j.seed.rotate_left(17));
        let (a, b) = (i.landing(j.c)?, j.landing(i.c)?);
        let gap = a.xz().distance(b.xz());
        if !(130.0..SPAN).contains(&gap) || (a.y - b.y).abs() > 0.4 * gap {
            return None;
        }
        let kind = if gap < ARCHED && h % 100 < 60 {
            Way::Arch
        } else {
            Way::Rope
        };
        let rock = |i: &Island| match i.kind {
            Isle::Crystal => i.gem,
            k => k.ground().2,
        };
        let out = Self {
            a,
            b,
            kind,
            top: [i, j].map(|i| {
                if i.kind == Isle::Crystal {
                    i.gem
                } else {
                    i.kind.ground().0
                }
            }),
            rock: [i, j].map(rock),
            seed: h,
        };
        // Nothing in its way, over it or under.
        let (lo, hi) = (a.xz().min(b.xz()), a.xz().max(b.xz()));
        let near = Grid::all(seed, (lo, hi), DECK, RAGGED);
        let n = (gap / 30.0).ceil();
        let clear = (0..=n as i64).all(|k| {
            let u = k as f64 / n;
            let (p, y) = (a.xz().lerp(b.xz(), u), out.deck(u));
            let side = (b - a).xz().normalize().perp() * DECK;
            near.iter().all(|i| {
                [-side, side].iter().all(|&s| {
                    // (Near its ends it's on the ground.)
                    let off = 12.0 + 26.0 * smooth(90.0, 0.0, u.min(1.0 - u) * gap);
                    i.body(p + s)
                        .is_none_or(|(lo, hi)| (hi as f64) < y + off || lo as f64 > y + 110.0)
                })
            })
        });
        clear.then_some(out)
    }

    /// How high its deck is `u` of the way along.
    pub(super) fn deck(&self, u: f64) -> f64 {
        let gap = self.a.xz().distance(self.b.xz());
        let bow = match self.kind {
            Way::Rope => -0.075,
            Way::Arch => 0.07,
        };
        self.a.y + (self.b.y - self.a.y) * u + 4.0 * bow * gap * u * (1.0 - u)
    }

    /// Whether the two run into each other somewhere.
    fn meets(&self, other: &Bridge) -> bool {
        let points = |b: &Bridge| -> Vec<DVec3> {
            let n = (b.a.xz().distance(b.b.xz()) / 40.0).ceil();
            (0..=n as i64)
                .map(|k| {
                    let u = k as f64 / n;
                    b.a.lerp(b.b, u).with_y(b.deck(u))
                })
                .collect()
        };
        let theirs = points(other);
        points(self).iter().any(|p| {
            theirs
                .iter()
                .any(|q| p.xz().distance_squared(q.xz()) < 90.0 * 90.0 && (p.y - q.y).abs() < 100.0)
        })
    }

    /// The lowest and highest it goes.
    pub(super) fn heights(&self) -> (i64, i64) {
        let gap = self.a.xz().distance(self.b.xz());
        let (lo, hi) = (self.a.y.min(self.b.y), self.a.y.max(self.b.y));
        ((lo - 0.1 * gap) as i64 - 180, (hi + 0.1 * gap) as i64 + 100)
    }

    /// Whether something stands in the way onto it, or over it.
    pub(super) fn blocked_by(&self, f: &Feature) -> bool {
        let ab = (self.b - self.a).xz();
        let v = f.at.xz() - self.a.xz();
        let len = ab.length();
        // (The way onto it is kept clear, too.)
        let k = (v.dot(ab) / len).clamp(-70.0, len + 70.0);
        let off = v.distance(ab / len * k);
        let y = self.deck((k / len).clamp(0.0, 1.0));
        off < f.wide * 1.3 + 45.0 && f.at.y < y + 90.0 && f.at.y + f.tall > y - 30.0
    }

    /// Its posts, down either side: the middle of the stud each is on, and
    /// its foot and top.
    fn posts(&self) -> [Vec<(I64Vec3, i64)>; 2] {
        let ab = (self.b - self.a).xz();
        let len = ab.length();
        let d = ab / len;
        let n = (len / POSTS).round().max(1.0);
        [-1.0, 1.0].map(|side| {
            (0..=n as i64)
                .map(|k| {
                    let u = k as f64 / n;
                    let p = self.a.xz() + ab * u + d.perp() * side * (DECK + 6.0);
                    let stud = |v: f64| (v as i64).div_euclid(STUD) * STUD + STUD / 2;
                    let y = plates(self.deck(u));
                    // Those at its ends are taller.
                    let tall = if k == 0 || k == n as i64 { 4 } else { 2 };
                    let foot = I64Vec3::new(stud(p.x), y - 3 * PLATE, stud(p.y));
                    (foot, y + tall * COURSE)
                })
                .collect()
        })
    }

    /// The ropes along its sides, from post to post.
    pub(super) fn ropes(&self, mut f: impl FnMut(Cable)) {
        if self.kind != Way::Rope {
            return;
        }
        for side in self.posts() {
            for w in side.windows(2) {
                let end = |(p, top): (I64Vec3, i64)| (p.with_y(top), Dir::PosY);
                let c = Cable::new(end(w[0]), end(w[1]), CableKind::Rope, colour::TAN);
                if c.valid() {
                    f(c);
                }
            }
        }
    }

    pub(super) fn draw(&self, c: &mut Canvas) {
        let ab = (self.b - self.a).xz();
        let len = ab.length();
        let d = ab / len;
        let reach = DVec2::splat(2.0 * DECK + 20.0);
        let (lo, hi) = (
            self.a.xz().min(self.b.xz()) - reach,
            self.a.xz().max(self.b.xz()) + reach,
        );
        let o = c.origin;
        let from = |v: f64, o: i64| (v as i64).max(o).div_euclid(STUD);
        let to = |v: f64, o: i64| (v as i64).min(o + SIZE - 1).div_euclid(STUD);
        for sz in from(lo.y, o.z)..=to(hi.y, o.z) {
            for sx in from(lo.x, o.x)..=to(hi.x, o.x) {
                let mid = I64Vec3::new(sx * STUD + STUD / 2, 0, sz * STUD + STUD / 2);
                let v = mid.as_dvec3().xz() - self.a.xz();
                let (along, off) = (v.dot(d), v.perp_dot(d).abs());
                if !(0.0..=len).contains(&along) {
                    continue;
                }
                let u = along / len;
                let y = plates(self.deck(u));
                match self.kind {
                    Way::Rope if off < DECK => {
                        c.clear(sx, sz, y, y + 5 * COURSE);
                        let plank = (along / 20.0) as u64;
                        let wood = match rnd(self.seed, 100 + plank) % 4 {
                            0 => colour::PLANKS_DARK,
                            _ => colour::PLANKS,
                        };
                        c.column(sx, sz, y - 2 * PLATE, y, |_| wood);
                    }
                    Way::Arch => {
                        // Widest and thickest where it grows out of the rock.
                        let k = (2.0 * u - 1.0).abs();
                        let p = mid.as_dvec3();
                        let rough = gradient2(self.seed, p.x / 55.0, p.z / 55.0);
                        if off > (24.0 + 18.0 * k * k) * (1.0 + 0.3 * rough) {
                            continue;
                        }
                        c.clear(sx, sz, y, y + 5 * COURSE);
                        let thick =
                            24.0 + 80.0 * k * k * k * (len / ARCHED + 0.2) * (1.0 + 0.7 * rough);
                        // One's rock runs over into the other's.
                        let of = (u + 0.25 * rough > 0.5) as usize;
                        c.column(sx, sz, y - thick as i64, y, |at| {
                            if y - at <= PLATE + PLATE / 2 {
                                self.top[of]
                            } else {
                                self.rock[of]
                            }
                        });
                    }
                    _ => {}
                }
            }
        }
        if self.kind == Way::Rope {
            for (foot, top) in self.posts().into_iter().flatten() {
                let (x, z) = (foot.x.div_euclid(STUD), foot.z.div_euclid(STUD));
                c.clear(x, z, top, top + 2 * COURSE);
                c.column(x, z, foot.y, top, |_| colour::BARK_DARK);
            }
        }
    }

    /// Its rough shape from far off: boxes along it, and their colours.
    pub fn boxes(&self) -> impl Iterator<Item = (DVec3, DVec3, Colour)> {
        let ab = (self.b - self.a).xz();
        let n = (ab.length() / 45.0).ceil() as i64;
        let half = ab.abs() / n as f64 / 2.0 + ab.normalize().perp().abs() * 20.0;
        (0..n).map(move |k| {
            let u = (k as f64 + 0.5) / n as f64;
            let (p, y) = (self.a.xz() + ab * u, self.deck(u));
            let (deep, c) = match self.kind {
                Way::Rope => (8.0, colour::PLANKS),
                Way::Arch => (
                    26.0 + 70.0 * (2.0 * u - 1.0).abs().powi(3),
                    self.rock[(u > 0.5) as usize],
                ),
            };
            (
                DVec3::new(p.x - half.x, y - deep, p.y - half.y),
                DVec3::new(p.x + half.x, y, p.y + half.y),
                c,
            )
        })
    }
}
