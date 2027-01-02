//! Pieces of water slides: round pipes, sloping and bent, an open chute and
//! a funnel. The way through them is in `slide.rs`. What runs down them is
//! the world's own water (`water.rs`): their boxes hold it in.

use glam::DVec3;

use super::*;
use crate::slide::{
    BORE, BOWL, FUNNEL, FUNNEL_IN, FUNNEL_MID, FUNNEL_PIPE, FUNNEL_SIDE, LIP, MID, SWAY, Slide,
    TURN, bowl,
};

/// A pipe from behind, twelve-sided, a side flat on the ground: its corners
/// outside and inside, from the one right of the bottom on round to the
/// left. (Across, +x being to the left, and up. Outside it's a little squarer
/// than round, for the studs of water in it to fit in its wall.)
const OUT: [(i32, i32); 12] = ring(30, 24, 10);
const IN: [(i32, i32); 12] = ring(25, 18, 7);
/// The sides a chute has, the lowest in the middle.
const LOWER: [usize; 5] = [10, 11, 0, 1, 2];
/// How high a chute's sides are.
const CHUTE: i32 = 6 * P;
/// How thick a funnel is at its rim, how deep it goes under its bowl (so that
/// the water in that doesn't show from below), and where its legs are, out
/// from its middle.
const THICK: i32 = 4;
const DEEP: i32 = 14;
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

