//! The plan of a castle, from its seed and the ground it's on: its outline,
//! its towers and gates, and what's within.

use super::look::Look;
use super::lots::{Cell, Ground, Lot, What};
use super::mask::{Form, Mask};
use super::tower::{LIFT, Roof, Tower};
use super::walls::{BLOCK, Curtain, Gate, WAY};
use super::*;
use crate::harbour::Frame;
use crate::noise::chance;

/// How wide a moat is, how far from the walls, and how deep its bed and its
/// water are under the ground.
const MOAT: i64 = 7;
const BERM: i64 = 2;
const BED: i64 = 4 * COURSE;
const WATER: i64 = COURSE;

type Rect = ((i64, i64), (i64, i64));

/// All of a castle that's worked out before a brick is laid. It's planned
/// with its front towards low z and turned to where its road is after.
pub struct Castle {
    pub w: i64,
    /// Where it is in the world.
    pub frame: Frame,
    pub ground: i64,
    pub h: u64,
    pub look: Look,
    /// Nobody's lived there for a long time.
    pub ruin: bool,
    pub curtains: Vec<Curtain>,
    pub towers: Vec<Tower>,
    pub gates: Vec<Gate>,
    pub lots: Vec<Lot>,
    /// What's paved: with a path, or as a court.
    pub paths: Mask,
    pub court: Mask,
    pub moat: Option<Mask>,
    /// Each with whether it goes along z.
    pub bridges: Vec<(Rect, bool)>,
    /// Where the ground's raised, and by how many courses.
    pub raised: Option<(Mask, i64)>,
}

/// Which side of the world a castle's own side is on, for each way it can
/// face.
const FACES: [[usize; 4]; 4] = [[0, 1, 2, 3], [2, 3, 1, 0], [1, 0, 3, 2], [3, 2, 0, 1]];

/// A castle being planned.
struct Draft {
    h: u64,
    w: i64,
    /// 0 for the smallest, 3 for the biggest.
    rank: usize,
    ruin: bool,
    /// What most of its towers are like, and are roofed with.
    form: Form,
    roof: Roof,
    towers: Vec<Tower>,
    gates: Vec<Gate>,
}

