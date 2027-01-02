//! Bolts that packs' things fire, as they're seen to fly: from what they left
//! to the first thing in their way here, or to where the server says. Only it
//! says what they do there.

use brickstead_common::pack::{self, Held};
use glam::{DQuat, DVec3, Vec3};

use crate::avatar::MIDDLE_AT;
use crate::renderer::Placed;
use crate::sight::{Light, Whose};
use crate::terrain::Terrain;
use crate::tools::light::{Shines, Source};

/// As many at once, whatever a server says.
const MOST: usize = 128;
/// So many of them light things, the nearest.
const LIT: usize = 3;
/// Within so many seconds they're on the line they're aimed along, having left
/// beside it.
const JOINS: f64 = 0.12;
/// As near (units) as that, one that ends here and for the server is the same.
const SAME: f64 = 160.0;

struct One {
    who: Option<u32>,
    thing: u8,
    bolt: pack::Bolt,
    from: DVec3,
    dir: DVec3,
    /// Where it leaves, off the line.
    off: DVec3,
    /// How far along it it was as it left, and is.
    left: f64,
    gone: f64,
    number: u32,
}

impl One {
    fn line(&self) -> DVec3 {
        self.from + self.dir * self.gone
    }

    fn at(&self) -> DVec3 {
        let secs = (self.gone - self.left) / self.bolt.speed as f64;
        self.line() + self.off * (1.0 - secs / JOINS).max(0.0)
    }
}

/// Where one of them ended.
pub struct End {
    pub thing: u8,
    pub at: DVec3,
    pub dir: DVec3,
}

#[derive(Default)]
pub struct Bolts {
    all: Vec<One>,
    /// What's ended here just before, and how long ago, which the server may
    /// yet say.
    ended: Vec<(u8, DVec3, f64)>,
    number: u32,
}

impl Bolts {
    /// `who` (nobody else: the player) fires `thing`, its bolt leaving at
    /// `muzzle` and going along `dir` from `from`.
    pub fn add(
        &mut self,
        who: Option<u32>,
        (thing, held): (u8, &Held),
        muzzle: DVec3,
        (from, dir): (DVec3, DVec3),
    ) {
        let Some(f) = &held.fires else { return };
        if self.all.len() >= MOST {
            return;
        }
        self.number = self.number.wrapping_add(1);
        let ahead = (muzzle - from).dot(dir).clamp(0.0, 100.0);
        self.all.push(One {
            who,
            thing,
            bolt: f.bolt,
            from,
            dir,
            off: muzzle - (from + dir * ahead),
            left: ahead,
            gone: ahead,
            number: self.number,
        });
    }

    pub fn clear(&mut self) {
        self.all.clear();
        self.ended.clear();
    }

    /// The server says one of `who`'s ended at `at`. Whether it hadn't here
    /// yet: whom it met may be seen elsewhere here.
    pub fn end(&mut self, who: Option<u32>, thing: u8, at: DVec3) -> bool {
        let known = |e: &(u8, DVec3, f64)| e.0 == thing && e.1.distance(at) < SAME;
        if let Some(k) = self.ended.iter().position(known) {
            self.ended.swap_remove(k);
            return false;
        }
        // (The one nearest its line: it may be some way short of it.)
        let off = |b: &One| {
            let to = at - b.from;
            (to - b.dir * to.dot(b.dir)).length()
        };
        let theirs = |b: &One| b.who == who && b.thing == thing && off(b) < 40.0;
        let first = self.all.iter().position(theirs);
        if let Some(k) = first {
            self.all.remove(k);
        }
        true
    }

    /// `dt` seconds on: which of them end, on what's in their way.
    pub fn step(&mut self, dt: f64, terrain: Option<&Terrain>) -> Vec<End> {
        self.ended.retain_mut(|e| {
            e.2 += dt;
            e.2 < 1.0
        });
        let (mut out, ended) = (Vec::new(), &mut self.ended);
        self.all.retain_mut(|b| {
            let far = (b.bolt.speed as f64 * dt).min(b.bolt.reach as f64 - b.gone);
            if far <= 0.0 {
                return false;
            }
            let from = b.line();
            if let Some(hit) = terrain.and_then(|t| t.raycast(from, b.dir, far)) {
                let at = from + b.dir * hit.2;
                ended.push((b.thing, at, 0.0));
                out.push(End {
                    thing: b.thing,
                    at,
                    dir: b.dir,
                });
                return false;
            }
            b.gone += far;
            true
        });
        out
    }

