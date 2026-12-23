//! Power and logic, run by the server (§5.2, §5.3): which lamps are lit
//! and which light pipes carry a signal. Clients only draw what they're
//! told (`ServerMsg::Lit`), so every player sees the same.
//!
//! The server keeps the electrical parts of every section it has looked
//! at, loaded or not, and looks at more as it needs them: every section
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

use std::collections::VecDeque;

use glam::{I64Vec3, IVec3};
use superbrick_common::kinetic::{self, Turning};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos, UNITS_PER_STUD};
use superbrick_common::power::{self, Circuit, Flow, Part, Role, Roles, SLOTS, Tap};
use superbrick_common::quick::{Map, Set};
use superbrick_common::section::Section;
use superbrick_common::shape::{PartLook, ShapeId, ShapeRegistry};
use superbrick_common::sunlight::{self, Point};

/// Sections looked at per tick.
pub const INDEX_PER_TICK: usize = 96;
/// Ticks per gate delay.
pub const GATE_TICKS: u64 = 3;
/// Most sections whose parts are kept.
const INDEX_MAX: usize = 200_000;
/// The six face neighbours of a cell.
const FACES: [I64Vec3; 6] = [
    I64Vec3::X,
    I64Vec3::NEG_X,
    I64Vec3::Y,
    I64Vec3::NEG_Y,
    I64Vec3::Z,
    I64Vec3::NEG_Z,
];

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
    flows: Vec<Flow>,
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
}

impl Group {
    /// Whether part `i` has power now.
    fn powered(&self, i: usize) -> bool {
        self.live[i] && self.flows[self.of[i]].on
    }