impl Castle {
    /// The castle of town `t`, with a gate on every side that one of `roads` comes in at (of the
    /// world) that a road comes in at.
    pub fn plan(seed: u64, t: &Town, roads: &[(usize, i64)]) -> Self {
        let mut sides = [false; 4];
        roads.iter().for_each(|r| sides[r.0] = true);
        let (h, w) = (rnd(t.seed, 40), t.size / STUD);
        // Its front's towards a road, if there's any.
        let turn = (0..4)
            .map(|k| (k + h % 4) % 4)
            .find(|&k| sides[FACES[k as usize][0]])
            .unwrap_or(h % 4) as u8;
        let frame = Frame {
            x: t.x0 / STUD,
            z: t.z0 / STUD,
            w,
            d: w,
            turn,
        };
        let sides = FACES[turn as usize].map(|k| sides[k]);
        let mid = (t.x0 + t.size / 2, t.z0 + t.size / 2);
        let biome = biome::biome(seed, mid.0 as f64, mid.1 as f64);
        let mut d = Draft {
            h,
            w,
            rank: SIZES.iter().position(|&s| s == w).unwrap_or(0),
            ruin: chance(h, 41, 12),
            form: pick(
                h,
                42,
                &[Form::Square, Form::Round, Form::Round, Form::Octagon],
            ),
            roof: pick(
                h,
                43,
                &[
                    Roof::Open,
                    Roof::Cone(2),
                    Roof::Cone(1),
                    Roof::Cone(2),
                    Roof::Slopes,
                ],
            ),
            towers: Vec::new(),
            gates: Vec::new(),
        };
        let moated = w > SIZES[0] && chance(h, 44, 60);
        let outer = d.outer(&t.cut, &frame, moated, sides);
        d.corners(&outer);
        let mut curtains = vec![outer];
        let mut raised = None;
        if d.rank >= 2 {
            let inner = d.inner(&curtains[0]);
            raised = Some((inner.ward(), inner.base));
            curtains.push(inner);
        }
        d.keep(curtains.last().expect("the outer one"));
        d.open_up(&curtains);
        if let Some((m, _)) = &mut raised {
            for t in &d.towers {
                if !t.keep {
                    *m = m.without(&t.mask());
                }
            }
            let (at, size) = d.gates.last().expect("the inner one").block();
            m.rect(at, size, false);
        }

        let mut ground = d.ground(&curtains);
        let lots = d.settle(&mut ground, &curtains);
        let all = |f: &dyn Fn(i64, i64) -> bool| Mask::of((0, 0), (w, w), f);
        let paths = all(&|x, z| ground.cell(x, z) == Cell::Path);
        let last = curtains.last().expect("the outer one").ward();
        let paved = d.rank >= 2 || chance(h, 45, 50);
        let court = all(&|x, z| {
            paved && last.has(x, z) && matches!(ground.cell(x, z), Cell::Free | Cell::Gap)
        });
        let mut castle = Self {
            w,
            frame,
            ground: t.ground,
            h,
            look: Look::of(biome, h),
            ruin: d.ruin,
            curtains,
            towers: d.towers,
            gates: d.gates,
            lots,
            paths,
            court,
            moat: None,
            bridges: Vec::new(),
            raised,
        };
        // Where they come in, by the castle's own sides and studs.
        let roads = roads.iter().filter_map(|&(k, at)| {
            let side = FACES[turn as usize].iter().position(|&f| f == k)?;
            let at = at.div_euclid(STUD);
            let (x, z) = if k < 2 { (at, frame.z) } else { (frame.x, at) };
            let (i, j) = frame.find(x, z);
            Some((side, if side < 2 { i } else { j }))
        });
        castle.surround(moated, &roads.collect::<Vec<_>>());
        castle
    }

    /// Lead its gates' ways out to where the `roads` come to its edge, over a
    /// moat if it has one.
    fn surround(&mut self, moated: bool, roads: &[(usize, i64)]) {
        let mut built = self.curtains[0].outline.clone();
        for t in &self.towers {
            built.add(&t.mask());
        }
        for g in &self.gates {
            let (at, size) = g.block();
            built.rect(at, size, true);
        }
        let banks = [BERM, BERM + MOAT].map(|n| built.grown(n));
        let mut moat = moated.then(|| banks[1].without(&banks[0]));
        for g in self.gates.iter().filter(|g| g.base == 0) {
            let out = match g.side {
                0 | 2 => g.edge - 1,
                _ => self.w - g.edge - 2,
            };
            let (at, size) = g.rect((-WAY / 2, -1 - out), (WAY, out));
            self.paths.rect(at, size, true);
            let Some(moat) = &moat else { continue };
            // From two studs before the water to two after it.
            let wet = (1..=out + 1).filter(|&n| {
                let (at, size) = g.rect((-WAY / 2 - 1, -n), (WAY + 2, 1));
                Mask::of(at, size, |x, z| moat.has(x, z))
                    .iter()
                    .next()
                    .is_some()
            });
            let (lo, hi) = wet.fold((i64::MAX, 0), |(a, b), n| (a.min(n), b.max(n)));
            let long = (hi + 2).min(out + 1) - lo.saturating_sub(1).max(2) + 1;
            let from = lo.saturating_sub(1).max(2) + long - 1;
            let (at, size) = g.rect((-WAY / 2 - 1, -from), (WAY + 2, long));
            self.bridges.push(((at, size), g.side < 2));
            self.paths.rect(at, size, false);
        }
        // A road that doesn't come up right at the gate is led along the edge.
        const WIDE: i64 = 4;
        for &(side, a) in roads {
            let mut gates = self.gates.iter();
            let Some(g) = gates.find(|g| g.side == side && g.base == 0) else {
                continue;
            };
            let (lo, hi) = ((a - 2).min(g.middle - 3), (a + 2).max(g.middle + 3));
            let long = hi - lo;
            let (at, size) = match side {
                0 => ((lo, 0), (long, WIDE)),
                1 => ((lo, self.w - WIDE), (long, WIDE)),
                2 => ((0, lo), (WIDE, long)),
                _ => ((self.w - WIDE, lo), (WIDE, long)),
            };
            let bridged = |x: i64, z: i64| {
                self.bridges.iter().any(|&(((i, j), (w, d)), _)| {
                    (i..i + w).contains(&x) && (j..j + d).contains(&z)
                })
            };
            let along = Mask::of(at, size, |x, z| !bridged(x, z) && !built.has(x, z));
            self.paths.add(&along);
            moat = moat.map(|m| m.without(&along));
        }
        self.moat = moat;
    }

