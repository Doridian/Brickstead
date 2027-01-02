//! Which lamps and light pipes are lit (§5.2, §5.3), as the server says
//! (`ServerMsg::Lit`): it runs the power networks and the logic, so every
//! player sees the same. Unlit lamps are drawn and lit as
//! `colour::LAMP_OFF`, light pipes by their level (`colour::fiber`): the
//! snapshot a mesh job gets has them recoloured, so meshing and lighting
//! needn't know about power at all. Batteries are recoloured to say how
//! full they are (`colour::BATTERY_0` on), which their gauges show.

use std::sync::Arc;

use brickstead_common::cable::{CableKind, LocalCable};
use brickstead_common::circuit::Circuit;
use brickstead_common::colour;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::plumb::Says;
use brickstead_common::power::{Role, Roles};
use brickstead_common::quick::{Map, Set};
use brickstead_common::section::{Section, SectionBrick};
use brickstead_common::shape::{Colour, PartLook, ShapeId, ShapeRegistry};
use brickstead_worldgen::realms::rooms;
use glam::I64Vec3;

/// What a section was when it was last looked at: its address, version
/// and brick count.
type Seen = (usize, u64, usize);

/// How a section looked when it was last drawn.
enum Drawn {
    /// As it is: there are no lamps, light pipes or the like in it.
    Plain,
    As(Arc<Section>),
    /// The server's said otherwise since of one of them.
    Outdated,
}

/// Lamps and light pipes that went on or off.
#[derive(Debug, Default, PartialEq)]
pub struct Toggled {
    pub lamps: Vec<I64Vec3>,
    pub pipes: Vec<I64Vec3>,
}

pub struct Power {
    roles: Roles,
    lamps: Set<I64Vec3>,
    /// Pipes carrying a signal, at what level (percent).
    pipes: Map<I64Vec3, i8>,
    /// Batteries, and how many of their gauge's segments are lit.
    levels: Map<I64Vec3, u8>,
    /// Logic parts not at rest, and how they look (`PartLook`).
    looks: Map<I64Vec3, u32>,
    /// Of those, the pumps that are pumping.
    pumping: Set<I64Vec3>,
    /// By shape: whether it's drawn as the server says it is.
    told: Vec<bool>,
    /// Each section as last drawn: what it was then, and how it looked. It's
    /// asked for again for each of its neighbours.
    drawn: Map<SectionPos, (Seen, Drawn)>,
    /// The backrooms' circuits that are dead, which go by the seed.
    dead: Set<Circuit>,
    /// Doors that are being opened or shut.
    swinging: Set<I64Vec3>,
    seed: u64,
}

impl Power {
    pub fn new(reg: &ShapeRegistry, seed: u64) -> Self {
        let roles = Roles::new(reg);
        let told = (0..reg.len() as u16)
            .map(ShapeId)
            .map(|id| {
                let looks = reg.get(id).and_then(|s| s.paint.as_ref());
                roles.is_shown(id) || looks.is_some_and(|p| !p.looks.is_empty())
            })
            .collect();
        Self {
            told,
            roles,
            lamps: Set::default(),
            pipes: Map::default(),
            levels: Map::default(),
            looks: Map::default(),
            pumping: Set::default(),
            drawn: Map::default(),
            dead: Set::default(),
            swinging: Set::default(),
            seed,
        }
    }

    /// How many things the server's said of how they are, and how many
    /// circuits are dead.
    pub fn len(&self) -> usize {
        self.lamps.len() + self.pipes.len() + self.levels.len() + self.looks.len()
    }

    pub fn dead(&self) -> usize {
        self.dead.len()
    }

    /// Circuit `c` is back `on`, or dead. Returns whether it wasn't.
    pub fn switch(&mut self, c: Circuit, on: bool) -> bool {
        let changed = if on {
            self.dead.remove(&c)
        } else {
            self.dead.insert(c)
        };
        if changed {
            for pos in c.sections() {
                self.drawn.remove(&pos);
            }
        }
        changed
    }

    /// The door at `p` starts to swing, or has.
    pub fn swing(&mut self, p: I64Vec3, starts: bool) {
        if starts {
            self.swinging.insert(p);
        } else {
            self.swinging.remove(&p);
        }
        self.drawn.remove(&SectionPos::containing(p));
    }

