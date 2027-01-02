//! Loose constructs: their bricks as spawned and where they are now, meshed,
//! aimed at and walked into.

use super::*;
use crate::tools::light::{Shines, Source};

/// A construct as the client knows it, for aiming at.
pub(super) struct Loose {
    pub world: World,
    /// How many bricks there are in it.
    pub bricks: usize,
    /// And how many sections it's in.
    pub sections: usize,
    /// What's on aboard it, as the server says.
    pub said: Arc<made::Said>,
    /// The cables between its bricks.
    pub cables: Arc<[Cable]>,
    /// Where someone in each of its seats sits, as it was built.
    pub seats: Vec<DVec3>,
    /// How far (units) from its centre it reaches.
    pub reach: f64,
    /// What it's tied up with.
    pub ropes: Vec<Mooring>,
    pub centre: glam::DVec3,
    pub offset: glam::DVec3,
    pub rot: glam::DQuat,
    /// Its jets that are running: where their nozzles are, as it was built,
    /// and which way what comes out goes.
    pub jets: Vec<(DVec3, DVec3)>,
    /// Its wheels' middles, as it was built, and how big they are.
    pub wheels: Vec<(DVec3, f64)>,
    /// The beams its lamps throw, and what the others light about it.
    pub beams: Vec<brickstead_common::beam::Beam>,
    pub lamps: Vec<lamps::Lamps>,
    /// Whether the server's said where it is since.
    pub told: bool,
    /// The how-manieth to come it is: ids come again.
    pub nth: u64,
    /// Whether it's been meshed, and is being so now.
    pub shown: bool,
    pub making: bool,
}

impl Terrain {
    /// Construct `id`, just come loose, of `bricks` and `cables`.
    pub(super) fn spawn(
        &mut self,
        id: u32,
        bricks: Vec<WireBrick>,
        centre: [i64; 3],
        cables: Vec<Cable>,
    ) {
        let reg = &self.ctx.reg;
        let mut world = World::new();
        let all: Vec<_> = bricks.iter().filter_map(|w| w.brick(reg)).collect();
        for &b in &all {
            let _ = world.place(reg, b);
        }
        // Its cables, drawn with it.
        for c in &cables {
            world.add_cable(c);
        }
        let centre = glam::I64Vec3::from_array(centre).as_dvec3();
        self.came += 1;
        self.constructs.insert(
            id,
            Loose {
                sections: world.sections().count(),
                world,
                bricks: all.len(),
                said: Default::default(),
                cables: cables.into(),
                seats: (all.iter())
                    .filter_map(|b| reg.get(b.kind.shape)?.sitting(b))
                    .collect(),
                reach: (all.iter())
                    .filter_map(|b| {
                        let w = reg.get(b.kind.shape)?.placed_bounds(b.orient);
                        let w = w.to_world(b.pos);
                        let (lo, hi) = (w.min.as_dvec3(), w.max.as_dvec3());
                        Some((hi - centre).abs().max((lo - centre).abs()).length())
                    })
                    .fold(0.0, f64::max),
                ropes: Vec::new(),
                centre,
                offset: glam::DVec3::ZERO,
                rot: glam::DQuat::IDENTITY,
                jets: Vec::new(),
                wheels: Vec::new(),
                beams: Vec::new(),
                lamps: Vec::new(),
                told: false,
                nth: self.came,
                shown: false,
                making: false,
            },
        );
        // Shown once it's meshed, and the sections it came out of are without
        // it.
        let around = all.iter().fold(None, |b: Option<WorldBox>, x| {
            let p = WorldBox {
                min: x.pos,
                max: x.pos + 1,
            };
            Some(b.map_or(p, |b| WorldBox {
                min: b.min.min(p.min),
                max: b.max.max(p.max),
            }))
        });
        self.fresh.insert(id);
        if !self.hold(id, around, 0.0) {
            self.hold_for(id, Set::default(), 0.0);
        }
        if let Some(h) = self.holds.iter_mut().rfind(|h| h.ids.contains(&id)) {
            h.unmade.insert(id);
        }
        self.mesh_construct(id);
    }

