//! Vehicles and whatever else is one thing of bricks, by themselves: to
//! copy and set down again somewhere else.

use std::collections::HashSet;

use glam::{DVec3, I64Vec3, IVec3};

use crate::cable::{self, Cable};
use crate::connect;
use crate::lattice::{SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use crate::orientation::Orientation;
use crate::protocol::WireBrick;
use crate::section::BrickFlags;
use crate::shape::ShapeRegistry;
use crate::world::{Brick, World};

pub mod ready;
#[cfg(test)]
mod tests;

/// The most bricks a vehicle, or anything that's copied, may have.
pub const MAX_VEHICLE_BRICKS: usize = 2048;
/// How far apart they may be, along any axis (units).
pub const MAX_VEHICLE_SIZE: i64 = 4000;

/// Bricks that hold together, and the cables strung between them.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Craft {
    pub bricks: Vec<WireBrick>,
    pub cables: Vec<Cable>,
}

/// The box round `bricks`, if there are any.
pub fn around(reg: &ShapeRegistry, bricks: &[Brick]) -> Option<WorldBox> {
    (bricks.iter())
        .filter_map(|b| {
            let shape = reg.get(b.kind.shape)?;
            Some(shape.placed_bounds(b.orient).to_world(b.pos))
        })
        .reduce(|a, b| WorldBox {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        })
}

impl Craft {
    pub fn new(bricks: &[Brick], cables: &[Cable]) -> Self {
        Self {
            bricks: bricks.iter().map(WireBrick::new).collect(),
            cables: cables.to_vec(),
        }
    }

    /// All that's joined to `start` in `world`, short of the land's own
    /// bricks, and the cables between. None if it's more than a vehicle may
    /// have.
    pub fn joined(reg: &ShapeRegistry, world: &World, start: Brick) -> Option<Self> {
        Self::joined_upto(reg, world, start, MAX_VEHICLE_BRICKS)
    }

    /// The same, if it's no more than `most` bricks.
    pub fn joined_upto(
        reg: &ShapeRegistry,
        world: &World,
        start: Brick,
        most: usize,
    ) -> Option<Self> {
        let mut bricks = vec![start];
        let mut seen = HashSet::from([start.key()]);
        let mut k = 0;
        while let Some(&b) = bricks.get(k) {
            k += 1;
            for n in connect::connected(reg, world, &b) {
                if !n.flags.contains(BrickFlags::NATURAL) && seen.insert(n.key()) {
                    bricks.push(n);
                }
            }
            if bricks.len() > most {
                return None;
            }
        }
        Some(Self::new(&bricks, &cables_between(reg, world, &bricks)))
    }

    /// The same turned by `turn` and moved so that the middle of its bottom
    /// is at `at`, or as near to that as the studs have it. None if it's
    /// nothing.
    pub fn set_at(&self, reg: &ShapeRegistry, at: DVec3, turn: Orientation) -> Option<Self> {
        let bricks: Vec<Brick> = self.bricks.iter().filter_map(|b| b.brick(reg)).collect();
        let foot = |b: WorldBox| ((b.min + b.max) / 2).with_y(b.min.y);
        let from = foot(around(reg, &bricks)?);
        let laid = Turned::new(reg, &bricks, (from, at), turn);
        let cables: Vec<Cable> = (self.cables.iter())
            .map(|c| c.moved(|p| laid.to(p), |d| turn.apply_dir(d)))
            .collect();
        Some(Self::new(&laid.bricks, &cables))
    }

