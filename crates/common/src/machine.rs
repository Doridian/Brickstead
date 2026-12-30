//! A vehicle's own machinery (§5.3, §5.5): the power, logic, lamps and
//! turning parts among its bricks and the fibres strung between them. Key
//! sensors read the pilot's keys; motors run as their inputs say, and turn
//! its wheels and propellers.
//!
//! Its power networks store and spend energy as the world's do (§5.2):
//! its batteries start as full as they were, its panels charge them as
//! the sun shines, and its motors, lamps and logic draw while they're on.
//!
//! With nobody aboard its motors and jets are off, whatever is wired to
//! them, and no key is held. Its lamps stay as its logic has them, and draw
//! as ever; the logic only does along with them, or whatever has a switch
//! would be flat in a day or two. As nothing else happens to it then, that
//! can be worked out for any time gone by at once ([`Machine::rest`]).

use std::collections::HashMap;

use glam::I64Vec3;

use crate::cable::{Cable, CableKind};
use crate::kinetic::{self, KineticKind, Turning};
use crate::power::{self, Circuit, Flow, Part, Role, Roles};
use crate::shape::ShapeRegistry;
use crate::sunlight::{self, Point};
use crate::world::{Brick, World};

pub struct Machine {
    parts: Vec<Part>,
    circuit: Circuit,
    signals: Vec<f32>,
    /// Whether each part reaches a panel or battery, through the relays
    /// carrying power now.
    live: Vec<bool>,
    /// Each part's power network (as if every relay carried power), and
    /// each network's energy.
    of: Vec<usize>,
    flows: Vec<Flow>,
    /// Its batteries, by part.
    batteries: Vec<usize>,
    /// The time of day energy was last worked out to.
    last: Option<f64>,
    /// The turning parts, by part index.
    turning: Vec<(usize, Turning)>,
    belts: Vec<(I64Vec3, I64Vec3)>,
    /// How far its bricks were moved onto the cells' grid.
    shift: I64Vec3,
    /// Its solar panels: each one's part, what it makes in full sun, and
    /// its studs, those under something of the vehicle's own shaded.
    panels: Vec<(usize, f32, Vec<Point>)>,
    /// What the pilot held, and whether it was day, at the last step.
    input: power::Input,
    day: bool,
    /// Whether somebody drives it (as it is till it's told otherwise).
    crewed: bool,
    /// Whether it hangs on what its motors turn, which so never stand; and
    /// the motors of propellers that stand up, and jets that do.
    hangs: bool,
    lifters: Vec<usize>,
    /// Its lamps, each with the light pipes that switch it, if any do.
    lamps: Vec<(usize, Vec<usize>)>,
}

/// How many gate delays what nobody drives is given to come to rest in: what
/// takes longer likely never does.
const SETTLES: usize = 32;
/// How many days [`Machine::rest`] goes through slot by slot at most.
const DAYS: usize = 64;

