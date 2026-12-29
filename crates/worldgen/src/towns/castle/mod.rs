//! Castles: walls on an outline that keeps to the level land, with towers at
//! its corners and gates where roads come in, a keep at the back, and
//! between them what a small town has. The biggest have a second wall round
//! the keep, on higher ground. No two are planned alike.
//!
//! A castle's planned first ([`plan::Castle`]), which says where everything
//! is and what's dug and raised for it, and built from that.

use brickstead_common::shape::{TORCH, TORCH_ON_WALL};

use super::*;
use crate::noise::chance;
use look::Look;
use mask::{Form, Mask};
use plan::Castle;
use works::{Of, Over, Sizes, Works};

mod furnish;
mod houses;
mod look;
mod lots;
mod mask;
mod plan;
mod rooms;
#[cfg(test)]
mod tests;
mod tower;
mod walls;
mod works;
mod yard;

/// How many studs a castle's square can be wide, moat and all.
pub(super) const SIZES: [i64; 4] = [80, 112, 144, 176];

static PLANS: Kept<Arc<Castle>> = Kept::new(256);
thread_local! {
    static LAST_PLANS: Latest<Arc<Castle>> = const { Latest::new() };
}

/// The plan of the castle that's town `t`.
fn planned(seed: u64, t: &Town) -> Arc<Castle> {
    let key = (seed, t.x0.div_euclid(TOWN), t.z0.div_euclid(TOWN));
    PLANS.get_near(&LAST_PLANS, key, || {
        let roads = crate::roads::arrivals(seed, t);
        Arc::new(Castle::plan(seed, t, &roads))
    })
}

/// How high the land is at (x, z) in castle `t`, and what water stands over
/// it, where it was dug for a moat or raised.
pub(super) fn land(seed: u64, t: &Town, x: i64, z: i64) -> Option<(i64, Option<i64>)> {
    planned(seed, t).land(x.div_euclid(STUD), z.div_euclid(STUD))
}

pub(super) fn castle(b: &mut Build, seed: u64, t: &Town) {
    let plan = planned(seed, t);
    let works = plan.build(b.s);
    b.out.extend(works.b.out);
}

