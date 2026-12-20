// Screen overlay drawn over the scene: the crosshair and the hotbar. A
// fullscreen triangle; pixels outside both are discarded. Prefixed with
// common.wgsl.

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Half-length and half-thickness of the crosshair arms, in pixels.
const ARM = 9.0;
const HALF_WIDTH = 1.0;
const OUTLINE = 1.0;

fn crosshair(p: vec2<f32>) -> vec4<f32> {
    let d = abs(p - g.screen.xy * 0.5);
    // Distance outside the plus shape (0 inside), per arm.
    let h = max(vec2(d.x - ARM, d.y - HALF_WIDTH), vec2(0.0));
    let v = max(vec2(d.x - HALF_WIDTH, d.y - ARM), vec2(0.0));
    let dist = min(length(h), length(v));
    // White core with a dark outline, so it shows on any background.
    let core = 1.0 - smoothstep(0.0, 0.75, dist);
    let alpha = 1.0 - smoothstep(OUTLINE - 0.25, OUTLINE + 0.5, dist);
    return vec4(vec3(core * 0.95), alpha * 0.85);
}

// Hotbar layout, in pixels.
const SLOT = 56.0;
const GAP = 6.0;
const MARGIN = 14.0;
const STUD_PX = 11.0;
const BORDER = 2.5;

// The hotbar at pixel `p`: each slot shows its shape's footprint from
// above in the current colour, the selected one outlined and turned.
fn hotbar(p: vec2<f32>) -> vec4<f32> {
    let n = g.hud.z;
    if n < 1.0 {
        return vec4(0.0);
    }
    let total = n * SLOT + (n - 1.0) * GAP;
    let q = p - vec2((g.screen.x - total) * 0.5, g.screen.y - MARGIN - SLOT);
    if q.x < 0.0 || q.y < 0.0 || q.x > total || q.y > SLOT {
        return vec4(0.0);
    }
    let i = floor(q.x / (SLOT + GAP));
    let lx = q.x - i * (SLOT + GAP);
    if lx > SLOT {
        return vec4(0.0);
    }
    let local = vec2(lx, q.y) - SLOT * 0.5;
    let selected = i == g.hud.x;

    let edge = SLOT * 0.5 - max(abs(local.x), abs(local.y));
    if selected && edge < BORDER {
        return vec4(vec3(0.95), 0.9);
    }
    var out = vec4(vec3(0.0), select(0.35, 0.5, selected));

    let slot = g.slots[u32(i)];
    var studs = slot.xy;
    if selected && (u32(g.hud.w) & 1u) == 1u {
        studs = studs.yx;
    }
    // Screen y runs down; studs along z are drawn up the slot.
    let size = studs * STUD_PX;
    let c = local + size * 0.5;
    if c.x >= 0.0 && c.y >= 0.0 && c.x < size.x && c.y < size.y {
        var base = colours[u32(g.hud.y)].rgb * select(0.6, 1.0, selected);
        // Plates are drawn a little darker, with a thin rim.
        if slot.z > 0.5 {
            base *= 0.85;
        }
        let cell = fract(c / STUD_PX) - 0.5;
        let r = length(cell);
        var col = base;
        if r < 0.3 {
            col = base * 1.15 + 0.04;
        } else if r < 0.36 {
            col = base * 0.7;
        }
        // Dark outline round the brick.
        let inside = min(min(c.x, c.y), min(size.x - c.x, size.y - c.y));
        if inside < 1.0 {
            col = base * 0.4;
        }
        out = vec4(col, 1.0);
    }
    return out;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let hud = hotbar(frag.xy);
    let cross = crosshair(frag.xy);
    let a = cross.a + hud.a * (1.0 - cross.a);
    if a < 0.002 {
        discard;
    }
    let rgb = (cross.rgb * cross.a + hud.rgb * hud.a * (1.0 - cross.a)) / a;
    return vec4(rgb, a);
}
