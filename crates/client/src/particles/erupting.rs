//! Volcanoes that erupt: fountains of lava over the crater and where it
//! breaks out under the rim, and rocks thrown out with smoke behind them.
//! Where each bit is follows from the clock alone
//! (`brickstead_worldgen::eruption`), so everybody sees the same, and it's
//! drawn as far off as the mountain is.

use std::collections::HashMap;

use brickstead_common::colour;
use brickstead_common::weather::Forced;
use brickstead_worldgen::biome::natural_height;
use brickstead_worldgen::eruption::{self, Eruption};
use brickstead_worldgen::volcano::{self, Volcano, lot};
use glam::DVec3;

use super::{DRAWN, FAR_SCALE, Kind, MAX, Particle, Particles, SCALE, SectionMesh, fights, meshed};

/// How far off (units) they're drawn.
const SEEN: f64 = 44_000.0;
/// How often (seconds) which there are is looked for.
const LOOKS: f64 = 0.5;
/// Bits a second in the crater's fountain, and in one at a vent; how long
/// they fly, and what pulls them down (slower than it's for what's small).
const MANY: f64 = 90.0;
const FEW: f64 = 16.0;
const FLIES: f64 = 5.0;
const FALLS: f64 = 480.0;
/// Puffs of smoke behind a rock, and how far apart (seconds).
const TRAIL: i64 = 6;
const PUFFS: f64 = 0.16;
/// What's nearer than this to a rock that lands is showered (units).
const SHOWER: f64 = 1800.0;

/// No lump's bigger than this (units).
const BIGGEST: f64 = 60.0;

struct One {
    v: Volcano,
    e: Eruption,
    vents: Vec<DVec3>,
    /// How high the land is where its rocks come down.
    ground: HashMap<i64, f64>,
}

#[derive(Default)]
pub(super) struct Eruptions {
    all: Vec<One>,
    look: f64,
    /// The weather's clock a frame ago.
    secs: f64,
    /// What there is of them in this frame.
    bits: Vec<Particle>,
}

impl Particles {
    /// Those of world `seed` seen from `cam`, at `secs` on the weather's
    /// clock, `dt` seconds after the last frame. None, if they don't here.
    /// Returns where rocks came down near by.
    pub fn eruptions(
        &mut self,
        seed: u64,
        cam: DVec3,
        (secs, forced): (f64, Option<Forced>),
        erupt: bool,
        dt: f64,
    ) -> Vec<DVec3> {
        let mut now = std::mem::take(&mut self.erupting);
        now.look -= dt;
        if now.look <= 0.0 || !erupt {
            now.look = LOOKS;
            now.find(seed, cam, (secs, forced), erupt);
        }
        // (A clock that was set is no reason to have all at once.)
        let was = now.secs.clamp(secs - 0.5, secs);
        now.secs = secs;
        now.bits.clear();
        let mut landed = Vec::new();
        for one in &mut now.all {
            one.fountains(secs, &mut now.bits);
            let One { v, e, ground, .. } = one;
            let mut high = |r: &eruption::Rock| {
                *(ground.entry(r.k)).or_insert_with(|| natural_height(seed, r.to.x, r.to.z))
            };
            for r in e.rocks(v, secs) {
                let y = high(&r);
                fly(&r, secs, y, &mut now.bits);
            }
            for r in e.landing(v, was, secs) {
                let at = r.to.with_y(high(&r));
                if at.distance(cam) < SHOWER {
                    landed.push(at);
                }
            }
        }
        self.erupting = now;
        for at in &landed {
            self.shower(*at);
        }
        landed
    }

