//! Pieces of water slides: round pipes, sloping and bent, an open chute and
//! a funnel. The way through them is in `slide.rs`. The water in them is a
//! film on the wall, drawn as running from the first corner of each of its
//! faces to the second (`slide_film` in `free.wgsl`).

use glam::DVec3;

use super::*;
use crate::slide::{
    BORE, BOWL, FUNNEL, FUNNEL_IN, FUNNEL_MID, FUNNEL_PIPE, FUNNEL_SIDE, LONG, MID, Slide, TURN,
    bowl,
};

/// A pipe from behind, twelve-sided, a side flat on the ground: its corners
/// outside and inside, from the one right of the bottom on round to the
/// left. (Across, +x being to the left, and up.)
const OUT: [(i32, i32); 12] = ring(30, 22, 8);
const IN: [(i32, i32); 12] = ring(25, 18, 7);
/// The sides that are wet, the lowest in the middle.
const WET: [usize; 5] = [10, 11, 0, 1, 2];
/// How high a chute's sides are.
const CHUTE: i32 = 6 * P;
/// How thick a funnel is, and where its legs are, out from its middle.
const THICK: i32 = 4;
const LEG: i32 = 70;

const fn ring(a: i32, b: i32, c: i32) -> [(i32, i32); 12] {
    [
        (-c, -a),
        (c, -a),
        (b, -b),
        (a, -c),
        (a, c),
        (b, b),
        (c, a),
        (-c, a),
        (-b, b),
        (-a, c),
        (-a, -c),
        (-b, -b),
    ]
}

pub(super) fn all() -> Vec<BrickShape> {
    let pipes = [
        Slide::Tube,
        Slide::Slope,
        Slide::Left,
        Slide::Right,
        Slide::Chute,
    ];
    let mut all: Vec<_> = pipes.into_iter().map(pipe).collect();
    all.push(funnel());
    all
}

/// Faces, and which of them are water.
#[derive(Default)]
struct Drawn {
    faces: Vec<ShapeFace>,
    wet: Vec<Option<Colour>>,
}

impl Drawn {
    fn face(&mut self, corners: [IVec3; 4], edges: u8, out: IVec3) {
        self.faces.push(ShapeFace::facing(corners, edges, out));
        self.wet.push(None);
    }

    /// Water on a wall from `a` to `b` along one edge of it and from `c` to
    /// `d` along the other.
    fn water(&mut self, [a, b, c, d]: [IVec3; 4], out: IVec3) {
        // (Either way round it has to begin with an edge along the way.)
        let turned = (b - a).cross(d - a).dot(out) >= 0;
        let corners = if turned { [a, b, d, c] } else { [c, d, b, a] };
        self.faces.push(ShapeFace { corners, edges: 0 });
        self.wet.push(Some(c::SLIDE_WATER));
    }

    fn block(&mut self, b: UnitBox) {
        let (lo, hi) = (b.min, b.max);
        let p = |x: bool, y: bool, z: bool| {
            IVec3::new(
                if x { hi.x } else { lo.x },
                if y { hi.y } else { lo.y },
                if z { hi.z } else { lo.z },
            )
        };
        for (a, b) in [(false, IVec3::NEG_X), (true, IVec3::X)] {
            let side = [
                p(a, false, false),
                p(a, true, false),
                p(a, true, true),
                p(a, false, true),
            ];
            self.face(side, 0b1111, b);
        }
        for (a, b) in [(false, IVec3::NEG_Z), (true, IVec3::Z)] {
            let side = [
                p(false, false, a),
                p(true, false, a),
                p(true, true, a),
                p(false, true, a),
            ];
            self.face(side, 0b1111, b);
        }
        let under = [
            p(false, false, false),
            p(true, false, false),
            p(true, false, true),
            p(false, false, true),
        ];
        self.face(under, 0b1111, IVec3::NEG_Y);
    }

    fn piece(
        self,
        name: &str,
        boxes: Vec<UnitBox>,
        solid: Vec<UnitBox>,
        holds: Vec<Connector>,
    ) -> BrickShape {
        let mut s = special(name, boxes, solid, self.faces, holds);
        s.face_own = self.wet;
        s
    }
}

