//! Lamps, power, and the logic bricks with their insides.

use super::*;

/// A lamp post: a thin pole on a 1×1 plate with a lamp box on top.
pub(super) fn lamp_post(name: &str) -> BrickShape {
    let h = 6 * B;
    let boxes = vec![
        bx(1, 0, 1, 9, P, 9),
        bx(4, P, 4, 6, h - P - 2, 6),
        bx(2, h - P - 2, 2, 8, h, 8),
    ];
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, h, S)],
        connectors(1, 1, None, true),
    );
    s.solid = boxes;
    s
}

/// A solar panel `studs` square: a tile framed round its edge, with bars
/// between the studs dividing it into a cell under each.
pub(super) fn solar_panel(name: &str, studs: i32) -> BrickShape {
    let w = studs * S;
    let mut boxes = vec![bx(0, 0, 0, w, P - 1, w)];
    let mut bars = vec![
        (0, 0, w, 1),
        (0, w - 1, w, w),
        (0, 1, 1, w - 1),
        (w - 1, 1, w, w - 1),
    ];
    for k in 1..studs {
        bars.push((k * S - 1, 1, k * S + 1, w - 1));
        bars.push((1, k * S - 1, w - 1, k * S + 1));
    }
    for (x0, z0, x1, z1) in bars {
        boxes.push(bx(x0, P - 1, z0, x1, P, z1));
    }
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(studs, studs, None, true),
    );
    let n = boxes.len();
    s.solid = boxes;
    // Dark blue cells in a light grey frame.
    paint(
        s,
        |i| if i == 0 { c::DARK_BLUE } else { c::LIGHT_GREY },
        n,
        c::LIGHT_GREY,
    )
}

/// Give `s` colours of its own: `colour(i)` for each of its `n` solid
/// boxes, and `studs` for its studs.
pub(super) fn paint(
    mut s: BrickShape,
    colour: impl Fn(usize) -> Colour,
    n: usize,
    studs: Colour,
) -> BrickShape {
    assert_eq!(n, s.solid.len());
    s.paint = Some(Paint {
        boxes: (0..n).map(colour).collect(),
        studs,
        gauge: Vec::new(),
        label: None,
        looks: Vec::new(),
    });
    s
}

/// A battery `studs` square: a brick a little lower than usual with a
/// terminal standing on it under each stud.
pub(super) fn battery(name: &str, studs: i32) -> BrickShape {
    let w = studs * S;
    // The body, its front set back a unit for the gauge on it.
    let mut boxes = vec![bx(0, 0, 1, w, B - 2, w)];
    for x in 0..studs {
        for z in 0..studs {
            boxes.push(bx(x * S + 2, B - 2, z * S + 2, x * S + 8, B, z * S + 8));
        }
    }
    let terminals = boxes.len();
    // On its front, a battery drawn in white: a frame with a nub, and
    // inside it the segments of its gauge, lit as far as it's full. On
    // a small one it stands up (filling from the bottom), on a big one
    // it lies (filling from the left, its nub on the right).
    let (frame, segments) = if studs == 1 {
        (
            vec![
                bx(2, 0, 0, 8, 1, 1),
                bx(2, 1, 0, 3, 9, 1),
                bx(7, 1, 0, 8, 9, 1),
                bx(2, 9, 0, 8, 10, 1),
                // The nub, above the body (the terminals are further in).
                bx(4, 10, 0, 6, 11, 1),
            ],
            (0..4)
                .map(|k| bx(3, 1 + 2 * k, 0, 7, 3 + 2 * k, 1))
                .collect::<Vec<_>>(),
        )
    } else {
        (
            // Seen from the front, +x is to the left: the nub at low x is
            // on the right, and it fills from high x.
            vec![
                bx(4, 1, 0, 18, 2, 1),
                bx(4, 8, 0, 18, 9, 1),
                bx(17, 2, 0, 18, 8, 1),
                bx(4, 2, 0, 5, 8, 1),
                bx(3, 3, 0, 4, 7, 1),
            ],
            (0..4)
                .map(|k| bx(14 - 3 * k, 2, 0, 17 - 3 * k, 8, 1))
                .collect::<Vec<_>>(),
        )
    };
    boxes.extend(frame);
    let gauge_at = boxes.len();
    boxes.extend(segments);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, B, w)],
        connectors(studs, studs, Some(B), true),
    );
    let n = boxes.len();
    s.solid = boxes;
    // Black, with metal terminals and a white battery on its front.
    let mut s = paint(
        s,
        |i| {
            if i == 0 {
                c::BLACK
            } else if i < terminals {
                c::METAL
            } else if i < gauge_at {
                c::WHITE
            } else {
                c::GAUGE_OFF
            }
        },
        n,
        c::METAL,
    );
    s.paint.as_mut().unwrap().gauge = (gauge_at..n).collect();
    s
}

