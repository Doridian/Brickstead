//! The brick world: sections keyed by position, with placement rules that
//! span section borders.

use std::sync::Arc;

use glam::{DVec3, I64Vec3, IVec3};
use thiserror::Error;

use crate::cable::{Cable, LocalCable};
use crate::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox, exists, split};
use crate::orientation::{Dir, Orientation};
use crate::quick::Map;
use crate::section::{BrickFlags, Section, SectionBrick, Slot};
use crate::shape::{BrickKind, ShapeId, ShapeRegistry};
use crate::water::{Fluid, Span};

/// A brick with a world position: the minimum corner of its bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Brick {
    pub kind: BrickKind,
    pub pos: I64Vec3,
    pub orient: Orientation,
    pub flags: BrickFlags,
    /// Its setting, for a brick that has one (a key sensor's key).
    pub state: u32,
}

/// Identifies a brick independent of storage slots: no two bricks can share
/// shape, position and orientation, since they would overlap completely.
/// This is what the network and other processes use to name a brick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BrickKey {
    pub shape: ShapeId,
    pub pos: I64Vec3,
    pub orient: Orientation,
}

impl Brick {
    pub fn key(&self) -> BrickKey {
        BrickKey {
            shape: self.kind.shape,
            pos: self.pos,
            orient: self.orient,
        }
    }
}

/// In-process handle to a stored brick. Invalid once that brick is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BrickRef {
    pub section: SectionPos,
    pub slot: Slot,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlaceError {
    #[error("unknown shape {0:?}")]
    UnknownShape(ShapeId),
    #[error("overlaps an existing brick")]
    Overlap(BrickRef),
}

/// A stretch of a stud column full of a fluid: from, up to (world steps of
/// `1 / water::Q` unit), whether it's natural, and which fluid.
pub type FluidSpan = (i64, i64, bool, Fluid);

/// Sections are shared copy-on-write, so cloning a world or handing a
/// few sections to another thread copies pointers, not bricks.
#[derive(Clone, Debug, Default)]
pub struct World {
    sections: Map<SectionPos, Arc<Section>>,
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn section(&self, pos: SectionPos) -> Option<&Section> {
        self.sections.get(&pos).map(|s| &**s)
    }

    /// The shared handle to a section, for cheap snapshots.
    pub fn section_arc(&self, pos: SectionPos) -> Option<&Arc<Section>> {
        self.sections.get(&pos)
    }

    pub fn sections(&self) -> impl Iterator<Item = (SectionPos, &Section)> {
        self.sections.iter().map(|(&p, s)| (p, &**s))
    }

    pub fn insert_section(
        &mut self,
        pos: SectionPos,
        section: impl Into<Arc<Section>>,
    ) -> Option<Arc<Section>> {
        self.sections.insert(pos, section.into())
    }

    pub fn remove_section(&mut self, pos: SectionPos) -> Option<Arc<Section>> {
        self.sections.remove(&pos)
    }

    /// Only the water of [`fluid_spans`](Self::fluid_spans), as (lo, hi,
    /// natural).
    pub fn water_spans(&self, x: i64, z: i64, lo: i64, hi: i64) -> Vec<(i64, i64, bool)> {
        self.fluid_spans(x, z, lo, hi)
            .into_iter()
            .filter(|s| s.3 == Fluid::Water)
            .map(|(a, b, natural, _)| (a, b, natural))
            .collect()
    }

    /// The fluids in stud column (x, z) from height `lo` up to `hi` (world
    /// steps of a sixteenth of a unit, `water.rs`), as (lo, hi, natural, fluid) in the same,
    /// merged across sections. Sections not here have none.
    pub fn fluid_spans(&self, x: i64, z: i64, lo: i64, hi: i64) -> Vec<FluidSpan> {
        let (q, size) = (crate::water::Q, SECTION_SIZE as i64);
        let side = crate::water::COLS as i64;
        let (sx, sz) = (x.div_euclid(side), z.div_euclid(side));
        let (cx, cz) = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        let mut out: Vec<FluidSpan> = Vec::new();
        let (first, last) = (lo.div_euclid(size * q), (hi - 1).div_euclid(size * q));
        for sy in first..=last {
            let Some(section) = self
                .sections
                .get(&SectionPos(IVec3::new(sx as i32, sy as i32, sz as i32)))
            else {
                continue;
            };
            let base = sy * size * q;
            for sp in section.water().column(cx, cz) {
                let (a, b) = ((base + sp.lo as i64).max(lo), (base + sp.hi as i64).min(hi));
                if b <= a {
                    continue;
                }
                match out.last_mut() {
                    Some(l) if l.1 == a && l.2 == sp.natural && l.3 == sp.fluid => l.1 = b,
                    _ => out.push((a, b, sp.natural, sp.fluid)),
                }
            }
        }
        out
    }

