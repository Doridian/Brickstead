//! Driving (§5.5): boarding a seat, the machinery that runs while someone
//! does, and getting off.

use std::collections::HashSet;

use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::protocol::{self, ServerMsg, WireBrick};
use brickstead_common::section::BrickFlags;
use brickstead_common::world::Brick;
use brickstead_common::{connect, kinetic};
use glam::{DVec3, I64Vec3, IVec3};

use crate::Server;
use crate::physics::{self};

pub(crate) struct Driving {
    /// The driving client's id.
    pub client: u32,
    /// The seat they drive from (one of its `bricks`).
    pub seat: Brick,
}

/// How far from a seat a player may board it (units).
pub(crate) const BOARD_REACH: f64 = 800.0;
pub(crate) use brickstead_common::craft::MAX_VEHICLE_BRICKS;

/// How a vehicle's `machine` drives its wheels and propellers now, from
/// its `centre`, facing `forward` (both in its own frame). A propeller
/// turning the way its motors run forwards pushes up, if it stands up, or
/// the way its seat faces, if it lies along that; backwards, the other
/// way; and stopped, it holds still along its axis.
pub(crate) fn drives(
    machine: &brickstead_common::machine::Machine,
    centre: DVec3,
    forward: DVec3,
) -> physics::Drive {
    let turning = machine.turning();
    let wheels = kinetic::wheels_of(&turning)
        .into_iter()
        .map(|w| physics::WheelDrive {
            at: w.centre - centre,
            axis: w.axis,
            radius: w.radius,
            width: w.width,
            speed: w.driven.then_some(w.speed),
            torque: w.torque,
        })
        .collect();
    let mut propellers: Vec<_> = kinetic::propellers_of(&turning)
        .into_iter()
        .map(|p| {
            // Its blades are pitched to push up (standing up) or forwards
            // (lying along the seat's facing) as it turns with its motors
            // running forwards; the other way, the other way.
            let axis = if p.axis.y.abs() > 0.7 {
                DVec3::Y
            } else if p.axis.dot(forward).abs() > 0.7 {
                forward
            } else {
                p.axis
            };
            let dir = if p.full == 0.0 || p.speed == 0.0 {
                0.0
            } else {
                (p.speed * p.full).signum()
            };
            physics::PropDrive {
                at: p.centre - centre,
                axis,
                push: physics::THRUST * p.full.abs() * (p.radius as f32 / 30.0).powi(2),
                dir,
                radius: p.radius,
                level: if p.full == 0.0 { 0.0 } else { p.speed / p.full },
            }
        })
        .collect();
    // A jet standing on its tail holds it up as a rotor does; the rest push.
    let (lifts, jets): (Vec<_>, Vec<_>) =
        (kinetic::jets_of(&turning).into_iter()).partition(|j| j.front.y > 0.7);
    propellers.extend(lifts.into_iter().map(|j| physics::PropDrive {
        at: j.centre - centre,
        axis: DVec3::Y,
        push: if j.powered { physics::JET_PUSH } else { 0.0 },
        dir: j.level.signum() * (j.level != 0.0) as u8 as f32,
        radius: 0.0,
        level: j.level,
    }));
    let jets = jets.into_iter().map(|j| physics::JetDrive {
        at: j.centre - centre,
        front: j.front,
        level: j.level,
    });
    physics::Drive {
        wheels,
        propellers,
        jets: jets.collect(),
        ..physics::Drive::default()
    }
}

/// Which way `input` moves the stick between a pilot's knees: Space pulls
/// up, Shift pushes down.
fn stick(input: &brickstead_common::power::Input) -> f32 {
    use brickstead_common::power::Key;
    let held = |k: Key| (input.keys & k.bit() != 0) as u8 as f32;
    held(Key::SPACE) - held(Key::SHIFT)
}

impl Server {
    /// Whether client `i` already drives something, or can't drive (not
    /// said hello or where they are, or dead). Returns their eye otherwise.
    pub(crate) fn may_drive(&self, i: usize) -> Option<DVec3> {
        let c = &self.clients[i];
        let (Some(_), Some(eye), true) = (c.player, c.pos, self.alive(i)) else {
            return None;
        };
        let id = c.id;
        let driving = self
            .constructs
            .iter()
            .any(|k| k.ride.as_ref().is_some_and(|r| r.client == id));
        (!driving).then_some(eye)
    }

