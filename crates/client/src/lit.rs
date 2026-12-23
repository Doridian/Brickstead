//! Which of a section's light the GPU needs for a mesh in it: that of the
//! cells the mesh is in and beside, and only the slabs (`gi.rs`) that have
//! anything in them. A section's surface is mostly a thin part of it, and
//! nothing in the depths sees the sky.

use glam::Vec3;
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};

use crate::light::{CELL, DIM};
use crate::mesh::{SectionMesh, Turner};

/// Light for a mesh: as much of its section's (see [`crate::light`]) as it
/// needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Light {
    /// Slab after slab of the part's box; none for what's as in full
    /// daylight. (A section's whole light is up to 800 KB, and in a browser
    /// hundreds of meshes can wait for there to be something to draw with.)
    pub texels: Vec<u8>,
    pub part: Part,
}

impl Light {
    /// What `mesh` needs of its section's light.
    pub fn on(mesh: &SectionMesh, light: &[u8]) -> Self {
        Self::taken(Part::of(mesh, light, None), light)
    }

    /// What `turner` does, in section `pos`.
    pub fn on_turner(turner: &Turner, pos: SectionPos, light: &[u8]) -> Self {
        let pivot = (turner.pivot - pos.origin().as_dvec3()).as_vec3();
        Self::taken(Part::of(&turner.mesh, light, Some(pivot)), light)
    }

    fn taken(part: Part, light: &[u8]) -> Self {
        let mut texels = Vec::new();
        if !light.is_empty() {
            let ([x, y, z], [width, height, deep]) = (part.from, part.size);
            texels.reserve_exact(4 * width * height * deep * part.slabs().count());
            for slab in part.slabs() {
                for (z, y) in (z..z + deep).flat_map(|z| (y..y + height).map(move |y| (z, y))) {
                    let row = slab * SLAB + 4 * (x + DIM * (y + DIM * z));
                    texels.extend_from_slice(&light[row..row + 4 * width]);
                }
            }
        }
        Self { texels, part }
    }

    /// Bytes it takes on the GPU.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bytes(&self) -> usize {
        self.texels.len()
    }
}

/// A box of its cells, from the one before the section's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub from: [usize; 3],
    pub size: [usize; 3],
    /// Whether it has daylight (slabs 1 and 2), and any glow (3 and 4).
    pub day: bool,
    pub glow: bool,
}

impl Part {
    /// What `mesh` needs of `light`. If it turns, `pivot` is about where.
    fn of(mesh: &SectionMesh, light: &[u8], pivot: Option<Vec3>) -> Self {
        let Some(first) = light.get(..SLAB) else {
            return Self::default();
        };
        let (mut lo, mut hi) = bounds(mesh);
        if let Some(pivot) = pivot {
            let reach = (pivot - lo).abs().max((hi - pivot).abs()).length();
            (lo, hi) = (pivot - reach, pivot + reach);
        }
        // It's looked up half a cell out from a face, between the middles of
        // the two cells about there.
        let cell = |v: f32| (v / CELL as f32).clamp(-1.0, DIM as f32);
        let (lo, hi) = (lo.to_array().map(cell), hi.to_array().map(cell));
        let from = lo.map(|v| (v.floor().max(0.0) as usize).min(DIM - 1));
        let last = hi.map(|v| (v.ceil() as i32 + 1).clamp(0, DIM as i32 - 1) as usize);
        let slabs = light.len() / SLAB;
        let any = |ch: usize| first.as_chunks::<4>().0.iter().any(|t| t[ch] > 0);
        Self {
            from,
            size: std::array::from_fn(|a| last[a].max(from[a]) + 1 - from[a]),
            // (Light from the sky next door comes off bricks here too.)
            day: slabs > 2 && (any(0) || has_day(light)),
            glow: slabs > 4,
        }
    }

    /// Which slabs of the light it takes, in order.
    pub fn slabs(&self) -> impl Iterator<Item = usize> {
        let day = self.day.then_some([1, 2]);
        let glow = self.glow.then_some([3, 4]);
        let rest = day.into_iter().chain(glow).flatten();
        std::iter::once(0).chain(rest)
    }

    /// As `origin_of` in parts/light.wgsl has it. (A whole number that an f32
    /// holds.)
    pub fn packed(&self) -> f32 {
        let [x, y, z] = self.from.map(|v| v as u32);
        let kind = self.day as u32 | (self.glow as u32) << 1;
        (x | y << 6 | z << 12 | kind << 18) as f32
    }
}

/// Bytes a slab of a section's light has.
const SLAB: usize = DIM * DIM * DIM * 4;

