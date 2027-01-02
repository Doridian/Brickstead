// Light that moves about: torches and flashlights in people's hands
// (tools/light.rs), and lamps on vehicles. What's in between is in a map each
// has of how far it is to the first brick in every direction (sight/). One
// torch with its map doesn't show in the frame's 3.3 ms (2560 x 1440, a Radeon
// RX 7900 XTX).

// Directions along a map's side. It's kept by the gaps between them, those
// past its edges too: a texel has how far it is in the four directions round
// one (`gaps` in sight/mod.rs).
const SIGHT_SIDE = 64;
const SIGHT_GAPS = SIGHT_SIDE + 1;
// How much nearer the light than a surface what's hidden it must be, and how
// far before it (units): bricks are only known to a stud and a plate.
const SIGHT_SLACK = 14.0;

// Two directions square to `d` and each other.
fn sight_beside(d: vec3<f32>) -> mat2x3<f32> {
    let x = normalize(cross(select(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), abs(d.y) < 0.9), d));
    return mat2x3(x, cross(d, x));
}

// The way direction `c` of a map goes: `way` in sight/mod.rs.
fn sight_way(c: vec2<i32>, beam: bool, along: vec3<f32>, beside: mat2x3<f32>, wide: f32) -> vec3<f32> {
    let uv = (vec2<f32>(c) + 0.5) * 2.0 / f32(SIGHT_SIDE) - 1.0;
    if beam {
        return normalize(along + beside * uv * wide);
    }
    let z = 1.0 - abs(uv.x) - abs(uv.y);
    let fold = max(-z, 0.0);
    return normalize(vec3(uv - fold * select(vec2(-1.0), vec2(1.0), uv >= vec2(0.0)), z));
}

// Which direction of a map `c` is, which may be one past its edges: over those
// of a beam's there's no more, over others' its other half, turned round.
fn sight_cell(c: vec2<i32>, beam: bool) -> vec2<i32> {
    if beam {
        return clamp(c, vec2(0), vec2(SIGHT_SIDE - 1));
    }
    var on = c;
    if on.x < 0 || on.x >= SIGHT_SIDE {
        on = vec2(clamp(on.x, 0, SIGHT_SIDE - 1), SIGHT_SIDE - 1 - on.y);
    }
    if on.y < 0 || on.y >= SIGHT_SIDE {
        on = vec2(SIGHT_SIDE - 1 - on.x, clamp(on.y, 0, SIGHT_SIDE - 1));
    }
    return on;
}

// How much of light `i` gets to `rel`, on a surface that faces `n`.
fn sight(i: u32, rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let origin = g.seen_from[i];
    if origin.w == 0.0 {
        return 1.0;
    }
    let to = rel - origin.xyz;
    let far = length(to);
    let d = to / max(far, 1e-3);
    let beam = g.hand_dir[i].w > 0.0;
    let along = g.seen_along[i].xyz;
    // Half as wide as its map is, a unit off, and what's between two places
    // of it that far off.
    let wide = g.seen_along[i].w;
    let slack = SIGHT_SLACK + select(0.0, 0.02 * wide * far, beam);
    var beside = mat2x3<f32>();
    var uv: vec2<f32>;
    if beam {
        beside = sight_beside(along);
        let ahead = dot(d, along);
        if ahead < 0.1 {
            return 0.0;
        }
        uv = d * beside / (ahead * wide);
        if max(abs(uv.x), abs(uv.y)) > 1.0 {
            return 0.0;
        }
    } else {
        let o = d / (abs(d.x) + abs(d.y) + abs(d.z));
        uv = o.xy;
        if o.z < 0.0 {
            uv = (1.0 - abs(o.yx)) * select(vec2(-1.0), vec2(1.0), o.xy >= vec2(0.0));
        }
    }
    let at = (uv * 0.5 + 0.5) * f32(SIGHT_SIDE) - 0.5;
    let first = clamp(vec2<i32>(floor(at)), vec2(-1), vec2(SIGHT_SIDE - 1));
    let gap = (first.y + 1) * SIGHT_GAPS + first.x + 1;
    let hits = wave_cells[SIGHTS_AT + i32(i) * SIGHT_GAPS * SIGHT_GAPS + gap];
    var hidden = hits < vec4(far - slack);
    if !any(hidden) {
        return 1.0;
    }
    // The surface's own plane, seen from the light: what's on it hides none of
    // it, however flat the light falls. (One facing away has all before it.)
    let plane = dot(n, to);
    if plane < 0.0 {
        for (var k = 0; k < 4; k++) {
            if hidden[k] {
                let way = sight_way(sight_cell(first + vec2(k & 1, k >> 1u), beam), beam, along, beside, wide);
                hidden[k] = dot(n, way) * hits[k] - plane > slack;
            }
        }
    }
    let part = at - floor(at);
    let off = 1.0 - part;
    let open = select(vec4(1.0), vec4(0.0), hidden);
    let sum = dot(open, vec4(off.x * off.y, part.x * off.y, off.x * part.y, part.x * part.y));
    return smoothstep(0.0, 1.0, sum);
}

// What they give a surface at `rel` that faces `n`, or `flat_n` but for its
// relief.
fn hand_lights(rel: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>) -> vec3<f32> {
    var sum = vec3(0.0);
    let count = u32(g.realm.w);
    for (var i = 0u; i < count; i++) {
        let to = g.hand_at[i].xyz - rel;
        let reach = g.hand_at[i].w;
        let far2 = dot(to, to);
        if far2 >= reach * reach {
            continue;
        }
        let dist = sqrt(far2);
        let way = to / max(dist, 1e-3);
        let colour = g.hand_colour[i];
        // Half of it's gone at `colour.w`, and all at its reach.
        let near = far2 / (reach * reach);
        let fade = (1.0 - near * near) * (1.0 - near * near) / (1.0 + far2 / (colour.w * colour.w));
        // (A little gets round corners, off all the rest.)
        var much = 0.12 + 0.88 * max(dot(n, way), 0.0);
        let beam = g.hand_dir[i];
        if beam.w > 0.0 {
            // It ends `w` (a cosine) round its middle. (Of one in a hand a
            // little goes everywhere.)
            let round = smoothstep(beam.w, mix(beam.w, 1.0, 0.72), -dot(beam.xyz, way));
            much *= mix(round, 1.0, select(0.0, 0.02, beam.w < 0.91));
        } else {
            // (Lamps that shine one way, `-w` of what they give.)
            much *= mix(1.0, smoothstep(-0.2, 0.7, -dot(beam.xyz, way)), -beam.w);
        }
        if much * fade < 0.002 {
            continue;
        }
        sum += colour.rgb * (fade * much * sight(i, rel, flat_n));
    }
    return sum;
}
