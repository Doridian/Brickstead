//! Loose constructs as they're drawn: gliding between the server's updates,
//! their wheels, propellers and gears turning, and the ropes that moor them.

use brickstead_common::cable::Mooring;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::protocol::FAR_MOVES;
use brickstead_common::quick::Map;
use glam::{DQuat, DVec3, I64Vec3};

use super::Renderer;
use super::meshes::GpuSection;
use super::world::{GHOST_TURN, World};
use crate::hulls::Hull;
use crate::mesh::SectionMesh;
use crate::terrain::SETTLE_GLIDE;

/// How far (radians, about `axis`) a wheel of radius `r` turns as it rolls
/// `moved` along the ground: where it meets the ground, its rim stays put.
pub(super) fn roll(moved: DVec3, axis: DVec3, r: f64) -> f64 {
    moved.dot(axis.cross(DVec3::Y)) / r
}

/// A loose construct as drawn: its pose, its sections' meshes, and its
/// turning parts.
pub(super) struct Loose {
    pub(super) glide: Glide,
    pub(super) sections: Vec<(SectionPos, GpuSection)>,
    pub(super) parts: Vec<Part>,
    /// The dry room in it, if it has any.
    pub(super) hull: Option<Hull>,
}

/// A construct's turning part, drawn on its own so a wheel can roll.
pub(super) struct Part {
    /// Its mesh's origin, and the point and axis it turns about (all in
    /// the construct's own frame, as built).
    pub(super) origin: DVec3,
    pub(super) pivot: DVec3,
    pub(super) axis: DVec3,
    /// A wheel's radius; other parts stay as they are.
    pub(super) wheel: Option<f64>,
    /// A propeller's speed, and how long its construct has been still.
    pub(super) spin: Option<f32>,
    pub(super) still: f32,
    /// The wheel (or propeller) it's geared to and turns with (an axle,
    /// a motor's shaft, a gear), and how fast per turn of that.
    pub(super) follows: Option<(usize, f64)>,
    pub(super) angle: f64,
    pub(super) mesh: GpuSection,
}

/// A turning part's train and its ratio in it (`Turner::train`).
pub(super) type Train = Option<(I64Vec3, f32)>;

/// Which part each part turns with (`Part::follows`), and how fast per
/// turn of it: a wheel in its train, else a propeller. For each part, its
/// train and ratio in it (as `Turner::train`), and whether it's a wheel
/// and whether a propeller; those turn on their own.
pub(super) fn followers(parts: &[(Train, bool, bool)]) -> Vec<Option<(usize, f64)>> {
    let lead = |train: I64Vec3, wheel: bool| {
        parts
            .iter()
            .position(|&(t, w, p)| t.is_some_and(|t| t.0 == train) && if wheel { w } else { p })
    };
    parts
        .iter()
        .map(|&(train, wheel, propeller)| {
            let (root, ratio) = train?;
            if wheel || propeller {
                return None;
            }
            let j = lead(root, true).or_else(|| lead(root, false))?;
            let (_, by) = parts[j].0?;
            (by != 0.0).then_some((j, (ratio / by) as f64))
        })
        .collect()
}

/// A construct's pose eased between server updates: each update starts a
/// straight glide from where it's drawn to the new pose, taking one
/// server tick, so motion is smooth at the cost of a tick's delay. Where the
/// updates come further apart, or late and then in heaps, it takes as long as
/// they've lately been away, or it would stand and jump.
#[derive(Clone, Copy, Debug)]
pub(super) struct Glide {
    /// The point the construct turns around.
    centre: DVec3,
    /// How far from there it reaches, as built.
    reach: (DVec3, DVec3),
    from: (DVec3, DQuat),
    to: (DVec3, DQuat),
    /// Seconds since the last update, and how long it glides for; eased
    /// in and out (setting down) or straight (following the server).
    t: f64,
    span: f64,
    eased: bool,
    /// Whether the server's said where it is yet, whether it hardly moved by
    /// what it said last, and the longest wait for a word of late (seconds).
    told: bool,
    rests: bool,
    waits: f64,
}

/// What a mooring rope's known by: its ends, as they were tied.
pub type RopeKey = (glam::I64Vec3, glam::I64Vec3);

/// How near (units) mooring ropes are drawn: they're too thin to see
/// further off.
const ROPES_SEEN: f64 = 3000.0;

