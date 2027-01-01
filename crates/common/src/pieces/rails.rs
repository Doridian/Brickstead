//! Pieces of railways: track, straight, bent, climbing and with points, the
//! wheels that hold to it, and couplers that hold wagons together. The ways
//! along the track are in `rail.rs`.

use glam::DVec3;

use super::machines::{M, axle_ends, kinetic, outline};
use super::slides::boxes;
use super::*;
use crate::rail::{GAUGE, Line, MID, OVER, Rail, TOP, WHEEL};

/// How far a rail reaches to either side of its middle.
const HALF: i32 = 2;
/// How far apart sleepers are, how long and wide (half), and how high.
const APART: f64 = 20.0;
const SLEEPER: (i32, i32) = (48, 4);
const SLEEPERS: i32 = P + 1;
/// How far the flanges of a wheel reach past where it rolls.
const FLANGE: i32 = 3;
/// A coupler: how long its arm is, and where its middle is.
pub const ARM: i32 = 40;
const MIDDLE: i32 = S;

pub(super) fn all() -> Vec<BrickShape> {
    let mut all: Vec<_> = Rail::ALL.iter().map(|r| track(r.0)).collect();
    all.push(wheel());
    all.push(coupler());
    all
}

/// Faces, and the colours of those that aren't the brick's own.
#[derive(Default)]
struct Drawn {
    faces: Vec<ShapeFace>,
    own: Vec<Option<Colour>>,
}

impl Drawn {
    fn face(&mut self, corners: [IVec3; 4], edges: u8, out: IVec3, own: Option<Colour>) {
        self.faces.push(ShapeFace::facing(corners, edges, out));
        self.own.push(own);
    }