    /// How the water of column (x, z) with its top at `top` (steps) runs
    /// (units a second along x and z), if that's known and it does.
    pub fn run_at(&self, x: i64, z: i64, top: i64) -> Option<[f32; 2]> {
        use crate::water::{CELL, COLS, Q, RUN};
        let (tall, side) = (SECTION_SIZE as i64 * Q, COLS as i64);
        let last = top - 1;
        let pos = SectionPos(IVec3::new(
            x.div_euclid(side) as i32,
            last.div_euclid(tall) as i32,
            z.div_euclid(side) as i32,
        ));
        let water = self.section(pos)?.water();
        let (x, z) = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        let layer = (last.rem_euclid(tall) / CELL) as u8;
        // (What falls on it may reach a little over what lies there.)
        let near = |r: &&(u8, _)| r.0 <= layer && layer - r.0 < 4;
        let run = water.runs(x, z).iter().rfind(near)?.1;
        Some(run.map(|v| v as f32 * RUN))
    }

    /// Have the water of column (x, z) of section `pos` run like that
    /// (`Water::set_runs`), if the section's there.
    pub fn set_runs(
        &mut self,
        pos: SectionPos,
        (x, z): (usize, usize),
        runs: Vec<(u8, crate::water::Runs)>,
    ) {
        if let Some(s) = self.sections.get_mut(&pos) {
            Arc::make_mut(s).set_runs(x, z, runs);
        }
    }

    /// Whether the world point `p` (units) is in water.
    pub fn wet_at(&self, p: DVec3) -> bool {
        self.fluid_at(p) == Some(Fluid::Water)
    }

    /// The fluid at world point `p` (units), if it's in one.
    pub fn fluid_at(&self, p: DVec3) -> Option<Fluid> {
        let (q, stud) = (
            crate::water::Q as f64,
            crate::lattice::UNITS_PER_STUD as f64,
        );
        let (x, z) = ((p.x / stud).floor() as i64, (p.z / stud).floor() as i64);
        let y = (p.y * q).floor() as i64;
        self.fluid_spans(x, z, y, y + 1).first().map(|s| s.3)
    }

    /// [`set_fluid`](Self::set_fluid) with only water.
    pub fn set_water(
        &mut self,
        x: i64,
        z: i64,
        lo: i64,
        hi: i64,
        spans: &[(i64, i64, bool)],
    ) -> Vec<SectionPos> {
        let spans: Vec<FluidSpan> = spans
            .iter()
            .map(|&(a, b, natural)| (a, b, natural, Fluid::Water))
            .collect();
        self.set_fluid(x, z, lo, hi, &spans)
    }

    /// Replace the fluids in stud column (x, z) from `lo` up to `hi`
    /// (world steps of `1 / Q` unit) with `spans` (in the same; clipped to that
    /// range). Returns the sections it changed (a section not here is
    /// made, if it gets water).
    pub fn set_fluid(
        &mut self,
        x: i64,
        z: i64,
        lo: i64,
        hi: i64,
        spans: &[FluidSpan],
    ) -> Vec<SectionPos> {
        let (q, size) = (crate::water::Q, SECTION_SIZE as i64);
        let side = crate::water::COLS as i64;
        let (sx, sz) = (x.div_euclid(side), z.div_euclid(side));
        let (cx, cz) = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        let mut changed = Vec::new();
        let (first, last) = (lo.div_euclid(size * q), (hi - 1).div_euclid(size * q));
        for sy in first..=last {
            let pos = SectionPos(IVec3::new(sx as i32, sy as i32, sz as i32));
            let base = sy * size * q;
            let local = |v: i64| (v - base).clamp(0, size * q) as u16;
            let wets = spans
                .iter()
                .any(|&(l, h, ..)| local(l.max(lo)) < local(h.min(hi)));
            if !self.sections.contains_key(&pos) && !wets {
                continue;
            }
            let section = self.sections.entry(pos).or_default();
            let (a, b) = (local(lo), local(hi));
            let mut kept = crate::water::cut(section.water().column(cx, cz), a, b);
            for &(l, h, natural, fluid) in spans {
                let (l, h) = (local(l.max(lo)), local(h.min(hi)));
                if h > l {
                    kept.push(crate::water::Span {
                        lo: l,
                        hi: h,
                        natural,
                        fluid,
                    });
                }
            }
            if crate::water::normalise(kept.clone()) != section.water().column(cx, cz)
                && Arc::make_mut(section).set_water(cx, cz, kept)
            {
                changed.push(pos);
            }
        }
        changed
    }