    /// Whether what's at `p` is on a circuit that's dead.
    pub fn is_cut_off(&self, p: I64Vec3) -> bool {
        self.may_be_cut_off(SectionPos::containing(p))
            && rooms::circuit(self.seed, p).is_some_and(|c| self.dead.contains(&c))
    }

    fn may_be_cut_off(&self, pos: SectionPos) -> bool {
        self.dead.iter().any(|c| c.may_reach(pos))
    }

    /// Take the server's word on what's lit. Returns what changed.
    pub fn lit(
        &mut self,
        reset: bool,
        lamps: (Vec<[i64; 3]>, Vec<[i64; 3]>),
        pipes: Vec<([i64; 3], i8)>,
    ) -> Toggled {
        let (on, off) = lamps;
        let mut toggled: Set<I64Vec3> = Set::default();
        let mut toggle = |p: I64Vec3| {
            // (There and back is no change.)
            if !toggled.remove(&p) {
                toggled.insert(p);
            }
        };
        if reset {
            self.lamps.drain().for_each(&mut toggle);
        }
        for p in on.into_iter().map(I64Vec3::from_array) {
            if self.lamps.insert(p) {
                toggle(p);
            }
        }
        for p in off.into_iter().map(I64Vec3::from_array) {
            if self.lamps.remove(&p) {
                toggle(p);
            }
        }
        let mut changed: Vec<I64Vec3> = Vec::new();
        if reset {
            changed.extend(self.pipes.keys());
            self.pipes.clear();
        }
        for (p, l) in pipes {
            let p = I64Vec3::from_array(p);
            let was = if l == 0 {
                self.pipes.remove(&p)
            } else {
                self.pipes.insert(p, l)
            };
            if was != Some(l) {
                changed.push(p);
            }
        }
        changed.sort_unstable_by_key(|p| p.to_array());
        changed.dedup();
        let toggled = Toggled {
            lamps: toggled.into_iter().collect(),
            pipes: changed,
        };
        self.outdate(&toggled.lamps);
        self.outdate(&toggled.pipes);
        toggled
    }

    /// What's at `changed` looks different.
    fn outdate(&mut self, changed: &[I64Vec3]) {
        for &p in changed {
            if let Some((_, drawn @ Drawn::As(_))) = self.drawn.get_mut(&SectionPos::containing(p))
            {
                *drawn = Drawn::Outdated;
            }
        }
    }

    /// The lit lamps within `space`, in order.
    pub fn lamps_in(&self, space: WorldBox) -> Vec<I64Vec3> {
        let within = |p: &&I64Vec3| p.cmpge(space.min).all() && p.cmplt(space.max).all();
        let mut all: Vec<_> = self.lamps.iter().filter(within).copied().collect();
        all.sort_unstable_by_key(|p| p.to_array());
        all
    }

    /// Where pumps are pumping.
    pub fn pumping(&self) -> impl Iterator<Item = I64Vec3> {
        self.pumping.iter().copied()
    }

    /// How the part at `p` looks.
    pub fn look(&self, p: I64Vec3) -> PartLook {
        PartLook(self.looks.get(&p).copied().unwrap_or(0))
    }

    #[cfg(test)]
    pub fn roles(&self) -> &Roles {
        &self.roles
    }

    /// Take the server's word on how full batteries are. Returns those
    /// whose gauges changed.
    pub fn charged(&mut self, reset: bool, batteries: Vec<([i64; 3], u8)>) -> Vec<I64Vec3> {
        let mut changed: Vec<I64Vec3> = Vec::new();
        if reset {
            changed.extend(self.levels.keys());
            self.levels.clear();
        }
        for (p, l) in batteries {
            let p = I64Vec3::from_array(p);
            if self.levels.insert(p, l) != Some(l) {
                changed.push(p);
            }
        }
        self.outdate(&changed);
        changed
    }

