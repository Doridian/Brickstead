//! Which lamps are lit (§5.2): the networks among the sections the client
//! has, and when each can keep its lamps lit over the day.
//!
//! Networks reach past the sections the client has. Where a network with
//! a lamp the client has comes near the edge of a section it doesn't,
//! that section is asked for: only its parts are kept (found by a job,
//! from the server's copy if it was changed, else from what the generator
//! builds there), and the server sends it again whenever it changes. The
//! network grows that way until nothing of it is near a section not yet
//! asked for.
//!
//! Unlit lamps are drawn and lit as `colour::LAMP_OFF`: the snapshot a
//! mesh job gets has them recoloured, so meshing and lighting needn't
//! know about power at all.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::I64Vec3;
use superbrick_common::colour;
use superbrick_common::lattice::SectionPos;
use superbrick_common::power::{self, Circuit, Net, Part, Role, Roles, SLOTS};
use superbrick_common::section::{Section, SectionBrick};
use superbrick_common::shape::{ShapeId, ShapeRegistry};
use superbrick_common::world::World;

/// Most sections kept for their parts alone.
const FAR_MAX: usize = 50_000;
/// Seconds a gate takes to answer its inputs.
pub const GATE_DELAY: f64 = 0.1;

/// What changed in an update: lamps that went on or off (their light
/// changes), and light pipes that did (only how they're drawn does).
#[derive(Debug, Default, PartialEq)]
pub struct Toggled {
    pub lamps: Vec<I64Vec3>,
    pub fibers: Vec<I64Vec3>,
}

/// What a section was when its parts were found: its address, version
/// and brick count.
type Seen = (usize, u64, usize);

pub struct Power {
    roles: Roles,
    /// Each section's parts, and what it was when they were found.
    parts: HashMap<SectionPos, (Seen, Vec<Part>)>,
    /// Sections with lamps or light pipes in them, which are drawn as
    /// they're lit.
    lamps: HashSet<SectionPos>,
    /// Each lamp's network and the signal networks switching it (none:
    /// always on, given power), and each network's day.
    lamp_net: HashMap<I64Vec3, (usize, Vec<usize>)>,
    /// The logic, each element's power network, each light pipe's signal
    /// network, and the signals now.
    circuit: Circuit,
    element_net: Vec<usize>,
    fiber_net: HashMap<I64Vec3, usize>,
    signals: Vec<bool>,
    /// When the signals last took a step (seconds).
    stepped: Option<f64>,
    /// Light pipes lit now.
    lit_fibers: HashSet<I64Vec3>,
    schedules: Vec<[bool; SLOTS]>,
    /// Lamps lit now.
    lit: HashSet<I64Vec3>,
    slot: Option<usize>,
    /// The sun in each slot of the day.
    suns: [f32; SLOTS],
    /// Sections the client doesn't have, kept for their parts: `None`
    /// while asked for.
    far: HashMap<SectionPos, Option<Vec<Part>>>,
    /// Sections to ask for.
    wanted: Vec<SectionPos>,
    /// Far parts came in since networks were last found.
    dirty: bool,
    /// The furthest any piece reaches from its position, in units.
    reach: i64,
}

/// How strongly the sun shines on a panel at a time of day, 0 to 1: its
/// strength times how high it stands.
pub fn sun(day: f64) -> f32 {
    let sky = crate::sky::at(day);
    sky.sun.length() * sky.dir.y.max(0.0)
}

impl Power {
    pub fn new(reg: &ShapeRegistry) -> Self {
        Self {
            roles: Roles::new(reg),
            parts: HashMap::new(),
            lamps: HashSet::new(),
            lamp_net: HashMap::new(),
            circuit: Circuit::default(),
            element_net: Vec::new(),
            fiber_net: HashMap::new(),
            signals: Vec::new(),
            stepped: None,
            lit_fibers: HashSet::new(),
            schedules: Vec::new(),
            lit: HashSet::new(),
            slot: None,
            suns: std::array::from_fn(|k| sun(k as f64 / SLOTS as f64)),
            far: HashMap::new(),
            wanted: Vec::new(),
            dirty: false,
            reach: (0..reg.len())
                .filter_map(|i| reg.get(ShapeId(i as u16)))
                .map(|s| s.bounds.size().max_element() as i64)
                .max()
                .unwrap_or(0),
        }
    }

