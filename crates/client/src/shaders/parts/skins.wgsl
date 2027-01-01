// How bricks' surfaces are moulded, by the finish their colour has.

// How a brick's surface is moulded here (`colour::Finish`, whose numbers
// come as the palette's alpha, negative): which way it's tipped, how much
// darker than its colour it is, how it shines.
struct Skin {
    // Slope of the relief, along the brick's own axes.
    slope: vec3<f32>,
    tone: f32,
    // How strong the sun's glint is, how tight, and how much of the sky it
    // shows seen face on.
    gloss: f32,
    tight: f32,
    mirror: f32,
    // 1 for metal, whose reflections have its colour.
    metal: f32,
    // 1 for snow, which passes light on through itself, and glitters.
    snow: f32,
    // 1 for ore, with little faces all ways that catch any light.
    glitter: f32,
};

const GRAINY = 1u;
const STONE = 2u;
const BARK = 3u;
const BIRCH = 4u;
const WOOD = 5u;
const TURF = 6u;
const LEAF = 7u;
const METAL = 8u;
const POLISHED = 9u;
const SNOWY = 10u;
const PLASTER = 11u;
const ORE = 12u;
const CACTUS = 13u;
const PAPER = 14u;
const TILED = 15u;
const CARPET = 16u;
const ANODISED = 17u;
const POLYMER = 18u;

// How much the seams between bricks of finish `kind` show, of plastic's:
// leaves grow over them, and a carpet's laid in one.
fn seams(kind: u32) -> f32 {
    return select(select(1.0, 0.16, kind == LEAF), 0.05, kind == CARPET);
}

fn finish_of(alpha: f32) -> u32 {
    return select(0u, u32(-alpha + 0.5), alpha < -0.5);
}

// Bricks' edges are rounded off a little, over so many units: not in shape,
// but in how they take the light.
const ROUNDED = 1.3;

// How far over an edge `d` units away a face leans there.
fn rounded(d: f32) -> f32 {
    let k = clamp(1.0 - d / ROUNDED, 0.0, 1.0);
    return 1.6 * k * k * (1.5 - 0.5 * k);
}

// How much of that shows where a pixel is `px` units.
fn edges_show(px: f32) -> f32 {
    return 1.0 - smoothstep(0.5, 1.4, px);
}

// How much of relief `size` units across shows where a pixel is `px`.
fn shows(size: f32, px: f32) -> f32 {
    // (Without fine detail only up close.)
    let far = select(0.7, 0.25, cheaply()) * size;
    return 1.0 - smoothstep(0.36 * far, far, px);
}

// `lumps`, unless they show by nothing: most of what's in view is further off
// than the finest do.
fn lumps_by(p: vec3<f32>, much: f32) -> vec4<f32> {
    if much <= 0.0 {
        return vec4(0.0);
    }
    return lumps(p);
}

// Leaves overlapping like shingles, `p` across and up a face: xy the slope
// of the one on top, z how dark.
fn leaves(p: vec2<f32>) -> vec3<f32> {
    const WIDE = 3.0;
    const ROW = 1.7;
    let r = floor(p.y / ROW);
    for (var k = 3.0; k >= 1.0; k -= 1.0) {
        let row = r + k;
        // Each hangs from about its row's line, down over the next few.
        let shift = 0.5 * abs(row - 2.0 * floor(row * 0.5));
        let i = floor(p.x / WIDE + shift);
        let h = lump(vec3(i, row, 7.0));
        let h2 = fract(h * 17.0);
        let down = (row * ROW + (h2 - 0.8) * 1.3 - p.y) / (2.6 * ROW);
        if down < 0.0 || down > 1.0 {
            continue;
        }
        // Pointed, and turned a little one way or the other.
        let lean = (h - 0.5) * 1.5 * down;
        let across = (p.x / WIDE + shift - i - 0.5) * 2.0 + lean;
        let half_width = 1.25 * sqrt(down + 0.15) * (1.0 - down * down) * (0.85 + 0.3 * h2);
        if abs(across) < half_width {
            // Folded along its middle.
            let fold = sign(across) * 0.38;
            return vec3(
                fold + (h - 0.5) * 0.9,
                -0.25 - 0.35 * down + (h2 - 0.5) * 0.7,
                1.0 + (fract(h * 41.0) - 0.5) * 0.2 - 0.12 * down,
            );
        }
    }
    return vec3(0.0, 0.0, 0.62);
}

