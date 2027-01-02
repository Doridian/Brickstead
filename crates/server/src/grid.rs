//! Power and logic, run by the server (§5.2, §5.3): which lamps are lit
//! and which light pipes carry a signal. Clients only draw what they're
//! told (`ServerMsg::Lit`), so every player sees the same.
//!
//! The server keeps the electrical parts of the sections it has looked
//! at, loaded or not, till nobody's near and all their networks run
//! through is as generated (`far.rs`). It looks at more as it needs them: every section
//! it streams, and every section a network with a lamp, logic or light
//! pipe reaches towards, whether or not anyone is near. Looking at a
//! section doesn't load it: a changed one is read from the saves, an
//! untouched one runs only the generator's built pieces
//! (`WorldGen::built`). A few are looked at each tick.
//!
//! Parts whose cells touch at a face, whatever their roles, form a
//! *group*. Every power network, signal network and connection between
//! them lies within one group, so each group is worked out on its own,
//! and a change works out again only the groups it touches.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use brickstead_common::kinetic::{self, Turning};
use brickstead_common::lattice::{SectionPos, UNITS_PER_STUD};
use brickstead_common::plumb::Says;
use brickstead_common::power::{self, Circuit, Draws, Flow, Part, Role, Roles, SLOTS, Tap};
use brickstead_common::quick::{Many, Map, Set};
use brickstead_common::section::Section;
use brickstead_common::shape::{PartLook, ShapeId, ShapeRegistry};
use brickstead_common::sunlight::{self, Point};
use glam::{I64Vec3, IVec3};

mod far;
mod plumbed;
mod stores;
mod touch;

pub use plumbed::{Plumbed, Spill};
use stores::Stores;
use touch::Touch;

/// Sections looked at per tick.
pub const INDEX_PER_TICK: usize = 96;
/// Ticks per gate delay.
pub const GATE_TICKS: u64 = 3;
/// Once so many parts that were just found are grouped in a tick, the rest
/// wait for the next: 3 µs each, and a town's worth may be found at once.
const FOUND_PER_TICK: usize = 750;
/// Most sections whose parts are kept.
const INDEX_MAX: usize = 200_000;

/// Lamps and light pipes that went on and off, and turning parts whose
/// speed changed (to 0 when they stopped).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub lamps: (Vec<I64Vec3>, Vec<I64Vec3>),
    /// Pipes whose signal level changed, and to what (percent; 0 none).
    pub pipes: Vec<(I64Vec3, i8)>,
    pub spins: Vec<(I64Vec3, f32)>,
    /// Batteries whose gauge changed, and how many segments it shows.
    pub batteries: Vec<(I64Vec3, u8)>,
    /// Logic parts whose look changed, and to what.
    pub looks: Vec<(I64Vec3, PartLook)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.lamps.0.is_empty()
            && self.lamps.1.is_empty()
            && self.pipes.is_empty()
            && self.spins.is_empty()
            && self.batteries.is_empty()
            && self.looks.is_empty()
    }
}

type PartId = u32;
type GroupId = u32;

struct Slot {
    part: Part,
    group: Option<GroupId>,
    /// The parts it touches (`touch.rs`), in order. Kept, as finding them
    /// takes most of the time of putting a group together, and a group is
    /// put together again with each section that's found of it.
    near: Vec<PartId>,
}

/// Parts that touch, worked out together.
#[derive(Default)]
struct Group {
    parts: Vec<PartId>,
    circuit: Circuit,
    /// Each part's power network, as if every relay carried power, and
    /// each network's energy (§5.2): its batteries are one store, so a
    /// relay opening doesn't split it.
    of: Vec<usize>,
    /// (What each holds is in `stores`, and here as of when it was last seen
    /// to change: `Stores`.)
    flows: Vec<Flow>,
    /// Those networks that hold or make anything, and where in
    /// `Grid::stores`.
    stores: Vec<(usize, usize)>,
    /// What draws on them.
    draws: Draws,
    /// Each battery and its part.
    batteries: Vec<(I64Vec3, usize)>,
    /// Whether each part reaches a panel or battery through the relays
    /// carrying power now: those that don't have none.
    live: Vec<bool>,
    /// Each lamp: its part and the signal networks switching it.
    lamps: Vec<(I64Vec3, usize, Vec<usize>)>,
    /// Each light pipe and its signal network.
    pipes: Vec<(I64Vec3, usize)>,
    /// Each turning part: where, its part and how it turns (§5.5).
    turning: Vec<(I64Vec3, usize, Turning)>,
    /// Its belts: the middles of the pulleys each joins.
    belts: Vec<(I64Vec3, I64Vec3)>,
    /// Its springs and drains: where, what, the water cell each works
    /// and the signal networks switching it.
    taps: Vec<(I64Vec3, Tap, I64Vec3, Vec<usize>)>,
    signals: Vec<f32>,
    /// Its parts, and the relays among them carrying power now: when
    /// those change, which parts are live is worked out again.
    all: Vec<Part>,
    closed: std::collections::HashSet<usize>,
    has_plumbing: bool,
    /// Its plumbing, if it has any, with these of its valves open.
    plumbed: Option<Arc<Plumbed>>,
    valves: Vec<bool>,
}

