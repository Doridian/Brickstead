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

use std::collections::{HashMap, HashSet, VecDeque};

use glam::{I64Vec3, IVec3};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};
use superbrick_common::power::{self, Circuit, Part, Role, Roles, SLOTS};
use superbrick_common::section::Section;
use superbrick_common::shape::{ShapeId, ShapeRegistry};

/// Sections looked at per tick.
pub const INDEX_PER_TICK: usize = 96;
/// Ticks per gate delay.
pub const GATE_TICKS: u64 = 3;
/// Most sections whose parts are kept.
const INDEX_MAX: usize = 200_000;

/// Lamps and light pipes that went on and off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub lamps: (Vec<I64Vec3>, Vec<I64Vec3>),
    pub pipes: (Vec<I64Vec3>, Vec<I64Vec3>),
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.lamps.0.is_empty()
            && self.lamps.1.is_empty()
            && self.pipes.0.is_empty()
            && self.pipes.1.is_empty()
    }
}

pub struct Grid {
    roles: Roles,
    suns: [f32; SLOTS],
    /// The furthest any piece reaches from its position, in units.
    reach: i64,
    /// Each looked-at section's parts (empty for none).
    parts: HashMap<SectionPos, Vec<Part>>,
    /// Sections to look at, and that set.
    queue: VecDeque<SectionPos>,
    queued: HashSet<SectionPos>,
    /// Parts changed since the networks were found.
    dirty: bool,
    circuit: Circuit,
    /// Each logic element's power network, and each network's day.
    element_net: Vec<usize>,
    schedules: Vec<[bool; SLOTS]>,
    /// Each lamp: its power network and the signal networks switching it.
    lamps: Vec<(I64Vec3, usize, Vec<usize>)>,
    /// Each light pipe and its signal network.
    pipes: Vec<(I64Vec3, usize)>,
    signals: Vec<bool>,
    /// Lit now.
    lit_lamps: HashSet<I64Vec3>,
    lit_pipes: HashSet<I64Vec3>,
    /// Pipes lit when last saved that haven't been looked at since: their
    /// signals are kept for when they are.
    remembered: HashSet<I64Vec3>,
    /// The slot last worked out for.
    slot: Option<usize>,
}

impl Grid {
    /// `lit_pipes`: the pipes lit when the world was last saved, whose
    /// signals carry on.
    pub fn new(reg: &ShapeRegistry, lit_pipes: HashSet<I64Vec3>) -> Self {
        Self {
            roles: Roles::new(reg),
            suns: power::suns(),
            reach: (0..reg.len())
                .filter_map(|i| reg.get(ShapeId(i as u16)))
                .map(|s| s.bounds.size().max_element() as i64)
                .max()
                .unwrap_or(0),
            parts: HashMap::new(),
            queue: VecDeque::new(),
            queued: HashSet::new(),
            dirty: false,
            circuit: Circuit::default(),
            element_net: Vec::new(),
            schedules: Vec::new(),
            lamps: Vec::new(),
            pipes: Vec::new(),
            signals: Vec::new(),
            lit_lamps: HashSet::new(),
            lit_pipes: HashSet::new(),
            remembered: lit_pipes,
            slot: None,
        }
    }

    pub fn lit_lamps(&self) -> &HashSet<I64Vec3> {
        &self.lit_lamps
    }

    pub fn lit_pipes(&self) -> &HashSet<I64Vec3> {
        &self.lit_pipes
    }

    /// The pipes to save as lit: those lit now and those remembered.
    pub fn saved_pipes(&self) -> Vec<I64Vec3> {
        self.lit_pipes.union(&self.remembered).copied().collect()
    }

    /// Whether section `pos` has been looked at.
    pub fn has(&self, pos: SectionPos) -> bool {
        self.parts.contains_key(&pos)
    }

