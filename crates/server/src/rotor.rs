//! Turning structures (§5.5): what's built on a turntable's front turns
//! round with it while it turns, as a construct the server moves, and is
//! set back into the world, exactly, at a quarter turn once it stops.
//! What's on a servo's front turns to the angle the servo is set to and
//! is held there while it has power; set back to 0, it's set down where
//! it was. A servo that loses power lets it settle as a turntable does.

use std::collections::HashSet;
use std::f64::consts::FRAC_PI_2;

use glam::{DQuat, DVec3, I64Vec3, IVec3};
use superbrick_common::connect;
use superbrick_common::kinetic::{KineticKind, SERVO_TURNS, TURNTABLE_RATIO, Turning};
use superbrick_common::lattice::WorldBox;
use superbrick_common::orientation::Orientation;
use superbrick_common::protocol::{EditOp, ServerMsg, WireBrick};
use superbrick_common::world::Brick;

use crate::Server;
use crate::TICK_HZ;
use crate::driving::MAX_VEHICLE_BRICKS;

/// A construct turning on a turntable.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rotor {
    /// The turntable's brick's `pos`.
    pub hub: I64Vec3,
    /// A point on the axis, in the middle of the turntable's front: it
    /// turns about the line through it along `axis` (0 x, 1 y, 2 z).
    pub pivot: I64Vec3,
    pub axis: u8,
    /// How far it has turned, radians by the right-hand rule.
    pub angle: f64,
    /// How fast it turned last (rad/s): stopping, it carries on that way
    /// to the next quarter turn.
    pub last: f32,
}

/// How long a turntable that can't turn what's on it (it's held by
/// something else too, or there's nothing) waits to look again, in ticks.
const RETRY_TICKS: u64 = TICK_HZ as u64;

/// How fast a structure finishes its quarter turn after its turntable
/// stops, at least (rad/s).
const SETTLE_SPEED: f64 = 0.4;

impl Rotor {
    pub fn axis_vec(&self) -> DVec3 {
        let mut v = DVec3::ZERO;
        v[self.axis as usize] = 1.0;
        v
    }

    /// Where the construct's centre is, and how it's turned, at `angle`:
    /// turned about the axis from where it came loose.
    pub fn pose(&self, centre: I64Vec3, angle: f64) -> (DVec3, DQuat) {
        let rot = DQuat::from_axis_angle(self.axis_vec(), angle);
        let p = self.pivot.as_dvec3();
        (p + rot * (centre.as_dvec3() - p), rot)
    }
}