    /// Fill box `b` (units) with natural water, on top of what's there.
    pub fn flood(&mut self, b: WorldBox) {
        let (q, stud) = (crate::water::Q, crate::lattice::UNITS_PER_STUD as i64);
        let (lo, hi) = (b.min.y * q, b.max.y * q);
        for z in b.min.z.div_euclid(stud)..=(b.max.z - 1).div_euclid(stud) {
            for x in b.min.x.div_euclid(stud)..=(b.max.x - 1).div_euclid(stud) {
                self.set_water(x, z, lo, hi, &[(lo, hi, true)]);
            }
        }
    }

    pub fn get(&self, r: BrickRef) -> Option<Brick> {
        let b = self.sections.get(&r.section)?.get(r.slot)?;
        Some(to_world(r.section, b))
    }

    /// Bricks whose bounding box intersects `query`.
    pub fn query(&self, reg: &ShapeRegistry, query: WorldBox, f: impl FnMut(BrickRef, Brick)) {
        self.query_by(reg, query, |_| query, f);
    }

    /// The same, but of each section only those in the part of `query` that
    /// `part` says.
    pub fn query_by(
        &self,
        reg: &ShapeRegistry,
        query: WorldBox,
        part: impl Fn(&Section) -> WorldBox,
        mut f: impl FnMut(BrickRef, Brick),
    ) {
        // A brick's bounds lie within [origin, origin + SECTION_SIZE +
        // MAX_BRICK_EXTENT) of its owning section.
        let s = SECTION_SIZE as i64;
        let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
        let lo = (query.min - reach).div_euclid(I64Vec3::splat(s)) + 1;
        let hi = (query.max - 1).div_euclid(I64Vec3::splat(s));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let pos = SectionPos(IVec3::new(x as i32, y as i32, z as i32));
                    let Some(section) = self.sections.get(&pos) else {
                        continue;
                    };
                    let local = part(section).relative_to(pos.origin());
                    section.query(reg, local, |slot, b| {
                        f(BrickRef { section: pos, slot }, to_world(pos, b))
                    });
                }
            }
        }
    }

    /// The first stored brick whose occupancy overlaps `brick`'s.
    pub fn find_overlap(
        &self,
        reg: &ShapeRegistry,
        brick: &Brick,
    ) -> Result<Option<BrickRef>, PlaceError> {
        let shape = reg
            .get(brick.kind.shape)
            .ok_or(PlaceError::UnknownShape(brick.kind.shape))?;
        let boxes: Vec<WorldBox> = shape
            .placed_boxes(brick.orient)
            .map(|b| b.to_world(brick.pos))
            .collect();
        let bounds = shape.placed_bounds(brick.orient).to_world(brick.pos);
        let mut found = None;
        self.query(reg, bounds, |r, other| {
            if found.is_some() {
                return;
            }
            let other_shape = reg
                .get(other.kind.shape)
                .expect("stored shapes are registered");
            let hit = other_shape
                .placed_boxes(other.orient)
                .map(|b| b.to_world(other.pos))
                .any(|ob| boxes.iter().any(|b| b.intersects(ob)));
            if hit {
                found = Some(r);
            }
        });
        Ok(found)
    }

    /// Every brick `brick` would overlap.
    pub fn overlapping(&self, reg: &ShapeRegistry, brick: &Brick) -> Vec<Brick> {
        let Some(shape) = reg.get(brick.kind.shape) else {
            return Vec::new();
        };
        let boxes: Vec<WorldBox> = shape
            .placed_boxes(brick.orient)
            .map(|b| b.to_world(brick.pos))
            .collect();
        let bounds = shape.placed_bounds(brick.orient).to_world(brick.pos);
        let mut out = Vec::new();
        self.query(reg, bounds, |_, other| {
            let hit = reg.get(other.kind.shape).is_some_and(|s| {
                s.placed_boxes(other.orient)
                    .map(|b| b.to_world(other.pos))
                    .any(|ob| boxes.iter().any(|b| b.intersects(ob)))
            });
            if hit {
                out.push(other);
            }
        });
        out
    }

    pub fn place(&mut self, reg: &ShapeRegistry, brick: Brick) -> Result<BrickRef, PlaceError> {
        if let Some(r) = self.find_overlap(reg, &brick)? {
            return Err(PlaceError::Overlap(r));
        }
        let (section, local) = split(brick.pos);
        let slot = Arc::make_mut(self.sections.entry(section).or_default()).insert(
            reg,
            SectionBrick {
                kind: brick.kind,
                pos: local,
                orient: brick.orient,
                flags: brick.flags,
                state: brick.state,
            },
        );
        Ok(BrickRef { section, slot })
    }

    /// Change `brick`'s setting, if it's here. Returns the brick as it
    /// was.
    pub fn set_state(&mut self, reg: &ShapeRegistry, brick: &Brick, v: u32) -> Option<Brick> {
        let r = self.find(reg, brick.key())?;
        let was = self.get(r)?;
        Arc::make_mut(self.sections.get_mut(&r.section)?).set_state(r.slot, v);
        Some(was)
    }

    pub fn remove(&mut self, reg: &ShapeRegistry, r: BrickRef) -> Option<Brick> {
        let b = Arc::make_mut(self.sections.get_mut(&r.section)?).remove(reg, r.slot)?;
        Some(to_world(r.section, b))
    }

    /// String a cable (§5.4) in the section that keeps it. Returns that
    /// section, or None if it's there already or there's no room.
    pub fn add_cable(&mut self, c: &Cable) -> Option<SectionPos> {
        let section = c.section();
        Arc::make_mut(self.sections.entry(section).or_default())
            .add_cable(LocalCable::local(c))
            .then_some(section)
    }

    /// Take a cable down, if it's there (strung either way round).
    pub fn remove_cable(&mut self, c: &Cable) -> Option<SectionPos> {
        let flipped = Cable {
            a: c.b,
            b: c.a,
            da: c.db,
            db: c.da,
            ..*c
        };
        for c in [*c, flipped] {
            let section = c.section();
            if let Some(s) = self.sections.get_mut(&section)
                && s.cables().contains(&LocalCable::local(&c))
            {
                Arc::make_mut(s).remove_cable(&LocalCable::local(&c));
                return Some(section);
            }
        }
        None
    }

    /// Every cable kept by the sections within `reach` sections of `pos`
    /// (cables reach at most a section from where they're kept).
    pub fn cables_near(&self, pos: SectionPos, reach: i32) -> Vec<Cable> {
        let mut out = Vec::new();
        for z in -reach..=reach {
            for y in -reach..=reach {
                for x in -reach..=reach {
                    let p = SectionPos(pos.0 + glam::IVec3::new(x, y, z));
                    if let Some(s) = self.sections.get(&p) {
                        out.extend(s.cables().iter().map(|c| c.world(p)));
                    }
                }
            }
        }
        out
    }

    /// Set a section's version, as when undoing a predicted edit.
    pub fn set_version(&mut self, pos: SectionPos, version: u64) {
        if let Some(s) = self.sections.get_mut(&pos) {
            Arc::make_mut(s).set_version(version);
        }
    }

    /// Have cells of column (x, z) of section `pos` hold loose fluid
    /// (`Water::refill`). Returns whether that changed anything.
    pub fn refill(
        &mut self,
        pos: SectionPos,
        (x, z): (usize, usize),
        cells: &[(u16, u16, Fluid)],
        new: &mut Vec<Span>,
    ) -> bool {
        Arc::make_mut(self.sections.entry(pos).or_default()).refill(x, z, cells, new)
    }

    /// Look a brick up by its [`BrickKey`].
    pub fn find(&self, reg: &ShapeRegistry, key: BrickKey) -> Option<BrickRef> {
        let shape = reg.get(key.shape)?;
        let (section, local) = split(key.pos);
        let s = self.sections.get(&section)?;
        let bounds = shape.placed_bounds(key.orient).translate(local.get());
        let mut found = None;
        s.query(reg, bounds, |slot, b| {
            if b.pos == local && b.kind.shape == key.shape && b.orient == key.orient {
                found = Some(BrickRef { section, slot });
            }
        });
        found
    }
}

