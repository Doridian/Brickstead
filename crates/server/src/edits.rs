//! Changing the world a brick or a cable at a time: whether an edit may be
//! made, what goes with it, and what then has nothing to hold it.

use std::collections::HashSet;

use brickstead_common::cable::{self, Cable};
use brickstead_common::connect;
use brickstead_common::lattice::{
    MAX_BRICK_EXTENT, SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox, split,
};
use brickstead_common::layer::slab;
use brickstead_common::orientation::Dir;
use brickstead_common::protocol::{EditOp, ServerMsg, WireBrick};
use brickstead_common::quick::Map;
use brickstead_common::rail::POINTS;
use brickstead_common::section::BrickFlags;
use brickstead_common::world::{Brick, PlaceError};
use glam::{DVec3, I64Vec3, IVec3};

use crate::Server;
use crate::constructs::Construct;
use crate::physics::Change;

/// Sections that many bricks are going from or coming to at once, and which
/// clients (by index) have each.
#[derive(Default)]
pub(crate) struct Changing(Map<SectionPos, Vec<usize>>);

impl Changing {
    /// How many sections that is.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// How far apart (units) things on the grid may be with nothing fitting
/// between.
const GAP: i64 = UNITS_PER_PLATE as i64 - 1;

/// All that cable `c` could run through, and the connectors at its ends.
pub(crate) fn round_cable(c: &Cable) -> WorldBox {
    let reach = MAX_BRICK_EXTENT as i64 + cable::MAX_LEN / 4;
    WorldBox {
        min: c.a().min(c.b()) - reach,
        max: c.a().max(c.b()) + reach,
    }
}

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
                let r = self.world.place(&self.reg, brick).ok()?;
                self.breakers.note(&brick, true);
                self.strain(&[brick]);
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
                self.breakers.note(&brick, false);
                self.flow_into(&brick);
                self.unrest_above(&brick, freed);
                self.strain(freed);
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
                    || !brickstead_common::power::configurable(&self.reg, brick.kind.shape)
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
        if let Some(region) = region {
            self.physics
                .note_change(out.0, out.1, Change::Brick(region));
        }
        if let EditOp::Remove(w) = op {
            self.grid.broke(w.position());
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
        self.load_around(round_cable(c));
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

    /// Swap the switch or door `w` for its other state, in place: it has the
    /// same studs, so nothing around it is freed. A door stays as it is if
    /// something, or somebody, is in its way, and points if something's on
    /// them: half of it would go one way and half the other.
    /// False if it did.
    pub(crate) fn toggle(&mut self, w: WireBrick) -> bool {
        let Some(key) = w.key(&self.reg) else {
            return false;
        };
        let (owner, _) = split(key.pos);
        self.load(owner);
        let Some(r) = self.world.find(&self.reg, key) else {
            return false;
        };
        let Some(old) = self.world.get(r) else {
            return false;
        };
        let Some(new) = brickstead_common::power::flipped(&self.reg, &old) else {
            return false;
        };
        if !brickstead_common::lattice::exists(new.pos) {
            return false;
        }
        self.load_around(self.reach(&new));
        let way = self.world.overlapping(&self.reg, &new);
        if way.iter().any(|b| *b != old) || self.somebody_in_the_way(&new, &old) {
            return false;
        }
        let name = self.reg.get(old.kind.shape).map(|s| s.name.as_str());
        let points = name.is_some_and(|n| POINTS.as_flattened().contains(&n));
        if points {
            // (What stands on rails has its wheels a hair over them.)
            let mut over = self.reach(&old);
            over.max.y += UNITS_PER_STUD as i64;
            let on = |c: &Construct| self.physics.bounds(c.body).intersects(over);
            if self.constructs.iter().any(on) {
                return false;
            }
        }
        self.world.remove(&self.reg, r);
        self.breakers.note(&old, false);
        let moves = self.reg.get(new.kind.shape).is_some_and(|s| s.is_door());
        let (section, from_version) = self.touched(r.section);
        if moves {
            let was = Change::Brick(self.reach(&old));
            self.physics.note_change(section, from_version, was);
        }
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Remove(WireBrick::new(&old)),
            None,
        );
        let Ok(r) = self.world.place(&self.reg, new) else {
            log::warn!("a switch at {} couldn't go back", old.pos);
            return false;
        };
        let (section, from_version) = self.touched(r.section);
        if moves {
            let region = self.reach(&new);
            (self.physics).note_change(section, from_version, Change::Brick(region));
            self.wake_near(self.reach(&old));
            self.wake_near(region);
        }
        self.broadcast_edit(
            section,
            from_version,
            EditOp::Place(WireBrick::new(&new)),
            None,
        );
        true
    }

