//! Signals: what the logic bricks of a circuit do, a step at a time.

use super::*;

/// A level as sent and kept for drawing: whole percent, -100 to 100.
pub fn level_code(v: f32) -> i8 {
    (v.clamp(-1.0, 1.0) * 100.0).round() as i8
}

/// The level of the signal networks `nets` together: what they carry
/// added up, at most ±1.
pub fn level(signals: &[f32], nets: &[usize]) -> f32 {
    nets.iter()
        .map(|&n| signals.get(n).copied().unwrap_or(0.0))
        .sum::<f32>()
        .clamp(-1.0, 1.0)
}

/// The cells just outside `p`'s face towards `d`.
pub(super) fn face(p: &Part, d: Dir) -> impl Iterator<Item = I64Vec3> + use<> {
    let v = d.vec().as_i64vec3();
    let (lo, hi) = (p.lo, p.hi);
    // The layer on that side: one cell thick, just past the face.
    let (a, b) = (
        I64Vec3::select(
            v.cmpgt(I64Vec3::ZERO),
            hi,
            I64Vec3::select(v.cmplt(I64Vec3::ZERO), lo - 1, lo),
        ),
        I64Vec3::select(
            v.cmpgt(I64Vec3::ZERO),
            hi + 1,
            I64Vec3::select(v.cmplt(I64Vec3::ZERO), lo, hi),
        ),
    );
    (a.z..b.z).flat_map(move |z| {
        (a.y..b.y).flat_map(move |y| (a.x..b.x).map(move |x| I64Vec3::new(x, y, z)))
    })
}

/// Turn horizontal `d` a quarter left (looking down, from +z to -x).
fn left_of(d: Dir) -> Dir {
    match d {
        Dir::PosZ => Dir::NegX,
        Dir::NegX => Dir::NegZ,
        Dir::NegZ => Dir::PosX,
        Dir::PosX => Dir::PosZ,
        d => d,
    }
}

fn opposite(d: Dir) -> Dir {
    Dir::from_vec(-d.vec()).unwrap_or(d)
}

/// A piece of logic in a circuit: what it is, which signal networks feed
/// each of its inputs, and which it drives.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Its index among the parts.
    pub part: usize,
    pub role: Role,
    pub inputs: [Vec<usize>; 2],
    pub outputs: Vec<usize>,
    /// A changeover relay's other output (its right side); empty for
    /// anything else.
    pub alt: Vec<usize>,
}

/// The logic among some parts: signal networks of light pipes, and what
/// drives and reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Circuit {
    /// Each part's signal network, if it's a light pipe.
    pub fiber: Vec<Option<usize>>,
    pub signals: usize,
    pub elements: Vec<Element>,
    /// Lamps (their part index) and the signal networks that switch them.
    pub lamps: Vec<(usize, Vec<usize>)>,
    /// Relays (their part index) and the signal networks that close them.
    pub relays: Vec<(usize, Vec<usize>)>,
    /// Motors (their part index) and the signal networks along their
    /// bodies.
    pub motors: Vec<(usize, Vec<usize>)>,
    /// Springs and drains (their part index) and the signal networks that
    /// switch them.
    pub taps: Vec<(usize, Vec<usize>)>,
    /// The same of pumps and valves.
    pub valves: Vec<(usize, Vec<usize>)>,
}