/// The insides of a logic part (§5.3) seen through its glass: boxes in a
/// plate's height over its floor, each in a colour of its own or showing
/// what the part is doing ([`Look`]).
pub(super) struct Inside {
    boxes: Vec<UnitBox>,
    colours: Vec<Colour>,
    looks: Vec<(usize, Look)>,
}

impl Inside {
    /// A box over the floor, from `(x0, z0)` to `(x1, z1)`, two units
    /// high (`top` 3) or one (2).
    fn put(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, top: i32, c: Colour) -> usize {
        self.boxes.push(bx(x0, 1, z0, x1, top, z1));
        self.colours.push(c);
        self.boxes.len() - 1
    }

    fn block(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, c: Colour) {
        self.put(x0, z0, x1, z1, 3, c);
    }

    /// A fibre lit at signal `s`'s level.
    fn fibre(&mut self, x0: i32, z0: i32, x1: i32, z1: i32, s: Signal) {
        let i = self.put(x0, z0, x1, z1, 3, c::FIBER_OFF);
        self.looks.push((i, Look::Glow(s)));
    }

    /// A shutter or mirror, there only while `cue` is `when`.
    /// `[x0, z0, x1, z1]` as for `put`.
    fn show(&mut self, [x0, z0, x1, z1]: [i32; 4], c: Colour, cue: Cue, when: bool) {
        let i = self.put(x0, z0, x1, z1, 3, c);
        self.looks.push((i, Look::Show(cue, when)));
    }

    /// A fibre's mouth at the middle of a side: black for an input,
    /// white for an output. `side`: 0 back (-z), 1 front, 2 left (-x), 3
    /// right.
    fn port(&mut self, side: u8, out: bool) {
        let c = if out { c::WHITE } else { c::BLACK };
        match side {
            0 => self.block(8, 1, 12, 3, c),
            1 => self.block(8, 17, 12, 19, c),
            2 => self.block(1, 8, 3, 12, c),
            _ => self.block(17, 8, 19, 12, c),
        }
    }

    /// A light, lit while the part has power (the lamp behind a
    /// shutter).
    fn source(&mut self, x0: i32, z0: i32, x1: i32, z1: i32) {
        self.show([x0, z0, x1, z1], c::LAMP, Cue::Power, true);
        self.show([x0, z0, x1, z1], c::LAMP_OFF, Cue::Power, false);
    }

    /// The power light, at the back on the right, under the glass.
    fn led(&mut self) {
        let i = self.put(13, 1, 19, 2, 3, c::RED);
        self.looks.push((i, Look::Led));
    }
}

