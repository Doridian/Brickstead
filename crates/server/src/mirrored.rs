//! The part of the world constructs can touch, which the physics has a copy
//! of: which that is, and whether it's still as it was.

use std::collections::{HashMap, HashSet};

use glam::I64Vec3;
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SectionPos, WorldBox};
use superbrick_worldgen::SEA_LEVEL;

use crate::constructs::Construct;
use crate::sections::sections_round;
use crate::{Server, TICK_HZ};

/// The part of the world the physics has a copy of: round each construct
/// that isn't held, and the versions its sections were then.
#[derive(Default)]
pub(crate) struct Mirrored {
    pub round: HashMap<rapier3d::prelude::RigidBodyHandle, WorldBox>,
    pub sections: Vec<(SectionPos, Option<u64>)>,
}

impl Server {
    /// Whether the physics still has all of the world that constructs could
    /// meet this tick, as it is now.
    pub(crate) fn is_mirrored(&self) -> bool {
        let same =
            |(p, v): &(SectionPos, Option<u64>)| self.world.section(*p).map(|s| s.version()) == *v;
        let held = |c: &&Construct| self.physics.is_held(c.body);
        self.mirrored.sections.iter().all(same)
            && self.constructs.iter().filter(|c| !held(c)).all(|c| {
                let b = self.physics.bounds(c.body);
                // As far as it gets, and the water round it that says how
                // high the waves are there.
                let far = self.physics.speed(c.body) * 2.0 / TICK_HZ as f64;
                let reach = I64Vec3::splat(2 * superbrick_worldgen::swell::CELL + 10 + far as i64);
                (self.mirrored.round.get(&c.body)).is_some_and(|r| {
                    r.min.cmple(b.min - reach).all() && r.max.cmpge(b.max + reach).all()
                })
            })
    }

    /// Show the physics the world round each construct: enough of it that
    /// this needn't be done every tick.
    pub(crate) fn mirror(&mut self) {
        self.mirrored.round = (self.constructs.iter())
            .filter(|c| !self.physics.is_held(c.body))
            .map(|c| (c.body, round_about(self.physics.bounds(c.body))))
            .collect();
        let regions = merged(self.mirrored.round.values().copied().collect());
        let mut sections = HashSet::new();
        for &r in &regions {
            let r = self.felt_round(r);
            self.load_around(r);
            sections.extend(sections_round(r));
        }
        self.mirrored.sections = (sections.into_iter())
            .map(|p| (p, self.world.section(p).map(|s| s.version())))
            .collect();
        self.physics.sync_statics(&self.reg, &self.world, &regions);
    }

    /// `region` round a construct, and on a great ocean all the water under
    /// it its waves reach.
    pub(crate) fn felt_round(&self, mut region: WorldBox) -> WorldBox {
        if self.physics.rough_at(region) {
            let deep = superbrick_worldgen::swell::FULL_DEPTH as i64;
            region.min.y = region.min.y.min(SEA_LEVEL - deep);
            region.max.y = region.max.y.max(SEA_LEVEL + 1);
        }
        region
    }
}

/// `boxes`, with those that mostly overlap made one.
pub(crate) fn merged(boxes: Vec<WorldBox>) -> Vec<WorldBox> {
    let volume = |b: &WorldBox| (b.max - b.min).as_dvec3().element_product();
    let mut out: Vec<WorldBox> = Vec::new();
    for mut b in boxes {
        while let Some((k, both)) = out.iter().enumerate().find_map(|(k, o)| {
            let both = WorldBox {
                min: b.min.min(o.min),
                max: b.max.max(o.max),
            };
            (volume(&both) <= volume(&b) + volume(o)).then_some((k, both))
        }) {
            out.swap_remove(k);
            b = both;
        }
        out.push(b);
    }
    out
}

/// What's round a construct with bounds `b` that it could meet for a while.
pub(crate) fn round_about(b: WorldBox) -> WorldBox {
    let margin = I64Vec3::new(200, MAX_BRICK_EXTENT as i64, 200);
    WorldBox {
        min: b.min - margin,
        max: b.max + margin,
    }
}
