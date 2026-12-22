// Lamps too far off for their bricks to be drawn: by night each is a speck
// of light that never gets smaller than a pixel or so, only fainter.
// Prefixed with common.wgsl.

struct Light {
    // From its node's origin, in units.
    at: vec3<f32>,
    // How strong it is, of a street lamp; negative for a fire.
    strength: f32,
};
@group(1) @binding(0) var<storage, read> lights: array<Light>;
// The clouds before what's drawn, at half its size (clouds.rs).
@group(2) @binding(0) var clouds_tex: texture_2d<f32>;

struct LightOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) colour: vec3<f32>,
};

// The node's place among the draws comes in the vertices' numbers.
@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> LightOut {
    var out: LightOut;
    out.pos = vec4(0.0, 0.0, -2.0, 1.0);
    let light = lights[i];
    let rel = offsets[vi / 6u].origin.xyz + light.at;
    let dist = length(rel);
    let night = 1.0 - smoothstep(0.35, 0.8, g.sun.w);
    // The bricks themselves near by.
    let far = smoothstep(0.55 * g.lod_fade.x, g.lod_fade.y, dist);
    let clip = g.view_proj * vec4(rel, 1.0);
    if night * far <= 0.0 || clip.w <= 1.0 {
        return out;
    }
    let strength = abs(light.strength);
    // Units a pixel covers there.
    let pixel = clip.w * 2.0 / (g.screen.y * length(vec3(g.view_proj[0].y, g.view_proj[1].y, g.view_proj[2].y)));
    // Glare: about as wide on screen however far, a little more near by.
    let half = max(26.0 * sqrt(strength), pixel * (1.8 + 0.7 * strength));
    let corner = array(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(1.0, 1.0))[vi % 6u];
    let scale = vec2(g.screen.y / g.screen.x, 1.0) * half / pixel * 2.0 / g.screen.y;
    // A little nearer than it is, or the coarse land it stands on hides it.
    out.pos = vec4(clip.xy + corner * scale * clip.w, clip.z * 1.03, clip.w);
    out.uv = corner;
    let own = fract(dot(light.at, vec3(0.137, 0.071, 0.193)));
    let lamp = mix(vec3(1.0, 0.70, 0.36), vec3(1.0, 0.84, 0.60), own);
    let fire = vec3(1.0, 0.42, 0.12) * (0.85 + 0.15 * sin(g.water.x * TAU * floor(3.0 + 4.0 * own) + 40.0 * own));
    let through = 1.0 - haze(rel);
    // Clouds and smoke hide what's behind them. (In the depths there are
    // none, and none are looked for.)
    let screen = vec2<f32>(textureDimensions(clouds_tex));
    let at = (clip.xy / clip.w * vec2(0.5, -0.5) + 0.5) * screen;
    let there = textureLoad(clouds_tex, clamp(vec2<i32>(at), vec2(0), vec2<i32>(screen) - 1), 0).a;
    let clouds = select(there * there, 1.0, g.realm.y >= 0.5);
    let faint = 0.22 + 0.78 / (1.0 + dist / 9000.0);
    out.colour = select(lamp, fire, light.strength < 0.0) * strength * 2.0 * faint * sqrt(through) * through * clouds * night * far;
    return out;
}

@fragment
fn fs_main(in: LightOut) -> @location(0) vec4<f32> {
    let d = length(in.uv);
    let much = exp(-d * d * 7.0) + 0.10 * max(1.0 - d, 0.0);
    return vec4(in.colour * much * step(d, 1.0), 0.0);
}