/// A logic part (§5.3): a 2 × 2 plate, a floor of colour `body` under a
/// clear glass case with studs of that colour on top, so parts stack (power passes up
/// and down them, signals don't). Inside, `inside` draws what it does:
/// its fibres lit, its shutters and mirrors moving. Its output is at its
/// front (+z).
fn logic(name: &str, body: Colour, inside: impl FnOnce(&mut Inside)) -> BrickShape {
    let w = 2 * S;
    let mut i = Inside {
        boxes: vec![bx(0, 0, 0, w, 1, w), bx(0, 1, 0, w, P - 1, w)],
        colours: vec![body, c::GLASS],
        looks: Vec::new(),
    };
    // Its top: a pad under each stud in its colour, glass between, so it
    // reads from afar and shows its insides through a cross of glass.
    let (a, b) = (2, 8);
    let mut top = |x0: i32, z0: i32, x1: i32, z1: i32, colour: Colour| {
        i.boxes.push(bx(x0, P - 1, z0, x1, P, z1));
        i.colours.push(colour);
    };
    for x in [a, a + S] {
        for z in [a, a + S] {
            top(x, z, x + b - a, z + b - a, body);
        }
    }
    for z0 in [0, b, b + S] {
        let z1 = [a, a + S, w][[0, b, b + S].iter().position(|&z| z == z0).unwrap()];
        top(0, z0, w, z1, c::GLASS);
    }
    for z in [a, a + S] {
        for (x0, x1) in [(0, a), (b, a + S), (b + S, w)] {
            top(x0, z, x1, z + b - a, c::GLASS);
        }
    }
    inside(&mut i);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(2, 2, Some(P), true),
    );
    let n = i.boxes.len();
    s.solid = i.boxes;
    let colours = i.colours;
    let mut s = paint(s, |k| colours[k], n, body);
    s.paint.as_mut().unwrap().looks = i.looks;
    s
}

/// NOT: a lamp shining out of its front, and a shutter its input (its
/// back) slides across while it's on.
pub(super) fn gate_not(name: &str) -> BrickShape {
    logic(name, c::RED, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 6, Signal::A);
        i.block(8, 6, 12, 8, c::DARK_GREY);
        i.source(1, 8, 4, 12);
        i.show([5, 8, 7, 12], c::BLACK, Cue::On(Signal::A), true);
        i.show([5, 12, 7, 16], c::BLACK, Cue::On(Signal::A), false);
        i.fibre(7, 9, 9, 11, Signal::Out);
        i.fibre(9, 9, 11, 17, Signal::Out);
        i.port(1, true);
        i.led();
    })
}

/// AND: a lamp at its back shining out of its front through two
/// shutters, each drawn back while its side's input is on.
pub(super) fn gate_and(name: &str) -> BrickShape {
    logic(name, c::MEDIUM_BLUE, |i| {
        i.source(8, 1, 12, 6);
        // From the left, the first shutter.
        i.port(2, false);
        i.fibre(3, 9, 5, 11, Signal::A);
        i.block(5, 6, 7, 11, c::DARK_GREY);
        i.show([7, 6, 13, 8], c::BLACK, Cue::On(Signal::A), false);
        i.show([7, 6, 8, 8], c::BLACK, Cue::On(Signal::A), true);
        i.block(9, 8, 11, 12, c::FIBER_OFF);
        // From the right, the second.
        i.port(3, false);
        i.fibre(15, 9, 17, 11, Signal::B);
        i.block(13, 9, 15, 14, c::DARK_GREY);
        i.show([7, 12, 13, 14], c::BLACK, Cue::On(Signal::B), false);
        i.show([12, 12, 13, 14], c::BLACK, Cue::On(Signal::B), true);
        i.fibre(9, 14, 11, 17, Signal::Out);
        i.port(1, true);
        i.led();
    })
}

/// OR: its inputs meet in a prism that sends either on out of its front.
pub(super) fn gate_or(name: &str) -> BrickShape {
    logic(name, c::LIME, |i| {
        i.port(2, false);
        i.fibre(3, 9, 7, 11, Signal::A);
        i.port(3, false);
        i.fibre(13, 9, 17, 11, Signal::B);
        i.block(7, 7, 13, 13, c::LAVENDER);
        i.block(8, 13, 12, 14, c::LAVENDER);
        i.fibre(9, 14, 11, 17, Signal::Out);
        i.port(1, true);
        i.led();
    })
}

