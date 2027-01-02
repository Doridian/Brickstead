//! Changes to the world: the server's, and our own ahead of its answer.

use super::*;
use crate::glide::Front;

/// Most places where water has come that are kept till they're drawn.
const FRONTS: usize = 64;
/// And of one message, so many.
const A_MESSAGE: usize = 6;

/// A change the server sent to a section: an edit, or water that moved.
#[derive(Clone, Debug)]
pub(super) enum Change {
    Op(EditOp),
    Water(Vec<WaterColumn>),
}

/// One of our own edits, applied before the server confirmed it.
pub(super) struct Prediction {
    pub seq: u32,
    pub op: EditOp,
    /// The brick placed or removed (none for a cable).
    pub brick: Option<Brick>,
    /// The section that owns it, and its version before the edit.
    pub section: SectionPos,
    pub version: u64,
    /// Grass taken out to make room for it, and the version each tuft's
    /// section had before.
    pub cleared: Vec<(Brick, SectionPos, u64)>,
}

impl Terrain {
    /// Whether the server would take `brick` as far as we can tell: it fits
    /// without overlapping anything but water and connects to something
    /// (§6).
    pub fn can_place(&self, brick: &Brick) -> bool {
        connect::placeable(&self.ctx.reg, &self.world, brick)
    }

    /// Apply our own edit `seq` straight away, ahead of the server's answer
    /// (§7.3). Returns false if it can't apply to what we have, in which
    /// case the server would refuse it too.
    pub fn predict(&mut self, seq: u32, op: EditOp) -> bool {
        let section = op.section();
        if !self.known.contains(&section) {
            return false;
        }
        let Some(p) = self.apply_prediction(seq, op) else {
            return false;
        };
        self.predictions.push(p);
        true
    }

    /// Apply `op` without checking versions, remembering how to undo it.
    pub(super) fn apply_prediction(&mut self, seq: u32, op: EditOp) -> Option<Prediction> {
        let reg = &self.ctx.reg;
        let section = op.section();
        let version = self.world.section(section).map_or(0, |s| s.version());
        let mut cleared = Vec::new();
        let brick = match op {
            EditOp::Place(w) => {
                let brick = w.brick(reg)?;
                if !connect::placeable(reg, &self.world, &brick) {
                    return None;
                }
                // (All that can be in its way is grass.)
                for b in self.world.overlapping(reg, &brick) {
                    let r = self.world.find(reg, b.key())?;
                    let v = self.world.section(r.section).map_or(0, |s| s.version());
                    self.world.remove(reg, r)?;
                    cleared.push((b, r.section, v));
                }
                self.world.place(reg, brick).ok()?;
                Some(brick)
            }
            EditOp::Remove(w) => {
                let r = self.world.find(reg, w.key(reg)?)?;
                Some(self.world.remove(reg, r)?)
            }
            EditOp::Cable(c) => {
                self.world.add_cable(&c)?;
                None
            }
            EditOp::Uncable(c) => {
                self.world.remove_cable(&c)?;
                None
            }
            EditOp::Configure { brick: w, .. } => {
                let brick = w.brick(reg)?;
                self.world.set_state(reg, &brick, brick.state)?;
                Some(brick)
            }
        };
        for (b, ..) in &cleared {
            self.remesh_brick(b);
        }
        self.remeshed(&brick, section);
        Some(Prediction {
            seq,
            op,
            brick,
            section,
            version,
            cleared,
        })
    }

    /// Undo every prediction, newest first, back to the server's state.
    pub(super) fn rewind(&mut self) {
        for p in std::mem::take(&mut self.predictions).into_iter().rev() {
            let reg = &self.ctx.reg;
            match (p.op, p.brick) {
                (EditOp::Place(_), Some(brick)) => {
                    if let Some(r) = self.world.find(reg, brick.key()) {
                        self.world.remove(reg, r);
                    }
                }
                (EditOp::Remove(_), Some(brick)) => {
                    let _ = self.world.place(reg, brick);
                }
                (EditOp::Cable(c), _) => {
                    self.world.remove_cable(&c);
                }
                (EditOp::Uncable(c), _) => {
                    self.world.add_cable(&c);
                }
                (EditOp::Configure { from, .. }, Some(brick)) => {
                    self.world.set_state(reg, &brick, from);
                }
                _ => {}
            }
            self.world.set_version(p.section, p.version);
            for (b, section, version) in p.cleared.iter().rev() {
                // (It was there, and what took its place is gone.)
                let _ = self.world.place(&self.ctx.reg, *b);
                self.world.set_version(*section, *version);
                self.remesh_brick(b);
            }
            self.remeshed(&p.brick, p.section);
            self.unwound.push(p);
        }
    }