impl Group {
    /// Whether part `i` has power now.
    fn powered(&self, i: usize) -> bool {
        self.live[i] && self.flows[self.of[i]].on
    }
}

/// Which of `all` reach a panel or battery with relays `closed`.
fn live(all: &[Part], closed: &std::collections::HashSet<usize>) -> Vec<bool> {
    let (of, nets) = power::networks(all, |i| closed.contains(&i));
    of.iter()
        .map(|&n| nets[n].panels > 0.0 || nets[n].capacity > 0.0)
        .collect()
}

/// The electrical parts of section `pos`, its cables' ends included.
pub fn parts(reg: &ShapeRegistry, roles: &Roles, pos: SectionPos, section: &Section) -> Vec<Part> {
    let mut parts = power::parts(reg, roles, pos.origin(), section.iter().map(|(_, b)| b));
    parts.extend(power::cable_parts(
        section.cables().iter().map(|c| c.world(pos)),
    ));
    parts
}

pub struct Grid {
    roles: Roles,
    suns: [f32; SLOTS],
    /// The furthest any piece reaches from its position, in units.
    reach: i64,
    /// Each looked-at section's parts (empty for none).
    sections: Many<SectionPos, Vec<PartId>>,
    slots: Vec<Option<Slot>>,
    free_slots: Vec<PartId>,
    /// Where they all are.
    touch: Touch,
    groups: Vec<Option<Group>>,
    free_groups: Vec<GroupId>,
    /// What's in the batteries of all of them.
    stores: Stores,
    /// The groups with logic in them; those whose signals may change at the
    /// next step; and whether the sun shone at the last.
    logic: Set<GroupId>,
    awake: Set<GroupId>,
    sunny: bool,
    /// Parts to be grouped again: new ones, and those of groups broken up.
    loose: Set<PartId>,
    /// Parts just found that nothing known touches, to be grouped when
    /// there's time.
    fresh: BTreeSet<PartId>,
    /// Sections to look at, and that set.
    queue: VecDeque<SectionPos>,
    queued: Set<SectionPos>,
    /// The sections with solar panels, by column (x, z), and of those the
    /// ones whose panels' sky is to be looked at (again), and that set.
    panels: Map<(i32, i32), Vec<i32>>,
    unseen: VecDeque<SectionPos>,
    unseen_set: Set<SectionPos>,
    /// How much of the sky panels see, of those that don't see it all
    /// (0 to 1).
    suns_on: Map<I64Vec3, f32>,
    /// Lit now.
    lit_lamps: Set<I64Vec3>,
    /// Pipes carrying a signal, and its level (percent).
    lit_pipes: Map<I64Vec3, i8>,
    /// Turning parts and how fast (radians per second about their axis).
    spinning: Map<I64Vec3, f32>,
    /// Of those, the turntables, and how each turns.
    tables: Map<I64Vec3, Turning>,
    /// Servos with power, how each turns and where it's set to (radians
    /// about its world axis, by the right-hand rule).
    servos: Map<I64Vec3, (Turning, f64)>,
    /// Batteries, and how full (in gauge segments).
    levels: Map<I64Vec3, u8>,
    /// Logic parts not at rest, and how they look.
    looks: Map<I64Vec3, PartLook>,
    /// Springs and drains running, by where they are: what each is and
    /// the water cell it works.
    taps: Map<I64Vec3, (Tap, I64Vec3)>,
    /// How full batteries not in a group are (0 to 1): those whose group
    /// broke up, to be one store again with whatever they join; and those
    /// saved, for when they're looked at.
    fills: Map<I64Vec3, f32>,
    /// What each tank holds, in steps of water (`plumb.rs`).
    tanks: Map<I64Vec3, i64>,
    /// What was in tanks that are gone.
    spills: Map<I64Vec3, Spill>,
    /// The plumbing of the groups in which something could move.
    plumbed: BTreeMap<GroupId, Arc<Plumbed>>,
    /// What each pump is up to.
    says: Map<I64Vec3, Says>,
    /// Tanks and pumps whose look isn't as it was last told.
    relooked: Set<I64Vec3>,
    /// The time of day energy was last worked out to.
    last: Option<f64>,

    /// Pipes lit when last saved that haven't been looked at since: their
    /// signals are kept for when they are.
    remembered: Map<I64Vec3, i8>,
    /// Lamps and pipes whose state may have changed since the last update.
    touched: Set<I64Vec3>,
    /// Groups to work out the lit lamps and pipes of.
    stale: Set<GroupId>,

    /// Parts grouped again so far (to see that changes stay local).
    pub regrouped: usize,
    /// Groups whose signals were worked through so far.
    #[cfg(test)]
    pub stepped: usize,
}