    /// How high the land is at a stud of the world, and the water over it,
    /// where it's been dug or raised.
    pub fn land(&self, x: i64, z: i64) -> Option<(i64, Option<i64>)> {
        let (i, j) = self.frame.find(x, z);
        if self.moat.as_ref().is_some_and(|m| m.has(i, j)) {
            return Some((self.ground - BED, Some(self.ground - WATER)));
        }
        let (m, up) = self.raised.as_ref()?;
        m.has(i, j).then_some((self.ground + up * COURSE, None))
    }
}

impl Draft {
    /// How high the outer walls are, in courses.
    fn height(&self) -> i64 {
        match self.rank {
            0 => LIFT,
            1 => pick(self.h, 50, &[LIFT, 9]),
            2 => pick(self.h, 50, &[9, 9, 2 * LIFT]),
            _ => pick(self.h, 50, &[9, 2 * LIFT]),
        }
    }

    /// The outer wall, cut off at the corners where the land is (`cut`, as
    /// the world has them), with its gates.
    fn outer(&mut self, cut: &[i64; 4], frame: &Frame, moated: bool, sides: [bool; 4]) -> Curtain {
        let (h, w) = (self.h, self.w);
        let margin = if moated { BERM + MOAT + 5 } else { 5 };
        // Not all square: it's drawn in where no road needs it to be wide.
        let draw = |k: u64, most: i64| 2 * range(h, k, 0, most / 2 + 1);
        let (lo, hi) = (margin, w - margin);
        let (x0, x1) = (lo + draw(51, w / 10), hi - draw(52, w / 10));
        let (z0, z1) = (lo, hi - draw(53, w / 6));
        let corner = |x: i64, z: i64| {
            let (i, j) = frame.place(x, z);
            let (i, j) = (
                (i > frame.x + w / 2) as usize,
                (j > frame.z + w / 2) as usize,
            );
            cut[j * 2 + i]
        };
        let cuts = [(0, 0), (w - 1, 0), (0, w - 1), (w - 1, w - 1)].map(|(x, z)| corner(x, z));
        let ring = self.rank < 3 && cuts.iter().all(|&c| c >= w / 4);
        let (sx, sz) = (x1 - x0, z1 - z0);
        let round = ring.then(|| Mask::form(Form::Round, (x0, z0), (sx, sz)));
        let outline = Mask::of((0, 0), (w, w), |x, z| {
            if let Some(round) = &round {
                return round.has(x, z);
            }
            let (a, b) = (x - x0, z - z0);
            let (c, d) = (sx - 1 - a, sz - 1 - b);
            a >= 0
                && b >= 0
                && c >= 0
                && d >= 0
                && a + b >= cuts[0]
                && c + b >= cuts[1]
                && a + d >= cuts[2]
                && c + d >= cuts[3]
        });
        let top = self.height();
        let thick = 4;
        for (side, &there) in sides.iter().enumerate() {
            if side == 0 || there {
                let edge = edge(&outline, side, w / 2);
                let main = match side {
                    0 => self.rank > 0 || chance(h, 54, 50),
                    _ => self.rank > 1 && chance(h, 54, 50),
                };
                self.gate(side, w / 2, edge, (0, top), (thick + 3, main));
            }
        }
        Curtain {
            outline,
            thick,
            base: 0,
            top,
        }
    }