/// Where a ray first enters a brick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub brick: BrickRef,
    /// Distance along the ray, in units.
    pub t: f64,
    /// The face that was hit.
    pub face: Dir,
}

/// Length of each stretch of ray queried at once, in units.
const RAY_STEP: f64 = 64.0;

impl World {
    /// The first brick a ray hits within `max` units. `dir` must be
    /// normalised. Bricks the ray starts inside are ignored.
    pub fn raycast(
        &self,
        reg: &ShapeRegistry,
        origin: DVec3,
        dir: DVec3,
        max: f64,
    ) -> Option<RayHit> {
        self.raycast_by(reg, origin, dir, max, |_| true)
    }

    /// [`World::raycast`], passing through bricks `hits` turns down.
    pub fn raycast_by(
        &self,
        reg: &ShapeRegistry,
        origin: DVec3,
        dir: DVec3,
        max: f64,
        hits: impl Fn(&Brick) -> bool,
    ) -> Option<RayHit> {
        let mut best: Option<RayHit> = None;
        // (From there on nothing can be hit, and sums overflow.)
        if !origin.is_finite() || !exists(origin.as_i64vec3()) || !dir.is_finite() {
            return None;
        }
        let mut t0 = 0.0;
        while t0 < max {
            let t1 = (t0 + RAY_STEP).min(max);
            let (a, b) = (origin + dir * t0, origin + dir * t1);
            let query = WorldBox {
                min: a.min(b).floor().as_i64vec3() - 1,
                max: a.max(b).ceil().as_i64vec3() + 1,
            };
            self.query(reg, query, |r, brick| {
                let Some(shape) = reg.get(brick.kind.shape) else {
                    return;
                };
                if !hits(&brick) {
                    return;
                }
                for bx in shape.placed_boxes(brick.orient) {
                    // Relative to the origin, so f64 stays exact.
                    let lo = (brick.pos + bx.min.as_i64vec3()).as_dvec3() - origin;
                    let hi = (brick.pos + bx.max.as_i64vec3()).as_dvec3() - origin;
                    if let Some((t, face)) = ray_box(dir, lo, hi)
                        && t <= max
                        && best.is_none_or(|h| t < h.t)
                    {
                        best = Some(RayHit { brick: r, t, face });
                    }
                }
            });
            // A hit before t1 can't be beaten by anything further on:
            // whatever the ray enters earlier was in this or an earlier query.
            if best.is_some_and(|h| h.t <= t1) {
                return best;
            }
            t0 = t1;
        }
        best
    }
}

