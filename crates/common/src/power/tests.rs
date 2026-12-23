use super::*;

/// A switch drives a pipe into an AND gate's left; a sensor drives its
/// right; its output pipe is on only while both are, given power. A NOT
/// gate after it inverts that.
#[test]
fn gates_follow_their_inputs() {
    let one = I64Vec3::ONE;
    let pipe = |x: i64, z: i64, len: i64| part(x, 0, z, I64Vec3::new(1, 1, len), Role::Fiber);
    let parts = [
        // An AND gate at (0..2, 0..2) facing +z.
        part(
            0,
            0,
            0,
            I64Vec3::new(2, 1, 2),
            Role::Gate(Gate::And, Dir::PosZ),
        ),
        // Its left (-x) input pipe and the switch beside it.
        pipe(-1, 0, 2),
        part(-2, 0, 0, one, Role::Switch(true)),
        // Its right (+x) input pipe and the sensor beside it.
        pipe(2, 0, 2),
        part(3, 0, 0, one, Role::Sensor),
        // Its output pipe, running on to a NOT gate's back.
        pipe(0, 2, 2),
        part(
            0,
            0,
            4,
            I64Vec3::new(2, 1, 2),
            Role::Gate(Gate::Not, Dir::PosZ),
        ),
        pipe(0, 6, 1),
        // A lamp on the NOT's output.
        part(1, 0, 6, one, Role::Lamp),
    ];
    let c = circuit(&parts);
    assert_eq!(c.signals, 4);
    let net = |i: usize| c.fiber[i].unwrap();
    assert_eq!(c.lamps, vec![(8, vec![net(7)])]);
    let settle = |powered: &[bool], day: bool| {
        let mut s = vec![0.0; c.signals];
        for _ in 0..4 {
            s = c.step(&s, powered, day, &Input::default());
        }
        s.iter().map(|&v| v > 0.0).collect::<Vec<bool>>()
    };
    let all = vec![true; c.elements.len()];
    let s = settle(&all, true);
    assert!(s[net(1)] && s[net(3)] && s[net(5)] && !s[net(7)]);
    let s = settle(&all, false);
    assert!(s[net(1)] && !s[net(3)] && !s[net(5)] && s[net(7)]);
    // Without power nothing drives anything.
    let s = settle(&vec![false; c.elements.len()], true);
    assert!(s.iter().all(|&v| !v));
    // Turned: the gate facing -x reads the pipes at its z sides.
    let turned = [
        part(
            0,
            0,
            0,
            I64Vec3::new(2, 1, 2),
            Role::Gate(Gate::Or, Dir::NegX),
        ),
        pipe(0, -1, 1),
        pipe(-1, 0, 1),
    ];
    let c = circuit(&turned);
    assert_eq!(c.elements[0].outputs, vec![c.fiber[2].unwrap()]);
    assert_eq!(c.elements[0].inputs[0], vec![c.fiber[1].unwrap()]);
}

/// What drives a network adds up, at most ±1; an inverter turns its
/// back's level round, an attenuator takes a fixed amount off, an
/// amplifier (given power) adds a share on, each only from its back to
/// its front.
#[test]
fn signals_add_up_and_pass_one_way() {
    let one = I64Vec3::ONE;
    let pipe = |z: i64| part(0, 0, z, I64Vec3::new(2, 1, 1), Role::Fiber);
    let pass = |z: i64, p: Pass| part(0, 0, z, I64Vec3::new(2, 1, 2), Role::Pass(p, Dir::PosZ));
    let parts = [
        // Keys into the first pipe: W full on, S half back, D full on.
        pipe(-1),
        part(-1, 0, -1, one, Role::Key(Key::W, 1.0)),
        part(2, 0, -1, one, Role::Key(Key::S, -0.5)),
        part(0, 0, -2, one, Role::Key(Key::D, 1.0)),
        pass(0, Pass::Inverter),
        pipe(2),
        pass(
            3,
            Pass::Attenuator(Gain {
                fixed: true,
                step: 5,
            }),
        ),
        pipe(5),
        pass(
            6,
            Pass::Amplifier(Gain {
                fixed: false,
                step: 10,
            }),
        ),
        pipe(8),
        // A key on the last pipe, which doesn't reach back.
        part(2, 0, 8, one, Role::Key(Key::A, 0.25)),
    ];
    let c = circuit(&parts);
    let net = |i: usize| c.fiber[i].unwrap();
    let amp = c
        .elements
        .iter()
        .position(|e| matches!(e.role, Role::Pass(Pass::Amplifier(_), _)))
        .unwrap();
    let settle = |keys: &[Key], amp_power: bool| {
        let mut powered = vec![true; c.elements.len()];
        powered[amp] = amp_power;
        let bits = keys.iter().fold(0, |b, k| b | k.bit());
        let mut s = vec![0.0; c.signals];
        for _ in 0..6 {
            s = c.step(&s, &powered, true, &Input::keys(bits));
        }
        [net(0), net(5), net(7), net(9)].map(|n| (s[n] * 1000.0).round() / 1000.0)
    };
    // Half on: turned round, a quarter off, half as much again.
    assert_eq!(settle(&[Key::W, Key::S], true), [0.5, -0.5, -0.25, -0.375]);
    // Two full on add up to no more than full.
    assert_eq!(settle(&[Key::W, Key::D], true), [1.0, -1.0, -0.75, -1.0]);
    // A fixed amount off never goes past 0.
    assert_eq!(settle(&[Key::S], true), [-0.5, 0.5, 0.25, 0.375]);
    // The last key adds to the amplifier's output, and nothing back.
    assert_eq!(
        settle(&[Key::W, Key::S, Key::A], true),
        [0.5, -0.5, -0.25, -0.125]
    );
    // Unpowered, the amplifier drives nothing; the rest need no power.
    assert_eq!(settle(&[Key::W, Key::S], false), [0.5, -0.5, -0.25, 0.0]);
    // Lamps light above 0 only.
    assert_eq!(level_code(-0.375), -38);
    assert_eq!(level(&[0.75, 0.5, -2.0], &[0, 1]), 1.0);
    assert_eq!(level(&[0.75, 0.5, -2.0], &[0, 2]), -1.0);
}

