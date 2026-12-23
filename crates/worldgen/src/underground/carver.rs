//! Which cells of the ground a set of hollows leaves open.

use super::*;

/// Answers which plate cells are open, from a set of hollows.
pub struct Carver<'a> {
    pub(super) wg: &'a WorldGen,
    pub(super) hollows: Arc<Vec<Hollow>>,
    /// Which of them can tint the walls round them.
    tinted: Vec<usize>,
}

impl<'a> Carver<'a> {
    pub fn new(wg: &'a WorldGen, x: (i64, i64), z: (i64, i64)) -> Self {
        Self::of(wg, Arc::new(hollows(wg, x, z)))
    }

    /// One for `hollows`, all there are that reach into some area.
    pub fn of(wg: &'a WorldGen, hollows: Arc<Vec<Hollow>>) -> Self {
        let tinted = (0..hollows.len()).filter(|&k| hollows[k].may_tint());
        Self {
            wg,
            tinted: tinted.collect(),
            hollows,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hollows.is_empty()
    }

    /// Whether the cell of stud column (x, z) (its corner) and the plate
    /// starting at `y` is open, given the column's surface height.
    pub fn open_under(&self, x: i64, y: i64, z: i64, surface: i64) -> bool {
        let p = DVec3::new(
            (x + STUD / 2) as f64,
            (y + PLATE / 2) as f64,
            (z + STUD / 2) as f64,
        );
        let roofed = y + PLATE <= surface - ROOF;
        self.hollows
            .iter()
            .any(|h| (roofed || h.carves_under(surface)) && h.opens(p))
    }

    /// Whether the cell is full of water or lava: open in a flooded hollow, under
    /// its level (the sea's, in a wet one) and under the ground.
    pub(super) fn flooded(&self, x: i64, y: i64, z: i64) -> bool {
        let s = self.surface(x, z);
        let ground = (s + PLATE / 2).div_euclid(PLATE) * PLATE;
        if y + PLATE > ground {
            return false;
        }
        let p = DVec3::new(
            (x + STUD / 2) as f64,
            (y + PLATE / 2) as f64,
            (z + STUD / 2) as f64,
        );
        let roofed = y + PLATE <= s - ROOF;
        self.hollows
            .iter()
            .filter(|h| h.filled().is_some_and(|(l, _)| y + PLATE <= l))
            .any(|h| (roofed || h.carves_under(s)) && h.opens(p))
    }

    pub(super) fn surface(&self, x: i64, z: i64) -> i64 {
        self.wg.surface_height(x + STUD / 2, z + STUD / 2)
    }

    pub fn open(&self, x: i64, y: i64, z: i64) -> bool {
        self.open_under(x, y, z, self.surface(x, z))
    }

    /// Whether the cell is ground: under the (plate-rounded) surface and
    /// not hollowed out.
    pub(super) fn solid(&self, x: i64, y: i64, z: i64) -> bool {
        let s = self.surface(x, z);
        y + PLATE <= (s + PLATE / 2).div_euclid(PLATE) * PLATE && !self.open_under(x, y, z, s)
    }

    /// The tint of the wall at point `p`, if any.
    pub fn tint(&self, p: DVec3) -> Option<Colour> {
        (self.tinted.iter()).find_map(|&k| self.hollows[k].tints(p))
    }

    /// Call `f` with every open cell of the region, as (x / STUD, y /
    /// PLATE, z / STUD), given each column's surface, and what
    /// it's full of: under its level in a flooded hollow, and under the
    /// ground (over it is the sea's).
    pub fn each_open(
        &self,
        x: (i64, i64),
        y: (i64, i64),
        z: (i64, i64),
        surface: impl Fn(i64, i64) -> i64,
        mut f: impl FnMut(i64, i64, i64, Option<Fluid>),
    ) {
        for h in self.hollows.iter() {
            let lo =
                |v: f64, min: i64, step: i64| ((v.floor() as i64).div_euclid(step) * step).max(min);
            let hi = |v: f64, max: i64| (v.ceil() as i64).min(max);
            let (x0, x1) = (lo(h.lo.x, x.0, STUD), hi(h.hi.x, x.1));
            let (z0, z1) = (lo(h.lo.z, z.0, STUD), hi(h.hi.z, z.1));
            let mut cz = z0;
            while cz < z1 {
                let mut cx = x0;
                while cx < x1 {
                    let Some((ylo, yhi)) = h.column((cx + STUD / 2) as f64, (cz + STUD / 2) as f64)
                    else {
                        cx += STUD;
                        continue;
                    };
                    let (y0, y1) = (lo(ylo.max(h.lo.y), y.0, PLATE), hi(yhi.min(h.hi.y), y.1));
                    if y0 >= y1 {
                        cx += STUD;
                        continue;
                    }
                    let s = surface(cx, cz);
                    let roofed_below = s - ROOF;
                    let open_above = h.carves_under(s);
                    let ground = (s + PLATE / 2).div_euclid(PLATE) * PLATE;
                    let filled = h.filled();
                    let mut line = h.line((cx + STUD / 2) as f64, (cz + STUD / 2) as f64);
                    let mut cy = y0;
                    while cy < y1 {
                        if (open_above || cy + PLATE <= roofed_below)
                            && line.opens((cy + PLATE / 2) as f64)
                        {
                            let flooded = filled
                                .filter(|(l, _)| cy + PLATE <= (*l).min(ground))
                                .map(|(_, fluid)| fluid);
                            f(
                                cx / STUD,
                                cy.div_euclid(PLATE),
                                cz.div_euclid(STUD),
                                flooded,
                            );
                        }
                        cy += PLATE;
                    }
                    cx += STUD;
                }
                cz += STUD;
            }
        }
    }

    /// Whether a piece of `size` at `p` fits: every cell it fills is open,
    /// and (if `standing`) every cell under its footprint is ground.
    pub(super) fn fits(&self, p: I64Vec3, size: glam::IVec3, standing: bool) -> bool {
        let (w, d, t) = (
            size.x as i64 / STUD,
            size.z as i64 / STUD,
            (size.y as i64 + PLATE - 1) / PLATE,
        );
        (0..d).all(|j| {
            (0..w).all(|i| {
                let (x, z) = (p.x + i * STUD, p.z + j * STUD);
                (0..t).all(|k| {
                    let y = p.y + k * PLATE;
                    self.open(x, y, z) && !self.flooded(x, y, z)
                }) && (!standing || self.solid(x, p.y - PLATE, z))
            })
        })
    }
}

/// Ore: some deep stone is gold or iron instead.
pub fn ore(wg: &WorldGen, p: I64Vec3) -> Option<Colour> {
    let h = hash2(
        wg.seed ^ ORE_SALT ^ (p.y as u64).wrapping_mul(0x2545_f491_4f6c_dd1d),
        p.x,
        p.z,
    );
    match h % 1000 {
        0..12 => Some(colour::GOLD_ORE),
        12..30 => Some(colour::IRON_ORE),
        _ => None,
    }
}