    fn gate(
        &mut self,
        side: usize,
        middle: i64,
        edge: i64,
        (base, top): (i64, i64),
        (deep, towers): (i64, bool),
    ) {
        let g = Gate {
            side,
            middle,
            edge,
            deep,
            base,
            top,
            towers,
        };
        self.gates.push(g);
        if towers {
            let n = self.wide(if self.rank == 0 { 10 } else { 12 });
            let more = 1 + (self.h >> 20) as usize % 2;
            for a in [-BLOCK / 2 - n, BLOCK / 2] {
                let (at, _) = g.rect((a, -3), (n, n));
                self.tower(at, n, (base, top), more, 60);
            }
        }
    }

    /// The least `n` or more that a tower with stairs in it can be.
    fn wide(&self, n: i64) -> i64 {
        if self.form == Form::Square {
            n
        } else {
            n.max(12)
        }
    }

    /// Put up a tower on a wall, `more` storeys over it, unless something's
    /// there.
    fn tower(&mut self, at: (i64, i64), n: i64, (base, top): (i64, i64), more: usize, k: u64) {
        let h = rnd(self.h, k + 100 * self.towers.len() as u64);
        let rect = |(x, z): (i64, i64), n: i64, by: i64| (x - by, z - by, x + n + by, z + n + by);
        let a = rect(at, n, 0);
        let clear = self.towers.iter().all(|t| {
            let b = rect(t.at, t.size.0, 2);
            a.2 <= b.0 || b.2 <= a.0 || a.3 <= b.1 || b.3 <= a.1
        });
        let gate = self.gates.iter().any(|g| {
            let ((x, z), (w, d)) = g.block();
            a.0 < x + w && a.2 > x && a.1 < z + d && a.3 > z
        });
        let within = a.0 >= 1 && a.1 >= 1 && a.2 < self.w && a.3 < self.w;
        if !clear || gate || !within {
            return;
        }
        let up = top - base;
        let mut lifts = if up >= 2 * LIFT {
            vec![up - LIFT, LIFT]
        } else {
            vec![up]
        };
        lifts.extend(std::iter::repeat_n(LIFT, more));
        // A few are unlike the others.
        let roof = if chance(h, 1, 20) {
            pick(h, 2, &[Roof::Open, Roof::Cone(2)])
        } else {
            self.roof
        };
        let roof = match roof {
            Roof::Slopes if self.form != Form::Square => Roof::Cone(1),
            Roof::Cone(_) if self.form == Form::Square => Roof::Slopes,
            r => r,
        };
        self.towers.push(Tower {
            at,
            size: (n, n),
            form: self.form,
            thick: 1,
            base,
            lifts,
            roof,
            openings: Vec::new(),
            stairs: None,
            keep: false,
            h,
        });
    }