    /// Bits and dust where a rock comes down.
    fn shower(&mut self, at: DVec3) {
        for k in 0..26 {
            if self.list.len() >= MAX {
                return;
            }
            let mut some = || 2.0 * self.next() - 1.0;
            let off = DVec3::new(some(), 0.0, some());
            let (up, late) = (self.next(), 0.3 * self.next());
            let (colour, kind, up) = match k % 3 {
                0 => (colour::LAVA, Kind::Blob, 160.0 + 260.0 * up),
                1 => (colour::BASALT, Kind::Blob, 200.0 + 260.0 * up),
                _ => (colour::DARK_GREY, Kind::Dust, 90.0 * up),
            };
            self.list.push(Particle {
                pos: at + 12.0 * off + DVec3::Y * 4.0,
                vel: 150.0 * off + DVec3::Y * up,
                age: late * fights::DUST_LIFE,
                colour: colour.0,
                kind,
            });
        }
    }

    /// Where to draw the eruptions and their meshes, and each's scale: what's
    /// near finely, the rest the coarser the further off it is.
    pub fn eruption_meshes(&self) -> Vec<((DVec3, SectionMesh), f32)> {
        let (Some(eye), bits) = (self.focus, &self.erupting.bits) else {
            return Vec::new();
        };
        if bits.is_empty() {
            return Vec::new();
        }
        let far = |p: &Particle| (p.pos - eye).abs().max_element();
        let most = bits.iter().map(far).fold(0.0, f64::max);
        // (All of each has to fit in: they're big.)
        let near = DRAWN - BIGGEST;
        let middle = near * FAR_SCALE as f64;
        let rest = ((most / near) as f32).max(FAR_SCALE).ceil();
        [
            (0.0..near, SCALE),
            (near..middle, FAR_SCALE),
            (middle..f64::MAX, rest),
        ]
        .into_iter()
        .filter_map(|(range, scale)| {
            let some = (bits.iter()).filter(|p| range.contains(&far(p)));
            meshed(some.map(|p| (p, 1.0)), self.focus, scale).map(|m| (m, scale))
        })
        .collect()
    }
}

impl Eruptions {
    fn find(&mut self, seed: u64, cam: DVec3, (secs, forced): (f64, Option<Forced>), on: bool) {
        let was = std::mem::take(&mut self.all);
        if !on {
            return;
        }
        let (x, z, r) = (cam.x as i64, cam.z as i64, SEEN as i64);
        for v in volcano::near(seed, (x - r, x + r), (z - r, z + r), 0) {
            let Some(e) = eruption::now(&v, secs, forced).filter(|e| secs > e.from) else {
                continue;
            };
            self.all.push(One {
                v,
                e,
                vents: Vec::new(),
                ground: HashMap::new(),
            });
        }
        for one in &mut self.all {
            let old = was.iter().find(|o| o.v == one.v && o.e == one.e);
            one.vents = match old {
                Some(o) => o.vents.clone(),
                None => (one.e.vents(seed, &one.v).into_iter())
                    .map(|(x, z)| (x as f64, z as f64))
                    .map(|(x, z)| DVec3::new(x, natural_height(seed, x, z), z))
                    .collect(),
            };
        }
    }
}

impl One {
    fn fountains(&self, secs: f64, out: &mut Vec<Particle>) {
        let v = &self.v;
        let crater = DVec3::new(v.x as f64, v.lava as f64, v.z as f64);
        self.fountain((crater, 0.35 * v.pool() as f64), MANY, 1.0, secs, out);
        for &at in &self.vents {
            self.fountain((at, 8.0), FEW, 0.3, secs, out);
        }
    }

