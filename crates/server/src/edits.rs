//! Changing the world a brick or a cable at a time: whether an edit may be
//! made, what goes with it, and what then has nothing to hold it.

use glam::{DVec3, I64Vec3, IVec3};
use superbrick_common::cable::{self, Cable};
use superbrick_common::connect;
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SectionPos, WorldBox, split};
use superbrick_common::layer::slab;
use superbrick_common::orientation::Dir;
use superbrick_common::protocol::{EditOp, ServerMsg, WireBrick};
use superbrick_common::section::BrickFlags;
use superbrick_common::world::Brick;

use crate::Server;

impl Server {
    /// Send an applied edit to every client that has its column, and to
    /// `asker` (client index and edit number) in any case.
    pub(crate) fn broadcast_edit(
        &mut self,
        section: SectionPos,
        from_version: u64,
        op: EditOp,
        asker: Option<(usize, u32)>,
    ) {
        let col = slab(section);
        for (j, c) in self.clients.iter_mut().enumerate() {
            let seq = asker.and_then(|(i, seq)| (i == j).then_some(seq));
            if seq.is_some() || c.sent.contains_key(&col) {
                c.send(ServerMsg::Edit {
                    section,
                    from_version,
                    op,
                    seq,
                });
            }
        }

        self.deepen(section);
    }

    /// Apply an edit if it is valid: a placed brick must fit and connect to
    /// something. Returns the section it changed and that section's version
    /// before the change. A removed brick's neighbours go to `freed`, to
    /// check whether they're still held.
    pub(crate) fn apply(
        &mut self,
        op: EditOp,
        freed: &mut Vec<Brick>,
    ) -> Option<(SectionPos, u64)> {
        let r = match op {
            EditOp::Place(w) => {
                let brick = w.brick(&self.reg)?;
                self.load_around(self.reach(&brick));
                if !connect::placeable(&self.reg, &self.world, &brick) {
                    return None;
                }
                // Grass in the way goes, each tuft its own edit before the
                // brick's.
                self.flatten(&brick);
                let r = self.world.place(&self.reg, brick).ok()?;
                // Building in water takes out the water in the way.
                self.dry(&brick);
                r
            }
            EditOp::Remove(w) => {
                let key = w.key(&self.reg)?;
                let (owner, _) = split(key.pos);
                self.load(owner);
                let r = self.world.find(&self.reg, key)?;
                let brick = self.world.get(r)?;
                self.load_around(self.reach(&brick));
                // Cables plugged into it come down first, each its own
                // edit before the brick's.
                self.unplug(&brick);
                *freed = connect::connected(&self.reg, &self.world, &brick);
                self.world.remove(&self.reg, r)?;
                self.flow_into(&brick);
                self.unrest_above(&brick, freed);
                r
            }
            EditOp::Cable(c) => {
                if !self.can_string(&c) {
                    return None;
                }
                let section = self.world.add_cable(&c)?;
                return Some(self.touched(section));
            }
            EditOp::Uncable(c) => {
                if !c.exists() {
                    return None;
                }
                self.load(c.section());
                let section = self.world.remove_cable(&c)?;
                return Some(self.touched(section));
            }
            EditOp::Configure { brick: w, from } => {
                let brick = w.brick(&self.reg)?;
                if brick.state != w.state
                    || !superbrick_common::power::configurable(&self.reg, brick.kind.shape)
                {
                    return None;
                }
                self.load(split(brick.pos).0);
                // Not if someone changed it first.
                let r = self.world.find(&self.reg, brick.key())?;
                if self.world.get(r)?.state != from {
                    return None;
                }
                self.world.set_state(&self.reg, &brick, brick.state)?;
                return Some(self.touched(r.section));
            }
        };
        let region = op
            .wire()
            .and_then(|w| w.brick(&self.reg))
            .map(|b| self.reach(&b));
        if let Some(region) = region {
            self.wake_near(region);
        }
        // A battery built starts empty; one broken takes its charge with it.
        if let EditOp::Place(w) = op
            && let Some(b) = w.brick(&self.reg)
        {
            self.grid.built(&b);
        }
        let out = self.touched(r.section);
        if let EditOp::Remove(w) = op {
            self.grid.take_fill(w.position());
        }
        Some(out)
    }