    /// Towers at a wall's corners, and along it where it's long.
    fn corners(&mut self, c: &Curtain) {
        let o = &c.outline;
        let n = self.wide(if self.rank == 0 { 10 } else { 12 });
        let span = (c.base, c.top);
        let (lo, size) = o.bounds();
        let hi = (lo.0 + size.0, lo.1 + size.1);
        let (cx, cz) = (lo.0 + size.0 / 2, lo.1 + size.1 / 2);
        let more = |k: u64, h: u64| 1 + (rnd(h, k) % 2) as usize;
        let mut spots: Vec<((i64, i64), usize)> = Vec::new();
        for (k, (x, z)) in [(lo.0, lo.1), (hi.0, lo.1), (lo.0, hi.1), (hi.0, hi.1)]
            .into_iter()
            .enumerate()
        {
            // Inwards along x and z to where the wall is.
            let (dx, dz) = ((cx - x).signum(), (cz - z).signum());
            let (x, z) = (x - (dx < 0) as i64, z - (dz < 0) as i64);
            let reach = (hi.0 - lo.0).min(hi.1 - lo.1) / 2;
            let on = |a: i64, b: i64| o.has(x + dx * a, z + dz * b);
            let cut = (0..reach).find(|&a| on(a, 0)).unwrap_or(reach);
            // The middle of a tower that stands out by two studs.
            let r = n / 2 - 2;
            let more = more(200 + k as u64, self.h);
            if cut <= 20 {
                let e = (0..reach).find(|&a| on(a, a)).unwrap_or(0);
                let r = if cut == 0 { r } else { r - 1 };
                spots.push(((x + dx * (e + r), z + dz * (e + r)), more));
            } else {
                let e = (0..reach).find(|&b| on(cut, b)).unwrap_or(0);
                let f = (0..reach).find(|&a| on(a, cut)).unwrap_or(0);
                spots.push(((x + dx * cut, z + dz * (e + r)), more));
                spots.push(((x + dx * (f + r), z + dz * cut), more));
            }
        }
        // Halfway from a gate or a side's middle to the corner.
        for side in 0..4 {
            let long = if side < 2 { hi.0 - lo.0 } else { hi.1 - lo.1 };
            let mid = if side < 2 { lo.0 + hi.0 } else { lo.1 + hi.1 } / 2;
            let gated = self
                .gates
                .iter()
                .any(|g| g.side == side && g.base == c.base);
            let at: &[i64] = if long < 72 {
                &[]
            } else if gated {
                &[-1, 1]
            } else if long < 100 {
                &[0]
            } else {
                &[-1, 0, 1]
            };
            for a in at {
                let a = mid + a * (long * 5 / 16);
                let e = edge(o, side, a);
                let r = n / 2 - 2;
                let p = match side {
                    0 => (a, e + r),
                    1 => (a, e - r),
                    2 => (e + r, a),
                    _ => (e - r, a),
                };
                spots.push((p, 0));
            }
        }
        for ((x, z), more) in spots {
            // (They all have to be higher than the wall.)
            self.tower((x - n / 2, z - n / 2), n, span, more.max(1), 300);
        }
    }

    /// A second wall round the back of the biggest castles, on raised
    /// ground.
    fn inner(&mut self, outer: &Curtain) -> Curtain {
        let h = self.h;
        let ward = outer.ward();
        let (long, deep) = if self.rank == 2 {
            (range(h, 60, 26, 29) * 2, range(h, 61, 24, 27) * 2)
        } else {
            (range(h, 60, 30, 36) * 2, range(h, 61, 28, 32) * 2)
        };
        let back = edge(&ward, 1, self.w / 2) + 1;
        let x0 = self.w / 2 - long / 2;
        // (Room for a street behind it, if not for much more.)
        let z0 = back - deep - range(h, 62, 8, 13);
        let outline = |(cut, by): (i64, i64)| {
            Mask::of((0, 0), (self.w, self.w), |x, z| {
                let (a, b) = (x - x0, z - z0 + by);
                let (c, d) = (long - 1 - a, deep - 1 - b);
                a >= 0 && b >= 0 && c >= 0 && d >= 0 && a.min(c) + b.min(d) >= cut
            })
        };
        // Its corners stay clear of the outer wall, so that what's behind it
        // isn't shut in: with its towers, by six studs.
        let clear = |m: &Mask| m.grown(6).iter().all(|(x, z)| ward.has(x, z));
        let cut = pick(h, 63, &[0, 0, 6, 8]);
        // (Further from it, or with more cut off.)
        let (at, outline) = (cut..=16)
            .step_by(2)
            .flat_map(|cut| [0, 4, 8, 12, 16].map(|by| (cut, by)))
            .map(|at| (at, outline(at)))
            .find(|(_, m)| clear(m))
            .unwrap_or_else(|| ((cut, 0), outline((cut, 0))));
        let z0 = z0 - at.1;
        let base = range(h, 64, 2, 5);
        let up = if outer.top > 9 {
            2 * LIFT
        } else {
            pick(h, 65, &[9, 2 * LIFT])
        };
        let top = base + up;
        let curtain = Curtain {
            outline,
            thick: 3,
            base,
            top,
        };
        self.gate(0, self.w / 2, z0, (base, top), (6, chance(h, 66, 60)));
        self.corners(&curtain);
        curtain
    }