    /// Lava thrown up out of `at`, so wide, so `many` a second, `high` times
    /// as high as the crater's.
    fn fountain(
        &self,
        (at, wide): (DVec3, f64),
        many: f64,
        high: f64,
        secs: f64,
        out: &mut Vec<Particle>,
    ) {
        let flies = FLIES * high.sqrt();
        let last = (secs * many).floor() as i64;
        for n in (last - (flies * many) as i64)..=last {
            let since = n as f64 / many;
            let power = self.e.power(since);
            let age = secs - since;
            if power <= 0.0 || age < 0.0 {
                continue;
            }
            let key = (at.x as i64, at.z as i64, n);
            let [turn, aside, fast, size] =
                [3, 5, 7, 11].map(|k| lot(key.0 ^ (k << 20), key.1, key.2));
            let turn = turn * std::f64::consts::TAU;
            let way = DVec3::new(turn.cos(), 0.0, turn.sin());
            // (Most go straight up; the highest in the middle.)
            let up = FALLS * flies * 0.5 * (0.45 + 0.75 * fast) * (0.35 + 0.65 * power);
            let speed = way * (aside * aside * 190.0 * high.sqrt());
            let y = up * age - 0.5 * FALLS * age * age;
            if y < -20.0 {
                continue;
            }
            let k = age / flies;
            let big = (14.0 + 30.0 * size) * (0.4 + 0.6 * high);
            out.push(Particle {
                pos: at + way * aside * wide + speed * age + DVec3::Y * y,
                vel: DVec3::ZERO,
                age: 0.0,
                colour: if k > 0.55 + 0.4 * size {
                    colour::MAGMA.0
                } else {
                    colour::LAVA.0
                },
                kind: Kind::Lump(big * (1.0 - 0.5 * k)),
            });
        }
    }
}

/// Rock `r` at `secs`, on its way to land `ground` high, and the smoke behind
/// it.
fn fly(r: &eruption::Rock, secs: f64, ground: f64, out: &mut Vec<Particle>) {
    let mut push = |pos, colour: brickstead_common::shape::Colour, size| {
        out.push(Particle {
            pos,
            vel: DVec3::ZERO,
            age: 0.0,
            colour: colour.0,
            kind: Kind::Lump(size),
        });
    };
    push(r.at(secs, ground), colour::MAGMA, r.size);
    for k in 1..=TRAIL {
        let then = secs - k as f64 * PUFFS;
        if then > r.since {
            let colour = if k == 1 {
                colour::LAVA
            } else {
                colour::DARK_GREY
            };
            let size = r.size * (0.75 - 0.09 * k as f64);
            push(r.at(then, ground), colour, size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn erupting() -> (u64, Volcano, Eruption) {
        let r = (-100_000, 100_000);
        let mut all = volcano::near(55, r, r, 0);
        let (v, e) = (all.find_map(|v| Some((v, eruption::next(&v, 0.0)?)))).unwrap();
        (55, v, e)
    }

    #[test]
    fn an_eruption_is_seen_from_near_by_and_from_afar_while_it_lasts() {
        let (seed, v, e) = erupting();
        let crater = DVec3::new(v.x as f64, v.lava as f64, v.z as f64);
        let mut p = Particles::default();
        for far in [300.0, 1500.0, 9000.0, 40_000.0] {
            let cam = crater + DVec3::new(far, 300.0, 0.0);
            p.focus = Some(cam);
            p.erupting.look = 0.0;
            p.eruptions(seed, cam, (e.from + 60.0, None), true, 0.1);
            let n: usize = (p.eruption_meshes().iter())
                .map(|m| m.0.1.quads.len())
                .sum();
            assert_eq!(n, 6 * p.erupting.bits.len(), "all of it, from {far}");
            assert!((600..6000).contains(&n), "{n} faces");
        }
        for secs in [e.from - 1.0, e.to + 9.0] {
            p.erupting.look = 0.0;
            p.eruptions(seed, crater, (secs, None), true, 0.1);
            assert!(p.eruption_meshes().is_empty());
        }
        p.eruptions(seed, crater, (e.from + 60.0, None), false, 0.1);
        assert!(p.eruption_meshes().is_empty(), "the rule's off");
    }

    #[test]
    fn rocks_throw_up_dust_where_they_land() {
        let (seed, v, e) = erupting();
        let rock = e.landing(&v, e.from, e.to).next().unwrap();
        let mut p = Particles::default();
        let t = rock.lands();
        p.erupting.secs = t - 0.01;
        let landed = p.eruptions(seed, rock.to, (t + 0.01, None), true, 0.02);
        assert_eq!(landed.len(), 1);
        assert!(p.list.len() > 10);
    }
}
