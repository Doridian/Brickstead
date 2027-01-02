//! What's asleep where water comes wakes up to float, and what water leaves to
//! lie down: a boat in a dry dock would stay at the bottom of it else, as only
//! bricks that change next to it wake it.

use std::collections::BTreeSet;

use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::Map;
use brickstead_common::water::{COLS, Q};
use brickstead_common::world::World;
use glam::DVec3;

use crate::Server;

/// By how much (units) the water has to have gone up or down.
const STIRS: i64 = 2;
/// How far over and under its middle (units) it's looked for.
const REACH: i64 = 80;

/// The columns of sections whose water changed.
pub type Changed = Map<SectionPos, BTreeSet<(usize, usize)>>;

/// How high the water at `at` stands, or the next under it: no higher nor lower
/// than is looked. (A film lifts nothing, and one that comes and goes would keep
/// what lies in it awake.)
pub fn water_at(world: &World, at: DVec3) -> Option<i64> {
    let p = at.floor().as_i64vec3();
    let (x, z) = (p.x.div_euclid(10), p.z.div_euclid(10));
    let spans = world.fluid_spans(x, z, (p.y - REACH) * Q, (p.y + REACH) * Q);
    (spans.iter().rev())
        .find(|s| s.0 <= p.y * Q && s.1 - s.0 >= STIRS * Q && !s.3.rises())
        .map(|s| s.1.div_euclid(Q))
}

impl Server {
    /// Wake what sleeps where the water went up or down.
    pub(crate) fn lift_sleepers(&mut self, changed: &Changed) {
        for c in &mut self.constructs {
            if !c.asleep || self.physics.is_held(c.body) {
                continue;
            }
            let (at, _) = self.physics.pose(c.body);
            let p = at.floor().as_i64vec3();
            let side = COLS as i64;
            let column = (
                p.x.div_euclid(10).rem_euclid(side) as usize,
                p.z.div_euclid(10).rem_euclid(side) as usize,
            );
            let near = [0, -REACH, REACH].into_iter().any(|up| {
                let pos = SectionPos::containing(p.with_y(p.y + up));
                changed.get(&pos).is_some_and(|c| c.contains(&column))
            });
            if !near {
                continue;
            }
            let is = water_at(&self.world, at);
            // (One that was saved asleep isn't known.)
            let same = match (c.water, is) {
                (Some(Some(was)), Some(is)) => (was - is).abs() < STIRS,
                (Some(was), is) => was == is,
                (None, _) => false,
            };
            if !same {
                self.physics.wake(c.body);
            }
        }
    }
}
