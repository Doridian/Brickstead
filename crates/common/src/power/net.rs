//! Which parts touch, and so make one network.

use super::*;

/// A piece with a role: where it is (its brick's position, which names
/// it) and the stud × plate cells it fills, lo inclusive, hi exclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub pos: I64Vec3,
    pub lo: I64Vec3,
    pub hi: I64Vec3,
    pub role: Role,
    /// A cable (§5.4) fills no cells, but joins what fills these two: a
    /// wire the cells just inside its ends' connectors, a fibre those just
    /// outside, where a light pipe would be (so a gate reads it as it
    /// would a pipe). Its `pos` is its first end.
    pub link: Option<[I64Vec3; 2]>,
}

/// The parts among a section's bricks; `origin` is the section's. A key
/// sensor reads the key it's set to, at its level; an attenuator or
/// amplifier changes signals by what it's set to.
pub fn parts(
    reg: &ShapeRegistry,
    roles: &Roles,
    origin: I64Vec3,
    bricks: impl Iterator<Item = SectionBrick>,
) -> Vec<Part> {
    let cell = CELL;
    bricks
        .filter_map(|b| {
            let role = match roles.of(&b) {
                Some(Role::Key(..)) => Some(Role::Key(Key::of_state(b.state), key_level(b.state))),
                Some(Role::Pass(Pass::Attenuator(_), d)) => Some(Role::Pass(
                    Pass::Attenuator(Gain::from_state(b.state).unwrap_or_default()),
                    d,
                )),
                Some(Role::Pass(Pass::Amplifier(_), d)) => Some(Role::Pass(
                    Pass::Amplifier(Gain::from_state(b.state).unwrap_or_default()),
                    d,
                )),
                r => r,
            };
            let role = role.or_else(|| {
                let brick = crate::world::Brick {
                    kind: b.kind,
                    pos: origin + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                };
                crate::kinetic::turning(reg, &brick).map(Role::Turning)
            })?;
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
                link: None,
            })
        })
        .collect()
}

/// The parts that are cables: wires join power networks, fibres signal
/// networks. (Rope carries nothing.)
pub fn cable_parts(cables: impl Iterator<Item = Cable>) -> Vec<Part> {
    cables
        .filter(|c| c.kind() != CableKind::Rope)
        .map(|c| {
            let [a, b] = if c.kind() == CableKind::Fiber {
                c.outer_cells()
            } else {
                c.inner_cells()
            };
            Part {
                pos: c.a(),
                lo: a,
                hi: a,
                role: match c.kind() {
                    CableKind::Wire | CableKind::Rope => Role::Wire,
                    CableKind::Fiber => Role::Fiber,
                    CableKind::Belt => Role::Belt(c.b()),
                    CableKind::Hose => Role::Hose([(c.a(), c.dir_a()), (c.b(), c.dir_b())]),
                },
                link: Some([a, b]),
            }
        })
        .collect()
}

/// A network's makeup.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Net {
    /// Power its panels make in full sun.
    pub panels: f32,
    /// Energy its batteries can hold.
    pub capacity: f32,
}

/// What `i` has been joined to, one for all that are together: `parent` is
/// what each was last joined to, itself at first.
pub(super) fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Which network each part is in (indices into `parts`), and the networks.
/// `closed(i)`: whether relay `i` carries power now; one that doesn't is
/// a network of its own.
pub fn networks(parts: &[Part], closed: impl Fn(usize) -> bool) -> (Vec<usize>, Vec<Net>) {
    let carries =
        |i: usize| parts[i].role.is_power() && (parts[i].role != Role::Relay || closed(i));
    let mut parent: Vec<usize> = (0..parts.len()).collect();
    // A motor or servo takes power only from a connector it touches, or
    // a wire plugged into it: not from copper or a battery it stands on.
    let motor = |i: usize| matches!(parts[i].role, Role::Turning(t) if t.kind.is_driver());
    let touch = |i: usize, j: usize| {
        (!motor(i) || parts[j].role == Role::Connector)
            && (!motor(j) || parts[i].role == Role::Connector)
    };
    let mut cells: Map<I64Vec3, usize> = Map::default();
    for (i, p) in parts.iter().enumerate() {
        if !carries(i) {
            continue;
        }
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    cells.insert(I64Vec3::new(x, y, z), i);
                }
            }
        }
    }
    for (i, p) in parts.iter().enumerate() {
        if !carries(i) {
            continue;
        }
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    let c = I64Vec3::new(x, y, z);
                    for d in [I64Vec3::X, I64Vec3::Y, I64Vec3::Z] {
                        if let Some(&j) = cells.get(&(c + d))
                            && j != i
                            && touch(i, j)
                        {
                            let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                            parent[a] = b;
                        }
                    }
                }
            }
        }
    }
    for (i, p) in parts.iter().enumerate() {
        if let (Some(ends), true) = (p.link, carries(i)) {
            for e in ends {
                if let Some(&j) = cells.get(&e)
                    && carries(j)
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    let mut index: Map<usize, usize> = Map::default();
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
                Role::Panel(p) => net.panels += p,
                Role::Battery(c) => net.capacity += c,
                _ => {}
            }
            n
        })
        .collect();
    (of, nets)
}