/// The long ones and those that sway.
pub(super) fn longer() -> Vec<BrickShape> {
    let all = [Slide::Steep, Slide::Long, Slide::SwayLeft, Slide::SwayRight];
    all.into_iter().map(pipe).collect()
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

/// Its faces.
#[derive(Default)]
struct Drawn(Vec<ShapeFace>);

impl Drawn {
    fn face(&mut self, corners: [IVec3; 4], edges: u8, out: IVec3) {
        self.0.push(ShapeFace::facing(corners, edges, out));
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
        special(name, boxes, solid, self.0, holds)
    }
}

/// Whether `p` (of a piece's own frame) is in the wall of a pipe along
/// `slide`.
fn in_wall(slide: Slide, p: DVec3) -> bool {
    let s = slide.beside(p);
    if !(0.0..=slide.long()).contains(&s) {
        return false;
    }
    let off = p - slide.way(s).at;
    let (flat, up) = (off.x.hypot(off.z), off.y);
    let r = flat.hypot(up);
    // (Right at its bore there'd be room for a stud of water as far out as its
    // outside. A stud's corner may be nearer than its middle: what's beside it mustn't
    // come through the wall. Nor may water, which goes from stud to stud, so
    // where that stands it's a stud thick in a bend; and a slope goes down
    // more than a plate a stud.)
    let (bore, mid) = (BORE, MID as f64);
    let bent = slide.bends(0.0) != 0.0;
    let thick = match slide {
        _ if bent && up < 0.0 => bore - 0.4..bore + 9.7,
        _ if bent => bore - 1.0..mid + 2.2,
        Slide::Slope | Slide::Steep => bore - 0.4..mid + 6.0,
        _ => bore - 0.4..mid + 2.2,
    };
    thick.contains(&r)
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
            let [a, b, c, e] = quad(&IN);
            d.face([a, b, e, c], 0, mid - (a + b + c + e) / 4);
        }
        // What's open above has an edge along either side.
        if sides.len() < 12 {
            for i in [sides[0], (sides[sides.len() - 1] + 1) % 12] {
                let p = |r: &[(i32, i32); 12], s: f64| off(slide, s, r[i]);
                let rim = [p(&OUT, from), p(&OUT, to), p(&IN, to), p(&IN, from)];
                d.face(rim, 0b0101, IVec3::Y);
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
        Slide::Chute => (&LOWER[..], 1),
        Slide::Slope => (&every[..], 4),
        Slide::Left | Slide::Right | Slide::Steep => (&every[..], 8),
        Slide::Long => (&every[..], 6),
        Slide::SwayLeft | Slide::SwayRight => (&every[..], 8),
        _ => (&every[..], 1),
    };
    let mut d = Drawn::default();
    walls(&mut d, slide, parts, sides);
    let (begin, end) = slide.ends();
    let end = end.expect("a pipe has two ends");
    let turned = slide.turns() != 0.0;
    let sways = matches!(slide, Slide::SwayLeft | Slide::SwayRight);
    let wide = match () {
        () if turned => TURN as i32 + MID,
        () if sways => 2 * MID + SWAY,
        () => 2 * MID,
    };
    let long = if turned { wide } else { slide.long() as i32 };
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
    let low = end.at.x as i32;
    let flat = |z0: i32, z1: i32| bx(low - S, 0, z0, low + S, P, z1);
    match slide {
        Slide::Tube | Slide::Chute => {
            solid.push(flat(0, long));
            holds.extend((0..long / S).flat_map(|z| foot(MID - S, z * S)));
        }
        _ if !turned => {
            solid.push(flat(long - S, long));
            holds.extend(foot(low - S, long - S));
        }
        _ => {}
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
        solid.push(bx(MID - S, top - P, 0, MID + S, top, long));
        holds.extend((0..long / S).flat_map(|z| {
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
    under.extend(
        BOWL[1..]
            .iter()
            .map(|&(r, y)| (r + THICK, (y - DEEP).max(0))),
    );
    // (Not by where the pipe comes in.)
    let has_lip = |i: usize| {
        let m = (p(rim, i) + p(rim, i + 1)) / 2;
        m.z > 80 || (m.x - FUNNEL_SIDE).abs() > 45
    };
    for i in 0..n {
        for w in BOWL.windows(2) {
            let quad = [p(w[0], i), p(w[0], i + 1), p(w[1], i + 1), p(w[1], i)];
            let m = (quad[0] + quad[2]) / 2;
            d.face(quad, 0, IVec3::new(mid - m.x, 100, mid - m.z));
        }
        for w in under.windows(2) {
            let quad = [p(w[0], i), p(w[0], i + 1), p(w[1], i + 1), p(w[1], i)];
            let m = (quad[0] + quad[2]) / 2;
            d.face(quad, 0, IVec3::new(m.x - mid, -100, m.z - mid));
        }
        let up = if has_lip(i) { LIP } else { 0 };
        let (rim, edge) = ((rim.0, rim.1 + up), (rim.0 + THICK, rim.1 + up));
        if up > 0 {
            let foot = (rim.0, rim.1 - up);
            let side = [p(foot, i), p(foot, i + 1), p(rim, i + 1), p(rim, i)];
            let m = (side[0] + side[2]) / 2;
            d.face(side, 0b0100, IVec3::new(mid - m.x, 0, mid - m.z));
            // (Its ends.)
            for (next, at) in [((i + n - 1) % n, i), ((i + 1) % n, i + 1)] {
                if !has_lip(next) {
                    let out = (foot.0 + THICK, foot.1);
                    let end = [p(foot, at), p(out, at), p(edge, at), p(rim, at)];
                    let m = |k: usize| p(rim, k) + p(rim, k + 1);
                    d.face(end, 0b1111, m(next) - m(i));
                }
            }
        }
        let brim = [p(rim, i), p(rim, i + 1), p(edge, i + 1), p(edge, i)];
        d.face(brim, 0b0101, IVec3::Y);
        let low = (edge.0, rim.1 - up - DEEP);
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
        // (A stud to a step: two would be half as many boxes, but steps too
        // high for water to go round on.)
        let r = (q.x - FUNNEL_MID).hypot(q.z - FUNNEL_MID);
        // (The pipe's corners end short of the bowl. Nothing gets out there.)
        let beside = (q.x - FUNNEL_SIDE as f64).abs() < 45.0 && q.z < 80.0;
        if beside && q.z > FUNNEL_PIPE as f64 && (112.0..140.0).contains(&r) {
            // (A wall to either side: what came to lie on it would be seen to
            // hang in the air. In its middle it's level with the pipe's floor:
            // higher, it would turn what comes out in towards the hole.)
            let top = match (q.x - FUNNEL_SIDE as f64).abs() {
                off if off > 20.0 => 6.0,
                off if off > 10.0 => -14.0,
                _ => -24.0,
            } + FUNNEL_IN as f64;
            return (BOWL[5].1 as f64 - 20.0..top).contains(&q.y);
        }
        let out = (rim.0 + THICK) as f64;
        // (Its outermost studs are as high as the lip. By the pipe there's none,
        // but what goes round fast there would run over the rim: a plate more.)
        let edge = [(S, 0), (-S, 0), (0, S), (0, -S)]
            .iter()
            .any(|&(x, z)| (q.x + x as f64 - FUNNEL_MID).hypot(q.z + z as f64 - FUNNEL_MID) >= out);
        // (Within 20 degrees of the corner: `has_lip` leaves out 22.5, and a stud
        // partly under the lip is as high as that.)
        let gap = 2.0 * FUNNEL_MID - q.x - q.z > 1.329 * r;
        let low = bowl(r).0;
        // (Not in the pipe's mouth, where it would dam it.)
        let mouth = q.z < FUNNEL_PIPE as f64 && (q.x - FUNNEL_SIDE as f64).abs() < BORE;
        let top = if edge && !mouth {
            (rim.1 + if gap { P } else { LIP }) as f64
        } else {
            low
        };
        (BOWL[0].0 as f64..out).contains(&r) && (low - 20.0..top).contains(&q.y)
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