/// The point (`across`, `up`) from the middle of the way after `s`.
fn off(slide: Slide, s: f64, (across, up): (i32, i32)) -> IVec3 {
    let w = slide.way(s);
    let left = DVec3::new(w.along.z, 0.0, -w.along.x).normalize();
    let p = w.at + left * across as f64 + DVec3::Y * up as f64;
    // (So that halves go the same way whatever works them out.)
    (p + 1e-6).round().as_ivec3()
}

/// A pipe's wall along `slide`, in `parts` straight ones, of the sides
/// numbered `sides`.
fn walls(d: &mut Drawn, slide: Slide, parts: i32, sides: &[usize]) {
    let at = |k: i32| slide.long() * k as f64 / parts as f64;
    for k in 0..parts {
        let (from, to) = (at(k), at(k + 1));
        for &i in sides {
            let n = (i + 1) % 12;
            let quad = |r: &[(i32, i32); 12]| {
                [(from, i), (to, i), (from, n), (to, n)].map(|(s, i)| off(slide, s, r[i]))
            };
            let mid = off(slide, (from + to) / 2.0, (0, 0));
            let [a, b, c, e] = quad(&OUT);
            d.face([a, b, e, c], 0, (a + b + c + e) / 4 - mid);
            let inner = quad(&IN);
            let [a, b, c, e] = inner;
            let to_mid = mid - (a + b + c + e) / 4;
            if WET.contains(&i) {
                d.water(inner, to_mid);
            } else {
                d.face([a, b, e, c], 0, to_mid);
            }
        }
    }
    for (s, way) in [(0.0, -1.0), (slide.long(), 1.0)] {
        let out = (slide.way(s).along * way * 100.0).as_ivec3();
        for &i in sides {
            let n = (i + 1) % 12;
            let p = |r: &[(i32, i32); 12], i: usize| off(slide, s, r[i]);
            d.face([p(&OUT, i), p(&OUT, n), p(&IN, n), p(&IN, i)], 0b0101, out);
        }
    }
}

/// The boxes of whatever `is` in, in studs and plates, up to `size`: as few
/// as it goes.
pub(super) fn boxes(size: IVec3, is: impl Fn(DVec3) -> bool) -> Vec<UnitBox> {
    let cell = IVec3::new(S, P, S);
    let n = size / cell;
    let at = |p: IVec3| ((p.y * n.z + p.z) * n.x + p.x) as usize;
    let all = |lo: IVec3, hi: IVec3| {
        (lo.y..hi.y)
            .flat_map(move |y| (lo.z..hi.z).map(move |z| (y, z)))
            .flat_map(move |(y, z)| (lo.x..hi.x).map(move |x| IVec3::new(x, y, z)))
    };
    let mid = |p: IVec3| (p * cell).as_dvec3() + cell.as_dvec3() / 2.0;
    let mut full: Vec<bool> = all(IVec3::ZERO, n).map(|p| is(mid(p))).collect();
    let mut out = Vec::new();
    for p in all(IVec3::ZERO, n) {
        if !full[at(p)] {
            continue;
        }
        let (lo, mut hi) = (p, p + 1);
        for axis in [0, 2, 1] {
            while hi[axis] < n[axis] {
                let (mut from, mut to) = (lo, hi);
                (from[axis], to[axis]) = (hi[axis], hi[axis] + 1);
                if !all(from, to).all(|p| full[at(p)]) {
                    break;
                }
                hi = to;
            }
        }
        all(lo, hi).for_each(|p| full[at(p)] = false);
        out.push(UnitBox::new(lo * cell, hi * cell));
    }
    out
}

