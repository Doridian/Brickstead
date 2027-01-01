//! Laying a railway: the track and the ballast it lies in, and its bridges.

use brickstead_common::orientation::Orientation;
use glam::IVec3;

use super::*;
use crate::structures::column_top;
use crate::{footing, roads};

/// The pieces of each part of a line, by where its track begins.
static PARTS: Kept<Arc<Vec<Piece>>> = Kept::new(1 << 10);

/// Every piece of railway by an area: all those whose corner is in it, and
/// others.
pub fn for_each(wg: &WorldGen, x: Range, z: Range, mut emit: impl FnMut(Piece)) {
    let area = Rect { x, z };
    for l in lines_in(wg.seed, area) {
        let line = l.as_ref().as_ref().expect("only lines");
        for p in line.parts.iter().filter(|p| p.ground().meets(&area)) {
            // (No two begin at one place the same way: a bend is known from
            // the piece before it by the way it goes.)
            let key = (wg.seed, 4 * p.at.0 + p.dir as i64, p.at.1);
            let pieces = PARTS.get(key, || Arc::new(part(wg, line, p)));
            pieces.iter().for_each(|&p| emit(p));
        }
        for s in line.stations.iter().filter(|s| s.ground().meets(&area)) {
            let mut b = Build::new(&wg.structures);
            s.build(&mut b);
            b.out.into_iter().for_each(&mut emit);
        }
        for t in &line.tunnels {
            let mut b = Build::new(&wg.structures);
            t.build(wg, &mut b, x, z, |_, _| BALLAST);
            b.out.into_iter().for_each(&mut emit);
        }
    }
}

/// The yaw that turns a piece's own z axis the way of `dir`.
fn yaw(dir: u8) -> u8 {
    let u = step(dir);
    let to = IVec3::new(u.0 as i32, 0, u.1 as i32);
    (0..4)
        .find(|&y| Orientation::yaw(y).apply(IVec3::Z) == to)
        .expect("a yaw faces each way")
}

/// A piece of track, what it lies in, and what holds that up.
fn part(wg: &WorldGen, line: &Line, p: &Part) -> Vec<Piece> {
    let mut b = Build::new(&wg.structures);
    let bed = p.bed();
    let (x, z) = (bed.x.0, bed.z.0);
    b.put(p.rail.name(), x, p.y, z, yaw(p.dir), colour::DARK_GREY);
    let bridge = matches!(p.on, On::Bridge { .. });
    if p.rail == Rail::Wide {
        let r = p.ground();
        let (w, d) = ((r.x.1 - r.x.0) / STUD, (r.z.1 - r.z.0) / STUD);
        let mut cover = |y: i64, kind, c| {
            let mut open: Vec<bool> = (0..w * d)
                .map(|k| {
                    let (x, z) = (r.x.0 + k % w * STUD, r.z.0 + k / w * STUD);
                    p.paved(x + STUD / 2, z + STUD / 2)
                })
                .collect();
            let sizes = (kind, crate::features::FILL);
            b.cover((r.x.0, y, r.z.0), (w, d), &mut open, sizes, c);
        };
        cover(p.y - PLATE, "plate", BALLAST);
        if bridge {
            cover(p.y - DECK, "brick", colour::LIGHT_GREY);
            pier(wg, &mut b, p);
        }
        return b.out;
    }
    // In runs of studs along it that are as high.
    let studs = p.long() / STUD;
    let mut from = 0;
    while from < studs {
        let foot = p.foot(from);
        let own = |k: i64| {
            let at = Rect::of(p.at, p.dir, (k * STUD, (k + 1) * STUD), (0, STUD));
            line.tunnel(at.x.0 + STUD / 2, at.z.0 + STUD / 2).is_some()
        };
        let bored = p.on == On::Tunnel && own(from);
        let to = (from + 1..studs)
            .find(|&k| p.foot(k) != foot || (p.on == On::Tunnel && own(k) != bored));
        let to = to.unwrap_or(studs);
        // (A tunnel lays its own.)
        if !bored {
            let r = Rect::of(p.at, p.dir, (from * STUD, to * STUD), (-HALF, HALF));
            let size = ((r.x.1 - r.x.0) / STUD, (r.z.1 - r.z.0) / STUD);
            let y = p.y + foot - PLATE;
            b.fill((r.x.0, y, r.z.0), size, true, BALLAST);
            if bridge {
                let y = y - COURSE;
                b.fill((r.x.0, y, r.z.0), size, false, colour::LIGHT_GREY);
            }
        }
        from = to;
    }
    pier(wg, &mut b, p);
    b.out
}

