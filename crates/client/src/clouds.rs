//! Clouds: a layer of chunky white cells high over the world, drifting
//! with the wind. The client makes them up itself from the seed; they're
//! scenery, not bricks. One mesh covers a square around the camera, drawn
//! like far terrain (scaled cells) and rebuilt whenever the camera or the
//! wind carries it a whole cell.

use glam::DVec3;
use superbrick_common::worldgen::noise::fbm2;

use crate::mesh::{Quad, SectionMesh, pack_pos};

/// Height of the cloud layer's base, in units.
const BASE: f64 = 2400.0;
/// Units per mesh unit, mesh units per cloud cell and per cloud's
/// thickness: cells are 2 m square and 60 cm thick.
pub const SCALE: f32 = 20.0;
const CELL: i32 = 10;
const THICK: i32 = 3;
/// Cells across the layer (192 m).
const GRID: i32 = 96;
/// Wind speed along +X, in units per second.
const WIND: f64 = 40.0;
const SALT: u64 = 0xc10d_0000_0000_0003;
/// The clouds' colour index: just past the palette, where the renderer
/// puts a white the shaders light softly.
pub const COLOUR: u32 = superbrick_common::colour::COLOURS.len() as u32;

pub struct Clouds {
    seed: u64,
    /// The cell at the layer's corner, when the mesh was last built.
    corner: Option<(i64, i64)>,
}

impl Clouds {
    pub fn new(seed: u64) -> Self {
        Self { seed, corner: None }
    }

    /// Where the layer is drawn for a camera at `cam`, `secs` seconds into
    /// the game, and a new mesh if it needs one.
    pub fn update(&mut self, cam: DVec3, secs: f64) -> (DVec3, Option<SectionMesh>) {
        let cell = (CELL as f64) * SCALE as f64;
        let drift = secs * WIND;
        let i0 = ((cam.x - drift) / cell).floor() as i64 - GRID as i64 / 2;
        let j0 = (cam.z / cell).floor() as i64 - GRID as i64 / 2;
        let origin = DVec3::new(i0 as f64 * cell + drift, BASE, j0 as f64 * cell);
        if self.corner == Some((i0, j0)) {
            return (origin, None);
        }
        self.corner = Some((i0, j0));
        (origin, Some(self.mesh(i0, j0)))
    }

    /// Whether cloud cell (i, j) of the layer at corner (i0, j0) is cloudy:
    /// noise over a threshold that rises towards the layer's edge, so it
    /// thins out instead of stopping at a line.
    fn cloudy(&self, i0: i64, j0: i64, i: i32, j: i32) -> bool {
        let n = fbm2(
            self.seed ^ SALT,
            (i0 + i as i64) as f64,
            (j0 + j as i64) as f64,
            &[(14.0, 1.0), (5.0, 0.35)],
        );
        let half = GRID as f64 / 2.0;
        let d = ((i as f64 + 0.5 - half).hypot(j as f64 + 0.5 - half)) / half;
        let edge = ((d - 0.55) / 0.45).clamp(0.0, 1.0);
        n > 0.18 + edge
    }

    fn mesh(&self, i0: i64, j0: i64) -> SectionMesh {
        let g = GRID as usize;
        let mut cells = vec![false; g * g];
        for j in 0..GRID {
            for i in 0..GRID {
                cells[j as usize * g + i as usize] = self.cloudy(i0, j0, i, j);
            }
        }
        let at = |i: i32, j: i32| {
            (0..GRID).contains(&i) && (0..GRID).contains(&j) && cells[j as usize * g + i as usize]
        };
        let mut quads = Vec::new();
        // Face `face` with corner `p` and extents along its u and v axes.
        let mut quad = |p: [i32; 3], u: i32, v: i32, face: u32| {
            quads.push(Quad {
                pos: pack_pos(p),
                size: u as u32 | (v as u32) << 10 | face << 20,
                colour: COLOUR,
            });
        };
        for j in 0..GRID {
            let mut i = 0;
            while i < GRID {
                if !at(i, j) {
                    i += 1;
                    continue;
                }
                let start = i;
                while at(i, j) {
                    i += 1;
                }
                let (x0, x1, z0) = (start * CELL, i * CELL, j * CELL);
                let len = x1 - x0;
                // Top and bottom: u is z, v is x.
                quad([x0, THICK, z0], CELL, len, 2);
                quad([x0, 0, z0], CELL, len, 3);
                // The run's ends: u is y, v is z.
                quad([x1, 0, z0], THICK, CELL, 0);
                quad([x0, 0, z0], THICK, CELL, 1);
                // Sides along z where the next row is clear: u is x, v is y.
                for (dj, z, face) in [(1, z0 + CELL, 4), (-1, z0, 5)] {
                    let mut k = start;
                    while k < i {
                        if at(k, j + dj) {
                            k += 1;
                            continue;
                        }
                        let s = k;
                        while k < i && !at(k, j + dj) {
                            k += 1;
                        }
                        quad([s * CELL, 0, z], (k - s) * CELL, THICK, face);
                    }
                }
            }
        }
        SectionMesh {
            quads,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clouds_cover_part_of_the_sky_and_drift() {
        let mut c = Clouds::new(1);
        let cam = DVec3::new(100.0, 0.0, 100.0);
        let (o, mesh) = c.update(cam, 0.0);
        let mesh = mesh.expect("first frame builds the layer");
        assert!(mesh.quads.len() > 50, "only {} quads", mesh.quads.len());
        let covered = (0..GRID)
            .flat_map(|j| (0..GRID).map(move |i| (i, j)))
            .filter(|&(i, j)| c.cloudy(-48, -48, i, j))
            .count();
        let share = covered as f64 / (GRID * GRID) as f64;
        assert!((0.05..0.5).contains(&share), "{share}");
        // A moment later it has moved downwind without a rebuild.
        let (o2, again) = c.update(cam, 1.0);
        assert!(again.is_none());
        assert_eq!(o2.x - o.x, WIND);
        // Until it has drifted a whole cell.
        let (_, rebuilt) = c.update(cam, 10.0);
        assert!(rebuilt.is_some());
    }
}