/// Whether `p` is in the wall of a pipe along `slide`.
fn in_wall(slide: Slide, p: DVec3) -> bool {
    let s = slide.beside(p);
    if !(0.0..=slide.long()).contains(&s) {
        return false;
    }
    let off = p - slide.way(s).at;
    let (flat, up) = (off.x.hypot(off.z), off.y);
    let r = flat.hypot(up);
    // (In a bend a stud's corner may be nearer than its middle: what's beside
    // it mustn't come through the wall.)
    let out = if slide.turns() == 0.0 { 0.5 } else { 2.2 };
    (BORE - 0.4..MID as f64 + out).contains(&r)
}

/// What an end of a slide holds on to that of the next with.
fn joint(at: IVec3, along: DVec3) -> Connector {
    Connector {
        pos: at - IVec3::Y * (MID - 2),
        dir: Dir::from_vec(along.round().as_ivec3()).expect("its ends are square"),
        kind: ConnectorKind::Axle,
    }
}

fn foot(x: i32, z: i32) -> [Connector; 2] {
    [x, x + S].map(|x| Connector {
        pos: IVec3::new(x + S / 2, 0, z + S / 2),
        dir: Dir::NegY,
        kind: ConnectorKind::AntiStud,
    })
}

fn pipe(slide: Slide) -> BrickShape {
    let every: Vec<usize> = (0..12).collect();
    let (sides, parts) = match slide {
        Slide::Chute => (&WET[..], 1),
        Slide::Slope => (&every[..], 4),
        Slide::Left | Slide::Right => (&every[..], 8),
        _ => (&every[..], 1),
    };
    let mut d = Drawn::default();
    walls(&mut d, slide, parts, sides);
    let (begin, end) = slide.ends();
    let end = end.expect("a pipe has two ends");
    let turned = slide.turns() != 0.0;
    let wide = if turned { TURN as i32 + MID } else { 2 * MID };
    let long = if turned { wide } else { LONG };
    let high = match slide {
        Slide::Chute => CHUTE,
        _ => 2 * MID + (begin.at.y - end.at.y) as i32,
    };
    let size = IVec3::new(wide, high, long);
    let mut filled = boxes(size, |p| in_wall(slide, p));
    // What's surely filled: at each end, or all along one that's level, the
    // flat of its foot.
    let mut solid = Vec::new();
    let mut holds = vec![
        joint(begin.at.as_ivec3(), -begin.along),
        joint(end.at.as_ivec3(), end.along),
    ];
    let flat = |z0: i32, z1: i32| bx(MID - S, 0, z0, MID + S, P, z1);
    match slide {
        Slide::Tube | Slide::Chute => {
            solid.push(flat(0, LONG));
            holds.extend((0..LONG / S).flat_map(|z| foot(MID - S, z * S)));
        }
        Slide::Slope => solid.push(flat(LONG - S, LONG)),
        _ => {}
    }
    if slide == Slide::Slope {
        holds.extend(foot(MID - S, LONG - S));
    }
    if turned {
        // (Along the other way at its end.)
        let x = if slide == Slide::Left { wide - S } else { 0 };
        let b = bx(x, 0, TURN as i32 - S, x + S, P, TURN as i32 + S);
        solid.push(b);
        for z in [-S, 0] {
            holds.push(Connector {
                pos: IVec3::new(x + S / 2, 0, TURN as i32 + z + S / 2),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            });
        }
    }
    if slide == Slide::Tube {
        let top = 2 * MID;
        solid.push(bx(MID - S, top - P, 0, MID + S, top, LONG));
        holds.extend((0..LONG / S).flat_map(|z| {
            foot(MID - S, z * S).map(|c| Connector {
                pos: c.pos + IVec3::Y * top,
                dir: Dir::PosY,
                kind: ConnectorKind::Stud,
            })
        }));
    }
    // (Where the joint at a high end is.)
    if begin.at.y > end.at.y {
        let (x, y) = (begin.at.x as i32, begin.at.y as i32 - MID);
        solid.push(bx(x - S, y, 0, x + S, y + P, S / 2));
    }
    // (What's filled has to be in its boxes, whatever the grid makes of it.)
    for s in &solid {
        let held = |b: &UnitBox| s.min.cmpge(b.min).all() && s.max.cmple(b.max).all();
        if !filled.iter().any(held) {
            filled.push(*s);
        }
    }
    d.piece(slide.name(), filled, solid, holds)
}