    /// Apply the rewound predictions again, oldest first, dropping any that
    /// no longer fit the server's state.
    pub(super) fn replay(&mut self) {
        for p in std::mem::take(&mut self.unwound).into_iter().rev() {
            match self.apply_prediction(p.seq, p.op) {
                Some(again) => self.predictions.push(again),
                None => {
                    self.dropped += 1;
                    log::info!("edit {} no longer applies; dropped", p.seq);
                }
            }
        }
    }

    /// Show a change: a brick's, or else a cable's in `section`.
    pub(super) fn remeshed(&mut self, brick: &Option<Brick>, section: SectionPos) {
        match brick {
            Some(b) => self.remesh_brick(b),
            None => self.relight(section),
        }
    }

    pub(super) fn remesh_brick(&mut self, brick: &Brick) {
        let shape = self
            .ctx
            .reg
            .get(brick.kind.shape)
            .expect("checked when applied");
        let size = shape.placed_bounds(brick.orient).max.as_i64vec3();
        self.remesh_around(WorldBox {
            min: brick.pos,
            max: brick.pos + size,
        });
        self.reroof(brick.pos, size);
        self.relight_near(brick.pos, brick.pos + size);
        // Cables kept nearby drape over it, or fall where it was.
        let here = SectionPos::containing(brick.pos);
        let near: Vec<SectionPos> = (-1..=1)
            .flat_map(|z| {
                (-1..=1).flat_map(move |y| (-1..=1).map(move |x| glam::IVec3::new(x, y, z)))
            })
            .map(|d| SectionPos(here.0 + d))
            .filter(|&p| {
                self.world
                    .section(p)
                    .is_some_and(|s| !s.cables().is_empty())
            })
            .collect();
        for p in near {
            self.relight(p);
        }
    }

    /// Relight the sections that light from or around the box `lo..hi`
    /// reaches: further than its bricks touch.
    pub(super) fn relight_near(&mut self, lo: I64Vec3, hi: I64Vec3) {
        for p in super::again::lit_from(lo, hi) {
            self.relight(p);
        }
    }

    /// Mesh (and so light) `p` again if it has been.
    pub(super) fn relight(&mut self, p: SectionPos) {
        self.again(p, None);
    }

    pub(super) fn edit(
        &mut self,
        section: SectionPos,
        from_version: u64,
        op: Change,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let col = column(section);
        let Some(&top) = self.columns.get(&col) else {
            return; // a column we don't have
        };
        if section.0.y > top {
            // Building upwards: everything up to here was empty.
            for y in top + 1..=section.0.y {
                self.known
                    .insert(SectionPos(IVec3::new(section.0.x, y, section.0.z)));
            }
            self.columns.insert(col, section.0.y);
            self.look_whole = true;
        }
        if self.known.contains(&section) {
            self.apply(section, from_version, op, emit);
        } else if self.loading.contains(&section)
            || self.incoming.iter().any(|(p, _)| *p == section)
        {
            self.pending_edits
                .entry(section)
                .or_default()
                .push((from_version, op));
        }
        // Otherwise it's below what we were sent: nothing to show.
    }