    /// Where they're drawn: things' meshes start at `first`.
    pub fn placed(&self, first: usize) -> impl Iterator<Item = Placed> {
        self.all.iter().map(move |b| {
            let turn = DQuat::from_rotation_arc(DVec3::NEG_Z, b.dir);
            // (All of it out of the muzzle.)
            let at = b.at() + b.dir * (0.5 * b.bolt.long as f64);
            let middle = turn * DVec3::splat(MIDDLE_AT);
            (first + 2 * b.thing as usize + 1, at - middle, 1.0, turn)
        })
    }

    /// What they light, seen from `eye`.
    pub fn lights(&self, eye: DVec3) -> Vec<Light> {
        let mut lit: Vec<&One> = self.all.iter().filter(|b| b.bolt.light > 0.0).collect();
        lit.sort_by(|a, b| {
            let far = |b: &One| b.at().distance_squared(eye);
            far(a).total_cmp(&far(b))
        });
        let light = |b: &One| Light {
            whose: Whose::Bolt(b.number),
            shines: Shines {
                what: Source::Glow(shade(b.bolt.colour), b.bolt.light),
                at: b.at(),
                dir: b.dir,
            },
            soon: b.dir,
            by: b.at(),
        };
        lit.into_iter().take(LIT).map(light).collect()
    }
}

/// The light something of colour `c` gives: as bright whatever it is.
fn shade(c: u16) -> Vec3 {
    let rgb = brickstead_common::colour::COLOURS
        .get(c as usize)
        .map_or([255; 3], |c| c.rgb);
    let v = Vec3::from_array(rgb.map(|v| (v as f32 / 255.0).powf(2.2)));
    v / v.max_element().max(0.01)
}

#[cfg(test)]
mod tests {
    use brickstead_common::pack::{Fires, Grips, Hits, Shows};

    use super::*;

    fn held() -> Held {
        Held {
            name: "a:b".into(),
            title: "B".into(),
            recipe: Vec::new(),
            boxes: vec![([0; 3], [1; 3], 0)],
            model: [0; 32],
            grips: Grips {
                scale: 1.0,
                grip: [0.0; 3],
                fore: None,
                muzzle: [0.0; 3],
                sight: [0.0; 3],
            },
            fires: Some(Fires {
                pace: 4.0,
                auto: false,
                spread: 0.0,
                aimed: 0.0,
                kick: 0.0,
                sound: None,
                heat: None,
                bolt: pack::Bolt {
                    speed: 2000.0,
                    reach: 3000.0,
                    long: 20.0,
                    thick: 2.0,
                    colour: 0,
                    light: 50.0,
                },
                hits: Hits {
                    players: 0,
                    foes: 0,
                    bricks: 0.0,
                    pushes: false,
                    shows: Shows::Sparks,
                    sound: None,
                },
            }),
        }
    }

    #[test]
    fn a_bolt_leaves_the_muzzle_joins_its_line_and_is_gone_past_its_reach() {
        let mut all = Bolts::default();
        let muzzle = DVec3::new(8.0, -8.0, -30.0);
        all.add(None, (0, &held()), muzzle, (DVec3::ZERO, DVec3::NEG_Z));
        assert!(all.all[0].at().distance(muzzle) < 1e-9);
        assert_eq!(all.lights(DVec3::ZERO).len(), 1);
        for _ in 0..20 {
            assert!(all.step(0.01, None).is_empty());
        }
        let b = &all.all[0];
        assert!((b.at() - DVec3::NEG_Z * 430.0).length() < 1e-6);
        for _ in 0..140 {
            all.step(0.01, None);
        }
        assert_eq!(all.placed(0).count(), 0);
    }

    #[test]
    fn one_the_server_says_hit_somebody_ends_and_nobody_elses_does() {
        let mut all = Bolts::default();
        for who in [Some(1), Some(2)] {
            all.add(who, (0, &held()), DVec3::ZERO, (DVec3::ZERO, DVec3::X));
        }
        all.step(0.1, None);
        assert!(all.end(Some(2), 0, DVec3::X * 300.0));
        assert_eq!(all.all.len(), 1);
        assert_eq!(all.all[0].who, Some(1));
    }

    #[test]
    fn there_are_never_more_than_can_be_drawn() {
        let mut all = Bolts::default();
        for _ in 0..1000 {
            all.add(None, (0, &held()), DVec3::ZERO, (DVec3::ZERO, DVec3::X));
        }
        assert_eq!(all.placed(0).count(), MOST);
        assert!(all.lights(DVec3::ZERO).len() <= LIT);
    }
}
