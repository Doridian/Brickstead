//! Section meshing: brick boxes to culled, merged face quads (§5).
//!
//! Every box face lies on an axis-aligned plane. A face is hidden where a
//! box on the other side has its opposite face on the same plane; since
//! bricks never overlap, that is the only way anything can touch it. So
//! the mesher groups faces by plane and side, subtracts the opposite
//! faces, and merges what is left into rectangles.
//!
//! Each plane is rasterised on a compressed grid made of the rectangle
//! edges that occur in it, so the cost depends on the number of faces,
//! not on their size in units.
//!
//! Merging stays within one brick face for now, and each quad records
//! which of its edges are real brick edges, so the shader can draw seams.
//! Merging across bricks with seam lists (§5, step 3) comes later.
//!
//! Shapes that aren't boxes (slopes) list their own faces, which are
//! drawn as they are, never culled; their solid boxes still hide what's
//! against them and carry their studs.
//!
//! Studs are listed separately for an instanced pass. Until the connection
//! graph exists, a stud counts as engaged (hidden) when the face under it
//! is covered, which falls out of the same rasterisation.

use std::collections::HashMap;

use glam::{DVec3, I64Vec3, IVec3};
use superbrick_common::colour::{Finish, finish, is_clear, is_crystal, is_fluid, is_glass};

use superbrick_common::lattice::{SectionPos, UNITS_PER_STUD, UnitBox};
use superbrick_common::orientation::{Dir, Orientation};
use superbrick_common::shape::{BrickShape, Colour, ConnectorKind, PartLook, ShapeRegistry, Sway};
use superbrick_common::world::World;
use superbrick_worldgen::swell;

/// A section's renderable geometry. The last `clear_quads` quads and
/// `clear_studs` studs are see-through and drawn blended after everything
/// else: water, then the last `glass_quads` and `glass_studs`, glass.
#[derive(Default)]
pub struct SectionMesh {
    pub quads: Vec<Quad>,
    pub studs: Vec<Stud>,
    /// Faces of shapes that aren't boxes, always opaque.
    pub free: Vec<FreeQuad>,
    /// How many of the last of `free` are glass or crystal.
    pub glass_free: u32,
    /// How many of those before that are plants on the ground, only drawn
    /// near by.
    pub grass_free: u32,
    /// Triangles of the cables kept here (§5.4): the solid ones, then the
    /// last `glass_cables` of them, fibres' clear glass.
    pub cables: Vec<crate::cables::CableVertex>,
    pub glass_cables: u32,
    /// The section's light (see [`crate::light`]): `DIM`³ RGBA texels, or
    /// none (unlit, as in full daylight).
    pub light: Vec<u8>,
    /// How much of that its faces are in.
    pub lit: crate::lit::Part,
    pub clear_quads: u32,
    pub clear_studs: u32,
    pub glass_quads: u32,
    pub glass_studs: u32,
    /// Whether there's lava among the water, for the hot air over it.
    pub lava: bool,
    /// Which of the opaque quads face each way (see [`by_face`]), if they're
    /// in order of that.
    pub faces: Option<Faces>,
}

/// Where the quads facing each way start, in the order of [`FACE_ORDER`],
/// and where the last end.
pub type Faces = [u32; 7];

/// The faces of a box that can be seen at once are next to each other here,
/// mostly. (Up is last: water's surface follows, in the distance.)
pub const FACE_ORDER: [u8; 6] = [3, 1, 5, 0, 4, 2];

/// Put quads in order of the way they face, for the renderer to leave out
/// those that face away from the camera.
pub fn by_face(quads: &mut [Quad]) -> Faces {
    let place = |q: &Quad| {
        let face = (q.size >> 20 & 7) as u8;
        FACE_ORDER.iter().position(|f| *f == face).unwrap()
    };
    quads.sort_by_key(place);
    std::array::from_fn(|i| quads.partition_point(|q| place(q) < i) as u32)
}

impl SectionMesh {
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
            && self.studs.is_empty()
            && self.free.is_empty()
            && self.cables.is_empty()
    }
}

/// A visible stud, as read by `studs.wgsl`.
///
/// - `pos`: section-local centre of the stud's base, 3 × 10 bits.
/// - `face_colour`: direction it points (face index, 3 bits) and colour
///   index (shifted left by 3).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Stud {
    pub pos: u32,
    pub face_colour: u32,
}

/// One visible rectangle of a brick face, as read by `terrain.wgsl`.
///
/// - `pos`: section-local minimum corner, 3 × 10 bits (x, y, z).
/// - `size`: extent along the face's u and v axes (10 bits each), face
///   index (3 bits) and edge flags (4 bits: u-min, u-max, v-min, v-max).
/// - `colour`: colour index (16 bits). Above it, for a brick's own bottom
///   face (whichever way the brick is turned): a flag (bit 16), then where
///   its stud grid starts, as the quad's offset from the brick's corner
///   modulo a stud along u and v (4 bits each), and how deep its hollow
///   is in units (7 bits), for drawing the hollow underside. On other faces
///   of bricks, bits 17 and 18: which axis the material's grain runs along
///   (0 y, 1 x, 2 z).
///
/// Faces are numbered +X, -X, +Y, -Y, +Z, -Z. For a face on axis `a`, u is
/// axis `(a + 1) % 3` and v is axis `(a + 2) % 3`, so u × v points along +a.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Quad {
    pub pos: u32,
    pub size: u32,
    pub colour: u32,
}

/// A face of any orientation, as read by `free.wgsl`: four section-local
/// corners (3 × 10 bits each, counter-clockwise from outside; the last two
/// the same for a triangle), and the colour index with edge flags above it
/// (bit 16 + i for the edge from corner i to the next), then the axis its
/// grain runs along (bits 20 and 21, as in [`Quad`]), how far the wind and
/// passers-by move each corner (2 bits each from bit 22, 0 for not at all),
/// and whether it's a plant's: bit 30 for one growing on the ground, which
/// far off isn't drawn, and bit 31 for any.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FreeQuad {
    pub corners: [u32; 4],
    pub colour_edges: u32,
}

/// How far down (units) from one of the columns at a corner to another
/// water still runs as a smooth sheet. Past that it falls free.
const SLOPE: i64 = 160;
/// How far (units) over a column's water that beside it may end and still run
/// on into it, over the edge of its bed.
const LEAP: i64 = 60;
/// How far it goes down there for it to be white.
const FALLS: i64 = 16;
/// How far up and down (units) the water meeting at a corner is looked at.
const SLOPE_SEEN: i64 = 3 * SLOPE;
const SECTION_TOP: i32 = superbrick_common::lattice::SECTION_SIZE;

impl Quad {
    /// A stud of water's top with its corner at `p`, each of its corners
    /// (in the shader's order) as far over `p` as `corners` has it: eight bits
    /// each, in the bits other quads have their sides and `top_bits` in.
    /// Bit 27 of `size` says so, and those over it which of them are where
    /// it falls.
    fn slope(p: [i32; 3], corners: [(i32, bool); 4], river: bool) -> Self {
        let r = corners.map(|(r, _)| (r + 128).clamp(0, 255) as u32);
        let falls: u32 = (0..4).map(|k| (corners[k].1 as u32) << k).sum();
        Quad {
            pos: pack_pos(p),
            size: r[0] | r[1] << 8 | (r[2] & 15) << 16 | 2 << 20 | 1 << 27 | falls << 28,
            colour: superbrick_common::colour::WATER.0 as u32
                | (r[2] >> 4) << 16
                | r[3] << 20
                | (river as u32) << 31,
        }
    }
}

#[cfg(test)]
impl Quad {
    pub fn face(&self) -> u8 {
        (self.size >> 20 & 7) as u8
    }

    /// The colour index, without the underside bits above it.
    pub fn colour_index(&self) -> u16 {
        self.colour as u16
    }

    /// Area in square units.
    pub fn area(&self) -> i64 {
        (self.size & 0x3ff) as i64 * (self.size >> 10 & 0x3ff) as i64
    }
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    u0: i32,
    v0: i32,
    u1: i32,
    v1: i32,
}

struct Emitter {
    rect: Rect,
    colour: u16,
    /// This is the brick's own bottom face, and its box's height (units)
    /// above it.
    under: Option<i32>,
    /// Which axis its grain runs along, as in [`Quad`].
    grain: u8,
    /// A fluid's: what its quad's upper bits say, besides a top's
    /// (`water_faces`). Only faces with the same merge.
    fluid: u16,
}

/// Faces on one side of one plane: those to draw, the opposite faces
/// that hide them, studs standing on them as (u, v, colour), and faces
/// that only carry studs (of shapes drawn by their own faces).
#[derive(Default)]
struct Side {
    emit: Vec<Emitter>,
    hide: Vec<Rect>,
    studs: Vec<(i32, i32, u16)>,
    carry: Vec<Rect>,
    /// How many of `emit`, its last, nothing hides.
    over: usize,
}

/// The colour each of a brick's solid boxes is drawn in, or None for one
/// not drawn (a logic part's shutter moved away): a brick of colour
/// `colour`, with setting `state`.
fn box_colours(sh: &BrickShape, colour: Colour, state: u32) -> Vec<Option<Colour>> {
    let Some(p) = &sh.paint else {
        return vec![Some(colour); sh.solid.len()];
    };
    let look = if colour == superbrick_common::colour::LOOKED {
        PartLook(state)
    } else {
        PartLook::default()
    };
    (0..sh.solid.len())
        .map(|i| match p.gauge.iter().position(|&g| g == i) {
            // A battery's gauge, lit as far as it's full.
            Some(k) => Some(
                if superbrick_common::colour::gauge_level(colour).is_some_and(|l| (k as u8) < l) {
                    superbrick_common::colour::GAUGE_ON
                } else {
                    p.boxes[i]
                },
            ),
            None => p.colour_of(i, look),
        })
        .collect()
}

/// Which axis (as in [`Quad`]) the grain of a brick of colour `colour`
/// runs along: up a trunk, and along a plank.
fn grain_axis(sh: &BrickShape, colour: Colour, orient: Orientation) -> u8 {
    let along = match finish(colour) {
        Finish::Bark | Finish::Birch => Dir::PosY,
        Finish::Wood => {
            let size = sh.bounds.size();
            if size.y > size.x.max(size.z) || colour == superbrick_common::colour::PALM_BARK {
                Dir::PosY
            } else if size.x > size.z {
                Dir::PosX
            } else {
                Dir::PosZ
            }
        }
        _ => return 0,
    };
    match orient.apply_dir(along) {
        Dir::PosY | Dir::NegY => 0,
        Dir::PosX | Dir::NegX => 1,
        Dir::PosZ | Dir::NegZ => 2,
    }
}