impl Grid {
    /// `lit_pipes`: the pipes lit when the world was last saved, whose
    /// signals carry on; `fills`: how full its batteries were.
    pub fn new(reg: &ShapeRegistry, lit_pipes: Map<I64Vec3, i8>, fills: Map<I64Vec3, f32>) -> Self {
        Self {
            roles: Roles::new(reg),
            suns: power::suns(),
            reach: (0..reg.len())
                .filter_map(|i| reg.get(ShapeId(i as u16)))
                .map(|s| s.bounds.size().max_element() as i64)
                .max()
                .unwrap_or(0),
            sections: Many::default(),
            slots: Vec::new(),
            free_slots: Vec::new(),
            touch: Touch::default(),
            groups: Vec::new(),
            free_groups: Vec::new(),
            stores: Stores::default(),
            logic: Set::default(),
            awake: Set::default(),
            sunny: false,
            loose: Set::default(),
            fresh: BTreeSet::new(),
            queue: VecDeque::new(),
            queued: Set::default(),
            panels: Map::default(),
            unseen: VecDeque::new(),
            unseen_set: Set::default(),
            suns_on: Map::default(),
            lit_lamps: Set::default(),
            lit_pipes: Map::default(),
            spinning: Map::default(),
            levels: Map::default(),
            looks: Map::default(),
            taps: Map::default(),
            fills,
            tanks: Map::default(),
            spills: Map::default(),
            plumbed: BTreeMap::new(),
            says: Map::default(),
            relooked: Set::default(),
            last: None,
            tables: Map::default(),
            servos: Map::default(),
            remembered: lit_pipes,
            touched: Set::default(),
            stale: Set::default(),
            regrouped: 0,
            #[cfg(test)]
            stepped: 0,
        }
    }

    /// Batteries, and how many of their gauge's segments are lit.
    pub fn levels(&self) -> &Map<I64Vec3, u8> {
        &self.levels
    }

    /// Logic parts not at rest, and how they look (§5.3).
    pub fn looks(&self) -> &Map<I64Vec3, PartLook> {
        &self.looks
    }

    /// The springs and drains running, by where they are: what each is,
    /// and the water cell it works (stud column x, plate layer, stud
    /// column z: the one on top of it).
    pub fn taps(&self) -> &Map<I64Vec3, (Tap, I64Vec3)> {
        &self.taps
    }

    pub fn lit_lamps(&self) -> &Set<I64Vec3> {
        &self.lit_lamps
    }

    pub fn lit_pipes(&self) -> &Map<I64Vec3, i8> {
        &self.lit_pipes
    }

    /// Turning parts that turn, and how fast (radians per second about
    /// their world axis).
    pub fn spinning(&self) -> &Map<I64Vec3, f32> {
        &self.spinning
    }

    /// The turntables turning, by where they are (their brick's `pos`):
    /// how each turns ([`spinning`](Self::spinning) says how fast).
    pub fn turntables(&self) -> &Map<I64Vec3, Turning> {
        &self.tables
    }

    /// The servos with power, by where they are (their brick's `pos`): how
    /// each turns, and the angle it's set to (radians about its world
    /// axis, by the right-hand rule).
    pub fn servos(&self) -> &Map<I64Vec3, (Turning, f64)> {
        &self.servos
    }

    /// How full every battery is, 0 to 1: to save.
    pub fn saved_fills(&self) -> Vec<(I64Vec3, f32)> {
        let mut out: Vec<(I64Vec3, f32)> = self.fills.iter().map(|(&p, &f)| (p, f)).collect();
        for g in self.groups.iter().flatten() {
            out.extend((g.batteries.iter()).map(|&(p, i)| (p, self.stores.fill(g, i))));
        }
        out
    }

    /// Take how full the battery at `p` is (0 to 1), or how much is in the
    /// tank there (steps), as it leaves: it's carried off (in a construct).
    /// Call once its section has changed.
    pub fn take_fill(&mut self, p: I64Vec3) -> Option<f32> {
        // (Any amount a tank can hold is a whole number that fits.)
        (self.fills.remove(&p))
            .or_else(|| Some(self.spills.remove(&p)?.amount as f32))
            .or_else(|| Some(self.tanks.remove(&p)? as f32).filter(|a| *a > 0.0))
    }

    /// The battery at `p` was broken, and its charge with it. (A tank's
    /// water runs out: `take_spills`.)
    pub fn broke(&mut self, p: I64Vec3) {
        if !self.tanks.contains_key(&p) {
            self.fills.remove(&p);
        }
    }

    /// A player built `brick`: a battery or tank starts empty (batteries the
    /// world builds come charged).
    pub fn built(&mut self, brick: &brickstead_common::world::Brick) {
        if self.roles.holds(brick.kind.shape) {
            self.fills.insert(brick.pos, 0.0);
        }
    }

    /// The battery at `p` (put there since, or about to be) is `fill` full,
    /// or the tank there holds that much.
    pub fn put_fill(&mut self, p: I64Vec3, fill: f32) {
        self.fills.insert(p, fill);
    }