/// Buttons read as keys; a stick across reads -1 to 1, half of one 0
/// to 1 its way only, a trigger 0 to 1. A key sensor drives that times
/// its level, so one at -100% reads a stick backwards.
#[test]
fn gamepads_read_how_far() {
    let mut input = Input::keys(Key::PAD_A.bit() | Key::W.bit());
    input.axes[Input::LEFT_X] = -40;
    input.axes[Input::RIGHT_Y] = 75;
    input.axes[Input::LEFT_TRIGGER] = 100;
    assert_eq!(Key::PAD_A.value(&input), 1.0);
    assert_eq!(Key::PAD_B.value(&input), 0.0);
    assert_eq!(Key::W.value(&input), 1.0);
    assert_eq!(Key::LEFT_X.value(&input), -0.4);
    assert_eq!(Key::LEFT_LEFT.value(&input), 0.4);
    assert_eq!(Key::LEFT_RIGHT.value(&input), 0.0);
    assert_eq!(Key::RIGHT_UP.value(&input), 0.75);
    assert_eq!(Key::RIGHT_DOWN.value(&input), 0.0);
    assert_eq!(Key::LEFT_TRIGGER.value(&input), 1.0);
    assert_eq!(Key::RIGHT_TRIGGER.value(&input), 0.0);
    assert_eq!(Key::LEFT_X.bit(), 0, "no bit of its own");
    assert!(Key::all().all(|k| Key::from_code(k.code()) == Some(k)));
    assert_eq!(
        Key::all()
            .filter(|k| k.bit() != 0)
            .map(|k| k.bit())
            .fold(0, |a, b| {
                assert_eq!(a & b, 0);
                a | b
            })
            .count_ones(),
        55
    );
    let c = circuit(&[
        part(0, 0, 0, I64Vec3::new(1, 1, 2), Role::Fiber),
        part(1, 0, 0, I64Vec3::ONE, Role::Key(Key::LEFT_X, -1.0)),
    ]);
    let s = c.step(&[0.0], &[true], true, &input);
    assert!((s[0] - 0.4).abs() < 1e-6);
}

/// Gains: weaker by a share or a fixed amount, never past 0; stronger
/// by a share or a fixed amount, never past ±1, and nothing stays
/// nothing.
#[test]
fn gains_go_as_set() {
    let pct = Gain {
        fixed: false,
        step: 5,
    };
    let fix = Gain {
        fixed: true,
        step: 5,
    };
    assert!((pct.down(0.8) - 0.6).abs() < 1e-6);
    assert!((fix.down(0.1)).abs() < 1e-6);
    assert!((fix.down(-0.5) + 0.25).abs() < 1e-6);
    assert!((pct.up(0.8) - 1.0).abs() < 1e-6);
    assert!((fix.up(-0.5) + 0.75).abs() < 1e-6);
    assert_eq!(fix.up(0.0), 0.0);
    for g in [
        pct,
        fix,
        Gain {
            fixed: true,
            step: GAIN_STEPS,
        },
    ] {
        assert_eq!(Gain::from_state(g.state()), Some(g));
    }
    assert_eq!(Gain::from_state(0), Some(Gain::default()));
}

