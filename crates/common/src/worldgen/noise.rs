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

/// 2D gradient noise, roughly in −1..1, with a lattice period of 1.
pub fn gradient2(seed: u64, x: f64, z: f64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (ix, iz) = (x0 as i64, z0 as i64);
    let corner = |dx: i64, dz: i64| {
        let (gx, gz) = GRADIENTS[(hash2(seed, ix + dx, iz + dz) & 7) as usize];
        gx * (fx - dx as f64) + gz * (fz - dz as f64)
    };
    let (u, v) = (fade(fx), fade(fz));
    lerp(
        lerp(corner(0, 0), corner(1, 0), u),
        lerp(corner(0, 1), corner(1, 1), u),
        v,
    )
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
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let (ix, iy, iz) = (x0 as i64, y0 as i64, z0 as i64);
    let g = cached_corners3(seed, ix, iy, iz);
    let corner = |dx: i64, dy: i64, dz: i64| {
        let k = dx | dy << 1 | dz << 2;
        let (gx, gy, gz) = GRADIENTS3[(g >> (4 * k) & 15) as usize];
        gx * (fx - dx as f64) + gy * (fy - dy as f64) + gz * (fz - dz as f64)
    };
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let plane = |dz: i64| {
        lerp(
            lerp(corner(0, 0, dz), corner(1, 0, dz), u),
            lerp(corner(0, 1, dz), corner(1, 1, dz), u),
            v,
        )
    };
    lerp(plane(0), plane(1), w)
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