    /// The pipes to save as lit: those lit now and those remembered.
    pub fn saved_pipes(&self) -> Vec<(I64Vec3, i8)> {
        let mut out: Map<I64Vec3, i8> = self.remembered.clone();
        out.extend(&self.lit_pipes);
        out.into_iter().collect()
    }

    /// Whether section `pos` has been looked at, and what's in it put
    /// together.
    pub fn has(&self, pos: SectionPos) -> bool {
        (self.sections.get(&pos))
            .is_some_and(|all| self.fresh.is_empty() || !all.iter().any(|p| self.fresh.contains(p)))
    }

    /// The lamps in section `pos`, if it has been looked at.
    pub fn lamps_in(&self, pos: SectionPos) -> Option<impl Iterator<Item = I64Vec3>> {
        let all = self.sections.get(&pos)?.iter();
        let parts = all.filter_map(|&id| self.slots[id as usize].as_ref());
        Some(
            parts
                .map(|s| s.part)
                .filter(|p| p.role == Role::Lamp)
                .map(|p| p.pos),
        )
    }

    /// Look at `pos` when there's time, if it hasn't been.
    pub fn want(&mut self, pos: SectionPos) {
        if !self.sections.contains_key(&pos)
            && self.sections.len() < INDEX_MAX
            && self.queued.insert(pos)
        {
            self.queue.push_back(pos);
        }
    }

    /// The next sections to look at, at most `n`.
    pub fn next_wanted(&mut self, n: usize) -> Vec<SectionPos> {
        let mut out = Vec::new();
        while out.len() < n {
            let Some(p) = self.queue.pop_front() else {
                break;
            };
            self.queued.remove(&p);
            if !self.sections.contains_key(&p) {
                out.push(p);
            }
        }
        out
    }

    /// The panels in section `pos`.
    fn panels_in(&self, pos: SectionPos) -> impl Iterator<Item = &Slot> {
        (self.sections.get(&pos).into_iter().flatten())
            .filter_map(|&id| self.slots[id as usize].as_ref())
            .filter(|s| matches!(s.part.role, Role::Panel(_)))
    }

    /// Have the sky over `pos`'s panels looked at, when there's time.
    pub fn look_up(&mut self, pos: SectionPos) {
        if self.unseen_set.insert(pos) {
            self.unseen.push_back(pos);
        }
    }

    /// Something in section `pos` has changed: what's over the panels under
    /// it may have too.
    pub fn changed_over(&mut self, pos: SectionPos) {
        let mut under = Vec::new();
        // (A section's bricks, and its panels, may reach into the next.)
        for z in pos.0.z - 1..=pos.0.z + 1 {
            for x in pos.0.x - 1..=pos.0.x + 1 {
                let ys = self.panels.get(&(x, z)).into_iter().flatten();
                under.extend(
                    ys.filter(|&&y| y <= pos.0.y + 1)
                        .map(|&y| SectionPos(IVec3::new(x, y, z))),
                );
            }
        }
        for p in under {
            self.look_up(p);
        }
    }

    /// The next section whose panels' sky is to be looked at, and every
    /// stud of them.
    pub fn next_unseen(&mut self) -> Option<(SectionPos, Vec<Point>)> {
        while let Some(pos) = self.unseen.pop_front() {
            self.unseen_set.remove(&pos);
            let points: Vec<Point> = (self.panels_in(pos))
                .flat_map(|s| sunlight::points(&s.part))
                .collect();
            if !points.is_empty() {
                return Some((pos, points));
            }
        }
        None
    }

    /// What's been found to be over section `pos`'s panels (`next_unseen`).
    pub fn seen(&mut self, pos: SectionPos, points: &[Point]) {
        let mut rest = points;
        let mut changed = Vec::new();
        for s in self.panels_in(pos) {
            let n = sunlight::points(&s.part).count();
            // (Panels changed since: they're waiting to be looked at.)
            let own = rest
                .get(..n)
                .filter(|own| (sunlight::points(&s.part).zip(*own)).all(|(a, b)| a.at == b.at));
            let Some(own) = own else { break };
            rest = &rest[n..];
            let open = sunlight::open_share(own);
            if self.suns_on.get(&s.part.pos).copied().unwrap_or(1.0) != open {
                changed.push((s.part.pos, open, s.group));
            }
        }
        for (p, open, group) in changed {
            if open < 1.0 {
                self.suns_on.insert(p, open);
            } else {
                self.suns_on.remove(&p);
            }
            if let Some(g) = group {
                self.break_up(g);
            }
        }
    }

