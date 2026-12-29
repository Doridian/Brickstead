//! Cracks in bricks that foes are breaking: they run out over a brick's open
//! faces from where the blow fell, further the nearer it is to giving, more
//! with each blow, and close up again when it's let be. The server only says
//! where a blow fell and how strong it was (`fauna::Blow`); which bricks
//! that's telling on is worked out here as it does there.
//!
//! Each is a chain of dark strips a unit wide on the face, like the bricks'
//! own grid, so they need no shader of their own.

use std::collections::VecDeque;

use brickstead_common::colour;
use brickstead_common::fauna::SPREAD;
use brickstead_common::lattice::WorldBox;
use brickstead_common::orientation::Dir;
use brickstead_common::rules::Crashes;
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::material;
use brickstead_common::world::{Brick, BrickKey};
use brickstead_worldgen::noise::hash3;
use glam::{DVec3, I64Vec3};

use crate::mesh::{Quad, SectionMesh, pack_pos};
use crate::terrain::Terrain;

/// So many bricks at once have cracks, and of one blow.
const MOST: usize = 64;
const A_BLOW: usize = 12;
/// So many are looked at in a frame: each takes some 50 rays, to see what of
/// it is open (0.1 ms).
const A_FRAME: usize = 3;
/// Whether their bricks are there yet is looked up in so many frames.
const TURNS: usize = 8;
/// Seconds they stay after the last blow, and take to run and to close.
const STAYS: f64 = 9.0;
const RUNS: f64 = 0.12;
const CLOSES: f64 = 2.0;
/// Seconds till they begin: arms come down that long (`Animals::lands`).
const LATE: f64 = 0.1;
/// How far off a face its cracks are drawn (units), so they don't flicker.
const OFF: f64 = 0.15;

/// A strip on a face: its corner in the world, how long it is along the
/// quad's u and v, and from how much of the damage on it's there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Strip {
    face: usize,
    at: I64Vec3,
    size: (i64, i64),
    from: f32,
}

struct Cracked {
    key: BrickKey,
    strips: Vec<Strip>,
    dark: u16,
    /// How near it is to giving, 0 to 1, and how far that's shown.
    much: f32,
    shown: f32,
    /// Seconds since the last blow came down.
    age: f64,
}

struct Todo {
    brick: Brick,
    much: f32,
    at: DVec3,
}

#[derive(Default)]
pub struct Cracks {
    all: Vec<Cracked>,
    todo: VecDeque<Todo>,
    turn: usize,
    /// How many strips were there when they were last meshed, and seen from
    /// where; none if they have to be again.
    meshed: Option<(usize, DVec3)>,
}

impl Cracked {
    /// How many of its strips show: the first, as they're sorted.
    fn open(&self) -> usize {
        self.strips.partition_point(|s| s.from < self.shown)
    }
}

/// The bricks of `terrain` a blow of `strength` at `at` tells on, the nearest
/// first, where `what` may break, and how near to giving each is by it (1:
/// it does). (As `within_strength` in the server's apart.rs.)
fn told_on(terrain: &Terrain, at: DVec3, strength: f32, what: Crashes) -> Vec<(Brick, f32)> {
    let mid = at.round().as_i64vec3();
    let region = WorldBox {
        min: mid - SPREAD,
        max: mid + SPREAD,
    };
    let reg = terrain.registry();
    let mut near: Vec<(f64, Brick, f32)> = Vec::new();
    terrain.world().query(reg, region, |_, b| {
        let natural = b.flags.contains(BrickFlags::NATURAL);
        if what == Crashes::Nothing || natural && what != Crashes::Everything {
            return;
        }
        let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
            return;
        };
        let Some(takes) = material::seconds(shape, &b) else {
            return;
        };
        let all = shape.placed_bounds(b.orient).to_world(b.pos);
        let far = at.clamp(all.min.as_dvec3(), all.max.as_dvec3());
        let far = far.distance(at);
        if far <= SPREAD as f64 {
            near.push((far, b, takes));
        }
    });
    near.sort_by(|a, b| (a.0.total_cmp(&b.0)).then(a.1.pos.to_array().cmp(&b.1.pos.to_array())));
    let mut left = strength;
    let mut out = Vec::new();
    for (far, b, takes) in near.into_iter().take(A_BLOW) {
        let much = if takes <= left {
            left -= takes;
            1.0
        } else {
            // What's left of it goes into the next; those round about only
            // feel it.
            let felt = (0.45 * (1.0 - far / SPREAD as f64)) as f32;
            std::mem::take(&mut left).max(0.0) / takes.max(0.01) + felt
        };
        out.push((b, much.min(1.0)));
    }
    out
}

