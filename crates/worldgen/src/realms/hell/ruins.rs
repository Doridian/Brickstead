//! Drawing the ruined cities of the depths (`city::ruin`) into a section:
//! what still stands is of pieces of its own, and round those, in cells of
//! the ground, are the rubble and the iron that grows over it all.

use super::*;
use crate::features::Piece;
use crate::towns::TILES;

/// Draw what's in the section at `origin` of the cities, on the land that's
/// drawn already. What's of pieces is to be put in when the rest's laid.
pub(super) fn draw(
    wg: &WorldGen,
    c: &mut Canvas,
    rocks: &[Rock],
    pieces: Vec<Piece>,
    limbs: &[city::Limb],
) -> Vec<SectionBrick> {
    let origin = c.origin;
    let mut out = Vec::new();
    let mut put = |c: &mut Canvas, (p, shape, orient, colour): Piece| {
        let size = wg.structures.size(shape, orient).as_i64vec3();
        c.block(p, p + size);
        let local = p - origin;
        if local.cmpge(I64Vec3::ZERO).all() && local.cmplt(I64Vec3::splat(SIZE)).all() {
            out.push(SectionBrick {
                kind: BrickKind { shape, colour },
                pos: LocalPos::new(local.as_ivec3()),
                orient,
                flags: BrickFlags::default(),
                state: 0,
            });
        }
    };
    pieces.into_iter().for_each(|piece| put(c, piece));
    let at = |k: usize| (k as i64 % N, k as i64 / N);
    // Rubble round all that that's standing, in lumps two studs across.
    for (k, r) in rocks.iter().enumerate() {
        let Some(ruin) = r.ruin.filter(|r| r.heap > 0) else {
            continue;
        };
        if ruin.heap <= r.land || r.land >= origin.y + SIZE || ruin.heap <= origin.y {
            continue;
        }
        let (i, j) = at(k);
        let (x, z) = (origin.x / STUD + i, origin.z / STUD + j);
        c.column(x, z, r.land, ruin.heap, |y| {
            let lump = crate::noise::hash3(
                HELL_SALT,
                x.div_euclid(2),
                y.div_euclid(COURSE),
                z.div_euclid(2),
            );
            match lump % 16 {
                0..5 => colour::CINDER,
                5..8 => colour::DARK_GREY,
                8..11 => colour::ASPHALT,
                11..13 => colour::ASH,
                13 => colour::SCORCHED,
                14 => colour::BASALT,
                _ => colour::RUST_DARK,
            }
        });
    }
    for l in limbs {
        let (lo, hi) = l.bounds();
        c.draw(lo, hi, |p| l.at(p));
    }
    // Street tiles, where nothing stands on or grows through them: all those
    // of one colour at one height at once.
    let mut levels: Vec<(i64, Colour)> = Vec::new();
    let tiled = |c: &Canvas, k: usize| {
        let r = &rocks[k];
        let tile = r.ruin?.tile?;
        let y = r.land - origin.y;
        let (i, j) = at(k);
        ((0..SIZE).contains(&y) && c.free(i, y / PLATE, j)).then_some((r.land, tile))
    };
    let all: Vec<Option<(i64, Colour)>> = (0..rocks.len()).map(|k| tiled(c, k)).collect();
    for l in all.iter().flatten() {
        if !levels.contains(l) {
            levels.push(*l);
        }
    }
    let mut b = crate::features::Build::new(&wg.structures);
    for l in levels {
        let mut open: Vec<bool> = all.iter().map(|k| *k == Some(l)).collect();
        let corner = (origin.x, l.0, origin.z);
        b.cover(corner, (N, N), &mut open, ("tile", TILES), l.1);
    }
    b.out.into_iter().for_each(|piece| put(c, piece));
    out
}