impl Server {
    /// Start turning what's on each turntable that's begun to turn, move
    /// each turning structure on, and set down those whose turntable has
    /// stopped once they reach a quarter turn.
    pub(crate) fn turn_rotors(&mut self) {
        let mut tables: Vec<(I64Vec3, Turning)> = self
            .grid
            .turntables()
            .iter()
            .map(|(&p, &t)| (p, t))
            .collect();
        // Servos set away from where they were built.
        tables.extend(
            self.grid
                .servos()
                .iter()
                .filter(|(_, s)| s.1.abs() > 1e-6)
                .map(|(&p, s)| (p, s.0)),
        );
        for (pos, t) in tables {
            let carried = self
                .constructs
                .iter()
                .any(|c| c.rotor.is_some_and(|r| r.hub == pos));
            let waiting = self.stuck.get(&pos).is_some_and(|&t| self.ticks < t);
            if !carried && !waiting && !self.start_rotor(pos, t) {
                self.stuck.insert(pos, self.ticks + RETRY_TICKS);
            }
        }
        let dt = 1.0 / TICK_HZ as f64;
        let mut k = 0;
        while k < self.constructs.len() {
            let Some(mut r) = self.constructs[k].rotor else {
                k += 1;
                continue;
            };
            // A servo with power: on towards where it's set, and held
            // there; back where it was built, set down.
            if let Some(&(_, target)) = self.grid.servos().get(&r.hub) {
                let speed = std::f64::consts::TAU * SERVO_TURNS as f64;
                let d = target - r.angle;
                if d.abs() <= speed * dt {
                    r.angle = target;
                    if target.abs() <= 1e-6 {
                        r.angle = 0.0;
                        self.constructs[k].rotor = Some(r);
                        if self.set_down(k) {
                            continue;
                        }
                    }
                } else {
                    r.angle += (speed * dt).copysign(d);
                    r.last = speed.copysign(d) as f32;
                }
                let c = &mut self.constructs[k];
                c.rotor = Some(r);
                let (at, rot) = r.pose(c.centre, r.angle);
                self.physics.move_to(c.body, at, rot);
                c.asleep = false;
                k += 1;
                continue;
            }
            let w = self.grid.spinning().get(&r.hub).copied().unwrap_or(0.0) / TURNTABLE_RATIO;
            let quarter = |a: f64, up: bool| {
                let q = a / FRAC_PI_2;
                // A whisker either way still counts as there.
                if up {
                    (q - 1e-6).ceil() * FRAC_PI_2
                } else {
                    (q + 1e-6).floor() * FRAC_PI_2
                }
            };
            if w != 0.0 {
                r.angle += w as f64 * dt;
                r.last = w;
            } else {
                let up = r.last >= 0.0;
                let target = quarter(r.angle, up);
                let step = (r.last.abs() as f64).max(SETTLE_SPEED) * dt;
                if (target - r.angle).abs() <= step {
                    r.angle = target;
                    self.constructs[k].rotor = Some(r);
                    if self.set_down(k) {
                        continue;
                    }
                    // Something's in the way there: on to the next.
                    let r = self.constructs[k].rotor.as_mut().expect("still turning");
                    r.angle += if up { 1e-3 } else { -1e-3 };
                    k += 1;
                    continue;
                }
                r.angle += step.copysign(target - r.angle);
            }
            let c = &mut self.constructs[k];
            c.rotor = Some(r);
            let (at, rot) = r.pose(c.centre, r.angle);
            self.physics.move_to(c.body, at, rot);
            c.asleep = false;
            k += 1;
        }
    }

    /// Lift what's built on the front of turntable `pos` out as a turning
    /// construct. Returns false if it can't turn: nothing's on it, or it's
    /// held by something besides the turntable (or is too big).
    fn start_rotor(&mut self, pos: I64Vec3, t: Turning) -> bool {
        let a = t.axis as usize;
        // Its front, and the slab just beyond it.
        let front = if t.sign > 0 { t.hi } else { t.lo };
        let mut pivot = I64Vec3::ZERO;
        pivot[a] = front;
        pivot[(a + 1) % 3] = t.line[0];
        pivot[(a + 2) % 3] = t.line[1];
        let half = superbrick_common::kinetic::MODULE as i64 / 2;
        let mut slab = WorldBox {
            min: pivot - half,
            max: pivot + half,
        };
        if t.sign > 0 {
            slab.min[a] = front;
            slab.max[a] = front + 1;
        } else {
            slab.min[a] = front - 1;
            slab.max[a] = front;
        }
        self.load_around(slab);
        let mut hub = None;

        let around = WorldBox {
            min: slab.min - 2 * half,
            max: slab.max + 2 * half,
        };
        self.world.query(&self.reg, around, |_, b| {
            if b.pos == pos
                && self
                    .reg
                    .get(b.kind.shape)
                    .and_then(|s| s.kinetic)
                    .is_some_and(|k| matches!(k.kind, KineticKind::Turntable | KineticKind::Servo))
            {
                hub = Some(b);
            }
        });
        let Some(hub) = hub else {
            return false;
        };
        let touches = |boxes: &[WorldBox]| {
            boxes
                .iter()
                .any(|x| x.min.cmplt(slab.max).all() && x.max.cmpgt(slab.min).all())
        };
        let seeds: Vec<Brick> = connect::connected(&self.reg, &self.world, &hub)
            .into_iter()
            .filter(|b| touches(&self.boxes_of(b)))
            .collect();
        if seeds.is_empty() {
            return false;
        }
        // All that's joined to them, short of the turntable: none of it
        // may be held by anything else.
        let mut seen = HashSet::from([hub.key()]);
        let mut bricks = Vec::new();
        let mut todo = Vec::new();
        for b in seeds {
            if seen.insert(b.key()) {
                todo.push(b);
            }
        }
        while let Some(b) = todo.pop() {
            if b.flags.anchors() || bricks.len() >= MAX_VEHICLE_BRICKS {
                return false;
            }
            bricks.push(b);
            let reach = self.reach(&b);
            self.load_around(reach);
            for n in connect::connected(&self.reg, &self.world, &b) {
                if seen.insert(n.key()) {
                    todo.push(n);
                }
            }
        }
        let k = self.lift_out(bricks, None);
        let c = &mut self.constructs[k];
        self.physics.set_kinematic(c.body);
        c.rotor = Some(Rotor {
            hub: pos,
            pivot,
            axis: t.axis,
            angle: 0.0,
            last: 0.0,
        });
        log::debug!("construct {} turns on the turntable at {pos}", c.id);
        true
    }

