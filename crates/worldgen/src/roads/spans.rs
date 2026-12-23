//! Bridges: piers, columns, and the towers and ropes of long ones.

use super::*;

/// What a bridge's piers, kerbs and lower deck are made of.
pub(super) fn stone(style: Style) -> Colour {
    match style {
        Style::Beam | Style::Suspension => colour::LIGHT_GREY,
        Style::Arch => colour::TAN,
    }
}

/// A column of `size` bricks (and plates to make up the height) at (x, z)
/// from y0 up to y1.
pub(crate) fn column(b: &mut Build, size: &str, x: i64, (y0, y1): (i64, i64), z: i64, c: Colour) {
    let mut y = y0;
    while y < y1 && (y1 - y) % COURSE != 0 {
        b.put(&format!("plate_{size}"), x, y, z, 0, c);
        y += PLATE;
    }
    while y + COURSE <= y1 {
        b.put(&format!("brick_{size}"), x, y, z, 0, c);
        y += COURSE;
    }
}

/// A suspension bridge's towers either side of the deck a sixth of the
/// way in from each end, a beam across their tops, and hangers rising from
/// the kerbs to the cable (a red cap on each), which sags between the
/// towers and falls from them to the deck's ends: the pieces of it with
/// their corner in x0..x1, z0..z1.
pub(super) fn suspension(
    wg: &WorldGen,
    b: &mut Build,
    road: &Road,
    br: &Bridge,
    x: (i64, i64),
    z: (i64, i64),
) {
    let Some(sus) = Suspension::new(road, br) else {
        return;
    };
    let w = road.class.deck();
    let place = |t: i64, across: i64| sus.place(t, across);
    let inside = |(px, pz): (i64, i64)| (x.0..x.1).contains(&px) && (z.0..z.1).contains(&pz);
    let top = sus.top;
    let half = (w + 4) / 2;
    for t in sus.towers {
        for across in [-2, w] {
            let (px, pz) = place(t, across);
            if inside((px, pz)) {
                let ground = (0..4)
                    .map(|k| {
                        crate::structures::column_top(wg, px + (k % 2) * STUD, pz + (k / 2) * STUD)
                    })
                    .max()
                    .expect("four columns");
                column(b, "2x2", px, (ground, top), pz, colour::RED);
                footing::fill(wg, b, (px, pz), (2, 2), ground, colour::RED);
            }
        }
        // The beam across, in two halves, each on its tower.
        for across in [-2, -2 + half] {
            let (px, pz) = place(t, across);
            if inside((px, pz)) {
                let yaw = if sus.along_x { 0 } else { 1 };
                b.put(&format!("plate_2x{half}"), px, top, pz, yaw, colour::RED);
            }
        }
    }
    for &(t, y) in &sus.hangers {
        for across in [0, w - 1] {
            let (px, pz) = place(t, across);
            if inside((px, pz)) {
                column(b, "1x1", px, (br.h + COURSE, y), pz, colour::DARK_GREY);
                b.put("round_plate_1x1", px, y, pz, 0, colour::RED);
            }
        }
    }
}

/// Where a suspension bridge's parts stand. `t` runs along the road (x or
/// z), and `across` counts studs from the deck's low side.
pub(super) struct Suspension {
    along_x: bool,
    low_side: i64,
    towers: [i64; 2],
    /// The towers' tops, under the beam across them.
    top: i64,
    /// Where each hanger is, and how high it reaches (under its cap).
    hangers: Vec<(i64, i64)>,
}

impl Suspension {
    fn new(road: &Road, br: &Bridge) -> Option<Self> {
        let len = br.s1 - br.s0;
        let snap = |s: i64| s.div_euclid(2 * STUD) * 2 * STUD;
        let (leg, ta) = road.locate(snap(br.s0 + len / 6))?;
        let (_, tb) = road.locate(snap(br.s1 - len / 6))?;
        let (ta, tb) = (snap(ta.min(tb)), snap(ta.max(tb)));
        let top = br.h + TOWERS;
        let mut out = Self {
            along_x: leg.along_x,
            low_side: leg.at - road.deck_half(),
            towers: [ta, tb],
            top,
            hangers: Vec::new(),
        };
        // Hangers every 4 studs, from the kerb up to the cable.
        let ends = |s: i64| road.locate(s).map(|(_, t)| snap(t));
        let (Some(e0), Some(e1)) = (ends(br.s0 + STEP), ends(br.s1 - STEP)) else {
            return Some(out);
        };
        let (e0, e1) = (e0.min(e1), e0.max(e1));
        let (low, high) = (br.h + 2 * COURSE, top - COURSE);
        let mut t = e0.div_euclid(4 * STUD) * 4 * STUD + 4 * STUD;
        while t < e1 - 2 * STUD {
            // How far up the cable is, 0 at its lowest and 1 at a tower.
            let up = if t <= ta {
                (t - e0) as f64 / (ta - e0).max(1) as f64
            } else if t >= tb {
                (e1 - t) as f64 / (e1 - tb).max(1) as f64
            } else {
                ((2 * t - ta - tb) as f64 / (tb - ta) as f64).abs()
            };
            let y = low + (((high - low) as f64 * up * up) as i64).div_euclid(PLATE) * PLATE;
            let tower = (t - ta).abs() < 3 * STUD || (t - tb).abs() < 3 * STUD;
            if !tower {
                out.hangers.push((t, y));
            }
            t += 4 * STUD;
        }
        Some(out)
    }

    /// The corner of the stud column at `t`, `across`.
    fn place(&self, t: i64, across: i64) -> (i64, i64) {
        let p = self.low_side + across * STUD;
        if self.along_x { (t, p) } else { (p, t) }
    }
}

/// The ropes of every suspension bridge that start in the area: along each
/// side of the deck, from cap to cap of the hangers and over the towers.
pub fn ropes(seed: u64, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Cable)) {
    for r in roads_in(seed, x, z) {
        let road = r.as_ref().as_ref().expect("only roads");
        for br in &road.bridges {
            if br.style != Style::Suspension {
                continue;
            }
            let Some(sus) = Suspension::new(road, br) else {
                continue;
            };
            // The studs it's tied to: the caps', and the beams' at the
            // towers.
            let mut ties = sus.hangers.clone();
            ties.extend(sus.towers.map(|t| (t, sus.top)));
            ties.sort_unstable();
            for across in [0, road.class.deck() - 1] {
                let stud = |&(t, y): &(i64, i64)| {
                    let (px, pz) = sus.place(t, across);
                    let at = glam::I64Vec3::new(px + STUD / 2, y + PLATE, pz + STUD / 2);
                    (at, Dir::PosY)
                };
                for w in ties.windows(2) {
                    let c = Cable::new(stud(&w[0]), stud(&w[1]), CableKind::Rope, colour::TAN);
                    let a = c.a();
                    if c.valid() && (x.0..x.1).contains(&a.x) && (z.0..z.1).contains(&a.z) {
                        emit(c);
                    }
                }
            }
        }
    }
}