/// XOR: a lamp at its back, and a vane its inputs turn: across the
/// light while they're alike, along it while they differ.
pub(super) fn gate_xor(name: &str) -> BrickShape {
    logic(name, c::ORANGE, |i| {
        i.source(8, 1, 12, 5);
        i.block(9, 5, 11, 8, c::FIBER_OFF);
        i.port(2, false);
        i.fibre(3, 9, 5, 11, Signal::A);
        i.block(5, 8, 7, 12, c::DARK_GREY);
        i.port(3, false);
        i.fibre(15, 9, 17, 11, Signal::B);
        i.block(13, 8, 15, 12, c::DARK_GREY);
        i.show([7, 9, 13, 11], c::BLACK, Cue::Active, false);
        i.show([11, 8, 12, 14], c::BLACK, Cue::Active, true);
        i.fibre(9, 11, 11, 17, Signal::Out);
        i.port(1, true);
        i.led();
    })
}

/// The one-way pieces (§5.3): a fibre in at the back and one out at the
/// front, and between them what each does to the light.
pub(super) fn diode(name: &str) -> BrickShape {
    logic(name, c::LIGHT_GREY, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 7, Signal::A);
        // ▷| : a head narrowing to the bar.
        for k in 0..4 {
            i.block(5 + k, 7 + k, 15 - k, 8 + k, c::DARK_GREY);
        }
        i.block(5, 11, 15, 12, c::BLACK);
        i.fibre(9, 12, 11, 17, Signal::Out);
        i.port(1, true);
    })
}

/// An inverter: the light goes through a twist, and comes out the other
/// way.
pub(super) fn inverter(name: &str) -> BrickShape {
    logic(name, c::PURPLE, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 7, Signal::A);
        i.block(7, 7, 11, 9, c::MAGENTA);
        i.block(9, 9, 13, 11, c::MAGENTA);
        i.block(7, 11, 11, 13, c::MAGENTA);
        i.fibre(9, 13, 11, 17, Signal::Out);
        i.port(1, true);
    })
}

/// An attenuator: the light goes through two grey filters.
pub(super) fn attenuator(name: &str) -> BrickShape {
    logic(name, c::DARK_BLUE, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 7, Signal::A);
        i.block(5, 7, 15, 8, c::DARK_GREY);
        i.block(9, 8, 11, 11, c::FIBER_OFF);
        i.block(5, 11, 15, 12, c::DARK_GREY);
        i.fibre(9, 12, 11, 17, Signal::Out);
        i.port(1, true);
    })
}

/// An amplifier: the light goes through a gold crystal wound with
/// copper, which needs power.
pub(super) fn amplifier(name: &str) -> BrickShape {
    logic(name, c::YELLOW, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 6, Signal::A);
        i.block(8, 6, 12, 12, c::GOLD);
        i.put(7, 7, 13, 8, 2, c::COPPER);
        i.put(7, 10, 13, 11, 2, c::COPPER);
        i.fibre(9, 12, 11, 17, Signal::Out);
        i.port(1, true);
        i.led();
    })
}

/// A switch: a 1 × 2 plate with a lever, back (off) or forward (on).
pub(super) fn switch(name: &str, on: bool) -> BrickShape {
    let (w, l) = (S, 2 * S);
    let lever = if on {
        [
            bx(3, P, 9, 7, 7, 13),
            bx(3, 7, 12, 7, 10, 16),
            bx(2, 10, 14, 8, 12, 19),
        ]
    } else {
        [
            bx(3, P, 7, 7, 7, 11),
            bx(3, 7, 4, 7, 10, 8),
            bx(2, 10, 1, 8, 12, 6),
        ]
    };
    let mut boxes = vec![bx(0, 0, 0, w, P, l), bx(2, P - 1, 6, 8, P, 14)];
    boxes.extend(lever);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, B, l)],
        connectors(1, 2, None, true),
    );
    s.solid = boxes;
    // A dark base, a black slot, a grey lever with a knob red when off
    // and lime when on.
    let knob = if on { c::LIME } else { c::RED };
    let colours = [c::DARK_GREY, c::BLACK, c::LIGHT_GREY, c::LIGHT_GREY, knob];
    paint(s, |i| colours[i], 5, c::DARK_GREY)
}