// The same at `at` on a face with normal `n`, laid on whichever way that's
// nearest to facing: the slope there, and how dark.
fn leaves_on(at: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let f = abs(n);
    if f.y > max(f.x, f.z) {
        let l = leaves(at.xz);
        return vec4(-l.x, 0.0, -l.y, l.z);
    }
    if f.x > f.z {
        let l = leaves(at.zy);
        return vec4(0.0, -l.y, -l.x, l.z);
    }
    let l = leaves(at.xy);
    return vec4(-l.x, -l.y, 0.0, l.z);
}

// A cactus's waxy skin at `p`, with fine furrows up it and paler flecks: the
// slope there, and how dark.
fn cactus_at(p: vec3<f32>, px: f32) -> vec4<f32> {
    let b = shows(2.4, px);
    if b <= 0.0 {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }
    let r = lumps(p * vec3(1.0, 0.09, 1.0) + 3.0);
    let fleck = smoothstep(0.42, 0.62, lumps(p * vec3(0.8, 0.5, 0.8) + 29.0).x);
    return vec4(r.yzw * vec3(0.3, 0.06, 0.3) * b, 1.0 + (0.16 * r.x + 0.3 * fleck) * b);
}

// Old wallpaper at `at` on a face with normal `n`: striped, faded and
// stained. How dark.
fn paper_at(at: vec3<f32>, n: vec3<f32>, px: f32) -> f32 {
    const WIDE = 8.0;
    let along = select(at.x, at.z, abs(n.x) > 0.5) / WIDE;
    let k = abs(fract(along) - 0.5);
    let soft = 0.5 * px / WIDE + 0.01;
    let broad = smoothstep(0.25 - soft, 0.25 + soft, k);
    let thin = 1.0 - smoothstep(0.03, 0.03 + 2.0 * soft, abs(k - 0.36));
    let stripes = (0.15 * broad - 0.1 * thin) * shows(WIDE, px);
    let blot = lumps(at * vec3(0.022, 0.012, 0.022) + 23.0).x;
    let run = lumps(at * vec3(0.12, 0.012, 0.12) + 5.0).x;
    let stain = 0.16 * smoothstep(0.12, 0.6, blot) + 0.1 * smoothstep(0.25, 0.8, run);
    return 1.0 - stripes - stain * shows(40.0, px);
}

// Little glazed tiles at `at` on a face with normal `n`: xyz the slope at
// their edges, w how dark.
fn tiles_at(at: vec3<f32>, n: vec3<f32>, px: f32) -> vec4<f32> {
    const WIDE = 5.0;
    let b = shows(3.4, px);
    if b <= 0.0 {
        return vec4(0.0, 0.0, 0.0, 0.95);
    }
    let cell = at / WIDE;
    let k = fract(cell) - 0.5;
    // (Not across the face itself.)
    let flat_on = step(abs(n), vec3(0.5));
    let edge = smoothstep(vec3(0.43), vec3(0.48), abs(k)) * flat_on;
    let grout = max(edge.x, max(edge.y, edge.z));
    let each = lump(floor(cell + 0.01) * flat_on + 3.0) - 0.5;
    return vec4(sign(k) * edge * 0.5 * b, 1.0 + (0.05 * each - 0.26 * grout) * b);
}

