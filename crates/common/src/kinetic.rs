//! Rotation (§5.5): motors turn axles, what's on an axle turns with it,
//! and gears whose teeth meet turn each other the other way.
//!
//! Turning parts are built on a module of 20 units (two studs, five
//! plates) in every direction, so they line up however they're turned.
//! Each turns about its shape's local +Z through `pivot`.

use std::collections::HashMap;
use std::f32::consts::TAU;

use glam::{DVec3, I64Vec3, IVec3};

use crate::orientation::Dir;
use crate::shape::ShapeRegistry;
use crate::world::Brick;

/// The grid turning parts are built on, in units.
pub const MODULE: i32 = 20;
/// Turns per second a powered motor drives its output at.
pub const MOTOR_TURNS: f32 = 1.5;
/// Power a motor draws, in watts.
pub const MOTOR_LOAD: f32 = 2.0;

/// What a turning part does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KineticKind {
    /// Drives what's on its output, at its front (local -Z), while it has
    /// power. Its body doesn't turn.
    Motor,
    /// Turns with what's on the same axis: axles, wheels, bearings.
    Shaft,
    /// Turns with its axis, and meshes with gears whose teeth meet it:
    /// its pitch radius, in units.
    Gear(i32),
    /// Turns with its axis, and on a vehicle rolls it along the ground:
    /// its radius, in units.
    Wheel(i32),
    /// Turns with its axis, and with the pulleys belts join it to: its
    /// radius where the belt runs, in units.
    Pulley(i32),
    /// Turns with its axis, and on a vehicle pushes it along its axis
    /// (either way: its blades' pitch follows the pilot): its radius, in
    /// units.
    Propeller(i32),
    /// Turns with its axis, slowly (through a worm drive inside, at
    /// [`TURNTABLE_RATIO`]), and carries round whatever is built on its
    /// front: a turning structure.
    Turntable,
}

/// How many turns of its input a turntable's front makes one turn for.
pub const TURNTABLE_RATIO: f32 = 12.0;

/// A pulley's thickness, in units: the belt runs round its middle.
pub const PULLEY: i32 = 10;

/// A shape's part in rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinetic {
    pub kind: KineticKind,
    /// A point on its axis, which runs along local Z (z is ignored).
    pub pivot: IVec3,
    /// Whether it's drawn turning (not a motor's or bearing's body).
    pub spins: bool,
}

/// A placed turning part, in world terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Turning {
    pub kind: KineticKind,
    /// The world axis it turns about (0 x, 1 y, 2 z), and which way along
    /// it the shape's local +Z points.
    pub axis: u8,
    pub sign: i8,
    /// Where its axis line is: its other two coordinates, in axis order.
    pub line: [i64; 2],
    /// How far it reaches along its axis. A motor reaches only its
    /// output face, so only what's on its front turns with it.
    pub lo: i64,
    pub hi: i64,
}

fn axis_of(d: Dir) -> (u8, i8) {
    let v = d.vec();
    let a = (0..3)
        .find(|&a| v[a] != 0)
        .expect("a direction has an axis");
    (a as u8, v[a].signum() as i8)
}

/// How `brick` turns, if it's a turning part.
pub fn turning(reg: &ShapeRegistry, brick: &Brick) -> Option<Turning> {
    let shape = reg.get(brick.kind.shape)?;
    let k = shape.kinetic?;
    let (axis, sign) = axis_of(brick.orient.apply_dir(Dir::PosZ));
    let a = axis as usize;
    let offset = brick.pos + shape.placement_offset(brick.orient).as_i64vec3();
    let on_axis = |z: i32| {
        offset
            + brick
                .orient
                .apply(IVec3::new(k.pivot.x, k.pivot.y, z))
                .as_i64vec3()
    };
    let p = on_axis(0);
    let line = [p[(a + 1) % 3], p[(a + 2) % 3]];
    let (lo, hi) = if k.kind == KineticKind::Motor {
        (p[a], p[a])
    } else {
        let far = on_axis(shape.bounds.max.z)[a];
        (p[a].min(far), p[a].max(far))
    };
    Some(Turning {
        kind: k.kind,
        axis,
        sign,
        line,
        lo,
        hi,
    })
}