    pub(super) fn apply(
        &mut self,
        section: SectionPos,
        from_version: u64,
        change: Change,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let reg = &self.ctx.reg;
        let version = self.world.section(section).map_or(0, |s| s.version());
        let op = match change {
            Change::Op(op) => op,
            Change::Water(columns) => {
                if version == from_version && self.set_water(section, &columns) {
                    return;
                }
                log::warn!(
                    "water in section {:?} (v{from_version}) doesn't fit our v{version}; resyncing",
                    section.0
                );
                self.resync(column(section), emit);
                return;
            }
        };
        let changed = (version == from_version)
            .then(|| match op {
                EditOp::Place(w) => {
                    let brick = w.brick(reg)?;
                    self.world.place(reg, brick).ok()?;
                    Some(Some(brick))
                }
                EditOp::Remove(w) => {
                    let key = w.key(reg)?;
                    let r = self.world.find(reg, key)?;
                    self.world.remove(reg, r).map(Some)
                }
                EditOp::Cable(c) => self.world.add_cable(&c).map(|_| None),
                EditOp::Uncable(c) => self.world.remove_cable(&c).map(|_| None),
                EditOp::Configure { brick: w, .. } => {
                    let brick = w.brick(reg)?;
                    self.world.set_state(reg, &brick, brick.state)?;
                    Some(Some(brick))
                }
            })
            .flatten();
        let Some(brick) = changed else {
            log::warn!(
                "edit to section {:?} (v{from_version}) doesn't fit our v{version}; resyncing",
                section.0
            );
            self.resync(column(section), emit);
            return;
        };
        self.door_moved(op, &brick);
        self.quenched(op, &brick);
        self.remeshed(&brick, section);
    }

    /// Set the water `columns` of `section` (from the server), one version
    /// on, and draw it. Returns whether they made sense.
    pub(super) fn set_water(&mut self, section: SectionPos, columns: &[WaterColumn]) -> bool {
        let Some(cols) = columns
            .iter()
            .map(|c| c.spans())
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        if self.world.section(section).is_none() {
            self.world
                .insert_section(section, brickstead_common::section::Section::new());
        }
        let cols = cols.into_iter().map(|(x, z, real)| {
            let drawn = (self.world.section(section)).map_or(&[][..], |s| s.water().column(x, z));
            let spans = (self.trickles).note(section, (x, z), (drawn, &real), self.clock);
            (x, z, spans)
        });
        let cols = cols.collect();
        self.draw_water(section, cols);
        let mut heats = false;
        for c in columns {
            let at = (
                c.index as usize % brickstead_common::water::COLS,
                c.index as usize / brickstead_common::water::COLS,
            );
            // (Lava's drawn hotter for it; water reads it as it's drawn.)
            let water = self.world.section(section).map(|s| s.water());
            heats |= water.is_some_and(|w| {
                let lava =
                    |s: &brickstead_common::water::Span| s.fluid == Fluid::Lava && !s.natural;
                w.runs(at.0, at.1) != c.runs && w.column(at.0, at.1).iter().any(lava)
            });
            self.world.set_runs(section, at, c.runs.clone());
        }
        if heats {
            self.relight(section);
        }
        let version = self.world.section(section).map_or(0, |s| s.version());
        self.world.set_version(section, version + 1);
        true
    }

    /// Have `cols` of `section` hold that from here on.
    pub(super) fn draw_water(&mut self, section: SectionPos, cols: Vec<crate::trickle::Filled>) {
        let origin = section.origin();
        let (mut lo, mut hi) = (I64Vec3::MAX, I64Vec3::MIN);
        let q = brickstead_common::water::Q as i32;
        let stud = brickstead_common::lattice::UNITS_PER_STUD as i64;
        let base = section.origin().y * q as i64;
        let mut came = Vec::new();
        for (x, z, spans) in cols {
            // Held steady against what we have (`water::steady`): if it's
            // the same, there's nothing to do.
            let old = self
                .world
                .section(section)
                .map(|s| s.water().column(x, z).to_vec())
                .unwrap_or_default();
            let spans = brickstead_common::water::steady(&old, &spans);
            if spans == old {
                continue;
            }
            if self
                .glides
                .note(section, (x, z), (&old, &spans), self.clock)
            {
                let low = spans.last().map_or(0, |s| s.lo) as f64 / q as f64;
                came.push(DVec3::new(
                    (x as f64 + 0.5) * 10.0,
                    low,
                    (z as f64 + 0.5) * 10.0,
                ));
            }
            // Spread the water's new spans over whole sections: what this
            // section holds of each.
            let world_spans: Vec<brickstead_common::world::FluidSpan> = spans
                .iter()
                .map(|s| (base + s.lo as i64, base + s.hi as i64, s.natural, s.fluid))
                .collect();
            let (wx, wz) = (origin.x / stud + x as i64, origin.z / stud + z as i64);
            let top = base + brickstead_common::water::HEIGHT as i64;
            self.world.set_fluid(wx, wz, base, top, &world_spans);
            let at = I64Vec3::new(
                origin.x + x as i64 * stud,
                origin.y,
                origin.z + z as i64 * stud,
            );
            lo = lo.min(at);
            hi = hi.max(at + I64Vec3::new(stud, SECTION_SIZE as i64, stud));
        }
        let every = came.len().div_ceil(A_MESSAGE).max(1);
        let room = FRONTS.saturating_sub(self.news.fronts.len());
        (self.news.fronts).extend(came.iter().step_by(every).take(room).map(|&at| Front {
            at: origin.as_dvec3() + at,
            wide: every,
        }));
        if lo.x <= hi.x {
            self.relight_near(lo, hi);
        }
    }