    /// Take the server's word on how logic parts look. Returns those
    /// that changed.
    pub fn looked(&mut self, reset: bool, looks: Vec<([i64; 3], u32)>) -> Vec<I64Vec3> {
        let mut changed: Vec<I64Vec3> = Vec::new();
        if reset {
            changed.extend(self.looks.keys());
            self.looks.clear();
            self.pumping.clear();
        }
        for (p, l) in looks {
            let p = I64Vec3::from_array(p);
            let was = if l == 0 {
                self.looks.remove(&p)
            } else {
                self.looks.insert(p, l)
            };
            if was.unwrap_or(0) != l {
                if Says::of(PartLook(l)) == Says::Pumping {
                    self.pumping.insert(p);
                } else {
                    self.pumping.remove(&p);
                }
                changed.push(p);
            }
        }
        self.outdate(&changed);
        changed
    }

    /// All the server has said, to compare; of batteries, those `there`.
    #[cfg(test)]
    pub fn told(&self, there: impl Fn(I64Vec3) -> bool) -> std::collections::BTreeSet<String> {
        let lamps = self.lamps.iter().map(|p| format!("lamp {p}"));
        let pipes = self.pipes.iter().map(|p| format!("pipe {p:?}"));
        let levels = self.levels.iter().filter(|(p, _)| there(**p));
        let levels = levels.map(|p| format!("battery {p:?}"));
        let looks = self.looks.iter().map(|p| format!("looks {p:?}"));
        lamps.chain(pipes).chain(levels).chain(looks).collect()
    }

    /// Forget sections the client no longer has.
    pub fn forget(&mut self, gone: impl Fn(SectionPos) -> bool) {
        self.drawn.retain(|&p, _| !gone(p));
    }

    /// Section `pos` as a mesh job should see it: with its unlit lamps
    /// recoloured, and its light pipes lit or dark, if it has any.
    pub fn as_drawn(
        &mut self,
        pos: SectionPos,
        section: &Arc<Section>,
        reg: &ShapeRegistry,
    ) -> Arc<Section> {
        let seen = (
            Arc::as_ptr(section) as usize,
            section.version(),
            section.len(),
        );
        let known = self.drawn.get(&pos).filter(|(s, _)| *s == seen);
        match known {
            Some((_, Drawn::Plain)) => return section.clone(),
            Some((_, Drawn::As(drawn))) => return drawn.clone(),
            Some((_, Drawn::Outdated)) => {}
            None => {
                let cut_off = self.may_be_cut_off(pos);
                let swings = (self.swinging.iter()).any(|&p| SectionPos::containing(p) == pos);
                let has = swings
                    || section.kinds().any(|kind| {
                        let told = self.told.get(kind.shape.0 as usize);
                        kind.colour == colour::LAMP
                            || (cut_off && kind.colour == colour::TUBE)
                            || told.is_some_and(|&t| t)
                    })
                    || section.cables().iter().any(|c| c.kind == CableKind::Fiber);
                if !has {
                    self.drawn.insert(pos, (seen, Drawn::Plain));
                    return section.clone();
                }
            }
        }
        let (lamps, levels, looks) = (&self.lamps, &self.levels, &self.looks);
        let said = Said {
            roles: &self.roles,
            lamp: &|p| lamps.contains(&p),
            tube: &|p| !self.is_cut_off(p),
            swings: &|p| self.swinging.contains(&p),
            pipes: &self.pipes,
            level: &|p| levels.get(&p).copied(),
            look: &|p| looks.get(&p).copied(),
        };
        let drawn = said.recolour(reg, pos, section);
        self.drawn.insert(pos, (seen, Drawn::As(drawn.clone())));
        drawn
    }
}

/// Whether `b` is a logic part whose insides show what it's doing.
fn looks(reg: &ShapeRegistry, b: &SectionBrick) -> bool {
    reg.get(b.kind.shape)
        .and_then(|s| s.paint.as_ref())
        .is_some_and(|p| !p.looks.is_empty())
}