    /// Break up group `g`: its parts are grouped again at the next update.
    fn break_up(&mut self, g: GroupId) {
        let Some(mut group) = self.groups[g as usize].take() else {
            return;
        };
        self.stores.take(&mut group, &mut self.groups);
        self.free_groups.push(g);
        self.stale.remove(&g);
        self.logic.remove(&g);
        self.awake.remove(&g);
        for &(p, _, _) in &group.lamps {
            self.touched.insert(p);
        }
        for &(p, _) in &group.pipes {
            self.touched.insert(p);
        }
        for &(p, _, _) in &group.turning {
            self.touched.insert(p);
        }
        for t in &group.taps {
            self.touched.insert(t.0);
        }
        self.touched.extend(group.plumbing());
        self.plumbed.remove(&g);
        // Its batteries keep their charge, to share with what they join.
        for &(p, i) in &group.batteries {
            self.touched.insert(p);
            self.fills.insert(p, group.flows[group.of[i]].fill());
        }
        for id in group.parts {
            if let Some(s) = self.slots[id as usize].as_mut() {
                s.group = None;
                self.loose.insert(id);
            }
        }
    }

    /// Section `pos` is now `section` (None: empty).
    pub fn set(&mut self, reg: &ShapeRegistry, pos: SectionPos, section: Option<&Section>) {
        let parts = section.map_or_else(Vec::new, |s| self.find(reg, pos, s));
        self.set_parts(pos, parts);
    }

    /// What's electrical in `section`, which is at `pos`.
    pub fn find(&self, reg: &ShapeRegistry, pos: SectionPos, section: &Section) -> Vec<Part> {
        parts(reg, &self.roles, pos, section)
    }

    /// The parts of section `pos` are now `parts` (as [`parts`] finds them).
    pub fn set_parts(&mut self, pos: SectionPos, parts: Vec<Part>) {
        let old = self.sections.remove(&pos);
        let found = old.is_none();
        let old = old.unwrap_or_default();
        let same = old.len() == parts.len()
            && old.iter().zip(&parts).all(|(&id, p)| {
                self.slots[id as usize]
                    .as_ref()
                    .is_some_and(|s| s.part == *p)
            });
        if same {
            self.sections.insert(pos, old);
            return;
        }
        // Panels: their sky's looked at (again), and those gone forgotten.
        let is_panel = |p: &&Part| matches!(p.role, Role::Panel(_));
        for s in old
            .iter()
            .filter_map(|&id| self.slots[id as usize].as_ref())
        {
            if !parts.iter().any(|p| p.pos == s.part.pos && is_panel(&p)) {
                self.suns_on.remove(&s.part.pos);
            }
        }
        let column = self.panels.entry((pos.0.x, pos.0.z)).or_default();
        column.retain(|&y| y != pos.0.y);
        if parts.iter().any(|p| is_panel(&p)) {
            column.push(pos.0.y);
            // (What changed over those that were there, `changed_over` sees.)
            let there: Set<I64Vec3> = (old.iter())
                .filter_map(|&id| self.slots[id as usize].as_ref())
                .filter(|s| is_panel(&&s.part))
                .map(|s| s.part.pos)
                .collect();
            let new = |p: &Part| is_panel(&p) && !there.contains(&p.pos);
            if parts.iter().any(new) {
                self.look_up(pos);
            }
        } else if column.is_empty() {
            self.panels.remove(&(pos.0.x, pos.0.z));
        }
        // What's in both stays as it is: nearly all of it, when a brick comes
        // or goes, and what it's joined to may go on through half a town.
        let mut stay: Map<I64Vec3, Vec<PartId>> = Map::default();
        for &id in &old {
            let part = self.slots[id as usize].as_ref().expect("live").part;
            stay.entry(part.pos).or_default().push(id);
        }
        let kept: Vec<Option<PartId>> = (parts.iter())
            .map(|p| {
                let there = stay.get_mut(&p.pos)?;
                let same =
                    |id: &PartId| (self.slots[*id as usize].as_ref()).is_some_and(|s| s.part == *p);
                Some(there.swap_remove(there.iter().position(same)?))
            })
            .collect();
        let gone: Set<PartId> = stay.into_values().flatten().collect();
        // The others go, and their groups are worked out again.
        for id in old.into_iter().filter(|id| gone.contains(id)) {
            let Some(slot) = self.slots[id as usize].take() else {
                continue;
            };
            if let Some(g) = slot.group {
                self.break_up(g);
            }
            self.loose.remove(&id);
            self.fresh.remove(&id);
            for &n in &slot.near {
                if let Some(s) = self.slots[n as usize].as_mut() {
                    s.near.retain(|&x| x != id);
                }
            }
            self.touched.insert(slot.part.pos);
            let stays = |p: &Part| p.pos == slot.part.pos && p.role == slot.part.role;
            if matches!(slot.part.role, Role::Plumb(..)) && !parts.iter().any(stays) {
                self.unplumb(&slot.part);
            }
            self.touch.remove(id, &slot.part);
            self.free_slots.push(id);
        }
        // The new ones join, with the groups they touch.
        let mut ids = Vec::with_capacity(parts.len());
        let mut new = Vec::new();
        for (part, kept) in parts.into_iter().zip(kept) {
            if let Some(id) = kept {
                ids.push(id);
                continue;
            }
            let id = self.free_slots.pop().unwrap_or_else(|| {
                self.slots.push(None);
                (self.slots.len() - 1) as PartId
            });
            self.touch.insert(id, &part);
            self.slots[id as usize] = Some(Slot {
                part,
                group: None,
                near: Vec::new(),
            });
            if found {
                self.fresh.insert(id);
            } else {
                self.loose.insert(id);
            }
            ids.push(id);
            new.push(id);
        }
        // (What touches does so both ways.)
        let mut joined: Vec<PartId> = new.clone();
        for &id in &new {
            let part = self.slots[id as usize].as_ref().expect("just put").part;
            let near = self.touch.of(id, &part);
            for &j in &near {
                let other = self.slots[j as usize].as_mut().expect("live");
                other.near.push(id);
                if let Some(g) = other.group {
                    self.break_up(g);
                }
            }
            joined.extend(&near);
            let own = self.slots[id as usize].as_mut().expect("just put");
            own.near.extend(near);
        }
        joined.sort_unstable();
        joined.dedup();
        for id in joined {
            let near = &mut self.slots[id as usize].as_mut().expect("live").near;
            near.sort_unstable();
            near.dedup();
        }
        self.sections.insert(pos, ids);
    }