/// Seconds between server updates.
pub(super) const SERVER_TICK: f64 = 1.0 / 30.0;
/// How much shorter waits are taken to be for each second there are none.
/// (Three words in a hundred 0.23 s late, that has something going evenly
/// drawn standing in 3 % of the frames and else at most 1.2 times as fast as
/// it goes, 0.2 s behind; going by the last wait alone it stood in 18 %, and
/// jumped at eight times its speed.)
const WAITS_LESS: f64 = 0.05;
/// Further than this (units), or turned more (radians), from where it was
/// built by the first word of it, it didn't come loose there: it's there at
/// once.
const ELSEWHERE: (f64, f64) = (50.0, 0.3);
/// Turned further than this (radians) at once it's been set upright.
const SET_UPRIGHT: f64 = 1.0;

impl Glide {
    /// One that turns around `centre`, and fills `bounds` as built.
    pub(super) fn new(centre: DVec3, bounds: WorldBox) -> Self {
        let rest = (DVec3::ZERO, DQuat::IDENTITY);
        Self {
            centre,
            reach: (
                bounds.min.as_dvec3() - centre,
                bounds.max.as_dvec3() - centre,
            ),
            from: rest,
            to: rest,
            t: 0.0,
            span: SERVER_TICK,
            eased: false,
            told: false,
            rests: true,
            waits: 0.0,
        }
    }

    /// How low it reaches at a pose, over its centre as built.
    fn lowest(&self, (at, rot): (DVec3, DQuat)) -> f64 {
        let up = rot.inverse() * DVec3::Y;
        let (a, b) = (self.reach.0 * up, self.reach.1 * up);
        at.y + a.min(b).element_sum()
    }

    /// Offset and rotation as drawn now.
    pub(super) fn now(&self) -> (DVec3, DQuat) {
        let k = (self.t / self.span).min(1.0);
        let k = if self.eased {
            k * k * (3.0 - 2.0 * k)
        } else {
            k
        };
        let mut at = self.from.0.lerp(self.to.0, k);
        let rot = self.from.1.slerp(self.to.1, k);
        if self.eased && k < 1.0 {
            // Over on its edges, not with them through the ground.
            let (a, b) = (self.lowest(self.from), self.lowest(self.to));
            at.y += (a + (b - a) * k - self.lowest((at, rot))).max(0.0);
        }
        (at, rot)
    }

    /// The server says it's at `offset`, turned by `rot`.
    pub(super) fn retarget(&mut self, offset: DVec3, rot: DQuat) {
        let (far, turned) = (offset.distance(self.to.0), self.to.1.angle_between(rot));
        let first = !std::mem::replace(&mut self.told, true);
        if first && (far > ELSEWHERE.0 || turned > ELSEWHERE.1) {
            (self.from, self.to) = ((offset, rot), (offset, rot));
            return;
        }
        if self.eased && self.t < self.span {
            // (It goes on being set upright, to where it's got to since.)
            self.to = (offset, rot);
            return;
        }
        // (There's no word of what doesn't move: that's not a wait.)
        let rested = std::mem::replace(&mut self.rests, far < 0.5 && turned < 0.01);
        self.waits = if rested {
            0.0
        } else if self.t > 2.0 * SERVER_TICK {
            self.waits.max(self.t).min(FAR_MOVES as f64 * SERVER_TICK)
        } else {
            self.waits - self.t * WAITS_LESS
        };
        if turned > SET_UPRIGHT {
            self.glide(offset, rot, SETTLE_GLIDE, true);
        } else {
            self.glide(offset, rot, self.waits.max(SERVER_TICK), false);
        }
    }

    fn glide(&mut self, offset: DVec3, rot: DQuat, span: f64, eased: bool) {
        self.from = self.now();
        self.to = (offset, rot);
        self.t = 0.0;
        self.span = span;
        self.eased = eased;
    }

    /// The middle of what it fills, as drawn now.
    pub(super) fn middle(&self) -> DVec3 {
        self.place(self.centre + (self.reach.0 + self.reach.1) / 2.0)
            .0
    }

    pub(super) fn advance(&mut self, dt: f64) {
        self.t += dt;
    }

    /// Where a mesh whose origin was at `origin` is drawn now, and turned.
    pub(super) fn place(&self, origin: DVec3) -> (DVec3, DQuat) {
        let (offset, rot) = self.now();
        (self.centre + offset + rot * (origin - self.centre), rot)
    }
}