    /// The server says construct `id` is at `offset`, turned by `rot`.
    pub(super) fn moved(&mut self, id: u32, offset: DVec3, rot: glam::DQuat) {
        let Some(c) = self.constructs.get_mut(&id) else {
            return;
        };
        (c.offset, c.rot) = (offset, rot);
        let first = !std::mem::replace(&mut c.told, true);
        // It's a way from where it was built, so didn't come loose there (it's
        // a piece of another, say): it needn't wait for what's meshed there.
        // (What's lifted out and set upright at once may go half its length.)
        if first && offset.length() > 1000.0 {
            for h in self.holds.iter_mut().filter(|h| h.ids.contains(&id)) {
                if h.ids.len() == 1 {
                    h.waiting.clear();
                }
            }
        }
    }

    /// Whether bricks of construct `id` are in the world where it is.
    fn put_back(&self, id: u32) -> bool {
        let Some(c) = self.constructs.get(&id) else {
            return false;
        };
        // (They all are or none is: a few will do, of thousands maybe.)
        const LOOKED_AT: usize = 64;
        let bricks = c.world.sections().flat_map(|(pos, section)| {
            let origin = pos.origin();
            (section.iter()).map(move |(_, b)| (origin + b.pos.get().as_i64vec3(), b.kind))
        });
        bricks.take(LOOKED_AT).any(|(p, kind)| {
            let at = c.centre + c.offset + c.rot * (p.as_dvec3() - c.centre);
            let at = at.round().as_i64vec3();
            let near = WorldBox {
                min: at - 4,
                max: at + 4,
            };
            let mut there = false;
            (self.world).query(&self.ctx.reg, near, |_, o| there |= o.kind == kind);
            there
        })
    }

    /// Construct `id` is no more: its bricks went into the world at `landed`, if
    /// anywhere.
    pub(super) fn gone(
        &mut self,
        id: u32,
        landed: Option<(DVec3, [f32; 4])>,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        // Where its bricks went: glide there, and go once their
        // sections are meshed with them in.
        let landed = landed.map(|(o, r)| (o, glam::Quat::from_array(r).normalize().as_dquat()));
        // (Or they went nowhere, and there's nothing to wait for: it broke up,
        // or was made anew, and what there is instead is shown at once.)
        let placed = landed.is_some() || self.put_back(id);
        let around = self.constructs.get(&id).filter(|_| placed).and_then(|c| {
            let (offset, rot) = landed.unwrap_or((c.offset, c.rot));
            let mut b: Option<WorldBox> = None;
            for (pos, section) in c.world.sections() {
                for (_, brick) in section.iter() {
                    let p = pos.origin() + brick.pos.get().as_i64vec3();
                    let at = c.centre + offset + rot * (p.as_dvec3() - c.centre);
                    let at = at.round().as_i64vec3();
                    let me = WorldBox {
                        min: at,
                        max: at + 1,
                    };
                    b = Some(b.map_or(me, |b| WorldBox {
                        min: b.min.min(me.min),
                        max: b.max.max(me.max),
                    }));
                }
            }
            b
        });
        self.constructs.remove(&id);
        self.unmade.remove(&id);
        for h in &mut self.holds {
            h.unmade.remove(&id);
        }
        if let Some((offset, rot)) = landed {
            self.out(TerrainEvent::ConstructSettle(id, offset, rot), emit);
        }
        if placed {
            let glide = if landed.is_some() { SETTLE_GLIDE } else { 0.0 };
            self.hold(id, around, glide);
        } else {
            self.hold_for(id, Set::default(), 0.0);
            if let Some(h) = self.holds.last_mut() {
                h.broke = true;
            }
        }
        self.out(TerrainEvent::ConstructGone(id), emit);
    }