/// Where `brick` is drawn turning about: a point on its axis and the
/// world axis (positive), if it's drawn turning.
pub fn pivot(reg: &ShapeRegistry, brick: &Brick) -> Option<(DVec3, DVec3)> {
    let shape = reg.get(brick.kind.shape)?;
    shape.kinetic.filter(|k| k.spins)?;
    let t = turning(reg, brick)?;
    let a = t.axis as usize;
    let mut p = DVec3::ZERO;
    p[a] = t.lo as f64;
    p[(a + 1) % 3] = t.line[0] as f64;
    p[(a + 2) % 3] = t.line[1] as f64;
    let mut axis = DVec3::ZERO;
    axis[a] = 1.0;
    Some((p, axis))
}

/// The middle of a turning part: on its axis, half way along it.
pub fn centre(t: &Turning) -> I64Vec3 {
    let a = t.axis as usize;
    let mut c = I64Vec3::ZERO;
    c[a] = (t.lo + t.hi).div_euclid(2);
    c[(a + 1) % 3] = t.line[0];
    c[(a + 2) % 3] = t.line[1];
    c
}

/// How fast each of `parts` turns, in radians per second about its world
/// axis (positive by the right-hand rule), given which motors have power.
/// Parts joined to no running motor stand still, and so does everything
/// joined where the turning can't agree: two motors driving one axle
/// opposite ways, or a loop of gears that would have to turn both ways.
/// `belts` join pulleys, by their middles: they turn the same way, the
/// smaller faster.
pub fn solve(
    parts: &[Turning],
    belts: &[(I64Vec3, I64Vec3)],
    powered: impl Fn(usize) -> bool,
) -> Vec<f32> {
    solve_with(parts, belts, |i| powered(i).then_some(1.0))
        .into_iter()
        .map(|w| w.unwrap_or(0.0))
        .collect()
}