impl World {
    /// The mooring ropes near `eye`, and where their two ends are drawn now
    /// (and how the construct's end is turned).
    pub(super) fn moored_near(
        &self,
        eye: DVec3,
    ) -> impl Iterator<Item = (&Mooring, DVec3, (DVec3, DQuat))> {
        self.moorings
            .iter()
            .filter_map(|(id, ropes)| Some((&self.constructs.get(id)?.glide, ropes)))
            .flat_map(|(glide, ropes)| {
                ropes.iter().map(|m| {
                    let b = glide.place(m.rope.b().as_dvec3());
                    (m, m.rope.a().as_dvec3(), b)
                })
            })
            .filter(move |(_, a, _)| a.distance(eye) < ROPES_SEEN)
    }
}

impl Renderer {
    pub fn add_construct(
        &mut self,
        id: u32,
        (centre, bounds): (DVec3, WorldBox),
        meshes: &[(SectionPos, SectionMesh)],
        turners: &[crate::mesh::Turner],
        hull: Option<Hull>,
    ) {
        self.world.hulls.changed(id);
        let sections = meshes
            .iter()
            .filter(|(_, m)| !m.is_empty())
            .map(|(p, m)| (*p, self.meshes.take_moving(m)))
            .collect();
        // Meshed again (its pipes lit or dark): it carries on from where
        // it's drawn, its turning parts from how far they've turned.
        let old = self.world.constructs.remove(&id);
        let mut parts: Vec<Part> = turners
            .iter()
            .filter(|t| !t.mesh.is_empty())
            .map(|t| Part {
                origin: SectionPos::containing(t.at).origin().as_dvec3(),
                pivot: t.pivot,
                axis: t.axis,
                wheel: t.wheel,
                spin: t.spin,
                still: f32::MAX,
                follows: None,
                angle: 0.0,
                mesh: self.meshes.take_moving(&t.mesh),
            })
            .collect();
        let lines: Vec<_> = parts
            .iter()
            .zip(turners.iter().filter(|t| !t.mesh.is_empty()))
            .map(|(p, t)| (t.train, p.wheel.is_some(), p.spin.is_some()))
            .collect();
        for (p, f) in parts.iter_mut().zip(followers(&lines)) {
            p.follows = f;
        }
        let glide = match old {
            Some(Loose {
                glide,
                parts: before,
                ..
            }) => {
                for p in &mut parts {
                    if let Some(b) = before
                        .iter()
                        .find(|b| b.pivot == p.pivot && b.axis == p.axis)
                    {
                        p.angle = b.angle;
                        p.still = b.still;
                    }
                }
                glide
            }
            None => Glide::new(centre, bounds),
        };
        self.world.constructs.insert(
            id,
            Loose {
                glide,
                sections,
                parts,
                hull,
            },
        );
    }

    /// Glide construct `id` into place where it's set down, over `span`
    /// seconds, easing in and out.
    pub fn settle_construct(&mut self, id: u32, offset: DVec3, rot: DQuat, span: f64) {
        if let Some(c) = self.world.constructs.get_mut(&id) {
            c.glide.glide(offset, rot, span, true);
        }
    }

    pub fn move_construct(&mut self, id: u32, offset: DVec3, rot: DQuat) {
        if let Some(c) = self.world.constructs.get_mut(&id) {
            c.glide.retarget(offset, rot);
        }
    }

    /// Every construct's id, and how far from where it was built and how
    /// turned it's drawn now.
    pub fn constructs_drawn(&self) -> impl Iterator<Item = (u32, DVec3, DQuat)> {
        self.world.constructs.iter().map(|(&id, c)| {
            let (at, rot) = c.glide.place(c.glide.centre);
            (id, at - c.glide.centre, rot)
        })
    }

    /// Every construct's id and where its centre is drawn now.
    pub fn construct_centres(&self) -> Vec<(u32, DVec3)> {
        self.world
            .constructs
            .iter()
            .map(|(&id, c)| (id, c.glide.place(c.glide.centre).0))
            .collect()
    }

    /// Where a point of construct `id` is drawn now, given relative to its
    /// centre in its own frame, and how the construct is turned.
    pub fn construct_point(&self, id: u32, local: DVec3) -> Option<(DVec3, DQuat)> {
        let Loose { glide, .. } = self.world.constructs.get(&id)?;
        Some(glide.place(glide.centre + local))
    }

    /// Whether `p` is in the dry room of a boat, as it's drawn now.
    pub fn in_hull(&self, p: DVec3) -> bool {
        self.world.constructs.values().any(|c| {
            let (Some(hull), centre) = (&c.hull, c.glide.centre) else {
                return false;
            };
            let (offset, rot) = c.glide.now();
            hull.holds(centre + rot.inverse() * (p - centre - offset))
        })
    }