// Ore's skin at `at`, before anything else is known of it.
fn ore_at(at: vec3<f32>, px: f32) -> Skin {
    var s = Skin(vec3(0.0), 1.0, 0.0, 20.0, 0.0, 0.0, 0.0, 0.0);
    // Lumps of metal standing out of dark stone. From afar they're
    // all there is to see: it's to be found by them.
    let b = shows(5.0, px);
    var metal = 0.8;
    s.tone = 0.9;
    if b > 0.0 {
        let wide = lumps(at * 0.24 + 60.0);
        let fine = lumps(at * 0.8 + 17.0);
        let high = wide.x + 0.35 * fine.x;
        let m = smoothstep(-0.14, 0.02, high);
        metal = mix(metal, m, b);
        s.tone = mix(0.9, mix(0.13, 1.1 + 0.15 * fine.x, m), b);
        s.slope = (wide.yzw * 0.4 + fine.yzw * 0.2) * b;
    }
    s.gloss = 0.9 * metal;
    s.tight = 34.0;
    s.mirror = 0.5 * metal;
    s.metal = metal;
    s.glitter = metal;
    return s;
}

// A carpet's tone, and its slope: loops in rows, and where many have walked.
fn carpet(at: vec3<f32>, px: f32) -> vec4<f32> {
    let a = shows(1.1, px);
    let b = shows(9.0, px);
    let fine = lumps_by(at * vec3(1.9, 1.0, 1.9), a);
    let row = sin(at.x * 2.6 + 0.5 * fine.x);
    let slope = (fine.yzw * 0.45 + vec3(0.16 * row, 0.0, 0.0)) * a;
    let worn = lumps_by(at * vec3(0.17, 0.1, 0.17) + 7.0, b).x;
    // What's been spilt, or has come up from below.
    let blot = lumps(at * vec3(0.02, 0.01, 0.02) + 31.0).x;
    let old = lumps(at * vec3(0.055, 0.02, 0.055) + 3.0).x;
    let stain = 0.26 * smoothstep(0.18, 0.42, blot) + 0.1 * smoothstep(0.3, 0.55, old);
    let tone = 1.0 + (0.2 * fine.x + 0.05 * row) * a + 0.1 * worn * b;
    return vec4(tone - stain * shows(40.0, px), slope);
}

// Free quads carry unscaled mesh coordinates, eight per model unit.
// Fine tool marks run along the length of the part.
fn anodised_at(at: vec3<f32>, px: f32) -> Skin {
    let a = shows(1.6, px);
    let cut = lumps_by(at * vec3(0.67, 0.67, 0.12), a);
    let slope = cut.yzw * vec3(0.06, 0.06, 0.008) * a;
    // (What it shows of the sky is `steel_sheen`'s.)
    return Skin(slope, 0.62 + 0.06 * cut.x * a, 0.4, 22.0, 0.0, 0.0, 0.0, 0.0);
}

fn polymer_at(at: vec3<f32>, px: f32) -> Skin {
    let a = shows(1.35, px);
    let fleck = lumps_by(at * 0.75, a);
    return Skin(fleck.yzw * 0.10 * a, 1.0 + 0.14 * fleck.x * a, 0.038, 8.0, 0.004, 0.0, 0.0, 0.0);
}

// Swap the grain axis with y for both the surface and its slope.
fn along_grain(v: vec3<f32>, grain: u32) -> vec3<f32> {
    if grain == 1u { return v.yxz; }
    if grain == 2u { return v.xzy; }
    return v;
}

