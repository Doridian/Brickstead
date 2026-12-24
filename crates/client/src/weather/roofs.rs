//! How high the roofs are round the camera, for rain and snow to stop at,
//! and how much of what's overhead is one.

use std::time::Duration;

use glam::{DVec3, IVec3};
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};
use superbrick_common::quick::{Map, Set};
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;
use superbrick_worldgen::realms;

/// Roof cells along each side of the heightmap, and units across one.
pub const ROOF_CELLS: usize = 160;
pub const ROOF_CELL: i64 = 20;

/// Longest a frame spends finding the roofs of sections.
const ROOFS_BUDGET: Duration = Duration::from_millis(1);

/// How far round (roof cells) a roof matters to how rain is heard.
const ROOFED: i64 = 4;

/// Cells across a section.
const SECTION_CELLS: usize = (SECTION_SIZE as i64 / ROOF_CELL) as usize;

/// What a section was when its roof heights were found: address,
/// version and brick count (as `power::Seen`).
type Seen = (usize, u64, usize);

/// The highest top of anything in each roof cell column of `section`,
/// in units up from its origin, or -1.
fn section_tops(reg: &ShapeRegistry, section: &Section) -> Box<[i16]> {
    let n = SECTION_CELLS;
    let mut tops = vec![-1i16; n * n].into_boxed_slice();
    let c = ROOF_CELL as i32;
    for (_, b) in section.iter() {
        // (Grass and flowers keep nothing off.)
        let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
            continue;
        };
        let size = shape.placed_bounds(b.orient).max;
        let lo: IVec3 = b.pos.get();
        let hi = lo + size;
        let top = hi.y.min(SECTION_SIZE) as i16;
        let (x0, x1) = ((lo.x.max(0)) / c, ((hi.x - 1).min(n as i32 * c - 1)) / c);
        let (z0, z1) = ((lo.z.max(0)) / c, ((hi.z - 1).min(n as i32 * c - 1)) / c);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let t = &mut tops[z as usize * n + x as usize];
                *t = (*t).max(top);
            }
        }
    }
    tops
}

#[derive(Default)]
pub struct Roofs {
    /// Each section's highest solid tops per roof cell column (units up
    /// from its origin; -1 for none), and what it was then.
    tops: Map<SectionPos, (Seen, Box<[i16]>)>,
    /// Whether any of them changed since `now`.
    new: bool,
    /// The cell the heightmap was centred on.
    at: Option<(i64, i64)>,
    /// The heightmap as last worked out (`View::roofs`).
    now: Option<(DVec3, Vec<f32>)>,
    /// Seconds until the next look.
    next_in: f64,
    /// How much of what's overhead is roof, 0 to 1.
    pub over: f32,
}

impl Roofs {
    /// How high what stands at (x, z) reaches, if that's near the camera.
    pub fn top(&self, x: f64, z: f64) -> Option<f64> {
        let (from, tops) = self.now.as_ref()?;
        let cell = |v: f64| {
            let c = (v / ROOF_CELL as f64).floor();
            (0.0..ROOF_CELLS as f64).contains(&c).then_some(c as usize)
        };
        let top = tops[cell(z - from.z)? * ROOF_CELLS + cell(x - from.x)?];
        (top > f32::MIN).then_some(top as f64)
    }