    /// Have construct `id` meshed (again), as the server's said since how its
    /// lamps, pipes and the like are.
    pub(super) fn mesh_construct(&mut self, id: u32) {
        self.unmade.insert(id);
    }

    /// Whether all are meshed as they are now.
    #[cfg(test)]
    pub(super) fn all_made(&self) -> bool {
        self.unmade.is_empty() && self.constructs.values().all(|c| !c.making)
    }

    /// Do what `update` does for constructs, till all are meshed.
    #[cfg(test)]
    pub(super) fn make_all(&mut self, emit: &mut impl FnMut(TerrainEvent)) {
        loop {
            while let Some(done) = self.jobs.poll() {
                if let Done::Construct(id, nth, made) = done {
                    self.construct_made(id, nth, *made, emit);
                }
            }
            self.join_broken();
            self.make_constructs();
            self.release(emit);
            if self.all_made() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Hand those to be meshed to jobs, before any land: what's just come
    /// loose is held back till it can be shown.
    pub(super) fn make_constructs(&mut self) {
        // (Each once at a time, and there's always room for a few.)
        let most = 2 * self.jobs.capacity();
        let mut ready: Vec<u32> = (self.unmade.iter().copied())
            .filter(|id| self.constructs.get(id).is_some_and(|c| !c.making))
            .collect();
        // Those not shown at all first, in the order they came.
        ready.sort_unstable_by_key(|id| {
            let c = &self.constructs[id];
            (c.shown, c.nth)
        });
        for id in ready {
            if self.jobs.in_flight() >= most {
                break;
            }
            let Some(c) = self.constructs.get_mut(&id) else {
                continue;
            };
            c.making = true;
            self.unmade.remove(&id);
            let ask = made::Ask {
                world: c.world.clone(),
                said: c.said.clone(),
                cables: c.cables.clone(),
                centre: c.centre,
            };
            self.jobs.submit_first(Job::Construct(id, c.nth, ask));
        }
    }

    /// Construct `id`, the `nth` to come, has been meshed: hand that over.
    pub(super) fn construct_made(
        &mut self,
        id: u32,
        nth: u64,
        made: made::Made,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        // (It may be gone by now, or another be called that.)
        let Some(c) = self.constructs.get_mut(&id).filter(|c| c.nth == nth) else {
            return;
        };
        let centre = c.centre;
        c.making = false;
        let first = !std::mem::replace(&mut c.shown, true);
        (c.jets, c.lamps, c.beams, c.wheels) = (made.jets, made.lamps, made.beams, made.wheels);
        let at = (first && c.told).then_some((c.offset, c.rot));
        let event = TerrainEvent::Construct(
            id,
            (centre, made.bounds),
            made.meshes,
            made.turners,
            made.hull,
        );
        for h in &mut self.holds {
            h.unmade.remove(&id);
        }
        self.out(event, emit);
        // (It's moved since, and only what's there can be.)
        if let Some((offset, rot)) = at {
            self.out(TerrainEvent::ConstructMove(id, offset, rot), emit);
        }
    }

    /// The nearest construct brick along a ray, within `max`: the
    /// construct's id, the brick (where it was as spawned) and the
    /// distance.
    pub fn raycast_constructs(
        &self,
        origin: glam::DVec3,
        dir: glam::DVec3,
        max: f64,
    ) -> Option<(u32, Brick, f64)> {
        let mut best: Option<(u32, Brick, f64)> = None;
        for (&id, c) in &self.constructs {
            let back = c.rot.inverse();
            let o = c.centre + back * (origin - c.centre - c.offset);
            let reach = best.map_or(max, |b| b.2);
            if let Some(hit) = c.world.raycast(&self.ctx.reg, o, back * dir, reach)
                && let Some(brick) = c.world.get(hit.brick)
            {
                best = Some((id, brick, hit.t));
            }
        }
        best
    }

    /// The nearest rope a construct's tied up with along a ray, within
    /// `max`: the construct's id, the rope and the distance.
    pub fn raycast_moorings(&self, eye: DVec3, dir: DVec3, max: f64) -> Option<(u32, Cable, f64)> {
        let mut best: Option<(u32, Cable, f64)> = None;
        for (&id, c) in &self.constructs {
            for m in &c.ropes {
                let a = m.rope.a().as_dvec3();
                let b = c.centre + c.offset + c.rot * (m.rope.b().as_dvec3() - c.centre);
                let pts = m.hangs(Vec3::ZERO, (b - a).as_vec3());
                let reach = m.rope.kind().radius() as f64 + 2.0;
                let max = best.map_or(max, |b| b.2);
                if let Some(t) = crate::cables::along(&pts, eye - a, dir, reach, max) {
                    best = Some((id, m.rope, t));
                }
            }
        }
        best
    }

    /// A copy of construct `id`, as it was built.
    pub fn craft(&self, id: u32) -> Option<brickstead_common::craft::Craft> {
        let c = self.constructs.get(&id)?;
        let bricks: Vec<Brick> = (c.world.sections())
            .flat_map(|(pos, s)| {
                s.iter().map(move |(_, b)| Brick {
                    kind: b.kind,
                    pos: pos.origin() + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                })
            })
            .collect();
        Some(brickstead_common::craft::Craft::new(&bricks, &c.cables))
    }

    /// Every running jet's nozzle, where it is now, and which way what comes
    /// out of it goes.
    pub fn jets(&self) -> impl Iterator<Item = (DVec3, DVec3)> {
        self.constructs.values().flat_map(|c| {
            (c.jets.iter()).map(|&(at, out)| {
                let at = c.centre + c.offset + c.rot * (at - c.centre);
                (at, c.rot * out)
            })
        })
    }

    /// Every construct's wheels: which, where their middle is now, and how big
    /// they are.
    pub fn wheels(&self) -> impl Iterator<Item = ((u32, usize), DVec3, f64)> {
        self.constructs.iter().flat_map(|(&id, c)| {
            c.wheels.iter().enumerate().map(move |(k, &(at, r))| {
                let at = c.centre + c.offset + c.rot * (at - c.centre);
                ((id, k), at, r)
            })
        })
    }

    /// The lights of every construct's lamps, where they are now.
    pub fn lamps(&self) -> impl Iterator<Item = sight::Light> {
        self.constructs.iter().flat_map(|(&id, c)| {
            c.lamps.iter().enumerate().map(move |(i, l)| {
                let at = c.centre + c.offset + c.rot * (l.at - c.centre);
                let lean = l.dir.length();
                let much = l.count.sqrt().min(2.0);
                sight::Light {
                    whose: sight::Whose::Lamp(id, i),
                    shines: Shines {
                        what: Source::Lamp(much as f32, lean.min(1.0) as f32),
                        at,
                        dir: c.rot * l.dir.normalize_or(DVec3::Y),
                    },
                    soon: c.rot * l.dir,
                    by: at,
                }
            })
        })
    }

    /// `lights` as they're to be drawn, and the maps of what they see that
    /// have come since.
    pub fn show_lights(&mut self, lights: &[sight::Light]) -> sight::Drawn {
        let Self {
            sights,
            jobs,
            world,
            ..
        } = self;
        let shown = sights.show(lights, world, |ask| {
            jobs.submit_first(Job::Sight(Box::new(ask)));
        });
        (shown, sights.take_fresh())
    }

    /// Construct `id` is drawn at `offset`, turned by `rot`: on its way to
    /// where the server last had it, and that's where it's to be walked into
    /// and aimed at.
    pub fn drawn_at(&mut self, id: u32, offset: DVec3, rot: glam::DQuat) {
        if let Some(c) = self.constructs.get_mut(&id) {
            (c.offset, c.rot) = (offset, rot);
        }
    }

    /// How far (units) from its centre construct `id` reaches.
    pub fn reach_of(&self, id: u32) -> Option<f64> {
        Some(self.constructs.get(&id)?.reach)
    }

    /// The seat nearest `at`, within `far` (units), of the constructs `free`
    /// says: its construct, and where in that one sits, as it was built.
    pub fn seat_by(&self, at: DVec3, far: f64, free: impl Fn(u32) -> bool) -> Option<(u32, DVec3)> {
        (self.constructs.iter())
            .filter(|(id, c)| !c.seats.is_empty() && free(**id))
            .flat_map(|(&id, c)| c.seats.iter().map(move |&seat| (id, seat)))
            .filter_map(|(id, seat)| {
                let d = self.on_construct(id, seat)?.0.distance(at);
                (d < far).then_some((d, id, seat))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, seat)| (id, seat))
    }

    /// The keys that key sensors aboard construct `id` read, a bit each.
    pub fn keys_read(&self, id: u32) -> u64 {
        use brickstead_common::power::Key;
        let sensor = self.ctx.reg.by_name("key_sensor");
        let bricks = (self.constructs.get(&id).into_iter())
            .flat_map(|c| c.world.sections())
            .flat_map(|(_, s)| s.iter());
        bricks
            .filter(|(_, b)| Some(b.kind.shape) == sensor)
            .fold(0, |all, (_, b)| all | Key::of_state(b.state).bit())
    }

    /// Where a point of construct `id` is now, given as it was built, and
    /// how the construct's turned.
    pub fn on_construct(&self, id: u32, p: DVec3) -> Option<(DVec3, glam::DQuat)> {
        let c = self.constructs.get(&id)?;
        Some((c.centre + c.offset + c.rot * (p - c.centre), c.rot))
    }

    /// What point of construct `id`, as it was built, is at `at` now.
    pub fn of_construct(&self, id: u32, at: DVec3) -> Option<DVec3> {
        let c = self.constructs.get(&id)?;
        Some(c.centre + c.rot.inverse() * (at - c.centre - c.offset))
    }

    /// The bricks of loose constructs meeting `min..max`, each box as the
    /// world box around it as the construct lies now (a turned brick's
    /// box is a little bigger than it), with its construct.
    pub fn construct_boxes(&self, min: DVec3, max: DVec3, mut f: impl FnMut(u32, DVec3, DVec3)) {
        let reg = &self.ctx.reg;
        let around = |points: &mut dyn Iterator<Item = DVec3>| {
            points.fold((DVec3::MAX, DVec3::MIN), |(lo, hi), p| {
                (lo.min(p), hi.max(p))
            })
        };
        let corners = |lo: DVec3, hi: DVec3| {
            (0..8).map(move |k| {
                DVec3::new(
                    if k & 1 == 0 { lo.x } else { hi.x },
                    if k & 2 == 0 { lo.y } else { hi.y },
                    if k & 4 == 0 { lo.z } else { hi.z },
                )
            })
        };
        for (&id, c) in &self.constructs {
            let back = c.rot.inverse();
            let (lo, hi) =
                around(&mut corners(min, max).map(|p| c.centre + back * (p - c.centre - c.offset)));
            let region = WorldBox {
                min: lo.floor().as_i64vec3() - I64Vec3::ONE,
                max: hi.ceil().as_i64vec3() + I64Vec3::ONE,
            };
            c.world.query(reg, region, |_, b| {
                if brickstead_common::colour::is_water(b.kind.colour) {
                    return;
                }
                let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                    return;
                };
                for bx in shape.placed_boxes(b.orient) {
                    let w = bx.to_world(b.pos);
                    let (wlo, whi) = around(
                        &mut corners(w.min.as_dvec3(), w.max.as_dvec3())
                            .map(|p| c.centre + c.offset + c.rot * (p - c.centre)),
                    );
                    if wlo.cmplt(max).all() && min.cmplt(whi).all() {
                        f(id, wlo, whi);
                    }
                }
            });
        }
    }
}
