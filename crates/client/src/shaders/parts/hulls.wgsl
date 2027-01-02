// The room inside boats, where the sea isn't (hulls.rs).

// Where in `wave_cells` they begin: after the 12 maps of what moving lights
// see. How many there are; then three texels for each: its first column's
// corner (camera-relative) and where its columns are, how it's turned,
// and how many columns it has along x and z. After those of the most
// there may be, the columns: from which plate it's dry, and up to which times
// 4096.
const HULLS_AT = SIGHTS_AT + 12 * 65 * 65;
const HULLS = 8;

// Whether `rel` is in the dry of a boat. (0.01 ms of the water's 0.34, with a
// harbour in view at 720p on an RX 7900.)
fn in_hull(rel: vec3<f32>) -> bool {
    let count = i32(wave_cells[HULLS_AT].x);
    for (var i = 0; i < count; i++) {
        let head = HULLS_AT + 1 + 3 * i;
        let at = wave_cells[head];
        let p = unrotate(wave_cells[head + 1], rel - at.xyz) / vec3(10.0, 4.0, 10.0);
        let size = wave_cells[head + 2].xy;
        if any(p < vec3(0.0)) || p.x >= size.x || p.z >= size.y {
            continue;
        }
        let k = i32(at.w) * 4 + i32(p.z) * i32(size.x) + i32(p.x);
        let c = wave_cells[HULLS_AT + 1 + 3 * HULLS + (k >> 2u)][k & 3];
        let top = floor(c / 4096.0);
        if p.y >= c - 4096.0 * top && p.y < top {
            return true;
        }
    }
    return false;
}
