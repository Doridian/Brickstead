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
}