    /// Client `i` wants to drive from `seat`: lift the seat and every
    /// brick joined to it (short of anchors) out of the world as a
    /// construct they drive. (An overturned one is only set upright.)
    pub(crate) fn board(&mut self, i: usize, seat: WireBrick) {
        let Some(eye) = self.may_drive(i) else {
            return;
        };
        let Some(seat) = seat
            .brick(&self.reg)
            .filter(|s| self.reg.get(s.kind.shape).is_some_and(|s| s.is_seat()))
        else {
            return;
        };
        let reach = self.reach(&seat);
        let mid = (reach.min + reach.max).as_dvec3() / 2.0;
        if mid.distance(eye) > BOARD_REACH {
            return;
        }
        self.load_around(reach);
        // (As it is there, not as they say it is.)
        let there = self.world.find(&self.reg, seat.key());
        let Some(seat) = there.and_then(|r| self.world.get(r)) else {
            return;
        };
        let seat = Brick {
            flags: BrickFlags::default(),
            ..seat
        };

        // Everything joined to the seat short of the world's own bricks:
        // what rests on the ground (as a vehicle set down with G does)
        // comes too.
        let mut bricks = vec![seat];
        let mut seen = HashSet::from([seat.key()]);
        let mut k = 0;
        while k < bricks.len() {
            let b = bricks[k];
            k += 1;
            let reach = self.reach(&b);
            self.load_around(reach);
            for n in connect::connected(&self.reg, &self.world, &b) {
                if n.flags.contains(BrickFlags::NATURAL) || !seen.insert(n.key()) {
                    continue;
                }
                bricks.push(n);
                if bricks.len() > MAX_VEHICLE_BRICKS {
                    self.clients[i].send(ServerMsg::Chat(format!(
                        "too big to drive: more than {MAX_VEHICLE_BRICKS} bricks"
                    )));
                    return;
                }
            }
        }
        if self.lift_upright(i, &bricks, &seat) {
            return;
        }
        let k = self.lift_out(bricks, None);
        self.drive(i, k, seat);
    }

    /// Client `i` wants to drive construct `id` from its brick `seat` (as
    /// the construct was spawned), or, if it's overturned, to have it upright.
    pub(crate) fn board_construct(&mut self, i: usize, id: u32, seat: WireBrick) {
        let Some(eye) = self.may_drive(i) else {
            return;
        };
        let Some(k) = self.constructs.iter().position(|c| c.id == id) else {
            return;
        };
        let c = &self.constructs[k];
        let Some(key) = seat.key(&self.reg) else {
            return;
        };
        let Some(seat) = c.bricks.iter().find(|b| b.key() == key).copied() else {
            return;
        };
        let is_seat = self.reg.get(seat.kind.shape).is_some_and(|s| s.is_seat());
        if let Some(ride) = c.ride.as_ref().filter(|_| is_seat) {
            // (There may be a seat free, but only one can drive.)
            let who = (self.clients.iter())
                .find(|o| o.id == ride.client)
                .map_or("someone", |o| &o.name);
            let say = format!("{who} is driving it: stand on it to come along");
            self.clients[i].send(ServerMsg::Chat(say));
            return;
        }
        if c.rotor.is_some()
            || !is_seat
            || self.distance_to(c.body, eye) > BOARD_REACH
            || c.bricks.len() > MAX_VEHICLE_BRICKS
        {
            return;
        }
        if self.set_upright(i, k, &seat) {
            return;
        }
        self.take_berth(k);
        self.drive(i, k, seat);
    }

    /// How far `eye` is from a body's bounds, in units.
    pub(crate) fn distance_to(&self, body: physics::BodyId, eye: DVec3) -> f64 {
        let b = self.physics.bounds(body);
        eye.clamp(b.min.as_dvec3(), b.max.as_dvec3()).distance(eye)
    }