    /// The roof heights around the camera, when they need rebuilding:
    /// when the camera has moved a few cells, or a while has passed (for
    /// building and newly loaded sections).
    pub fn update(
        &mut self,
        dt: f64,
        cam: DVec3,
        reg: &ShapeRegistry,
        world: &World,
    ) -> Option<(DVec3, Vec<f32>)> {
        let cell = (
            (cam.x / ROOF_CELL as f64).floor() as i64,
            (cam.z / ROOF_CELL as f64).floor() as i64,
        );
        self.next_in -= dt;
        let moved = (self.at).is_none_or(|(x, z)| (x - cell.0).abs().max((z - cell.1).abs()) > 8);
        if !moved && self.next_in > 0.0 {
            return None;
        }
        self.next_in = 0.5;
        // (It stays where it is till the camera's a few cells off.)
        let middle = *match moved {
            true => self.at.insert(cell),
            false => self.at.get_or_insert(cell),
        };
        let n = ROOF_CELLS as i64;
        let (x0, z0) = (middle.0 - n / 2, middle.1 - n / 2);
        let from = DVec3::new((x0 * ROOF_CELL) as f64, 0.0, (z0 * ROOF_CELL) as f64);
        if !self.look_at_tops(cam, (x0, z0), reg, world) {
            // The rest next frame.
            self.next_in = 0.0;
            self.at = None;
            return None;
        }
        let known = (self.now.take()).filter(|t| t.0 == from && !self.new);
        let new = known.is_none();
        self.new = false;
        let (_, tops) = known.unwrap_or_else(|| (from, self.tops_from((x0, z0))));
        // Over the few metres round the camera.
        let (mut over, mut all) = (0.0, 0.0);
        for dz in -ROOFED..=ROOFED {
            for dx in -ROOFED..=ROOFED {
                let (x, z) = (cell.0 - x0 + dx, cell.1 - z0 + dz);
                all += 1.0;
                over += (tops[(z * n + x) as usize] as f64 > cam.y) as i32 as f32;
            }
        }
        self.over = over / all;
        let told = new.then(|| (from, tops.clone()));
        self.now = Some((from, tops));
        told
    }

    /// Find the tops of the sections in the grid from cell (x0, z0) on that
    /// are new or changed, and forget those out of it. False if there were
    /// too many for a frame.
    fn look_at_tops(
        &mut self,
        cam: DVec3,
        (x0, z0): (i64, i64),
        reg: &ShapeRegistry,
        world: &World,
    ) -> bool {
        let last = ROOF_CELLS as i64 - 1;
        let size = SECTION_SIZE as i64;
        let sc = SECTION_CELLS as i64;
        let across = x0.div_euclid(sc)..=(x0 + last).div_euclid(sc);
        let along = z0.div_euclid(sc)..=(z0 + last).div_euclid(sc);
        let deep = realms::depth(cam.y).1 > 0.5;
        let mut keep = Set::default();
        let start = web_time::Instant::now();
        let mut any = false;
        for (pos, section) in world.sections() {
            let p = pos.0;
            if !across.contains(&(p.x as i64)) || !along.contains(&(p.z as i64)) {
                continue;
            }
            // (Under a roof as high as the depths', it's what's over the
            // camera's head that matters.)
            if deep && (p.y as i64 * size) as f64 > cam.y + 400.0 {
                continue;
            }
            keep.insert(pos);
            let seen = (
                section as *const Section as usize,
                section.version(),
                section.len(),
            );
            if self.tops.get(&pos).is_some_and(|(s, _)| *s == seen) {
                continue;
            }
            // Many are new after moving fast. (One at least is done each time,
            // however busy the computer is.)
            if any && start.elapsed() > ROOFS_BUDGET {
                return false;
            }
            self.tops.insert(pos, (seen, section_tops(reg, section)));
            self.new = true;
            any = true;
        }
        let had = self.tops.len();
        self.tops.retain(|p, _| keep.contains(p));
        self.new |= self.tops.len() != had;
        true
    }

    /// The highest top over each cell of the grid from (x0, z0) on.
    fn tops_from(&self, (x0, z0): (i64, i64)) -> Vec<f32> {
        let n = ROOF_CELLS as i64;
        let sc = SECTION_CELLS as i64;
        let mut out = vec![f32::MIN; ROOF_CELLS * ROOF_CELLS];
        for (pos, (_, tops)) in &self.tops {
            let p = pos.0;
            let base = p.y as i64 * SECTION_SIZE as i64;
            // Where its first cell is in the grid, and which of its cells are.
            let (x, z) = (p.x as i64 * sc - x0, p.z as i64 * sc - z0);
            let within = |at: i64| (-at).clamp(0, sc)..(n - at).clamp(0, sc);
            let (xs, zs) = (within(x), within(z));
            if xs.is_empty() {
                continue;
            }
            for cz in zs {
                let row = &tops[(cz * sc + xs.start) as usize..(cz * sc + xs.end) as usize];
                let to = &mut out[((z + cz) * n + x + xs.start) as usize..][..row.len()];
                for (o, &top) in to.iter_mut().zip(row) {
                    if top >= 0 {
                        *o = o.max((base + top as i64) as f32);
                    }
                }
            }
        }
        out
    }
}
