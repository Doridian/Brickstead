// Noise, flat and in space.

// Smooth value noise, 0 to 1, about one feature a unit of `p`.
fn foam_noise(p: vec2<f32>) -> f32 {
    let c = floor(p);
    let t = p - c;
    let u = t * t * (3.0 - 2.0 * t);
    return mix(
        mix(cell_hash(c), cell_hash(c + vec2(1.0, 0.0)), u.x),
        mix(cell_hash(c + vec2(0.0, 1.0)), cell_hash(c + vec2(1.0, 1.0)), u.x),
        u.y,
    );
}

fn cell_hash(c: vec2<f32>) -> f32 {
    let k = vec2<u32>(vec2<i32>(c));
    var h = (k.x * 0x8da6b343u) ^ (k.y * 0xd8163841u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = h ^ (h >> 12u);
    return f32(h & 0xffffu) / 65535.0;
}

// Noise like `foam_noise`, `n` features across every WAVE_PERIOD units of
// `xz` and the same in each, so it doesn't jump as the camera wraps.
fn tiled_noise(xz: vec2<f32>, n: f32) -> f32 {
    let p = xz * (n / WAVE_PERIOD);
    let c = floor(p);
    let t = p - c;
    let u = t * t * (3.0 - 2.0 * t);
    let a = c - n * floor(c / n);
    let b = (c + 1.0) - n * floor((c + 1.0) / n);
    return mix(
        mix(cell_hash(a), cell_hash(vec2(b.x, a.y)), u.x),
        mix(cell_hash(vec2(a.x, b.y)), cell_hash(b), u.x),
        u.y,
    );
}

fn lump(c: vec3<f32>) -> f32 {
    let k = vec3<u32>(vec3<i32>(c));
    var h = (k.x * 0x8da6b343u) ^ (k.y * 0xd8163841u) ^ (k.z * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = h ^ (h >> 12u);
    return f32(h & 0xffffu) / 65535.0;
}

// Smooth lumps a unit across, -1 to 1: x is how high, yzw its slope.
fn lumps(p: vec3<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let a = lump(i);
    let b = lump(i + vec3(1.0, 0.0, 0.0));
    let c = lump(i + vec3(0.0, 1.0, 0.0));
    let d = lump(i + vec3(1.0, 1.0, 0.0));
    let e = lump(i + vec3(0.0, 0.0, 1.0));
    let h = lump(i + vec3(1.0, 0.0, 1.0));
    let k = lump(i + vec3(0.0, 1.0, 1.0));
    let l = lump(i + vec3(1.0, 1.0, 1.0));
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + k;
    let k6 = a - b - e + h;
    let k7 = -a + b + c - d + e - h - k + l;
    let v = a + k1 * u.x + k2 * u.y + k3 * u.z + k4 * u.x * u.y + k5 * u.y * u.z + k6 * u.z * u.x + k7 * u.x * u.y * u.z;
    let s = du * vec3(
        k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z,
        k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x,
        k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y,
    );
    return vec4(2.0 * v - 1.0, 2.0 * s);
}
