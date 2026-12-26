//! Which bodies could meet: each has room round it to move in for a while,
//! and those whose rooms overlap belong in one yard.

use std::collections::BTreeMap;

use brickstead_common::lattice::WorldBox;
use brickstead_common::quick::Map;
use glam::{DVec3, I64Vec3};
use rapier3d::prelude::RigidBody;

use super::BodyId;
use super::units::{Origin, from_r, gv};
use super::yard::Loose;

/// The room a body has all round at the least (units), and for how long at
/// the speed it's going (seconds).
const SPARE: f64 = 30.0;
const FOR: f64 = 0.25;
/// The furthest it's given room to go (units): something flung off beyond all
/// measure mustn't have half the world loaded.
pub const FURTHEST: f64 = 3000.0;
/// How far apart (units) bodies' rooms have to be before they're parted, so
/// they aren't joined again at once.
const PARTED: i64 = 40;

/// Where `b` may get to in `secs`, going and turning as it is.
fn after(b: &Loose, body: &RigidBody, origin: Origin, secs: f64) -> WorldBox {
    let go = (from_r(body.linvel()) * secs).clamp(DVec3::splat(-FURTHEST), DVec3::splat(FURTHEST));
    let turn = gv(body.angvel()).length() as f64 * secs * b.reach;
    let (lo, hi) = (b.bounds.min.as_dvec3(), b.bounds.max.as_dvec3());
    // However it turns, no further than it reaches.
    let middle = origin.from(body.center_of_mass());
    let lo = (lo - turn).max(middle - b.reach).min(lo) + go.min(DVec3::ZERO);
    let hi = (hi + turn).min(middle + b.reach).max(hi) + go.max(DVec3::ZERO);
    WorldBox {
        min: lo.floor().as_i64vec3(),
        max: hi.ceil().as_i64vec3(),
    }
}

/// Whether `b` still has room for the next tick, `secs` long. (Twice as far
/// as it goes: it may be getting faster.)
pub fn fits(b: &Loose, body: &RigidBody, origin: Origin, secs: f64) -> bool {
    let Some(room) = b.room else {
        return false;
    };
    let need = after(b, body, origin, 2.0 * secs);
    let need = WorldBox {
        min: need.min - 5,
        max: need.max + 5,
    };
    room.min.cmple(need.min).all() && room.max.cmpge(need.max).all()
}

/// Room for a body with these bounds, at rest.
pub fn at_rest(bounds: WorldBox) -> WorldBox {
    WorldBox {
        min: bounds.min - SPARE as i64,
        max: bounds.max + SPARE as i64,
    }
}

/// Room for `b`, as it moves.
pub fn room_for(b: &Loose, body: &RigidBody, origin: Origin) -> WorldBox {
    at_rest(after(b, body, origin, FOR))
}

/// How far ahead (seconds) the world is made for what moves, and how far all
/// round (units).
const AHEAD: f64 = 1.5;
const ROUND: i64 = 160;

/// Where a body with these bounds may come to in a while, moored or adrift.
pub fn drifting(bounds: WorldBox) -> WorldBox {
    let room = at_rest(bounds);
    WorldBox {
        min: room.min - ROUND,
        max: room.max + ROUND,
    }
}

/// Where a body with this `room` may come to in a while.
pub fn soon(room: WorldBox, body: &RigidBody) -> WorldBox {
    let go = (from_r(body.linvel()) * AHEAD)
        .clamp(DVec3::splat(-FURTHEST), DVec3::splat(FURTHEST))
        .as_i64vec3();
    WorldBox {
        min: room.min + go.min(I64Vec3::ZERO) - ROUND,
        max: room.max + go.max(I64Vec3::ZERO) + ROUND,
    }
}

/// Side of the squares `Rooms` looks bodies up by (units).
const SQUARE: i64 = 640;

/// Which bodies' rooms meet each square of the ground.
#[derive(Default)]
pub struct Rooms(Map<(i64, i64), Vec<(BodyId, WorldBox)>>);

fn squares(room: WorldBox) -> impl Iterator<Item = (i64, i64)> {
    let (lo, hi) = (
        room.min.div_euclid(I64Vec3::splat(SQUARE)),
        (room.max - 1).div_euclid(I64Vec3::splat(SQUARE)),
    );
    (lo.x..=hi.x).flat_map(move |x| (lo.z..=hi.z).map(move |z| (x, z)))
}

impl Rooms {
    /// Give `id` its `room`; whose rooms overlap it.
    pub fn enter(&mut self, id: BodyId, room: WorldBox) -> Vec<BodyId> {
        let mut met = Vec::new();
        for at in squares(room) {
            let here = self.0.entry(at).or_default();
            met.extend(here.iter().filter(|o| o.1.intersects(room)).map(|o| o.0));
            here.push((id, room));
        }
        met.sort_unstable();
        met.dedup();
        met
    }

    /// Take from `id` the `room` it had, if any.
    pub fn leave(&mut self, id: BodyId, room: Option<WorldBox>) {
        for at in room.into_iter().flat_map(squares) {
            if let Some(here) = self.0.get_mut(&at) {
                here.retain(|o| o.0 != id);
                if here.is_empty() {
                    self.0.remove(&at);
                }
            }
        }
    }
}

/// `bodies` in groups that have come apart from each other.
pub fn groups(bodies: &BTreeMap<BodyId, Loose>) -> Vec<Vec<BodyId>> {
    let mut all: Vec<(BodyId, WorldBox)> = (bodies.iter())
        .filter_map(|(&id, b)| {
            let room = b.room?;
            let (min, max) = (room.min - PARTED / 2, room.max + PARTED / 2);
            Some((id, WorldBox { min, max }))
        })
        .collect();
    // Along x, each with those it reaches: a chain of links to the first of
    // its group.
    all.sort_unstable_by_key(|(id, b)| (b.min.x, *id));
    let mut link: Vec<usize> = (0..all.len()).collect();
    fn first(link: &mut [usize], mut k: usize) -> usize {
        while link[k] != k {
            link[k] = link[link[k]];
            k = link[k];
        }
        k
    }
    let mut open: Vec<usize> = Vec::new();
    for k in 0..all.len() {
        open.retain(|&o| all[o].1.max.x > all[k].1.min.x);
        for &o in &open {
            if all[o].1.intersects(all[k].1) {
                let (a, b) = (first(&mut link, o), first(&mut link, k));
                link[a.max(b)] = a.min(b);
            }
        }
        open.push(k);
    }
    let mut groups: BTreeMap<usize, Vec<BodyId>> = BTreeMap::new();
    for (k, &(id, _)) in all.iter().enumerate() {
        groups.entry(first(&mut link, k)).or_default().push(id);
    }
    groups.into_values().collect()
}