/// Light pipes don't carry power, and copper carries no signal.
#[test]
fn pipes_and_copper_stay_apart() {
    let one = I64Vec3::ONE;
    let parts = [
        part(0, 0, 0, one, Role::Lamp),
        part(1, 0, 0, one, Role::Fiber),
        part(2, 0, 0, one, Role::Panel(PANEL)),
    ];
    let (of, nets) = networks(&parts, |_| true);
    assert_ne!(of[0], of[2]);
    assert_eq!(nets[of[0]].panels, 0.0);
}

/// A sun up from 6:00 to 18:00, strongest at noon.
fn sun(day: f64) -> f32 {
    let t = (day - 0.25) * 2.0;
    if (0.0..=1.0).contains(&t) {
        (std::f64::consts::PI * t).sin() as f32 * 0.94
    } else {
        0.0
    }
}

fn part(x: i64, y: i64, z: i64, size: I64Vec3, role: Role) -> Part {
    let lo = I64Vec3::new(x, y, z);
    Part {
        pos: lo,
        lo,
        hi: lo + size,
        role,
        link: None,
    }
}

#[test]
fn touching_parts_make_one_network() {
    let one = I64Vec3::ONE;
    let parts = [
        part(0, 0, 0, one, Role::Lamp),
        part(1, 0, 0, I64Vec3::new(3, 1, 1), Role::Wire),
        part(4, 0, 0, one, Role::Panel(PANEL)),
        // Diagonal: doesn't touch.
        part(5, 1, 0, one, Role::Lamp),
    ];
    let (of, nets) = networks(&parts, |_| true);
    assert_eq!(of[0], of[2]);
    assert_ne!(of[0], of[3]);
    assert_eq!(nets[of[0]].panels, PANEL);
    let circuit = circuit(&parts);
    assert_eq!(demand(&parts, &of, nets.len(), &circuit, &[])[of[0]], LAMP);
}

/// A day of a network drawing `demand`, from midnight, a gate step at
/// a time: whether it gave power at the end of each slot.
fn day(flow: &mut Flow, demand: f32) -> Vec<bool> {
    let steps = 8000;
    let mut on = vec![false; SLOTS];
    for k in 0..steps {
        let (a, b) = (k as f64 / steps as f64, (k + 1) as f64 / steps as f64);
        flow.advance(a, b, demand, sun);
        on[slot(a)] = flow.on;
    }
    on
}

#[test]
fn a_solar_street_light_stays_lit() {
    let net = Net {
        panels: PANEL,
        capacity: BATTERY,
    };
    // Starting flat at midnight: dark till the sun's up, then lit
    // through the night after.
    let mut light = Flow::new(&net, 0.0);
    let first = day(&mut light, LAMP);
    assert!(!first[0] && first[SLOTS / 2]);
    assert!(light.fill() > 0.5, "charged by day: {}", light.fill());
    assert!(
        day(&mut light, LAMP).iter().all(|&on| on),
        "and lit all the next"
    );
    // Without the battery it's dark at night, lit at noon.
    let mut bare = Flow::new(
        &Net {
            capacity: 0.0,
            ..net
        },
        0.0,
    );
    let s = day(&mut bare, LAMP);
    assert!(!s[0] && s[SLOTS / 2]);
    // Without the panel it's always dark, once the battery is flat.
    let mut flat = Flow::new(&Net { panels: 0.0, ..net }, BATTERY / 2.0);
    let s = day(&mut flat, LAMP);
    assert!(s[0] && !s[SLOTS - 1] && flat.stored == 0.0, "{s:?}");
    // Drawing nothing, it keeps what it has.
    let mut idle = Flow::new(&Net { panels: 0.0, ..net }, BATTERY / 2.0);
    day(&mut idle, 0.0);
    assert_eq!(idle.stored, BATTERY / 2.0);
}

#[test]
fn a_long_wait_goes_by_the_sun() {
    let net = Net {
        panels: PANEL,
        capacity: 100.0,
    };
    // Midnight to midnight in one go charges as a gate step at a time.
    let mut once = Flow::new(&net, 0.0);
    once.advance(0.0, 0.999999, 0.0, sun);
    let mut steps = Flow::new(&net, 0.0);
    day(&mut steps, 0.0);
    assert!(
        (once.stored - steps.stored).abs() < 0.01 * steps.stored,
        "{once:?} {steps:?}"
    );
    // A flat battery doesn't come back for a trickle at night.
    let mut f = Flow::new(
        &Net {
            panels: 0.0,
            capacity: BATTERY,
        },
        0.0,
    );
    f.advance(0.0, 0.01, LAMP, sun);
    assert!(!f.on);
}

