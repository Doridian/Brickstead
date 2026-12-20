// Placeholder ground: an infinite stud grid on a horizontal plane, ray-cast
// per pixel from a fullscreen triangle. Lines every stud, every 8 studs and
// every section (640 units).

struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // xyz: camera position modulo one section, so grid maths stays precise
    // far from the origin. w: plane height relative to the camera.
    cam_frac: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: VsOut;
    out.pos = vec4(ndc, 0.0, 1.0);
    out.ndc = ndc;
    return out;
}

const SKY = vec3(0.4, 0.6, 0.9);

// Antialiased line mask for a grid with the given spacing; fades out once
// lines get closer than a pixel apart.
fn lines(c: vec2<f32>, spacing: f32, width: f32) -> f32 {
    let cs = c / spacing;
    let w = fwidth(cs);
    let d = abs(fract(cs - 0.5) - 0.5) / (w * width);
    let line = 1.0 - min(min(d.x, d.y), 1.0);
    let density = max(w.x, w.y);
    return line * clamp(1.0 - (density - 0.1) * 4.0, 0.0, 1.0);
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_main(in: VsOut) -> FsOut {
    // Camera is at the origin; unproject two depths to get the view ray.
    let a = g.inv_view_proj * vec4(in.ndc, 1.0, 1.0);
    let b = g.inv_view_proj * vec4(in.ndc, 0.5, 1.0);
    let dir = normalize(b.xyz / b.w - a.xyz / a.w);

    let t_raw = g.cam_frac.w / dir.y;
    let hit_ground = t_raw > 0.0;
    let t = select(1.0, t_raw, hit_ground);
    let hit = dir * t;
    let c = hit.xz + g.cam_frac.xz;

    // Derivatives before any discard, so they stay in uniform control flow.
    let stud = lines(c, 10.0, 1.0);
    let eight = lines(c, 80.0, 1.5);
    let section = lines(c, 640.0, 2.5);

    var col = vec3(0.16, 0.42, 0.13);
    col = mix(col, vec3(0.10, 0.30, 0.08), stud * 0.6);
    col = mix(col, vec3(0.05, 0.18, 0.04), eight);
    col = mix(col, vec3(0.85, 0.75, 0.2), section);
    let fog = 1.0 - exp(-t / 20000.0);
    col = mix(col, SKY, fog);

    if !hit_ground {
        discard;
    }
    let clip = g.view_proj * vec4(hit, 1.0);
    var out: FsOut;
    out.color = vec4(col, 1.0);
    out.depth = clip.z / clip.w;
    return out;
}