impl Castle {
    /// All that's built of it, where it is in the world.
    fn build<'a>(&self, s: &'a crate::structures::Shapes) -> Works<'a> {
        let mut works = self.build_apart(s);
        self.frame.turn(&mut works.b);
        for p in &mut works.b.out {
            p.0.y += self.ground;
        }
        works
    }

    /// The same, by itself: from its own corner and ground, its front to
    /// low z.
    fn build_apart<'a>(&self, s: &'a crate::structures::Shapes) -> Works<'a> {
        let look = &self.look;
        let mut b = Works::new(s, Sizes::new(s), (self.w, self.w));
        b.speckle = Some((look.stone, look.speckle));
        b.frame = Some(self.frame);
        b.raised = self.raised.as_ref().map(|r| (r.0.clone(), r.1 * COURSE));
        if self.ruin {
            self.fall(&mut b);
        }
        for t in &self.towers {
            let from = b.b.out.len();
            t.build(&mut b, look);
            // (A bit of wall by a doorway in a round one, now and then.)
            b.settle(from, 0);
        }
        b.over = Over::Unseen;
        for g in &self.gates {
            if g.base > 0 {
                g.build_steps(&mut b, look);
            }
            g.build(&mut b, look);
        }
        let mut towers = Mask::of((0, 0), (self.w, self.w), |_, _| false);
        self.towers.iter().for_each(|t| towers.add(&t.mask()));
        for c in &self.curtains {
            c.build(&mut b, &towers, look);
        }
        b.over = Over::All;
        for lot in &self.lots {
            let f = lot.at;
            let mut on = b.apart((f.w, f.d));
            on.lot(lot, look);
            b.adopt(on, f, lot.level * COURSE);
        }
        for &(at, along_z) in &self.bridges {
            walls::bridge(&mut b, at, along_z, look);
        }
        if !self.ruin {
            for t in &self.towers {
                rooms::furnish(&mut b, t, look, self.h);
            }
            for g in &self.gates {
                g.doors(&mut b);
            }
            self.dress(&mut b);
        }
        self.pave(&mut b);
        if self.ruin {
            self.overgrow(&mut b);
            b.settle(0, 0);
        }
        b
    }

    fn pave(&self, b: &mut Works) {
        let look = &self.look;
        let h = self.h;
        // Of a ruin's paving there's some left.
        let left = |x: i64, z: i64| !self.ruin || crate::noise::hash2(h, x / 3, z / 3) % 5 < 2;
        let mut levels = vec![0];
        levels.extend(self.raised.as_ref().map(|r| r.1 * COURSE));
        for y in levels {
            b.lay(&self.paths, y, (Of::Tile, false), |x, z| {
                (self.level((x, z)) == y && left(x, z)).then_some(look.path)
            });
            b.lay(&self.court, y, (Of::Tile, false), |x, z| {
                (self.level((x, z)) == y && left(x, z)).then_some(look.paving)
            });
        }
    }

    /// Lights along the ways, banners on the keep, and things left by the
    /// walls.
    fn dress(&self, b: &mut Works) {
        let look = &self.look;
        for g in &self.gates {
            for (a, i) in [
                (-5, g.deep),
                (4, g.deep),
                (-5, g.deep + 14),
                (4, g.deep + 14),
            ] {
                let (at, _) = g.rect((a, i), (1, 1));
                if self.clear(at) {
                    yard::beacon(b, (at.0, self.level(at), at.1), look);
                }
            }
        }
        for (n, c) in self.curtains.iter().enumerate() {
            let ward = c.ward();
            let edge = ward.ring(2);
            for k in 0..14 * (n as u64 + 1) * self.w as u64 / 80 {
                let h = rnd(self.h, 5000 + 100 * n as u64 + k);
                let (x, z) = (range(h, 1, 0, self.w - 2), range(h, 2, 0, self.w - 2));
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| (x + i, z + j));
                if four.iter().all(|&p| edge.has(p.0, p.1) && self.clear(p)) {
                    yard::clutter(b, (x, c.base * COURSE, z), h);
                }
            }
        }
    }

    /// How high the ground is at a stud, moat aside.
    fn level(&self, (x, z): (i64, i64)) -> i64 {
        let up = self.raised.as_ref().filter(|r| r.0.has(x, z));
        up.map_or(0, |r| r.1 * COURSE)
    }

    /// Whether nothing's planned at a stud, not even a path.
    fn clear(&self, (x, z): (i64, i64)) -> bool {
        !self.paths.has(x, z)
            && self.lots.iter().all(|l| {
                let ((a, c), (w, d)) = l.rect();
                !(a - 1..=a + w).contains(&x) || !(c - 1..=c + d).contains(&z)
            })
    }

    /// Let it have fallen down: how much of it stands goes up and down from
    /// one place to the next, but gates have held.
    fn fall(&self, b: &mut Works) {
        const EVERY: i64 = 7;
        let h = self.h;
        let at = |i: i64, j: i64| (crate::noise::hash2(h, i, j) % 13) as i64;
        let gates: Vec<_> = self.gates.iter().map(|g| g.block()).collect();
        b.ruin(|x, z| {
            let by = |v: i64, a: i64, n: i64| v >= a - 1 && v < a + n + 1;
            if gates
                .iter()
                .any(|&((a, c), (w, d))| by(x, a, w) && by(z, c, d))
            {
                return i64::MAX;
            }
            let (i, j) = (x / EVERY, z / EVERY);
            let (u, v) = (x % EVERY, z % EVERY);
            let mix = |a: i64, b: i64, t: i64| a * (EVERY - t) + b * t;
            let up = mix(
                mix(at(i, j), at(i + 1, j), u),
                mix(at(i, j + 1), at(i + 1, j + 1), u),
                v,
            );
            // (A keep's walls stand longest.)
            let keep = self.towers.iter().any(|t| t.keep && t.mask().has(x, z));
            (up / (EVERY * EVERY) + if keep { 9 } else { 0 }) * COURSE
        });
    }

    /// What grows in a ruin, what fell, and what nobody's found.
    fn overgrow(&self, b: &mut Works) {
        let look = &self.look;
        let wards: Vec<Mask> = self.curtains.iter().map(|c| c.ward()).collect();
        for k in 0..self.w as u64 * 2 {
            let h = rnd(self.h, 9000 + k);
            let (x, z) = (range(h, 1, 0, self.w - 4), range(h, 2, 0, self.w - 4));
            let y = self.level((x, z));
            let whole = |n: i64| {
                (0..n * n).all(|k| {
                    let (i, j) = (x + k % n, z + k / n);
                    wards[0].has(i, j) && self.level((i, j)) == y && b.free((i, j), (y, y + PLATE))
                })
            };
            match h % 10 {
                0..4 if whole(2) => {
                    let c = if h & 1024 == 0 { look.stone } else { look.trim };
                    b.try_put("brick_2x2", (x, y, z), 0, c);
                    if h & 2048 == 0 {
                        b.try_put("brick_1x2", (x, y + COURSE, z), 0, c);
                    }
                }
                4..9 if whole(1) => {
                    let name = pick(h, 3, &["plant", "fern", "grass_tall"]);
                    b.try_put(name, (x, y, z), 0, colour::LEAF_DARK);
                }
                _ => {}
            }
        }
        // Under what's left of the keep.
        for t in self.towers.iter().filter(|t| t.keep) {
            let y = t.base * COURSE + PLATE;
            let ((x, z), (w, _)) = (t.at, t.size);
            let found = (z + 4..z + t.size.1 - 3)
                .flat_map(|j| (x + 3..x + w - 6).map(move |i| (i, j)))
                .any(|(i, j)| furnish::chest(b, (i, y, j)));
            debug_assert!(found || t.size.0 < 14, "no room for its treasure");
        }
    }
}

impl Works<'_> {
    /// Build what's on a lot, by itself.
    fn lot(&mut self, lot: &lots::Lot, look: &Look) {
        use lots::What::*;
        let h = lot.h;
        match lot.what {
            Stairs(up) => walls::stairs(self, self.w, up, look),
            Hall => houses::hall(self, look, h),
            Chapel => houses::chapel(self, look, h),
            Barracks => houses::barracks(self, look, h),
            Stables => houses::stables(self, look, h),
            Smithy => houses::smithy(self, look, h),
            Store => houses::store(self, look, h),
            Kitchen => houses::kitchen(self, look, h),
            House => houses::house(self, look, h),
            Well => yard::well(self, look),
            Fountain => self.with(|b| fountain(b, 0, 0, 0)),
            Stall => yard::stall(self, look, h),
            Garden => yard::garden(self, look, h),
            Yard => yard::training(self, look),
            Cart => yard::cart(self, h),
            Hay => yard::hay(self, h),
            Logs => yard::logs(self, h),
            Tree => self.with(|b| park_tree(b, 0, 0, 0, look.leaves)),
        }
    }
}