    /// How full the batteries of part `i`'s network are, 0 to 1.
    fn fill(&self, i: usize) -> f32 {
        self.flows[self.of[i]].fill()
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
    sections: Map<SectionPos, Vec<PartId>>,
    slots: Vec<Option<Slot>>,
    free_slots: Vec<PartId>,
    /// Which part fills each cell.
    cells: Map<I64Vec3, PartId>,
    /// The cables ending in each cell (§5.4).
    links: Map<I64Vec3, Vec<PartId>>,
    groups: Vec<Option<Group>>,
    free_groups: Vec<GroupId>,
    /// Parts to be grouped again: new ones, and those of groups broken up.
    loose: Set<PartId>,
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
            sections: Map::default(),
            slots: Vec::new(),
            free_slots: Vec::new(),
            cells: Map::default(),
            links: Map::default(),
            groups: Vec::new(),
            free_groups: Vec::new(),
            loose: Set::default(),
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
            last: None,
            tables: Map::default(),
            servos: Map::default(),
            remembered: lit_pipes,
            touched: Set::default(),
            stale: Set::default(),
            regrouped: 0,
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
            out.extend(g.batteries.iter().map(|&(p, i)| (p, g.fill(i))));
        }
        out
    }

    /// Take how full the battery at `p` is (0 to 1), as it leaves: it's
    /// carried off (in a construct). Call once its section has changed.
    pub fn take_fill(&mut self, p: I64Vec3) -> Option<f32> {
        self.fills.remove(&p)
    }

    /// A player built `brick`: a battery starts empty (those the world
    /// builds come charged).
    pub fn built(&mut self, brick: &superbrick_common::world::Brick) {
        if self.roles.is_battery(brick.kind.shape) {
            self.fills.insert(brick.pos, 0.0);
        }
    }

    /// The battery at `p` (put there since, or about to be) is `fill` full.
    pub fn put_fill(&mut self, p: I64Vec3, fill: f32) {
        self.fills.insert(p, fill);
    }

    /// The pipes to save as lit: those lit now and those remembered.
    pub fn saved_pipes(&self) -> Vec<(I64Vec3, i8)> {
        let mut out: Map<I64Vec3, i8> = self.remembered.clone();
        out.extend(&self.lit_pipes);
        out.into_iter().collect()
    }

    /// Whether section `pos` has been looked at.
    pub fn has(&self, pos: SectionPos) -> bool {
        self.sections.contains_key(&pos)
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

    fn cells_of(p: &Part) -> impl Iterator<Item = I64Vec3> {
        let (lo, hi) = (p.lo, p.hi);
        (lo.z..hi.z).flat_map(move |z| {
            (lo.y..hi.y).flat_map(move |y| (lo.x..hi.x).map(move |x| I64Vec3::new(x, y, z)))
        })
    }

    /// The parts that `part` touches, or that a cable links it to: a
    /// little more than any network joins, never less.
    fn touching(&self, part: &Part) -> Vec<PartId> {
        let mut out = Vec::new();
        // A fibre ends just outside what it's plugged into, a wire just
        // inside: what's in or beside the cell it ends in.
        if let Some(ends) = part.link {
            for e in ends {
                out.extend(self.cells.get(&e));
                out.extend(self.links.get(&e).into_iter().flatten());
                for d in FACES {
                    out.extend(self.cells.get(&(e + d)));
                    out.extend(self.links.get(&(e + d)).into_iter().flatten());
                }
            }
            return out;
        }
        for c in Self::cells_of(part) {
            out.extend(self.links.get(&c).into_iter().flatten());
            for d in FACES {
                out.extend(self.cells.get(&(c + d)));
                out.extend(self.links.get(&(c + d)).into_iter().flatten());
            }
        }
        out
    }

    /// Break up group `g`: its parts are grouped again at the next update.
    fn break_up(&mut self, g: GroupId) {
        let Some(group) = self.groups[g as usize].take() else {
            return;
        };
        self.free_groups.push(g);
        self.stale.remove(&g);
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
        // Its batteries keep their charge, to share with what they join.
        for &(p, i) in &group.batteries {
            self.touched.insert(p);
            self.fills.insert(p, group.fill(i));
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
        let parts = section.map_or_else(Vec::new, |s| parts(reg, &self.roles, pos, s));
        self.set_parts(pos, parts);
    }

    /// The parts of section `pos` are now `parts` (as [`parts`] finds them).
    pub fn set_parts(&mut self, pos: SectionPos, parts: Vec<Part>) {
        let old = self.sections.remove(&pos).unwrap_or_default();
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
            self.look_up(pos);
        } else if column.is_empty() {
            self.panels.remove(&(pos.0.x, pos.0.z));
        }
        // The old parts go, and their groups are worked out again.
        for id in old {
            let Some(slot) = self.slots[id as usize].take() else {
                continue;
            };
            if let Some(g) = slot.group {
                self.break_up(g);
            }
            self.loose.remove(&id);
            self.touched.insert(slot.part.pos);
            for c in Self::cells_of(&slot.part) {
                if self.cells.get(&c) == Some(&id) {
                    self.cells.remove(&c);
                }
            }
            for e in slot.part.link.into_iter().flatten() {
                if let Some(l) = self.links.get_mut(&e) {
                    l.retain(|&x| x != id);
                    if l.is_empty() {
                        self.links.remove(&e);
                    }
                }
            }
            self.free_slots.push(id);
        }
        // The new ones join, with the groups they touch.
        let mut ids = Vec::with_capacity(parts.len());
        for part in parts {
            let id = self.free_slots.pop().unwrap_or_else(|| {
                self.slots.push(None);
                (self.slots.len() - 1) as PartId
            });
            for c in Self::cells_of(&part) {
                self.cells.insert(c, id);
            }
            for e in part.link.into_iter().flatten() {
                self.links.entry(e).or_default().push(id);
            }
            self.slots[id as usize] = Some(Slot { part, group: None });
            self.loose.insert(id);
            ids.push(id);
        }
        for &id in &ids {
            let part = self.slots[id as usize].as_ref().expect("just put").part;
            let near: Set<GroupId> = self
                .touching(&part)
                .into_iter()
                .filter_map(|j| self.slots[j as usize].as_ref()?.group)
                .collect();
            for g in near {
                self.break_up(g);
            }
        }
        self.sections.insert(pos, ids);
    }

    /// Group the loose parts, and work out each new group.
    fn regroup(&mut self) {
        let mut loose: Vec<PartId> = std::mem::take(&mut self.loose).into_iter().collect();
        loose.sort_unstable();
        self.regrouped += loose.len();
        let mut seen: Set<PartId> = Set::default();
        for start in loose {
            if !seen.insert(start) {
                continue;
            }
            // Flood out over touching cells.
            let mut members = vec![start];
            let mut i = 0;
            while i < members.len() {
                let part = self.slots[members[i] as usize].as_ref().expect("live").part;
                i += 1;
                for j in self.touching(&part) {
                    if seen.insert(j) {
                        members.push(j);
                    }
                }
            }
            members.sort_unstable();
            let g = self.free_groups.pop().unwrap_or_else(|| {
                self.groups.push(None);
                (self.groups.len() - 1) as GroupId
            });
            for &m in &members {
                self.slots[m as usize].as_mut().expect("live").group = Some(g);
            }
            let group = self.work_out(members);
            self.groups[g as usize] = Some(group);
            self.stale.insert(g);
        }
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
        let size = I64Vec3::splat(SECTION_SIZE as i64);
        for (i, p) in all.iter().enumerate() {
            if circuit.fiber[i].is_none()
                && !(p.role.is_power() && rooted[of[i]])
                && !matches!(p.role, Role::Turning(_))
            {
                continue;
            }
            let lo = (p.lo * cell - cell - self.reach).div_euclid(size);
            let hi = (p.hi * cell + cell + self.reach - 1).div_euclid(size);
            if lo == hi {
                continue;
            }
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        self.want(SectionPos(IVec3::new(x as i32, y as i32, z as i32)));
                    }
                }
            }
        }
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
        Group {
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
            for (i, g) in self.groups.iter_mut().enumerate() {
                let Some(g) = g else { continue };
                if g.flows.is_empty() {
                    continue;
                }
                let demand = power::demand(&g.all, &g.of, g.flows.len(), &g.circuit, &g.signals);
                let mut changed = false;
                for (f, d) in g.flows.iter_mut().zip(demand) {
                    let was = (f.on, f.gauge());
                    f.advance(from, day, d, sun);
                    changed |= was != (f.on, f.gauge());
                }
                if changed {
                    self.stale.insert(i as GroupId);
                }
            }
            let sunny = self.suns[slot] > 0.02;
            for (i, g) in self.groups.iter_mut().enumerate() {
                let Some(g) = g else { continue };
                if g.circuit.elements.is_empty() {
                    continue;
                }
                let powered: Vec<bool> = g
                    .circuit
                    .elements
                    .iter()
                    .map(|e| g.powered(e.part))
                    .collect();
                let next = g
                    .circuit
                    .step(&g.signals, &powered, sunny, &power::Input::default());
                if next != g.signals {
                    g.signals = next;
                    self.stale.insert(i as GroupId);
                    // Relays follow their signals, and power follows them.
                    let closed = g.circuit.closed(&g.signals);
                    if closed != g.closed {
                        g.live = live(&g.all, &closed);
                        g.closed = closed;
                    }
                }
            }
        }
        // What was lit before, of everything that may have changed.
        let mut touched = std::mem::take(&mut self.touched);
        for &g in &self.stale {
            let g = self.groups[g as usize].as_ref().expect("stale groups live");
            touched.extend(g.lamps.iter().map(|l| l.0));
            touched.extend(g.pipes.iter().map(|p| p.0));
            touched.extend(g.turning.iter().map(|t| t.0));
            touched.extend(g.taps.iter().map(|t| t.0));
            touched.extend(g.batteries.iter().map(|b| b.0));
            touched.extend(g.circuit.elements.iter().map(|e| g.all[e.part].pos));
            touched.extend(g.circuit.relays.iter().map(|r| g.all[r.0].pos));
        }
        if touched.is_empty() {
            return Changes::default();
        }
        let before: Vec<(I64Vec3, bool, i8, f32, Option<u8>, PartLook)> = touched
            .iter()
            .map(|&p| {
                (
                    p,
                    self.lit_lamps.contains(&p),
                    self.lit_pipes.get(&p).copied().unwrap_or(0),
                    self.spinning.get(&p).copied().unwrap_or(0.0),
                    self.levels.get(&p).copied(),
                    self.looks.get(&p).copied().unwrap_or_default(),
                )
            })
            .collect();
        let sunny = self.suns[slot] > 0.02;
        for p in &touched {
            self.looks.remove(p);
            self.levels.remove(p);
            self.lit_lamps.remove(p);
            self.lit_pipes.remove(p);
            self.spinning.remove(p);
            self.tables.remove(p);
            self.servos.remove(p);
            self.taps.remove(p);
        }
        for g in std::mem::take(&mut self.stale) {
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
                    let w = w.unwrap_or(0.0);
                    if w != 0.0 {
                        self.spinning.insert(t.0, w);
                        if t.2.kind == kinetic::KineticKind::Turntable {
                            self.tables.insert(t.0, t.2);
                        }
                    }
                }
            }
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
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use superbrick_common::colour;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::section::BrickFlags;
    use superbrick_common::shape::{BrickKind, Colour};
    use superbrick_common::world::{Brick, World};

    fn place(
        world: &mut World,
        reg: &ShapeRegistry,
        name: &str,
        c: Colour,
        p: [i64; 3],
    ) -> SectionPos {
        world
            .place(
                reg,
                Brick {
                    kind: BrickKind {
                        shape: reg.by_name(name).unwrap(),
                        colour: c,
                    },
                    pos: I64Vec3::from_array(p),
                    orient: Orientation::IDENTITY,
                    flags: BrickFlags::default(),
                    state: 0,
                },
            )
            .unwrap()
            .section
    }

    /// A long powered line of lamps across many sections, and far away a
    /// little circuit: changing the circuit works out only its own group,
    /// and what's lit is the same as working everything out afresh.
    #[test]
    fn changes_stay_local() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut touched = Set::default();
        for k in 0..200 {
            let z = -80 * k;
            touched.insert(place(
                &mut world,
                &reg,
                "plate_1x8",
                colour::COPPER,
                [0, 0, z],
            ));
            if k % 40 == 0 {
                touched.insert(place(
                    &mut world,
                    &reg,
                    "round_brick_1x1",
                    colour::LAMP,
                    [0, 4, z],
                ));
            }
        }
        for z in [-15920, -15840, -15760] {
            touched.insert(place(
                &mut world,
                &reg,
                "battery_2x2",
                colour::BLACK,
                [0, 4, z],
            ));
        }
        let far = [5000, 0, 5000];
        touched.insert(place(&mut world, &reg, "plate_4x4", colour::COPPER, far));
        touched.insert(place(
            &mut world,
            &reg,
            "battery_1x1",
            colour::BLACK,
            [5000, 4, 5000],
        ));
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        grid.update(0.0, true);
        let line = grid.lit_lamps().len();
        assert_eq!(line, 5);
        let before = grid.regrouped;
        let s = place(&mut world, &reg, "switch_on", colour::RED, [5020, 4, 5000]);
        let pipe = [5030, 4, 5000];
        let s2 = place(&mut world, &reg, "pipe_1x4", colour::WHITE, pipe);
        grid.set(&reg, s, world.section(s));
        grid.set(&reg, s2, world.section(s2));
        let mut changes = Changes::default();
        for _ in 0..3 {
            let c = grid.update(0.0, true);
            changes.pipes.extend(c.pipes);
        }
        assert!(
            grid.regrouped - before < 10,
            "{} parts regrouped",
            grid.regrouped - before
        );
        assert_eq!(changes.pipes, vec![(I64Vec3::from_array(pipe), 100)]);
        assert_eq!(grid.lit_lamps().len(), line);
        // The same as afresh.
        let mut fresh = Grid::new(&reg, Map::default(), Map::default());
        for &s in touched.iter().chain([&s, &s2]) {
            fresh.set(&reg, s, world.section(s));
        }
        for _ in 0..3 {
            fresh.update(0.0, true);
        }
        assert_eq!(fresh.lit_lamps(), grid.lit_lamps());
        assert_eq!(fresh.lit_pipes(), grid.lit_pipes());
        // Cutting the line in the middle darkens the far half.
        let mid = SectionPos::containing(I64Vec3::new(0, 0, -6400));
        let cut: Vec<_> = world
            .section(mid)
            .unwrap()
            .iter()
            .filter(|(_, b)| b.pos.get().z == 0)
            .map(|(slot, _)| slot)
            .collect();
        for slot in cut {
            world.remove(
                &reg,
                superbrick_common::world::BrickRef { section: mid, slot },
            );
        }
        grid.set(&reg, mid, world.section(mid));
        grid.update(0.0, true);
        assert!(grid.lit_lamps().len() < line && !grid.lit_lamps().is_empty());
    }

    /// A panel feeds a lamp through a relay: the lamp is lit only while
    /// the switch beside the relay's light pipe is on.
    #[test]
    fn relays_switch_power() {
        let reg = ShapeRegistry::builtin();
        let build = |switch: &str| {
            let mut world = World::new();
            let mut touched = Set::default();
            // Panel side, relay, lamp side, in a row along x.
            touched.insert(place(
                &mut world,
                &reg,
                "plate_2x2",
                colour::COPPER,
                [0, 0, 0],
            ));
            touched.insert(place(
                &mut world,
                &reg,
                "solar_panel_2x2",
                colour::BLACK,
                [0, 4, 0],
            ));
            touched.insert(place(&mut world, &reg, "relay", colour::BLACK, [20, 0, 0]));
            touched.insert(place(
                &mut world,
                &reg,
                "plate_2x2",
                colour::COPPER,
                [40, 0, 0],
            ));
            touched.insert(place(
                &mut world,
                &reg,
                "round_brick_1x1",
                colour::LAMP,
                [40, 4, 0],
            ));
            // The switch, powered from the panel side, and its pipe along
            // the relay.
            touched.insert(place(&mut world, &reg, switch, colour::RED, [10, 0, 20]));
            touched.insert(place(
                &mut world,
                &reg,
                "pipe_1x2",
                colour::WHITE,
                [20, 0, 20],
            ));
            let mut grid = Grid::new(&reg, Map::default(), Map::default());
            for &s in &touched {
                grid.set(&reg, s, world.section(s));
            }
            for _ in 0..6 {
                grid.update(0.5, true);
            }
            grid.lit_lamps().clone()
        };
        let lamp = I64Vec3::new(40, 4, 0);
        assert!(
            !build("switch_off").contains(&lamp),
            "lit with the relay open"
        );
        assert!(
            build("switch_on").contains(&lamp),
            "dark with the relay closed"
        );
    }

    /// A light relay passes the light at its back on out of its front
    /// while a switch beside it is on, and players are told how it looks:
    /// its shutter open, the light through it.
    #[test]
    fn light_relays_pass_light_and_show_it() {
        use superbrick_common::shape::{Cue, Signal};
        let reg = ShapeRegistry::builtin();
        let build = |control: &str| {
            let mut world = World::new();
            let mut touched = Set::default();
            let mut put = |name: &str, c: Colour, p: [i64; 3]| {
                touched.insert(place(&mut world, &reg, name, c, p));
            };
            put("plate_6x6", colour::COPPER, [0, 0, -20]);
            put("solar_panel_2x2", colour::BLACK, [0, 4, -20]);
            put("relay_optic", colour::TEAL, [20, 4, 20]);
            // Its back, lit by a switch.
            put("pipe_1x2", colour::WHITE, [20, 4, 0]);
            put("switch_on", colour::RED, [20, 4, -20]);
            // Its left, and the switch working it.
            put("pipe_1x2", colour::WHITE, [10, 4, 20]);
            put(control, colour::RED, [0, 4, 20]);
            // Its front.
            put("pipe_1x2", colour::WHITE, [20, 4, 40]);
            let mut grid = Grid::new(&reg, Map::default(), Map::default());
            for &s in &touched {
                grid.set(&reg, s, world.section(s));
            }
            let mut looks = Vec::new();
            for _ in 0..8 {
                looks.extend(grid.update(0.5, true).looks);
            }
            let relay = I64Vec3::new(20, 4, 20);
            let told = looks.iter().rev().find(|l| l.0 == relay).map(|l| l.1);
            assert_eq!(told, grid.looks().get(&relay).copied(), "players were told");
            let front = grid.lit_pipes().get(&I64Vec3::new(20, 4, 40)).copied();
            (front, grid.looks()[&relay])
        };
        let (front, look) = build("switch_off");
        assert_eq!(front, None, "shut");
        assert!(look.cue(Cue::Power) && !look.cue(Cue::Active) && look.level(Signal::A) == 100);
        let (front, look) = build("switch_on");
        assert_eq!(front, Some(100), "open");
        assert!(look.cue(Cue::Active) && look.level(Signal::Out) == 100);
    }

    /// A relay whose lamp draws on the network that works its switch
    /// can't flicker: what the network affords doesn't hang on the relay.
    #[test]
    fn relays_dont_flicker() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut touched = Set::default();
        let mut put = |name: &str, c: Colour, p: [i64; 3]| {
            touched.insert(place(&mut world, &reg, name, c, p));
        };
        put("plate_4x4", colour::COPPER, [0, 0, 0]);
        put("solar_panel_2x2", colour::BLACK, [0, 4, 0]);
        put("battery_1x1", colour::BLACK, [20, 4, 0]);
        put("round_brick_1x1", colour::LAMP, [30, 4, 0]);
        put("switch_on", colour::RED, [30, 4, 20]);
        put("relay", colour::BLACK, [40, 0, 20]);
        put("pipe_1x2", colour::WHITE, [40, 4, 20]);
        put("plate_2x2", colour::COPPER, [60, 0, 20]);
        put("round_brick_1x1", colour::LAMP, [60, 4, 20]);
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        let far = I64Vec3::new(60, 4, 20);
        let mut ever = false;
        for k in 0..SLOTS {
            let day = k as f64 / SLOTS as f64;
            for _ in 0..10 {
                grid.update(day, true);
            }
            let settled = grid.lit_lamps().clone();
            for _ in 0..10 {
                let c = grid.update(day, true);
                assert!(c.is_empty(), "slot {k}: still changing: {c:?}");
            }
            assert_eq!(grid.lit_lamps(), &settled);
            ever |= settled.contains(&far);
        }
        assert!(ever, "the lamp past the relay is never lit");
    }

    /// A battery's gauge follows its charge over the day: charged up by
    /// the afternoon sun, lower before dawn after a night of keeping lamps
    /// lit; told only when it changes.
    #[test]
    fn batteries_say_how_full_they_are() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut touched = Set::default();
        let mut put = |name: &str, c: Colour, p: [i64; 3]| {
            touched.insert(place(&mut world, &reg, name, c, p));
        };
        put("plate_4x4", colour::COPPER, [0, -4, 0]);
        put("solar_panel_2x2", colour::BLACK, [0, 0, 0]);
        put("battery_1x1", colour::BLACK, [20, 0, 0]);
        put("round_brick_1x1", colour::LAMP, [30, 0, 30]);
        put("round_brick_1x1", colour::LAMP, [20, 0, 30]);
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        let at = I64Vec3::new(20, 0, 0);
        let c = grid.update(0.7, true);
        let evening = grid.levels()[&at];
        assert_eq!(c.batteries, vec![(at, evening)]);
        assert!(grid.update(0.7, true).batteries.is_empty(), "unchanged");
        grid.update(0.22, true);
        let dawn = grid.levels()[&at];
        assert!(dawn < evening, "drained overnight: {evening} -> {dawn}");
    }

    /// A battery stores what's spare and spends it: a running motor draws
    /// it down through the night until it's flat and stops; it keeps its
    /// charge when its network is worked out again; a panel added charges
    /// it in the day, and the motor runs again.
    #[test]
    fn batteries_store_and_spend() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let put = |world: &mut World, name: &str, c: Colour, p: [i64; 3]| {
            place(world, &reg, name, c, p);
        };
        let sync = |grid: &mut Grid, world: &World| {
            let all: Vec<SectionPos> = world.sections().map(|(p, _)| p).collect();
            for s in all {
                grid.set(&reg, s, world.section(s));
            }
        };
        put(&mut world, "plate_6x6", colour::COPPER, [0, -4, 0]);
        put(&mut world, "wire_connector", colour::BLACK, [20, 0, 0]);
        put(&mut world, "motor", colour::BLACK, [0, 0, 0]);
        put(&mut world, "battery_2x2", colour::BLACK, [40, 0, 0]);
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        sync(&mut grid, &world);
        let at = I64Vec3::new(40, 0, 0);
        let motor = I64Vec3::ZERO;
        // From midnight, a gate step at a time: it comes charged, and the
        // motor runs on it...
        let steps_per_day = (crate::TICK_HZ as f64 * superbrick_common::protocol::DAY_SECONDS
            / GATE_TICKS as f64) as usize;
        let mut day = 0.0;
        let run = |grid: &mut Grid, days: f64, day: &mut f64| {
            for _ in 0..(days * steps_per_day as f64) as usize {
                *day = (*day + 1.0 / steps_per_day as f64) % 1.0;
                grid.update(*day, true);
            }
        };
        run(&mut grid, 0.01, &mut day);
        assert_eq!(grid.levels()[&at], power::GAUGE, "new, it comes charged");
        assert!(grid.spinning().contains_key(&motor));
        let fill = |grid: &Grid| grid.saved_fills().iter().find(|f| f.0 == at).unwrap().1;
        let full = fill(&grid);
        run(&mut grid, 0.1, &mut day);
        let drawn = fill(&grid);
        assert!(drawn < full, "drawn down: {full} -> {drawn}");
        // ...worked out again (something built on it), it keeps its charge...
        put(&mut world, "plate_1x1", colour::BLACK, [50, 0, 50]);
        sync(&mut grid, &world);
        grid.update(day, false);
        assert!(
            (fill(&grid) - drawn).abs() < 1e-6,
            "kept: {drawn} -> {}",
            fill(&grid)
        );
        // ...and with nothing making power, it runs flat and the motor stops.
        run(&mut grid, 2.0, &mut day);
        assert_eq!(fill(&grid), 0.0);
        assert_eq!(grid.levels()[&at], 0);
        assert!(!grid.spinning().contains_key(&motor), "flat: stopped");
        // A panel, and by the afternoon it runs, and the battery fills.
        put(&mut world, "solar_panel_2x2", colour::BLACK, [20, 0, 20]);
        sync(&mut grid, &world);
        let to_noon = (0.6 - day).rem_euclid(1.0);
        run(&mut grid, to_noon, &mut day);
        assert!(grid.spinning().contains_key(&motor), "the sun runs it");
        assert!(fill(&grid) > 0.0, "and charges it: {}", fill(&grid));
    }

    /// A panel powers a motor at noon; the motor turns an axle, a gear on
    /// it, and a large gear beside a third as fast the other way. At
    /// midnight, with no battery, they stop.
    #[test]
    fn motors_turn_gears() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut touched = Set::default();
        let mut put = |name: &str, c: Colour, p: [i64; 3]| {
            touched.insert(place(&mut world, &reg, name, c, p));
        };
        put("plate_4x4", colour::COPPER, [0, -4, 0]);
        put("wire_connector", colour::BLACK, [20, 0, 0]);
        put("solar_panel_2x2", colour::BLACK, [20, 0, 20]);
        put("motor", colour::BLACK, [0, 0, 0]);
        put("axle_2", colour::BLACK, [0, 0, -40]);
        put("gear_small", colour::BLACK, [0, 0, -60]);
        put("gear_large", colour::BLACK, [20, -20, -60]);
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        let c = grid.update(0.5, true);
        let w = |p: [i64; 3]| grid.spinning().get(&I64Vec3::from_array(p)).copied();
        let small = w([0, 0, -60]).expect("the small gear turns");
        let large = w([20, -20, -60]).expect("the large gear turns");
        assert!((large + small / 3.0).abs() < 1e-4);
        assert_eq!(w([0, 0, -40]), Some(small));
        // The motor too (though it isn't drawn turning).
        assert_eq!(c.spins.len(), 4, "{:?}", c.spins);
        let c = grid.update(0.0, true);
        assert!(grid.spinning().is_empty());
        assert_eq!(c.spins.len(), 4);
        assert!(c.spins.iter().all(|s| s.1 == 0.0));
    }

    #[test]
    fn belts_turn_pulleys() {
        use superbrick_common::cable::{self, CableKind};
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut touched = Set::default();
        let mut put = |world: &mut World, name: &str, c: Colour, p: [i64; 3]| {
            touched.insert(place(world, &reg, name, c, p));
        };
        put(&mut world, "plate_4x4", colour::COPPER, [0, -4, 0]);
        put(&mut world, "wire_connector", colour::BLACK, [20, 0, 0]);
        put(&mut world, "solar_panel_2x2", colour::BLACK, [20, 0, 20]);
        put(&mut world, "motor", colour::BLACK, [0, 0, 0]);
        put(&mut world, "axle_1", colour::BLACK, [0, 0, -20]);
        put(&mut world, "pulley_small", colour::BLACK, [0, 0, -30]);
        put(&mut world, "pulley_large", colour::BLACK, [-10, 100, -30]);
        let ends = |p: [i64; 3], name: &str| {
            let b = Brick {
                kind: BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour: colour::BLACK,
                },
                pos: I64Vec3::from_array(p),
                orient: Orientation::IDENTITY,
                flags: Default::default(),
                state: 0,
            };
            cable::exits(&reg, &b).unwrap().0
        };
        let belt = cable::string(
            &ends([0, 0, -30], "pulley_small"),
            &ends([-10, 100, -30], "pulley_large"),
            CableKind::Belt,
            colour::DARK_GREY,
            |_, _, _, _| None,
        )
        .unwrap();
        touched.insert(world.add_cable(&belt).unwrap());
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        grid.update(0.5, true);
        let w = |p: [i64; 3]| grid.spinning().get(&I64Vec3::from_array(p)).copied();
        let small = w([0, 0, -30]).expect("the small pulley turns");
        let large = w([-10, 100, -30]).expect("the belt turns the large one");
        assert!((large - small / 2.0).abs() < 1e-4, "{small} {large}");
    }
}
