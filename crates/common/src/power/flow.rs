//! What a network makes, stores and uses over a day.

use super::*;

/// How many of a battery gauge's segments are lit when full.
pub const GAUGE: u8 = 4;

/// A power network's energy as time goes by (§5.2): its panels make power
/// as the sun shines on them, what's on draws it, and its batteries, as
/// one store, take what's spare and make up what's short. Run flat, it
/// gives no power until there's enough again: more sun than it draws, or
/// batteries [`RESTART`] full.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    pub panels: f32,
    pub capacity: f32,
    /// Energy its batteries hold now, in watt-days, 0 to `capacity`.
    pub stored: f32,
    /// Whether it gives power now.
    pub on: bool,
}

impl Flow {
    /// Network `net`, its batteries holding `stored`.
    pub fn new(net: &Net, stored: f32) -> Self {
        Self {
            panels: net.panels,
            capacity: net.capacity,
            stored: stored.clamp(0.0, net.capacity),
            on: net.panels > 0.0 || stored > 0.0,
        }
    }

    /// How full its batteries are, 0 to 1 (0 with none).
    pub fn fill(&self) -> f32 {
        if self.capacity > 0.0 {
            self.stored / self.capacity
        } else {
            0.0
        }
    }

    /// How full, in gauge segments (0 to [`GAUGE`]).
    pub fn gauge(&self) -> u8 {
        (self.fill() * GAUGE as f32)
            .round()
            .clamp(0.0, GAUGE as f32) as u8
    }

    /// Run on from time of day `from` to `to` (going round past midnight
    /// if `to` is earlier), with what's on drawing `demand` while it gives
    /// power; `sun` says how strongly the sun shines at a time of day.
    /// Over a long time it goes slot by slot, as the sun changes.
    pub fn advance(&mut self, from: f64, to: f64, demand: f32, sun: impl Fn(f64) -> f32) {
        self.pass(&stretches(from, to, sun), demand);
    }

    /// The same, with that time's [`stretches`] worked out: they're the same
    /// for every network there is.
    pub fn pass(&mut self, stretches: &[(f32, f32)], demand: f32) {
        for &(dt, sun) in stretches {
            self.run(dt, self.panels * sun, demand);
        }
    }

    /// `dt` days making `supply` with `demand` on.
    fn run(&mut self, dt: f32, supply: f32, demand: f32) {
        if self.panels <= 0.0 && self.capacity <= 0.0 {
            self.on = false;
            return;
        }
        if supply >= demand {
            self.on = true;
            self.stored = (self.stored + (supply - demand) * dt).min(self.capacity);
            return;
        }
        let short = (demand - supply) * dt;
        let may = self.on || self.stored >= RESTART * self.capacity && self.stored > 0.0;
        if may && self.stored >= short && (self.stored > 0.0 || short > 0.0) {
            self.stored -= short;
            self.on = true;
        } else {
            // Flat: what's on stops, and the panels charge what's left.
            self.on = false;
            self.stored = if may {
                0.0
            } else {
                (self.stored + supply * dt).min(self.capacity)
            };
        }
    }
}

/// The time of day from `from` to `to` in pieces through each of which the
/// sun shines as strongly: how long each is (days), and how strongly (`sun`).
pub fn stretches(from: f64, to: f64, sun: impl Fn(f64) -> f32) -> Vec<(f32, f32)> {
    let mut left = (to - from).rem_euclid(1.0);
    let mut t = from.rem_euclid(1.0);
    if left == 0.0 {
        return vec![(0.0, sun(t))];
    }
    let mut out = Vec::new();
    while left > 1e-12 {
        let edge = ((t * SLOTS as f64).floor() + 1.0) / SLOTS as f64;
        let dt = (edge - t).min(left);
        out.push((dt as f32, sun(t)));
        t = (t + dt).rem_euclid(1.0);
        left -= dt;
    }
    out
}

/// What each of `nets` power networks would draw now if it had power
/// (`of`: each part's network): every gate, switch, sensor and amplifier,
/// lamps the circuit switches on (or nothing switches), and motors
/// running (as much as they're asked to).
pub fn demand(
    parts: &[Part],
    of: &[usize],
    nets: usize,
    circuit: &Circuit,
    signals: &[f32],
) -> Vec<f32> {
    Draws::new(parts, of, circuit).now(nets, signals)
}

/// What draws power among some parts, found once: [`demand`] is asked for
/// again whenever a signal changes.
#[derive(Clone, Debug, Default)]
pub struct Draws(Vec<Draw>);

#[derive(Clone, Debug)]
struct Draw {
    net: usize,
    most: f32,
    /// The signal networks that say how much of it (none: all).
    by: Vec<usize>,
    /// It's on or off, rather than as much as it's asked.
    switched: bool,
}

impl Draws {
    /// `of`: each part's network.
    pub fn new(parts: &[Part], of: &[usize], circuit: &Circuit) -> Self {
        use crate::kinetic::{JET_LOAD, KineticKind, SERVO_LOAD};
        let by = |all: &[(usize, Vec<usize>)]| -> Map<usize, Vec<usize>> {
            all.iter().cloned().collect()
        };
        let (mut lamps, mut motors) = (by(&circuit.lamps), by(&circuit.motors));
        let mut pumps = by(&circuit.valves);
        let draw = |(i, p): (usize, &Part)| {
            let (most, by, switched) = match p.role {
                r if r.is_logic() => (LOGIC, None, true),
                Role::Lamp => (LAMP, lamps.remove(&i), true),
                Role::Turning(t) => match t.kind {
                    KineticKind::Motor => (t.motor.power(), motors.remove(&i), false),
                    KineticKind::Servo => (SERVO_LOAD, None, true),
                    KineticKind::Jet => (JET_LOAD, motors.remove(&i), false),
                    _ => return None,
                },
                Role::Plumb(Fixture::Pump { .. }, _) => (plumb::PUMP_LOAD, pumps.remove(&i), false),
                _ => return None,
            };
            Some(Draw {
                net: of[i],
                most,
                by: by.unwrap_or_default(),
                switched,
            })
        };
        Self(parts.iter().enumerate().filter_map(draw).collect())
    }

    /// What each of `nets` networks would draw given `signals`.
    pub fn now(&self, nets: usize, signals: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; nets];
        for d in &self.0 {
            let asked = match d.by.is_empty() {
                true => 1.0,
                false => level(signals, &d.by),
            };
            out[d.net] += match d.switched {
                true if asked > 0.0 => d.most,
                true => 0.0,
                false => d.most * asked.abs(),
            };
        }
        out
    }
}

/// How strongly the sun shines on a panel at a time of day, 0 to 1: its
/// strength times how high it stands.
pub fn sun(day: f64) -> f32 {
    let sky = crate::sky::at(day);
    sky.sun.length() * sky.dir.y.max(0.0)
}

/// The sun in each slot of the day.
pub fn suns() -> [f32; SLOTS] {
    std::array::from_fn(|k| sun(k as f64 / SLOTS as f64))
}

/// The slot of a time of day (0 midnight, 0.5 noon).
pub fn slot(day: f64) -> usize {
    ((day.rem_euclid(1.0) * SLOTS as f64) as usize).min(SLOTS - 1)
}