    /// The keep, at the back of the innermost ward.
    fn keep(&mut self, c: &Curtain) {
        let h = rnd(self.h, 70);
        let ward = c.ward();
        let form = pick(
            h,
            1,
            &[Form::Square, Form::Square, Form::Octagon, Form::Round],
        );
        let thick = 1 + (self.rank > 1) as i64;
        let sizes: &[(i64, i64)] = match (form, self.rank) {
            (Form::Square, 0) => &[(18, 18), (22, 16)],
            (Form::Square, 1) => &[(20, 20), (24, 18), (26, 16)],
            (Form::Square, _) => &[(22, 22), (26, 20), (28, 18)],
            (_, 0 | 1) => &[(20, 20)],
            _ => &[(24, 24)],
        };
        let back = edge(&ward, 1, self.w / 2) + 1;
        // As far back as other towers and gates let it be, or a smaller one.
        let clear = |(x, z): (i64, i64), size: (i64, i64)| {
            let off = |(p, q): Rect| {
                p.0 >= x + size.0 + 2
                    || p.0 + q.0 + 2 <= x
                    || p.1 >= z + size.1 + 2
                    || p.1 + q.1 + 2 <= z
            };
            self.towers.iter().all(|t| off((t.at, t.size)))
                && self.gates.iter().all(|g| off(g.block()))
        };
        let start = rnd(h, 2) as usize % sizes.len();
        let sizes = sizes.iter().cycle().skip(start).take(sizes.len());
        let (size, at) = sizes
            .chain([&(22, 18), &(20, 20)])
            // (Only square ones are longer than they're wide.)
            .filter(|s| form == Form::Square || s.0 == s.1)
            .find_map(|&size| {
                let x = self.w / 2 - size.0 / 2;
                let mut far = (3..14).map(|by| (x, back - size.1 - by));
                Some((size, far.find(|&at| clear(at, size))?))
            })
            .unwrap_or(((20, 20), (self.w / 2 - 10, back - 26)));
        let roof = match form {
            Form::Square => pick(h, 4, &[Roof::Open, Roof::Open, Roof::Slopes]),
            _ => pick(h, 4, &[Roof::Open, Roof::Cone(1), Roof::Cone(2)]),
        };
        let floors = 3 + (self.rank.min(2) + (h >> 40) as usize % 2).min(2);
        self.towers.push(Tower {
            at,
            size,
            form,
            thick,
            base: c.base,
            lifts: vec![LIFT; floors],
            roof,
            openings: Vec::new(),
            stairs: None,
            keep: true,
            h,
        });
    }