// The finish `kind` at `at` (section-local) on a face whose normal in the
// same frame is `n`; `grain` is the axis its grain runs along (0 y, 1 x,
// 2 z) and `px` a pixel's size there.
fn skin_at(kind: u32, at: vec3<f32>, n: vec3<f32>, grain: u32, px: f32) -> Skin {
    var s = Skin(vec3(0.0), 1.0, 0.0, 20.0, 0.0, 0.0, 0.0, 0.0);
    let p = along_grain(at, grain);
    let m = along_grain(n, grain);
    let end = smoothstep(0.7, 0.9, abs(m.y));
    var slope = vec3(0.0);
    switch kind {
        case GRAINY: {
            let a = shows(1.0, px);
            let b = shows(5.0, px);
            if b > 0.0 {
                let fine = lumps_by(at * 1.3, a);
                let wide = lumps(at * 0.27 + 40.0);
                slope = fine.yzw * 0.28 * a + wide.yzw * 0.12 * b;
                s.tone = 1.0 + 0.07 * fine.x * a + 0.05 * wide.x * b;
            }
        }
        case STONE: {
            let a = shows(1.6, px);
            let b = shows(7.0, px);
            if b > 0.0 {
                let wide = lumps(at * 0.2);
                // Creased where it crosses nothing: hewn facets.
                let mid = lumps(at * 0.42 + 13.0);
                let fine = lumps_by(at * 1.1 + 31.0, a);
                slope = (wide.yzw * 0.5 - sign(mid.x) * mid.yzw * 0.42) * b + fine.yzw * 0.16 * a;
                s.tone = 1.0 + (0.12 * abs(mid.x) - 0.06) * b + 0.05 * fine.x * a;
            }
            s.gloss = 0.05;
            s.tight = 12.0;
        }
        case BARK: {
            let b = shows(2.6, px);
            if b > 0.0 {
                // Long plates between furrows that wander and join.
                let squash = vec3(0.42, 0.075, 0.42);
                let bend = lumps(p * vec3(0.12, 0.09, 0.12) + 9.0).x * 0.9;
                let r = lumps(p * squash + vec3(bend, 0.0, bend));
                let fine = lumps(p * vec3(1.1, 0.22, 1.1) + 21.0);
                let furrow = 1.0 - smoothstep(0.0, 0.32, abs(r.x));
                let side = -sign(r.x) * furrow;
                slope = (-r.yzw * side * 1.9 + fine.yzw * vec3(0.3, 0.1, 0.3)) * b;
                s.tone = 1.0 + (0.04 - 0.2 * furrow + 0.06 * fine.x) * b;
                // Sawn through: its rings, paler.
                s.tone = mix(s.tone, 1.35, end * b);
                slope *= 1.0 - end;
            }
        }
        case BIRCH: {
            let b = shows(1.6, px);
            if b > 0.0 {
                // Short dark scores round the trunk.
                let r = lumps(p * vec3(0.24, 0.95, 0.24) + 5.0);
                let patchy = lumps(p * vec3(0.1, 0.13, 0.1) + 17.0).x;
                let score = smoothstep(0.38, 0.55, r.x + 0.35 * patchy) * (1.0 - end);
                slope = r.yzw * vec3(0.1, 0.3, 0.1) * b;
                s.tone = 1.0 - (0.72 * score - 0.04 * r.x) * b;
            }
            s.gloss = 0.08;
            s.tight = 14.0;
        }
        case CACTUS: {
            let c = cactus_at(p, px);
            slope = c.xyz;
            s.tone = c.w;
            s.gloss = 0.16;
            s.tight = 16.0;
        }
        case PAPER: {
            s.tone = paper_at(at, n, px);
            s.gloss = 0.04;
            s.tight = 10.0;
        }
        case TILED: {
            let t = tiles_at(at, n, px);
            slope = t.xyz;
            s.tone = t.w;
            s.gloss = 0.75;
            s.tight = 90.0;
            s.mirror = 0.12;
        }
        case WOOD: {
            let b = shows(1.7, px);
            if b > 0.0 {
                let bend = lumps(p * vec3(0.1, 0.035, 0.1)).x * 1.6;
                let r = lumps(p * vec3(0.6, 0.03, 0.6) + vec3(bend, 0.0, bend));
                let fine = lumps(p * vec3(1.9, 0.1, 1.9) + 11.0);
                slope = (r.yzw * 0.2 + fine.yzw * 0.12) * vec3(1.0, 0.3, 1.0) * b;
                s.tone = 1.0 + (0.13 * r.x + 0.08 * fine.x) * b;
            }
            s.gloss = 0.1;
            s.tight = 16.0;
        }
        case TURF: {
            let a = shows(0.9, px);
            let b = shows(6.0, px);
            if b > 0.0 {
                let fine = lumps_by(at * vec3(1.7, 0.7, 1.7), a);
                let wide = lumps(at * 0.23 + 3.0);
                slope = fine.yzw * 0.4 * a + wide.yzw * 0.16 * b;
                s.tone = 1.0 + 0.2 * fine.x * a + 0.09 * wide.x * b;
            }
        }
        case CARPET: {
            let c = carpet(at, px);
            slope = c.yzw;
            s.tone = c.x;
            s.gloss = 0.0;
            s.tight = 8.0;
        }
        case LEAF: {
            let b = shows(3.0, px);
            if b > 0.0 {
                let l = leaves_on(at, n);
                slope = l.xyz * b;
                s.tone = mix(1.0, l.w, b);
            }
            s.gloss = 0.12;
            s.tight = 14.0;
        }
        case METAL: {
            let b = shows(0.8, px);
            if b > 0.0 {
                // Brushed.
                slope = lumps(at * vec3(1.6, 0.12, 1.6)).yzw * 0.03 * b;
            }
            s.gloss = 0.9;
            s.tight = 38.0;
            s.mirror = 0.55;
            s.metal = 1.0;
        }
        case ANODISED: { return anodised_at(at, px); }
        case POLYMER: { return polymer_at(at, px); }
        case POLISHED: {
            s.gloss = 0.8;
            s.tight = 160.0;
            s.mirror = 0.1;
        }
        case SNOWY: {
            let a = shows(1.2, px);
            let b = shows(6.0, px);
            if b > 0.0 {
                let fine = lumps_by(at * 1.1, a);
                let wide = lumps(at * 0.2 + 40.0);
                slope = fine.yzw * 0.12 * a + wide.yzw * 0.13 * b;
                s.tone = 1.0 + 0.025 * fine.x * a + 0.02 * wide.x * b;
            }
            s.snow = 1.0;
        }
        case ORE: {
            s = ore_at(at, px);
            slope = s.slope;
        }
        case PLASTER: {
            let a = shows(1.0, px);
            let b = shows(5.0, px);
            let c = shows(26.0, px);
            if c > 0.0 {
                // Trowelled, sandy up close, and streaked where rain has run
                // down it.
                let fine = lumps_by(at * 1.5, a);
                let wide = lumps_by(at * vec3(0.33, 0.26, 0.33) + 11.0, b);
                let run = lumps(at * vec3(0.16, 0.018, 0.16) + 5.0);
                let blot = lumps(at * 0.05 + 23.0);
                slope = fine.yzw * 0.13 * a + wide.yzw * 0.10 * b;
                s.tone = 1.0 + 0.05 * fine.x * a + 0.045 * wide.x * b
                    + (0.05 * blot.x - 0.1 * smoothstep(0.1, 0.75, run.x) * (1.0 - end)) * c;
            }
            s.gloss = 0.1;
            s.tight = 18.0;
        }
        default: {
            // Plain plastic, never moulded quite flat, scuffed here and there.
            let a = shows(1.0, px);
            let b = shows(9.0, px);
            s.gloss = 0.3;
            if b > 0.0 {
                let fine = lumps_by(at * 1.8, a);
                let wide = lumps(at * 0.13 + 7.0);
                slope = fine.yzw * 0.035 * a + wide.yzw * 0.045 * b;
                s.tone = 1.0 + 0.02 * fine.x * a + 0.035 * wide.x * b;
                s.gloss = 0.3 - 0.1 * smoothstep(0.0, 0.7, wide.x) * b;
            }
            s.tight = 48.0;
            s.mirror = 0.03;
        }
    }
    s.slope = along_grain(slope, grain);
    return s;
}

// Normal `n` tipped by relief sloping `slope` (as drawn).
fn tipped(n: vec3<f32>, slope: vec3<f32>) -> vec3<f32> {
    return normalize(n - (slope - n * dot(slope, n)));
}