/// What the server said of the parts there are, for drawing them so.
pub struct Said<'a> {
    pub roles: &'a Roles,
    /// Whether the lamp at a brick position is lit.
    pub lamp: &'a dyn Fn(I64Vec3) -> bool,
    /// Whether a tube is: all are, but those of dead circuits.
    pub tube: &'a dyn Fn(I64Vec3) -> bool,
    /// Whether a door is being opened or shut.
    pub swings: &'a dyn Fn(I64Vec3) -> bool,
    /// The levels of lit pipes and fibres (a fibre by its first end).
    pub pipes: &'a Map<I64Vec3, i8>,
    /// How full a battery is.
    pub level: &'a dyn Fn(I64Vec3) -> Option<u8>,
    /// How a logic part looks (`PartLook`; at rest if it says nothing).
    pub look: &'a dyn Fn(I64Vec3) -> Option<u32>,
}

impl Said<'_> {
    /// Section `pos` recoloured for drawing.
    pub fn recolour(
        &self,
        reg: &ShapeRegistry,
        pos: SectionPos,
        section: &Arc<Section>,
    ) -> Arc<Section> {
        let origin = pos.origin();
        let recolour: Vec<_> = section
            .iter()
            .filter_map(|(slot, b)| {
                let at = origin + b.pos.get().as_i64vec3();
                if (self.swings)(at) {
                    return Some((slot, b, b.kind.colour, crate::mesh::SWINGING));
                }
                if looks(reg, &b) {
                    let l = (self.look)(at)?;
                    return Some((slot, b, colour::LOOKED, l));
                }
                if b.kind.colour == colour::TUBE {
                    let off = !(self.tube)(at);
                    return off.then_some((slot, b, colour::LAMP_OFF, b.state));
                }
                let c = match self.roles.of(&b) {
                    Some(Role::Fiber) => colour::fiber(self.pipes.get(&at).copied().unwrap_or(0)),
                    Some(Role::Lamp) if !(self.lamp)(at) => colour::LAMP_OFF,
                    Some(Role::Battery(_)) => {
                        Colour(colour::BATTERY_0.0 + (self.level)(at)? as u16)
                    }
                    _ => return None,
                };
                Some((slot, b, c, b.state))
            })
            .collect();
        let fibres: Vec<_> = section
            .cables()
            .iter()
            .filter(|c| c.kind == CableKind::Fiber)
            .map(|c| {
                let colour = colour::fiber(
                    self.pipes
                        .get(&(origin + c.a.as_i64vec3()))
                        .copied()
                        .unwrap_or(0),
                );
                (*c, LocalCable { colour, ..*c })
            })
            .filter(|(c, d)| c != d)
            .collect();
        if recolour.is_empty() && fibres.is_empty() {
            return section.clone();
        }
        let mut copy = (**section).clone();
        for (old, new) in fibres {
            copy.remove_cable(&old);
            copy.add_cable(new);
        }
        for (slot, b, c, state) in recolour {
            copy.remove(reg, slot);
            let mut kind = b.kind;
            kind.colour = c;
            copy.insert(reg, SectionBrick { kind, state, ..b });
        }
        Arc::new(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::shape::{BrickKind, Colour};
    use brickstead_common::world::{Brick, World};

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
                    state: 0,
                },
            )
            .unwrap();
    }

    /// Lamps and pipes are drawn as the server says: dark until it says
    /// they're lit, and dark again when it says so or starts over.
    #[test]
    fn drawn_as_the_server_says() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(
            &mut world,
            &reg,
            "round_brick_1x1",
            [100, 12, 100],
            colour::LAMP,
        );
        place(&mut world, &reg, "pipe_1x4", [200, 12, 100], colour::WHITE);
        let pos = SectionPos::containing(I64Vec3::ZERO);
        let mut power = Power::new(&reg, 0);
        let colours = |power: &mut Power| -> Vec<Colour> {
            let mut c: Vec<_> = power
                .as_drawn(pos, world.section_arc(pos).unwrap(), &reg)
                .iter()
                .map(|(_, b)| b.kind.colour)
                .collect();
            c.sort_by_key(|c| c.0);
            c
        };
        assert_eq!(
            colours(&mut power),
            vec![colour::LAMP_OFF, colour::FIBER_OFF]
        );
        let t = power.lit(
            false,
            (vec![[100, 12, 100]], vec![]),
            vec![([200, 12, 100], 100)],
        );
        assert_eq!(t.lamps, vec![I64Vec3::new(100, 12, 100)]);
        assert_eq!(t.pipes, vec![I64Vec3::new(200, 12, 100)]);
        let full = colour::fiber(100);
        let mut want = vec![colour::LAMP, full];
        want.sort_by_key(|c| c.0);
        assert_eq!(colours(&mut power), want);
        // Weaker, and the other way: dimmer, and red.
        let t = power.lit(false, (vec![], vec![]), vec![([200, 12, 100], -30)]);
        assert_eq!(t.pipes.len(), 1);
        let red = colour::fiber(-30);
        assert!(colour::is_lit_fiber(red) && red != full);
        let mut want = vec![colour::LAMP, red];
        want.sort_by_key(|c| c.0);
        assert_eq!(colours(&mut power), want);
        let t = power.lit(true, (vec![[100, 12, 100]], vec![]), vec![]);
        assert!(t.lamps.is_empty());
        assert_eq!(t.pipes.len(), 1);
        assert_eq!(colours(&mut power), vec![colour::LAMP, colour::FIBER_OFF]);
    }

    /// Tubes need no power, but are dark while their circuit's dead: only
    /// those on it.
    #[test]
    fn tubes_are_drawn_dark_while_their_circuit_is_dead() {
        let reg = ShapeRegistry::builtin();
        let wg = brickstead_worldgen::WorldGen::new(7, &reg);
        let pos = SectionPos::containing(I64Vec3::Y * (rooms::TOP - 1));
        let section = Arc::new(wg.generate(&reg, pos));
        let mut power = Power::new(&reg, 7);
        let count = |power: &mut Power, c: Colour| {
            let drawn = power.as_drawn(pos, &section, &reg);
            drawn.iter().filter(|(_, b)| b.kind.colour == c).count()
        };
        let all = count(&mut power, colour::TUBE);
        let tubes = section
            .iter()
            .filter(|(_, b)| b.kind.colour == colour::TUBE);
        let circuits: Vec<Circuit> = tubes
            .map(|(_, b)| rooms::circuit(7, pos.origin() + b.pos.get().as_i64vec3()).unwrap())
            .collect();
        let one = circuits[0];
        let on_it = circuits.iter().filter(|c| **c == one).count();
        assert!(on_it < all, "{on_it} of {all}");
        assert!(power.switch(one, false) && !power.switch(one, false));
        assert_eq!(count(&mut power, colour::LAMP_OFF), on_it);
        assert_eq!(count(&mut power, colour::TUBE), all - on_it);
        assert!(power.switch(one, true));
        assert_eq!(count(&mut power, colour::TUBE), all);
    }

    /// A battery is drawn as full as the server says, its section meshed
    /// with the gauge lit that far.
    #[test]
    fn batteries_show_how_full_they_are() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(
            &mut world,
            &reg,
            "battery_2x2",
            [100, 12, 100],
            colour::BLACK,
        );
        let pos = SectionPos::containing(I64Vec3::ZERO);
        let mut power = Power::new(&reg, 0);
        let drawn = |power: &mut Power| {
            let s = power.as_drawn(pos, world.section_arc(pos).unwrap(), &reg);
            s.iter().next().unwrap().1.kind.colour
        };
        assert_eq!(drawn(&mut power), colour::BLACK, "not yet told");
        let changed = power.charged(true, vec![([100, 12, 100], 3)]);
        assert_eq!(changed, vec![I64Vec3::new(100, 12, 100)]);
        let c = drawn(&mut power);
        assert_eq!(colour::gauge_level(c), Some(3));
        let mut copy = World::new();
        let section = power.as_drawn(pos, world.section_arc(pos).unwrap(), &reg);
        for (_, b) in section.iter() {
            copy.place(
                &reg,
                brickstead_common::world::Brick {
                    kind: b.kind,
                    pos: b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                },
            )
            .unwrap();
        }
        let mesh = crate::mesh::mesh_section_with(&reg, &copy, pos, false);
        let lit = mesh
            .quads
            .iter()
            .filter(|q| q.colour_index() == colour::GAUGE_ON.0)
            .count();
        assert!(lit > 0, "its gauge is lit");
        assert!(power.charged(false, vec![([100, 12, 100], 3)]).is_empty());
    }
}