    /// Look at `pos` when there's time, if it hasn't been.
    pub fn want(&mut self, pos: SectionPos) {
        if !self.parts.contains_key(&pos) && self.parts.len() < INDEX_MAX && self.queued.insert(pos)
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
            if !self.parts.contains_key(&p) {
                out.push(p);
            }
        }
        out
    }

    /// Section `pos` is now `section` (None: empty).
    pub fn set(&mut self, reg: &ShapeRegistry, pos: SectionPos, section: Option<&Section>) {
        let parts = section.map_or_else(Vec::new, |s| {
            power::parts(reg, &self.roles, pos.origin(), s.iter().map(|(_, b)| b))
        });
        let old = self.parts.insert(pos, parts);
        let now = &self.parts[&pos];
        if old.as_ref() != Some(now)
            && !(old.as_ref().is_none_or(|o| o.is_empty()) && now.is_empty())
        {
            self.dirty = true;
        }
    }

    /// Find the networks again if anything changed, and ask for the
    /// sections they reach towards.
    fn rebuild(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let all: Vec<Part> = self.parts.values().flatten().copied().collect();
        let (of, nets) = power::networks(&all);
        let circuit = power::circuit(&all);
        let mut rooted = vec![false; nets.len()];
        for (i, p) in all.iter().enumerate() {
            rooted[of[i]] |= p.role == Role::Lamp || p.role.is_logic();
        }
        let mut reached = HashSet::new();
        let cell = I64Vec3::new(10, 4, 10);
        let size = I64Vec3::splat(SECTION_SIZE as i64);
        for (i, p) in all.iter().enumerate() {
            if circuit.fiber[i].is_none() && !(p.role.is_power() && rooted[of[i]]) {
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
                        reached.insert(SectionPos(IVec3::new(x as i32, y as i32, z as i32)));
                    }
                }
            }
        }
        for s in reached {
            self.want(s);
        }
        let suns = self.suns;
        self.schedules = nets
            .iter()
            .map(|n| power::schedule(n, |d| suns[power::slot(d)]))
            .collect();
        // Signals carry over to the networks their pipes are in now.
        let mut signals = vec![false; circuit.signals];
        let mut pipes = Vec::new();
        for (i, p) in all.iter().enumerate() {
            if let Some(n) = circuit.fiber[i] {
                signals[n] |= self.lit_pipes.contains(&p.pos) || self.remembered.remove(&p.pos);
                pipes.push((p.pos, n));
            }
        }
        let switched: HashMap<usize, Vec<usize>> = circuit.lamps.iter().cloned().collect();
        self.lamps = all
            .iter()
            .enumerate()
            .filter(|(_, p)| p.role == Role::Lamp)
            .map(|(i, p)| (p.pos, of[i], switched.get(&i).cloned().unwrap_or_default()))
            .collect();
        self.element_net = circuit.elements.iter().map(|e| of[e.part]).collect();
        self.circuit = circuit;
        self.signals = signals;
        self.pipes = pipes;
        self.slot = None;
    }

    /// Move on to time of day `day`; `gate` when the logic takes a step.
    /// Returns what went on and off.
    pub fn update(&mut self, day: f64, gate: bool) -> Changes {
        self.rebuild();
        let slot = power::slot(day);
        let mut changed = self.slot != Some(slot);
        self.slot = Some(slot);
        if gate {
            let powered: Vec<bool> = self
                .element_net
                .iter()
                .map(|&n| self.schedules[n][slot])
                .collect();
            let next = self
                .circuit
                .step(&self.signals, &powered, self.suns[slot] > 0.02);
            if next != self.signals {
                self.signals = next;
                changed = true;
            }
        }
        if !changed {
            return Changes::default();
        }
        let signals = &self.signals;
        let on = |nets: &[usize]| nets.is_empty() || nets.iter().any(|&n| signals[n]);
        let lamps: HashSet<I64Vec3> = self
            .lamps
            .iter()
            .filter(|(_, n, by)| self.schedules[*n][slot] && on(by))
            .map(|&(p, _, _)| p)
            .collect();
        let pipes: HashSet<I64Vec3> = self
            .pipes
            .iter()
            .filter(|&&(_, n)| signals[n])
            .map(|&(p, _)| p)
            .collect();
        let diff = |new: &HashSet<I64Vec3>, old: &HashSet<I64Vec3>| {
            (
                new.difference(old).copied().collect::<Vec<_>>(),
                old.difference(new).copied().collect::<Vec<_>>(),
            )
        };
        let out = Changes {
            lamps: diff(&lamps, &self.lit_lamps),
            pipes: diff(&pipes, &self.lit_pipes),
        };
        self.lit_lamps = lamps;
        self.lit_pipes = pipes;
        out
    }
}