/// Slab test for a ray from the origin. Returns the entry distance and
/// the face entered, or `None` on a miss or when the origin is inside.
pub fn ray_box(dir: DVec3, lo: DVec3, hi: DVec3) -> Option<(f64, Dir)> {
    let mut enter = f64::NEG_INFINITY;
    let mut exit = f64::INFINITY;
    let mut face = Dir::PosY;
    for a in 0..3 {
        if dir[a] == 0.0 {
            if lo[a] > 0.0 || hi[a] < 0.0 {
                return None;
            }
            continue;
        }
        let (n, f) = (lo[a] / dir[a], hi[a] / dir[a]);
        let (near, far) = (n.min(f), n.max(f));
        if near > enter {
            enter = near;
            // Entering through the min side means the face points -axis.
            let negative = dir[a] > 0.0;
            face = match (a, negative) {
                (0, true) => Dir::NegX,
                (0, false) => Dir::PosX,
                (1, true) => Dir::NegY,
                (1, false) => Dir::PosY,
                (_, true) => Dir::NegZ,
                (_, false) => Dir::PosZ,
            };
        }
        exit = exit.min(far);
    }
    (enter <= exit && enter >= 0.0).then_some((enter, face))
}

fn to_world(section: SectionPos, b: SectionBrick) -> Brick {
    Brick {
        kind: b.kind,
        pos: section.origin() + b.pos.get().as_i64vec3(),
        orient: b.orient,
        flags: b.flags,
        state: b.state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Colour;

    fn brick(reg: &ShapeRegistry, name: &str, pos: I64Vec3, orient: Orientation) -> Brick {
        Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: Colour(0),
            },
            pos,
            orient,
            flags: BrickFlags::default(),
            state: 0,
        }
    }

    #[test]
    fn raycast_finds_the_nearest_face() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        let near = w
            .place(
                &reg,
                brick(
                    &reg,
                    "brick_2x2",
                    I64Vec3::new(0, 0, 0),
                    Orientation::IDENTITY,
                ),
            )
            .unwrap();
        let far = w
            .place(
                &reg,
                brick(
                    &reg,
                    "brick_2x2",
                    I64Vec3::new(0, 0, -500),
                    Orientation::IDENTITY,
                ),
            )
            .unwrap();
        // Looking down at the top of the first brick from above.
        let down = w
            .raycast(&reg, DVec3::new(10.0, 100.0, 10.0), DVec3::NEG_Y, 1000.0)
            .unwrap();
        assert_eq!((down.brick, down.face), (near, Dir::PosY));
        assert!((down.t - 88.0).abs() < 1e-9);
        // Along -Z from in front: hits the near one's +Z face first.
        let along = DVec3::new(10.0, 6.0, 300.0);
        let h = w.raycast(&reg, along, DVec3::NEG_Z, 2000.0).unwrap();
        assert_eq!((h.brick, h.face), (near, Dir::PosZ));
        // Without the near one, finds the far one several steps away,
        // across the section border.
        w.remove(&reg, near);
        let h = w.raycast(&reg, along, DVec3::NEG_Z, 2000.0).unwrap();
        assert_eq!((h.brick, h.face), (far, Dir::PosZ));
        assert!((h.t - 780.0).abs() < 1e-9);
        // Out of reach, or pointing away.
        assert!(w.raycast(&reg, along, DVec3::NEG_Z, 700.0).is_none());
        assert!(w.raycast(&reg, along, DVec3::Z, 2000.0).is_none());
    }

    #[test]
    fn rejects_overlap_across_section_border() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        // 2x4 along +Z from z = 620 reaches z = 660, into the next section.
        let a = brick(
            &reg,
            "brick_2x4",
            I64Vec3::new(0, 0, 620),
            Orientation::IDENTITY,
        );
        let r = w.place(&reg, a).unwrap();
        let b = brick(
            &reg,
            "brick_1x1",
            I64Vec3::new(10, 0, 650),
            Orientation::IDENTITY,
        );
        assert_eq!(w.place(&reg, b), Err(PlaceError::Overlap(r)));
        // Directly next to it is fine, and so is on top.
        let c = brick(
            &reg,
            "brick_1x1",
            I64Vec3::new(20, 0, 650),
            Orientation::IDENTITY,
        );
        let d = brick(
            &reg,
            "plate_1x1",
            I64Vec3::new(10, 12, 650),
            Orientation::IDENTITY,
        );
        w.place(&reg, c).unwrap();
        w.place(&reg, d).unwrap();
    }

    #[test]
    fn negative_coordinates_and_rotation() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        // Turned 90°, a 2x4 is 40 wide in X and 20 deep in Z.
        let a = brick(
            &reg,
            "brick_2x4",
            I64Vec3::new(-30, -12, -10),
            Orientation::yaw(1),
        );
        w.place(&reg, a).unwrap();
        let inside = brick(
            &reg,
            "plate_1x1",
            I64Vec3::new(0, -4, 0),
            Orientation::IDENTITY,
        );
        assert!(matches!(w.place(&reg, inside), Err(PlaceError::Overlap(_))));
        let past = brick(
            &reg,
            "plate_1x1",
            I64Vec3::new(10, -4, 0),
            Orientation::IDENTITY,
        );
        w.place(&reg, past).unwrap();
    }

    #[test]
    fn find_by_key_and_remove() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        let a = brick(
            &reg,
            "brick_2x2",
            I64Vec3::new(-640, 0, 5),
            Orientation::yaw(2),
        );
        let r = w.place(&reg, a).unwrap();
        assert_eq!(w.find(&reg, a.key()), Some(r));
        assert_eq!(w.get(r), Some(a));
        assert_eq!(w.remove(&reg, r), Some(a));
        assert_eq!(w.find(&reg, a.key()), None);
        w.place(&reg, a).unwrap();
    }
}
