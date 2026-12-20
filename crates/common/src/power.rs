//! Electricity (§5.2): lamps need power. Solar panels make it while the
//! sun shines, batteries keep what's left over for the night, and copper
//! carries it. Pieces that touch (share a face of a stud × plate cell)
//! join into one network.
//!
//! What a network does is worked out from what it's made of alone, with
//! no state kept: its day is simulated twice over, starting with full
//! batteries, and the second day says when it can keep its lamps lit. A
//! network with too few panels or batteries goes dark part of the night,
//! the same every night, and every client works out the same.

use std::collections::HashMap;

use glam::I64Vec3;

use crate::colour;
use crate::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use crate::section::SectionBrick;
use crate::shape::{ShapeId, ShapeRegistry};

/// Power a lamp draws, in watts (an arbitrary unit).
pub const LAMP: f32 = 1.0;
/// Power a 2 × 2 solar panel makes in full sun overhead.
pub const PANEL: f32 = 5.0;
/// Energy a 1 × 1 battery holds, in watt-days (a lamp lit for a day). A
/// 2 × 2 holds four times as much.
pub const BATTERY: f32 = 1.0;
/// Steps a simulated day is cut into.
pub const SLOTS: usize = 96;

/// What a piece is to electricity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    /// Copper of any shape: carries power.
    Wire,
    /// Draws power, and carries it.
    Lamp,
    /// Makes this much power in full sun.
    Panel(f32),
    /// Holds this much energy.
    Battery(f32),
}

/// The shapes that have a role whatever their colour.
#[derive(Clone, Debug)]
pub struct Roles {
    shapes: HashMap<ShapeId, Role>,
}

impl Roles {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let mut shapes = HashMap::new();
        for (name, role) in [
            ("solar_panel_2x2", Role::Panel(PANEL)),
            ("battery_1x1", Role::Battery(BATTERY)),
            ("battery_2x2", Role::Battery(4.0 * BATTERY)),
        ] {
            if let Some(id) = reg.by_name(name) {
                shapes.insert(id, role);
            }
        }
        Self { shapes }
    }

    pub fn of(&self, b: &SectionBrick) -> Option<Role> {
        if let Some(&r) = self.shapes.get(&b.kind.shape) {
            Some(r)
        } else if b.kind.colour == colour::LAMP {
            Some(Role::Lamp)
        } else if b.kind.colour == colour::COPPER {
            Some(Role::Wire)
        } else {
            None
        }
    }
}

/// A piece with a role: where it is (its brick's position, which names
/// it) and the stud × plate cells it fills, lo inclusive, hi exclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub pos: I64Vec3,
    pub lo: I64Vec3,
    pub hi: I64Vec3,
    pub role: Role,
}

/// The parts among a section's bricks; `origin` is the section's.
pub fn parts(
    reg: &ShapeRegistry,
    roles: &Roles,
    origin: I64Vec3,
    bricks: impl Iterator<Item = SectionBrick>,
) -> Vec<Part> {
    let cell = I64Vec3::new(
        UNITS_PER_STUD as i64,
        UNITS_PER_PLATE as i64,
        UNITS_PER_STUD as i64,
    );
    bricks
        .filter_map(|b| {
            let role = roles.of(&b)?;
            let bounds = b.bounds(reg);
            let (lo, hi) = (
                origin + bounds.min.as_i64vec3(),
                origin + bounds.max.as_i64vec3(),
            );
            Some(Part {
                pos: origin + b.pos.get().as_i64vec3(),
                lo: lo.div_euclid(cell),
                hi: (hi + cell - 1).div_euclid(cell),
                role,
            })
        })
        .collect()
}

/// A network's makeup.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Net {
    /// Power its panels make in full sun.
    pub panels: f32,
    /// Energy its batteries hold.
    pub capacity: f32,
    /// Power its lamps draw.
    pub load: f32,
}

