//! Laying roads: their paving, kerbs, rails and lamps.

use super::*;

/// What paves stud column (x, z) (its corner), if a road does: the colour
/// of its tile.
pub fn paving(seed: u64, x: i64, z: i64) -> Option<Colour> {
    let (cx, cz) = (x + STUD / 2, z + STUD / 2);
    roads_at(seed, cx, cz).iter().find_map(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let n = road.near(cx, cz)?;
        (n.out < 0 && road.tunnel(n.s).is_none()).then(|| marking(road, n.leg, cx, cz))
    })
}

/// The colour of the road surface at (x, z), inside a road on `leg`.
fn marking(road: &Road, leg: Leg, x: i64, z: i64) -> Colour {
    let (t, p) = if leg.along_x { (x, z) } else { (z, x) };
    // Stud across the road, from its low side.
    let across = (p - (leg.at - road.half())).div_euclid(STUD);
    let dash = t.div_euclid(4 * STUD).rem_euclid(2) == 0;
    // Not where the legs meet: the lines run on into the town it meets,
    // making a T with the street there.
    let c = if leg.along_x {
        road.corner.0
    } else {
        road.corner.1
    };
    let inner = (t - c).abs() > road.half();
    match road.class {
        Class::Lane => colour::DARK_TAN,
        Class::Road if inner && dash && (across == 3 || across == 4) => colour::WHITE,
        Class::Freeway if inner && (across == 5 || across == 6) => colour::YELLOW,
        Class::Freeway if inner && dash && (across == 2 || across == 9) => colour::WHITE,
        _ => colour::ASPHALT,
    }
}

/// What a road makes of a stud column.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cell {
    /// A tile on the ground at this height.
    Paved(i64, Colour),
    /// A bridge deck: plates under the road surface, a tile (or a kerb
    /// at its edges) on it.
    Deck {
        /// The road surface's height.
        h: i64,
        colour: Colour,
        edge: bool,
        style: Style,
        /// The column's corner along the road's axis.
        t: i64,
    },
}

impl Cell {
    /// Of a beam bridge.
    pub(crate) fn beam(h: i64, colour: Colour, edge: bool, along: i64) -> Self {
        Cell::Deck {
            h,
            colour,
            edge,
            style: Style::Beam,
            t: along * STUD,
        }
    }
}

/// What the first of `found` roads over stud column (x, z) (its corner)
/// makes of it. (Tunnels lay their own.)
pub(super) fn cell(wg: &WorldGen, found: &[Arc<Option<Road>>], x: i64, z: i64) -> Option<Cell> {
    let (mx, mz) = (x + STUD / 2, z + STUD / 2);
    // (In a city, its streets are what's laid.)
    if crate::city::spot(wg.seed, mx, mz).is_some() {
        return None;
    }
    found.iter().find_map(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let n = road
            .near(mx, mz)
            .filter(|n| n.out < 0 && road.tunnel(n.s).is_none())?;
        let colour = marking(road, n.leg, mx, mz);
        Some(match road.bridge(n.s) {
            Some(b) => {
                let (t, p) = if n.leg.along_x { (x, mz) } else { (z, mx) };
                let across = (p - (n.leg.at - road.deck_half())).div_euclid(STUD);
                Cell::Deck {
                    h: b.h,
                    colour,
                    edge: across == 0 || across == road.class.deck() - 1,
                    style: b.style,
                    t,
                }
            }
            None => Cell::Paved(crate::structures::column_top(wg, x, z), colour),
        })
    })
}

