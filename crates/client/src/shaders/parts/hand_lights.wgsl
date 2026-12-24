// Light in people's hands (tools/light.rs): torches, and flashlights with a
// beam. What's in between isn't looked at. One in a cave takes about 0.05 ms
// of 3.6 (2560 x 1440, a Radeon RX 7900 XTX).

// How far round the beam's middle it's bright, and where it ends (cosines).
const BEAM = vec2(0.90, 0.972);

// What they give a surface at `rel` that faces `n`.
fn hand_lights(rel: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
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
            much *= 0.02 + 0.98 * smoothstep(BEAM.x, BEAM.y, -dot(beam.xyz, way));
        }
        sum += colour.rgb * (fade * much);
    }
    return sum;
}