    /// Set turning construct `k` back into the world as it is now, at a
    /// quarter turn, exactly. Returns false (leaving it be) if it would
    /// overlap something there.
    fn set_down(&mut self, k: usize) -> bool {
        let c = &self.constructs[k];
        let r = c.rotor.expect("a turning construct");
        let quarters = (r.angle / FRAC_PI_2).round() as i64;
        let turn = Orientation::nearest(DQuat::from_axis_angle(
            r.axis_vec(),
            quarters as f64 * FRAC_PI_2,
        ));
        let reg = &self.reg;
        let offset = |b: &Brick| {
            reg.get(b.kind.shape)
                .map_or(IVec3::ZERO, |s| s.placement_offset(b.orient))
                .as_i64vec3()
        };
        let turned: Vec<Brick> = c
            .bricks
            .iter()
            .map(|b| {
                let moved = Brick {
                    orient: b.orient.then(turn),
                    flags: Default::default(),
                    ..*b
                };
                let rel = turn.apply((b.pos + offset(b) - r.pivot).as_ivec3());
                Brick {
                    pos: r.pivot + rel.as_i64vec3() - offset(&moved),
                    ..moved
                }
            })
            .collect();
        for b in &turned {
            let reach = self.reach(b);
            self.load_around(reach);
            if self.in_the_way(b) {
                return false;
            }
        }
        let c = self.constructs.remove(k);
        self.physics.remove_body(c.body);
        let cables: Vec<superbrick_common::cable::Cable> = c
            .cables
            .iter()
            .map(|k| {
                k.moved(
                    |p| r.pivot + turn.apply((p - r.pivot).as_ivec3()).as_i64vec3(),
                    |d| turn.apply_dir(d),
                )
            })
            .collect();
        // Its batteries keep their charge where they're set down.
        let fills = c.fills_now();
        for (old, new) in c.bricks.iter().zip(&turned) {
            if let Some(&f) = fills.get(&old.pos) {
                self.grid.put_fill(new.pos, f);
            }
        }
        let mut placed = Vec::new();
        for b in turned {
            self.flatten(&b);
            match self.world.place(&self.reg, b) {
                Ok(at) => {
                    placed.push(b);
                    let (section, from_version) = self.touched(at.section);
                    self.broadcast_edit(
                        section,
                        from_version,
                        EditOp::Place(WireBrick::new(&b)),
                        None,
                    );
                }
                Err(err) => log::warn!("turning construct {} brick lost: {err:?}", c.id),
            }
        }
        self.put_cables(&cables);
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone {
                id: c.id,
                landed: None,
            });
        }
        self.constructs_unsaved = true;
        log::debug!(
            "construct {} set down, {quarters} quarter turns round",
            c.id
        );
        // If its turntable went while it turned, it's held by nothing.
        for group in connect::unsupported(&self.reg, &self.world, &placed) {
            self.lift_out(group, None);
        }
        true
    }
}