impl Machine {
    /// The machinery among `bricks` (in world units) and `cables`, with
    /// every signal off and each battery as full as `fills` says (0 to 1,
    /// by its brick's position; full, new, if not there).
    pub fn new(
        reg: &ShapeRegistry,
        bricks: &[Brick],
        cables: &[Cable],
        fills: &HashMap<I64Vec3, f32>,
    ) -> Self {
        // Worked out on the cells' grid: a vehicle that fell to where it
        // was boarded can be anywhere.
        let shift = bricks
            .first()
            .map_or(I64Vec3::ZERO, |b| b.pos.rem_euclid(power::CELL));
        let mut world = World::new();
        for &b in bricks {
            let _ = world.place(
                reg,
                Brick {
                    pos: b.pos - shift,
                    ..b
                },
            );
        }
        let cables: Vec<Cable> = cables
            .iter()
            .map(|c| c.moved(|p| p - shift, |d| d))
            .collect();
        let cables = &cables[..];
        let roles = Roles::new(reg);
        let mut parts: Vec<Part> = world
            .sections()
            .flat_map(|(pos, s)| power::parts(reg, &roles, pos.origin(), s.iter().map(|(_, b)| b)))
            .collect();
        parts.extend(power::cable_parts(cables.iter().copied()));
        // (Its plumbing stands still, and takes no power.)
        parts.retain(|p| !matches!(p.role, Role::Plumb(..) | Role::Hose(_)));
        let panels: Vec<(usize, f32, Vec<Point>)> = parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let Role::Panel(most) = p.role else {
                    return None;
                };
                let mut points: Vec<Point> = sunlight::points(p).collect();
                for (pos, s) in world.sections() {
                    sunlight::shade(reg, pos, s, &mut points);
                }
                Some((i, most, points))
            })
            .collect();
        for (i, most, points) in &panels {
            parts[*i].role = Role::Panel(most * sunlight::open_share(points));
        }
        let circuit = power::circuit(&parts);
        let signals = vec![0.0; circuit.signals];
        let turning: Vec<(usize, Turning)> = parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p.role {
                Role::Turning(t) => Some((i, t)),
                _ => None,
            })
            .collect();
        let belts: Vec<(I64Vec3, I64Vec3)> = cables
            .iter()
            .filter(|c| c.kind() == CableKind::Belt)
            .map(|c| (c.a(), c.b()))
            .collect();
        let (of, nets) = power::networks(&parts, |_| true);
        let batteries: Vec<usize> = (0..parts.len())
            .filter(|&i| matches!(parts[i].role, Role::Battery(_)))
            .collect();
        let mut stored = vec![0.0; nets.len()];
        for &i in &batteries {
            if let Role::Battery(c) = parts[i].role {
                stored[of[i]] += c * fills.get(&(parts[i].pos + shift)).copied().unwrap_or(1.0);
            }
        }
        let flows = nets
            .iter()
            .zip(stored)
            .map(|(n, s)| Flow::new(n, s))
            .collect();
        let switched: HashMap<usize, &Vec<usize>> =
            circuit.lamps.iter().map(|(i, n)| (*i, n)).collect();
        let lamps = (0..parts.len())
            .filter(|&i| parts[i].role == Role::Lamp)
            .map(|i| (i, switched.get(&i).map_or(Vec::new(), |n| (*n).clone())))
            .collect();
        let mut m = Self {
            crewed: true,
            hangs: false,
            lifters: lifters(&turning, &belts),
            lamps,
            live: Vec::new(),
            of,
            flows,
            batteries,
            last: None,
            parts,
            circuit,
            signals,
            turning,
            belts,
            shift,
            panels,
            input: power::Input::default(),
            day: true,
        };
        m.relive();
        m
    }

    /// The studs of its panels with nothing of its own over them, where
    /// they were in the bricks it was made from.
    pub fn skywards(&self) -> Vec<Point> {
        let studs = self.panels.iter().flat_map(|p| &p.2);
        studs
            .filter(|p| !p.shaded)
            .map(|p| Point {
                at: p.at + self.shift,
                shaded: false,
            })
            .collect()
    }

    /// Which of those (in the same order) something in the world is over
    /// now: its panels make as much as they see of the sky.
    pub fn shade(&mut self, studs: &[Point]) {
        let mut studs = studs.iter();
        let mut changed = false;
        for (i, most, points) in &self.panels {
            let own = points.iter().filter(|p| !p.shaded);
            let open = own
                .filter(|_| studs.next().is_some_and(|s| !s.shaded))
                .count();
            let role = Role::Panel(most * open as f32 / points.len().max(1) as f32);
            changed |= self.parts[*i].role != role;
            self.parts[*i].role = role;
        }
        if changed {
            self.resun();
        }
    }

    /// Its panels make something else now.
    fn resun(&mut self) {
        let (_, nets) = power::networks(&self.parts, |_| true);
        for (f, n) in self.flows.iter_mut().zip(&nets) {
            f.panels = n.panels;
        }
        self.relive();
    }

    /// Have its pipes and fibres carry what someone else says they do
    /// (`lit`, by brick position as [`lit`](Self::lit) has it): to draw it
    /// as it runs where that's worked out.
    pub fn carry(&mut self, lit: impl Fn(I64Vec3) -> i8) {
        for (p, net) in self.parts.iter().zip(&self.circuit.fiber) {
            if let Some(n) = *net {
                self.signals[n] = lit(p.pos + self.shift) as f32 / 100.0;
            }
        }
        self.relive();
    }

    fn relive(&mut self) {
        let closed = self.circuit.closed(&self.signals);
        let (of, nets) = power::networks(&self.parts, |i| closed.contains(&i));
        self.live = of
            .iter()
            .map(|&n| nets[n].panels > 0.0 || nets[n].capacity > 0.0)
            .collect();
    }

    /// Have somebody drive it, or nobody.
    pub fn crew(&mut self, crewed: bool) {
        self.crewed = crewed;
    }

    /// Whether it hangs in the air on what its motors turn: then those draw
    /// all they can the whole time, asked to go up or down or not.
    pub fn hang(&mut self, hangs: bool) {
        self.hangs = hangs;
    }

    /// How much of each panel sees the sky (0 to 1, by its brick's
    /// position), to keep while nobody looks.
    pub fn open(&self) -> Vec<(I64Vec3, f32)> {
        let share = |&(i, most, _): &(usize, f32, Vec<Point>)| {
            let Role::Panel(now) = self.parts[i].role else {
                return (self.parts[i].pos + self.shift, 0.0);
            };
            (self.parts[i].pos + self.shift, now / most.max(1e-9))
        };
        self.panels.iter().map(share).collect()
    }

    /// Its panels see as much of the sky as [`open`](Self::open) said.
    pub fn reopen(&mut self, open: &[([i64; 3], f32)]) {
        let known: HashMap<I64Vec3, f32> = (open.iter())
            .map(|&(p, o)| (I64Vec3::from_array(p), o.clamp(0.0, 1.0)))
            .collect();
        for (i, most, _) in &self.panels {
            if let Some(o) = known.get(&(self.parts[*i].pos + self.shift)) {
                self.parts[*i].role = Role::Panel(most * o);
            }
        }
        self.resun();
    }

    /// Whether part `i` has power now.
    fn powered(&self, i: usize) -> bool {
        self.live[i] && self.flows[self.of[i]].on
    }

    /// One gate delay on, at time of day `day`, with the pilot holding
    /// `input`: energy flows since the last, then the logic steps. Returns whether any signal, which
    /// networks have power, or how full their batteries look changed.
    pub fn step(&mut self, input: &power::Input, day: f64) -> bool {
        let from = self.last.unwrap_or(day);
        self.last = Some(day);
        let demand = self.demand();
        let mut changed = false;
        let sun = |d: f64| power::sun(d);
        for (f, d) in self.flows.iter_mut().zip(demand) {
            let was = (f.on, f.gauge());
            f.advance(from, day, d, sun);
            changed |= (f.on, f.gauge()) != was;
        }
        let sunny = is_day(day);
        if (sunny, *input) != (self.day, self.input) {
            (self.day, self.input) = (sunny, *input);
            changed = true;
        }
        self.think() | changed
    }

    /// One gate delay on for its logic alone. Whether any signal changed.
    fn think(&mut self) -> bool {
        let elements = self.circuit.elements.iter();
        let powered: Vec<bool> = elements.map(|e| self.powered(e.part)).collect();
        let next = (self.circuit).step(&self.signals, &powered, self.day, &self.input);
        let changed = next != self.signals;
        if changed {
            self.signals = next;
            self.relive();
        }
        changed
    }

    /// What each network's parts that are on draw.
    fn demand(&self) -> Vec<f32> {
        let nets = self.flows.len();
        if self.crewed {
            let signals = &self.signals;
            let mut out = power::demand(&self.parts, &self.of, nets, &self.circuit, signals);
            if self.hangs {
                // (What they aren't asked to go up or down by holds it there.)
                let drive = self.circuit.motor_drive(signals);
                for &i in &self.lifters {
                    let Role::Turning(t) = self.parts[i].role else {
                        continue;
                    };
                    let most = match t.kind {
                        KineticKind::Jet => kinetic::JET_LOAD,
                        _ => t.motor.power(),
                    };
                    let asked = drive.get(&i).copied().unwrap_or(1.0).abs();
                    out[self.of[i]] += most * (1.0 - asked);
                }
            }
            return out;
        }
        let mut out = vec![0.0; nets];
        for &(i, ref by) in &self.lamps {
            if self.switched_on(by) {
                out[self.of[i]] += power::LAMP;
            }
        }
        // (On a flat network it goes on asking, or that would come on again
        // for want of anything that draws, and at once be flat.)
        let asks = out.iter().zip(&self.flows).map(|(d, f)| *d > 0.0 || !f.on);
        let asks: Vec<bool> = asks.collect();
        for (p, &n) in self.parts.iter().zip(&self.of) {
            if asks[n] && p.role.is_logic() {
                out[n] += power::LOGIC;
            }
        }
        out
    }

    fn switched_on(&self, by: &[usize]) -> bool {
        by.is_empty() || power::level(&self.signals, by) > 0.0
    }

    /// `elapsed` days gone by with nobody aboard, it being `day` now: its
    /// panels charge, its lamps draw, and what's switched by daylight or by
    /// there being power is. Whether its logic is at rest at the end of it
    /// (one that blinks never is).
    pub fn rest(&mut self, elapsed: f64, day: f64) -> bool {
        self.last = Some(day);
        self.input = power::Input::default();
        let mut left = elapsed.max(0.0);
        let mut t = (day - left).rem_euclid(1.0);
        self.day = is_day(t);
        self.settle();
        let mut demand = self.demand();
        // How it was a day ago, and whether a network has gone on or off
        // since.
        let mut before = self.held();
        let mut flipped = false;
        for slot in 1..=DAYS * power::SLOTS {
            if left < 1e-9 {
                break;
            }
            let edge = ((t * power::SLOTS as f64 + 1e-6).floor() + 1.0) / power::SLOTS as f64;
            let dt = (edge - t).min(left);
            let sunny = is_day(t);
            let mut changed = sunny != self.day;
            self.day = sunny;
            for (f, d) in self.flows.iter_mut().zip(&demand) {
                let was = f.on;
                f.advance(t, t + dt, *d, |_| power::sun(t));
                changed |= f.on != was;
                flipped |= f.on != was;
            }
            if changed {
                self.settle();
                demand = self.demand();
            }
            t = (t + dt).rem_euclid(1.0);
            left -= dt;
            if slot % power::SLOTS != 0 {
                continue;
            }
            let now = self.held();
            left -= self.skip(&before, &now, flipped, left);
            (before, flipped) = (self.held(), false);
        }
        self.day = is_day(day);
        self.settle()
    }

    /// How much each of its networks holds, whether it's on, and its signals.
    fn held(&self) -> (Vec<(f32, bool)>, Vec<f32>) {
        let flows = self.flows.iter().map(|f| (f.stored, f.on));
        (flows.collect(), self.signals.clone())
    }

    /// Having gone from `before` to `now` in a day, go on as many whole days
    /// of the `left` as go just like it. How many those are.
    fn skip(
        &mut self,
        before: &(Vec<(f32, bool)>, Vec<f32>),
        now: &(Vec<(f32, bool)>, Vec<f32>),
        flipped: bool,
        left: f64,
    ) -> f64 {
        let alike = (before.0.iter().zip(&now.0)).all(|(a, b)| a.1 == b.1);
        if !alike || before.1 != now.1 {
            return 0.0;
        }
        let gained: Vec<f32> = (before.0.iter().zip(&now.0))
            .map(|(a, b)| b.0 - a.0)
            .collect();
        let mut days = left.floor();
        for (f, &g) in self.flows.iter().zip(&gained) {
            if g.abs() <= 1e-4 * f.capacity {
                continue;
            }
            // (Till it's nearly flat or full, and only if it was neither.)
            let room = if g < 0.0 {
                f.stored
            } else {
                f.capacity - f.stored
            };
            let last = (room / g.abs()).floor() as f64 - 1.0;
            days = days.min(if flipped { 0.0 } else { last });
        }
        let days = days.max(0.0);
        for (f, g) in self.flows.iter_mut().zip(gained) {
            f.stored = (f.stored + g * days as f32).clamp(0.0, f.capacity);
        }
        days
    }

    /// Have its logic come to rest. Whether it did.
    fn settle(&mut self) -> bool {
        (0..SETTLES).any(|_| !self.think())
    }

    /// Its lamps that are lit, by brick position.
    pub fn lamps(&self) -> Vec<I64Vec3> {
        let on = |(i, by): &&(usize, Vec<usize>)| self.powered(*i) && self.switched_on(by);
        let lit = self.lamps.iter().filter(on);
        lit.map(|(i, _)| self.parts[*i].pos + self.shift).collect()
    }

    /// How full each battery is, 0 to 1, by its brick's position: to keep
    /// when it stops.
    pub fn fills(&self) -> Vec<(I64Vec3, f32)> {
        self.batteries
            .iter()
            .map(|&i| {
                (
                    self.parts[i].pos + self.shift,
                    self.flows[self.of[i]].fill(),
                )
            })
            .collect()
    }

    /// How many gauge segments each battery shows, by its brick's position.
    pub fn levels(&self) -> Vec<(I64Vec3, u8)> {
        self.batteries
            .iter()
            .map(|&i| {
                (
                    self.parts[i].pos + self.shift,
                    self.flows[self.of[i]].gauge(),
                )
            })
            .collect()
    }

    /// Its light pipes and fibres carrying a signal now, and at what level
    /// ([`power::level_code`]): by brick position, and a fibre by its
    /// first end, as the bricks and cables it was made from have them.
    pub fn lit(&self) -> Vec<(I64Vec3, i8)> {
        self.parts
            .iter()
            .zip(&self.circuit.fiber)
            .filter_map(|(p, n)| {
                let v = power::level_code(self.signals[(*n)?]);
                (v != 0).then_some((p.pos + self.shift, v))
            })
            .collect()
    }

    /// How its logic parts look now (§5.3), by brick position, as the
    /// bricks it was made from have them.
    pub fn looks(&self) -> Vec<(I64Vec3, crate::shape::PartLook)> {
        self.circuit
            .looks(&self.signals, |i| self.powered(i), self.day, &self.input)
            .into_iter()
            .map(|(i, l)| (self.parts[i].pos + self.shift, l))
            .collect()
    }

    /// Whether any key sensor is aboard.
    pub fn has_keys(&self) -> bool {
        self.circuit
            .elements
            .iter()
            .any(|e| matches!(e.role, Role::Key(..)))
    }

    /// Each turning part, how fast it turns now (radians per second about
    /// its world axis; None if no motor is joined to it, so it turns
    /// freely), how fast with every powered motor running forwards, and
    /// the torque its motors give it at most (newton metres). Of a jet, how
    /// hard it's run instead of how fast it turns.
    pub fn turning(&self) -> Vec<(Turning, Option<f32>, f32, f32)> {
        let parts: Vec<Turning> = self.turning.iter().map(|t| t.1).collect();
        let drive = self.circuit.motor_drive(&self.signals);
        let live = |k: usize| self.crewed && self.powered(self.turning[k].0);
        let run = |k: usize| live(k).then(|| drive.get(&self.turning[k].0).copied().unwrap_or(1.0));
        let mut now = kinetic::solve_with(&parts, &self.belts, run);
        for (k, _) in (parts.iter().enumerate()).filter(|(_, t)| t.kind == KineticKind::Jet) {
            now[k] = run(k);
        }
        let full = kinetic::solve(&parts, &self.belts, live);
        let torque = kinetic::torques(&parts, &self.belts);
        let shift = self.shift;
        parts
            .into_iter()
            .map(|mut t| {
                let a = t.axis as usize;
                t.lo += shift[a];
                t.hi += shift[a];
                t.line[0] += shift[(a + 1) % 3];
                t.line[1] += shift[(a + 2) % 3];
                t
            })
            .zip(now)
            .zip(full)
            .zip(torque)
            .map(|(((t, w), f), q)| (t, w, f, q))
            .collect()
    }
}

