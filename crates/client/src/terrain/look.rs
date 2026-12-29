//! What's where: the ground, the sea, the bricks, for aiming and walking.

use super::*;

impl Terrain {
    /// How high the sea stands at (x, z), if it's breaking there now.
    pub fn breaking_at(&self, x: f64, z: f64) -> Option<f64> {
        use brickstead_worldgen::{SEA_LEVEL, biome};
        let s = self.surface.as_ref()?;
        let height = s.sea.height(x, z, s.secs);
        // (Out where it has all of the swell.)
        (s.sea.breaking(height) > 0.5 && biome::natural_height(self.seed(), x, z) < -900.0)
            .then_some(SEA_LEVEL as f64 + height)
    }

    /// How high the lava at `at`'s x and z stands, if it lies open within
    /// 500 units over or under it.
    pub fn lava_top(&self, at: glam::DVec3) -> Option<f64> {
        use brickstead_common::water::{Fluid, Q};
        let stud = brickstead_common::lattice::UNITS_PER_STUD as i64;
        let p = at.floor().as_i64vec3();
        let (x, z) = (p.x.div_euclid(stud), p.z.div_euclid(stud));
        let spans = self
            .world
            .fluid_spans(x, z, (p.y - 500) * Q, (p.y + 500) * Q);
        let top = spans
            .iter()
            .rev()
            .find(|s| s.3 == Fluid::Lava)?
            .1
            .div_euclid(Q);
        let over = WorldBox {
            min: I64Vec3::new(p.x, top, p.z),
            max: I64Vec3::new(p.x + 1, top + 12, p.z + 1),
        };
        let mut open = top < p.y + 499;
        self.world.query(&self.ctx.reg, over, |_, _| open = false);
        open.then_some(top as f64)
    }

    /// How high the land and what's built about (x, z) reach, as generated.
    pub fn tops(&self, x: f64, z: f64) -> f64 {
        let at = I64Vec3::new(x as i64, 0, z as i64);
        let origin = SectionPos::containing(at).origin();
        let built = self.ctx.wg.built_top(origin).map_or(f64::MIN, |y| y as f64);
        self.ground(x, z).max(built)
    }

    /// How high the land is at (x, z), as generated, near or far.
    pub fn ground(&self, x: f64, z: f64) -> f64 {
        self.ctx.wg.surface_height(x as i64, z as i64) as f64
    }