/// The legs under the middle of a bridge's piece, two studs square, and how
/// high they reach.
fn legs(p: &Part) -> Vec<(Rect, i64)> {
    const WIDTH: i64 = 2 * STUD;
    if p.on != (On::Bridge { pier: true }) {
        return Vec::new();
    }
    let leg = |t: i64, a: i64| Rect::of(p.at, p.dir, (t, t + WIDTH), (a, a + WIDTH));
    if p.rail == Rail::Wide {
        // Halfway round, across it.
        let all = [(160, -110), (200, -70)];
        return all.map(|(t, a)| (leg(t, a), p.y - DECK)).into();
    }
    let mid = p.long() / STUD / 2;
    // (Under two studs as high.)
    let at = (0..mid - 1)
        .flat_map(|k| [mid - 1 - k, mid - 1 + k])
        .find(|&k| p.foot(k) == p.foot(k + 1))
        .unwrap_or(mid - 1);
    let top = p.y + p.foot(at) - DECK;
    [-4, 2].map(|a| (leg(at * STUD, a * STUD), top)).into()
}

/// Lays those down to the ground.
fn pier(wg: &WorldGen, b: &mut Build, p: &Part) {
    for (r, top) in legs(p) {
        let (x, z) = (r.x.0, r.z.0);
        let ground = (0..4)
            .map(|k| column_top(wg, x + k % 2 * STUD, z + k / 2 * STUD))
            .max()
            .expect("four");
        roads::column(b, "2x2", x, (ground, top), z, colour::LIGHT_GREY);
        footing::fill(wg, b, (x, z), (2, 2), ground.min(top), colour::LIGHT_GREY);
    }
}

/// What stands over the land of the railways in an area, as it's seen from
/// afar: from, to (units) and the colour. The bridges' decks, and with `all`
/// their legs and the stations as well. Each once, in the area its corner's in.
pub fn seen(
    wg: &WorldGen,
    x: Range,
    z: Range,
    all: bool,
    mut f: impl FnMut((I64Vec3, I64Vec3, Colour)),
) {
    let mut put = |r: Rect, y: Range, c: Colour| {
        if (x.0..x.1).contains(&r.x.0) && (z.0..z.1).contains(&r.z.0) {
            let (lo, hi) = ((r.x.0, y.0, r.z.0), (r.x.1, y.1, r.z.1));
            f((lo.into(), hi.into(), c));
        }
    };
    let area = Rect { x, z };
    for l in lines_in(wg.seed, area) {
        let line = l.as_ref().as_ref().expect("only lines");
        let bridged = |p: &&Part| matches!(p.on, On::Bridge { .. }) && p.ground().meets(&area);
        for p in line.parts.iter().filter(bridged) {
            deck(p, |r, top| put(r, (top - DECK, top), BALLAST));
            if all {
                for (r, top) in legs(p) {
                    let ground = wg.surface_height(r.x.0 + STUD, r.z.0 + STUD);
                    put(r, (ground.min(top), top), colour::LIGHT_GREY);
                }
            }
        }
        let by = line
            .stations
            .iter()
            .filter(|s| all && s.ground().meets(&area));
        by.for_each(|s| s.seen(&mut put));
    }
}

/// The rectangles that make up the deck under `p`, and how high the track is
/// on each.
fn deck(p: &Part, mut f: impl FnMut(Rect, i64)) {
    const STEP: i64 = 4;
    let studs = p.long() / STUD;
    if p.rail != Rail::Wide {
        // (A ramp's in steps.)
        let steps = if p.foot(studs - 1) == 0 { 1 } else { 4 };
        for k in 0..steps {
            let (from, to) = (studs * k / steps, studs * (k + 1) / steps);
            let r = Rect::of(p.at, p.dir, (from * STUD, to * STUD), (-HALF, HALF));
            f(r, p.y + p.foot((from + to) / 2));
        }
        return;
    }
    // A bend's in rows, each from the first stud of it there to the last.
    for from in (0..studs).step_by(STEP as usize) {
        let row = |a: i64| {
            let along = (from * STUD, (from + STEP) * STUD);
            Rect::of(p.at, p.dir, along, (a * STUD, (a + 1) * STUD))
        };
        let paved = |r: &Rect| p.paved((r.x.0 + r.x.1) / 2, (r.z.0 + r.z.1) / 2);
        let all = (-studs..studs).map(row).filter(paved);
        if let Some(r) = all.reduce(Rect::with) {
            f(r, p.y);
        }
    }
}