impl Cracks {
    /// A blow of `strength` at `at`. The colour of the brick that has most of
    /// it, if there's one.
    pub fn strike(
        &mut self,
        terrain: &Terrain,
        at: DVec3,
        strength: f32,
        what: Crashes,
    ) -> Option<u16> {
        let on = told_on(terrain, at, strength, what);
        let colour = on.first().map(|b| b.0.kind.colour.0);
        for (brick, much) in on {
            let key = brick.key();
            if let Some(c) = self.all.iter_mut().find(|c| c.key == key) {
                c.much = much.max(c.much + 0.2).min(1.0);
                c.age = 0.0;
            } else if self.all.len() + self.todo.len() < MOST
                && !self.todo.iter().any(|t| t.brick.key() == key)
            {
                self.todo.push_back(Todo { brick, much, at });
            }
        }
        colour
    }

    /// `dt` seconds on. Those of bricks that are gone go: at once if some
    /// `gave`, else they're looked for in turns.
    pub fn step(&mut self, dt: f64, terrain: &Terrain, gave: bool) {
        for t in self.todo.drain(..A_FRAME.min(self.todo.len())) {
            let strips = run(terrain, &t.brick, t.at);
            if !strips.is_empty() {
                self.meshed = None;
                self.all.push(Cracked {
                    key: t.brick.key(),
                    strips,
                    dark: dark_on(t.brick.kind.colour.0),
                    much: t.much,
                    shown: 0.0,
                    age: -LATE,
                });
            }
        }
        let reg = terrain.registry();
        self.turn = (self.turn + 1) % TURNS;
        let mut k = self.turn;
        let before = self.all.len();
        self.all.retain_mut(|c| {
            c.age += dt;
            k += 1;
            let left = ((STAYS + CLOSES - c.age) / CLOSES).clamp(0.0, 1.0) as f32;
            let to = if c.age < 0.0 { 0.0 } else { c.much * left };
            c.shown += (to - c.shown) * (1.0 - (-dt / RUNS).exp()) as f32;
            let look = gave || k.is_multiple_of(TURNS);
            c.age < STAYS + CLOSES && !(look && terrain.world().find(reg, c.key).is_none())
        });
        if self.all.len() != before {
            self.meshed = None;
        }
    }

    /// What to draw of them round `eye`, and where, if that's another than
    /// before: those on faces towards +X, +Y and +Z, and on the others, each
    /// lifted off its own way.
    pub fn meshes(&mut self, eye: DVec3) -> Option<[(DVec3, SectionMesh); 2]> {
        let open = self.all.iter().map(Cracked::open).sum();
        let same = |m: &(usize, DVec3)| m.0 == open && (open == 0 || m.1.distance(eye) < 100.0);
        if self.meshed.as_ref().is_some_and(same) {
            return None;
        }
        self.meshed = Some((open, eye));
        let corner = eye.floor().as_i64vec3() - 511;
        Some([OFF, -OFF].map(|off| {
            let mut mesh = SectionMesh::default();
            let side = (off < 0.0) as usize;
            for c in &self.all {
                let on = |s: &&Strip| s.face % 2 == side;
                for s in c.strips[..c.open()].iter().filter(on) {
                    let at = (s.at - corner).as_ivec3();
                    if at.min_element() < 0 || at.max_element() > 1000 {
                        continue;
                    }
                    mesh.quads.push(Quad {
                        pos: pack_pos(at.to_array()),
                        size: s.size.0 as u32 | (s.size.1 as u32) << 10 | (s.face as u32) << 20,
                        colour: c.dark as u32,
                    });
                }
            }
            (corner.as_dvec3() + off, mesh)
        }))
    }
}

/// What a crack in that colour is: dark, but pale in what's dark itself.
fn dark_on(c: u16) -> u16 {
    let of = colour::COLOURS.get(c as usize);
    if of.is_some_and(|c| c.rgb.iter().all(|&v| v < 75)) {
        colour::DARK_GREY.0
    } else {
        colour::BLACK.0
    }
}