    /// How high the sea stands at (x, z), and how far that is over its
    /// level, if a wave is running up against rocks there now.
    pub fn slaps_at(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        use brickstead_worldgen::{SEA_LEVEL, biome};
        let s = self.surface.as_ref()?;
        let sea = s.sea_at(x, z);
        let (now, soon) = (sea.height(x, z, s.secs), sea.height(x, z, s.secs + 0.1));
        if now < 10.0 || soon < now {
            return None;
        }
        let ground = |x: f64, z: f64| biome::natural_height(self.seed(), x, z);
        let level = SEA_LEVEL as f64;
        let beside = [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0)];
        if ground(x, z) > level - 12.0
            || !beside
                .into_iter()
                .any(|(dx, dz)| ground(x + dx, z + dz) > level + 24.0)
        {
            return None;
        }
        let rise = crate::physics::Surface::part(&sea, self, x, z) * now;
        (rise > 8.0).then_some((level + rise, rise))
    }

    /// The first brick along a ray, with the face hit and the distance.
    /// (Water isn't bricks: aiming goes through it.)
    pub fn raycast(&self, origin: DVec3, dir: DVec3, max: f64) -> Option<(Brick, Dir, f64)> {
        let hit = self
            .world
            .raycast_by(&self.ctx.reg, origin, dir, max, |_| true)?;
        Some((self.world.get(hit.brick)?, hit.face, hit.t))
    }

    /// [`Self::raycast`] through grass and other soft plants.
    pub fn raycast_firm(&self, origin: DVec3, dir: DVec3, max: f64) -> Option<(Brick, Dir, f64)> {
        let reg = &self.ctx.reg;
        let hit = self.world.raycast_by(reg, origin, dir, max, |b| {
            !reg.get(b.kind.shape).is_some_and(|s| s.is_soft())
        })?;
        Some((self.world.get(hit.brick)?, hit.face, hit.t))
    }

    /// The tips of the stalactites within `far` of `eye` that drip, which is
    /// one in four, and how high what's under each is.
    pub fn dripping(&self, eye: DVec3, far: f64) -> Vec<(DVec3, f64)> {
        let reg = &self.ctx.reg;
        let ids = brickstead_common::shape::STALACTITES.map(|name| reg.by_name(name));
        let region = WorldBox {
            min: (eye - far).floor().as_i64vec3(),
            max: (eye + far).ceil().as_i64vec3(),
        };
        let mut tips = Vec::new();
        self.world.query(reg, region, |_, b| {
            let own = brickstead_worldgen::noise::hash3(0xd21, b.pos.x, b.pos.y, b.pos.z);
            if !own.is_multiple_of(4) || !ids.contains(&Some(b.kind.shape)) {
                return;
            }
            let boxes = reg.get(b.kind.shape).map(|s| s.placed_boxes(b.orient));
            let lowest = (boxes.into_iter().flatten())
                .map(|bx| bx.to_world(b.pos))
                .min_by_key(|bx| bx.min.y);
            if let Some(tip) = lowest {
                let middle = (tip.min + tip.max).as_dvec3() / 2.0;
                tips.push(middle.with_y(tip.min.y as f64 - 1.0));
            }
        });
        let floor = |tip: DVec3| {
            let t = (self.raycast_firm(tip, DVec3::NEG_Y, 600.0)).map_or(600.0, |hit| hit.2);
            tip.y - t
        };
        tips.into_iter().map(|t| (t, floor(t))).collect()
    }

    /// Every occupancy box of the bricks whose bounds meet `region`: what
    /// walking collides with. (Plants don't: they give way.)
    pub fn solid_boxes(&self, region: WorldBox, mut f: impl FnMut(WorldBox)) {
        self.solid_bricks(region, |_, b| f(b));
    }

    /// As [`Self::solid_boxes`], each with its brick.
    pub fn solid_bricks(&self, region: WorldBox, mut f: impl FnMut(&Brick, WorldBox)) {
        let reg = &self.ctx.reg;
        self.world.query(reg, region, |_, b| {
            let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                return;
            };
            for bx in shape.placed_boxes(b.orient) {
                f(&b, bx.to_world(b.pos));
            }
        });
    }

    /// The fluids meeting `region`, as a box per stud column's span (its
    /// level rounded up to a unit).
    pub fn fluid_boxes(&self, region: WorldBox, mut f: impl FnMut(WorldBox, Fluid)) {
        let q = brickstead_common::water::Q;
        let stud = brickstead_common::lattice::UNITS_PER_STUD as i64;
        for z in region.min.z.div_euclid(stud)..=(region.max.z - 1).div_euclid(stud) {
            for x in region.min.x.div_euclid(stud)..=(region.max.x - 1).div_euclid(stud) {
                for (lo, hi, _, fluid) in
                    self.world
                        .fluid_spans(x, z, region.min.y * q, region.max.y * q)
                {
                    let b = WorldBox {
                        min: I64Vec3::new(x * stud, lo.div_euclid(q), z * stud),
                        max: I64Vec3::new(
                            (x + 1) * stud,
                            (hi + q - 1).div_euclid(q),
                            (z + 1) * stud,
                        ),
                    };
                    f(b, fluid);
                }
            }
        }
    }

    /// Whether we have the section at `p` (or know it's empty sky), so
    /// what's solid there is known.
    pub fn has_section(&self, p: DVec3) -> bool {
        let pos = SectionPos::containing(p.floor().as_i64vec3());
        self.known.contains(&pos)
            || self
                .columns
                .get(&column(pos))
                .is_some_and(|&top| pos.0.y > top)
    }
}