    /// Tell the water where the boats near `eye` are dry inside, as they're
    /// drawn now.
    pub(super) fn show_hulls(&mut self, eye: DVec3) {
        let World {
            constructs, hulls, ..
        } = &mut self.world;
        let all = constructs
            .iter()
            .filter_map(|(&id, c)| Some((id, c.hull.as_ref()?, c.glide.centre, c.glide.now())));
        if let Some((heads, columns)) = hulls.take(all, eye) {
            self.shared
                .set_hulls(&self.queue, &heads, columns.as_deref());
        }
    }

    /// Move falling constructs on toward their latest server offsets.
    pub fn advance(&mut self, dt: f32) {
        if let Some(turn) = &mut self.world.ghost_turn {
            turn.2 += dt as f64;
            if turn.2 >= GHOST_TURN {
                self.world.ghost_turn = None;
            }
        }
        for Loose { glide, parts, .. } in self.world.constructs.values_mut() {
            let before: Vec<DVec3> = parts.iter().map(|p| glide.place(p.pivot).0).collect();
            glide.advance(dt as f64);
            let rot = glide.now().1;
            // A wheel turns as far as it rolls: its rim's speed where it
            // meets the ground is the speed it moves along.
            for (p, from) in parts.iter_mut().zip(before) {
                let moved = glide.place(p.pivot).0 - from;
                if let Some(r) = p.wheel {
                    p.angle += roll(moved, rot * p.axis, r);
                }
                // A propeller turns while its construct is moving (or
                // hanging in the air, never quite still), and a moment
                // after.
                if let Some(w) = p.spin {
                    p.still = if moved.length() > 1e-3 {
                        0.0
                    } else {
                        p.still + dt
                    };
                    if p.still < 1.0 {
                        p.angle += (w * dt) as f64;
                    }
                }
            }
            // Axles, shafts and gears turn with the wheel they're geared to.
            for k in 0..parts.len() {
                if let Some((j, by)) = parts[k].follows {
                    parts[k].angle = (by * parts[j].angle).rem_euclid(std::f64::consts::TAU);
                }
            }
        }
    }

    pub fn remove_construct(&mut self, id: u32) {
        self.world.constructs.remove(&id);
        self.world.moorings.remove(&id);
    }

    /// Construct `id`'s tied up with `ropes`, and no others.
    pub fn moor_construct(&mut self, id: u32, ropes: Vec<Mooring>) {
        if ropes.is_empty() {
            self.world.moorings.remove(&id);
        } else {
            self.world.moorings.insert(id, ropes);
        }
    }

    /// Where each mooring rope near `eye` is tied up, and the space it's in
    /// (with room to swing).
    pub fn ropes_near(&self, eye: DVec3) -> Vec<(RopeKey, WorldBox)> {
        const SWING: f64 = 12.0;
        self.world
            .moored_near(eye)
            .map(|(m, a, (b, _))| {
                let space = WorldBox {
                    min: (a.min(b) - SWING).floor().as_i64vec3(),
                    max: (a.max(b) + SWING).ceil().as_i64vec3(),
                };
                ((m.rope.a(), m.rope.b()), space)
            })
            .collect()
    }

    /// The bricks that are in the way of the mooring ropes about.
    pub fn set_posts(&mut self, posts: Map<RopeKey, Vec<WorldBox>>) {
        self.world.posts = posts;
    }

    /// Mesh the mooring ropes near `eye` as they hang now.
    pub(super) fn hang_ropes(&mut self, eye: DVec3) {
        let origin = eye.floor();
        let mut mesh = SectionMesh::default();
        for (m, a, (b, _)) in self.world.moored_near(eye) {
            let (a, b) = ((a - origin).as_vec3(), (b - origin).as_vec3());
            let posts: Vec<_> = (self
                .world
                .posts
                .get(&(m.rope.a(), m.rope.b()))
                .into_iter()
                .flatten())
            .map(|p| {
                let near = |v: glam::I64Vec3| (v.as_dvec3() - origin).as_vec3();
                (near(p.min), near(p.max))
            })
            .collect();
            crate::cables::mesh_mooring(&mut mesh.cables, m, a, b, &posts);
        }
        self.world.hanging = (!mesh.cables.is_empty()).then(|| (origin, self.meshes.take(&mesh)));
        if self.world.hanging.is_some() && self.world.coil.is_none() {
            let coil = SectionMesh {
                cables: crate::cables::mooring_coil(),
                ..Default::default()
            };
            self.world.coil = Some(self.meshes.take(&coil));
        }
    }
}