/// A bowl one goes round in till it lets one through the hole in its middle,
/// on four legs, with a pipe into it over its rim.
fn funnel() -> BrickShape {
    let mid = FUNNEL_MID as i32;
    let mut d = Drawn::default();
    let every: Vec<usize> = (0..12).collect();
    walls(&mut d, Slide::Funnel, 1, &every);
    let n = 16;
    let p = |(r, y): (i32, i32), i: usize| {
        let (x, z) = round(mid, mid, r)[i % n];
        IVec3::new(x, y, z)
    };
    // Underneath, from the hole out to the rim.
    let rim = BOWL[BOWL.len() - 1];
    let mut under = vec![(BOWL[0].0, 0)];
    under.extend(BOWL[1..].iter().map(|&(r, y)| (r + THICK, y - THICK)));
    for i in 0..n {
        for w in BOWL.windows(2) {
            // (It runs round the way one comes in, and a little inwards.)
            let quad = [p(w[1], i + 1), p(w[1], i), p(w[0], i + 1), p(w[0], i)];
            let m = (quad[0] + quad[3]) / 2;
            d.water(quad, IVec3::new(mid - m.x, 100, mid - m.z));
        }
        for w in under.windows(2) {
            let quad = [p(w[0], i), p(w[0], i + 1), p(w[1], i + 1), p(w[1], i)];
            let m = (quad[0] + quad[2]) / 2;
            d.face(quad, 0, IVec3::new(m.x - mid, -100, m.z - mid));
        }
        let edge = (rim.0 + THICK, rim.1);
        let brim = [p(rim, i), p(rim, i + 1), p(edge, i + 1), p(edge, i)];
        d.face(brim, 0b0101, IVec3::Y);
        let low = (edge.0, rim.1 - THICK);
        let side = [p(low, i), p(low, i + 1), p(edge, i + 1), p(edge, i)];
        let m = (side[0] + side[2]) / 2;
        d.face(side, 0b0101, IVec3::new(m.x - mid, 0, m.z - mid));
        let (lip, hole) = (BOWL[0], under[0]);
        let side = [p(hole, i), p(hole, i + 1), p(lip, i + 1), p(lip, i)];
        let m = (side[0] + side[2]) / 2;
        d.face(side, 0b0101, IVec3::new(mid - m.x, 0, mid - m.z));
    }
    let mut filled = boxes(IVec3::new(FUNNEL, FUNNEL_IN + MID, FUNNEL), |q| {
        if q.z < FUNNEL_PIPE as f64 && in_wall(Slide::Funnel, q) {
            return true;
        }
        // (Two studs to a step: a box for each would be hundreds.)
        let two = 2.0 * S as f64;
        let wide = |v: f64| ((v / two).floor() + 0.5) * two - FUNNEL_MID;
        let r = wide(q.x).hypot(wide(q.z));
        let (top, _) = bowl(r);
        let out = (rim.0 + THICK) as f64;
        (BOWL[0].0 as f64..out).contains(&r) && (top - 20.0..top).contains(&q.y)
    });
    let mut holds = vec![joint(IVec3::new(FUNNEL_SIDE, FUNNEL_IN, 0), DVec3::NEG_Z)];
    let mut solid = vec![bx(
        FUNNEL_SIDE - S,
        FUNNEL_IN - MID,
        0,
        FUNNEL_SIDE + S,
        FUNNEL_IN - MID + P,
        FUNNEL_PIPE,
    )];
    let leg = [-1, 1].map(|k| mid + k * LEG);
    for (x, z) in leg.into_iter().flat_map(|x| leg.map(|z| (x, z))) {
        let b = bx(x - S, 0, z - S, x + S, 9 * P, z + S);
        d.block(b);
        solid.push(b);
        for z in [z - S, z] {
            holds.extend(foot(x - S, z));
        }
    }
    filled.extend(&solid);
    d.piece(Slide::Funnel.name(), filled, solid, holds)
}