/// The box with a circuit's breakers (`circuit.rs`), as deep as a wall and
/// set in one, open towards +z. Its back and sides are the brick's own
/// colour, which is the wall's: only the front shows there's one.
pub(super) fn breaker(name: &str, on: bool) -> BrickShape {
    let (w, h, d) = (2 * S, 2 * B, S);
    let mut parts = vec![
        (bx(0, 0, 0, w, h, 4), None),
        (bx(0, 0, 4, 1, h, d - 1), None),
        (bx(w - 1, 0, 4, w, h, d - 1), None),
        (bx(1, 0, 4, w - 1, h, 5), Some(c::DARK_GREY)),
        // Its frame, with a yellow strip to say what's in it.
        (bx(1, 0, 5, 2, h, d - 1), Some(c::LIGHT_GREY)),
        (bx(w - 2, 0, 5, w - 1, h, d - 1), Some(c::LIGHT_GREY)),
        (bx(0, 0, d - 1, 2, h, d), Some(c::LIGHT_GREY)),
        (bx(w - 2, 0, d - 1, w, h, d), Some(c::LIGHT_GREY)),
        (bx(2, 0, 5, w - 2, 3, d), Some(c::LIGHT_GREY)),
        (bx(2, h - 4, 5, w - 2, h, d), Some(c::YELLOW)),
        (bx(9, 3, 5, 11, 15, 6), Some(c::BLACK)),
        // The big one over the rest, and what it says.
        (
            if on {
                bx(7, 17, 5, 13, 19, 9)
            } else {
                bx(7, 15, 5, 13, 17, 9)
            },
            Some(c::BLACK),
        ),
        (
            bx(15, 16, 5, 17, 18, 6),
            Some(if on { c::LIME } else { c::RED }),
        ),
    ];
    for k in 0..6 {
        let (left, y) = (k % 2 == 0, 4 + 4 * (k / 2));
        // (Thrown towards the middle when they're on.)
        let x = if left == on { 5 } else { 3 } + if left { 0 } else { 9 };
        parts.push((bx(x, y, 5, x + 3, y + 2, 8), Some(c::WHITE)));
    }
    building::made_of(
        name,
        &parts,
        vec![bx(0, 0, 0, w, h, d)],
        vec![bx(0, 0, 0, w, h, 5)],
        connectors(2, 1, Some(h), true),
    )
}

/// A daylight sensor: a 1 × 1 plate with a window on top, on while the
/// sun is up.
pub(super) fn sensor(name: &str) -> BrickShape {
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, 2 * P, S)],
        connectors(1, 1, None, true),
    );
    s.solid = vec![bx(0, 0, 0, S, P, S), bx(2, P, 2, 8, P + 2, 8)];
    // A yellow window on a dark base.
    paint(s, |i| [c::DARK_GREY, c::YELLOW][i], 2, c::DARK_GREY)
}

// Turning parts (§5.5), on the 20-unit module, turning about local +Z.

/// A relay (§5.2): carries power while a light pipe beside it is on.
/// Inside, a coil (lit by what works it) draws a copper bridge across to
/// close it between the terminals at its sides.
pub(super) fn relay(name: &str) -> BrickShape {
    logic(name, c::DARK_GREY, |i| {
        i.block(7, 2, 13, 3, c::ORANGE);
        i.fibre(8, 3, 12, 5, Signal::A);
        i.block(7, 5, 13, 6, c::ORANGE);
        i.block(9, 6, 11, 9, c::DARK_GREY);
        i.block(1, 7, 4, 13, c::COPPER);
        i.block(16, 7, 19, 13, c::COPPER);
        i.put(4, 9, 16, 11, 2, c::COPPER);
        let k = i.boxes.len() - 1;
        i.looks.push((k, Look::Show(Cue::Active, true)));
        i.put(4, 13, 16, 15, 2, c::COPPER);
        let k = i.boxes.len() - 1;
        i.looks.push((k, Look::Show(Cue::Active, false)));
    })
}

