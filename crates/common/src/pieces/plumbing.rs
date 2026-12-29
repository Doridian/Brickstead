//! Pipes, mouths, pumps, valves and tanks (`plumb.rs`): metal and glass,
//! with arms, arrows and water that show what they do.

use super::electric::paint;
use super::*;
use crate::plumb::{FOOT, Fixture, LID, all as fixtures};

/// A pipe's sides: six units thick, its middle a plate up.
const LO: i32 = 2;
const HI: i32 = 8;

/// Boxes, each in its colour, and which show only at times.
#[derive(Default)]
struct Made {
    boxes: Vec<UnitBox>,
    colours: Vec<Colour>,
    looks: Vec<(usize, Look)>,
}

impl Made {
    fn put(&mut self, b: UnitBox, colour: Colour) -> usize {
        self.boxes.push(b);
        self.colours.push(colour);
        self.boxes.len() - 1
    }

    fn show(&mut self, b: UnitBox, colour: Colour, look: Look) {
        let i = self.put(b, colour);
        self.looks.push((i, look));
    }

    /// It as a piece called `name` that takes up `f`'s box, with its studs
    /// `top`, and held from below if `under`.
    fn done(self, name: &str, f: Fixture, top: Colour, under: bool) -> BrickShape {
        let size = f.size();
        let (x, z) = (size.x / S, size.z / S);
        let mut conns = connectors(x, z, Some(size.y), true);
        if !under {
            conns.retain(|c| c.kind != ConnectorKind::AntiStud);
        }
        let mut s = BrickShape::new(name, vec![UnitBox::new(IVec3::ZERO, size)], conns);
        let n = self.boxes.len();
        s.solid = self.boxes;
        let colours = self.colours;
        let mut s = paint(s, |i| colours[i], n, top);
        s.paint.as_mut().expect("just painted").looks = self.looks;
        s
    }
}

/// An arm out to the side of the stud at `z` that's towards `dir`, with a
/// collar at its end; shown while `cue` is.
fn arm(m: &mut Made, dir: Dir, z: i32, cue: Option<Cue>) {
    let (a, b) = (LO + 1, HI - 1);
    let (tube, collar) = match dir {
        Dir::PosX => (
            bx(HI, 2, z + a, S - 1, 6, z + b),
            bx(S - 1, 1, z + 2, S, 7, z + 8),
        ),
        Dir::NegX => (bx(1, 2, z + a, LO, 6, z + b), bx(0, 1, z + 2, 1, 7, z + 8)),
        Dir::PosZ => (
            bx(a, 2, z + HI, b, 6, z + S - 1),
            bx(2, 1, z + S - 1, 8, 7, z + S),
        ),
        _ => (bx(a, 2, z + 1, b, 6, z + LO), bx(2, 1, z, 8, 7, z + 1)),
    };
    for (b, colour) in [(tube, c::METAL), (collar, c::DARK_GREY)] {
        match cue {
            Some(cue) => m.show(b, colour, Look::Show(cue, true)),
            None => {
                m.put(b, colour);
            }
        }
    }
}

/// The body of a pipe over the stud at `z`, on its foot, and what its stud
/// stands on.
fn hub(m: &mut Made, z: i32) {
    m.put(bx(LO, 1, z + LO, HI, 7, z + HI), c::METAL);
    m.put(
        bx(LO + 1, 0, z + LO + 1, HI - 1, 1, z + HI - 1),
        c::DARK_GREY,
    );
    m.put(bx(1, 7, z + 1, S - 1, 8, z + S - 1), c::DARK_GREY);
}

fn pipe(name: &str, f: Fixture, studs: i32) -> BrickShape {
    let mut m = Made::default();
    for k in 0..studs {
        let z = k * S;
        hub(&mut m, z);
        for (dir, bit) in [(Dir::PosX, 2 * k), (Dir::NegX, 2 * k + 1)] {
            arm(&mut m, dir, z, Some(Cue::Joint(bit as u8)));
        }
        if k > 0 {
            m.put(bx(LO + 1, 2, z - LO, HI - 1, 6, z + LO), c::METAL);
        }
    }
    let end = |bit| (studs == 1).then_some(Cue::Joint(bit));
    arm(&mut m, Dir::PosZ, (studs - 1) * S, end(8));
    arm(&mut m, Dir::NegZ, 0, end(9));
    m.done(name, f, c::METAL, true)
}