/// Which parts turn propellers that stand up, or are jets that do.
fn lifters(turning: &[(usize, Turning)], belts: &[(I64Vec3, I64Vec3)]) -> Vec<usize> {
    let parts: Vec<Turning> = turning.iter().map(|t| t.1).collect();
    let trains = kinetic::train_ratios(&parts, belts);
    let upright = |t: &Turning| t.axis == 1;
    let lifts: Vec<usize> = (parts.iter().zip(&trains))
        .filter(|(t, _)| matches!(t.kind, KineticKind::Propeller(_)) && upright(t))
        .map(|(_, train)| train.0)
        .collect();
    (turning.iter().zip(&trains))
        .filter(|((_, t), train)| match t.kind {
            KineticKind::Motor => lifts.contains(&train.0),
            KineticKind::Jet => upright(t),
            _ => false,
        })
        .map(|((i, _), _)| *i)
        .collect()
}

/// Whether it's day for a daylight sensor.
fn is_day(day: f64) -> bool {
    power::sun(day) > 0.02
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cable::{self, CableKind};
    use crate::colour;
    use crate::orientation::{Dir, Orientation};
    use crate::power::Key;
    use crate::shape::{BrickKind, Colour};

    /// A vehicle's panel makes power while it sees the sky: not under
    /// something of its own, nor once it's driven under something.
    #[test]
    fn panels_aboard_need_the_sky() {
        let reg = ShapeRegistry::builtin();
        let id = Orientation::IDENTITY;
        let mut bricks = vec![
            piece(&reg, "plate_4x4", colour::COPPER, id, [0, 0, 0]),
            piece(&reg, "solar_panel_2x2", colour::DARK_BLUE, id, [0, 4, 0]),
            piece(&reg, "battery_1x1", colour::BLACK, id, [20, 4, 20]),
        ];
        let fill = |m: &mut Machine| {
            m.last = Some(0.4);
            let was = m.fills()[0].1;
            m.step(&power::Input::default(), 0.45);
            m.fills()[0].1 - was
        };
        let empty = HashMap::from([(bricks[2].pos, 0.0)]);
        let mut m = Machine::new(&reg, &bricks, &[], &empty);
        assert!(fill(&mut m) > 0.0, "in the open");
        let mut studs = m.skywards();
        assert_eq!(studs.len(), 4);
        studs.iter_mut().for_each(|s| s.shaded = true);
        m.shade(&studs);
        assert_eq!(fill(&mut m), 0.0, "in a garage");
        studs.iter_mut().for_each(|s| s.shaded = false);
        m.shade(&studs);
        assert!(fill(&mut m) > 0.0, "out again");
        bricks.push(piece(&reg, "brick_2x2", colour::RED, id, [0, 40, 0]));
        let mut m = Machine::new(&reg, &bricks, &[], &empty);
        assert!(m.skywards().is_empty());
        assert_eq!(fill(&mut m), 0.0, "under its own roof");
    }

    /// Every battery among `bricks` full.
    fn full(bricks: &[Brick]) -> HashMap<I64Vec3, f32> {
        bricks.iter().map(|b| (b.pos, 1.0)).collect()
    }

    /// `name` with its lowest corner at `min`.
    fn piece(
        reg: &ShapeRegistry,
        name: &str,
        colour: Colour,
        orient: Orientation,
        min: [i64; 3],
    ) -> Brick {
        // "key_w" and the like: a key sensor set to that key.
        let (shape, state) = reg
            .by_name(name)
            .map(|s| (s, 0))
            .or_else(|| {
                let key = match name {
                    "key_w" => crate::power::Key::W,
                    "key_s" => crate::power::Key::S,
                    _ => return None,
                };
                Some((reg.by_name("key_sensor")?, key.code()))
            })
            .unwrap();
        let lo = reg.get(shape).unwrap().placed_bounds(orient).min;
        Brick {
            kind: BrickKind { shape, colour },
            pos: I64Vec3::from_array(min) - lo.as_i64vec3(),
            orient,
            flags: Default::default(),
            state,
        }
    }

    fn exit(reg: &ShapeRegistry, b: &Brick, d: Dir, k: usize) -> (I64Vec3, Dir) {
        cable::exits(reg, b)
            .unwrap()
            .0
            .into_iter()
            .filter(|e| e.1 == d)
            .nth(k)
            .unwrap()
    }

    fn fiber(a: (I64Vec3, Dir), b: (I64Vec3, Dir)) -> Cable {
        Cable::new(a, b, CableKind::Fiber, colour::WHITE)
    }

    /// The motor's speed, if it's the only one.
    fn motor(m: &Machine) -> Option<f32> {
        m.turning()
            .into_iter()
            .find(|t| t.0.kind == kinetic::KineticKind::Motor)
            .unwrap()
            .1
    }

    /// W, wired by a fibre to a motor's side, runs it forwards; S, set to
    /// -100%, by a light pipe lying between the studs against its other
    /// side, backwards; both (adding up to nothing) or neither, it
    /// stands. Moved anywhere off the grid, it works the same.
    #[test]
    fn keys_run_motors_through_fibres_and_pipes() {
        let reg = ShapeRegistry::builtin();
        let id = Orientation::IDENTITY;
        let grey = colour::DARK_GREY;
        for off in [I64Vec3::ZERO, I64Vec3::new(3, 7, -11)] {
            let at = |b: Brick| Brick {
                pos: b.pos + off,
                ..b
            };
            let m = piece(&reg, "motor", grey, id, [30, 4, 20]);
            let w = piece(&reg, "key_w", grey, id, [0, 4, 20]);
            let bricks: Vec<Brick> = [
                piece(&reg, "plate_8x8", colour::COPPER, id, [0, 0, 0]),
                piece(&reg, "battery_2x2", grey, id, [0, 4, 0]),
                piece(&reg, "wire_connector", grey, id, [50, 4, 20]),
                m,
                w,
                Brick {
                    state: power::key_state(Key::S, -1.0),
                    ..piece(&reg, "key_s", grey, id, [-10, 4, 40])
                },
                piece(
                    &reg,
                    "pipe_1x2",
                    colour::WHITE,
                    Orientation::yaw(1),
                    [10, 4, 45],
                ),
            ]
            .into_iter()
            .map(at)
            .collect();
            let cables = [
                fiber(exit(&reg, &w, Dir::PosY, 0), exit(&reg, &m, Dir::NegX, 0))
                    .moved(|p| p + off, |d| d),
            ];
            let mut machine = Machine::new(&reg, &bricks, &cables, &full(&bricks));
            let full = machine.turning()[0].2;
            assert!(full != 0.0);
            assert_eq!(motor(&machine), Some(0.0), "wired, it waits for a signal");
            for (keys, want) in [
                (Key::W.bit(), full),
                (Key::S.bit(), -full),
                (Key::W.bit() | Key::S.bit(), 0.0),
                (0, 0.0),
            ] {
                machine.step(&power::Input::keys(keys), 0.5);
                assert_eq!(motor(&machine), Some(want), "keys {keys:b}");
            }
        }
    }

    /// A fibre runs from a key sensor into a NOT gate, and from the gate's
    /// output on to a motor: the motor runs until the key is held.
    #[test]
    fn fibres_plug_straight_into_gates() {
        let reg = ShapeRegistry::builtin();
        let id = Orientation::IDENTITY;
        let grey = colour::DARK_GREY;
        let w = piece(&reg, "key_w", grey, id, [0, 4, 60]);
        let not = piece(&reg, "gate_not", grey, id, [30, 4, 60]);
        let m = piece(&reg, "motor", grey, id, [60, 4, 0]);
        let plug = piece(&reg, "wire_connector", grey, id, [20, 4, 0]);
        let bricks = [
            piece(&reg, "plate_8x8", colour::COPPER, id, [0, 0, 0]),
            piece(&reg, "battery_2x2", grey, id, [0, 4, 0]),
            w,
            not,
            m,
            plug,
        ];
        let mut cables = vec![
            fiber(exit(&reg, &w, Dir::PosY, 0), exit(&reg, &not, Dir::NegZ, 0)),
            fiber(exit(&reg, &not, Dir::PosZ, 0), exit(&reg, &m, Dir::NegX, 0)),
        ];
        let machine = Machine::new(&reg, &bricks, &cables, &full(&bricks));
        assert_eq!(
            machine.turning()[0].2,
            0.0,
            "the motor isn't wired to power"
        );
        // A wire from the connector into the motor's power port on top.
        let port = cable::exits_of(&reg, &m, CableKind::Wire).unwrap()[0];
        assert_eq!(port.1, Dir::PosY);
        cables.push(Cable::new(
            exit(&reg, &plug, Dir::PosX, 0),
            port,
            CableKind::Wire,
            colour::BLACK,
        ));
        let mut machine = Machine::new(&reg, &bricks, &cables, &full(&bricks));
        let full = machine.turning()[0].2;
        machine.step(&power::Input::default(), 0.5);
        assert_eq!(motor(&machine), Some(full), "NOT nothing: on");
        machine.step(&power::Input::keys(Key::W.bit()), 0.5);
        machine.step(&power::Input::keys(Key::W.bit()), 0.5);
        assert_eq!(motor(&machine), Some(0.0), "NOT W: off");
    }

    /// A motor running draws its battery down, and stops when it's flat;
    /// standing, it draws nothing. Its panel charges it by day.
    #[test]
    fn motors_run_their_batteries_flat() {
        let reg = ShapeRegistry::builtin();
        let id = Orientation::IDENTITY;
        let grey = colour::DARK_GREY;
        let w = piece(&reg, "key_w", grey, id, [0, 4, 60]);
        let m = piece(&reg, "motor", grey, id, [60, 4, 0]);
        let plug = piece(&reg, "wire_connector", grey, id, [20, 4, 0]);
        let battery = piece(&reg, "battery_1x1", grey, id, [0, 4, 0]);
        let bricks = [
            piece(&reg, "plate_8x8", colour::COPPER, id, [0, 0, 0]),
            battery,
            w,
            m,
            plug,
        ];
        let cables = vec![
            fiber(exit(&reg, &w, Dir::PosY, 0), exit(&reg, &m, Dir::NegX, 0)),
            Cable::new(
                exit(&reg, &plug, Dir::PosX, 0),
                cable::exits_of(&reg, &m, CableKind::Wire).unwrap()[0],
                CableKind::Wire,
                colour::BLACK,
            ),
        ];
        let half = HashMap::from([(battery.pos, 0.5)]);
        let mut machine = Machine::new(&reg, &bricks, &cables, &half);
        // At midnight, a gate step a game second: W held, it runs...
        let step = 1.0 / crate::protocol::DAY_SECONDS;
        let mut day = 0.0;
        machine.step(&power::Input::keys(Key::W.bit()), day);
        machine.step(&power::Input::keys(Key::W.bit()), day);
        assert_ne!(motor(&machine), Some(0.0));
        let fill = |m: &Machine| m.fills()[0].1;
        let start = fill(&machine);
        for _ in 0..10 {
            day += step;
            machine.step(&power::Input::keys(Key::W.bit()), day);
        }
        assert!(fill(&machine) < start, "drawn down: {}", fill(&machine));
        // ...standing (once the key's let go through), it draws only
        // what the logic does...
        for _ in 0..3 {
            day += step;
            machine.step(&power::Input::default(), day);
        }
        assert_eq!(motor(&machine), Some(0.0));
        let standing = fill(&machine);
        for _ in 0..10 {
            day += step;
            machine.step(&power::Input::default(), day);
        }
        assert!(standing - fill(&machine) < 0.1 * (start - standing));
        // ...and run flat, it stops.
        for _ in 0..2000 {
            day += step;
            machine.step(&power::Input::keys(Key::W.bit()), day);
        }
        assert_eq!(fill(&machine), 0.0);
        assert_eq!(motor(&machine), Some(0.0), "flat");
        assert_eq!(machine.levels()[0].1, 0);
    }

    /// A battery and a lamp, wired as `name` says: a daylight sensor beside it
    /// turning it on by day, or nothing at all.
    fn lamp_on_a_battery(reg: &ShapeRegistry, sensor: bool, panel: bool) -> Vec<Brick> {
        let id = Orientation::IDENTITY;
        let mut bricks = vec![
            piece(reg, "plate_8x8", colour::COPPER, id, [0, 0, 0]),
            piece(reg, "battery_1x1", colour::BLACK, id, [0, 4, 0]),
            piece(reg, "brick_1x1", colour::LAMP, id, [20, 4, 20]),
        ];
        if sensor {
            bricks.push(piece(
                reg,
                "daylight_sensor",
                colour::BLACK,
                id,
                [40, 4, 20],
            ));
            bricks.push(piece(reg, "pipe_1x2", colour::WHITE, id, [30, 4, 20]));
        }
        if panel {
            bricks.push(piece(
                reg,
                "solar_panel_2x2",
                colour::BLACK,
                id,
                [40, 4, 40],
            ));
        }
        bricks
    }

    /// Left alone, a lamp has a small battery flat in a day, however that's
    /// looked at: all at once or bit by bit; and by a panel it's lit by day.
    #[test]
    fn a_lamp_left_on_runs_its_battery_flat() {
        let reg = ShapeRegistry::builtin();
        let of = |bricks: &[Brick]| {
            let mut m = Machine::new(&reg, bricks, &[], &full(bricks));
            m.crew(false);
            m.rest(0.0, 0.0);
            m
        };
        let bricks = lamp_on_a_battery(&reg, false, false);
        let mut m = of(&bricks);
        assert_eq!(m.lamps(), vec![bricks[2].pos]);
        assert!(m.rest(0.5, 0.5));
        assert!((m.fills()[0].1 - 0.5).abs() < 1e-3, "{:?}", m.fills());
        assert_eq!(m.lamps().len(), 1);
        m.rest(0.6, 0.1);
        assert_eq!((m.fills()[0].1, m.lamps().len()), (0.0, 0));
        // With a panel, over ten years, in one go and in hours.
        let bricks = lamp_on_a_battery(&reg, false, true);
        let (mut once, mut often) = (of(&bricks), of(&bricks));
        for k in 1..=24 * 40 {
            often.rest(1.0 / 24.0, k as f64 / 24.0 % 1.0);
        }
        once.rest(40.0, 0.0);
        assert!((once.fills()[0].1 - often.fills()[0].1).abs() < 0.02);
        assert_eq!(once.lamps(), often.lamps());
        once.rest(3650.5, 0.5);
        assert_eq!(once.lamps().len(), 1, "by day");
    }

    /// What's switched by daylight is as long as there's power, and draws
    /// only while it's on.
    #[test]
    fn a_lamp_left_to_a_daylight_sensor_goes_on_and_off() {
        let reg = ShapeRegistry::builtin();
        let bricks = lamp_on_a_battery(&reg, true, false);
        let mut m = Machine::new(&reg, &bricks, &[], &full(&bricks));
        m.crew(false);
        m.rest(0.0, 0.0);
        assert!(m.lamps().is_empty(), "at night");
        m.rest(0.1, 0.1);
        assert_eq!(m.fills()[0].1, 1.0, "in the dark nothing's drawn");
        m.rest(0.4, 0.5);
        assert_eq!(m.lamps().len(), 1, "at noon");
        let fill = m.fills()[0].1;
        assert!((0.5..0.9).contains(&fill), "{fill}");
        m.rest(5.0, 0.5);
        assert!(m.lamps().is_empty(), "flat");
    }
}
