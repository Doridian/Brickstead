//! Which lamps and light pipes are lit (§5.2, §5.3), as the server says
//! (`ServerMsg::Lit`): it runs the power networks and the logic, so every
//! player sees the same. Unlit lamps are drawn and lit as
//! `colour::LAMP_OFF`, light pipes as `FIBER_ON` or `FIBER_OFF`: the
//! snapshot a mesh job gets has them recoloured, so meshing and lighting
//! needn't know about power at all.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::I64Vec3;
use superbrick_common::cable::{CableKind, LocalCable};
use superbrick_common::colour;
use superbrick_common::lattice::SectionPos;
use superbrick_common::power::{Role, Roles};
use superbrick_common::section::{Section, SectionBrick};
use superbrick_common::shape::ShapeRegistry;

/// What a section was when it was last looked at: its address, version
/// and brick count.
type Seen = (usize, u64, usize);

/// Lamps and light pipes that went on or off.
#[derive(Debug, Default, PartialEq)]
pub struct Toggled {
    pub lamps: Vec<I64Vec3>,
    pub pipes: Vec<I64Vec3>,
}

pub struct Power {
    roles: Roles,
    lamps: HashSet<I64Vec3>,
    pipes: HashSet<I64Vec3>,
    /// Whether each section has lamps or light pipes, as it was.
    drawn: HashMap<SectionPos, (Seen, bool)>,
}

impl Power {
    pub fn new(reg: &ShapeRegistry) -> Self {
        Self {
            roles: Roles::new(reg),
            lamps: HashSet::new(),
            pipes: HashSet::new(),
            drawn: HashMap::new(),
        }
    }

    /// Take the server's word on what's lit. Returns what changed.
    pub fn lit(
        &mut self,
        reset: bool,
        lamps: (Vec<[i64; 3]>, Vec<[i64; 3]>),
        pipes: (Vec<[i64; 3]>, Vec<[i64; 3]>),
    ) -> Toggled {
        fn apply(
            set: &mut HashSet<I64Vec3>,
            reset: bool,
            (on, off): (Vec<[i64; 3]>, Vec<[i64; 3]>),
        ) -> Vec<I64Vec3> {
            let mut new = if reset { HashSet::new() } else { set.clone() };
            new.extend(on.into_iter().map(I64Vec3::from_array));
            for p in off {
                new.remove(&I64Vec3::from_array(p));
            }
            let changed = new.symmetric_difference(set).copied().collect();
            *set = new;
            changed
        }
        Toggled {
            lamps: apply(&mut self.lamps, reset, lamps),
            pipes: apply(&mut self.pipes, reset, pipes),
        }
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
        let roles = &self.roles;
        let has = match self.drawn.get(&pos) {
            Some(&(s, has)) if s == seen => has,
            _ => {
                let has = section
                    .iter()
                    .any(|(_, b)| matches!(roles.of(&b), Some(Role::Lamp | Role::Fiber)))
                    || section.cables().iter().any(|c| c.kind == CableKind::Fiber);
                self.drawn.insert(pos, (seen, has));
                has
            }
        };
        if !has {
            return section.clone();
        }
        let origin = pos.origin();
        let recolour: Vec<_> = section
            .iter()
            .filter_map(|(slot, b)| {
                let at = origin + b.pos.get().as_i64vec3();
                let c = match self.roles.of(&b) {
                    Some(Role::Fiber) if self.pipes.contains(&at) => colour::FIBER_ON,
                    Some(Role::Fiber) => colour::FIBER_OFF,
                    Some(Role::Lamp) if !self.lamps.contains(&at) => colour::LAMP_OFF,
                    _ => return None,
                };
                Some((slot, b, c))
            })
            .collect();
        let fibres: Vec<_> = section
            .cables()
            .iter()
            .filter(|c| c.kind == CableKind::Fiber)
            .map(|c| {
                let lit = self.pipes.contains(&(origin + c.a.as_i64vec3()));
                let colour = if lit {
                    colour::FIBER_ON
                } else {
                    colour::FIBER_OFF
                };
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
    use superbrick_common::section::BrickFlags;
    use superbrick_common::shape::{BrickKind, Colour};
    use superbrick_common::world::{Brick, World};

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
        place(
            &mut world,
            &reg,
            "light_pipe_1x4",
            [200, 12, 100],
            colour::WHITE,
        );
        let pos = SectionPos::containing(I64Vec3::ZERO);
        let mut power = Power::new(&reg);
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
            (vec![[200, 12, 100]], vec![]),
        );
        assert_eq!(t.lamps, vec![I64Vec3::new(100, 12, 100)]);
        assert_eq!(t.pipes, vec![I64Vec3::new(200, 12, 100)]);
        assert_eq!(colours(&mut power), vec![colour::LAMP, colour::FIBER_ON]);
        let t = power.lit(true, (vec![[100, 12, 100]], vec![]), (vec![], vec![]));
        assert!(t.lamps.is_empty());
        assert_eq!(t.pipes.len(), 1);
        assert_eq!(colours(&mut power), vec![colour::LAMP, colour::FIBER_OFF]);
    }
}