    /// Group the loose parts, and as many of those just found as there's time
    /// for, and work out each new group.
    fn regroup(&mut self) {
        let mut loose: Vec<PartId> = std::mem::take(&mut self.loose).into_iter().collect();
        loose.sort_unstable();
        for id in loose {
            self.group(id);
        }
        let before = self.regrouped;
        while self.regrouped - before < FOUND_PER_TICK
            && let Some(id) = self.fresh.pop_first()
        {
            self.group(id);
        }
    }

    /// Group part `start` with all it's joined to, if it isn't yet.
    fn group(&mut self, start: PartId) {
        let first = self.slots[start as usize].as_ref().expect("live");
        if first.group.is_some() {
            return;
        }
        let g = self.free_groups.pop().unwrap_or_else(|| {
            self.groups.push(None);
            (self.groups.len() - 1) as GroupId
        });
        // Flood out over what touches. (None of it is in another group: that
        // would have been broken up.)
        let mut members = vec![start];
        self.slots[start as usize].as_mut().expect("live").group = Some(g);
        let mut i = 0;
        while let Some(&at) = members.get(i) {
            i += 1;
            let near = std::mem::take(&mut self.slots[at as usize].as_mut().expect("live").near);
            for &j in &near {
                let other = self.slots[j as usize].as_mut().expect("live");
                if other.group.is_none() {
                    other.group = Some(g);
                    members.push(j);
                }
            }
            self.slots[at as usize].as_mut().expect("live").near = near;
        }
        members.sort_unstable();
        for m in &members {
            self.fresh.remove(m);
        }
        self.regrouped += members.len();
        let mut group = self.work_out(members);
        self.stores.put(&mut group, g);
        if !group.circuit.elements.is_empty() {
            self.logic.insert(g);
            self.awake.insert(g);
        }
        self.groups[g as usize] = Some(group);
        self.stale.insert(g);
    }