/// Face index of a direction (the numbering used by [`Quad`]).
fn face_of(d: Dir) -> u8 {
    match d {
        Dir::PosX => 0,
        Dir::NegX => 1,
        Dir::PosY => 2,
        Dir::NegY => 3,
        Dir::PosZ => 4,
        Dir::NegZ => 5,
    }
}

/// The six faces of a box as (face index, plane coordinate, rectangle).
fn faces(b: UnitBox) -> impl Iterator<Item = (u8, i32, Rect)> {
    (0..3).flat_map(move |a| {
        let (u, v) = ((a + 1) % 3, (a + 2) % 3);
        let rect = Rect {
            u0: b.min[u],
            v0: b.min[v],
            u1: b.max[u],
            v1: b.max[v],
        };
        let a8 = a as u8;
        [(a8 * 2, b.max[a], rect), (a8 * 2 + 1, b.min[a], rect)]
    })
}

/// Mesh the bricks owned by section `pos`. Bricks in neighbouring sections
/// only hide faces, so neighbours must be present in `world` for faces on
/// the border to be culled.
pub fn mesh_section(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> SectionMesh {
    mesh_section_with(reg, world, pos, false)
}

/// As [`mesh_section`], leaving out turning parts drawn turning (§5.5)
/// if `still_only`: those are drawn on their own (see [`turning`]).
pub fn mesh_section_with(
    reg: &ShapeRegistry,
    world: &World,
    pos: SectionPos,
    still_only: bool,
) -> SectionMesh {
    let Some(section) = world.section(pos) else {
        return SectionMesh::default();
    };
    let shape = |id| {
        reg.get(id)
            .expect("world holds a shape the registry does not know")
    };

    // Opaque faces, then water, then glass and crystal.
    let mut layers: [HashMap<(u8, i32), Side>; 3] = Default::default();
    let layer = |c| {
        if is_glass(c) || is_crystal(c) {
            2
        } else {
            is_clear(c) as usize
        }
    };
    let mut free = Vec::new();
    let mut extent: Option<UnitBox> = None;
    for (_, brick) in section.iter() {
        let origin = brick.pos.get();
        let sh = shape(brick.kind.shape);
        if still_only && sh.kinetic.is_some_and(|k| k.spins) {
            continue;
        }
        let paint = sh.paint.as_ref();
        let base = paint.map_or(brick.kind.colour, |p| p.base());
        let b = sh.placed_bounds(brick.orient).translate(origin);
        extent = Some(extent.map_or(b, |e| UnitBox::new(e.min.min(b.min), e.max.max(b.max))));
        let offset = sh.placement_offset(brick.orient) + origin;
        let drawn_as_boxes = sh.faces.is_empty();
        // The brick's own bottom, wherever it's turned to face: the side of
        // its bounds its -Y points to. (Water shows no underside.)
        let bottom = face_of(brick.orient.apply_dir(Dir::NegY));
        let bounds = sh.placed_bounds(brick.orient).translate(origin);
        let axis = (bottom / 2) as usize;
        let bottom_plane = if bottom.is_multiple_of(2) {
            bounds.max[axis]
        } else {
            bounds.min[axis]
        };
        let hollow = !is_fluid(brick.kind.colour);
        // A key sensor's cap shows its key: its top is drawn in strips
        // round the glyph, apart from the rest of the box.
        let label = paint.and_then(|p| p.label);
        let up = face_of(brick.orient.apply_dir(Dir::PosY));
        if let Some(l) = label
            && let Some(&local) = sh.solid.get(l)
            && drawn_as_boxes
        {
            let cap = paint.map_or(base, |p| p.boxes[l]);
            let planes = &mut layers[layer(cap)];
            let key = superbrick_common::power::Key::of_state(brick.state);
            let placed = sh.placement_offset(brick.orient) + origin;
            for (strip, legend) in label_strips(local, key) {
                let b = brick.orient.apply_box(strip).translate(placed);
                let colour = if legend {
                    superbrick_common::colour::BLACK
                } else {
                    cap
                };
                for (face, plane, rect) in faces(b).filter(|f| f.0 == up) {
                    planes.entry((face, plane)).or_default().emit.push(Emitter {
                        rect,
                        colour: colour.0,
                        under: None,
                        grain: 0,
                        fluid: 0,
                    });
                }
            }
        }
        let colours = box_colours(sh, brick.kind.colour, brick.state);
        let grain = grain_axis(sh, base, brick.orient);
        for (i, b) in sh.placed_solid(brick.orient).enumerate() {
            let Some(colour) = colours[i] else { continue };
            // A glass case and what's inside it each go with their kind.
            let planes = &mut layers[layer(if drawn_as_boxes { colour } else { base })];
            for (face, plane, rect) in faces(b.translate(origin)) {
                if label == Some(i) && face == up {
                    continue;
                }
                let side = planes.entry((face, plane)).or_default();
                if drawn_as_boxes {
                    side.emit.push(Emitter {
                        rect,
                        colour: colour.0,
                        under: (hollow && face == bottom && plane == bottom_plane)
                            .then(|| b.max[axis] - b.min[axis]),
                        grain,
                        fluid: 0,
                    });
                } else {
                    side.carry.push(rect);
                }
            }
        }
        for (i, f) in sh.faces.iter().enumerate() {
            let corners = f.corners.map(|c| {
                let p = brick.orient.apply(c) + offset;
                pack_pos(p.to_array())
            });
            let own = sh.face_own.get(i).copied().flatten();
            let colour = match (paint, sh.face_paint.get(i)) {
                (Some(p), Some(&k)) => p.boxes[k as usize],
                _ => own.unwrap_or(base),
            };
            let mut plant = 0;
            if let Some(sway) = sh.sway {
                plant = 1 << 31 | ((sway == Sway::Up) as u32) << 30;
                for (k, &c) in f.corners.iter().enumerate() {
                    plant |= (sway.share(c, sh.bounds.size()) as u32) << (22 + 2 * k);
                }
            }
            free.push(FreeQuad {
                corners,
                colour_edges: colour.0 as u32
                    | (f.edges as u32) << 16
                    | (grain as u32) << 20
                    | plant,
            });
        }
        // Water is drawn as a liquid surface, without studs.
        let studded = !is_fluid(brick.kind.colour);
        for c in sh
            .connectors
            .iter()
            .filter(|c| studded && c.kind == ConnectorKind::Stud)
        {
            let p = brick.orient.apply(c.pos) + offset;
            let face = face_of(brick.orient.apply_dir(c.dir));
            let a = (face / 2) as usize;
            let colour = paint.map_or(brick.kind.colour, |p| p.studs);
            let side = layers[layer(colour)].entry((face, p[a])).or_default();
            side.studs.push((p[(a + 1) % 3], p[(a + 2) % 3], colour.0));
        }
    }
    let mut slopes = Vec::new();
    if !section.water().is_empty() {
        slopes = water_faces(reg, world, pos, &mut layers[1]);
        let all = UnitBox::new(
            IVec3::ZERO,
            IVec3::splat(superbrick_common::lattice::SECTION_SIZE),
        );
        extent = Some(extent.map_or(all, |e| {
            UnitBox::new(e.min.min(all.min), e.max.max(all.max))
        }));
    }
    use superbrick_worldgen::SEA_LEVEL;
    let wash = washed(reg, world, pos);
    if !wash.is_empty() {
        let plane = (SEA_LEVEL - pos.origin().y) as i32;
        let side = layers[1].entry((2, plane)).or_default();
        side.over = wash.len();
        side.emit.extend(wash.into_iter().map(|rect| Emitter {
            rect,
            colour: superbrick_common::colour::WATER.0,
            under: None,
            grain: 0,
            fluid: 0,
        }));
    }
    let (cables, glass_cables) = crate::cables::mesh(reg, world, pos);
    let Some(extent) = extent else {
        return SectionMesh {
            cables,
            glass_cables,
            ..Default::default()
        };
    };

    // Everything touching our bricks, own bricks included. Opaque bricks
    // hide any face against them; see-through ones only see-through faces.
    let origin = pos.origin();
    let query = UnitBox::new(extent.min - 1, extent.max + 1).to_world(origin);
    world.query(reg, query, |_, brick| {
        let at = (brick.pos - origin).as_ivec3();
        let sh = shape(brick.kind.shape);
        let colours = box_colours(sh, brick.kind.colour, brick.state);
        // Where it doesn't cover what it's against, that still shows.
        let gaps = (Dir::ALL.iter())
            .filter(|&&d| sh.gaps >> d as u8 & 1 != 0)
            .fold(0u8, |g, &d| g | 1 << face_of(brick.orient.apply_dir(d)));
        for (b, colour) in sh.placed_solid(brick.orient).zip(colours) {
            // Opaque boxes hide any face against them, see-through ones
            // only see-through faces; one not drawn, none.
            let Some(colour) = colour else { continue };
            let hides = if is_clear(colour) || is_crystal(colour) {
                1..
            } else {
                0..
            };
            for (face, plane, rect) in faces(b.translate(at)) {
                if gaps >> face & 1 != 0 {
                    continue;
                }
                for planes in &mut layers[hides.clone()] {
                    if let Some(side) = planes.get_mut(&(face ^ 1, plane)) {
                        side.hide.push(rect);
                    }
                }
            }
        }
        // Water fills a cell only where nothing is, so it stops at the
        // whole bounds of a shape that isn't a box (a weed, a coral); its
        // surface there would show as a box of air around the piece. Seen
        // from the water, the bounds hide it, as if the water reached in.
        if !sh.faces.is_empty() {
            let b = sh.placed_bounds(brick.orient).translate(at);
            for (face, plane, rect) in faces(b) {
                if let Some(side) = layers[1].get_mut(&(face ^ 1, plane)) {
                    side.hide.push(rect);
                }
            }
        }
    });

    let mut out = SectionMesh::default();
    let mut clear = SectionMesh::default();
    let mut glass = SectionMesh::default();
    let mut scratch = Scratch::default();
    let mut shares = Shares::default();
    for (n, (planes, out)) in layers
        .iter()
        .zip([&mut out, &mut clear, &mut glass])
        .enumerate()
    {
        for (&(face, plane), side) in planes {
            if n == 1 && face == 2 {
                let y = origin.y + plane as i64;
                let mut share =
                    |c: [(i32, i32); 4]| top_bits(&mut shares, reg, world, origin, y, c);
                // Whether the water drops away past a top's edge: a wall of
                // it goes down from there (`Drops`).
                let drops = |bit: u8, edge: i32, lo: i32, hi: i32| {
                    let wall = match bit {
                        1 => 5,
                        2 => 4,
                        4 => 1,
                        _ => 0,
                    };
                    let Some(side) = planes.get(&(wall, edge)) else {
                        return false;
                    };
                    let mid2 = lo + hi;
                    // Walls facing z run along x (u) and up (v); facing x,
                    // up (u) and along z (v).
                    let at = |r: &Rect| {
                        if wall >= 4 {
                            2 * r.u0 <= mid2 && mid2 <= 2 * r.u1 && r.v0 < plane && plane <= r.v1
                        } else {
                            r.u0 < plane && plane <= r.u1 && 2 * r.v0 <= mid2 && mid2 <= 2 * r.v1
                        }
                    };
                    // Not where something stands against it (ice on the
                    // sea: the water under it is lower, but doesn't drop).
                    side.emit
                        .iter()
                        .any(|e| is_fluid(Colour(e.colour)) && at(&e.rect))
                        && !side.hide.iter().any(at)
                };
                mesh_side(
                    face,
                    plane,
                    side,
                    &mut scratch,
                    out,
                    Some(&mut share),
                    Some(&drops),
                );
            } else {
                mesh_side(face, plane, side, &mut scratch, out, None, None);
            }
        }
    }
    clear.quads.append(&mut slopes);
    // Glass and crystal ones last.
    let see_through = |q: &FreeQuad| {
        let c = Colour(q.colour_edges as u16);
        is_glass(c) || is_crystal(c)
    };
    let on_ground = |q: &FreeQuad| q.colour_edges >> 30 & 1 != 0;
    free.sort_by_key(|q| (see_through(q), on_ground(q)));
    out.glass_free = free.iter().rev().take_while(|q| see_through(q)).count() as u32;
    let firm = free.iter().take_while(|q| !see_through(q) && !on_ground(q));
    out.grass_free = (free.len() - firm.count()) as u32 - out.glass_free;
    out.free = free;
    out.cables = cables;
    out.glass_cables = glass_cables;
    out.glass_quads = glass.quads.len() as u32;
    out.glass_studs = glass.studs.len() as u32;
    out.clear_quads = (clear.quads.len() + glass.quads.len()) as u32;
    out.clear_studs = (clear.studs.len() + glass.studs.len()) as u32;
    let lava = superbrick_common::colour::LAVA.0;
    out.lava = clear.quads.iter().any(|q| q.colour as u16 == lava);
    out.faces = Some(by_face(&mut out.quads));
    out.quads.append(&mut clear.quads);
    out.quads.append(&mut glass.quads);
    out.studs.append(&mut clear.studs);
    out.studs.append(&mut glass.studs);
    out
}

/// The faces of section `pos`'s water that don't meet more water, as
/// emitters on `planes`: a column's top unless water goes on above it, its
/// bottom, and its sides where the column beside it isn't wet. Levels in
/// steps of `1 / Q` unit are drawn to the nearest unit.
///
/// Where water steps down from column to column (a fall, a stream down a
/// slope) it's drawn as one smooth sheet: the columns meeting at a corner
/// share its height, and there's no wall between them. Such tops are given
/// back as quads of their own (`slope`).
fn water_faces(
    reg: &ShapeRegistry,
    world: &World,
    pos: SectionPos,
    planes: &mut HashMap<(u8, i32), Side>,
) -> Vec<Quad> {
    use superbrick_common::water::{CELL, COLS, Fluid, HEIGHT, Q};
    use superbrick_worldgen::SEA_LEVEL;
    let mut slopes = Vec::new();
    let Some(section) = world.section(pos) else {
        return slopes;
    };
    let water = section.water();
    let n = COLS as i64;
    let stud = UNITS_PER_STUD;
    let (sx, sz) = (pos.0.x as i64 * n, pos.0.z as i64 * n);
    let base = pos.origin().y * Q;
    let top = HEIGHT as i64;
    // Runs of `fluid` in column (x, z) (section-local, may be outside the
    // section) between `lo` and `hi`, local steps, natural or not.
    let runs = |fluid: Fluid, x: i64, z: i64, lo: i64, hi: i64| -> Vec<(i64, i64)> {
        let spans: Vec<(i64, i64)> =
            if (0..n).contains(&x) && (0..n).contains(&z) && lo >= 0 && hi <= top {
                water
                    .column(x as usize, z as usize)
                    .iter()
                    .filter(|s| s.fluid == fluid)
                    .map(|s| (s.lo as i64, s.hi as i64))
                    .collect()
            } else {
                world
                    .fluid_spans(sx + x, sz + z, base + lo, base + hi)
                    .into_iter()
                    .filter(|s| s.3 == fluid)
                    .map(|s| (s.0 - base, s.1 - base))
                    .collect()
            };
        let mut out: Vec<(i64, i64)> = Vec::new();
        for (a, b) in spans {
            let (a, b) = (a.max(lo), b.min(hi));
            if b <= a {
                continue;
            }
            match out.last_mut() {
                // (Rising, a stream's cells are half full: one column.)
                Some(l) if l.1 >= a || (fluid.rises() && a - l.1 < CELL) => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    };
    // Aether that rises free fades out towards its top: how high that is
    // over the section's bottom (units), and a bit to say so.
    let fade = |x: i64, z: i64, hi: i64| -> u16 {
        let reach = superbrick_common::water::RISE * Q;
        let top = match runs(Fluid::Aether, x, z, hi - 1, hi + reach).first() {
            Some(&(a, b)) if a < hi => b,
            _ => hi,
        };
        let y = (base + top).div_euclid(Q);
        let (wx, wz) = ((sx + x) * stud as i64, (sz + z) * stud as i64);
        let over = superbrick_common::lattice::WorldBox {
            min: I64Vec3::new(wx, y, wz),
            max: I64Vec3::new(wx + stud as i64, y + 4, wz + stud as i64),
        };
        let mut held = false;
        world.query(reg, over, |_, _| held = true);
        if held {
            0
        } else {
            1 << 15 | (top.div_euclid(Q)).clamp(0, 2047) as u16
        }
    };
    // Aether's surface, hanging under it, moves in waves: how far each of
    // its corners (between four columns, at height `y`) may, in sevenths.
    // Not where it's only a film, nor where it rises free.
    type Runs = Vec<(i64, i64, bool)>;
    let mut seen: HashMap<(i64, i64), Runs> = HashMap::new();
    let mut share = |x: i64, z: i64, y: i64| -> u16 {
        const NEAR: i64 = 44 * Q;
        const DEEP: i64 = 36 * Q;
        let mut least = 7;
        for (x, z) in [(x - 1, z - 1), (x, z - 1), (x - 1, z), (x, z)] {
            let all = seen.entry((x, z)).or_insert_with(|| {
                runs(Fluid::Aether, x, z, -2 * NEAR, top + 2 * NEAR)
                    .into_iter()
                    .map(|(lo, hi)| (lo, hi, fade(x, z, hi) != 0))
                    .collect()
            });
            for &(lo, hi, free) in all.iter().filter(|r| (r.0 - y).abs() <= NEAR) {
                let deep = if free { 0 } else { (hi - lo) * 7 / DEEP };
                least = least.min(deep);
            }
        }
        least.max(0) as u16
    };
    let unit = |v: i64| ((v + Q / 2).div_euclid(Q)) as i32;
    // Whether a brick lies on the water's top at `y` in column (x, z).
    let covered = |x: i64, z: i64, y: i64| {
        let (wx, wz) = ((sx + x) * stud as i64, (sz + z) * stud as i64);
        let y = pos.origin().y + y;
        let over = superbrick_common::lattice::WorldBox {
            min: I64Vec3::new(wx, y, wz),
            max: I64Vec3::new(wx + stud as i64, y + 1, wz + stud as i64),
        };
        let mut found = false;
        world.query(reg, over, |_, b| {
            found |= reg.get(b.kind.shape).is_some_and(|s| !s.is_soft());
        });
        found
    };
    // The height (section units) of the corner between four columns that
    // the water with its top at `y` in one of them shares with what it
    // meets in the others; `None` if they don't go together: each column
    // keeps its own there. And whether it falls there.
    let sea = SEA_LEVEL - pos.origin().y;
    let mut near: HashMap<(i64, i64, i64), Vec<(i64, i64)>> = HashMap::new();
    let mut corner = |gx: i64, gz: i64, y: i64| -> Option<(i64, bool)> {
        let mut all: Vec<(usize, i64, i64)> = Vec::new();
        for (k, (x, z)) in [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)]
            .into_iter()
            .enumerate()
        {
            let there = near.entry((x, z, y)).or_insert_with(|| {
                runs(
                    Fluid::Water,
                    x,
                    z,
                    (y - SLOPE_SEEN) * Q,
                    (y + SLOPE_SEEN) * Q,
                )
                .into_iter()
                .map(|(a, b)| (unit(a) as i64, unit(b) as i64))
                .collect()
            });
            all.extend(there.iter().map(|&(a, b)| (k, a, b)));
        }
        // What touches the one at `y`, and what touches that.
        let mut one: Vec<(usize, i64, i64)> = Vec::new();
        let start = all.iter().position(|r| r.2 == y)?;
        one.push(all.swap_remove(start));
        let mut i = 0;
        while i < one.len() {
            let r = one[i];
            let mut j = 0;
            while j < all.len() {
                if all[j].1 <= r.2 + LEAP && all[j].2 + LEAP >= r.1 && all[j].0 != r.0 {
                    one.push(all.swap_remove(j));
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        let (lo, hi) = (
            one.iter().map(|r| r.2).min()?,
            one.iter().map(|r| r.2).max()?,
        );
        let twice = (0..4).any(|k| one.iter().filter(|r| r.0 == k).count() > 1);
        // (One going on past what's looked at would look different from the
        // columns beside it, and they all have to agree.)
        let on = |r: &(usize, i64, i64)| r.1 <= y - SLOPE_SEEN || r.2 >= y + SLOPE_SEEN;
        if hi - lo > SLOPE || twice || one.iter().any(on) {
            return None;
        }
        // The sea stays as it is, and what runs into it comes down to it.
        if one.iter().any(|r| r.2 == sea) {
            return Some((sea, hi - lo > FALLS));
        }
        let n = one.len() as i64;
        let at = |k: usize| [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)][k];
        if hi > lo && one.iter().any(|r| covered(at(r.0).0, at(r.0).1, r.2)) {
            return None;
        }
        // (Clear of what it runs over.)
        let bed = one.iter().map(|r| r.1).max()?;
        let mean = (one.iter().map(|r| r.2).sum::<i64>() + n / 2).div_euclid(n);
        Some((mean.max((bed + 3).min(hi)), hi - lo > FALLS))
    };
    let mut push = |face: u8, plane: i32, rect: Rect, fluid: Fluid, bits: u16| {
        planes.entry((face, plane)).or_default().emit.push(Emitter {
            rect,
            colour: fluid.colour().0,
            under: None,
            grain: 0,
            fluid: bits,
        });
    };
    let columns = water.columns().flat_map(|(x, z, spans)| {
        Fluid::ALL
            .into_iter()
            .filter(|f| spans.iter().any(|s| s.fluid == *f))
            .map(move |f| (x, z, f))
    });
    for (cx, cz, fluid) in columns {
        let (x, z) = (cx as i64, cz as i64);
        let (x0, z0) = (cx as i32 * stud, cz as i32 * stud);
        let flat = Rect {
            u0: z0,
            v0: x0,
            u1: z0 + stud,
            v1: x0 + stud,
        };
        for (lo, hi) in runs(fluid, x, z, 0, top) {
            let (ul, uh) = (unit(lo), unit(hi));
            if uh <= ul {
                continue;
            }
            let bits = if fluid == Fluid::Aether {
                fade(x, z, hi)
            } else {
                0
            };
            // Whether it goes on past the section's top, or bottom.
            let on = |lo: i64, hi: i64| !runs(fluid, x, z, lo, hi).is_empty();
            let slack = if fluid.rises() { CELL } else { 1 };
            let open_top = hi <= top - slack || !on(top, top + slack);
            // Its top's corners, where it's not flat (in `Quad::slope`'s
            // order: u is z, v is x).
            let mut slope = None;
            if open_top && fluid == Fluid::Water && uh as i64 != sea {
                let own = uh as i64;
                let c = [(x, z), (x, z + 1), (x + 1, z + 1), (x + 1, z)]
                    .map(|(gx, gz)| corner(gx, gz, own));
                if c.iter().any(|h| h.is_some_and(|h| h.0 != own)) {
                    slope = Some(c);
                }
            }
            if let Some(c) = slope {
                let at = pos.origin() + I64Vec3::new(x0 as i64, uh as i64, z0 as i64);
                let (wx, wz) = (at.x as f64 + 5.0, at.z as f64 + 5.0);
                let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
                let river = seed != u64::MAX
                    && superbrick_worldgen::rivers::at(seed, wx, wz)
                        .is_some_and(|r| r.stands_at(at.y));
                slopes.push(Quad::slope(
                    [x0, uh, z0],
                    c.map(|h| h.map_or((0, true), |(h, falls)| ((h - uh as i64) as i32, falls))),
                    river,
                ));
            } else if open_top {
                push(2, uh, flat, fluid, bits);
            }
            let surface = lo >= slack || !on(-slack, 0);
            let waves = fluid == Fluid::Aether;
            if surface {
                // (Its corners' shares, in the order the shader draws them:
                // u is z, v is x.)
                let bits = if waves {
                    share(x, z, lo)
                        | share(x, z + 1, lo) << 3
                        | share(x + 1, z + 1, lo) << 6
                        | share(x + 1, z, lo) << 9
                } else {
                    bits
                };
                push(3, ul, flat, fluid, bits);
            }
            for (face, dx, dz) in [(0u8, 1i64, 0i64), (1, -1, 0), (4, 0, 1), (5, 0, -1)] {
                let beside = runs(fluid, x + dx, z + dz, lo, hi);
                // The parts of lo..hi not wet beside.
                let mut at = lo;
                let mut open = Vec::new();
                for (a, b) in beside.into_iter().chain([(hi, hi)]) {
                    if a > at {
                        open.push((at, a));
                    }
                    at = at.max(b);
                }
                for (a, b) in open {
                    let (ua, mut ub) = (unit(a), unit(b));
                    if b == hi
                        && let Some(c) = slope
                    {
                        // (Its corners along this side.)
                        let ends = match face {
                            0 => [c[3], c[2]],
                            1 => [c[0], c[1]],
                            4 => [c[1], c[2]],
                            _ => [c[0], c[3]],
                        };
                        if let [Some((c0, _)), Some((c1, _))] = ends {
                            // One sheet with the water beside it.
                            let (from, to) = (lo - LEAP * Q, hi + LEAP * Q);
                            if a > lo || !runs(fluid, x + dx, z + dz, from, to).is_empty() {
                                continue;
                            }
                            ub = (c0.max(c1) as i32).min(SECTION_TOP);
                        }
                    }
                    if ub <= ua {
                        continue;
                    }
                    let (plane, rect) = match face {
                        0 | 1 => (
                            x0 + if face == 0 { stud } else { 0 },
                            Rect {
                                u0: ua,
                                v0: z0,
                                u1: ub,
                                v1: z0 + stud,
                            },
                        ),
                        _ => (
                            z0 + if face == 4 { stud } else { 0 },
                            Rect {
                                u0: x0,
                                v0: ua,
                                u1: x0 + stud,
                                v1: ub,
                            },
                        ),
                    };
                    // Where a wall of it ends at its surface, or at that of
                    // what's beside it, it follows it: the shares of its
                    // lower corners, then its upper ones.
                    let mut bits = bits;
                    if waves && bits == 0 {
                        let ends = match face {
                            0 => [(x + 1, z), (x + 1, z + 1)],
                            1 => [(x, z), (x, z + 1)],
                            4 => [(x, z + 1), (x + 1, z + 1)],
                            _ => [(x, z), (x + 1, z)],
                        };
                        for (k, (cx, cz)) in ends.into_iter().enumerate() {
                            if a == lo && surface {
                                bits |= share(cx, cz, a) << (3 * k);
                            }
                            if b < hi {
                                bits |= share(cx, cz, b) << (6 + 3 * k);
                            }
                        }
                    }
                    push(face, plane, rect, fluid, bits);
                }
            }
        }
    }
    slopes
}

/// The top of a key sensor's cap `cap` (in its shape's own frame) cut in
/// one-unit strips along x, each a thin box at the cap's top and whether
/// it's of the key's glyph: one font pixel a unit, centred, the glyph's
/// top towards +z and its left towards +x (read facing +z).
fn label_strips(cap: UnitBox, key: superbrick_common::power::Key) -> Vec<(UnitBox, bool)> {
    let glyph = key_glyph(key);
    let w = glyph.width as i32;
    let (x0, x1, z0, z1) = (cap.min.x, cap.max.x, cap.min.z, cap.max.z);
    let y = cap.max.y;
    // The glyph's top right corner (its column 0, row 0), facing +z.
    let right = x0 + (x1 - x0 + w) / 2;
    let top = z0 + (z1 - z0 + 7) / 2;
    let mut out = Vec::new();
    for z in z0..z1 {
        let row = top - 1 - z;
        let mut x = x0;
        let run = |a: i32, b: i32, lit: bool, out: &mut Vec<_>| {
            if b > a {
                out.push((
                    UnitBox::new(IVec3::new(a, y - 1, z), IVec3::new(b, y, z + 1)),
                    lit,
                ));
            }
        };
        if (0..7).contains(&row) {
            for col in (0..w).rev() {
                let at = right - 1 - col;
                if glyph.lit(col as u32, row as usize) {
                    run(x, at, false, &mut out);
                    run(at, at + 1, true, &mut out);
                    x = at + 1;
                }
            }
        }
        run(x, x1, false, &mut out);
    }
    out
}

/// A key's glyph: 7 rows, `width` pixels across, each row's leftmost
/// pixel its top bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub rows: [u16; 7],
    pub width: u32,
}

impl Glyph {
    /// Whether pixel `x` (from the left) of row `y` (from the top) is lit.
    pub fn lit(&self, x: u32, y: usize) -> bool {
        x < self.width && self.rows[y] >> (self.width - 1 - x) & 1 != 0
    }
}

/// A key's glyph, 5 × 7: a letter or digit from the font, a sign for
/// the rest; or two of them side by side for a gamepad's (L or R and
/// which way, D and an arrow for the pad, LB, RT and the like; a dot and
/// the letter for its face buttons).
pub fn key_glyph(key: superbrick_common::power::Key) -> Glyph {
    use superbrick_common::power::Key;
    let rows = |r: [&str; 7]| r.map(|s| s.bytes().fold(0u8, |a, c| a << 1 | (c == b'#') as u8));
    let ch = |c: char| -> [u8; 7] {
        std::array::from_fn(|y| (0..5).fold(0u8, |a, x| a << 1 | crate::font::lit(c, x, y) as u8))
    };
    let up = rows([
        "..#..", ".###.", "#.#.#", "..#..", "..#..", "..#..", "..#..",
    ]);
    let down = rows([
        "..#..", "..#..", "..#..", "..#..", "#.#.#", ".###.", "..#..",
    ]);
    let left = rows([
        ".....", "..#..", ".#...", "#####", ".#...", "..#..", ".....",
    ]);
    let right = rows([
        ".....", "..#..", "...#.", "#####", "...#.", "..#..", ".....",
    ]);
    let across = rows([
        ".....", ".....", ".#.#.", "#####", ".#.#.", ".....", ".....",
    ]);
    let upright = rows([
        "..#..", ".###.", "..#..", "..#..", "..#..", ".###.", "..#..",
    ]);
    let one = |g: [u8; 7]| Glyph {
        rows: g.map(u16::from),
        width: 5,
    };
    let two = |a: [u8; 7], b: [u8; 7]| Glyph {
        rows: std::array::from_fn(|y| (a[y] as u16) << 6 | b[y] as u16),
        width: 11,
    };
    let dot = rows([
        ".....", ".....", ".###.", "#####", "#####", ".###.", ".....",
    ]);
    match key {
        Key::SPACE => one(rows([
            ".....", ".....", ".....", ".....", "#...#", "#...#", "#####",
        ])),
        Key::SHIFT => one(rows([
            "..#..", ".#.#.", "#...#", ".#.#.", ".#.#.", ".#.#.", ".###.",
        ])),
        Key::CTRL => one(rows([
            ".....", "..#..", ".#.#.", "#...#", ".....", ".....", ".....",
        ])),
        Key::UP => one(up),
        Key::DOWN => one(down),
        Key::LEFT => one(left),
        Key::RIGHT => one(right),
        Key::PAD_A => two(dot, ch('A')),
        Key::PAD_B => two(dot, ch('B')),
        Key::PAD_X => two(dot, ch('X')),
        Key::PAD_Y => two(dot, ch('Y')),
        Key::PAD_LB => two(ch('L'), ch('B')),
        Key::PAD_RB => two(ch('R'), ch('B')),
        Key::PAD_BACK => two(ch('B'), ch('K')),
        Key::PAD_START => two(ch('S'), ch('T')),
        Key::PAD_L3 => two(ch('L'), ch('3')),
        Key::PAD_R3 => two(ch('R'), ch('3')),
        Key::PAD_UP => two(ch('D'), up),
        Key::PAD_DOWN => two(ch('D'), down),
        Key::PAD_LEFT => two(ch('D'), left),
        Key::PAD_RIGHT => two(ch('D'), right),
        Key::LEFT_X => two(ch('L'), across),
        Key::LEFT_Y => two(ch('L'), upright),
        Key::RIGHT_X => two(ch('R'), across),
        Key::RIGHT_Y => two(ch('R'), upright),
        Key::LEFT_RIGHT => two(ch('L'), right),
        Key::LEFT_LEFT => two(ch('L'), left),
        Key::LEFT_UP => two(ch('L'), up),
        Key::LEFT_DOWN => two(ch('L'), down),
        Key::RIGHT_RIGHT => two(ch('R'), right),
        Key::RIGHT_LEFT => two(ch('R'), left),
        Key::RIGHT_UP => two(ch('R'), up),
        Key::RIGHT_DOWN => two(ch('R'), down),
        Key::LEFT_TRIGGER => two(ch('L'), ch('T')),
        Key::RIGHT_TRIGGER => two(ch('R'), ch('T')),
        k => one(ch(k.name().chars().next().unwrap_or(' '))),
    }
}

pub(crate) fn pack_pos(p: [i32; 3]) -> u32 {
    debug_assert!(p.iter().all(|&c| (0..1024).contains(&c)), "{p:?}");
    p[0] as u32 | (p[1] as u32) << 10 | (p[2] as u32) << 20
}

#[derive(Default)]
struct Scratch {
    us: Vec<i32>,
    vs: Vec<i32>,
    cells: Vec<u32>,
    /// Per cell, the open sides of water's (`open_sides`).
    open: Vec<u8>,
}

const EMPTY: u32 = u32::MAX;
/// A cell of a face that carries studs but isn't drawn.
const CARRIER: u32 = u32::MAX - 1;

/// How much of the swell (`swell.rs`) the water's surface has, cached for
/// one section's meshing: by grid corner (world grid index and height),
/// and by cell.
#[derive(Default)]
struct Shares {
    corners: HashMap<(i64, i64), f64>,
    cells: HashMap<(i64, i64), f64>,
}

impl Shares {
    /// The share at world (x, z) of the sea, in
    /// sixteenths (0 to 15).
    fn at(&mut self, reg: &ShapeRegistry, world: &World, x: i64, z: i64) -> u8 {
        let cells = &mut self.cells;
        let corners = &mut self.corners;
        let mut cell = |cx: i64, cz: i64| {
            *cells
                .entry((cx, cz))
                .or_insert_with(|| cell_share(reg, world, cx, cz))
        };
        let share = swell::share_at(
            |gx, gz| {
                *corners
                    .entry((gx, gz))
                    .or_insert_with(|| swell::corner(&mut cell, gx, gz))
            },
            x as f64,
            z as f64,
        );
        (share * 15.0).round() as u8
    }
}

/// Gives a water top quad's upper bits from its corners (`top_bits`).
type TopBits<'a> = dyn FnMut([(i32, i32); 4]) -> u32 + 'a;

/// Whether water drops away past an edge of its top (edge bit as a
/// quad's: 1 at u's start, 2 its end, 4 v's start, 8 its end), at
/// coordinate `edge` across it, between `lo` and `hi` along it.
type Drops<'a> = dyn Fn(u8, i32, i32, i32) -> bool + 'a;

/// The world's seed, for the rivers' currents (`rivers.rs`); `u64::MAX`
/// until a world is open.
pub static RIVER_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// What a quad of water's top surface at height `y`, with corners `c`
/// (section-local u = z, v = x, in the shader's order), carries in its
/// colour's upper 16 bits. At sea level, how much of the swell each corner
/// has, in eighths (3 bits each). Elsewhere, on a river, bit 15: the
/// shader reads its current from `water::Currents`.
fn top_bits(
    shares: &mut Shares,
    reg: &ShapeRegistry,
    world: &World,
    origin: I64Vec3,
    y: i64,
    c: [(i32, i32); 4],
) -> u32 {
    use superbrick_worldgen::{SEA_LEVEL, rivers};
    if y == SEA_LEVEL {
        return c
            .iter()
            .enumerate()
            .map(|(k, &(u, v))| {
                let s = shares.at(reg, world, origin.x + v as i64, origin.z + u as i64);
                // (Rounded down: never over the land beside it.)
                (s as u32 * 7 / 15) << (3 * k)
            })
            .sum();
    }
    let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
    if seed == u64::MAX {
        return 0;
    }
    // On the river if its middle or a corner is (a quad may straddle the
    // edge of a fall).
    let (u, v) = ((c[0].0 + c[2].0) / 2, (c[0].1 + c[2].1) / 2);
    let river = std::iter::once((u, v)).chain(c).any(|(u, v)| {
        rivers::at(
            seed,
            (origin.x + v as i64) as f64,
            (origin.z + u as i64) as f64,
        )
        .is_some_and(|r| r.stands_at(y))
    });
    if river { 1 << 15 } else { 0 }
}

/// A swell cell's share (cell `(cx, cz)` of the sea): by how deep the water
/// under each of its stud columns is, or how high what isn't water stands
/// out of it.
pub(crate) fn cell_share(reg: &ShapeRegistry, world: &World, cx: i64, cz: i64) -> f64 {
    use superbrick_common::water::Q;
    use superbrick_worldgen::SEA_LEVEL as Y;
    let n = swell::CELL / UNITS_PER_STUD as i64;
    let full = swell::FULL_DEPTH as i64;
    let (x0, z0) = (cx * n, cz * n);
    // (Looked up only by a shore.)
    let mut land = None;
    let columns = (0..n * n).map(|i| {
        let (x, z) = (x0 + i % n, z0 + i / n);
        let spans = world.water_spans(x, z, (Y - full) * Q, Y * Q + Q);
        // Wet just under the surface (to the nearest unit), and how deep.
        if spans.last().is_some_and(|s| (s.1 - Y * Q).abs() <= Q / 2) {
            let deep = spans.iter().map(|s| s.1.min(Y * Q) - s.0).sum::<i64>();
            return swell::Column::Wet(deep as f64 / Q as f64);
        }
        let land = land.get_or_insert_with(|| swell::standing(reg, world, x0..x0 + n, z0..z0 + n));
        land.get(&(x, z))
            .map_or(swell::Column::Open, |&h| swell::Column::Dry(h as f64))
    });
    swell::cell_share(columns, || {
        let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
        if seed == u64::MAX {
            return swell::Shore::default();
        }
        shore_of(seed, cx, cz)
    })
}

/// The shore round the middle of swell cell `(cx, cz)`.
fn shore_of(seed: u64, cx: i64, cz: i64) -> swell::Shore {
    let mid = |c: i64| (c * swell::CELL + swell::CELL / 2) as f64;
    swell::shore(seed, mid(cx), mid(cz))
}

/// The land by the sea in section `pos` its waves can run up onto, a stud
/// column each. The sea's surface goes on there, level with the rest and so
/// inside the ground, and comes out over it as a wave does: the water's edge
/// is wherever that is.
fn washed(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Vec<Rect> {
    use superbrick_common::lattice::{SECTION_SIZE, WorldBox};
    use superbrick_worldgen::SEA_LEVEL;
    let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
    let (at, side) = (pos.origin(), SECTION_SIZE as i64);
    if seed == u64::MAX
        || !(at.y..at.y + side).contains(&SEA_LEVEL)
        || !swell::by_sea(seed, at.x, at.z, side)
    {
        return Vec::new();
    }
    let stud = UNITS_PER_STUD as i64;
    let n = side / stud;
    // What's solid in each column, as far down as the surface could go.
    const DOWN: i64 = 200;
    let region = WorldBox {
        min: I64Vec3::new(at.x, SEA_LEVEL - DOWN, at.z),
        max: I64Vec3::new(at.x + side, SEA_LEVEL + swell::BANK, at.z + side),
    };
    let mut columns: Vec<Vec<(i64, i64)>> = vec![Vec::new(); (n * n) as usize];
    world.query(reg, region, |_, b| {
        // (Not where it's ice, which the sea lies still by.)
        let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
            return;
        };
        if is_clear(b.kind.colour) {
            return;
        }
        let w = shape.placed_bounds(b.orient).to_world(b.pos);
        let studs = |lo: i64, hi: i64, o: i64| {
            (lo - o).div_euclid(stud).max(0)..=(hi - 1 - o).div_euclid(stud).min(n - 1)
        };
        for z in studs(w.min.z, w.max.z, at.z) {
            for x in studs(w.min.x, w.max.x, at.x) {
                columns[(z * n + x) as usize].push((w.min.y, w.max.y));
            }
        }
    });
    let per = swell::CELL / stud;
    let mut highest: HashMap<(i64, i64), f64> = HashMap::new();
    let mut out = Vec::new();
    for (i, bricks) in columns.iter_mut().enumerate() {
        let (x, z) = (i as i64 % n, i as i64 / n);
        bricks.sort_unstable();
        // Solid from there up to its top, with nothing over that (a room
        // behind a wall stays dry).
        let mut top = SEA_LEVEL - DOWN;
        if bricks.iter().any(|&(lo, hi)| {
            let gap = lo > top;
            top = top.max(hi);
            gap
        }) || top < SEA_LEVEL
        {
            continue;
        }
        let most = *highest.entry((x / per, z / per)).or_insert_with(|| {
            let c = |v: i64, o: i64| o.div_euclid(swell::CELL) + v / per;
            let shore = shore_of(seed, c(x, at.x), c(z, at.z));
            if shore.deep > 0.0 {
                swell::highest_by(shore) + 6.0
            } else {
                0.0
            }
        });
        if ((top - SEA_LEVEL) as f64) < most {
            let (u, v) = ((z * stud) as i32, (x * stud) as i32);
            out.push(Rect {
                u0: u,
                v0: v,
                u1: u + stud as i32,
                v1: v + stud as i32,
            });
        }
    }
    out
}

/// Mesh one side of one plane. `swell`, for water's top surface, gives
/// what a quad with corners at (section-local u, v) carries in its upper
/// 16 bits (`top_bits`): the surface is cut along the swell's grid.
fn mesh_side(
    face: u8,
    plane: i32,
    side: &Side,
    s: &mut Scratch,
    out: &mut SectionMesh,
    mut swell: Option<&mut TopBits>,
    drops: Option<&Drops>,
) {
    s.us.clear();
    s.vs.clear();
    for r in side
        .emit
        .iter()
        .map(|e| &e.rect)
        .chain(&side.hide)
        .chain(&side.carry)
    {
        s.us.extend([r.u0, r.u1]);
        s.vs.extend([r.v0, r.v1]);
    }
    let cell = swell::CELL as i32;
    // Aether's surface, under it, is cut along it too.
    let aether = superbrick_common::colour::AETHER.0;
    let gridded = swell.is_some() || (face == 3 && side.emit.iter().any(|e| e.colour == aether));
    if gridded {
        let grid = |c: &mut Vec<i32>| {
            if let (Some(&lo), Some(&hi)) = (c.iter().min(), c.iter().max()) {
                c.extend((lo.div_euclid(cell) + 1..=(hi - 1).div_euclid(cell)).map(|k| k * cell));
            }
        };
        grid(&mut s.us);
        grid(&mut s.vs);
    }
    let on_grid = |c: i32| gridded && c.rem_euclid(cell) == 0;
    s.us.sort_unstable();
    s.us.dedup();
    s.vs.sort_unstable();
    s.vs.dedup();
    let (nu, nv) = (s.us.len() - 1, s.vs.len() - 1);
    s.cells.clear();
    s.cells.resize(nu * nv, EMPTY);

    let span = |coords: &[i32], lo: i32, hi: i32| {
        let a = coords.binary_search(&lo).expect("edge is in the grid");
        let b = coords.binary_search(&hi).expect("edge is in the grid");
        a..b
    };
    // A fluid is one liquid, not bricks: all of a side's merges into the
    // fewest quads (as if it were all the first one's face).
    let mut fluids: Vec<(u16, u16, u32)> = Vec::new();
    let hidden = side.emit.len() - side.over;
    let hide = |cells: &mut [u32]| {
        for r in &side.hide {
            for iv in span(&s.vs, r.v0, r.v1) {
                cells[iv * nu..][span(&s.us, r.u0, r.u1)].fill(EMPTY);
            }
        }
    };
    for (i, e) in side.emit.iter().enumerate() {
        if side.over > 0 && i == hidden {
            hide(&mut s.cells);
        }
        let id = if !is_fluid(Colour(e.colour)) {
            i
        } else if let Some(f) = fluids.iter().find(|f| (f.0, f.1) == (e.colour, e.fluid)) {
            f.2 as usize
        } else {
            fluids.push((e.colour, e.fluid, i as u32));
            i
        };
        for iv in span(&s.vs, e.rect.v0, e.rect.v1) {
            s.cells[iv * nu..][span(&s.us, e.rect.u0, e.rect.u1)].fill(id as u32);
        }
    }
    for r in &side.carry {
        for iv in span(&s.vs, r.v0, r.v1) {
            s.cells[iv * nu..][span(&s.us, r.u0, r.u1)].fill(CARRIER);
        }
    }
    if side.over == 0 {
        hide(&mut s.cells);
    }

    let axis = (face / 2) as usize;
    let (ua, va) = ((axis + 1) % 3, (axis + 2) % 3);
    let at = |u: i32, v: i32| {
        let mut p = [0i32; 3];
        p[axis] = plane;
        p[ua] = u;
        p[va] = v;
        pack_pos(p)
    };

    // A stud shows where the face under it does.
    for &(u, v, colour) in &side.studs {
        let iu = s.us.partition_point(|&x| x <= u);
        let iv = s.vs.partition_point(|&x| x <= v);
        let shown = (1..=nu).contains(&iu)
            && (1..=nv).contains(&iv)
            && s.cells[(iv - 1) * nu + iu - 1] != EMPTY;
        if shown {
            out.studs.push(Stud {
                pos: at(u, v),
                face_colour: face as u32 | (colour as u32) << 3,
            });
        }
    }

    // Water's sides that meet no more of it (bits as a quad's edges), so
    // the shader can round them off. Kept whole along a quad's edge where
    // it can be: water merges only with cells open the same way there.
    let fluid_of = |id: u32| fluids.iter().find(|f| f.2 == id).map(|f| f.0);
    s.open.clear();
    s.open.resize(nu * nv, 0);
    if !fluids.is_empty() {
        let border = superbrick_common::lattice::SECTION_SIZE;
        // `edge`: the coordinate of the edge crossed to get there.
        let wet = |w: u16, iu: isize, iv: isize, edge: i32| -> bool {
            if iu < 0 || iv < 0 || iu >= nu as isize || iv >= nv as isize {
                // Past what's here: open, unless it's the next section.
                return edge <= 0 || edge >= border;
            }
            fluid_of(s.cells[iv as usize * nu + iu as usize]) == Some(w)
        };
        for iv in 0..nv {
            for iu in 0..nu {
                let Some(w) = fluid_of(s.cells[iv * nu + iu]) else {
                    continue;
                };
                let (u, v) = (iu as isize, iv as isize);
                let (u0, u1, v0, v1) = (s.us[iu], s.us[iu + 1], s.vs[iv], s.vs[iv + 1]);
                // A top rounds over only where its water drops away (at a
                // bank it would bulge the wrong way).
                let falls = |bit: u8, edge: i32, lo: i32, hi: i32| {
                    drops.is_none_or(|d| d(bit, edge, lo, hi))
                };
                let mut m = 0;
                m |= (!wet(w, u - 1, v, u0) && falls(1, u0, v0, v1)) as u8;
                m |= ((!wet(w, u + 1, v, u1) && falls(2, u1, v0, v1)) as u8) << 1;
                m |= ((!wet(w, u, v - 1, v0) && falls(4, v0, u0, u1)) as u8) << 2;
                m |= ((!wet(w, u, v + 1, v1) && falls(8, v1, u0, u1)) as u8) << 3;
                s.open[iv * nu + iu] = m;
            }
        }
    }

    // Greedy merge of cells from the same face rectangle.
    for iv in 0..nv {
        for iu in 0..nu {
            let c = s.cells[iv * nu + iu];
            if c == EMPTY || c == CARRIER {
                continue;
            }
            let is_water = fluid_of(c).is_some();
            let open = |iu: usize, iv: usize| s.open[iv * nu + iu];
            let mut w = 1;
            while iu + w < nu
                && s.cells[iv * nu + iu + w] == c
                && !on_grid(s.us[iu + w])
                && (!is_water || open(iu + w, iv) & 4 == open(iu, iv) & 4)
            {
                w += 1;
            }
            let mut h = 1;
            while iv + h < nv
                && s.cells[(iv + h) * nu + iu..][..w].iter().all(|&x| x == c)
                && !on_grid(s.vs[iv + h])
                && (!is_water
                    || (open(iu, iv + h) & 1 == open(iu, iv) & 1
                        && open(iu + w - 1, iv + h) & 2 == open(iu + w - 1, iv) & 2))
            {
                h += 1;
            }
            for row in iv..iv + h {
                s.cells[row * nu + iu..][..w].fill(EMPTY);
            }

            let e = &side.emit[c as usize];
            let (u0, u1, v0, v1) = (s.us[iu], s.us[iu + w], s.vs[iv], s.vs[iv + h]);
            let edges = if is_water {
                // Open along the whole edge.
                let along_u = |row: usize, bit: u8| (iu..iu + w).all(|k| open(k, row) & bit != 0);
                let along_v = |col: usize, bit: u8| (iv..iv + h).all(|k| open(col, k) & bit != 0);
                along_v(iu, 1) as u32
                    | (along_v(iu + w - 1, 2) as u32) << 1
                    | (along_u(iv, 4) as u32) << 2
                    | (along_u(iv + h - 1, 8) as u32) << 3
            } else {
                (u0 == e.rect.u0) as u32
                    | ((u1 == e.rect.u1) as u32) << 1
                    | ((v0 == e.rect.v0) as u32) << 2
                    | ((v1 == e.rect.v1) as u32) << 3
            };
            let stud = UNITS_PER_STUD;
            let under = match e.under {
                // The hollow goes up to a top as thick as a wall.
                Some(height) => {
                    1 | ((u0 - e.rect.u0).rem_euclid(stud) as u32) << 1
                        | ((v0 - e.rect.v0).rem_euclid(stud) as u32) << 5
                        | ((height - 1).clamp(0, 127) as u32) << 9
                }
                None => match swell.as_mut() {
                    // Water's top: its corners' shares of the swell, in
                    // the order the shader draws them.
                    Some(share) if superbrick_common::colour::is_water(Colour(e.colour)) => {
                        share([(u0, v0), (u1, v0), (u1, v1), (u0, v1)]) & 0xffff
                    }
                    _ => e.fluid as u32 | (e.grain as u32) << 1,
                },
            };
            out.quads.push(Quad {
                pos: at(u0, v0),
                size: (u1 - u0) as u32
                    | ((v1 - v0) as u32) << 10
                    | (face as u32) << 20
                    | edges << 23,
                colour: e.colour as u32 | under << 16,
            });
        }
    }
}

/// A turning part of a section, drawn on its own so it can turn: its
/// brick's position (which names it), the point and world axis it turns
/// about, and its mesh, relative to the section's origin.
pub struct Turner {
    pub at: I64Vec3,
    pub pivot: DVec3,
    pub axis: DVec3,
    pub mesh: SectionMesh,
    /// A wheel's radius: on a moving construct it rolls as it goes.
    pub wheel: Option<f64>,
    /// A propeller's speed on a construct (rad/s, about `axis`): it turns
    /// while the construct moves.
    pub spin: Option<f32>,
    /// On a construct: the turning train it's in (its first part's
    /// brick), and how fast it turns about `axis` per turn of that.
    pub train: Option<(I64Vec3, f32)>,
}

/// Section `pos`'s turning parts drawn turning, each meshed alone.
pub fn turning(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Vec<Turner> {
    let Some(section) = world.section(pos) else {
        return Vec::new();
    };
    // Hardly any section has any.
    let spins = |kind: superbrick_common::shape::BrickKind| {
        let shape = reg.get(kind.shape);
        shape.is_some_and(|s| s.kinetic.is_some_and(|k| k.spins))
    };
    if !section.kinds().any(spins) {
        return Vec::new();
    }
    let origin = pos.origin();
    section
        .iter()
        .filter_map(|(_, b)| {
            let brick = superbrick_common::world::Brick {
                kind: b.kind,
                pos: origin + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            };
            let (pivot, axis) = superbrick_common::kinetic::pivot(reg, &brick)?;
            let mut alone = World::new();
            alone.place(reg, brick).ok()?;
            let wheel = match reg.get(brick.kind.shape)?.kinetic?.kind {
                superbrick_common::kinetic::KineticKind::Wheel(r) => Some(r as f64),
                _ => None,
            };
            Some(Turner {
                at: brick.pos,
                pivot,
                axis,
                mesh: mesh_section(reg, &alone, pos),
                wheel,
                spin: None,
                train: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use glam::I64Vec3;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::section::BrickFlags;
    use superbrick_common::shape::{BrickKind, Colour};
    use superbrick_common::world::Brick;

    use super::*;

    fn place(world: &mut World, reg: &ShapeRegistry, name: &str, pos: [i64; 3], yaw: u8) {
        world
            .place(
                reg,
                Brick {
                    kind: BrickKind {
                        shape: reg.by_name(name).unwrap(),
                        colour: Colour(0),
                    },
                    pos: I64Vec3::from_array(pos),
                    orient: Orientation::yaw(yaw),
                    flags: BrickFlags::default(),
                    state: 0,
                },
            )
            .unwrap();
    }

    #[test]
    fn water_reaches_into_the_bounds_of_odd_shapes() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        // Seaweed with water on every side of its bounds.
        place(&mut world, &reg, "seaweed", [100, 0, 100], 0);
        let size = reg
            .get(reg.by_name("seaweed").unwrap())
            .unwrap()
            .placed_bounds(Orientation::yaw(0))
            .size();
        let water = |world: &mut World, pos: I64Vec3| {
            world.flood(superbrick_common::lattice::WorldBox {
                min: pos,
                max: pos + I64Vec3::new(10, 4, 10),
            });
        };
        for y in (0..size.y as i64).step_by(4) {
            for z in (90..110 + size.z as i64).step_by(10) {
                for x in (90..110 + size.x as i64).step_by(10) {
                    let inside = (100..100 + size.x as i64).contains(&x)
                        && (100..100 + size.z as i64).contains(&z);
                    if !inside {
                        water(&mut world, I64Vec3::new(x, y, z));
                    }
                }
            }
        }
        let m = mesh_section(&reg, &world, SectionPos::default());
        let water_faces = &m.quads[(m.quads.len() as u32 - m.clear_quads) as usize..];
        let inward = water_faces.iter().filter(|q| {
            let p = [q.pos & 1023, q.pos >> 10 & 1023, q.pos >> 20 & 1023];
            let (x, z) = (p[0] as i64, p[2] as i64);
            q.face() != 2
                && q.face() != 3
                && (100..=100 + size.x as i64).contains(&x)
                && (100..=100 + size.z as i64).contains(&z)
        });
        assert_eq!(inward.count(), 0, "water shows a wall around the seaweed");
    }

    /// Total visible area per face direction.
    fn areas(quads: &[Quad]) -> [i64; 6] {
        let mut a = [0; 6];
        for q in quads {
            a[q.face() as usize] += q.area();
        }
        a
    }

    #[test]
    fn lone_brick_has_six_faces() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(&mut world, &reg, "brick_2x4", [0, 0, 0], 0);
        let m = mesh_section(&reg, &world, SectionPos::default());
        assert_eq!(m.studs.len(), 8);
        let q = m.quads;
        assert_eq!(q.len(), 6);
        assert!(q.iter().all(|q| q.size >> 23 == 0b1111));
        // 20 × 12 × 40 units.
        assert_eq!(areas(&q), [480, 480, 800, 800, 240, 240]);
    }

    #[test]
    fn stacked_bricks_hide_the_shared_face() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(&mut world, &reg, "brick_2x4", [0, 0, 0], 0);
        // A 2x2 on top of the first half: covers 20 × 20 of the 20 × 40 top.
        place(&mut world, &reg, "brick_2x2", [0, 12, 0], 0);
        let m = mesh_section(&reg, &world, SectionPos::default());
        // 4 studs on the 2x2, 4 left uncovered on the 2x4.
        assert_eq!(m.studs.len(), 8);
        assert!(
            m.studs
                .iter()
                .filter(|s| s.pos >> 10 & 1023 == 12)
                .all(|s| s.pos >> 20 & 1023 >= 20)
        );
        let q = m.quads;
        let a = areas(&q);
        assert_eq!(
            a[2],
            800 - 400 + 400,
            "+Y: rest of the 2x4 plus the 2x2 top"
        );
        assert_eq!(a[3], 800, "-Y: only the 2x4 underside");
        // The uncovered part of the 2x4 top is one quad with a cut edge.
        let partial: Vec<_> = q
            .iter()
            .filter(|q| q.face() == 2 && q.size >> 23 != 0b1111)
            .collect();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].area(), 400);
    }

    #[test]
    fn neighbours_hide_faces_across_section_borders() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        // Section (0,0,0) brick touching x = 640 from below; neighbour's
        // brick starts at x = 640.
        place(&mut world, &reg, "brick_2x2", [620, 0, 0], 0);
        place(&mut world, &reg, "brick_2x2", [640, 0, 0], 0);
        let own = mesh_section(&reg, &world, SectionPos::default()).quads;
        assert_eq!(areas(&own)[0], 0, "+X face is hidden by the neighbour");
        let theirs = mesh_section(&reg, &world, SectionPos(glam::IVec3::X)).quads;
        assert_eq!(areas(&theirs)[1], 0, "-X face is hidden by us");
    }

    #[test]
    fn solid_block_only_shows_its_hull() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        // 4 × 4 × 2 bricks, alternating orientation per course.
        for y in 0..2 {
            for i in 0..4 {
                for j in 0..2 {
                    let (pos, yaw) = if y % 2 == 0 {
                        ([i * 20, y * 12, j * 40], 0)
                    } else {
                        ([j * 40, y * 12, i * 20], 1)
                    };
                    place(&mut world, &reg, "brick_2x4", pos, yaw);
                }
            }
        }
        let m = mesh_section(&reg, &world, SectionPos::default());
        // Only the top course's studs show: 4 × 2 bricks × 8 studs.
        assert_eq!(m.studs.len(), 64);
        let q = m.quads;
        // 80 × 24 × 80 block.
        assert_eq!(areas(&q), [1920, 1920, 6400, 6400, 1920, 1920]);
    }

    #[test]
    fn water_shows_what_is_under_it_and_is_one_liquid() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut put = |name: &str, pos: [i64; 3], colour: Colour| {
            world
                .place(
                    &reg,
                    Brick {
                        kind: BrickKind {
                            shape: reg.by_name(name).unwrap(),
                            colour,
                        },
                        pos: I64Vec3::from_array(pos),
                        orient: Orientation::IDENTITY,
                        flags: BrickFlags::default(),
                        state: 0,
                    },
                )
                .unwrap();
        };
        let water = superbrick_common::colour::WATER;
        // (Inside one cell of the swell's grid, which cuts the surface.)
        put("brick_2x2", [80, 100, 80], Colour(0));
        let _ = water;
        world.flood(superbrick_common::lattice::WorldBox {
            min: I64Vec3::new(80, 112, 80),
            max: I64Vec3::new(120, 116, 100),
        });
        let m = mesh_section(&reg, &world, SectionPos(Default::default()));
        let (opaque, clear) = m.quads.split_at(m.quads.len() - m.clear_quads as usize);
        // The brick's top still shows, through the water.
        assert!(opaque.iter().any(|q| q.face() == 2));
        // The water's bottom on the brick is hidden, and so are the two
        // plates' touching sides; the second plate's bottom is open.
        let faces = |f: u8| clear.iter().filter(|q| q.face() == f).count();
        assert_eq!(faces(3), 1);
        assert_eq!(faces(0), 1);
        assert_eq!(faces(1), 1);
        assert!(clear.iter().all(|q| q.colour_index() == water.0));
        // A liquid: no studs, and the two plates' tops are one quad.
        assert_eq!(m.clear_studs, 0);
        assert_eq!(faces(2), 1);
    }

    /// Water stepping down is one sheet: the studs' corners meet, with no
    /// walls between them, over small gaps too; but not down a long drop.
    #[test]
    fn water_running_down_is_smooth() {
        let reg = ShapeRegistry::builtin();
        let steps = |drop: i64, deep: i64| {
            let mut world = World::new();
            for k in 0..6 {
                let top = 1500 - k * drop;
                world.flood(superbrick_common::lattice::WorldBox {
                    min: I64Vec3::new(100 + 10 * k, top - deep, 100),
                    max: I64Vec3::new(110 + 10 * k, top, 140),
                });
            }
            let pos = SectionPos::containing(I64Vec3::new(100, 1400, 100));
            mesh_section(&reg, &world, pos).quads
        };
        for (drop, deep) in [(30, 40), (30, 20)] {
            let quads = steps(drop, deep);
            let sheet: Vec<&Quad> = quads.iter().filter(|q| q.size >> 27 & 1 == 1).collect();
            assert_eq!(sheet.len(), 6 * 4, "every stud");
            let mut heights = HashMap::new();
            for q in &sheet {
                let at = |s: u32| (q.pos >> s & 1023) as i32;
                let top = q.colour >> 16;
                let rise = [
                    q.size & 255,
                    q.size >> 8 & 255,
                    q.size >> 16 & 15 | (top & 15) << 4,
                    top >> 4 & 255,
                ];
                for (r, (u, v)) in rise.into_iter().zip([(0, 0), (10, 0), (10, 10), (0, 10)]) {
                    let y = at(10) + r as i32 - 128;
                    let old = heights.insert((at(0) + v, at(20) + u), y);
                    assert!(old.is_none_or(|o| o == y), "corners meet");
                }
            }
            // Down all the way, and nothing standing between the steps.
            for k in 0..6 {
                assert!(heights[&(100 + 10 * k, 120)] >= heights[&(110 + 10 * k, 120)]);
            }
            let mut faces = quads.iter().filter(|q| q.pos & 1023 < 160).map(Quad::face);
            assert!(!faces.any(|f| f == 0));
        }
        assert!(steps(200, 220).iter().all(|q| q.size >> 27 & 1 == 0));
    }

    /// Water's top is cut along the swell's grid, and each quad's corners
    /// carry how much of the swell the water there has: all of it where
    /// it's deep all round, none at its edge.
    #[test]
    fn the_water_top_carries_the_swell() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let water = superbrick_common::colour::WATER;
        // 160 × 160, as deep as it takes, up to the sea's level.
        let _ = water;
        let sea = superbrick_worldgen::SEA_LEVEL;
        let pos = SectionPos::containing(I64Vec3::new(0, sea - 1, 0));
        world.flood(superbrick_common::lattice::WorldBox {
            min: I64Vec3::new(0, sea - 600, 0),
            max: I64Vec3::new(160, sea, 160),
        });
        let m = mesh_section(&reg, &world, pos);
        let tops: Vec<&Quad> = m.quads.iter().filter(|q| q.face() == 2).collect();
        assert_eq!(tops.len(), 16, "one per 40 × 40 cell");
        // Each corner's share, by its (x, z).
        let mut shares = HashMap::new();
        for q in &tops {
            let (x, z) = ((q.pos & 1023) as i32, (q.pos >> 20 & 1023) as i32);
            let (du, dv) = ((q.size & 1023) as i32, (q.size >> 10 & 1023) as i32);
            // u is z, v is x.
            for (k, (u, v)) in [(0, 0), (du, 0), (du, dv), (0, dv)].into_iter().enumerate() {
                let share = (q.colour >> (16 + 3 * k)) & 7;
                let old = shares.insert((x + v, z + u), share);
                assert!(old.is_none_or(|o| o == share), "corners agree");
            }
        }
        assert_eq!(shares[&(80, 80)], 7, "deep all round");
        // Its edges round off where it drops away (the open sides, at 160),
        // not where it runs on into the next section (at 0).
        let edges = |x: u32, z: u32| {
            tops.iter()
                .find(|q| q.pos & 1023 == x && q.pos >> 20 & 1023 == z)
                .unwrap()
                .size
                >> 23
                & 15
        };
        assert_eq!(edges(0, 0), 0);
        assert_eq!(edges(120, 120), 2 | 8);
        assert_eq!(edges(0, 120), 2);
        assert_eq!(shares[&(40, 120)], 7);
        assert_eq!(shares[&(0, 80)], 0, "at the edge");
        assert_eq!(shares[&(160, 160)], 0);
    }

    #[test]
    fn a_bricks_own_bottom_is_marked_however_it_is_turned() {
        let reg = ShapeRegistry::builtin();
        for index in 0..24 {
            let orient = Orientation::new(index).unwrap();
            let mut world = World::new();
            let brick = Brick {
                kind: BrickKind {
                    shape: reg.by_name("brick_2x4").unwrap(),
                    colour: Colour(0),
                },
                pos: I64Vec3::new(200, 200, 200),
                orient,
                flags: BrickFlags::default(),
                state: 0,
            };
            world.place(&reg, brick).unwrap();
            let m = mesh_section(&reg, &world, SectionPos::default());
            let under: Vec<&Quad> = m.quads.iter().filter(|q| q.colour >> 16 & 1 != 0).collect();
            let bottom = face_of(orient.apply_dir(Dir::NegY));
            assert!(
                under.iter().all(|q| q.face() == bottom),
                "orientation {index}: only its bottom face"
            );
            let area: u32 = under
                .iter()
                .map(|q| (q.size & 1023) * (q.size >> 10 & 1023))
                .sum();
            assert_eq!(area, 20 * 40, "orientation {index}: the whole 2x4 bottom");
            // A whole face from its own corner: the stud grid starts at 0;
            // the hollow is a brick's height less its top.
            assert!(under.iter().all(|q| q.colour >> 17 & 255 == 0));
            assert!(under.iter().all(|q| q.colour >> 25 == 11));
        }
    }

    #[test]
    fn slopes_draw_their_faces_and_hide_what_is_behind_them() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(&mut world, &reg, "slope_2x2", [100, 100, 100], 0);
        let m = mesh_section(&reg, &world, SectionPos::default());
        assert!(m.quads.is_empty());
        assert_eq!(m.free.len(), 9);
        // The two studs on top show.
        assert_eq!(m.studs.len(), 2);
        // Every corner is inside the slope's box.
        for f in &m.free {
            for c in f.corners {
                let p = [c & 1023, c >> 10 & 1023, c >> 20 & 1023];
                assert!((100..=120).contains(&p[0]) && (100..=112).contains(&p[1]));
                assert!((100..=120).contains(&p[2]));
            }
        }
        // A brick against its back (-Z) loses the face there, all of it;
        // one against its front keeps the part above the lip.
        place(&mut world, &reg, "brick_2x2", [100, 100, 80], 0);
        place(&mut world, &reg, "brick_2x2", [100, 100, 120], 0);
        let m = mesh_section(&reg, &world, SectionPos::default());
        let a = areas(&m.quads);
        // +Z faces: the front brick's front only (the back brick's front is
        // hidden).
        assert_eq!(a[4], 20 * 12);
        // -Z faces: the back brick's back, and the front brick's back above
        // the lip.
        assert_eq!(a[5], 20 * 12 + 20 * 8);
    }

    /// Grass on the ground is listed after what's always drawn, held at its
    /// foot and loose at its tips, and hides nothing under it; a flower's
    /// stem is green whatever colour it blooms in.
    #[test]
    fn grass_is_apart_and_bends_from_its_foot() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(&mut world, &reg, "brick_1x1", [100, 100, 100], 0);
        let bare = mesh_section(&reg, &world, SectionPos(IVec3::ZERO));
        place(&mut world, &reg, "grass_tall", [100, 112, 100], 0);
        place(&mut world, &reg, "slope_2x2", [200, 100, 100], 0);
        let slope = reg.get(reg.by_name("slope_2x2").unwrap()).unwrap();
        let m = mesh_section(&reg, &world, SectionPos(IVec3::ZERO));
        assert_eq!(m.free.len(), m.grass_free as usize + slope.faces.len());
        assert_eq!(m.glass_free, 0);
        assert!(m.studs.len() > bare.studs.len());
        for q in &m.free[m.free.len() - m.grass_free as usize..] {
            assert_eq!(q.colour_edges >> 30, 3);
            for (k, p) in q.corners.iter().enumerate() {
                let y = (p >> 10 & 1023) as i32 - 112;
                let share = q.colour_edges >> (22 + 2 * k) & 3;
                assert_eq!(share == 0, y < 6, "{y}: {share}");
            }
        }
        let mut world = World::new();
        place(&mut world, &reg, "tulip", [100, 100, 100], 0);
        let m = mesh_section(&reg, &world, SectionPos(IVec3::ZERO));
        let green = superbrick_common::colour::GREEN.0;
        assert!(m.free.iter().any(|q| q.colour_edges as u16 == green));
        assert!(m.free.iter().any(|q| q.colour_edges as u16 != green));
    }

    /// Bark is grained up the trunk, lying down too; planks along
    /// themselves.
    #[test]
    fn grain_runs_along_the_piece() {
        use superbrick_common::colour::{BARK, PLANKS, RED};
        let reg = ShapeRegistry::builtin();
        let at = |name: &str, c, o| {
            let s = reg.get(reg.by_name(name).unwrap()).unwrap();
            grain_axis(s, c, o)
        };
        let (up, turned) = (Orientation::IDENTITY, Orientation::yaw(1));
        let felled = Orientation::all()
            .find(|o| o.apply_dir(Dir::PosY) == Dir::PosX)
            .unwrap();
        assert_eq!(at("trunk_2x2", BARK, up), 0);
        assert_eq!(at("trunk_2x2", BARK, felled), 1);
        let long = at("brick_2x4", PLANKS, up);
        assert_ne!(long, 0);
        assert_eq!(at("brick_2x4", PLANKS, turned), 3 - long);
        assert_eq!(at("brick_2x4", RED, turned), 0);
    }

    #[test]
    fn glass_comes_last_and_hides_only_see_through_faces() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let glass = superbrick_common::colour::GLASS;
        let mut put = |pos: [i64; 3], colour: Colour| {
            world
                .place(
                    &reg,
                    Brick {
                        kind: BrickKind {
                            shape: reg.by_name("brick_1x1").unwrap(),
                            colour,
                        },
                        pos: I64Vec3::from_array(pos),
                        orient: Orientation::IDENTITY,
                        flags: BrickFlags::default(),
                        state: 0,
                    },
                )
                .unwrap();
        };
        put([100, 100, 100], glass);
        put([110, 100, 100], glass);
        put([120, 100, 100], Colour(0));
        let m = mesh_section(&reg, &world, SectionPos::default());
        // Two glass bricks in a row: 9 faces of 12 (not where they touch
        // each other or the white brick); the white brick's face against
        // the glass still shows, through it.
        assert_eq!(m.glass_quads, 9);
        assert_eq!(m.clear_quads, 9);
        assert_eq!(m.quads.len() - m.clear_quads as usize, 6);
        let glass_quads = &m.quads[m.quads.len() - 9..];
        assert!(glass_quads.iter().all(|q| q.colour_index() == glass.0));
        assert_eq!(m.glass_studs, 2);
    }

    /// A logic part's insides follow its look: with none, its shutter is
    /// at rest, its fibres dark and its power light red; looking powered
    /// with its input on, the shutter moves across, its input glows and
    /// the light goes green. Its glass is drawn as glass, its floor and
    /// studs not.
    #[test]
    fn logic_parts_show_what_they_do() {
        use superbrick_common::colour;
        use superbrick_common::shape::{Cue, Look, PartLook, Signal};
        let reg = ShapeRegistry::builtin();
        let shape = reg.by_name("gate_not").unwrap();
        let paint = reg.get(shape).unwrap().paint.clone().unwrap();
        let shutter = |when: bool| {
            paint
                .looks
                .iter()
                .find(|l| l.1 == Look::Show(Cue::On(Signal::A), when))
                .unwrap()
                .0
        };
        let mesh =
            |colour: Colour, state: u32| {
                let mut world = World::new();
                world
                    .place(
                        &reg,
                        Brick {
                            kind: BrickKind { shape, colour },
                            pos: I64Vec3::new(100, 12, 100),
                            orient: Orientation::yaw(0),
                            flags: BrickFlags::default(),
                            state,
                        },
                    )
                    .unwrap();
                let m = mesh_section(&reg, &world, SectionPos::containing(I64Vec3::ZERO));
                let colours: Vec<u16> = m.quads.iter().map(|q| q.colour_index()).collect();
                let glass = &m.quads[m.quads.len() - m.glass_quads as usize..];
                assert!(glass.iter().all(|q| q.colour_index() == colour::GLASS.0
                    || q.colour_index() == colour::FIBER_OFF.0));
                assert!(m.studs.len() >= 4, "studs on top");
                colours
            };
        let has = |c: &[u16], k: Colour| c.contains(&k.0);
        let rest = mesh(colour::RED, 0);
        assert!(
            has(&rest, colour::RED) && !has(&rest, colour::LIME),
            "unpowered"
        );
        assert!(!has(&rest, colour::fiber(100)));
        assert_eq!(
            box_colours(reg.get(shape).unwrap(), colour::RED, 0)[shutter(true)],
            None
        );
        assert!(box_colours(reg.get(shape).unwrap(), colour::RED, 0)[shutter(false)].is_some());
        let look = PartLook::default().with(Signal::A, 1.0).powered(true);
        let on = mesh(colour::LOOKED, look.0);
        assert!(has(&on, colour::LIME), "powered");
        assert!(has(&on, colour::fiber(100)), "its input lit");
        let drawn = box_colours(reg.get(shape).unwrap(), colour::LOOKED, look.0);
        assert!(
            drawn[shutter(true)].is_some() && drawn[shutter(false)].is_none(),
            "shutter across"
        );
    }

    #[test]
    fn quads_are_told_apart_by_the_way_they_face() {
        let quad = |face: u32| Quad {
            pos: 0,
            size: 1 | 1 << 10 | face << 20,
            colour: 0,
        };
        let mut quads: Vec<Quad> = [2, 0, 5, 2, 3, 0, 2].map(quad).into();
        let faces = by_face(&mut quads);
        for (i, face) in FACE_ORDER.into_iter().enumerate() {
            let run = &quads[faces[i] as usize..faces[i + 1] as usize];
            assert!(run.iter().all(|q| q.face() == face), "{face}");
        }
        assert_eq!((faces[0], faces[6]), (0, 7));
    }
}