    /// Whether cable `c` may be strung: each end where a connector of its
    /// kind lets a cable out, and it isn't strung already.
    pub(crate) fn can_string(&mut self, c: &Cable) -> bool {
        if !c.valid() {
            return false;
        }
        // All it could run through, and the connectors at its ends.
        let reach = MAX_BRICK_EXTENT as i64 + cable::MAX_LEN / 4;
        self.load_around(WorldBox {
            min: c.a().min(c.b()) - reach,
            max: c.a().max(c.b()) + reach,
        });
        let kind = c.kind();
        let plugged = |p: I64Vec3, d: Dir| {
            let inside = p - d.vec().as_i64vec3();
            let mut found = false;
            self.world.query(
                &self.reg,
                WorldBox {
                    min: inside,
                    max: inside + 1,
                },
                |_, b| {
                    found |=
                        cable::exits_of(&self.reg, &b, kind).is_some_and(|e| e.contains(&(p, d)))
                },
            );
            found
        };
        // It mustn't have to go through anything to get there.
        let (_, clear) = c.path(c.a(), |x, z, lo, hi| {
            cable::column_top(&self.reg, &self.world, x, z, lo, hi)
        });
        clear
            && plugged(c.a(), c.dir_a())
            && plugged(c.b(), c.dir_b())
            && !self
                .world
                .cables_near(c.section(), 1)
                .iter()
                .any(|o| o.same(c))
    }

