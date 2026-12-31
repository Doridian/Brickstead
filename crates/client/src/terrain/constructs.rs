//! Loose constructs: their bricks as spawned and where they are now, meshed,
//! aimed at and walked into.

use super::*;
use crate::tools::light::{Shines, Source};

/// A construct as the client knows it, for aiming at.
pub(super) struct Loose {
    pub world: World,
    /// Its lamps that are lit, and whether somebody drives it, so that its
    /// motors run.
    pub shining: Set<I64Vec3>,
    pub crewed: bool,
    /// Its light pipes and fibres lit (§5.3), and how many gauge segments
    /// its batteries show (§5.2), as the server says.
    pub lit: Map<I64Vec3, i8>,
    pub levels: Map<I64Vec3, u8>,
    /// How its logic parts look (those not here: at rest).
    pub looks: Map<I64Vec3, u32>,
    /// The cables between its bricks.
    pub cables: Vec<Cable>,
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
}

impl Terrain {
    /// Construct `id`, just come loose, of `bricks` and `cables`.
    pub(super) fn spawn(
        &mut self,
        id: u32,
        bricks: Vec<WireBrick>,
        centre: [i64; 3],
        cables: Vec<Cable>,
        emit: &mut impl FnMut(TerrainEvent),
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
        self.constructs.insert(
            id,
            Loose {
                world,
                shining: Set::default(),
                crewed: false,
                lit: Map::default(),
                levels: Map::default(),
                looks: Map::default(),
                cables,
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
            },
        );
        // Shown once the sections it came out of are meshed without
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
        self.hold(id, around, 0.0);
        self.mesh_construct(id, emit);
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
        if let Some((offset, rot)) = landed {
            self.out(TerrainEvent::ConstructSettle(id, offset, rot), emit);
        }
        self.hold(
            id,
            around,
            if landed.is_some() { SETTLE_GLIDE } else { 0.0 },
        );
        self.out(TerrainEvent::ConstructGone(id), emit);
    }

    /// Mesh construct `id` as it's drawn now (its lamps, pipes and fibres lit and
    /// its batteries as full as the server says; full, new, if it hasn't)
    /// and hand it over.
    pub(super) fn mesh_construct(&mut self, id: u32, emit: &mut impl FnMut(TerrainEvent)) {
        let Some(c) = self.constructs.get(&id) else {
            return;
        };
        let reg = &self.ctx.reg;
        let full = brickstead_common::power::GAUGE;
        let said = crate::power::Said {
            swings: &|_| false,
            roles: self.power.roles(),
            lamp: &|p| c.shining.contains(&p),
            tube: &|_| true,
            pipes: &c.lit,
            level: &|p| Some(c.levels.get(&p).copied().unwrap_or(full)),
            look: &|p| c.looks.get(&p).copied(),
        };
        let mut drawn = World::new();
        for (pos, _) in c.world.sections() {
            let section = c.world.section_arc(pos).expect("listed");
            let section = said.recolour(reg, pos, section);
            drawn.insert_section(pos, section);
        }
        let (heads, beams) = super::beams::of_construct(reg, &drawn);
        let lamps = lamps::of(reg, &drawn, &heads);
        let sections: Vec<SectionPos> = drawn.sections().map(|(pos, _)| pos).collect();
        let meshes = sections
            .iter()
            .map(|&pos| (pos, crate::mesh::mesh_section_with(reg, &drawn, pos, true)))
            .collect();
        let all: Vec<_> = sections
            .iter()
            .filter_map(|&pos| c.world.section(pos).map(|s| (pos, s)))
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
        let fills = (c.levels.iter())
            .map(|(&p, &l)| (p, (l as f32 / full as f32).max(0.01)))
            .collect();
        let mut machine = brickstead_common::machine::Machine::new(reg, &all, &c.cables, &fills);
        machine.carry(|p| c.lit.get(&p).copied().unwrap_or(0));
        machine.crew(c.crewed);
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
        let belts: Vec<_> = (c.cables.iter())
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
        let hull = crate::hulls::of(reg, &c.world);
        let centre = c.centre.as_i64vec3();
        let centre_at = c.centre;
        if let Some(c) = self.constructs.get_mut(&id) {
            (c.jets, c.lamps, c.beams) = (jets, lamps, beams);
            c.wheels = wheels;
        }
        let bounds = bounds.unwrap_or(WorldBox {
            min: centre,
            max: centre,
        });
        let event = TerrainEvent::Construct(id, (centre_at, bounds), meshes, turners, hull);
        match self.holds.iter().rposition(|h| h.ids.contains(&id)) {
            Some(i) => self.holds[i].after.push(event),
            None => emit(event),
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