    /// Client `i` drives construct `k` from its `seat`.
    pub(crate) fn drive(&mut self, i: usize, k: usize, seat: Brick) {
        let id = self.clients[i].id;
        let sit = (self.reg.get(seat.kind.shape)).and_then(|s| s.sitting(&seat));
        let Some(sit) = sit else {
            return;
        };
        let forward = seat.orient.apply(IVec3::NEG_Z).as_dvec3();
        let day = self.day();
        let c = &mut self.constructs[k];
        let (lo, hi) = c
            .bricks
            .iter()
            .filter_map(|b| {
                Some(
                    self.reg
                        .get(b.kind.shape)?
                        .placed_bounds(b.orient)
                        .to_world(b.pos),
                )
            })
            .fold((I64Vec3::MAX, I64Vec3::MIN), |(lo, hi), w| {
                (lo.min(w.min), hi.max(w.max))
            });
        let centre = c.centre.as_dvec3();
        let inset = UNITS_PER_STUD as f64 / 2.0;
        let (lo, hi) = (lo.as_dvec3() + inset, hi.as_dvec3() - inset);
        let corners = [(lo.x, lo.z), (hi.x, lo.z), (lo.x, hi.z), (hi.x, hi.z)]
            .map(|(x, z)| DVec3::new(x, lo.y, z) - centre)
            .to_vec();
        // Its own machinery runs while it's driven: key sensors read the
        // pilot's keys, motors run as they're wired, and its wheels and
        // propellers drive it (§5.5).
        c.assemble(&self.reg, self.ticks);
        c.rest(self.ticks, day);
        let machine = c.machine.as_mut().expect("just put together");
        machine.crew(true);
        let driven = drives(machine, centre, forward);
        // Those standing up over holes in its floor blow air under it, and the
        // others lift it.
        let mut cushion = physics::Cushion::of(&self.reg, &c.bricks, c.centre, &driven.propellers);
        let mut others = driven.propellers.clone();
        if let Some(c) = &mut cushion {
            // (As they'd blow run as fast as they go.)
            others.iter_mut().for_each(|p| p.level = 1.0);
            c.take_fans(&mut others);
        }
        let carried = cushion.as_ref().map(|c| c.carries());
        let lift: f32 = (others.iter())
            .filter(|p| p.axis.y.abs() > 0.7)
            .map(|p| p.push)
            .sum();
        let any_driven = driven.wheels.iter().any(|w| w.speed.is_some())
            || driven.propellers.iter().any(|p| p.push > 0.0)
            || !driven.jets.is_empty();
        let jets = !driven.jets.is_empty();
        let has_keys = machine.has_keys();
        let drive = physics::Drive {
            corners,
            cushion,
            wing: crate::wings::area(&self.reg, &c.bricks),
            ..driven
        };
        let takeoff = physics::takeoff(drive.wing, self.physics.weight(c.body));
        c.ride = Some(Driving { client: id, seat });
        c.input = Default::default();
        c.crumb = None;
        c.asleep = false;
        self.physics.wake(c.body);
        let weight = self.physics.weight(c.body);
        // (What hangs on its propellers has their motors turn all the time.)
        let here = self.physics.weighs(c.body);
        machine.hang(drive.flies(here) && carried.is_none());
        self.physics.drive(c.body, drive, forward);
        let say = if let Some(most) = carried.filter(|c| *c < weight) {
            Some(format!(
                "its fans carry only {:.0}% of its weight: more or faster ones, a wider floor, or a skirt all round it",
                100.0 * most / weight
            ))
        } else if lift > 0.0 && lift < here {
            Some(format!(
                "its propellers lift only {:.0}% of its weight: more, bigger or faster ones",
                100.0 * lift / here
            ))
        } else if !any_driven {
            Some(
                "nothing aboard drives it: a powered motor has to turn its wheels or propellers"
                    .into(),
            )
        } else if !has_keys {
            Some("no key sensors aboard: its motors run on their own; wire key sensors to them to steer".into())
        } else if jets && lift == 0.0 {
            Some(if takeoff < 0.8 * physics::JET_SPEED {
                format!("from {takeoff:.0} m/s its wings carry it: Space goes up, Shift down")
            } else {
                "its wings are too small to carry it: they're what's flat and thin about it".into()
            })
        } else {
            None
        };
        if let Some(text) = say {
            self.clients[i].send(ServerMsg::Chat(text));
        }
        let ride = protocol::Ride {
            id: c.id,
            seat: (sit - centre).to_array(),
            forward: forward.to_array(),
        };
        log::info!(
            "player {id} drives construct {} ({} bricks)",
            c.id,
            c.bricks.len()
        );
        self.clients[i].send(ServerMsg::Riding(Some(ride)));
        self.light_up(k);
    }