/// A light relay (§5.3): the light from its back to its front through a
/// shutter of two blades, drawn apart while it has power and either side
/// is on.
pub(super) fn relay_optic(name: &str) -> BrickShape {
    logic(name, c::TEAL, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 12, Signal::A);
        for side in [2, 3] {
            i.port(side, false);
        }
        i.fibre(3, 9, 6, 11, Signal::B);
        i.fibre(14, 9, 17, 11, Signal::B);
        i.block(6, 8, 8, 12, c::ORANGE);
        i.block(12, 8, 14, 12, c::ORANGE);
        i.show([5, 12, 10, 14], c::BLACK, Cue::Active, false);
        i.show([10, 12, 15, 14], c::BLACK, Cue::Active, false);
        i.show([2, 12, 7, 14], c::BLACK, Cue::Active, true);
        i.show([13, 12, 18, 14], c::BLACK, Cue::Active, true);
        i.fibre(9, 14, 11, 17, Signal::Out);
        i.port(1, true);
        i.led();
    })
}

/// A changeover light relay (§5.3): the light from its back meets a
/// mirror that turns it out of its right; while it has power and its left
/// is on, the mirror swings aside and it goes on out of its front.
pub(super) fn relay_changeover(name: &str) -> BrickShape {
    logic(name, c::SAND_GREEN, |i| {
        i.port(0, false);
        i.fibre(9, 3, 11, 8, Signal::A);
        i.port(2, false);
        i.fibre(3, 9, 5, 11, Signal::B);
        i.block(5, 7, 7, 11, c::ORANGE);
        // The mirror, from its pivot by the coil: across the light...
        for k in 0..3 {
            i.show(
                [7 + 2 * k, 7 + 2 * k, 9 + 2 * k, 9 + 2 * k],
                c::METAL,
                Cue::Active,
                false,
            );
        }
        // ...or swung along it.
        i.show([8, 7, 9, 14], c::METAL, Cue::Active, true);
        i.fibre(9, 13, 11, 17, Signal::Out);
        i.port(1, true);
        i.fibre(13, 9, 17, 11, Signal::Alt);
        i.port(3, true);
        i.led();
    })
}

/// A wire connector: a 2 × 2, two plates high, whose wire leaves from
/// the middle of its front (-z), with metal contacts round its back studs.
pub(super) fn wire_connector(name: &str) -> BrickShape {
    let (w, h) = (2 * S, 2 * P);
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, h, w)],
        connectors(2, 2, Some(h), true),
    );
    s.solid = vec![
        bx(0, 0, 0, w, h, S),
        bx(0, 0, S, w, h - 1, w),
        bx(1, h - 1, S + 1, S - 1, h, w - 1),
        bx(S + 1, h - 1, S + 1, w - 1, h, w - 1),
        bx(0, h - 1, S, 1, h, w),
        bx(S - 1, h - 1, S, S + 1, h, w),
        bx(w - 1, h - 1, S, w, h, w),
        bx(1, h - 1, S, S - 1, h, S + 1),
        bx(S + 1, h - 1, S, w - 1, h, S + 1),
        bx(1, h - 1, w - 1, S - 1, h, w),
        bx(S + 1, h - 1, w - 1, w - 1, h, w),
    ];
    paint(
        s,
        |i| {
            if i == 2 || i == 3 {
                c::METAL
            } else {
                c::DARK_GREY
            }
        },
        11,
        c::DARK_GREY,
    )
}

/// A light pipe `studs` long along z that lies between two rows of
/// studs, half a stud over from them: so it meets the middle of a 2 × 2
/// gate's side. It's held by the studs along its edges.
pub(super) fn pipe(name: &str, studs: i32) -> BrickShape {
    let l = studs * S;
    let mut conns = Vec::new();
    for z in 0..studs {
        for x in [0, S] {
            conns.push(Connector {
                pos: IVec3::new(x, 0, z * S + S / 2),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            });
        }
    }
    let mut s = BrickShape::new(name, vec![bx(0, 0, 0, S, P, l)], conns);
    s.solid = vec![bx(3, 0, 0, 7, P, l)];
    // A clip out to each side's studs.
    for z in 0..studs {
        let z = z * S + S / 2;
        s.solid.push(bx(0, 0, z - 1, 3, 1, z + 1));
        s.solid.push(bx(7, 0, z - 1, S, 1, z + 1));
    }
    s
}