/// The cracks that run over `b`'s open faces from where it was struck.
fn run(terrain: &Terrain, b: &Brick, struck: DVec3) -> Vec<Strip> {
    let Some(shape) = terrain.registry().get(b.kind.shape) else {
        return Vec::new();
    };
    let all = shape.placed_bounds(b.orient).to_world(b.pos);
    let mut out = Vec::new();
    // (Not from under it: nobody looks there.)
    for (face, dir) in Dir::ALL.into_iter().enumerate() {
        if dir == Dir::NegY {
            continue;
        }
        let axis = face / 2;
        let normal = DVec3::AXES[axis] * if face % 2 == 0 { 1.0 } else { -1.0 };
        // Whether this place on it is in the open, and flat.
        let open = |p: DVec3| {
            let hit = terrain.raycast_firm(p + normal * 3.0, -normal, 4.0);
            hit.is_some_and(|(o, _, t)| o.key() == b.key() && (t - 3.0).abs() < 0.2)
        };
        for s in across(face, &all, struck) {
            let mut mid = s.at.as_dvec3();
            mid[(axis + 1) % 3] += 0.5 * s.size.0 as f64;
            mid[(axis + 2) % 3] += 0.5 * s.size.1 as f64;
            if open(mid) {
                out.push(s);
            } else if s.from == 0.0 {
                // Covered where it begins: so is the rest, mostly.
                break;
            }
        }
    }
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// Cracks over a face of `all` through the place nearest `struck`: one jagged
/// line, slanting, with a fork on each side of it some way out. (Never arms
/// that turn off all round the middle: with bricks' right angles that makes
/// signs nobody wants on their wall.)
fn across(face: usize, all: &WorldBox, struck: DVec3) -> Vec<Strip> {
    let axis = face / 2;
    let (mut u, mut v) = ((axis + 1) % 3, (axis + 2) % 3);
    let (lo, hi) = (all.min, all.max);
    let mut seed = hash3(0xc7ac, lo.x + face as i64, lo.y, lo.z);
    let mut next = |n: i64| {
        seed = seed
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        ((seed >> 33) % n as u64) as i64
    };
    let mut from = I64Vec3::ZERO;
    from[axis] = if face.is_multiple_of(2) {
        hi[axis]
    } else {
        lo[axis]
    };
    for k in [u, v] {
        // (Not right at its edge.)
        let wide = hi[k] - lo[k];
        let edge = (wide / 4).min(5);
        let own = (struck[k].round() as i64).clamp(lo[k], hi[k]) + next(5) - 2;
        from[k] = own.clamp(lo[k] + edge, hi[k] - edge - 1);
    }
    // It runs mostly the way the face is longer.
    if hi[v] - lo[v] > hi[u] - lo[u] {
        (u, v) = (v, u);
    }
    let long = (hi[u] - lo[u]).clamp(8, 48);
    let slant = if next(2) == 0 { 1 } else { -1 };
    let mut out = Vec::new();
    // Lines yet to run: from where, which way, and how far out that is.
    let mut lines = vec![(from, 1, slant, 0), (from, -1, -slant, 0)];
    while let Some((mut at, du, dv, start)) = lines.pop() {
        let mut gone = start;
        let forks = 5 + next(5);
        let mut forked = start > 0;
        while gone < long {
            // On a bit, and aside a bit; now and then back.
            let aside = if next(4) == 0 { -dv } else { dv };
            for (k, step) in [(u, du * (2 + next(3))), (v, aside * (1 + next(2)))] {
                let to = (at[k] + step).clamp(lo[k], hi[k] - 1);
                let far = (to - at[k]).abs() + 1;
                let mut corner = at;
                corner[k] = at[k].min(to);
                out.push(Strip {
                    face,
                    at: corner,
                    size: if k == (axis + 1) % 3 {
                        (far, 1)
                    } else {
                        (1, far)
                    },
                    from: (gone as f32 / long as f32).min(1.0) * 0.95,
                });
                at[k] = to;
                gone += step.abs();
            }
            if at[u] == lo[u] || at[u] == hi[u] - 1 {
                break;
            }
            if !forked && gone >= forks {
                forked = true;
                lines.push((at, du, -dv, gone));
            }
        }
    }
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cracks_run_out_over_a_face_and_stay_on_it() {
        let all = WorldBox {
            min: I64Vec3::new(1000, -40, 60),
            max: I64Vec3::new(1040, -28, 80),
        };
        for face in 0..6 {
            let strips = across(face, &all, DVec3::new(1012.0, -30.0, 95.0));
            assert!(strips.len() >= 5, "{}", strips.len());
            assert_eq!(strips, across(face, &all, DVec3::new(1012.0, -30.0, 95.0)));
            for s in &strips {
                let axis = face / 2;
                let mut end = s.at;
                end[(axis + 1) % 3] += s.size.0;
                end[(axis + 2) % 3] += s.size.1;
                let on = s.at.cmpge(all.min).all() && end.cmple(all.max).all();
                assert!(on && (0.0..1.0).contains(&s.from), "{s:?}");
            }
            assert!(strips.iter().any(|s| s.from > 0.3));
        }
    }
    /// Right angles all turning one way round a middle make signs nobody
    /// wants to find on their wall.
    #[test]
    fn no_more_than_two_cracks_leave_from_where_it_was_struck() {
        for n in 0..500 {
            let min = I64Vec3::new(20 * n, 12 * (n % 9), 0);
            let max = min + I64Vec3::new(20, 12, 20);
            let all = WorldBox { min, max };
            let struck = (all.min + 7).as_dvec3();
            for face in 0..6 {
                let strips = across(face, &all, struck);
                let begin = strips.iter().filter(|s| s.from == 0.0).count();
                // (Each goes on a bit and aside a bit at once.)
                assert!(begin <= 4, "{begin}");
            }
        }
    }
}
