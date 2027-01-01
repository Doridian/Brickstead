//! Taking a building apart: its pieces, less what's gone, in burnt colours,
//! and of those only what still hangs together with the ground.

use std::collections::VecDeque;

use super::*;
use brickstead_common::connect::connected;
use brickstead_common::lattice::WorldBox;
use brickstead_common::quick::Set;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, ShapeId};
use brickstead_common::world::{Brick, World};

/// What's left standing on a block.
pub(super) fn build(wg: &WorldGen, reg: &ShapeRegistry, b: &Block) -> Vec<Piece> {
    match b.used {
        Use::Lots => (b.lots.iter()).flat_map(|l| lot(wg, reg, l)).collect(),
        Use::Square(y) => {
            let all = lots::square(wg, b.at, y, b.hash);
            let h = rnd(b.hash, 201);
            let kept = all.into_iter().filter_map(|(p, shape, o, c)| {
                let own = hash3(h, p.x, p.y, p.z);
                let c = match c {
                    colour::WATER => colour::MAGMA,
                    c => burnt(rid(reg, shape, c)?, 0.45, own),
                };
                // (Its paving's all there, but for a tile here and there.)
                let gone = if p.y == y { 12 } else { 9 };
                (!own.is_multiple_of(gone)).then_some((p, shape, o, c))
            });
            held(reg, kept.collect(), |at| at.y == y)
        }
        Use::Wild | Use::Harbour | Use::Green | Use::Park(_) => Vec::new(),
    }
}

/// The colour of a piece before it burnt, if anything's left of it: what's
/// green or runs on electricity is gone.
fn rid(reg: &ShapeRegistry, shape: ShapeId, c: Colour) -> Option<Colour> {
    use colour::*;
    let name = &reg.get(shape)?.name;
    let gone = ["battery", "solar", "flower", "plant"];
    if matches!(c, LEAF | LEAF_DARK | LEAF_LIGHT | LAMP) || gone.iter().any(|g| name.starts_with(g))
    {
        return None;
    }
    Some(match c {
        BARK | SOIL => BLACK,
        c => c,
    })
}

fn lot(wg: &WorldGen, reg: &ShapeRegistry, l: &Lot) -> Vec<Piece> {
    let fate = Fate::of(wg.seed, l);
    let gut = lots::gut(wg, l, fate.burning);
    let mut b = Build::new(&wg.structures);
    let mut whole: Vec<Piece> = lots::build(wg, (0, l), &[]);
    while let Some(piece) = whole.pop() {
        let (p, shape, o, c) = piece;
        let Some(own) = rid(reg, shape, c) else {
            continue;
        };
        let size = wg.structures.size(shape, o).as_i64vec3();
        let mid = (2 * p + size).as_dvec3() / 2.0;
        let h = hash3(l.hash, p.x, p.y, p.z);
        let to = p + size;
        let hits = |b: &&(I64Vec3, I64Vec3)| p.cmplt(b.1).all() && to.cmpgt(b.0).all();
        let cut = gut.clear.iter().find(hits);
        if cut.is_some_and(|c| p.cmpge(c.0).all() && to.cmple(c.1).all()) {
            continue;
        }
        // One that's broken across, or in the way, is several small ones.
        let ends = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| {
            let at = p + I64Vec3::new(4 + (size.x - 8) * i, size.y / 2, 4 + (size.z - 8) * j);
            fate.gone(at.as_dvec3())
        });
        let split = cut.is_some() || ends.iter().any(|&g| g != ends[0]);
        if split && let Some(two) = halves(wg, reg, piece, size) {
            whole.extend(two);
            continue;
        }
        if cut.is_some() || ends[0] && ends[3] || fate.gone(mid) {
            continue;
        }
        if size.y == COURSE && size.x.min(size.z) == STUD {
            // A wall's: which of the sides it's on, if it's come off there.
            let (lo, hi) = (l.at, (l.at.x + l.at.w, l.at.z + l.at.d));
            let far = [
                p.x - lo.x * STUD,
                hi.0 * STUD - to.x,
                p.z - lo.z * STUD,
                hi.1 * STUD - to.z,
            ];
            let along_x = size.x >= size.z;
            let side = match along_x {
                true if far[2] < far[3] => 2,
                true => 3,
                false if far[0] < far[1] => 0,
                false => 1,
            };
            if fate.bare(mid, side) {
                continue;
            }
        }
        let c = if colour::is_glass(own) {
            // Panes: by window, a few whole.
            let pane = hash3(l.hash, p.x / 60, (p.y - l.y) / STOREY, p.z / 60);
            if !pane.is_multiple_of(9) {
                continue;
            }
            colour::GLASS
        } else {
            burnt(own, fate.char(mid), h)
        };
        b.out.push((p, shape, o, c));
    }
    let frame = gut.pieces.into_iter().filter(|&(p, ..)| {
        let at = p.as_dvec3() + DVec3::new(5.0, 2.0, 5.0);
        !fate.gone(at) || !fate.gone(at + DVec3::Y * 24.0)
    });
    b.out.extend(frame);
    let kept = held(reg, b.out, |at| at.y == l.y);
    bars(wg, reg, l, &fate, kept)
}