    /// Whether a player stands where `new` would be that isn't where `old`
    /// is.
    fn somebody_in_the_way(&self, new: &Brick, old: &Brick) -> bool {
        let boxes = |b: &Brick| -> Vec<WorldBox> {
            let shape = self.reg.get(b.kind.shape);
            let boxes = shape.map(|s| s.placed_boxes(b.orient).map(|o| o.to_world(b.pos)));
            boxes.map_or_else(Vec::new, Iterator::collect)
        };
        let (new, old) = (boxes(new), boxes(old));
        let body = |c: &crate::players::Client| {
            let feet = c.pos? - DVec3::Y * c.posture.eye();
            Some(crate::beds::body(feet, c.posture.height()))
        };
        (self.clients.iter())
            .filter_map(body)
            .any(|b| new.iter().any(|n| n.intersects(b)) && !old.iter().any(|o| o.intersects(b)))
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
        self.beams.look_at(section);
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
        let mut at = Changing::default();
        for b in bricks {
            self.take_one_out(b, &mut at);
        }
        self.all_changed(at);
    }

    /// Take `b` out of the world, telling clients. Once all that go have
    /// gone, call `all_changed`.
    pub(crate) fn take_one_out(&mut self, b: &Brick, at: &mut Changing) {
        let Some(r) = self.world.find(&self.reg, b.key()) else {
            return;
        };
        self.world.remove(&self.reg, r);
        self.breakers.note(b, false);
        self.flow_into(b);
        self.one_changed(r.section, b, EditOp::Remove(WireBrick::new(b)), at);
    }

    /// Put `b` into the world, telling clients; if it can't be, why. Once
    /// all that come have come, call `all_changed`.
    pub(crate) fn put_one_in(&mut self, b: Brick, at: &mut Changing) -> Result<(), PlaceError> {
        let r = self.world.place(&self.reg, b)?;
        self.breakers.note(&b, true);
        self.one_changed(r.section, &b, EditOp::Place(WireBrick::new(&b)), at);
        Ok(())
    }

    /// Tell clients of `op`, by which `b` just came to `section` or went.
    fn one_changed(&mut self, section: SectionPos, b: &Brick, op: EditOp, at: &mut Changing) {
        if !at.0.contains_key(&section) {
            self.noted(section);
        }
        let from_version = self.world.section(section).map_or(1, |s| s.version()) - 1;
        let whole = self.reach(b);
        self.physics
            .note_change(section, from_version, Change::Brick(whole));
        let clients = &mut self.clients;
        let have = at.0.entry(section).or_insert_with(|| {
            let col = slab(section);
            (clients.iter().enumerate())
                .filter(|(_, c)| c.sent.contains_key(&col))
                .map(|(i, _)| i)
                .collect()
        });
        for &mut i in have {
            clients[i].send(ServerMsg::Edit {
                section,
                from_version,
                op,
                seq: None,
            });
        }
    }

    /// All that go or come have. What has to be looked at in each section
    /// takes a hundred times as long as a brick does, with many players
    /// about, so it's done once.
    pub(crate) fn all_changed(&mut self, at: Changing) {
        for section in at.0.into_keys() {
            self.rewire(section);
            self.deepen(section);
        }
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