/// A fibre hub: a 2 × 2 plate that fibres plug into at the middle of any
/// side, or on top, and light pipes meet; all of them carry one signal.
pub(super) fn fiber_hub(name: &str) -> BrickShape {
    let w = 2 * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, P, w)],
        connectors(2, 2, None, true),
    );
    s.solid = vec![
        bx(0, 0, 0, w, P - 1, w),
        // A socket on top, and a mouth at the middle of each side.
        bx(7, P - 1, 7, 13, P, 13),
        bx(8, P - 1, 0, 12, P, 2),
        bx(8, P - 1, w - 2, 12, P, w),
        bx(0, P - 1, 8, 2, P, 12),
        bx(w - 2, P - 1, 8, w, P, 12),
    ];
    paint(
        s,
        |i| if i == 0 { c::MEDIUM_BLUE } else { c::BLACK },
        6,
        c::MEDIUM_BLUE,
    )
}

/// A key sensor (§5.3): a 2 × 2 plate with a key cap on it, on while the
/// pilot of the vehicle it's built into holds the key it's set to, which
/// its cap shows.
pub(super) fn key_sensor(name: &str) -> BrickShape {
    let w = 2 * S;
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, w, 2 * P, w)],
        connectors(2, 2, None, true),
    );
    s.solid = vec![
        bx(0, 0, 0, w, P, w),
        bx(3, P, 3, w - 3, 2 * P - 1, w - 3),
        bx(3, 2 * P - 1, 3, w - 3, 2 * P, w - 3),
    ];
    let mut s = paint(
        s,
        |i| if i == 0 { c::DARK_GREY } else { c::LIGHT_GREY },
        3,
        c::DARK_GREY,
    );
    if let Some(p) = &mut s.paint {
        p.label = Some(2);
    }
    s
}

/// A spring or drain (the server's `flow.rs`): a 1 × 1 tile, with no
/// studs so water lies on it, that keeps the water cell on top of it full
/// or empties it. A spring is a blue rim round a stepped glass dome that
/// turns blue while it runs; a drain a dark grate in a blue rim over a
/// black hole, blue under the bars while it runs.
pub(super) fn tap(name: &str, spring: bool) -> BrickShape {
    // Each box, its colour, and whether it shows only while running (or
    // only at rest).
    let mut parts: Vec<(UnitBox, Colour, Option<bool>)> = Vec::new();
    let top = if spring { 2 } else { P };
    let (floor, rim) = if spring {
        (c::DARK_BLUE, c::MEDIUM_BLUE)
    } else {
        (c::BLACK, c::DARK_BLUE)
    };
    parts.push((bx(0, 0, 0, S, 1, S), floor, None));
    for b in [
        bx(0, 1, 0, S, top, 1),
        bx(0, 1, S - 1, S, top, S),
        bx(0, 1, 1, 1, top, S - 1),
        bx(S - 1, 1, 1, S, top, S - 1),
    ] {
        parts.push((b, rim, None));
    }
    if spring {
        for (running, colour) in [(true, c::BLUE_GLASS), (false, c::GLASS)] {
            for k in 0..3 {
                parts.push((
                    bx(2 + k, 1 + k, 2 + k, 8 - k, 2 + k, 8 - k),
                    colour,
                    Some(running),
                ));
            }
        }
    } else {
        for a in [3, 6] {
            parts.push((bx(a, 2, 1, a + 1, 3, S - 1), c::DARK_GREY, None));
            parts.push((bx(1, 3, a, S - 1, P, a + 1), c::DARK_GREY, None));
        }
        parts.push((bx(1, 1, 1, S - 1, 2, S - 1), c::MEDIUM_BLUE, Some(true)));
    }
    let mut s = BrickShape::new(
        name,
        vec![bx(0, 0, 0, S, P, S)],
        connectors(1, 1, None, true),
    );
    let n = parts.len();
    s.solid = parts.iter().map(|p| p.0).collect();
    let looks = parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, Look::Show(Cue::Active, p.2?))))
        .collect();
    let mut s = paint(s, |i| parts[i].1, n, rim);
    s.paint.as_mut().unwrap().looks = looks;
    s
}

