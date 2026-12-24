//! Changing the world a brick or a cable at a time: whether an edit may be
//! made, what goes with it, and what then has nothing to hold it.

use std::collections::HashSet;

use glam::{DVec3, I64Vec3, IVec3};
use superbrick_common::cable::{self, Cable};
use superbrick_common::connect;
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SectionPos, UNITS_PER_PLATE, WorldBox, split};
use superbrick_common::layer::slab;
use superbrick_common::orientation::Dir;
use superbrick_common::protocol::{EditOp, ServerMsg, WireBrick};
use superbrick_common::quick::Set;
use superbrick_common::section::BrickFlags;
use superbrick_common::world::Brick;

use crate::Server;

/// How far apart (units) things on the grid may be with nothing fitting
/// between.
const GAP: i64 = UNITS_PER_PLATE as i64 - 1;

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
                // Building in water takes out the water in the way: before
                // the brick goes in, as players are told of it.
                self.dry(&brick);
                self.world.place(&self.reg, brick).ok()?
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

    /// Whether cable `c` may be strung: it's `plugged` at both ends, and
    /// doesn't have to go through anything to get there.
    pub(crate) fn can_string(&mut self, c: &Cable) -> bool {
        self.plugged(c) && {
            let (_, clear) = c.path(c.a(), |x, z, lo, hi| {
                cable::column_top(&self.reg, &self.world, x, z, lo, hi)
            });
            clear
        }
    }

    /// Whether each end of cable `c` is where a connector of its kind lets
    /// a cable out, and it isn't strung already.
    fn plugged(&mut self, c: &Cable) -> bool {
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
        plugged(c.a(), c.dir_a())
            && plugged(c.b(), c.dir_b())
            && !self
                .world
                .cables_near(c.section(), 1)
                .iter()
                .any(|o| o.same(c))
    }

    /// The cables with an end at any of `exits`.
    pub(crate) fn cables_at(&self, exits: &HashSet<I64Vec3>) -> HashSet<Cable> {
        // (A big brick's exits may lie in more than one section.)
        let round: HashSet<_> = exits.iter().map(|&p| SectionPos::containing(p)).collect();
        (round.into_iter())
            .flat_map(|s| self.world.cables_near(s, 1))
            .filter(|c| exits.contains(&c.a()) || exits.contains(&c.b()))
            .collect()
    }

    /// Take down the cables plugged into `brick`, gone.
    pub(crate) fn unplug(&mut self, brick: &Brick) {
        let exits = cable::all_exits(&self.reg, brick);
        if exits.is_empty() {
            return;
        }
        self.untie_from(|p| exits.iter().any(|e| e.0 == p));
        for c in self.cables_at(&exits.iter().map(|e| e.0).collect()) {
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
        self.rewire(section);
        self.noted(section)
    }

    /// The part of `touched` that looks at all there is in `section`: for
    /// many changes to it at once, that's needed only after the last.
    pub(crate) fn rewire(&mut self, section: SectionPos) {
        self.grid
            .set(&self.reg, section, self.world.section(section));
        self.grid.changed_over(section);
    }

    /// The rest of it, for each change.
    fn noted(&mut self, section: SectionPos) -> (SectionPos, u64) {
        self.flow.bricks_changed(section);
        let version = self.world.section(section).map_or(0, |s| s.version());
        self.modified.insert(section);
        self.unsaved.insert(section);
        self.note_built(section);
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

    /// The components of those of `from` still in the world that reach no
    /// anchor.
    pub(crate) fn unheld(&mut self, from: &[Brick]) -> Vec<Vec<Brick>> {
        // (Checked as it's come to: in worlds saved up to 0.2.2 all of a
        // stack that was set down counts as lying on something.)
        let from: Vec<Brick> = (from.iter())
            .filter_map(|b| self.world.get(self.world.find(&self.reg, b.key())?))
            .collect();
        let from: Vec<Brick> = from.into_iter().map(|b| self.as_it_lies(b)).collect();
        connect::unsupported_with(
            |b| {
                let reach = self.reach(b);
                self.load_around(reach);
                (connect::connected(&self.reg, &self.world, b).into_iter())
                    .map(|n| self.as_it_lies(n))
                    .collect()
            },
            &from,
        )
    }

    /// `b`, without `RESTING` if it lies on nothing.
    fn as_it_lies(&mut self, b: Brick) -> Brick {
        if !b.flags.contains(BrickFlags::RESTING) {
            return b;
        }
        self.load_around(self.reach(&b));
        if self.lies_on(&b, |_| true) {
            return b;
        }
        let flags = BrickFlags(b.flags.0 & !BrickFlags::RESTING.0);
        Brick { flags, ..b }
    }

    /// Turn every component that can no longer reach an anchor from
    /// `freed` into a falling construct, pushed over away from `cutter`.
    pub(crate) fn detach_unsupported(&mut self, freed: &[Brick], cutter: Option<DVec3>) {
        if freed.is_empty() {
            return;
        }
        let falling = self.unheld(freed);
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
        self.take_out_all(std::slice::from_ref(b));
    }

    /// Take `bricks` out of the world, telling clients of each.
    pub(crate) fn take_out_all(&mut self, bricks: &[Brick]) {
        let mut sections: Set<SectionPos> = Set::default();
        for b in bricks {
            sections.extend(self.take_one_out(b));
        }
        for section in sections {
            self.rewire(section);
        }
    }

    /// Take `b` out of the world, telling clients. The section it was in is
    /// to be looked at (`rewire`) once all that go have gone.
    pub(crate) fn take_one_out(&mut self, b: &Brick) -> Option<SectionPos> {
        let r = self.world.find(&self.reg, b.key())?;
        self.world.remove(&self.reg, r);
        self.flow_into(b);
        let (section, from_version) = self.noted(r.section);
        let op = EditOp::Remove(WireBrick::new(b));
        self.broadcast_edit(section, from_version, op, None);
        Some(section)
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

    /// Whether `b` lies on water, or on some solid brick that `counts` and
    /// isn't joined to it: with less than a plate between, as it can go no
    /// lower on the grid.
    pub(crate) fn lies_on(&self, b: &Brick, counts: impl Fn(&Brick) -> bool) -> bool {
        let joined = connect::connected(&self.reg, &self.world, b);
        self.boxes_of(b).iter().any(|under| {
            let slab = WorldBox {
                min: under.min - I64Vec3::Y * GAP,
                max: I64Vec3::new(under.max.x, under.min.y, under.max.z),
            };
            let mut lies = false;
            self.world.query(&self.reg, slab, |_, o| {
                if o.key() == b.key() || self.is_soft(&o) || joined.contains(&o) || !counts(&o) {
                    return;
                }
                lies |= self
                    .boxes_of(&o)
                    .iter()
                    .any(|x| x.min.cmplt(slab.max).all() && x.max.cmpgt(slab.min).all());
            });
            lies || self.is_wet(slab)
        })
    }

    /// `removed` was taken out: bricks that rested on it (debris lying
    /// there, anchored by resting) and now rest on nothing stop anchoring,
    /// and go to `freed` to be checked like its other neighbours.
    pub(crate) fn unrest_above(&mut self, removed: &Brick, freed: &mut Vec<Brick>) {
        let mut above = Vec::new();
        for top in self.boxes_of(removed) {
            let slab = WorldBox {
                min: I64Vec3::new(top.min.x, top.max.y, top.min.z),
                max: top.max + I64Vec3::Y * GAP,
            };
            self.world.query(&self.reg, slab, |_, o| {
                if o.flags.contains(BrickFlags::RESTING) && !above.contains(&o) {
                    above.push(o);
                }
            });
        }
        for b in above {
            if !self.lies_on(&b, |_| true) {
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
    /// those whose connectors are both there. (What's built across one after
    /// it's strung doesn't take it down, so that doesn't here either.)
    pub(crate) fn put_cables(&mut self, cables: &[Cable]) {
        for &c in cables {
            if !self.plugged(&c) {
                continue;
            }
            if let Some(section) = self.world.add_cable(&c) {
                let (section, from_version) = self.touched(section);
                self.broadcast_edit(section, from_version, EditOp::Cable(c), None);
            }
        }
    }
}