/// Lay tiles, kerbs and decks over the stud columns in x0..x1, z0..z1 that
/// `cell` (of a column's corner) says are paved: a street's as a road's.
pub(crate) fn pave(
    wg: &WorldGen,
    b: &mut Build,
    x: (i64, i64),
    z: (i64, i64),
    cell: &dyn Fn(i64, i64) -> Option<Cell>,
) {
    const B: i64 = 4 * STUD;
    // Blocks of 4 × 4 studs whose corner is in the area, at an offset of
    // `off` studs.
    let blocks = |off: i64| {
        let o = off * STUD;
        let (bx0, bz0) = (
            (x.0 - o).div_euclid(B) * B + o,
            (z.0 - o).div_euclid(B) * B + o,
        );
        (0..)
            .map(move |k| bz0 + k * B)
            .take_while(move |&bz| bz < z.1)
            .flat_map(move |bz| {
                (0..)
                    .map(move |k| bx0 + k * B)
                    .take_while(move |&bx| bx < x.1)
                    .map(move |bx| (bx, bz))
            })
            .filter(move |&(bx, bz)| bx >= x.0 && bz >= z.0)
    };
    // Each block's cells, then covered a kind at a time.
    let lay = |b: &mut Build,
               bx: i64,
               bz: i64,
               cells: &[Option<Cell>; 16],
               what: &dyn Fn(Cell) -> Option<(i64, &'static str, Colour)>| {
        let mut kinds: Vec<(i64, &'static str, Colour)> =
            cells.iter().flatten().filter_map(|&c| what(c)).collect();
        kinds.sort_by_key(|&(h, k, c)| (h, k, c.0));
        kinds.dedup();
        for (h, kind, c) in kinds {
            let mut mask: Vec<bool> = cells
                .iter()
                .map(|&k| k.and_then(what) == Some((h, kind, c)))
                .collect();
            let sizes = if kind == "brick" { KERB } else { TILES };
            b.cover((bx, h, bz), (4, 4), &mut mask, (kind, sizes), c);
        }
    };
    let cells_of = |bx: i64, bz: i64| -> [Option<Cell>; 16] {
        std::array::from_fn(|k| cell(bx + (k as i64 % 4) * STUD, bz + (k as i64 / 4) * STUD))
    };
    // Tiles, kerbs and the deck's lower plates.
    for (bx, bz) in blocks(0) {
        let cells = cells_of(bx, bz);
        if cells.iter().all(Option::is_none) {
            continue;
        }
        lay(b, bx, bz, &cells, &|c| match c {
            Cell::Paved(h, c) => Some((h, "tile", c)),
            Cell::Deck {
                h,
                edge: true,
                style,
                ..
            } => Some((h, "brick", stone(style))),
            Cell::Deck { h, colour, .. } => Some((h, "tile", colour)),
        });
        lay(b, bx, bz, &cells, &|c| match c {
            Cell::Deck { h, style, .. } => Some((h - 2 * PLATE, "plate", stone(style))),
            Cell::Paved(..) => None,
        });
        // A stone bridge's sides hang down to arches between its piers.
        for (k, c) in cells.iter().enumerate() {
            let Some(Cell::Deck {
                h,
                edge: true,
                style: Style::Arch,
                t,
                ..
            }) = *c
            else {
                continue;
            };
            let (cx, cz) = (bx + (k as i64 % 4) * STUD, bz + (k as i64 / 4) * STUD);
            let u = 2 * t.div_euclid(STUD).rem_euclid(ARCH) + 1 - ARCH;
            let depth = 2 * COURSE * u * u / ((ARCH - 1) * (ARCH - 1));
            let top = h - 2 * PLATE;
            let ground = crate::structures::column_top(wg, cx, cz);
            let bottom = (top - depth.div_euclid(PLATE) * PLATE).max(ground);
            column(b, "1x1", cx, (bottom, top), cz, stone(Style::Arch));
        }
    }
    // The deck's upper plates, staggered so each holds those beside it.
    for (bx, bz) in blocks(2) {
        let cells = cells_of(bx, bz);
        lay(b, bx, bz, &cells, &|c| match c {
            Cell::Deck { h, .. } => Some((h - PLATE, "plate", colour::DARK_GREY)),
            Cell::Paved(..) => None,
        });
    }
}

/// Every piece of road (tiles, bridges, and lamps along freeways) placed
/// at a stud column in x0..x1, z0..z1, which must be on the stud grid.
/// Pieces are laid out on a grid fixed in the world, so asking about any
/// area gives the same pieces (some reaching a little beyond it).
pub fn for_each(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Piece)) {
    let seed = wg.seed;
    // Pieces up to 4 studs from their corner, which may be outside.
    // (And piers a stud before it matter to those in it.)
    let found = roads_in(
        seed,
        (x.0 - STUD, x.1 + 4 * STUD),
        (z.0 - STUD, z.1 + 4 * STUD),
    );
    if found.is_empty() {
        return;
    }
    let mut b = Build::new(&wg.structures);
    pave(wg, &mut b, x, z, &|x, z| cell(wg, &found, x, z));
    // Piers: 2 × 2 columns from the ground up to the deck, in from its
    // edges, every so often and at each end. Where roads share a deck or
    // a road turns, some would run into each other: of those the one with
    // the lowest corner stands.
    let mut piers = std::collections::BTreeMap::new();
    for r in &found {
        let road = r.as_ref().as_ref().expect("only roads");
        if road.bridges.is_empty() {
            continue;
        }
        let w = road.class.deck();
        for l in &road.legs {
            for across in [1, w - 3] {
                let p = l.at - road.deck_half() + across * STUD;
                let t0 = l.lo.div_euclid(2 * STUD) * 2 * STUD;
                for t in (t0..=l.hi).step_by(2 * STUD as usize) {
                    let (px, pz) = if l.along_x { (t, p) } else { (p, t) };
                    if !(x.0 - STUD..=x.1).contains(&px) || !(z.0 - STUD..=z.1).contains(&pz) {
                        continue;
                    }
                    let deck = |t: i64| {
                        let (cx, cz) = if l.along_x { (t, p) } else { (p, t) };
                        match cell(wg, &found, cx, cz) {
                            Some(Cell::Deck { h, style, .. }) => Some((h, style)),
                            _ => None,
                        }
                    };
                    let Some((h, style)) = deck(t).filter(|_| deck(t + STUD).is_some()) else {
                        continue;
                    };
                    let end = deck(t - STUD).is_none() || deck(t + 2 * STUD).is_none();
                    let every = if style == Style::Arch { ARCH } else { PIERS };
                    if !end && t.div_euclid(2 * STUD).rem_euclid(every / 2) != 0 {
                        continue;
                    }
                    piers.entry((px, pz)).or_insert((h, style));
                }
            }
        }
        for br in &road.bridges {
            if br.style == Style::Suspension {
                suspension(wg, &mut b, road, br, x, z);
            }
        }
    }
    for (&(px, pz), &(h, style)) in &piers {
        let inside = (x.0..x.1).contains(&px) && (z.0..z.1).contains(&pz);
        let met = [(-1, -1), (-1, 0), (-1, 1), (0, -1)]
            .iter()
            .any(|(i, j)| piers.contains_key(&(px + i * STUD, pz + j * STUD)));
        if !inside || met {
            continue;
        }
        let ground = (0..4)
            .map(|k| crate::structures::column_top(wg, px + (k % 2) * STUD, pz + (k / 2) * STUD))
            .max()
            .expect("four columns");
        column(&mut b, "2x2", px, (ground, h - 2 * PLATE), pz, stone(style));
        footing::fill(wg, &mut b, (px, pz), (2, 2), ground, stone(style));
    }
    lamps(wg, &found, x, z, |x, y, z| {
        towns::street_lamp(&mut b, x, y, z)
    });
    for r in &found {
        let road = r.as_ref().as_ref().expect("only roads");
        for t in &road.tunnels {
            if let Some((leg, _)) = road.locate(t.s0) {
                t.build(wg, &mut b, x, z, |x, z| marking(road, leg, x, z));
            }
        }
    }
    for p in b.out {
        emit(p);
    }
}