/// A light relay passes the light at its back out of its front while
/// it has power and a side is on; a changeover, at rest (its left off,
/// or no power), out of its right instead. Their looks say so.
#[test]
fn light_relays_switch_light() {
    use crate::shape::{Cue, Signal};
    let one = I64Vec3::ONE;
    for optic in [Optic::Relay, Optic::Changeover] {
        let parts = [
            part(
                0,
                0,
                0,
                I64Vec3::new(2, 1, 2),
                Role::Optic(optic, Dir::PosZ),
            ),
            // Its back, lit at -60% by a key.
            part(0, 0, -1, I64Vec3::new(2, 1, 1), Role::Fiber),
            part(0, 0, -2, one, Role::Key(Key::W, -0.6)),
            // Its left, and a key working it.
            part(-1, 0, 0, I64Vec3::new(1, 1, 2), Role::Fiber),
            part(-2, 0, 0, one, Role::Key(Key::S, 1.0)),
            // Its front and right.
            part(0, 0, 2, I64Vec3::new(2, 1, 1), Role::Fiber),
            part(2, 0, 0, I64Vec3::new(1, 1, 2), Role::Fiber),
        ];
        let c = circuit(&parts);
        let net = |i: usize| c.fiber[i].unwrap();
        let relay = c.elements.iter().position(|e| e.part == 0).unwrap();
        let settle = |keys: &[Key], power: bool| {
            let mut powered = vec![true; c.elements.len()];
            powered[relay] = power;
            let bits = keys.iter().fold(0, |b, k| b | k.bit());
            let mut s = vec![0.0; c.signals];
            for _ in 0..4 {
                s = c.step(&s, &powered, true, &Input::keys(bits));
            }
            let look = c
                .looks(&s, |i| i != 0 || power, true, &Input::keys(bits))
                .into_iter()
                .find(|l| l.0 == 0)
                .unwrap()
                .1;
            (
                (s[net(5)] * 100.0).round(),
                (s[net(6)] * 100.0).round(),
                look,
            )
        };
        let rest = if optic == Optic::Changeover {
            -60.0
        } else {
            0.0
        };
        let (front, right, look) = settle(&[Key::W], true);
        assert_eq!((front, right), (0.0, rest), "{optic:?} at rest");
        assert!(!look.cue(Cue::Active) && look.cue(Cue::Power));
        assert_eq!(
            (look.level(Signal::A), look.level(Signal::Alt)),
            (-60, rest as i8)
        );
        let (front, right, look) = settle(&[Key::W, Key::S], true);
        assert_eq!((front, right), (-60.0, 0.0), "{optic:?} thrown");
        assert!(look.cue(Cue::Active) && look.cue(Cue::On(Signal::B)));
        assert_eq!(look.level(Signal::Out), -60);
        let (front, right, look) = settle(&[Key::W, Key::S], false);
        assert_eq!((front, right), (0.0, rest), "{optic:?} without power rests");
        assert!(!look.cue(Cue::Active) && !look.cue(Cue::Power));
    }
}

/// Stacked on their studs, logic parts share power (a gate on a gate
/// on a battery has it), but not signals: a light pipe lying on a
/// switch isn't lit by it.
#[test]
fn stacked_parts_share_power_not_signals() {
    let plate = I64Vec3::new(4, 1, 4);
    let parts = [
        part(0, 0, 0, plate, Role::Battery(BATTERY)),
        part(0, 1, 0, plate, Role::Gate(Gate::Not, Dir::PosZ)),
        part(0, 2, 0, plate, Role::Optic(Optic::Relay, Dir::PosZ)),
        part(0, 3, 0, I64Vec3::new(2, 1, 4), Role::Switch(true)),
        part(0, 4, 0, I64Vec3::new(2, 1, 4), Role::Fiber),
    ];
    let (of, nets) = networks(&parts, |_| true);
    assert!(of[..4].iter().all(|&n| n == of[0]), "{of:?}");
    assert!(nets[of[0]].capacity > 0.0);
    let c = circuit(&parts);
    let mut s = vec![0.0; c.signals];
    for _ in 0..4 {
        s = c.step(&s, &vec![true; c.elements.len()], true, &Input::default());
    }
    assert_eq!(
        s[c.fiber[4].unwrap()],
        0.0,
        "the switch lights only pipes beside it"
    );
}