/// As [`solve`], with each motor's `drive`: 1 forwards, -1 backwards, 0
/// standing (holding what it's joined to still), None without power (it
/// turns along with the rest). None for the parts joined to no motor at
/// all, which turn freely.
pub fn solve_with(
    parts: &[Turning],
    belts: &[(I64Vec3, I64Vec3)],
    drive: impl Fn(usize) -> Option<f32>,
) -> Vec<Option<f32>> {
    let n = parts.len();
    // Each edge: the other part, and how fast it turns per turn of this.
    let mut edges: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n];
    let mut lines: HashMap<(u8, [i64; 2]), Vec<usize>> = HashMap::new();
    for (i, p) in parts.iter().enumerate() {
        lines.entry((p.axis, p.line)).or_default().push(i);
    }
    // On one axis, touching or overlapping along it: turning together.
    for on in lines.values() {
        for (k, &i) in on.iter().enumerate() {
            for &j in &on[k + 1..] {
                let (a, b) = (&parts[i], &parts[j]);
                if a.lo <= b.hi && b.lo <= a.hi {
                    edges[i].push((j, 1.0));
                    edges[j].push((i, 1.0));
                }
            }
        }
    }
    // Gears side by side whose teeth meet: the other way, by their sizes.
    let gears: Vec<usize> = (0..n)
        .filter(|&i| matches!(parts[i].kind, KineticKind::Gear(_)))
        .collect();
    for (k, &i) in gears.iter().enumerate() {
        for &j in &gears[k + 1..] {
            let (a, b) = (&parts[i], &parts[j]);
            let (KineticKind::Gear(ra), KineticKind::Gear(rb)) = (a.kind, b.kind) else {
                continue;
            };
            if a.axis != b.axis || !(a.lo < b.hi && b.lo < a.hi) {
                continue;
            }
            let d = [a.line[0] - b.line[0], a.line[1] - b.line[1]];
            let reach = (ra + rb) as i64;
            if d[0] * d[0] + d[1] * d[1] == reach * reach {
                edges[i].push((j, -(ra as f32) / rb as f32));
                edges[j].push((i, -(rb as f32) / ra as f32));
            }
        }
    }
    let pulleys: HashMap<I64Vec3, (usize, i32)> = (0..n)
        .filter_map(|i| match parts[i].kind {
            KineticKind::Pulley(r) => Some((centre(&parts[i]), (i, r))),
            _ => None,
        })
        .collect();
    for (a, b) in belts {
        if let (Some(&(i, ra)), Some(&(j, rb))) = (pulleys.get(a), pulleys.get(b))
            && parts[i].axis == parts[j].axis
            && i != j
        {
            edges[i].push((j, ra as f32 / rb as f32));
            edges[j].push((i, rb as f32 / ra as f32));
        }
    }
    let mut out = vec![None; n];
    let mut rel: Vec<Option<f32>> = vec![None; n];
    for root in 0..n {
        if rel[root].is_some() {
            continue;
        }
        // Each part's turning relative to the root's.
        rel[root] = Some(1.0);
        let mut members = vec![root];
        let mut stack = vec![root];
        let mut jammed = false;
        while let Some(i) = stack.pop() {
            let r = rel[i].expect("visited");
            for &(j, k) in &edges[i] {
                match rel[j] {
                    None => {
                        rel[j] = Some(r * k);
                        members.push(j);
                        stack.push(j);
                    }
                    Some(rj) => jammed |= (rj - r * k).abs() > 1e-4 * rj.abs().max(1.0),
                }
            }
        }
        // What the motors ask of the root: a standing one holds it still.
        let mut speed: Option<f32> = None;
        let mut motored = false;
        for &i in &members {
            let p = &parts[i];
            if p.kind == KineticKind::Motor {
                motored = true;
                let Some(d) = drive(i) else { continue };
                let want = d * p.sign as f32 * TAU * MOTOR_TURNS / rel[i].expect("visited");
                match speed {
                    None => speed = Some(want),
                    Some(s) => jammed |= (s - want).abs() > 1e-4 * s.abs().max(1.0),
                }
            }
        }
        if motored {
            let s = if jammed { 0.0 } else { speed.unwrap_or(0.0) };
            for &i in &members {
                out[i] = Some(s * rel[i].expect("visited"));
            }
        }
    }
    out
}

/// A vehicle's wheel: its centre and radius, and how fast it's driven
/// (radians per second about its axis, by the right-hand rule; 0 if no
/// motor turns it), with its axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub centre: DVec3,
    pub radius: f64,
    pub axis: DVec3,
    pub speed: f32,
    /// Whether a motor is joined to it (else it turns freely), and how
    /// fast it turns with every motor running forwards.
    pub driven: bool,
    pub full: f32,
}

/// A vehicle's propeller: where its middle is, its radius and axis, and
/// how fast it's driven (radians per second; 0 if no motor turns it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Propeller {
    pub centre: DVec3,
    pub radius: f64,
    pub axis: DVec3,
    pub speed: f32,
    /// How fast it turns with every motor running forwards.
    pub full: f32,
}

/// The wheels among a vehicle's turning parts, as a
/// [`Machine`](crate::machine::Machine) turns them.
pub fn wheels_of(turning: &[(Turning, Option<f32>, f32)]) -> Vec<Wheel> {
    turning
        .iter()
        .filter_map(|&(t, speed, full)| {
            let KineticKind::Wheel(r) = t.kind else {
                return None;
            };
            let (centre, axis) = middle(&t);
            Some(Wheel {
                centre,
                radius: r as f64,
                axis,
                speed: speed.unwrap_or(0.0),
                driven: speed.is_some(),
                full,
            })
        })
        .collect()
}