/// Whether slabs 1 and 2 have any light in them: off bricks, or of the sky.
fn has_day(light: &[u8]) -> bool {
    let texels = |slab: usize| light[slab * SLAB..][..SLAB].as_chunks::<4>().0.iter();
    texels(1)
        .zip(texels(2))
        .any(|(b, s)| b[..3] != [0; 3] || s[3] > 0)
}

/// The box round all of a mesh, in the section's units.
fn bounds(mesh: &SectionMesh) -> (Vec3, Vec3) {
    let at = |p: u32| Vec3::from([p, p >> 10, p >> 20].map(|v| (v & 1023) as f32));
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let mut take = |a: Vec3, b: Vec3| (lo, hi) = (lo.min(a), hi.max(b));
    for q in &mesh.quads {
        let min = at(q.pos);
        let axis = (q.size >> 20 & 7) as usize / 2;
        let mut max = min;
        // (Water running down: a stud of it, and its heights there instead.)
        let [u, v] = if q.size & 0x800_0000 != 0 {
            [10; 2]
        } else {
            [q.size & 1023, q.size >> 10 & 1023]
        };
        max[(axis + 1) % 3] += u as f32;
        max[(axis + 2) % 3] += v as f32;
        take(min, max);
    }
    for s in &mesh.studs {
        let p = at(s.pos);
        take(p - STUD, p + STUD);
    }
    for p in mesh.free.iter().flat_map(|q| q.corners) {
        take(at(p), at(p));
    }
    for v in &mesh.cables {
        take(v.pos.into(), v.pos.into());
    }
    // What's fluid rises and falls, and washes over what's beside it.
    if mesh.clear_quads > mesh.glass_quads {
        lo.y = lo.y.min(0.0);
        hi.y = hi.y.max(SECTION_SIZE as f32);
    }
    (lo, hi)
}

/// As far as a stud reaches from the middle of its base.
const STUD: f32 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Quad;

    /// Light with a glow's slabs, all of it dark.
    static DARK: [u8; 5 * SLAB] = [0; 5 * SLAB];

    /// A face turned up, 40 units each way, with its corner at `x`, `y`, `z`.
    fn floor(x: u32, y: u32, z: u32) -> SectionMesh {
        SectionMesh {
            quads: vec![Quad {
                pos: x | y << 10 | z << 20,
                size: 40 | 40 << 10 | 2 << 20,
                colour: 1,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_mesh_takes_the_light_of_the_cells_it_is_in_and_beside() {
        let part = Part::of(&floor(100, 60, 0), &DARK, None);
        assert_eq!(part.from, [5, 3, 0]);
        // Up to that whose middle is past half a cell out from it.
        assert_eq!(part.size, [4, 2, 4]);
        // At the section's very end there's the border, and no more.
        let part = Part::of(&floor(600, 640, 600), &DARK, None);
        assert_eq!(part.from.map(|v| v < DIM), [true; 3]);
        assert!((0..3).all(|a| part.from[a] + part.size[a] <= DIM));
        assert_eq!(Part::of(&floor(0, 0, 0), &[], None), Part::default());
    }

    #[test]
    fn a_mesh_keeps_no_more_light_than_it_takes() {
        // (Each texel says which it is.)
        let light: Vec<u8> = (0..5 * SLAB / 4)
            .flat_map(|i| (i as u32 | 1 << 31).to_le_bytes())
            .collect();
        let kept = Light::on(&floor(100, 60, 0), &light);
        let Part { from, size, .. } = kept.part;
        let texels = kept.texels.as_chunks::<4>().0;
        assert_eq!(texels.len(), 5 * size.iter().product::<usize>());
        let mut next = texels.iter();
        for slab in 0..5 {
            for z in from[2]..from[2] + size[2] {
                for y in from[1]..from[1] + size[1] {
                    for x in from[0]..from[0] + size[0] {
                        let at = slab * SLAB + 4 * (x + DIM * (y + DIM * z));
                        assert_eq!(next.next().unwrap()[..], light[at..at + 4]);
                    }
                }
            }
        }
        assert_eq!(Light::on(&floor(0, 0, 0), &[]), Light::default());
    }

    #[test]
    fn where_no_sky_is_seen_only_the_glow_is_kept() {
        let (mesh, mut light) = (floor(0, 0, 0), DARK.to_vec());
        let part = Part::of(&mesh, &light, None);
        assert_eq!(part.slabs().collect::<Vec<_>>(), [0, 3, 4]);
        light[2 * SLAB + 3] = 9;
        let part = Part::of(&mesh, &light, None);
        assert_eq!(part.slabs().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn what_turns_has_light_all_the_way_round() {
        let part = Part::of(&floor(100, 100, 100), &DARK, Some(Vec3::splat(100.0)));
        // (40 units off along two axes is under three cells.)
        assert!((0..3).all(|a| part.from[a] <= 2 && part.from[a] + part.size[a] >= 9));
    }
}