/// Which network each part is in (indices into `parts`), and the networks.
pub fn networks(parts: &[Part]) -> (Vec<usize>, Vec<Net>) {
    let mut parent: Vec<usize> = (0..parts.len()).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut cells: HashMap<I64Vec3, usize> = HashMap::new();
    for (i, p) in parts.iter().enumerate() {
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    cells.insert(I64Vec3::new(x, y, z), i);
                }
            }
        }
    }
    for (i, p) in parts.iter().enumerate() {
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    let c = I64Vec3::new(x, y, z);
                    for d in [I64Vec3::X, I64Vec3::Y, I64Vec3::Z] {
                        if let Some(&j) = cells.get(&(c + d))
                            && j != i
                        {
                            let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                            parent[a] = b;
                        }
                    }
                }
            }
        }
    }
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut nets: Vec<Net> = Vec::new();
    let of: Vec<usize> = (0..parts.len())
        .map(|i| {
            let root = find(&mut parent, i);
            let n = *index.entry(root).or_insert_with(|| {
                nets.push(Net::default());
                nets.len() - 1
            });
            let net = &mut nets[n];
            match parts[i].role {
                Role::Lamp => net.load += LAMP,
                Role::Panel(p) => net.panels += p,
                Role::Battery(c) => net.capacity += c,
                Role::Wire => {}
            }
            n
        })
        .collect();
    (of, nets)
}

/// When over a day a network can keep its lamps lit, slot by slot from
/// midnight, given how strongly the sun shines (0 to 1) at a time of day.
pub fn schedule(net: &Net, sun: impl Fn(f64) -> f32) -> [bool; SLOTS] {
    let mut on = [false; SLOTS];
    if net.load <= 0.0 {
        return on;
    }
    let dt = 1.0 / SLOTS as f32;
    let mut stored = net.capacity;
    for k in 0..2 * SLOTS {
        let supply = net.panels * sun((k % SLOTS) as f64 / SLOTS as f64);
        let lit = if supply >= net.load {
            stored = (stored + (supply - net.load) * dt).min(net.capacity);
            true
        } else if stored >= (net.load - supply) * dt {
            stored -= (net.load - supply) * dt;
            true
        } else {
            stored = (stored + supply * dt).min(net.capacity);
            false
        };
        if k >= SLOTS {
            on[k - SLOTS] = lit;
        }
    }
    on
}

/// The slot of a time of day (0 midnight, 0.5 noon).
pub fn slot(day: f64) -> usize {
    ((day.rem_euclid(1.0) * SLOTS as f64) as usize).min(SLOTS - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sun up from 6:00 to 18:00, strongest at noon.
    fn sun(day: f64) -> f32 {
        let t = (day - 0.25) * 2.0;
        if (0.0..=1.0).contains(&t) {
            (std::f64::consts::PI * t).sin() as f32 * 0.94
        } else {
            0.0
        }
    }

    fn part(x: i64, y: i64, z: i64, size: I64Vec3, role: Role) -> Part {
        let lo = I64Vec3::new(x, y, z);
        Part {
            pos: lo,
            lo,
            hi: lo + size,
            role,
        }
    }

    #[test]
    fn touching_parts_make_one_network() {
        let one = I64Vec3::ONE;
        let parts = [
            part(0, 0, 0, one, Role::Lamp),
            part(1, 0, 0, I64Vec3::new(3, 1, 1), Role::Wire),
            part(4, 0, 0, one, Role::Panel(PANEL)),
            // Diagonal: doesn't touch.
            part(5, 1, 0, one, Role::Lamp),
        ];
        let (of, nets) = networks(&parts);
        assert_eq!(of[0], of[2]);
        assert_ne!(of[0], of[3]);
        assert_eq!(nets[of[0]].load, LAMP);
        assert_eq!(nets[of[0]].panels, PANEL);
    }

    #[test]
    fn a_solar_street_light_stays_lit() {
        let light = Net {
            panels: PANEL,
            capacity: BATTERY,
            load: LAMP,
        };
        assert!(schedule(&light, sun).iter().all(|&on| on));
        // Without the battery it's dark at night, lit at noon.
        let no_battery = Net {
            capacity: 0.0,
            ..light
        };
        let s = schedule(&no_battery, sun);
        assert!(!s[0] && s[SLOTS / 2]);
        // Without the panel it's always dark.
        let no_panel = Net {
            panels: 0.0,
            ..light
        };
        assert!(schedule(&no_panel, sun).iter().all(|&on| !on));
        // Too many lamps for it: dark before dawn, after dark it isn't yet.
        let strained = Net {
            load: 2.5 * LAMP,
            ..light
        };
        let s = schedule(&strained, sun);
        assert!(s[SLOTS * 19 / 24] && !s[SLOTS * 5 / 24], "{s:?}");
    }
}
