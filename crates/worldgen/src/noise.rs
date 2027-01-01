//! Deterministic noise. Only IEEE basic operations (+ − × ÷, floor) and
//! integer hashing are used: they give bit-identical results on every
//! platform, including wasm. No libm functions (sin, exp, ...) and no
//! `mul_add`.

/// splitmix64 finaliser.
pub fn mix(mut h: u64) -> u64 {
    h = (h ^ h >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ h >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ h >> 31
}

pub fn hash2(seed: u64, x: i64, z: i64) -> u64 {
    mix(seed ^ mix((x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (z as u64)))
}

/// The `k`th number that follows from `h`.
pub(crate) fn rnd(h: u64, k: u64) -> u64 {
    mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// One from `lo` up to `hi`, that not included.
pub(crate) fn range(h: u64, k: u64, lo: i64, hi: i64) -> i64 {
    lo + (rnd(h, k) % (hi - lo).max(1) as u64) as i64
}

/// One of a list.
pub(crate) fn pick<T: Copy>(h: u64, k: u64, list: &[T]) -> T {
    list[(rnd(h, k) % list.len() as u64) as usize]
}

/// Whether it's one of so many in a hundred.
pub(crate) fn chance(h: u64, k: u64, percent: u64) -> bool {
    rnd(h, k) % 100 < percent
}

/// From 0 at `e0` to 1 at `e1` (either may be the higher), gently at both
/// ends.
pub fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Unit gradients: 8 directions, axis-aligned and diagonal.
const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
const GRADIENTS: [(f64, f64); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (D, D),
    (-D, D),
    (D, -D),
    (-D, -D),
];

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// The whole number at or under `x`, both ways. (`f64::floor` is a call
/// into libm where the target has no instruction for it, as x86-64 at its
/// plainest: a good part of what noise would cost.)
pub(crate) fn floor(x: f64) -> (i64, f64) {
    let i = x as i64;
    let i = i - (i as f64 > x) as i64;
    (i, i as f64)
}

/// 2D gradient noise, roughly in −1..1, with a lattice period of 1.
pub fn gradient2(seed: u64, x: f64, z: f64) -> f64 {
    let ((ix, x0), (iz, z0)) = (floor(x), floor(z));
    let (fx, fz) = (x - x0, z - z0);
    let g = cached_corners2(seed, ix, iz);
    let corner = |dx: usize, dz: usize| {
        let (gx, gz) = GRADIENTS[(g >> (3 * (dx + 2 * dz)) & 7) as usize];
        gx * (fx - dx as f64) + gz * (fz - dz as f64)
    };
    let (u, v) = (fade(fx), fade(fz));
    lerp(
        lerp(corner(0, 0), corner(1, 0), u),
        lerp(corner(0, 1), corner(1, 1), u),
        v,
    )
}

/// That, and how it rises along x and z.
pub fn gradient2_slope(seed: u64, x: f64, z: f64) -> (f64, f64, f64) {
    let ((ix, x0), (iz, z0)) = (floor(x), floor(z));
    let (fx, fz) = (x - x0, z - z0);
    let g = cached_corners2(seed, ix, iz);
    let corner = |dx: usize, dz: usize| {
        let (gx, gz) = GRADIENTS[(g >> (3 * (dx + 2 * dz)) & 7) as usize];
        (gx * (fx - dx as f64) + gz * (fz - dz as f64), gx, gz)
    };
    let (a, b, c, d) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
    let (u, v) = (fade(fx), fade(fz));
    let fade_slope = |t: f64| 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let both =
        |f: fn(&(f64, f64, f64)) -> f64| lerp(lerp(f(&a), f(&b), u), lerp(f(&c), f(&d), u), v);
    (
        both(|k| k.0),
        both(|k| k.1) + fade_slope(fx) * lerp(b.0 - a.0, d.0 - c.0, v),
        both(|k| k.2) + fade_slope(fz) * (lerp(c.0, d.0, u) - lerp(a.0, b.0, u)),
    )
}

/// The gradients at a lattice cell's four corners, 3 bits each.
fn corners2(seed: u64, ix: i64, iz: i64) -> u64 {
    (0..4).fold(0, |g, k| {
        g | (hash2(seed, ix + (k & 1), iz + (k >> 1)) & 7) << (3 * k)
    })
}

/// Cells lately asked for, as for `gradient3`: each layer of noise has its
/// own seed, and one point is mostly by the last.
const CACHED2: usize = 1024;
type Cell2 = std::cell::Cell<(u64, i64, i64, u64)>;
std::thread_local! {
    static CORNERS2: [Cell2; CACHED2] =
        const { [const { std::cell::Cell::new((0, i64::MIN, 0, 0)) }; CACHED2] };
}

fn cached_corners2(seed: u64, ix: i64, iz: i64) -> u64 {
    let slot = seed
        .wrapping_add((ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add((iz as u64).wrapping_mul(0xd6e8_feb8_6659_fd93))
        >> 54;
    CORNERS2.with(|c| {
        let e = &c[slot as usize];
        let (s, x, z, g) = e.get();
        if (s, x, z) == (seed, ix, iz) {
            return g;
        }
        let g = corners2(seed, ix, iz);
        e.set((seed, ix, iz, g));
        g
    })
}

/// Sum of octaves: `(wavelength, amplitude)` pairs, each with its own seed.
pub fn fbm2(seed: u64, x: f64, z: f64, octaves: &[(f64, f64)]) -> f64 {
    octaves
        .iter()
        .enumerate()
        .map(|(i, &(wavelength, amplitude))| {
            gradient2(
                mix(seed.wrapping_add(i as u64)),
                x / wavelength,
                z / wavelength,
            ) * amplitude
        })
        .sum()
}

pub fn hash3(seed: u64, x: i64, y: i64, z: i64) -> u64 {
    mix(hash2(seed, x, z) ^ (y as u64).wrapping_mul(0xd6e8_feb8_6659_fd93))
}

/// Gradients to the middles of a cube's twelve edges.
const GRADIENTS3: [(f64, f64, f64); 12] = [
    (1.0, 1.0, 0.0),
    (-1.0, 1.0, 0.0),
    (1.0, -1.0, 0.0),
    (-1.0, -1.0, 0.0),
    (1.0, 0.0, 1.0),
    (-1.0, 0.0, 1.0),
    (1.0, 0.0, -1.0),
    (-1.0, 0.0, -1.0),
    (0.0, 1.0, 1.0),
    (0.0, -1.0, 1.0),
    (0.0, 1.0, -1.0),
    (0.0, -1.0, -1.0),
];

/// The gradients at a lattice cell's eight corners, 4 bits each.
fn corners3(seed: u64, ix: i64, iy: i64, iz: i64) -> u32 {
    let mut g = 0;
    for k in 0..8 {
        let (dx, dy, dz) = (k & 1, k >> 1 & 1, k >> 2 & 1);
        g |= ((hash3(seed, ix + dx, iy + dy, iz + dz) % 12) as u32) << (4 * k);
    }
    g
}

/// Lattice cells' corners lately asked for, by a hash of where: nearby
/// samples mostly share a cell, and hashing its corners is the cost.
const CACHED: usize = 256;
type Corners = [(u64, i64, i64, i64, u32); CACHED];
std::thread_local! {
    static CORNERS: std::cell::RefCell<Box<Corners>> =
        std::cell::RefCell::new(Box::new([(0, i64::MIN, 0, 0, 0); CACHED]));
}

fn cached_corners3(seed: u64, ix: i64, iy: i64, iz: i64) -> u32 {
    let slot = (hash3(seed, ix, iy, iz) as usize) % CACHED;
    CORNERS.with(|c| {
        let mut c = c.borrow_mut();
        let e = &mut c[slot];
        if (e.0, e.1, e.2, e.3) != (seed, ix, iy, iz) {
            *e = (seed, ix, iy, iz, corners3(seed, ix, iy, iz));
        }
        e.4
    })
}

/// 3D gradient noise, roughly in −1..1, with a lattice period of 1.
pub fn gradient3(seed: u64, x: f64, y: f64, z: f64) -> f64 {
    Upright::new(seed, x, z).at(y)
}

/// [`gradient3`] up and down one line: what's asked for a cell at a time
/// up a column, and hardly leaves the lattice's cell.
#[derive(Clone, Copy, Debug)]
pub struct Upright {
    seed: u64,
    ix: i64,
    iz: i64,
    fx: f64,
    fz: f64,
    u: f64,
    w: f64,
    /// The cell last asked in, and its corners.
    iy: i64,
    corners: u32,
}

impl Upright {
    pub fn new(seed: u64, x: f64, z: f64) -> Self {
        let ((ix, x0), (iz, z0)) = (floor(x), floor(z));
        let (fx, fz) = (x - x0, z - z0);
        Self {
            seed,
            ix,
            iz,
            fx,
            fz,
            u: fade(fx),
            w: fade(fz),
            iy: i64::MIN,
            corners: 0,
        }
    }

    pub fn at(&mut self, y: f64) -> f64 {
        let (iy, y0) = floor(y);
        let (fx, fy, fz) = (self.fx, y - y0, self.fz);
        if iy != self.iy {
            self.iy = iy;
            self.corners = cached_corners3(self.seed, self.ix, iy, self.iz);
        }
        let g = self.corners;
        let corner = |dx: i64, dy: i64, dz: i64| {
            let k = dx | dy << 1 | dz << 2;
            let (gx, gy, gz) = GRADIENTS3[(g >> (4 * k) & 15) as usize];
            gx * (fx - dx as f64) + gy * (fy - dy as f64) + gz * (fz - dz as f64)
        };
        let v = fade(fy);
        let plane = |dz: i64| {
            lerp(
                lerp(corner(0, 0, dz), corner(1, 0, dz), self.u),
                lerp(corner(0, 1, dz), corner(1, 1, dz), self.u),
                v,
            )
        };
        lerp(plane(0), plane(1), self.w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_noise_is_bounded_and_zero_on_lattice() {
        assert_eq!(gradient2(1, 3.0, -7.0), 0.0);
        for i in 0..10_000 {
            let v = gradient2(42, i as f64 * 0.137, i as f64 * -0.071);
            assert!((-1.0..=1.0).contains(&v), "{v}");
        }
    }

    #[test]
    fn floors_as_floor_does() {
        for x in [
            0.0,
            -0.0,
            0.5,
            -0.5,
            3.0,
            -3.0,
            -3.000001,
            1e12 + 0.25,
            -1e12 - 0.25,
        ] {
            assert_eq!(floor(x), (x.floor() as i64, x.floor()), "{x}");
        }
    }

    #[test]
    fn gradient3_is_bounded_and_zero_on_lattice() {
        assert_eq!(gradient3(1, 3.0, -2.0, -7.0), 0.0);
        let mut lo: f64 = 0.0;
        let mut hi: f64 = 0.0;
        for i in 0..20_000 {
            let v = gradient3(42, i as f64 * 0.137, i as f64 * 0.053, i as f64 * -0.071);
            assert!((-1.5..=1.5).contains(&v), "{v}");
            lo = lo.min(v);
            hi = hi.max(v);
        }
        assert!(lo < -0.4 && hi > 0.4, "{lo} {hi}");
    }
}