    /// One gate delay on for the machinery of every driven construct, with
    /// its pilot's keys: what it drives changes as its motors do.
    pub(crate) fn run_machines(&mut self) {
        let day = self.day();
        for k in 0..self.constructs.len() {
            let c = &mut self.constructs[k];
            let Some(m) = c.machine.as_mut().filter(|_| c.ride.is_some()) else {
                continue;
            };
            c.rested = self.ticks;
            self.physics.steer(c.body, stick(&c.input));
            if m.step(&c.input, day) {
                let forward = self.physics.forward(c.body).unwrap_or(DVec3::NEG_Z);
                let now = drives(m, c.centre.as_dvec3(), forward);
                self.physics.redrive(c.body, now);
                self.light_up(k);
            }
        }
    }

    /// Tell players which of construct `k`'s lamps, pipes and fibres are lit
    /// (those its machine lights, or none if it has none) and how full its
    /// batteries look, if that changed.
    pub(crate) fn light_up(&mut self, k: usize) {
        let c = &mut self.constructs[k];
        let mut lit: Vec<([i64; 3], i8)> = c
            .machine
            .as_ref()
            .map(|m| {
                m.lit()
                    .into_iter()
                    .map(|(p, l)| (p.to_array(), l))
                    .collect()
            })
            .unwrap_or_default();
        lit.sort_unstable();
        let levels = c.levels_now();
        let mut looks: Vec<([i64; 3], u32)> = c
            .machine
            .as_ref()
            .map(|m| {
                m.looks()
                    .into_iter()
                    .filter(|(_, l)| l.0 != 0)
                    .map(|(p, l)| (p.to_array(), l.0))
                    .collect()
            })
            .unwrap_or_default();
        looks.extend(&c.still.looks);
        looks.sort_unstable();
        let lamps = c.machine.as_ref().map(|m| m.lamps()).unwrap_or_default();
        let mut lamps: Vec<[i64; 3]> = lamps.into_iter().map(|p| p.to_array()).collect();
        lamps.sort_unstable();
        let crewed = c.ride.is_some();
        let same = (&lit, &levels, &looks) == (&c.lit, &c.levels, &c.looks);
        if same && (&lamps, crewed) == (&c.lamps, c.crewed) {
            return;
        }
        (c.lamps, c.crewed) = (lamps, crewed);
        c.lit = lit;
        c.levels = levels;
        c.looks = looks;
        let msg = c.lit_msg();
        for client in &mut self.clients {
            if client.player.is_some() && !client.gone {
                client.send(msg.clone());
            }
        }
    }

    /// Client `id` stops driving, if they were: their vehicle coasts and
    /// lands like anything else.
    pub(crate) fn release(&mut self, id: u32) {
        let day = self.day();
        for k in 0..self.constructs.len() {
            let c = &mut self.constructs[k];
            if c.ride.as_ref().is_some_and(|r| r.client == id) {
                c.ride = None;
                c.tended = self.ticks;
                c.fills = c.fills_now();
                c.input = Default::default();
                // (Its panels and lamps go on, `parked.rs`.)
                if c.still.wired {
                    if let Some(m) = &mut c.machine {
                        m.crew(false);
                    }
                    c.rest(self.ticks, day);
                } else {
                    c.machine = None;
                }
                self.physics.release(c.body);
                self.light_up(k);
            }
        }
        if let Some(client) = self.clients.iter_mut().find(|c| c.id == id && !c.gone) {
            client.send(ServerMsg::Riding(None));
        }
    }
}