    /// Its bricks and cables, if it's all as it should be: each one that
    /// exists, none in another, all of them holding together, and no cable
    /// but between two of them. For what comes from a player.
    pub fn sound(&self, reg: &ShapeRegistry) -> Option<(Vec<Brick>, Vec<Cable>)> {
        if self.bricks.len() > MAX_VEHICLE_BRICKS || self.cables.len() > 4 * MAX_VEHICLE_BRICKS {
            return None;
        }
        let bricks: Vec<Brick> = (self.bricks.iter())
            .map(|b| b.brick(reg))
            .collect::<Option<_>>()?;
        // (The box first: a world of what's far apart would be a big one.)
        let size = around(reg, &bricks)?;
        if (size.max - size.min).max_element() > MAX_VEHICLE_SIZE {
            return None;
        }
        let mut world = World::new();
        for &b in &bricks {
            world.place(reg, b).ok()?;
        }
        let whole = Self::joined(reg, &world, bricks[0])?;
        if whole.bricks.len() != bricks.len() {
            return None;
        }
        let exits = exits(reg, &bricks);
        let mut cables = Vec::new();
        for c in &self.cables {
            let tied = c.exists() && c.valid();
            if !tied || !exits.contains(&c.a()) || !exits.contains(&c.b()) {
                return None;
            }
            if !cables.iter().any(|o: &Cable| o.same(c)) {
                cables.push(*c);
            }
        }
        Some((bricks, cables))
    }
}

/// The cables in `world` strung between two of `bricks`.
pub fn cables_between(reg: &ShapeRegistry, world: &World, bricks: &[Brick]) -> Vec<Cable> {
    let exits = exits(reg, bricks);
    // (Kept where its first end is.)
    let round: HashSet<_> = exits.iter().map(|&p| SectionPos::containing(p)).collect();
    let cables: HashSet<Cable> = (round.into_iter())
        .flat_map(|s| world.cables_near(s, 0))
        .filter(|c| exits.contains(&c.a()) && exits.contains(&c.b()))
        .collect();
    let mut cables: Vec<_> = cables.into_iter().collect();
    cables.sort_by_key(|c| (c.a().to_array(), c.b().to_array()));
    cables
}

/// Every place a cable can be plugged in or tied to on `bricks`.
pub(crate) fn exits(reg: &ShapeRegistry, bricks: &[Brick]) -> HashSet<I64Vec3> {
    (bricks.iter())
        .flat_map(|b| cable::all_exits(reg, b))
        .map(|e| e.0)
        .collect()
}

/// Bricks turned together, and moved onto the stud grid.
pub struct Turned {
    pub bricks: Vec<Brick>,
    turn: Orientation,
    /// A point of them as they were, and where that is.
    from: I64Vec3,
    base: I64Vec3,
}

impl Turned {
    /// `bricks` by `turn`, so that the point `centre` of them is `at` (or as
    /// near to it as the grid has it).
    pub fn new(
        reg: &ShapeRegistry,
        bricks: &[Brick],
        (centre, at): (I64Vec3, DVec3),
        turn: Orientation,
    ) -> Self {
        let offset = |b: &Brick| {
            reg.get(b.kind.shape)
                .map_or(IVec3::ZERO, |s| s.placement_offset(b.orient))
                .as_i64vec3()
        };
        // Where the first brick's shape origin goes; the rest keep their
        // places relative to it, turned exactly.
        let first = bricks[0];
        let from = first.pos + offset(&first);
        let first = Brick {
            orient: first.orient.then(turn),
            ..first
        };
        let pos = at + turn.quat() * (from - centre).as_dvec3() - offset(&first).as_dvec3();
        let grid = DVec3::new(
            UNITS_PER_STUD as f64,
            UNITS_PER_PLATE as f64,
            UNITS_PER_STUD as f64,
        );
        let mut out = Self {
            bricks: Vec::new(),
            turn,
            from,
            base: ((pos / grid).round() * grid).as_i64vec3() + offset(&first),
        };
        out.bricks = (bricks.iter())
            .map(|b| {
                let moved = Brick {
                    orient: b.orient.then(turn),
                    flags: Default::default(),
                    ..*b
                };
                Brick {
                    pos: out.to(b.pos + offset(b)) - offset(&moved),
                    ..moved
                }
            })
            .collect();
        out
    }

    /// Where point `p` of them goes.
    pub fn to(&self, p: I64Vec3) -> I64Vec3 {
        self.base + self.turn.apply((p - self.from).as_ivec3()).as_i64vec3()
    }
}