    /// The parts of a section the client doesn't have, as asked for.
    pub fn far_parts(&mut self, pos: SectionPos, parts: Vec<Part>, known: &HashSet<SectionPos>) {
        if !known.contains(&pos) {
            self.far.insert(pos, Some(parts));
            self.dirty = true;
        }
    }

    /// Sections to ask the server for (`ClientMsg::WatchParts`).
    pub fn take_wanted(&mut self) -> Vec<SectionPos> {
        std::mem::take(&mut self.wanted)
    }

    /// Catch up with the world (whose sections, empty or not, are
    /// `known`; those `coming` are on their way) at time of day `day` and
    /// `secs` seconds on a steady clock. Returns what went on or off.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        reg: &ShapeRegistry,
        world: &World,
        known: &HashSet<SectionPos>,
        coming: &dyn Fn(SectionPos) -> bool,
        day: f64,
        secs: f64,
    ) -> Toggled {
        let mut changed = std::mem::take(&mut self.dirty);
        // Sections the client now has count from what it has.
        self.far.retain(|pos, parts| {
            let keep = !known.contains(pos);
            changed |= !keep && parts.as_ref().is_some_and(|p| !p.is_empty());
            keep
        });
        {
            let mut seen = HashSet::new();
            for (pos, section) in world.sections() {
                seen.insert(pos);
                let key = (
                    section as *const Section as usize,
                    section.version(),
                    section.len(),
                );
                if self.parts.get(&pos).is_some_and(|(k, _)| *k == key) {
                    continue;
                }
                let origin = pos.origin();
                let parts = power::parts(reg, &self.roles, origin, section.iter().map(|(_, b)| b));
                let had = self.parts.get(&pos).is_some_and(|(_, p)| !p.is_empty());
                changed |= had || !parts.is_empty();
                if parts
                    .iter()
                    .any(|p| matches!(p.role, Role::Lamp | Role::Fiber))
                {
                    self.lamps.insert(pos);
                } else {
                    self.lamps.remove(&pos);
                }
                self.parts.insert(pos, (key, parts));
            }
            let before = self.parts.len();
            self.parts.retain(|pos, (_, parts)| {
                let keep = seen.contains(pos);
                changed |= !keep && !parts.is_empty();
                keep
            });
            if self.parts.len() != before {
                self.lamps.retain(|pos| seen.contains(pos));
            }
        }
        if changed {
            let near = self.parts.values().map(|(_, p)| (p, true));
            let far = self.far.values().flatten().map(|p| (p, false));
            let (all, had): (Vec<Part>, Vec<bool>) = near
                .chain(far)
                .flat_map(|(p, had)| p.iter().map(move |&q| (q, had)))
                .unzip();
            let (of, nets) = power::networks(&all);
            let circuit = power::circuit(&all);
            // Grow the networks with a lamp or logic the client has, and
            // the signal networks with a light pipe it has.
            let mut rooted = vec![false; nets.len()];
            let mut rooted_signal = vec![false; circuit.signals];
            for (i, p) in all.iter().enumerate() {
                rooted[of[i]] |= had[i] && (p.role == Role::Lamp || p.role.is_logic());
                if let Some(n) = circuit.fiber[i] {
                    rooted_signal[n] |= had[i];
                }
            }
            self.want_around(
                all.iter()
                    .enumerate()
                    .filter(|&(i, p)| match circuit.fiber[i] {
                        Some(n) => rooted_signal[n],
                        None => p.role.is_power() && rooted[of[i]],
                    })
                    .map(|(_, p)| p),
                &|s| known.contains(&s) || coming(s),
            );
            // Signals carry over to the networks their pipes are in now.
            let mut signals = vec![false; circuit.signals];
            let mut fiber_net = HashMap::new();
            for (i, p) in all.iter().enumerate() {
                if let Some(n) = circuit.fiber[i] {
                    let was = self
                        .fiber_net
                        .get(&p.pos)
                        .and_then(|&m| self.signals.get(m));
                    signals[n] |= was.copied().unwrap_or(false);
                    fiber_net.insert(p.pos, n);
                }
            }
            let switched: HashMap<usize, Vec<usize>> = circuit.lamps.iter().cloned().collect();
            self.element_net = circuit.elements.iter().map(|e| of[e.part]).collect();
            self.signals = signals;
            self.fiber_net = fiber_net;
            self.circuit = circuit;
            let suns = self.suns;
            self.schedules = nets
                .iter()
                .map(|n: &Net| power::schedule(n, |d| suns[power::slot(d)]))
                .collect();
            self.lamp_net = all
                .iter()
                .enumerate()
                .zip(&of)
                .filter(|((_, p), _)| p.role == Role::Lamp)
                .map(|((i, p), &n)| (p.pos, (n, switched.get(&i).cloned().unwrap_or_default())))
                .collect();
        }
        let slot = power::slot(day);
        // The logic, a gate delay at a time (but not too many at once).
        let mut stepped = false;
        let last = *self.stepped.get_or_insert(secs);
        let steps = ((secs - last) / GATE_DELAY).floor().clamp(0.0, 20.0) as usize;
        if steps > 0 {
            self.stepped = Some(if steps == 20 {
                secs
            } else {
                last + steps as f64 * GATE_DELAY
            });
            let powered: Vec<bool> = self
                .element_net
                .iter()
                .map(|&n| self.schedules.get(n).is_some_and(|s| s[slot]))
                .collect();
            let daylight = self.suns[slot] > 0.02;
            for _ in 0..steps {
                let next = self.circuit.step(&self.signals, &powered, daylight);
                if next == self.signals {
                    break;
                }
                self.signals = next;
                stepped = true;
            }
        }
        if !changed && !stepped && self.slot == Some(slot) {
            return Toggled::default();
        }
        self.slot = Some(slot);
        let signals = &self.signals;
        let on = |nets: &[usize]| nets.is_empty() || nets.iter().any(|&n| signals[n]);
        let lit: HashSet<I64Vec3> = self
            .lamp_net
            .iter()
            .filter(|&(_, (n, by))| self.schedules[*n][slot] && on(by))
            .map(|(&p, _)| p)
            .collect();
        let lit_fibers: HashSet<I64Vec3> = self
            .fiber_net
            .iter()
            .filter(|&(_, &n)| signals[n])
            .map(|(&p, _)| p)
            .collect();
        let toggled = Toggled {
            lamps: lit.symmetric_difference(&self.lit).copied().collect(),
            fibers: lit_fibers
                .symmetric_difference(&self.lit_fibers)
                .copied()
                .collect(),
        };
        self.lit = lit;
        self.lit_fibers = lit_fibers;
        toggled
    }

    /// Ask for every section not known or asked for that a piece touching
    /// one of `parts` could be in.
    fn want_around<'a>(
        &mut self,
        parts: impl Iterator<Item = &'a Part>,
        known: &dyn Fn(SectionPos) -> bool,
    ) {
        let cell = I64Vec3::new(10, 4, 10);
        let size = I64Vec3::splat(superbrick_common::lattice::SECTION_SIZE as i64);
        let mut seen: HashSet<SectionPos> = HashSet::new();
        for p in parts {
            let lo = (p.lo * cell - cell - self.reach).div_euclid(size);
            let hi = (p.hi * cell + cell + self.reach - 1).div_euclid(size);
            if lo == hi {
                continue;
            }
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        let s = SectionPos(glam::IVec3::new(x as i32, y as i32, z as i32));
                        if seen.insert(s)
                            && !known(s)
                            && !self.far.contains_key(&s)
                            && self.far.len() < FAR_MAX
                        {
                            self.far.insert(s, None);
                            self.wanted.push(s);
                        }
                    }
                }
            }
        }
    }

    /// Section `pos` as a mesh job should see it: with its unlit lamps
    /// recoloured, and its light pipes lit or dark, if it has any.
    pub fn as_drawn(
        &self,
        reg: &ShapeRegistry,
        pos: SectionPos,
        section: &Arc<Section>,
    ) -> Arc<Section> {
        if !self.lamps.contains(&pos) {
            return section.clone();
        }
        let origin = pos.origin();
        let recolour: Vec<_> = section
            .iter()
            .filter_map(|(slot, b)| {
                let at = origin + b.pos.get().as_i64vec3();
                let c = match self.roles.of(&b) {
                    Some(Role::Fiber) if self.lit_fibers.contains(&at) => colour::FIBER_ON,
                    Some(Role::Fiber) => colour::FIBER_OFF,
                    Some(Role::Lamp) if !self.lit.contains(&at) => colour::LAMP_OFF,
                    _ => return None,
                };
                Some((slot, b, c))
            })
            .collect();
        if recolour.is_empty() {
            return section.clone();
        }
        let mut copy = (**section).clone();
        for (slot, b, c) in recolour {
            copy.remove(reg, slot);
            let mut kind = b.kind;
            kind.colour = c;
            copy.insert(reg, SectionBrick { kind, ..b });
        }
        Arc::new(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::power::{BATTERY, LAMP, PANEL};
    use superbrick_common::section::BrickFlags;
    use superbrick_common::shape::{BrickKind, Colour};
    use superbrick_common::world::Brick;

    fn place(world: &mut World, reg: &ShapeRegistry, name: &str, pos: [i64; 3], c: Colour) {
        world
            .place(
                reg,
                Brick {
                    kind: BrickKind {
                        shape: reg.by_name(name).unwrap(),
                        colour: c,
                    },
                    pos: I64Vec3::from_array(pos),
                    orient: Orientation::yaw(0),
                    flags: BrickFlags::default(),
                },
            )
            .unwrap();
    }

    fn colours(reg: &ShapeRegistry, power: &Power, world: &World) -> Vec<Colour> {
        let pos = SectionPos::containing(I64Vec3::ZERO);
        let drawn = power.as_drawn(reg, pos, world.section_arc(pos).unwrap());
        drawn.iter().map(|(_, b)| b.kind.colour).collect()
    }

    /// A lamp on its own is drawn unlit; give it a battery and a panel and
    /// it lights (and is listed as having changed). A second lamp on the
    /// same panel and battery is too much for it before dawn.
    #[test]
    fn lamps_light_once_powered() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(
            &mut world,
            &reg,
            "round_brick_1x1",
            [100, 12, 100],
            colour::LAMP,
        );
        let mut power = Power::new(&reg);
        let known: HashSet<SectionPos> = [SectionPos::containing(I64Vec3::ZERO)].into();
        let update = |power: &mut Power, world: &World, day: f64| {
            power
                .update(&reg, world, &known, &|_| false, day, 0.0)
                .lamps
        };
        assert!(update(&mut power, &world, 0.5).is_empty());
        assert!(colours(&reg, &power, &world).contains(&colour::LAMP_OFF));
        place(
            &mut world,
            &reg,
            "battery_1x1",
            [100, 0, 100],
            colour::BLACK,
        );
        place(
            &mut world,
            &reg,
            "solar_panel_2x2",
            [100, 24, 100],
            colour::DARK_BLUE,
        );
        assert_eq!(
            update(&mut power, &world, 0.5),
            vec![I64Vec3::new(100, 12, 100)]
        );
        assert!(!colours(&reg, &power, &world).contains(&colour::LAMP_OFF));
        assert!(update(&mut power, &world, 0.0).is_empty(), "lit all night");
        // A second lamp beside the first: dark before dawn.
        place(
            &mut world,
            &reg,
            "round_brick_1x1",
            [110, 12, 100],
            colour::LAMP,
        );
        update(&mut power, &world, 0.5);
        assert!(!colours(&reg, &power, &world).contains(&colour::LAMP_OFF));
        assert_eq!(update(&mut power, &world, 0.24).len(), 2);
        assert!(colours(&reg, &power, &world).contains(&colour::LAMP_OFF));
    }

    /// The real sky's sun keeps a solar street light (one panel, one
    /// small battery, one lamp) lit all day and night, and two lamps on
    /// it go dark late at night.
    #[test]
    fn solar_street_lights_last_the_night() {
        let light = Net {
            panels: PANEL,
            capacity: BATTERY,
            load: LAMP,
        };
        let s = power::schedule(&light, sun);
        assert!(s.iter().all(|&on| on), "{s:?}");
        let two = Net {
            load: 2.0 * LAMP,
            ..light
        };
        let s = power::schedule(&two, sun);
        assert!(s.iter().any(|&on| !on), "{s:?}");
    }

    /// A lamp at the edge of the sections the client has asks for the
    /// next one, and lights once that section's parts (a battery and a
    /// panel, carried there by copper) come in.
    #[test]
    fn networks_reach_past_what_the_client_has() {
        let reg = ShapeRegistry::builtin();
        let here = SectionPos::containing(I64Vec3::ZERO);
        let next = SectionPos(here.0 + glam::IVec3::X);
        let mut world = World::new();
        place(
            &mut world,
            &reg,
            "round_brick_1x1",
            [630, 12, 100],
            colour::LAMP,
        );
        let known: HashSet<SectionPos> = [here].into();
        let mut power = Power::new(&reg);
        assert!(
            power
                .update(&reg, &world, &known, &|_| false, 0.0, 0.0)
                .lamps
                .is_empty()
        );
        let wanted = power.take_wanted();
        assert!(wanted.contains(&next), "{wanted:?}");
        assert!(power.take_wanted().is_empty(), "asked for once");
        // What's there: copper beside the lamp, a battery and a panel on it.
        let mut there = World::new();
        place(
            &mut there,
            &reg,
            "plate_1x4",
            [640, 12, 100],
            colour::COPPER,
        );
        place(
            &mut there,
            &reg,
            "battery_1x1",
            [640, 16, 100],
            colour::BLACK,
        );
        place(
            &mut there,
            &reg,
            "solar_panel_2x2",
            [640, 28, 100],
            colour::DARK_BLUE,
        );
        let roles = Roles::new(&reg);
        let parts = power::parts(
            &reg,
            &roles,
            next.origin(),
            there.section(next).unwrap().iter().map(|(_, b)| b),
        );
        assert_eq!(parts.len(), 3);
        power.far_parts(next, parts, &known);
        let toggled = power
            .update(&reg, &world, &known, &|_| false, 0.0, 0.0)
            .lamps;
        assert_eq!(toggled, vec![I64Vec3::new(630, 12, 100)]);
        // Changed there (the panel taken away): dark again.
        let parts = power::parts(
            &reg,
            &roles,
            next.origin(),
            there
                .section(next)
                .unwrap()
                .iter()
                .map(|(_, b)| b)
                .filter(|b| b.kind.colour != colour::DARK_BLUE),
        );
        power.far_parts(next, parts, &known);
        assert_eq!(
            power
                .update(&reg, &world, &known, &|_| false, 0.0, 0.0)
                .lamps
                .len(),
            1
        );
    }

    /// A switch on a powered copper plate lights the light pipe beside it
    /// a gate delay later, and the pipe is drawn lit; a switch that's off,
    /// or has no power, leaves it dark.
    #[test]
    fn a_switch_lights_a_light_pipe() {
        let reg = ShapeRegistry::builtin();
        let build = |switch: &str, panel: bool| {
            let mut world = World::new();
            place(&mut world, &reg, "plate_4x4", [0, 0, 0], colour::COPPER);
            if panel {
                place(&mut world, &reg, "battery_1x1", [0, 4, 0], colour::BLACK);
                place(
                    &mut world,
                    &reg,
                    "solar_panel_2x2",
                    [0, 16, 0],
                    colour::DARK_BLUE,
                );
            }
            place(&mut world, &reg, "switch_off", [20, 4, 0], colour::RED);
            if switch == "switch_on" {
                let mut w = World::new();
                std::mem::swap(&mut w, &mut world);
                for (_, b) in w
                    .section(SectionPos::containing(I64Vec3::ZERO))
                    .unwrap()
                    .iter()
                {
                    let mut kind = b.kind;
                    if reg.get(kind.shape).unwrap().name == "switch_off" {
                        kind.shape = reg.by_name("switch_on").unwrap();
                    }
                    world
                        .place(
                            &reg,
                            Brick {
                                kind,
                                pos: b.pos.get().as_i64vec3(),
                                orient: b.orient,
                                flags: b.flags,
                            },
                        )
                        .unwrap();
                }
            }
            place(
                &mut world,
                &reg,
                "light_pipe_1x4",
                [30, 4, 0],
                colour::WHITE,
            );
            world
        };
        let known: HashSet<SectionPos> = [SectionPos::containing(I64Vec3::ZERO)].into();
        let run = |world: &World| {
            let mut power = Power::new(&reg);
            let mut fibers = Vec::new();
            for k in 0..5 {
                let t = power.update(&reg, world, &known, &|_| false, 0.5, k as f64 * GATE_DELAY);
                fibers.extend(t.fibers);
            }
            (fibers, colours(&reg, &power, world))
        };
        let (on, drawn) = run(&build("switch_on", true));
        assert_eq!(on, vec![I64Vec3::new(30, 4, 0)]);
        assert!(drawn.contains(&colour::FIBER_ON));
        let (off, drawn) = run(&build("switch_off", true));
        assert!(off.is_empty());
        assert!(drawn.contains(&colour::FIBER_OFF));
        // With no panel or battery, nothing has power.
        let (dark, _) = run(&build("switch_on", false));
        assert!(dark.is_empty());
    }

    /// How long keeping up costs with the spawn city's sections loaded.
    #[test]
    #[ignore]
    fn power_cost() {
        use superbrick_common::worldgen::WorldGen;
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(0x5eed, &reg);
        let mut world = World::new();
        for z in -4..=4 {
            for x in -4..=4 {
                let (lo, hi) = wg.column_bounds(x, z);
                for y in lo..=hi {
                    let pos = SectionPos(glam::IVec3::new(x, y, z));
                    let s = wg.generate(&reg, pos);
                    if !s.is_empty() {
                        world.insert_section(pos, s);
                    }
                }
            }
        }
        let mut power = Power::new(&reg);
        let t = web_time::Instant::now();
        let known: HashSet<SectionPos> = world.sections().map(|(p, _)| p).collect();
        let lit = power
            .update(&reg, &world, &known, &|_| false, 0.0, 0.0)
            .lamps
            .len();
        eprintln!(
            "first: {:?} ({lit} lamps lit, {} sections)",
            t.elapsed(),
            world.sections().count()
        );
        let t = web_time::Instant::now();
        power.update(&reg, &world, &known, &|_| false, 0.0, 0.0);
        eprintln!("idle: {:?}", t.elapsed());
        // One section changed: everything rebuilt.
        let pos = world.sections().next().unwrap().0;
        let s = world.remove_section(pos).unwrap();
        world.insert_section(pos, (*s).clone());
        let t = web_time::Instant::now();
        power.update(&reg, &world, &known, &|_| false, 0.0, 0.0);
        eprintln!("rebuild: {:?}", t.elapsed());
    }
}