/// A lamp hood: a cup four studs across, open on one side (its local +Y), with
/// a mirror inside and an axle socket in its floor. There's room in it for a
/// lamp two studs across, and what turns its axle turns it round the lamp,
/// slowly, through the worm drive of a turntable.
pub(super) fn lamp_hood(name: &str) -> BrickShape {
    const M: i32 = super::machines::M;
    // Round it from one edge of the opening to the other, in and out.
    #[rustfmt::skip]
    const IN: [(i32, i32); 11] = [
        (-14, 10), (-17, 3), (-16, -4), (-13, -11), (-7, -15), (0, -17),
        (7, -15), (13, -11), (16, -4), (17, 3), (14, 10),
    ];
    #[rustfmt::skip]
    const OUT: [(i32, i32); 11] = [
        (-16, 11), (-19, 3), (-18, -5), (-15, -12), (-8, -17), (0, -19),
        (8, -17), (15, -12), (18, -5), (19, 3), (16, 11),
    ];
    let (w, floor, high) = (2 * M, P, 2 * M - 2);
    let at = |(x, y): (i32, i32), z: i32| IVec3::new(M + x, M + y, z);
    let (mut faces, mut paints) = (Vec::new(), Vec::new());
    let round = super::shapes::round(M, M, 19);
    super::machines::prism((M, M), &round, floor, 1, 1, &mut faces, &mut paints);
    let mut face = |corners: [IVec3; 4], out: IVec3, paint: u8| {
        faces.push(ShapeFace::facing(corners, 0, out));
        paints.push(paint);
    };
    for k in 0..IN.len() - 1 {
        let (i, j, o, p) = (IN[k], IN[k + 1], OUT[k], OUT[k + 1]);
        let away = IVec3::new(o.0 + p.0, o.1 + p.1, 0);
        // The mirror, and the back of it.
        face(
            [at(i, floor), at(j, floor), at(j, high), at(i, high)],
            -away,
            0,
        );
        face(
            [at(o, floor), at(p, floor), at(p, high), at(o, high)],
            away,
            1,
        );
        face(
            [at(i, high), at(j, high), at(p, high), at(o, high)],
            IVec3::Z,
            1,
        );
    }
    for (i, o) in [(IN[0], OUT[0]), (IN[10], OUT[10])] {
        face(
            [at(i, floor), at(o, floor), at(o, high), at(i, high)],
            IVec3::Y,
            1,
        );
    }
    let mut on = super::machines::axle_ends((M, M), P);
    on.truncate(1);
    for (x, y) in [(-5, -5), (5, -5), (-5, 5), (5, 5)] {
        on.push(Connector {
            pos: at((x, y), P),
            dir: Dir::PosZ,
            kind: ConnectorKind::Stud,
        });
    }
    let mut s = special(
        name,
        vec![
            bx(0, 0, 0, w, w, P),
            bx(0, 0, P, S, w, w),
            bx(3 * S, 0, P, w, w, w),
            bx(S, 0, P, 3 * S, S, w),
            bx(S, 3 * S, P, 3 * S, w, w),
        ],
        // The mirror's back first: it's metal by that.
        vec![
            bx(S, 2, P, 3 * S, 5, high),
            bx(2, 10, P, 5, 28, high),
            bx(35, 10, P, 38, 28, high),
            bx(7, 7, 0, 33, 33, P),
        ],
        faces,
        on,
    );
    s.face_paint = paints;
    s.paint = Some(own_colours(vec![
        c::METAL,
        c::DARK_GREY,
        c::METAL,
        c::DARK_GREY,
    ]));
    super::machines::kinetic(s, crate::kinetic::KineticKind::Hood, (M, M), true)
}

/// Colours of its own for a shape that's drawn in `faces`.
fn own_colours(boxes: Vec<Colour>) -> Paint {
    Paint {
        studs: boxes[0],
        boxes,
        gauge: Vec::new(),
        label: None,
        looks: Vec::new(),
    }
}