    /// Doors for every tower: into its ward, and onto the walls.
    fn open_up(&mut self, curtains: &[Curtain]) {
        let walks: Vec<Mask> = (curtains.iter())
            .map(|c| {
                let mut m = c.walk();
                for g in self.gates.iter().filter(|g| g.base == c.base) {
                    let (at, size) = g.rect((-BLOCK / 2, 0), (BLOCK, g.deep - 1));
                    m.rect(at, size, true);
                }
                m
            })
            .collect();
        let wards: Vec<Mask> = curtains.iter().map(Curtain::ward).collect();
        let middle = |m: &Tower| (m.at.0 + m.size.0 / 2, m.at.1 + m.size.1 / 2);
        for t in &mut self.towers {
            let Some(k) = curtains.iter().position(|c| c.base == t.base) else {
                continue;
            };
            let (x, z) = middle(t);
            // Towards the middle first, a keep's always to the front.
            let mut sides = [0, 1, 2, 3];
            let hub = wards[k]
                .iter()
                .fold((0, 0, 0), |a, p| (a.0 + p.0, a.1 + p.1, a.2 + 1));
            let hub = (hub.0 / hub.2.max(1), hub.1 / hub.2.max(1));
            sides.sort_by_key(|&s| {
                let (dx, dz) = super::mask::SIDES[s];
                -((hub.0 - x) * dx + (hub.1 - z) * dz)
            });
            if t.keep {
                sides = [0, 1, 2, 3];
            }
            // (Not where a gate is: what's behind it is the way in.)
            let mut open = wards[k].clone();
            for g in &self.gates {
                let (at, size) = g.rect((-BLOCK / 2 - 1, -1), (BLOCK + 2, g.deep + 4));
                open.rect(at, size, false);
            }
            let door = sides.iter().find_map(|&s| t.way((s, 0), &open));
            t.openings.extend(door);
            if !t.keep {
                let floor = if t.lifts[0] < curtains[k].top - curtains[k].base {
                    2
                } else {
                    1
                };
                for s in 0..4 {
                    let way = t.way((s, floor), &walks[k]);
                    t.openings.extend(way);
                }
            }
            t.climb();
            // Without stairs there's no use in battlements.
            if t.stairs.is_none() && t.roof == Roof::Open {
                t.roof = if t.form == Form::Square {
                    Roof::Slopes
                } else {
                    Roof::Cone(2)
                };
            }
        }
    }