/// The propellers among a vehicle's turning parts, as [`wheels_of`].
pub fn propellers_of(turning: &[(Turning, Option<f32>, f32)]) -> Vec<Propeller> {
    turning
        .iter()
        .filter_map(|&(t, speed, full)| {
            let KineticKind::Propeller(r) = t.kind else {
                return None;
            };
            let (centre, axis) = middle(&t);
            Some(Propeller {
                centre,
                radius: r as f64,
                axis,
                speed: speed.unwrap_or(0.0),
                full,
            })
        })
        .collect()
}

/// The wheels among `bricks` (a vehicle's, in world units), and how fast
/// its motors drive them with no keys held: a motor runs if its power
/// network has a panel or battery (taken here to be charged).
pub fn wheels(reg: &ShapeRegistry, bricks: &[Brick]) -> Vec<Wheel> {
    wheels_of(&charged(reg, bricks).turning())
}

/// The propellers among `bricks`, as [`wheels`] finds wheels.
pub fn propellers(reg: &ShapeRegistry, bricks: &[Brick]) -> Vec<Propeller> {
    propellers_of(&charged(reg, bricks).turning())
}

/// The machinery among `bricks` with every battery full.
fn charged(reg: &ShapeRegistry, bricks: &[Brick]) -> crate::machine::Machine {
    let full = bricks.iter().map(|b| (b.pos, 1.0)).collect();
    crate::machine::Machine::new(reg, bricks, &[], &full)
}