    /// The networks and circuit of a group of parts, and the sections they
    /// reach towards.
    fn work_out(&mut self, members: Vec<PartId>) -> Group {
        let all: Vec<Part> = members
            .iter()
            .map(|&m| self.slots[m as usize].as_ref().expect("live").part)
            // A panel makes as much as it sees of the sky.
            .map(|p| match p.role {
                Role::Panel(most) => Part {
                    role: Role::Panel(most * self.suns_on.get(&p.pos).copied().unwrap_or(1.0)),
                    ..p
                },
                _ => p,
            })
            .collect();
        // Grown as if every relay carried power, so what's past one is
        // known when it does.
        let (of, nets) = power::networks(&all, |_| true);
        let circuit = power::circuit(&all);
        let mut rooted = vec![false; nets.len()];
        for (i, p) in all.iter().enumerate() {
            rooted[of[i]] |= p.role == Role::Lamp
                || p.role.is_logic()
                || matches!(p.role, Role::Turning(t) if t.kind.is_driver());
        }
        let cell = power::CELL;
        let mut awaits = Set::default();
        for (i, p) in all.iter().enumerate() {
            let plumbing = matches!(p.role, Role::Plumb(..) | Role::Hose(_));
            if circuit.fiber[i].is_none()
                && !(p.role.is_power() && rooted[of[i]])
                && !matches!(p.role, Role::Turning(_))
                && !plumbing
            {
                continue;
            }
            let near = self.reached(p.lo * cell, p.hi * cell);
            if near.len() == 1 {
                continue;
            }
            for s in near {
                self.want(s);
                if plumbing && !self.has(s) {
                    awaits.insert(s);
                }
            }
        }
        self.fill_tanks(&all);
        // Signals carry over to the networks their pipes are in now.
        let mut signals = vec![0.0f32; circuit.signals];
        let mut pipes = Vec::new();
        for (i, p) in all.iter().enumerate() {
            if let Some(n) = circuit.fiber[i] {
                let was = self
                    .lit_pipes
                    .get(&p.pos)
                    .copied()
                    .or_else(|| self.remembered.remove(&p.pos));
                if let Some(l) = was
                    && signals[n] == 0.0
                {
                    signals[n] = l as f32 / 100.0;
                }
                pipes.push((p.pos, n));
            }
        }
        let batteries: Vec<(I64Vec3, usize)> = all
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.role, Role::Battery(_)))
            .map(|(i, p)| (p.pos, i))
            .collect();
        // Each network's batteries as one store, holding what they did; one
        // it hasn't seen is the world's, and comes charged (a player's is
        // put down empty: `built`).
        let mut stored = vec![0.0; nets.len()];
        for &(p, i) in &batteries {
            if let Role::Battery(c) = all[i].role {
                stored[of[i]] += c * self.fills.remove(&p).unwrap_or(1.0);
            }
        }
        let flows = nets
            .iter()
            .zip(stored)
            .map(|(n, s)| Flow::new(n, s))
            .collect();
        let closed = circuit.closed(&signals);
        let live = live(&all, &closed);

        let switched: Map<usize, Vec<usize>> = circuit.lamps.iter().cloned().collect();
        let lamps = all
            .iter()
            .enumerate()
            .filter(|(_, p)| p.role == Role::Lamp)
            .map(|(i, p)| (p.pos, i, switched.get(&i).cloned().unwrap_or_default()))
            .collect();
        let turning = all
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p.role {
                Role::Turning(t) => Some((p.pos, i, t)),
                _ => None,
            })
            .collect();
        let belts = all
            .iter()
            .filter_map(|p| match p.role {
                Role::Belt(b) => Some((p.pos, b)),
                _ => None,
            })
            .collect();
        // The cell on top of each spring or drain: its parts' cells are
        // half a stud across, the water's a stud.
        let taps = circuit
            .taps
            .iter()
            .filter_map(|(i, by)| {
                let p = &all[*i];
                let Role::Tap(t) = p.role else { return None };
                let stud = UNITS_PER_STUD as i64;
                let top = I64Vec3::new(
                    (p.lo.x * cell.x).div_euclid(stud),
                    p.hi.y,
                    (p.lo.z * cell.z).div_euclid(stud),
                );
                Some((p.pos, t, top, by.clone()))
            })
            .collect();
        let plumbing = |p: &Part| matches!(p.role, Role::Plumb(..));
        let mut group = Group {
            has_plumbing: all.iter().any(plumbing),
            stores: Vec::new(),
            draws: Draws::new(&all, &of, &circuit),
            plumbed: None,
            valves: Vec::new(),
            turning,
            belts,
            taps,
            parts: members,
            circuit,
            of,
            flows,
            batteries,
            live,
            lamps,
            pipes,
            signals,
            all,
            closed,
        };
        group.plumb();
        if let Some(p) = &mut group.plumbed {
            Arc::make_mut(p).awaits = awaits.into_iter().collect();
        }
        group
    }

    /// One gate delay on, in every group whose signals may change: one in
    /// which none did sleeps till something else does.
    fn step(&mut self, sunny: bool) {
        let awake = std::mem::take(&mut self.awake);
        #[cfg(test)]
        {
            self.stepped += awake.len();
        }
        for i in awake {
            let g = self.groups[i as usize].as_mut().expect("awake groups live");
            let powered: Vec<bool> = (g.circuit.elements.iter())
                .map(|e| g.powered(e.part))
                .collect();
            let next = (g.circuit).step(&g.signals, &powered, sunny, &power::Input::default());
            if next == g.signals {
                continue;
            }
            g.signals = next;
            self.stale.insert(i);
            self.awake.insert(i);
            self.stores.draw(g);
            // Relays follow their signals, and power follows them.
            let closed = g.circuit.closed(&g.signals);
            if closed != g.closed {
                g.live = live(&g.all, &closed);
                g.closed = closed;
            }
        }
    }

    /// Move on to time of day `day`; `gate` when the logic takes a step,
    /// and energy flows. Returns what went on and off.
    pub fn update(&mut self, day: f64, gate: bool) -> Changes {
        self.regroup();
        let slot = power::slot(day);
        if gate {
            let suns = self.suns;
            let sun = |d: f64| suns[power::slot(d)];
            let from = self.last.unwrap_or(day);
            self.last = Some(day);
            // Energy flows since the last step, with what was on then.
            let stretches = power::stretches(from, day, sun);
            for (g, switched) in self.stores.pass(&stretches, &mut self.groups) {
                self.stale.insert(g);
                if switched && self.logic.contains(&g) {
                    self.awake.insert(g);
                }
            }
            let sunny = self.suns[slot] > 0.02;
            if sunny != self.sunny {
                self.sunny = sunny;
                self.awake.extend(&self.logic);
            }
            self.step(sunny);
        }
        // What was lit before, of everything that may have changed.
        let mut touched = std::mem::take(&mut self.touched);
        for &g in &self.stale {
            let g = self.groups[g as usize].as_mut().expect("stale groups live");
            g.plumb();
            touched.extend(g.plumbing());
            touched.extend(g.lamps.iter().map(|l| l.0));
            touched.extend(g.pipes.iter().map(|p| p.0));
            touched.extend(g.turning.iter().map(|t| t.0));
            touched.extend(g.taps.iter().map(|t| t.0));
            touched.extend(g.batteries.iter().map(|b| b.0));
            touched.extend(g.circuit.elements.iter().map(|e| g.all[e.part].pos));
            touched.extend(g.circuit.relays.iter().map(|r| g.all[r.0].pos));
        }
        if touched.is_empty() {
            let mut out = Changes::default();
            self.tell_relooked(&mut out);
            return out;
        }
        let before: Vec<(I64Vec3, bool, i8, f32, Option<u8>, PartLook)> = touched
            .iter()
            .map(|p| {
                self.tables.remove(p);
                self.servos.remove(p);
                self.taps.remove(p);
                (
                    *p,
                    self.lit_lamps.remove(p),
                    self.lit_pipes.remove(p).unwrap_or(0),
                    self.spinning.remove(p).unwrap_or(0.0),
                    self.levels.remove(p),
                    self.looks.remove(p).unwrap_or_default(),
                )
            })
            .collect();
        let sunny = self.suns[slot] > 0.02;
        let stale = std::mem::take(&mut self.stale);
        for &g in &stale {
            let g = self.groups[g as usize].as_ref().expect("stale groups live");
            let signals = &g.signals;
            let on = |nets: &[usize]| nets.is_empty() || power::level(signals, nets) > 0.0;
            for (p, n, by) in &g.lamps {
                if g.powered(*n) && on(by) {
                    self.lit_lamps.insert(*p);
                }
            }
            for (p, t, cell, by) in &g.taps {
                if power::tap_runs(signals, by) {
                    self.taps.insert(*p, (*t, *cell));
                }
            }
            for &(p, n) in &g.pipes {
                let l = power::level_code(signals[n]);
                if l != 0 {
                    self.lit_pipes.insert(p, l);
                }
            }
            for &(p, i) in &g.batteries {
                self.levels.insert(p, g.flows[g.of[i]].gauge());
            }
            for (i, look) in
                g.circuit
                    .looks(signals, |i| g.powered(i), sunny, &power::Input::default())
            {
                if look != PartLook::default() {
                    self.looks.insert(g.all[i].pos, look);
                }
            }
            if !g.turning.is_empty() {
                let parts: Vec<Turning> = g.turning.iter().map(|t| t.2).collect();
                let drive = g.circuit.motor_drive(&g.signals);
                let speeds = kinetic::solve_with(&parts, &g.belts, |i| {
                    let part = g.turning[i].1;
                    g.powered(part)
                        .then(|| drive.get(&part).copied().unwrap_or(1.0))
                });
                // A servo is set by the level along it: a whole turn
                // anticlockwise from its front at +100%.
                for &(p, i, t) in &g.turning {
                    if t.kind == kinetic::KineticKind::Servo && g.powered(i) {
                        let level = g
                            .circuit
                            .motors
                            .iter()
                            .find(|m| m.0 == i)
                            .map_or(0.0, |(_, by)| power::level(&g.signals, by));
                        let angle = level as f64 * std::f64::consts::TAU * t.sign as f64;
                        self.servos.insert(p, (t, angle));
                    }
                }
                for (t, w) in g.turning.iter().zip(speeds) {
                    let w = kinetic::seen_speed(t.2.kind, w.unwrap_or(0.0));
                    if w != 0.0 {
                        self.spinning.insert(t.0, w);
                        if t.2.kind == kinetic::KineticKind::Turntable {
                            self.tables.insert(t.0, t.2);
                        }
                    }
                }
            }
        }
        for g in stale {
            self.show_plumbing(g);
            self.keep_plumbed(g);
        }
        let mut out = Changes::default();
        for (p, lamp, pipe, spin, level, look) in before {
            let now = self.looks.get(&p).copied().unwrap_or_default();
            if now != look {
                out.looks.push((p, now));
            }
            let now = self.levels.get(&p).copied();
            if now != level {
                out.batteries.push((p, now.unwrap_or(0)));
            }
            let now = self.spinning.get(&p).copied().unwrap_or(0.0);
            if now != spin {
                out.spins.push((p, now));
            }
            match (lamp, self.lit_lamps.contains(&p)) {
                (false, true) => out.lamps.0.push(p),
                (true, false) => out.lamps.1.push(p),
                _ => {}
            }
            let now = self.lit_pipes.get(&p).copied().unwrap_or(0);
            if now != pipe {
                out.pipes.push((p, now));
            }
        }
        self.tell_relooked(&mut out);
        out
    }
}

#[cfg(test)]
mod tests;