    /// The wards' ground, with the ways in from the gates and to the doors
    /// of the towers.
    fn ground(&self, curtains: &[Curtain]) -> Ground {
        let mut g = Ground::new(self.w);
        for (k, c) in curtains.iter().enumerate() {
            if k > 0 {
                let round = c.outline.grown(1);
                for (x, z) in round.iter() {
                    g.set(((x, z), (1, 1)), Cell::Out);
                }
            }
            g.open(&c.ward(), k as u8 + 1);
        }
        for t in &self.towers {
            let round = t.mask().grown(1).without(&t.mask());
            for (x, z) in round.iter() {
                if g.cell(x, z) == Cell::Free {
                    g.set(((x, z), (1, 1)), Cell::Gap);
                }
            }
            for (x, z) in t.mask().iter() {
                g.set(((x, z), (1, 1)), Cell::Out);
            }
        }
        for gate in &self.gates {
            let (at, size) = gate.rect((-BLOCK / 2 - 1, -1), (BLOCK + 2, gate.deep + 3));
            for (x, z) in Mask::of(at, size, |_, _| true).iter() {
                if g.cell(x, z) == Cell::Free {
                    g.set(((x, z), (1, 1)), Cell::Gap);
                }
            }
            g.set(gate.block(), Cell::Out);
            if gate.base > 0 {
                let (at, size) = gate.steps();
                g.set((at, size), Cell::Taken);
            }
        }
        // The way in, from the first gate to the next, or to the keep.
        let keep = self.towers.iter().find(|t| t.keep).expect("there's one");
        let first = &self.gates[0];
        let from = first.edge + first.deep - 1;
        let to = keep.at.1;
        let inner = self.gates.iter().find(|g| g.base > 0);
        let x = self.w / 2 - WAY / 2;
        let mut ways = vec![(from, inner.map_or(to, |g| g.steps().0.1))];
        if let Some(g) = inner {
            ways.push((g.edge + g.deep - 1, to));
        }
        for (a, b) in ways {
            g.set(((x, a), (WAY, b - a)), Cell::Path);
        }
        for gate in &self.gates {
            let behind = |a: i64| {
                let (at, _) = gate.rect((a, gate.deep - 1), (2, 2));
                [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| (at.0 + i, at.1 + j))
            };
            for a in [-3, -1, 1] {
                g.lead(behind(a));
            }
        }
        for t in &self.towers {
            for o in t.openings.iter().filter(|o| o.floor == 0) {
                let (dx, dz) = super::mask::SIDES[o.side];
                let ((x, z), (w, d)) = (o.at, o.size);
                let from = match (dx, dz) {
                    (0, -1) => (x, z - 2),
                    (0, _) => (x, z + d),
                    (-1, _) => (x - 2, z),
                    _ => (x + w, z),
                };
                g.lead([(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| (from.0 + i, from.1 + j)));
            }
        }
        g
    }

    /// Find places for all that's in the wards, the biggest first.
    fn settle(&self, g: &mut Ground, curtains: &[Curtain]) -> Vec<Lot> {
        use What::*;
        let up = |c: &Curtain| Stairs(c.top - c.base);
        let c = &curtains[0];
        let mut outer = vec![up(c), up(c)];
        let mut inner = Vec::new();
        match self.rank {
            0 => outer.extend([
                Stables, Smithy, Store, House, Well, House, Hay, Garden, Cart,
            ]),
            1 => outer.extend([
                Hall, Chapel, Stables, Barracks, Smithy, Kitchen, Well, Store, House, House, Stall,
                Stall, House, Garden, Yard, Cart, Hay, Logs, House, Tree, Tree, Tree,
            ]),
            _ => {
                let c = &curtains[1];
                inner.extend([
                    up(c),
                    Hall,
                    Chapel,
                    Fountain,
                    Kitchen,
                    House,
                    Garden,
                    Well,
                    Tree,
                ]);
                outer.extend([
                    Stables, Barracks, Smithy, Yard, Store, Well, Stall, Stall, Stall, Kitchen,
                    Barracks, House, House, House, House, Store, Stall, House, House, House,
                    Garden, House, Cart, Hay, Logs, House, House, Stables, Hay, Garden, Cart, Tree,
                    Tree, Tree, Tree,
                ]);
                if self.rank > 2 {
                    outer.extend([
                        Chapel, House, House, House, Well, House, House, Store, House, House,
                        Garden, Stall, Stall, House, House, Tree, Tree, Tree, Tree, Logs,
                    ]);
                }
            }
        }
        let mut lots: Vec<Lot> = Vec::new();
        let zones = [(inner, curtains.len() - 1), (outer, 0)];
        // What there's no room for by the keep goes in the outer ward.
        let mut left = Vec::new();
        for (mut list, k) in zones {
            let first = list.len().min(2);
            list.splice(first..first, std::mem::take(&mut left));
            let c = &curtains[k];
            let walk = c.walk();
            let gate = self.gates.iter().find(|g| g.base == c.base);
            let gate = gate.expect("each has one");
            // The middle of what's happening is some way in from its gate.
            let middle = (self.w / 2, gate.edge + if k == 0 { 24 } else { 16 });
            for (n, what) in list.into_iter().enumerate() {
                let h = rnd(self.h, (1000 * (k + 1) + n) as u64);
                // Not each has everything.
                if !matches!(what, Stairs(_)) && n > 3 && chance(h, 9, 12) {
                    continue;
                }
                let lot = g.find(what, (k as u8 + 1, c.base), &walk, middle, h);
                if lot.is_none() && k > 0 && matches!(what, Hall | Chapel) {
                    left.push(what);
                }
                lots.extend(lot);
            }
        }
        lots
    }
}

/// The outermost stud of `m` from one side, along a line at `a`.
fn edge(m: &Mask, side: usize, a: i64) -> i64 {
    let has = |i: &i64| if side < 2 { m.has(a, *i) } else { m.has(*i, a) };
    let mut all = 0..if side < 2 { m.z + m.d } else { m.x + m.w };
    let found = if side.is_multiple_of(2) {
        all.find(has)
    } else {
        all.rev().find(has)
    };
    found.unwrap_or(a)
}
