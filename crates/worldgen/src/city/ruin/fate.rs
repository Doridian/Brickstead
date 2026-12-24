//! How a building of the depths has fared: how high it still stands, where
//! it's broken open, and what the fire's done to its colours.

use super::*;

/// What became of a lot.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fate {
    seed: u64,
    hash: u64,
    /// The lot's ground, its middle (units), and how far it is out from that.
    ground: f64,
    mid: DVec2,
    half: f64,
    /// How high it was, and how much of that's left, about.
    tall: f64,
    left: f64,
    /// Which way what's left slopes up.
    up: DVec2,
    /// The sides whose walls came off (low x, high x, low z, high z), and
    /// from how high up.
    open: [bool; 4],
    from: f64,
    pub(super) burning: bool,
}

impl Fate {
    pub(super) fn of(seed: u64, lot: &Lot) -> Self {
        let h = rnd(lot.hash, 200);
        let mut tall = 0i64;
        lot.masses(|m| tall = tall.max(m.max.y - lot.y));
        let part =
            |k: u64, lo: f64, hi: f64| lo + (hi - lo) * (rnd(h, k) & 0xffff) as f64 / 65535.0;
        // Low ones have mostly fallen in, of the high ones the most stand,
        // after a fashion.
        let low = tall < 4 * STOREY;
        let left = match rnd(h, 1) % 100 {
            0..12 => part(2, 0.05, 0.25),
            12..34 if low => part(2, 0.1, 0.4),
            12..58 => part(2, 0.4, 0.8),
            _ => part(2, 0.8, 1.15),
        };
        let mid = DVec2::new(
            ((2 * lot.at.x + lot.at.w) * STUD) as f64,
            ((2 * lot.at.z + lot.at.d) * STUD) as f64,
        ) / 2.0;
        let up = DVec2::new(part(3, -1.0, 1.0), part(4, -1.0, 1.0));
        Self {
            seed,
            hash: h,
            ground: lot.y as f64,
            mid,
            half: (lot.at.w.max(lot.at.d) * STUD) as f64 / 2.0,
            tall: tall as f64,
            left,
            up: up.normalize_or(DVec2::X),
            open: [5, 6, 7, 8].map(|k| chance(h, k, 34)),
            from: part(9, -0.3, 0.5) * tall as f64,
            burning: chance(h, 10, 30),
        }
    }

    /// How high over its ground it still stands at `p`.
    pub(super) fn crown(&self, p: DVec2) -> f64 {
        let across = (p - self.mid).dot(self.up) / self.half;
        // (Steps in it, as floors and walls break: broad ones and small.)
        let ragged = 95.0 * gradient2(self.hash, p.x / 130.0, p.y / 130.0)
            + 40.0 * gradient2(self.hash ^ 1, p.x / 47.0, p.y / 47.0);
        let rough = (self.tall / 400.0).min(1.0) + 0.3;
        self.left * self.tall + 0.22 * self.tall * across + ragged * rough
    }

    /// Whether height `y` at `p` is over what still stands.
    pub(super) fn over(&self, p: DVec2, y: f64) -> bool {
        y - self.ground > self.crown(p)
    }

    /// Whether what was at `p` is gone.
    pub(super) fn gone(&self, p: DVec3) -> bool {
        let up = p.y - self.ground;
        if up > self.crown(DVec2::new(p.x, p.z)) {
            return true;
        }
        // Bites out of it, and floors fallen through; fewer low down, where
        // it all stands on.
        let hole = gradient3(self.hash ^ 2, p.x / 170.0, p.y / 120.0, p.z / 170.0);
        hole > 0.52 - 0.17 * smoothstep(0.0, 500.0, up)
    }

    /// Whether a wall at `p` on side `side` (as `open`) came off.
    pub(super) fn bare(&self, p: DVec3, side: usize) -> bool {
        let ragged = 110.0 * gradient2(self.hash ^ 3, (p.x + p.z) / 90.0, p.y / 140.0);
        self.open[side] && p.y - self.ground > self.from + ragged
    }