    /// Mesh again every section owning bricks that touch `b`.
    pub(super) fn remesh_around(&mut self, b: WorldBox) {
        let s = SECTION_SIZE as i64;
        let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
        let lo = (b.min - 1 - reach).div_euclid(I64Vec3::splat(s)) + 1;
        let hi = b.max.div_euclid(I64Vec3::splat(s));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let p = SectionPos(IVec3::new(x as i32, y as i32, z as i32));
                    self.wholly(p);
                    if self.meshing.contains(&p) {
                        self.remesh.insert(p);
                    } else if self.meshed.remove(&p) || self.known.contains(&p) {
                        // The old mesh stays up until the new one replaces it.
                        self.unmeshed.insert(p);
                    }
                }
            }
        }
        self.dirty = true;
    }

    pub(super) fn resync(&mut self, col: Slab, emit: &mut impl FnMut(TerrainEvent)) {
        self.going.insert(col);
        self.forget_going(emit);
        self.outbox.push(ClientMsg::Resend {
            x: col.1.x,
            z: col.1.y,
            layer: col.0,
        });
    }

    /// After a brick `size` large came or went at `at`, work out its section's
    /// roof again there; where that changed what's covered, light the
    /// sections below again, down to where something else covers it anyway.
    pub(super) fn reroof(&mut self, at: I64Vec3, size: I64Vec3) {
        let pos = SectionPos::containing(at);
        let Some(section) = self.world.section(pos) else {
            return;
        };
        let lo = (at - pos.origin()).as_ivec3();
        let changed = UnitBox::new(lo, lo + size.as_ivec3());
        let old = self.roofs.get(&pos).copied().unwrap_or([0; 16]);
        let mut new = old;
        light::reroof(&self.ctx.reg, section, changed, &mut new);
        if new == old {
            return;
        }
        if new == [0; 16] {
            self.roofs.remove(&pos);
        } else {
            self.roofs.insert(pos, new);
        }
        // Where something higher up covers it, nothing changes below.
        let over = self.covered(pos.0.x, pos.0.z, pos.0.y + 1, Layer::of(pos.0.y));
        let mut changed: Roof = std::array::from_fn(|i| (old[i] ^ new[i]) & !over[i]);
        let layer = Layer::of(pos.0.y);
        // Below the neighbourhood of `pos` (which meshes again anyway).
        let mut y = pos.0.y - 2;
        let lowest = self
            .known
            .iter()
            .filter(|p| (p.0.x, p.0.z) == (pos.0.x, pos.0.z))
            .filter(|p| {
                let l = Layer::of(p.0.y);
                l == layer || l.above() == layer
            })
            .map(|p| p.0.y)
            .min();
        while lowest.is_some_and(|l| y >= l) && changed != [0; 16] {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let p = SectionPos(pos.0 + IVec3::new(dx, 0, dz));
                    let p = SectionPos(IVec3::new(p.0.x, y, p.0.z));
                    self.relight(p);
                }
            }
            // Sections further down are covered by this one too.
            if let Some(r) = self
                .roofs
                .get(&SectionPos(IVec3::new(pos.0.x, y + 1, pos.0.z)))
            {
                for (c, w) in changed.iter_mut().zip(r) {
                    *c &= !w;
                }
            }
            y -= 1;
        }
        self.dirty = true;
    }
}