/// A plain brick, plate or tile cut in two, if it can be.
fn halves(
    wg: &WorldGen,
    reg: &ShapeRegistry,
    (p, shape, _, c): Piece,
    size: I64Vec3,
) -> Option<[Piece; 2]> {
    let name = &reg.get(shape)?.name;
    let kind = ["brick", "plate", "tile"]
        .into_iter()
        .find(|k| name.starts_with(k))?;
    let (w, d) = (size.x / STUD, size.z / STUD);
    let first = match w.max(d) {
        8 => 4,
        4 | 6 => 2,
        // (Walls crumble to single studs, floors don't.)
        2 | 3 if kind != "plate" || w.min(d) > 1 => 1,
        _ => return None,
    };
    let along_x = w >= d;
    let part = |from: i64, n: i64| {
        let (at, (w, d)) = if along_x {
            (I64Vec3::X * from, (n, d))
        } else {
            (I64Vec3::Z * from, (w, n))
        };
        let (a, b, yaw) = if w <= d { (w, d, 0) } else { (d, w, 1) };
        let shape = wg.structures.get(&format!("{kind}_{a}x{b}"));
        let o = brickstead_common::orientation::Orientation::yaw(yaw);
        (p + at * STUD, shape, o, c)
    };
    Some([part(0, first), part(first, w.max(d) - first)])
}

fn brick((pos, shape, orient, colour): Piece) -> Brick {
    Brick {
        kind: BrickKind { shape, colour },
        pos,
        orient,
        flags: BrickFlags::default(),
        state: 0,
    }
}

/// Those of `pieces` that hang together with the ground, on which those
/// stand that `stands` says so of; and none where another is.
pub(super) fn held(
    reg: &ShapeRegistry,
    pieces: Vec<Piece>,
    stands: impl Fn(I64Vec3) -> bool,
) -> Vec<Piece> {
    let mut world = World::new();
    let mut next = VecDeque::new();
    let mut seen = Set::default();
    for piece in &pieces {
        let b = brick(*piece);
        if world.place(reg, b).is_ok() && stands(b.pos) {
            seen.insert(b.pos);
            next.push_back(b);
        }
    }
    let mut out = Vec::with_capacity(pieces.len());
    while let Some(b) = next.pop_front() {
        for other in connected(reg, &world, &b) {
            if seen.insert(other.pos) {
                next.push_back(other);
            }
        }
        out.push((b.pos, b.kind.shape, b.orient, b.kind.colour));
    }
    out
}

/// `kept`, with bars of steel sticking out where it's broken off.
fn bars(
    wg: &WorldGen,
    reg: &ShapeRegistry,
    l: &Lot,
    fate: &Fate,
    mut kept: Vec<Piece>,
) -> Vec<Piece> {
    let mut world = World::new();
    for piece in &kept {
        let _ = world.place(reg, brick(*piece));
    }
    let mut out = Vec::new();
    for &(p, shape, o, c) in &kept {
        let h = hash3(l.hash ^ 1, p.x, p.y, p.z);
        let name = &reg.get(shape).expect("built-in shape").name;
        let solid = name.starts_with("brick") || name.starts_with("plate");
        if !solid || p.y == l.y || !chance(h, 0, 45) || colour::is_glass(c) || colour::is_lamp(c) {
            continue;
        }
        let size = wg.structures.size(shape, o).as_i64vec3();
        let at = p + I64Vec3::new(
            range(h, 1, 0, size.x / STUD) * STUD,
            size.y,
            range(h, 2, 0, size.z / STUD) * STUD,
        );
        if !fate.gone(at.as_dvec3() + DVec3::new(5.0, 14.0, 5.0)) {
            continue;
        }
        let name = if chance(h, 3, 55) {
            "rebar_bent"
        } else {
            "rebar"
        };
        let shape = wg.structures.get(name);
        let o = brickstead_common::orientation::Orientation::yaw((h >> 50) as u8 % 4);
        // (Its foot on that stud, whichever way it leans.)
        let foot = brickstead_common::lattice::UnitBox::new(
            glam::IVec3::ZERO,
            glam::IVec3::new(STUD as i32, PLATE as i32, STUD as i32),
        );
        let at = wg.structures.place_part(shape, o, foot, at);
        let bar = (at, shape, o, colour::RUST);
        let room = WorldBox {
            min: at,
            max: at + wg.structures.size(shape, o).as_i64vec3(),
        };
        // (Over the lot's edge there's another's.)
        let mut free = l.at.holds(studs(room.min.x), studs(room.min.z))
            && l.at.holds(studs(room.max.x - 1), studs(room.max.z - 1));
        world.query(reg, room, |_, _| free = false);
        if free && world.place(reg, brick(bar)).is_ok() {
            out.push(bar);
        }
    }
    kept.extend(out);
    kept
}