/// Where a line opens: a pipe with a wide rim, black inside, at its front or
/// underneath.
fn mouth(name: &str, f: Fixture, down: bool) -> BrickShape {
    let mut m = Made::default();
    for (dir, bit) in [(Dir::PosX, 0), (Dir::NegX, 1), (Dir::NegZ, 9)] {
        arm(&mut m, dir, 0, Some(Cue::Joint(bit)));
    }
    if down {
        arm(&mut m, Dir::PosZ, 0, Some(Cue::Joint(8)));
        m.put(bx(LO, 2, LO, HI, 7, HI), c::METAL);
        m.put(bx(1, 7, 1, S - 1, 8, S - 1), c::DARK_GREY);
        m.put(bx(3, 1, 3, 7, 2, 7), c::BLACK);
        for b in [
            bx(1, 0, 1, 9, 2, 3),
            bx(1, 0, 7, 9, 2, 9),
            bx(1, 0, 3, 3, 2, 7),
            bx(7, 0, 3, 9, 2, 7),
        ] {
            m.put(b, c::MEDIUM_BLUE);
        }
    } else {
        m.put(bx(LO, 1, LO, HI, 7, S - 2), c::METAL);
        m.put(bx(LO + 1, 0, LO + 1, HI - 1, 1, HI - 1), c::DARK_GREY);
        m.put(bx(1, 7, 1, S - 1, 8, S - 1), c::DARK_GREY);
        m.put(bx(3, 2, S - 2, 7, 6, S - 1), c::BLACK);
        for b in [
            bx(1, 0, S - 2, 9, 2, S),
            bx(1, 6, S - 2, 9, 7, S),
            bx(1, 2, S - 2, 3, 6, S),
            bx(7, 2, S - 2, 9, 6, S),
        ] {
            m.put(b, c::MEDIUM_BLUE);
        }
    }
    m.done(name, f, c::METAL, !down)
}

/// A pump: a pipe from its back to its front through a round housing, with a
/// motor over it and on either side an arrow the way it pumps, green while it
/// could.
fn pump(name: &str, f: Fixture, back: bool) -> BrickShape {
    let mut m = Made::default();
    let l = 3 * S;
    arm(&mut m, Dir::NegZ, 0, None);
    arm(&mut m, Dir::PosZ, 2 * S, None);
    m.put(bx(LO, 1, LO, HI, 7, 7), c::METAL);
    m.put(bx(LO, 1, l - 7, HI, 7, l - LO), c::METAL);
    // The housing, and the motor's.
    m.put(bx(1, 0, 1, S - 1, 1, l - 1), c::DARK_GREY);
    m.put(bx(1, 1, 7, S - 1, 8, l - 7), c::MEDIUM_BLUE);
    m.put(bx(1, 8, 5, S - 1, 15, l - 5), c::DARK_GREY);
    for z in [8, 12, 16, 20] {
        m.put(bx(0, 9, z, 1, 14, z + 2), c::METAL);
        m.put(bx(S - 1, 9, z, S, 14, z + 2), c::METAL);
    }
    m.put(bx(1, 15, 1, S - 1, 16, l - 1), c::DARK_GREY);
    for z in [1, l - 5] {
        m.put(bx(3, 7, z + 1, 7, 15, z + 3), c::METAL);
    }
    // The arrow: a shaft, and a head narrowing to its tip, standing
    // out of the housing's sides.
    for (running, colour) in [(true, c::LIME), (false, c::WHITE)] {
        let mut row = |z0: i32, z1: i32, half: i32| {
            let (z0, z1) = if back { (l - z1, l - z0) } else { (z0, z1) };
            m.show(
                bx(0, 4 - half, z0, S, 4 + half, z1),
                colour,
                Look::Show(Cue::Active, running),
            );
        };
        row(9, 15, 1);
        row(15, 17, 3);
        row(17, 19, 2);
        row(19, 21, 1);
    }
    m.done(name, f, c::DARK_GREY, true)
}

/// A valve: a pipe with a wheel over it, along the pipe while it's open and
/// green, across it and red while it's shut.
fn valve(name: &str, f: Fixture, open: bool) -> BrickShape {
    let mut m = Made::default();
    m.put(bx(LO - 1, 0, LO - 1, HI + 1, 8, HI + 1), c::METAL);
    arm(&mut m, Dir::PosZ, 0, None);
    arm(&mut m, Dir::NegZ, 0, None);
    m.put(bx(4, 8, 4, 6, 15, 6), c::DARK_GREY);
    let (bar, colour) = if open {
        (bx(3, 10, 0, 7, 13, S), c::LIME)
    } else {
        (bx(0, 10, 3, S, 13, 7), c::RED)
    };
    m.put(bar, colour);
    m.put(bx(2, 15, 2, 8, 16, 8), c::DARK_GREY);
    m.done(name, f, c::DARK_GREY, true)
}

/// A tank: glass between a metal foot, which the pipes go into, and a lid.
fn tank(name: &str, f: Fixture) -> BrickShape {
    let mut m = Made::default();
    let IVec3 { x: w, y: h, .. } = f.size();
    m.put(bx(0, 0, 0, w, FOOT, w), c::METAL);
    m.put(bx(0, h - LID, 0, w, h, w), c::METAL);
    let (a, b) = (FOOT, h - LID);
    m.show(bx(1, a, 1, w - 1, b, w - 1), c::BLUE, Look::Level);
    for side in [
        bx(0, a, 0, w, b, 1),
        bx(0, a, w - 1, w, b, w),
        bx(0, a, 1, 1, b, w - 1),
        bx(w - 1, a, 1, w, b, w - 1),
    ] {
        m.put(side, c::GLASS);
    }
    m.done(name, f, c::METAL, true)
}

pub(super) fn all() -> Vec<BrickShape> {
    (fixtures())
        .map(|(name, f)| match f {
            Fixture::Pipe(n) => pipe(name, f, n as i32),
            Fixture::Mouth { down } => mouth(name, f, down),
            Fixture::Pump { back } => pump(name, f, back),
            Fixture::Valve { open } => valve(name, f, open),
            Fixture::Tank(_) => tank(name, f),
        })
        .collect()
}