/// Work out the circuit among `parts`.
pub fn circuit(parts: &[Part]) -> Circuit {
    // Light pipes join where they touch, as copper does.
    let fibers: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].role == Role::Fiber)
        .collect();
    let mut cells: Map<I64Vec3, usize> = Map::default();
    for (k, &i) in fibers.iter().enumerate() {
        let p = &parts[i];
        for z in p.lo.z..p.hi.z {
            for y in p.lo.y..p.hi.y {
                for x in p.lo.x..p.hi.x {
                    cells.insert(I64Vec3::new(x, y, z), k);
                }
            }
        }
    }
    let mut parent: Vec<usize> = (0..fibers.len()).collect();
    // A fibre cable fills the cells just outside its ends, as the end of
    // a pipe there would: it joins what touches them, and what it's
    // plugged into reads it there.
    for (k, &i) in fibers.iter().enumerate() {
        if let Some(ends) = parts[i].link {
            for e in ends {
                match cells.get(&e) {
                    Some(&j) => {
                        let (a, b) = (find(&mut parent, k), find(&mut parent, j));
                        parent[a] = b;
                    }
                    None => {
                        cells.insert(e, k);
                    }
                }
            }
        }
    }
    for (c, &k) in &cells {
        for d in [I64Vec3::X, I64Vec3::Y, I64Vec3::Z] {
            if let Some(&j) = cells.get(&(c + d)) {
                let (a, b) = (find(&mut parent, k), find(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut index: Map<usize, usize> = Map::default();
    let mut fiber = vec![None; parts.len()];
    let mut net_of = vec![0; fibers.len()];
    for (k, &i) in fibers.iter().enumerate() {
        let root = find(&mut parent, k);
        let n = index.len();
        let n = *index.entry(root).or_insert(n);
        fiber[i] = Some(n);
        net_of[k] = n;
    }
    let signals = index.len();
    // The signal networks beside a face of a part.
    let beside = |p: &Part, dirs: &[Dir]| -> Vec<usize> {
        let mut out: Vec<usize> = dirs
            .iter()
            .flat_map(|&d| face(p, d))
            .filter_map(|c| cells.get(&c).map(|&k| net_of[k]))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    let sides = [Dir::PosX, Dir::NegX, Dir::PosZ, Dir::NegZ];
    let mut elements = Vec::new();
    let mut lamps = Vec::new();
    let mut relays = Vec::new();
    let mut taps = Vec::new();
    let mut valves = Vec::new();
    let mut motors = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let mut alt = Vec::new();
        let (inputs, outputs) = match p.role {
            Role::Optic(o, front) => {
                let control = match o {
                    Optic::Relay => beside(p, &[left_of(front), opposite(left_of(front))]),
                    Optic::Changeover => {
                        alt = beside(p, &[opposite(left_of(front))]);
                        beside(p, &[left_of(front)])
                    }
                };
                (
                    [beside(p, &[opposite(front)]), control],
                    beside(p, &[front]),
                )
            }
            Role::Gate(Gate::Not, front) | Role::Pass(_, front) => (
                [beside(p, &[opposite(front)]), Vec::new()],
                beside(p, &[front]),
            ),
            Role::Gate(_, front) => (
                [
                    beside(p, &[left_of(front)]),
                    beside(p, &[opposite(left_of(front))]),
                ],
                beside(p, &[front]),
            ),
            Role::Switch(_) | Role::Sensor => ([Vec::new(), Vec::new()], beside(p, &sides)),
            // A key sensor's fibres can plug into its top too.
            Role::Key(..) => (
                [Vec::new(), Vec::new()],
                beside(p, &[Dir::PosX, Dir::NegX, Dir::PosZ, Dir::NegZ, Dir::PosY]),
            ),
            // A motor or servo reads the pipes along its body.
            Role::Turning(t) if t.kind.is_driver() => {
                let a = t.axis as usize;
                let along: Vec<Dir> = Dir::ALL.into_iter().filter(|d| d.vec()[a] == 0).collect();
                motors.push((i, beside(p, &along)));
                continue;
            }
            Role::Lamp => {
                let by = beside(p, &Dir::ALL);
                if !by.is_empty() {
                    lamps.push((i, by));
                }
                continue;
            }
            Role::Relay => {
                relays.push((i, beside(p, &Dir::ALL)));
                continue;
            }
            Role::Tap(_) => {
                taps.push((i, beside(p, &Dir::ALL)));
                continue;
            }
            Role::Plumb(Fixture::Pump { .. } | Fixture::Valve { .. }, _) => {
                valves.push((i, beside(p, &Dir::ALL)));
                continue;
            }
            _ => continue,
        };
        elements.push(Element {
            part: i,
            role: p.role,
            inputs,
            outputs,
            alt,
        });
    }
    Circuit {
        fiber,
        signals,
        elements,
        lamps,
        relays,
        motors,
        taps,
        valves,
    }
}

impl Circuit {
    /// Which parts are relays carrying power, given `signals`: those a
    /// signal above 0 reaches.
    pub fn closed(&self, signals: &[f32]) -> HashSet<usize> {
        self.relays
            .iter()
            .filter(|(_, by)| level(signals, by) > 0.0)
            .map(|&(i, _)| i)
            .collect()
    }

    /// Which springs and drains (by part index) run given `signals`: those
    /// nothing is wired to, and those a signal above 0 reaches.
    pub fn running(&self, signals: &[f32]) -> HashSet<usize> {
        self.taps
            .iter()
            .filter(|(_, by)| tap_runs(signals, by))
            .map(|&(i, _)| i)
            .collect()
    }

    /// How each motor (by part index) is asked to turn given `signals`:
    /// the level along it, -1 (backwards, full speed) to 1 (forwards). A
    /// motor nothing is wired to runs forwards.
    pub fn motor_drive(&self, signals: &[f32]) -> HashMap<usize, f32> {
        self.motors
            .iter()
            .map(|(i, by)| {
                (
                    *i,
                    if by.is_empty() {
                        1.0
                    } else {
                        level(signals, by)
                    },
                )
            })
            .collect()
    }

    /// One gate delay on: the signals that follow from `signals`, given
    /// which elements have power (`powered`, by element; only those that
    /// need it look), whether it's day and what the pilot holds. Each network carries what drives it added up, at
    /// most ±1. A gate reads a side as on above 0, and drives 1.
    pub fn step(&self, signals: &[f32], powered: &[bool], day: bool, input: &Input) -> Vec<f32> {
        let mut out = vec![0.0f32; self.signals];
        for (e, &power) in self.elements.iter().zip(powered) {
            let (v, w) = drive(e, signals, power, day, input);
            if v != 0.0 {
                for &o in &e.outputs {
                    out[o] += v;
                }
            }
            if w != 0.0 {
                for &o in &e.alt {
                    out[o] += w;
                }
            }
        }
        for v in &mut out {
            *v = v.clamp(-1.0, 1.0);
        }
        out
    }

    /// How each logic part (by part index) looks given `signals`, as its
    /// insides show it (§5.3): what comes in and goes out, whether it
    /// has power (`powered`, by part) and whether it's switched. Relays
    /// that switch power show whether they're closed.
    pub fn looks(
        &self,
        signals: &[f32],
        powered: impl Fn(usize) -> bool,
        day: bool,
        input: &Input,
    ) -> Vec<(usize, PartLook)> {
        let on = |nets: &[usize]| level(signals, nets) > 0.0;
        let mut out: Vec<(usize, PartLook)> = self
            .elements
            .iter()
            .map(|e| {
                let power = powered(e.part);
                let [a, b] = &e.inputs;
                let (v, w) = drive(e, signals, power, day, input);
                let active = match e.role {
                    Role::Gate(Gate::Xor, _) => on(a) != on(b),
                    Role::Optic(..) => power && on(b),
                    _ => false,
                };
                let look = PartLook::default()
                    .with(Signal::A, level(signals, a))
                    .with(Signal::B, level(signals, b))
                    .with(Signal::Out, v)
                    .with(Signal::Alt, w)
                    .powered(power)
                    .active(active);
                (e.part, look)
            })
            .collect();
        for (i, by) in &self.relays {
            let l = level(signals, by);
            let look = PartLook::default()
                .with(Signal::A, l)
                .powered(powered(*i))
                .active(l > 0.0);
            out.push((*i, look));
        }
        // A spring or drain shows whether it runs.
        for (i, by) in &self.taps {
            let look = PartLook::default()
                .with(Signal::A, level(signals, by))
                .active(tap_runs(signals, by));
            out.push((*i, look));
        }
        // A valve shows whether it's open, a pump whether it could run.
        for (i, by) in &self.valves {
            let look = PartLook::default()
                .with(Signal::A, level(signals, by))
                .powered(powered(*i))
                .active(tap_runs(signals, by));
            out.push((*i, look));
        }
        out
    }

    /// How hard each pump and valve (by part index) is asked to run given
    /// `signals`: the level beside it, or 1 with nothing there.
    pub fn asked(&self, signals: &[f32]) -> HashMap<usize, f32> {
        let of = |by: &[usize]| {
            if by.is_empty() {
                1.0
            } else {
                level(signals, by)
            }
        };
        (self.valves.iter()).map(|(i, by)| (*i, of(by))).collect()
    }
}

/// Whether a spring or drain switched by `by` runs, given `signals`.
pub fn tap_runs(signals: &[f32], by: &[usize]) -> bool {
    by.is_empty() || level(signals, by) > 0.0
}

/// What element `e` drives out of its output and (a changeover's) other
/// output, given `signals`, whether it has power, whether it's day and
/// what the pilot holds. A gate reads a side as on above 0, and drives
/// 1.
pub(super) fn drive(
    e: &Element,
    signals: &[f32],
    power: bool,
    day: bool,
    input: &Input,
) -> (f32, f32) {
    let on = |nets: &[usize]| level(signals, nets) > 0.0;
    let high = |b: bool| if b { 1.0 } else { 0.0 };
    let [a, b] = &e.inputs;
    // A changeover at rest passes light without power.
    if let Role::Optic(o, _) = e.role {
        let thrown = power && on(b);
        let l = level(signals, a);
        return match (thrown, o) {
            (true, _) => (l, 0.0),
            (false, Optic::Relay) => (0.0, 0.0),
            (false, Optic::Changeover) => (0.0, l),
        };
    }
    if e.role.is_logic() && !power {
        return (0.0, 0.0);
    }
    let v = match e.role {
        Role::Switch(s) => high(s),
        Role::Sensor => high(day),
        Role::Key(k, l) => k.value(input) * l,
        Role::Gate(Gate::Not, _) => high(!on(a)),
        Role::Gate(Gate::And, _) => high(on(a) && on(b)),
        Role::Gate(Gate::Or, _) => high(on(a) || on(b)),
        Role::Gate(Gate::Xor, _) => high(on(a) != on(b)),
        Role::Pass(Pass::Diode, _) => level(signals, a),
        Role::Pass(Pass::Inverter, _) => -level(signals, a),
        Role::Pass(Pass::Attenuator(g), _) => g.down(level(signals, a)),
        Role::Pass(Pass::Amplifier(g), _) => g.up(level(signals, a)),
        _ => 0.0,
    };
    (v, 0.0)
}