    /// How deep rubble lies at `p`, on the lot or just off it.
    pub(super) fn rubble(&self, p: DVec2) -> f64 {
        let fallen = (1.0 - self.left).clamp(0.12, 1.0) * (self.tall / 500.0).clamp(0.45, 1.6);
        let v = (p - self.mid).abs() / self.half;
        let out = smoothstep(1.35, 0.7, v.max_element());
        let lies = 0.35 + gradient2(self.seed ^ SALT ^ 5, p.x / 105.0, p.y / 105.0);
        75.0 * fallen * out * lies
    }

    /// The parts still standing of a box of the building.
    pub(super) fn left(&self, m: Mass, fine: i64, f: &mut impl FnMut(Mass)) {
        let size = m.max - m.min;
        let n = |v: i64| ((v + fine / 2) / fine).clamp(1, 6);
        let (nx, nz) = (n(size.x), n(size.z));
        for (i, j) in (0..nz).flat_map(|j| (0..nx).map(move |i| (i, j))) {
            let x = (m.min.x + size.x * i / nx, m.min.x + size.x * (i + 1) / nx);
            let z = (m.min.z + size.z * j / nz, m.min.z + size.z * (j + 1) / nz);
            let mid = DVec2::new((x.0 + x.1) as f64, (z.0 + z.1) as f64) / 2.0;
            let top = (self.ground + self.crown(mid)) as i64;
            let top = top.min(m.max.y);
            if top < m.min.y + COURSE {
                continue;
            }
            let at = DVec3::new(mid.x, (m.min.y + top) as f64 / 2.0, mid.y);
            f(Mass {
                min: I64Vec3::new(x.0, m.min.y, z.0),
                max: I64Vec3::new(x.1, top, z.1),
                // (Darker than from near by, to stand out in the haze.)
                wall: burnt(m.wall, self.char(at) + 0.2, 1),
                roof: colour::CINDER,
            });
            // What burns inside shows on some floors.
            let h = hash3(self.hash, x.0, m.min.y, z.0);
            let floors = (top - m.min.y) / STOREY;
            for k in 0..floors.min(12) * self.burning as i64 {
                if !chance(h, k as u64, 22) {
                    continue;
                }
                let y = m.min.y + k * STOREY + 2 * COURSE;
                f(Mass {
                    min: I64Vec3::new(x.0 - 6, y, z.0 - 6),
                    max: I64Vec3::new(x.1 + 6, y + 2 * COURSE, z.1 + 6),
                    wall: colour::MAGMA,
                    roof: colour::MAGMA,
                });
            }
        }
    }

    /// How charred it is at `p`, 0 to 1.
    pub(super) fn char(&self, p: DVec3) -> f64 {
        // (Up the walls in long licks.)
        let lick = gradient3(self.seed ^ SALT ^ 6, p.x / 110.0, p.y / 330.0, p.z / 110.0);
        let own = (self.hash >> 40 & 0xff) as f64 / 255.0;
        (0.38 + 0.3 * own + 0.55 * lick + 0.15 * self.burning as i32 as f64).clamp(0.0, 1.0)
    }
}

/// What colour's left of `c` where it's `char`red so far (`h`: a piece's
/// own chance).
pub(super) fn burnt(c: Colour, char: f64, h: u64) -> Colour {
    use colour::*;
    // (Each piece a bit off the one beside it.)
    let char = char + ((h & 0xff) as f64 / 255.0 - 0.5) * 0.24;
    let red = matches!(
        c,
        RED | DARK_RED | REDDISH_BROWN | ORANGE | CORAL | PLANKS_DARK | PLANKS | BROWN | PINK
    );
    let dark = matches!(
        c,
        BLACK | DARK_GREY | DARK_BLUE | BLUE | DARK_GREEN | GREEN | TEAL | PURPLE | ASPHALT
    );
    let warm = matches!(c, TAN | DARK_TAN | CREAM | YELLOW | SANDSTONE);
    match (char * 10.0) as i64 {
        _ if (h >> 8).is_multiple_of(29) => RUST,
        _ if (h >> 8).is_multiple_of(19) => RUST_DARK,
        8.. => BASALT,
        6..8 => CINDER,
        4..6 if red => SCORCHED,
        4..6 => ASPHALT,
        2..4 if red => SCORCHED,
        2..4 if dark => ASPHALT,
        2..4 => DARK_GREY,
        _ if red => DARK_RED,
        _ if dark => DARK_GREY,
        _ if warm => DARK_TAN,
        _ => LIGHT_GREY,
    }
}