/// A turning part's middle, and its world axis (positive).
fn middle(t: &Turning) -> (DVec3, DVec3) {
    let a = t.axis as usize;
    let mut centre = DVec3::ZERO;
    centre[a] = (t.lo + t.hi) as f64 / 2.0;
    centre[(a + 1) % 3] = t.line[0] as f64;
    centre[(a + 2) % 3] = t.line[1] as f64;
    let mut axis = DVec3::ZERO;
    axis[a] = 1.0;
    (centre, axis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: KineticKind, axis: u8, line: [i64; 2], lo: i64, hi: i64) -> Turning {
        Turning {
            kind,
            axis,
            sign: 1,
            line,
            lo,
            hi,
        }
    }

    /// A motor turns the axle on its front, the small gear on that, and
    /// the large gear beside it a third as fast the other way; a gear
    /// off to the side, and one diagonal, stay still.
    #[test]
    fn motors_turn_axles_and_gears_mesh() {
        let x = 0;
        let parts = [
            part(KineticKind::Motor, x, [10, 10], 0, 0),
            part(KineticKind::Shaft, x, [10, 10], 0, 40),
            part(KineticKind::Gear(10), x, [10, 10], 40, 60),
            part(KineticKind::Gear(30), x, [50, 10], 40, 60),
            part(KineticKind::Gear(10), x, [10, 40], 40, 60),
            part(KineticKind::Gear(10), x, [30, 30], 40, 60),
        ];
        let w = solve(&parts, &[], |_| true);
        let m = TAU * MOTOR_TURNS;
        assert!((w[0] - m).abs() < 1e-4);
        assert_eq!(w[1], w[0]);
        assert_eq!(w[2], w[0]);
        assert!((w[3] + m / 3.0).abs() < 1e-4, "{}", w[3]);
        assert_eq!(w[4], 0.0);
        assert_eq!(w[5], 0.0);
        // Without power, nothing turns.
        assert!(solve(&parts, &[], |_| false).iter().all(|&w| w == 0.0));
    }

    /// Two motors driving one axle from either end turn opposite ways
    /// along it: jammed. Facing the same way, they agree.
    #[test]
    fn disagreeing_motors_jam() {
        let mut a = part(KineticKind::Motor, 2, [0, 0], 0, 0);
        let shaft = part(KineticKind::Shaft, 2, [0, 0], 0, 80);
        let mut b = part(KineticKind::Motor, 2, [0, 0], 80, 80);
        b.sign = -1;
        assert!(
            solve(&[a, shaft, b], &[], |_| true)
                .iter()
                .all(|&w| w == 0.0)
        );
        a.sign = -1;
        b.sign = -1;
        let w = solve(&[a, shaft, b], &[], |_| true);
        assert!(w.iter().all(|&w| w < 0.0));
    }

    /// Four small gears in a square each mesh with two: an even loop,
    /// which turns. Two shafts joined by two gear pairs of different
    /// ratios would have to turn at two speeds at once: jammed.
    #[test]
    fn gear_loops_turn_or_jam() {
        let g = |r, line, lo| part(KineticKind::Gear(r), 1, line, lo, lo + 20);
        let motor = part(KineticKind::Motor, 1, [0, 0], 0, 0);
        let square = [
            motor,
            g(10, [0, 0], 0),
            g(10, [20, 0], 0),
            g(10, [20, 20], 0),
            g(10, [0, 20], 0),
        ];
        let w = solve(&square, &[], |_| true);
        assert!(w.iter().all(|&w| w != 0.0));
        assert!(w[1] * w[2] < 0.0 && w[1] * w[3] > 0.0);
        // Small then large on one shaft; large then small on the next.
        let crossed = [
            motor,
            g(10, [0, 0], 0),
            g(30, [0, 0], 20),
            g(30, [40, 0], 0),
            g(10, [40, 0], 20),
        ];
        assert!(solve(&crossed, &[], |_| true).iter().all(|&w| w == 0.0));
        // Small with large, then large with small, the same way round:
        // the ratios agree, so it turns.
        let geared = [motor, g(10, [0, 0], 0), g(30, [40, 0], 0)];
        let w = solve(&geared, &[], |_| true);
        assert!((w[2] + w[1] / 3.0).abs() < 1e-4);
    }

    /// Real pieces: a motor, an axle on its front, a small gear on that
    /// and a large gear beside it, all fitting together in a world, with
    /// axle ends meeting.
    #[test]
    fn placed_pieces_line_up() {
        use crate::shape::{BrickKind, Colour};
        use crate::world::World;
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let brick = |name: &str, pos: [i64; 3]| Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: Colour(0),
            },
            pos: I64Vec3::from_array(pos),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        let bricks = [
            brick("motor", [0, 0, 0]),
            brick("axle_2", [0, 0, -40]),
            brick("gear_small", [0, 0, -60]),
            brick("gear_large", [20, -20, -60]),
        ];
        for b in bricks {
            world
                .place(&reg, b)
                .unwrap_or_else(|e| panic!("{b:?}: {e:?}"));
        }
        let parts: Vec<Turning> = bricks.iter().map(|b| turning(&reg, b).unwrap()).collect();
        let w = solve(&parts, &[], |_| true);
        assert!(w.iter().all(|&w| w != 0.0), "{parts:?} {w:?}");
        assert!((w[3] + w[2] / 3.0).abs() < 1e-4);
        assert_eq!(
            crate::connect::connected(&reg, &world, &bricks[1]).len(),
            2,
            "the axle holds the motor and the gear"
        );
        assert!(pivot(&reg, &bricks[0]).is_none());
        let (p, axis) = pivot(&reg, &bricks[3]).unwrap();
        assert_eq!((p, axis), (DVec3::new(50.0, 10.0, -60.0), DVec3::Z));
    }

    /// A belt turns the pulley it runs to the same way, by the ratio of
    /// their sizes; one to a pulley that isn't there does nothing.
    #[test]
    fn belts_turn_pulleys_the_same_way() {
        let z = 2;
        let parts = [
            part(KineticKind::Motor, z, [0, 0], 0, 0),
            part(KineticKind::Pulley(10), z, [0, 0], 0, 10),
            part(KineticKind::Pulley(20), z, [0, 100], 0, 10),
            part(KineticKind::Pulley(20), z, [100, 0], 0, 10),
        ];
        let belts = [
            (I64Vec3::new(0, 0, 5), I64Vec3::new(0, 100, 5)),
            (I64Vec3::new(0, 0, 5), I64Vec3::new(100, 0, 6)),
        ];
        let w = solve(&parts, &belts, |_| true);
        let m = TAU * MOTOR_TURNS;
        assert!((w[1] - m).abs() < 1e-4);
        assert!((w[2] - m / 2.0).abs() < 1e-4, "{w:?}");
        assert_eq!(w[3], 0.0, "that belt's end misses it");
    }

    /// A motor turns a propeller on its axle; a turntable on a motor
    /// turns at the motor's speed (its front's slower turning is the
    /// server's business).
    #[test]
    fn motors_turn_propellers_and_turntables() {
        use crate::colour;
        use crate::shape::{BrickKind, Colour};
        let reg = ShapeRegistry::builtin();
        let brick = |name: &str, c: Colour, pos: [i64; 3]| Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: c,
            },
            pos: I64Vec3::from_array(pos),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        let craft = [
            brick("plate_4x4", colour::COPPER, [0, -4, 0]),
            brick("wire_connector", colour::BLACK, [20, 0, 0]),
            brick("solar_panel_2x2", colour::BLACK, [20, 0, 20]),
            brick("motor", colour::BLACK, [0, 0, 0]),
            brick("axle_1", colour::BLACK, [0, 0, -20]),
            brick("propeller", colour::BLACK, [-20, -20, -30]),
        ];
        let p = propellers(&reg, &craft);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].speed.abs() > 1.0, "{p:?}");
        assert_eq!((p[0].axis, p[0].radius), (DVec3::Z, 30.0));
        assert_eq!(p[0].centre, DVec3::new(10.0, 10.0, -25.0));
        // A turntable on the motor's front.
        let motor = brick("motor", colour::BLACK, [0, 0, 0]);
        let table = brick("turntable", colour::BLACK, [0, 0, -20]);
        let parts: Vec<Turning> = [motor, table]
            .iter()
            .map(|b| turning(&reg, b).unwrap())
            .collect();
        assert_eq!(parts[1].kind, KineticKind::Turntable);
        let w = solve(&parts, &[], |_| true);
        assert!(w[1] != 0.0 && w[1] == w[0], "{w:?}");
    }

    #[test]
    fn a_powered_motor_drives_its_wheel() {
        use crate::colour;
        use crate::shape::{BrickKind, Colour};
        let reg = ShapeRegistry::builtin();
        let brick = |name: &str, c: Colour, pos: [i64; 3]| Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: c,
            },
            pos: I64Vec3::from_array(pos),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        let car = [
            brick("plate_4x4", colour::COPPER, [0, -4, 0]),
            brick("motor", colour::BLACK, [0, 0, 0]),
            brick("axle_2", colour::BLACK, [0, 0, -40]),
            brick("wheel", colour::BLACK, [-20, -20, -60]),
        ];
        let w = wheels(&reg, &car);
        assert_eq!(w.len(), 1, "{w:?}");
        assert_eq!(w[0].speed, 0.0, "nothing powers the motor");
        let mut touching = car.to_vec();
        touching.push(brick("solar_panel_2x2", colour::BLACK, [20, 0, 0]));
        let w = wheels(&reg, &touching);
        assert_eq!(w[0].speed, 0.0, "a motor takes power only through a connector");
        assert_eq!(w[0].axis, DVec3::Z);
        assert_eq!(w[0].radius, 30.0);
        assert_eq!(w[0].centre, DVec3::new(10.0, 10.0, -50.0));
        let mut powered = car.to_vec();
        powered.push(brick("wire_connector", colour::BLACK, [20, 0, 0]));
        powered.push(brick("solar_panel_2x2", colour::BLACK, [20, 0, 20]));
        let w = wheels(&reg, &powered);
        assert!(w[0].speed.abs() > 1.0, "{w:?}");
    }
}