    /// Take down the cables plugged into `brick`, gone.
    pub(crate) fn unplug(&mut self, brick: &Brick) {
        let exits = cable::all_exits(&self.reg, brick);
        if exits.is_empty() {
            return;
        }
        self.untie_from(|p| exits.iter().any(|e| e.0 == p));
        let near = self
            .world
            .cables_near(SectionPos::containing(exits[0].0), 1);
        for c in near
            .into_iter()
            .filter(|c| exits.iter().any(|&(at, _)| c.ends_at(at)))
        {
            if let Some(section) = self.world.remove_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Uncable(c), None);
            }
        }
    }

    /// Swap the switch `w` for its other state, in place: same bounds and
    /// studs, so nothing around it is freed or blocked.
    pub(crate) fn toggle(&mut self, w: WireBrick) {
        let Some(key) = w.key(&self.reg) else {
            return;
        };
        let (owner, _) = split(key.pos);
        self.load(owner);
        let Some(r) = self.world.find(&self.reg, key) else {
            return;
        };
        let Some(old) = self.world.get(r) else {
            return;
        };
        let Some(shape) = superbrick_common::power::toggled(&self.reg, old.kind.shape) else {
            return;
        };
        let mut new = old;
        new.kind.shape = shape;
        self.world.remove(&self.reg, r);
        let (section, from_version) = self.touched(r.section);
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Remove(WireBrick::new(&old)),
            None,
        );
        let Ok(r) = self.world.place(&self.reg, new) else {
            log::warn!("a switch at {} couldn't go back", old.pos);
            return;
        };
        let (section, from_version) = self.touched(r.section);
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Place(WireBrick::new(&new)),
            None,
        );
    }

    /// Bookkeeping for a change to `section`; returns it with its version
    /// before the change.
    pub(crate) fn touched(&mut self, section: SectionPos) -> (SectionPos, u64) {
        self.grid
            .set(&self.reg, section, self.world.section(section));
        self.flow.bricks_changed(section);
        let version = self.world.section(section).map_or(0, |s| s.version());
        self.modified.insert(section);
        self.unsaved.insert(section);
        self.note_built(section);
        self.grid.changed_over(section);
        (section, version - 1)
    }

    /// A brick's bounds grown by a unit, which covers its connectors.
    pub(crate) fn reach(&self, brick: &Brick) -> WorldBox {
        let size = self
            .reg
            .get(brick.kind.shape)
            .map_or(IVec3::ZERO, |s| s.placed_bounds(brick.orient).max);
        WorldBox {
            min: brick.pos - I64Vec3::ONE,
            max: brick.pos + size.as_i64vec3() + I64Vec3::ONE,
        }
    }

    /// Turn every component that can no longer reach an anchor from
    /// `freed` into a falling construct, pushed over away from `cutter`.
    pub(crate) fn detach_unsupported(&mut self, freed: &[Brick], cutter: Option<DVec3>) {
        if freed.is_empty() {
            return;
        }
        let falling = connect::unsupported_with(
            |b| {
                let reach = self.reach(b);
                self.load_around(reach);
                connect::connected(&self.reg, &self.world, b)
            },
            freed,
        );
        for bricks in falling {
            // Grass whose ground is gone is gone with it, rather than lying
            // about as a hundred loose tufts.
            if bricks.iter().all(|b| self.is_soft(b)) {
                for b in &bricks {
                    self.take_out(b);
                }
            } else {
                self.lift_out(bricks, cutter);
            }
        }
    }

    /// Whether `b` is a plant that gives way.
    pub(crate) fn is_soft(&self, b: &Brick) -> bool {
        self.reg.get(b.kind.shape).is_some_and(|s| s.is_soft())
    }

    /// Whether anything that doesn't give way is where `b` would go.
    pub(crate) fn in_the_way(&self, b: &Brick) -> bool {
        let way = self.world.overlapping(&self.reg, b);
        way.iter().any(|o| !self.is_soft(o))
    }

    /// Take out the grass where `b` goes (unless it's a plant itself).
    pub(crate) fn flatten(&mut self, b: &Brick) {
        if self.is_soft(b) {
            return;
        }
        for o in self.world.overlapping(&self.reg, b) {
            if self.is_soft(&o) {
                self.take_out(&o);
            }
        }
    }

    /// Take `b` out of the world, telling clients.
    pub(crate) fn take_out(&mut self, b: &Brick) {
        let Some(r) = self.world.find(&self.reg, b.key()) else {
            return;
        };
        self.world.remove(&self.reg, r);
        self.flow_into(b);
        let (section, from_version) = self.touched(r.section);
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Remove(WireBrick::new(b)),
            None,
        );
    }

    /// The occupancy boxes of `b`, in world units.
    pub(crate) fn boxes_of(&self, b: &Brick) -> Vec<WorldBox> {
        self.reg
            .get(b.kind.shape)
            .map(|s| {
                s.placed_boxes(b.orient)
                    .map(|x| x.to_world(b.pos))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether some solid brick (not water) touches `b` from below.
    pub(crate) fn rests_on_something(&self, b: &Brick) -> bool {
        let mut rests = false;
        for under in self.boxes_of(b) {
            let slab = WorldBox {
                min: I64Vec3::new(under.min.x, under.min.y - 1, under.min.z),
                max: I64Vec3::new(under.max.x, under.min.y, under.max.z),
            };
            self.world.query(&self.reg, slab, |_, o| {
                if o.key() == b.key() || self.is_soft(&o) {
                    return;
                }
                let hit = self
                    .boxes_of(&o)
                    .iter()
                    .any(|x| x.min.cmplt(slab.max).all() && x.max.cmpgt(slab.min).all());
                rests |= hit;
            });
        }
        rests
    }

    /// `removed` was taken out: bricks that rested on it (debris lying
    /// there, anchored by resting) and now rest on nothing stop anchoring,
    /// and go to `freed` to be checked like its other neighbours.
    pub(crate) fn unrest_above(&mut self, removed: &Brick, freed: &mut Vec<Brick>) {
        let mut above = Vec::new();
        for top in self.boxes_of(removed) {
            let slab = WorldBox {
                min: I64Vec3::new(top.min.x, top.max.y, top.min.z),
                max: I64Vec3::new(top.max.x, top.max.y + 1, top.max.z),
            };
            self.world.query(&self.reg, slab, |_, o| {
                if o.flags.contains(BrickFlags::RESTING) && !above.contains(&o) {
                    above.push(o);
                }
            });
        }
        for b in above {
            if !self.rests_on_something(&b) {
                let flags = BrickFlags(b.flags.0 & !BrickFlags::RESTING.0);
                freed.extend(self.reflag(b, flags));
            }
        }
    }

    /// Change a brick's flags in place. Clients don't see flags, so this
    /// isn't an edit for them: the section keeps its version (or their
    /// next edit wouldn't follow on), but is saved.
    pub(crate) fn reflag(&mut self, b: Brick, flags: BrickFlags) -> Option<Brick> {
        let r = self.world.find(&self.reg, b.key())?;
        let version = self.world.section(r.section)?.version();
        self.world.remove(&self.reg, r);
        let b = Brick { flags, ..b };
        self.world.place(&self.reg, b).expect("same place");
        self.world.set_version(r.section, version);
        self.modified.insert(r.section);
        self.unsaved.insert(r.section);
        Some(b)
    }

    /// String `cables` back into the world (set down with their bricks),
    /// those whose connectors are both there.
    pub(crate) fn put_cables(&mut self, cables: &[Cable]) {
        for &c in cables {
            if !self.can_string(&c) {
                continue;
            }
            if let Some(section) = self.world.add_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Cable(c), None);
            }
        }
    }
}
