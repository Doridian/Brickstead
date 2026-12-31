// Screen overlay drawn over the scene: the crosshair and the hotbar. A
// fullscreen triangle; pixels outside both are discarded. (Its parts: shaders.rs.)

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

    // The bricks themselves are drawn in 3D over the slots (bit 4).
    if (u32(g.hud.w) & 4u) != 0u {
        return out;
    }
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
        // A slope's studs are along its back (-Z, turned with the shape);
        // in front of them it slopes away, darker further down.
        var back = 0.0;
        if slot.w > 0.5 {
            switch select(0u, u32(g.hud.w) & 3u, selected) {
                case 0u: { back = c.y; }
                case 1u: { back = c.x; }
                case 2u: { back = size.y - c.y; }
                default: { back = size.x - c.x; }
            }
        }
        if back > STUD_PX {
            col = base * (0.95 - 0.35 * (back - STUD_PX) / STUD_PX);
        } else if r < 0.3 {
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

// Text: chat lines stacked over the hotbar, white on a dark band, each
// font pixel FONT_PX screen pixels.
const FONT_PX = 2.0;
const CELL = vec2(6.0, 10.0);
const TEXT_LEFT = 10.0;

// Whether pixel (x, y) of glyph `glyph` is lit.
fn lit(glyph: u32, x: i32, y: i32) -> bool {
    if x < 0 || x >= 5 || y < 0 || y >= 8 {
        return false;
    }
    let w = glyph * 2u + u32(y) / 4u;
    let bits = g.font[w / 4u][w % 4u];
    return ((bits >> ((u32(y) % 4u) * 5u + u32(x))) & 1u) != 0u;
}

// Text row `row` at pixel `p`, for a line whose first cell's top left
// corner is at `origin`: a glyph pixel, its shadow, a dark band behind the
// line (with half a cell of margin), or nothing.
fn line_at(p: vec2<f32>, row: u32, origin: vec2<f32>) -> vec4<f32> {
    let info = g.text_lines[row];
    let cell = CELL * FONT_PX;
    let cols = (p.x - origin.x) / cell.x;
    let ys = (p.y - origin.y) / cell.y;
    if info.x <= 0.0 || cols < -0.5 || cols >= info.y + 0.5 || ys < 0.0 || ys >= 1.0 {
        return vec4(0.0);
    }
    let band = vec4(0.0, 0.0, 0.0, 0.55 * info.x);
    if cols < 0.0 || cols >= info.y {
        return band;
    }
    let col = u32(cols);
    let i = row * 96u + col;
    let glyph = (g.text[i / 16u][(i / 4u) % 4u] >> ((i % 4u) * 8u)) & 0xffu;
    // The pixel within the cell; the glyph sits one font pixel down.
    let fx = i32((p.x - origin.x - f32(col) * cell.x) / FONT_PX);
    let fy = i32((p.y - origin.y) / FONT_PX) - 1;
    if lit(glyph, fx, fy) {
        return vec4(1.0, 1.0, 1.0, info.x);
    }
    // A shadow down and to the right of each lit pixel.
    if lit(glyph, fx - 1, fy - 1) {
        return vec4(0.0, 0.0, 0.0, 0.9 * info.x);
    }
    return band;
}

// The chat, stacked over the hotbar, then the rows placed anywhere.
fn text(p: vec2<f32>) -> vec4<f32> {
    let cell = CELL * FONT_PX;
    let bottom = g.screen.y - (MARGIN + SLOT + 16.0);
    let rows = (bottom - p.y) / cell.y;
    if rows >= 0.0 && rows < 12.0 {
        let row = u32(rows);
        let c = line_at(p, row, vec2(TEXT_LEFT, bottom - f32(row + 1u) * cell.y));
        if c.a > 0.0 {
            return c;
        }
    }
    // Name tags and debug lines, placed by the renderer.
    for (var row = 12u; row < TEXT_ROWS; row++) {
        if g.text_lines[row].x <= 0.0 {
            continue;
        }
        let c = line_at(p, row, g.text_lines[row].zw);
        if c.a > 0.0 {
            return c;
        }
    }
    return vec4(0.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let words = text(frag.xy);
    if words.a > 0.0 {
        return words;
    }
    let hud = hotbar(frag.xy);
    let cross = select(crosshair(frag.xy), vec4(0.0), g.screen.z > 0.5);
    let a = cross.a + hud.a * (1.0 - cross.a);
    if a < 0.002 {
        discard;
    }
    let rgb = (cross.rgb * cross.a + hud.rgb * hud.a * (1.0 - cross.a)) / a;
    return vec4(rgb, a);
}
