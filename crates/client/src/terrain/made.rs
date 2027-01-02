//! What a loose construct looks like, and what of it turns, blows and shines:
//! worked out on a job's thread, as a big one takes many frames' time.

use std::sync::Arc;

use brickstead_common::cable::Cable;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::quick::{Map, Set};
use brickstead_common::world::World;
use glam::{DVec3, I64Vec3};

use super::{beams, lamps};
use crate::jobs::Context;
use crate::mesh::{SectionMesh, Turner};

/// What's on aboard a construct (`ServerMsg::ConstructLit`).
#[derive(Debug, Default)]
pub struct Said {
    /// Its lamps that are lit, and whether somebody drives it, so that its
    /// motors run.
    pub shining: Set<I64Vec3>,
    pub crewed: bool,
    /// Its light pipes and fibres lit (§5.3), and how many gauge segments
    /// its batteries show (§5.2).
    pub lit: Map<I64Vec3, i8>,
    pub levels: Map<I64Vec3, u8>,
    /// How its logic parts look (those not here: at rest).
    pub looks: Map<I64Vec3, u32>,
}

impl Said {
    /// How many things it's said of.
    pub fn len(&self) -> usize {
        self.shining.len() + self.lit.len() + self.levels.len() + self.looks.len()
    }
}

/// One to be meshed.
pub struct Ask {
    pub world: World,
    pub said: Arc<Said>,
    pub cables: Arc<[Cable]>,
    pub centre: DVec3,
}

pub struct Made {
    pub bounds: WorldBox,
    pub meshes: Vec<(SectionPos, SectionMesh)>,
    pub turners: Vec<Turner>,
    pub hull: Option<crate::hulls::Hull>,
    /// As `Loose` has them.
    pub jets: Vec<(DVec3, DVec3)>,
    pub wheels: Vec<(DVec3, f64)>,
    pub lamps: Vec<lamps::Lamps>,
    pub beams: Vec<brickstead_common::beam::Beam>,
}

/// Mesh the one of `ask` as it's drawn now: its lamps, pipes and fibres lit
/// and its batteries as full as the server says; full, new, if it hasn't.
pub fn make(ctx: &Context, ask: &Ask) -> Made {
    let (reg, said) = (&ctx.reg, &*ask.said);
    let full = brickstead_common::power::GAUGE;
    let drawn_as = crate::power::Said {
        swings: &|_| false,
        roles: &ctx.roles,
        lamp: &|p| said.shining.contains(&p),
        tube: &|_| true,
        pipes: &said.lit,
        level: &|p| Some(said.levels.get(&p).copied().unwrap_or(full)),
        look: &|p| said.looks.get(&p).copied(),
    };
    let mut drawn = World::new();
    for (pos, _) in ask.world.sections() {
        let section = ask.world.section_arc(pos).expect("listed");
        let section = drawn_as.recolour(reg, pos, section);
        drawn.insert_section(pos, section);
    }
    let (heads, beams) = beams::of_construct(reg, &drawn);
    let lamps = lamps::of(reg, &drawn, &heads);
    let sections: Vec<SectionPos> = drawn.sections().map(|(pos, _)| pos).collect();
    let meshes = sections
        .iter()
        .map(|&pos| (pos, crate::mesh::mesh_section_with(reg, &drawn, pos, true)))
        .collect();
    let all: Vec<_> = sections
        .iter()
        .filter_map(|&pos| ask.world.section(pos).map(|s| (pos, s)))
        .flat_map(|(pos, s)| {
            s.iter().map(move |(_, b)| brickstead_common::world::Brick {
                kind: b.kind,
                pos: pos.origin() + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            })
        })
        .collect();
    // Its propellers, and how fast its motors turn them by what's lit,
    // worked out as the server does. (Nothing lit on its fibres, one
    // that's wired stands. A battery that looks empty may not quite be.)
    let fills = (said.levels.iter())
        .map(|(&p, &l)| (p, (l as f32 / full as f32).max(0.01)))
        .collect();
    let mut machine = brickstead_common::machine::Machine::new(reg, &all, &ask.cables, &fills);
    machine.carry(|p| said.lit.get(&p).copied().unwrap_or(0));
    machine.crew(said.crewed);
    let props = brickstead_common::kinetic::propellers_of(&machine.turning());
    let wheels = brickstead_common::kinetic::wheels_of(&machine.turning());
    let wheels = wheels.iter().map(|w| (w.centre, w.radius)).collect();
    let jets = brickstead_common::kinetic::jets_of(&machine.turning())
        .into_iter()
        .filter(|j| j.level != 0.0)
        .map(|j| {
            (
                j.centre - j.front * 30.0,
                -j.front * j.level.signum() as f64,
            )
        })
        .collect();
    let belts: Vec<_> = (ask.cables.iter())
        .filter(|c| c.kind() == brickstead_common::cable::CableKind::Belt)
        .map(|c| (c.a(), c.b()))
        .collect();
    // Which train each turning part turns in, and how fast against
    // its first part: gears and axles turn with the wheels they're
    // geared to.
    let parts: Vec<(I64Vec3, brickstead_common::kinetic::Turning)> = all
        .iter()
        .filter_map(|b| brickstead_common::kinetic::turning(reg, b).map(|t| (b.pos, t)))
        .collect();
    let only: Vec<_> = parts.iter().map(|p| p.1).collect();
    let trains: Map<I64Vec3, (I64Vec3, f32)> =
        brickstead_common::kinetic::train_ratios(&only, &belts)
            .into_iter()
            .zip(&parts)
            .map(|((root, ratio), (at, _))| (*at, (parts[root].0, ratio)))
            .collect();
    let turners = sections
        .iter()
        .flat_map(|&pos| crate::mesh::turning(reg, &drawn, pos))
        .map(|mut t| {
            // Its ratio about its own (drawn) axis, not the world's.
            let sign = (t.axis.x + t.axis.y + t.axis.z).signum() as f32;
            // (A hood stands as it's built: its beam does.)
            let train = trains.get(&t.at).filter(|_| t.by == crate::mesh::By::Power);
            t.train = train.map(|&(root, r)| (root, r * sign));
            t.spin = props
                .iter()
                .find(|p| {
                    let d = p.centre - t.pivot;
                    d.cross(t.axis).length() < 0.5 && d.length() <= 20.0
                })
                // (Those that hold it up go on turning whatever's asked of
                // them: only their blades' pitch changes.)
                .map(|p| {
                    if p.axis.y.abs() > 0.7 {
                        p.full
                    } else {
                        p.speed
                    }
                })
                .filter(|&w| w != 0.0);
            t
        })
        .collect();
    let bounds = all
        .iter()
        .filter_map(|b| {
            let shape = reg.get(b.kind.shape)?;
            Some(shape.placed_bounds(b.orient).to_world(b.pos))
        })
        .reduce(|a, b| WorldBox {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        });
    let centre = ask.centre.as_i64vec3();
    Made {
        bounds: bounds.unwrap_or(WorldBox {
            min: centre,
            max: centre,
        }),
        meshes,
        turners,
        hull: crate::hulls::of(reg, &ask.world),
        jets,
        wheels,
        lamps,
        beams,
    }
}