/// Where lamps stand (at the foot) along the roads `found` in an area:
/// beside freeways, not on bridges.
pub(super) fn lamps(
    wg: &WorldGen,
    found: &[Arc<Option<Road>>],
    x: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(i64, i64, i64),
) {
    for r in found {
        let road = r.as_ref().as_ref().expect("only roads");
        if road.class != Class::Freeway {
            continue;
        }
        for l in &road.legs {
            let first = (l.lo + road.half()).div_euclid(LAMPS * STUD) + 1;
            let last = (l.hi - road.half()).div_euclid(LAMPS * STUD);
            for k in first..=last {
                let t = k * LAMPS * STUD;
                let s = l.s0 + (t - l.from).abs();
                // (Nor in a tunnel's way, or its front's.)
                let front = |t: &Tunnel| {
                    let room = t.porch() + 4 * STUD;
                    s > t.s0 - room && s < t.s1 + room
                };
                if road.bridge(s).is_some() || road.tunnels.iter().any(front) {
                    continue;
                }
                for side in [-1, 1] {
                    let p = l.at + side * (road.half() + STUD) - (side < 0) as i64 * STUD;
                    let (lx, lz) = if l.along_x { (t, p) } else { (p, t) };
                    // Not on the road itself (where another leg passes).
                    let inside = (x.0..x.1).contains(&lx) && (z.0..z.1).contains(&lz);
                    let free = paving(wg.seed, lx, lz).is_none()
                        && crate::city::clear(wg.seed, lx, lz, 2 * STUD);
                    if inside && free {
                        emit(lx, crate::structures::column_top(wg, lx, lz), lz);
                    }
                }
            }
        }
    }
}

/// The lamps along the roads in an area: where each one's light is.
pub fn lights_in(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(glam::I64Vec3)) {
    let found = roads_in(wg.seed, x, z);
    lamps(wg, &found, x, z, |x, y, z| {
        let up = towns::LAMP_UP + COURSE / 2;
        emit(glam::I64Vec3::new(x + STUD / 2, y + up, z + STUD / 2));
    });
    // Those on tunnels' fronts, but none inside.
    for r in &found {
        for t in &r.as_ref().as_ref().expect("only roads").tunnels {
            t.lights(|p| {
                if (x.0..x.1).contains(&p.x) && (z.0..z.1).contains(&p.z) {
                    emit(p);
                }
            });
        }
    }
}

/// Kerb bricks along a deck's edge.
const KERB: &[(i64, i64)] = &[(1, 4), (4, 1), (1, 2), (2, 1), (1, 1)];
pub(crate) const TILES: &[(i64, i64)] = &[(4, 4), (2, 4), (4, 2), (2, 2), (1, 2), (2, 1), (1, 1)];