    /// A bar with these corners (the lower four round, then those over them),
    /// but for the sides that aren't `shown`: below, above, and the four from
    /// that of the first two corners on.
    fn bar(&mut self, c: [IVec3; 8], shown: [bool; 6], own: Option<Colour>) {
        let mid = c.iter().sum::<IVec3>();
        let sides = [
            [0, 1, 2, 3],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        for (side, _) in sides.iter().zip(shown).filter(|s| s.1) {
            let corners = side.map(|k| c[k]);
            let out = corners.iter().sum::<IVec3>() * 2 - mid;
            self.face(corners, 0, out, own);
        }
    }

    /// What's from `across.0` to `across.1` of the way along `line` from `s`
    /// to `t`, and from `up.0` to `up.1` over its foot.
    fn along(
        &mut self,
        line: Line,
        (s, t): (f64, f64),
        across: (i32, i32),
        up: (i32, i32),
        shown: [bool; 6],
        own: Option<Colour>,
    ) {
        let at = |s: f64, a: i32, y: i32| {
            let w = line.way(s);
            let p = w.at + w.left() * a as f64 + DVec3::Y * (y - TOP) as f64;
            // (So that halves go the same way whatever works them out.)
            (p + 1e-6).round().as_ivec3()
        };
        let ring = |y| {
            [
                at(s, across.0, y),
                at(s, across.1, y),
                at(t, across.1, y),
                at(t, across.0, y),
            ]
        };
        let (l, h) = (ring(up.0), ring(up.1));
        let c = [l[0], l[1], l[2], l[3], h[0], h[1], h[2], h[3]];
        self.bar(c, shown, own);
    }
}

fn track(rail: Rail) -> BrickShape {
    let mut d = Drawn::default();
    for (k, &line) in rail.lines().iter().enumerate() {
        lay(&mut d, line, k == 0);
    }
    if rail.is_points() {
        // (Which way they're set.)
        let on = matches!(rail, Rail::LeftOn | Rail::RightOn);
        let colour = if on { c::GREEN } else { c::YELLOW };
        let line = rail.lines()[0];
        for (k, half) in [8, 8, 8, 5, 2].into_iter().enumerate() {
            let s = 20.0 + 12.0 * k as f64;
            let part = (s, s + 12.0);
            d.along(line, part, (-half, half), (P, 7), [true; 6], Some(colour));
        }
    }
    let (filled, feet) = bed(rail);
    let solid = match rail {
        Rail::Straight | Rail::Short => vec![filled[0]],
        _ => Vec::new(),
    };
    let mut holds = joints(rail);
    holds.extend(feet);
    let mut s = special(rail.name(), filled, solid, Vec::new(), holds);
    // (Where it's steep the rails are higher than its boxes, which wheels
    // mustn't catch on.)
    let top = d.faces.iter().flat_map(|f| f.corners).map(|c| c.y).max();
    s.bounds.max.y = s.bounds.max.y.max(top.unwrap_or(0));
    s.faces = d.faces;
    s.face_own = d.own;
    s
}

/// Draw the bed, sleepers and rails along `line`; the rails lie a little lower
/// if it isn't the way that's `set`.
fn lay(d: &mut Drawn, line: Line, set: bool) {
    let long = line.long();
    let parts = match line {
        Line::Straight { .. } | Line::Ramp => 1,
        Line::Bend { radius, .. } if radius < 200 => 8,
        Line::Bend { .. } => 12,
        _ => 8,
    };
    let top = if set { TOP } else { TOP - 1 };
    for k in 0..parts {
        let part = [k, k + 1].map(|k| long * k as f64 / parts as f64);
        let part = (part[0], part[1]);
        // (Its ends only where it ends.)
        let ends = [true, true, k == 0, true, k == parts - 1, true];
        d.along(line, part, (-MID, MID), (0, P), ends, None);
        for side in [-GAUGE, GAUGE] {
            let mut shown = ends;
            shown[0] = false;
            let across = (side - HALF, side + HALF);
            d.along(line, part, across, (P, top), shown, Some(c::METAL));
        }
    }
    let n = (long / APART).round();
    for k in 0..n as i32 {
        let s = (k as f64 + 0.5) * long / n;
        let (half, wide) = (SLEEPER.0, SLEEPER.1 as f64);
        let shown = [false, true, true, true, true, true];
        let part = (s - wide, s + wide);
        let up = (P, SLEEPERS);
        d.along(line, part, (-half, half), up, shown, Some(c::PLANKS));
    }
}

/// The boxes of a piece of track, the bed's first, and the anti-studs under
/// it.
fn bed(rail: Rail) -> (Vec<UnitBox>, Vec<Connector>) {
    let lines = rail.lines();
    let size = match lines {
        [line] => match *line {
            Line::Straight { long, .. } => IVec3::new(2 * MID, TOP, long),
            Line::Bend { radius, .. } => IVec3::new(radius + MID, TOP, radius + MID),
            _ => {
                let up = line.rise(line.long()).0.round() as i32;
                IVec3::new(2 * MID, up + TOP, line.long() as i32)
            }
        },
        _ => IVec3::new(OVER, TOP, OVER),
    };
    // How high the bed's foot is at (x, z), if it's there, and how far it is
    // from the middle of the nearest rail.
    let at = |x: f64, z: f64| {
        let near = lines.iter().filter_map(|line| {
            let p = DVec3::new(x, 0.0, z);
            let s = line.beside(p);
            let w = line.way(s);
            let off = (p - w.at).dot(w.left()).abs();
            let on = (0.0..=line.long()).contains(&s) && off < MID as f64 + 0.5;
            // (What goes up does so in plates, and stays under the rails.)
            let low = line.rise(s - S as f64 / 2.0).0.max(0.0) + 0.5;
            let foot = (low as i32).div_euclid(P) * P;
            on.then_some((foot, (off - GAUGE as f64).abs()))
        });
        near.reduce(|a, b| (a.0, a.1.min(b.1)))
    };
    // (Rails that climb have none: in steps, they'd catch what hangs low
    // between the wheels.)
    let climbs = matches!(rail, Rail::Foot | Rail::Ramp | Rail::Head);
    let mut filled = boxes(size, |p| {
        at(p.x, p.z).is_some_and(|(foot, off)| {
            let up = p.y as i32 - foot;
            (0..P).contains(&up) || (P..TOP).contains(&up) && off < 6.0 && !climbs
        })
    });
    // (Straight rails aren't as wide as a stud.)
    if let [Line::Straight { long, .. }] = *lines {
        filled = vec![bx(0, 0, 0, 2 * MID, P, long)];
        for x in [MID - GAUGE, MID + GAUGE] {
            filled.push(bx(x - HALF, P, 0, x + HALF, TOP, long));
        }
    }
    let half = S / 2;
    let feet = (0..size.z / S).flat_map(|z| (0..size.x / S).map(move |x| (x, z)));
    let feet = feet.filter_map(|(x, z)| {
        let (x, z) = (x * S + half, z * S + half);
        let (foot, _) = at(x as f64, z as f64)?;
        Some(Connector {
            pos: IVec3::new(x, foot, z),
            dir: Dir::NegY,
            kind: ConnectorKind::AntiStud,
        })
    });
    (filled, feet.collect())
}

/// What its ends hold on to those of other pieces with: in another place
/// where it's steep than where it's level, as one doesn't go on from the
/// other.
fn joints(rail: Rail) -> Vec<Connector> {
    let mut out: Vec<Connector> = Vec::new();
    for &line in rail.lines() {
        for (s, way) in [(0.0, -1.0), (line.long(), 1.0)] {
            let w = line.way(s);
            let steep = line.rise(s).1 > 0.0;
            let low = if steep { TOP } else { TOP - 2 };
            let level = (w.along * way).with_y(0.0).normalize().round();
            let end = Connector {
                pos: (w.at + 1e-6).round().as_ivec3() - IVec3::Y * low,
                dir: Dir::from_vec(level.as_ivec3()).expect("its ends are square"),
                kind: ConnectorKind::Axle,
            };
            if !out.contains(&end) {
                out.push(end);
            }
        }
    }
    out
}

/// A wheel for rails, a module wide, on an axle: a flange at either side keeps
/// it on its rail, whichever way round it's put.
fn wheel() -> BrickShape {
    let (r, n) = (WHEEL + FLANGE, 24);
    let c = (r, r);
    let ring = |r: f32| outline(c, n, |i| (i as f32 / n as f32, r));
    let (rim, tread, hub) = (ring(r as f32), ring(WHEEL as f32), ring(12.0));
    let at = |p: (i32, i32), z: i32| IVec3::new(p.0, p.1, z);
    let (mut faces, mut paints) = (Vec::new(), Vec::new());
    let mut face = |corners, edges, out, paint| {
        faces.push(ShapeFace::facing(corners, edges, out));
        paints.push(paint);
    };
    let lip = 4;
    for i in 0..n {
        let j = (i + 1) % n;
        let out = at(rim[i], 0) + at(rim[j], 0) - at(c, 0) * 2;
        for (z, side) in [(0, IVec3::NEG_Z), (M, IVec3::Z)] {
            let quad = [at(hub[i], z), at(rim[i], z), at(rim[j], z), at(hub[j], z)];
            face(quad, 0b0010, side, 0);
            let fan = [at(c, z), at(hub[i], z), at(hub[j], z), at(hub[j], z)];
            face(fan, 0, side, if i % 6 < 2 { 0 } else { 1 });
        }
        for (a, b) in [(0, lip), (M - lip, M)] {
            let quad = [at(rim[i], a), at(rim[j], a), at(rim[j], b), at(rim[i], b)];
            face(quad, 0b0101, out, 0);
        }
        for (z, side) in [(lip, IVec3::Z), (M - lip, IVec3::NEG_Z)] {
            let quad = [
                at(tread[i], z),
                at(rim[i], z),
                at(rim[j], z),
                at(tread[j], z),
            ];
            face(quad, 0, side, 0);
        }
        let quad = [
            at(tread[i], lip),
            at(tread[j], lip),
            at(tread[j], M - lip),
            at(tread[i], M - lip),
        ];
        face(quad, 0, out, 2);
    }
    let mut s = special(
        "rail_wheel",
        vec![bx(0, 0, 0, 2 * r, 2 * r, M)],
        vec![bx(r - 3, r - 3, 0, r + 3, r + 3, M)],
        faces,
        axle_ends(c, M),
    );
    s.face_paint = paints;
    s.paint = Some(Paint {
        boxes: vec![c::DARK_GREY, c::BLACK, c::METAL],
        studs: c::DARK_GREY,
        gauge: Vec::new(),
        label: None,
        looks: Vec::new(),
    });
    kinetic(s, crate::kinetic::KineticKind::Wheel(WHEEL), c, true)
}

/// A plate with an arm out of it towards -z that has a magnet at its end.
fn coupler() -> BrickShape {
    let base = bx(0, 0, ARM, 2 * S, P, ARM + 2 * S);
    let arm = bx(MIDDLE - 3, 0, 4, MIDDLE + 3, P, ARM);
    let head = bx(MIDDLE - 6, 0, 0, MIDDLE + 6, P, 4);
    let mut ends = connectors(2, 2, Some(P), true);
    for c in &mut ends {
        c.pos.z += ARM;
    }
    let mut s = special(
        COUPLER,
        vec![base, arm, head],
        vec![base, arm, head],
        Vec::new(),
        ends,
    );
    s.paint = Some(Paint {
        boxes: vec![c::DARK_GREY, c::DARK_GREY, c::RED],
        studs: c::DARK_GREY,
        gauge: Vec::new(),
        label: None,
        looks: Vec::new(),
    });
    s
}

pub const COUPLER: &str = "coupler";
/// Where a coupler's magnet is, in its own frame: it faces -z.
pub const MAGNET: IVec3 = IVec3::new(MIDDLE, P / 2, 0);
