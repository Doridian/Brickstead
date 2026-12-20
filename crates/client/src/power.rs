//! Which lamps are lit (§5.2): the networks among the sections the client
//! has, and when each can keep its lamps lit over the day.
//!
//! Unlit lamps are drawn and lit as `colour::LAMP_OFF`: the snapshot a
//! mesh job gets has them recoloured, so meshing and lighting needn't
//! know about power at all.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::I64Vec3;
use superbrick_common::colour;
use superbrick_common::lattice::SectionPos;
use superbrick_common::power::{self, Net, Part, Role, Roles, SLOTS};
use superbrick_common::section::{Section, SectionBrick};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;

/// What a section was when its parts were found: its address, version
/// and brick count.
type Seen = (usize, u64, usize);

pub struct Power {
    roles: Roles,
    /// Each section's parts, and what it was when they were found.
    parts: HashMap<SectionPos, (Seen, Vec<Part>)>,
    /// Sections with lamps in them.
    lamps: HashSet<SectionPos>,
    /// Each lamp's network, and each network's day.
    lamp_net: HashMap<I64Vec3, usize>,
    schedules: Vec<[bool; SLOTS]>,
    /// Lamps lit now.
    lit: HashSet<I64Vec3>,
    slot: Option<usize>,
    /// The sun in each slot of the day.
    suns: [f32; SLOTS],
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
            schedules: Vec::new(),
            lit: HashSet::new(),
            slot: None,
            suns: std::array::from_fn(|k| sun(k as f64 / SLOTS as f64)),
        }
    }

    /// Catch up with the world at time of day `day`. Returns the lamps
    /// that went on or off.
    pub fn update(&mut self, reg: &ShapeRegistry, world: &World, day: f64) -> Vec<I64Vec3> {
        let mut changed = false;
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
                if parts.iter().any(|p| p.role == Role::Lamp) {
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
            let all: Vec<Part> = self
                .parts
                .values()
                .flat_map(|(_, p)| p.iter().copied())
                .collect();
            let (of, nets) = power::networks(&all);
            let suns = self.suns;
            self.schedules = nets
                .iter()
                .map(|n: &Net| power::schedule(n, |d| suns[power::slot(d)]))
                .collect();
            self.lamp_net = all
                .iter()
                .zip(&of)
                .filter(|(p, _)| p.role == Role::Lamp)
                .map(|(p, &n)| (p.pos, n))
                .collect();
        }
        let slot = power::slot(day);
        if !changed && self.slot == Some(slot) {
            return Vec::new();
        }
        self.slot = Some(slot);
        let lit: HashSet<I64Vec3> = self
            .lamp_net
            .iter()
            .filter(|&(_, &n)| self.schedules[n][slot])
            .map(|(&p, _)| p)
            .collect();
        let toggled = lit.symmetric_difference(&self.lit).copied().collect();
        self.lit = lit;
        toggled
    }

    /// Section `pos` as a mesh job should see it: with its unlit lamps
    /// recoloured, if it has any.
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
        let unlit: Vec<_> = section
            .iter()
            .filter(|(_, b)| {
                b.kind.colour == colour::LAMP
                    && !self.lit.contains(&(origin + b.pos.get().as_i64vec3()))
            })
            .collect();
        if unlit.is_empty() {
            return section.clone();
        }
        let mut copy = (**section).clone();
        for (slot, b) in unlit {
            copy.remove(reg, slot);
            let mut kind = b.kind;
            kind.colour = colour::LAMP_OFF;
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
        let update = |power: &mut Power, world: &World, day: f64| power.update(&reg, world, day);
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
        let lit = power.update(&reg, &world, 0.0).len();
        eprintln!("first: {:?} ({lit} lamps lit, {} sections)", t.elapsed(), world.sections().count());
        let t = web_time::Instant::now();
        power.update(&reg, &world, 0.0);
        eprintln!("idle: {:?}", t.elapsed());
        // One section changed: everything rebuilt.
        let pos = world.sections().next().unwrap().0;
        let s = world.remove_section(pos).unwrap();
        world.insert_section(pos, (*s).clone());
        let t = web_time::Instant::now();
        power.update(&reg, &world, 0.0);
        eprintln!("rebuild: {:?}", t.elapsed());
    }
}
