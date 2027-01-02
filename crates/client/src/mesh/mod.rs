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
//! Merging stays within one brick's face, and each quad records which of
//! its edges are real brick edges, so the shader can draw seams.
//!
//! Shapes that aren't boxes (slopes) list their own faces, which are
//! drawn as they are, never culled; their solid boxes still hide what's
//! against them and carry their studs.
//!
//! Studs are listed separately for an instanced pass. A stud counts as
//! engaged (hidden) when the face under it is covered, which falls out of
//! the same rasterisation, without asking what's connected.

use brickstead_common::colour::{Finish, finish, is_clear, is_crystal, is_fluid, is_glass};
use glam::IVec3;

use brickstead_common::lattice::{SectionPos, UnitBox};
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::section::SectionBrick;
use brickstead_common::shape::{
    BrickShape, Colour, ConnectorKind, PartLook, ShapeId, ShapeRegistry, Sway,
};
use brickstead_common::world::World;

mod key;
mod reach;
pub mod rock;
mod side;
mod turning;
mod water;

use crate::glide::Gliding;
pub use key::key_glyph;
use key::label_strips;
use side::{Emitter, Planes, Rect, Scratch, faces, mesh_side};
pub use turning::{By, SWINGING, Turner, turning};
pub use water::RIVER_SEED;
pub(crate) use water::cell_share;
use water::{Shares, fit_walls, top_bits, washed, water_faces};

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
    pub light: crate::lit::Light,
    pub clear_quads: u32,
    pub clear_studs: u32,
    pub glass_quads: u32,
    pub glass_studs: u32,
    /// Whether there's lava among the water, for the hot air over it.
    pub lava: bool,
    /// Which of the opaque quads face each way (see [`by_face`]), if they're
    /// in order of that.
    pub faces: Option<Faces>,
    /// What can be seen through of the section (`hidden.rs`).
    pub sight: crate::hidden::Sight,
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
///   index (shifted left by 3); over its 16 bits, when it was still lava
///   (`cooling.rs`).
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
///   (0 y, 1 x, 2 z); and the 13 over those, when it was still lava
///   (`cooling.rs`).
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

/// How a part of colour `colour` with setting `state` looks, in a snapshot for
/// drawing (`power::Said`).
fn look_of(colour: Colour, state: u32) -> PartLook {
    match colour {
        brickstead_common::colour::LOOKED => PartLook(state),
        _ => PartLook::default(),
    }
}

/// `brick`'s solid boxes as they're drawn: a tank's water as high as it is.
fn drawn_solid(
    sh: &BrickShape,
    orient: Orientation,
    colour: Colour,
    state: u32,
) -> impl Iterator<Item = UnitBox> + '_ {
    let look = look_of(colour, state);
    let boxes = sh.placed_solid(orient).enumerate();
    boxes.map(move |(i, b)| sh.paint.as_ref().map_or(b, |p| p.box_of(i, b, look)))
}

/// The colour each of a brick's solid boxes is drawn in, or None for one
/// not drawn (a logic part's shutter moved away): a brick of colour
/// `colour`, with setting `state`. (No list of them: it's asked of each brick
/// in and round a section.)
fn box_colours(
    sh: &BrickShape,
    colour: Colour,
    state: u32,
) -> impl Iterator<Item = Option<Colour>> + '_ {
    let look = look_of(colour, state);
    (0..sh.solid.len()).map(move |i| {
        let Some(p) = &sh.paint else {
            return Some(colour);
        };
        match p.gauge.iter().position(|&g| g == i) {
            // A battery's gauge, lit as far as it's full.
            Some(k) => Some(
                if brickstead_common::colour::gauge_level(colour).is_some_and(|l| (k as u8) < l) {
                    brickstead_common::colour::GAUGE_ON
                } else {
                    p.boxes[i]
                },
            ),
            None if p.boxes[i] == brickstead_common::colour::LAMP => Some(p.as_lit(i, colour)),
            None => p.colour_of(i, look),
        }
    })
}

/// Which axis (as in [`Quad`]) the grain of a brick of colour `colour`
/// runs along: up a trunk, and along a plank.
fn grain_axis(sh: &BrickShape, colour: Colour, orient: Orientation) -> u8 {
    let along = match finish(colour) {
        Finish::Bark | Finish::Birch | Finish::Cactus => Dir::PosY,
        Finish::Wood => {
            let size = sh.bounds.size();
            if size.y > size.x.max(size.z) || colour == brickstead_common::colour::PALM_BARK {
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

/// Mesh the bricks owned by section `pos`. Bricks in neighbouring sections
/// only hide faces, so neighbours must be present in `world` for faces on
/// the border to be culled.
pub fn mesh_section(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> SectionMesh {
    mesh_section_with(reg, world, pos, false)
}

/// Which of a section's three meshes `c` is drawn in: opaque, then water,
/// then glass and crystal.
fn layer(c: Colour) -> usize {
    if is_glass(c) || is_crystal(c) {
        2
    } else {
        is_clear(c) as usize
    }
}

fn shape_of(reg: &ShapeRegistry, id: ShapeId) -> &BrickShape {
    reg.get(id)
        .expect("world holds a shape the registry does not know")
}

/// The faces of a section's bricks, before anything hides them.
#[derive(Default)]
struct Collected {
    /// By [`layer`].
    layers: [Planes; 3],
    /// Faces of shapes that aren't boxes.
    free: Vec<FreeQuad>,
    extent: Option<UnitBox>,
}

impl Collected {
    /// (`hot`: if it's lava that went cold, when: `Cooled::stamp`.)
    fn add(&mut self, brick: &SectionBrick, sh: &BrickShape, still: usize, hot: u16) {
        let origin = brick.pos.get();
        let paint = sh.paint.as_ref();
        let base = paint.map_or(brick.kind.colour, |p| p.base());
        let b = sh.placed_bounds(brick.orient).translate(origin);
        self.extent = Some(
            self.extent
                .map_or(b, |e| UnitBox::new(e.min.min(b.min), e.max.max(b.max))),
        );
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
            self.add_label(brick, sh, local, paint.map_or(base, |p| p.boxes[l]));
        }
        let colours = box_colours(sh, brick.kind.colour, brick.state);
        let grain = grain_axis(sh, base, brick.orient);
        let boxes = drawn_solid(sh, brick.orient, brick.kind.colour, brick.state);
        for (i, (b, colour)) in boxes.zip(colours).enumerate() {
            let Some(colour) = colour else { continue };
            // A glass case and what's inside it each go with their kind.
            let planes = &mut self.layers[layer(if drawn_as_boxes { colour } else { base })];
            for (face, plane, rect) in faces(b.translate(origin)) {
                if label == Some(i) && face == up {
                    continue;
                }
                let side = planes.side(face, plane);
                if drawn_as_boxes {
                    side.emit.push(Emitter {
                        rect,
                        colour: colour.0,
                        under: (hollow && face == bottom && plane == bottom_plane)
                            .then(|| b.max[axis] - b.min[axis]),
                        grain,
                        fluid: hot << 3,
                    });
                } else {
                    side.carry.push(rect);
                }
            }
        }
        for (i, f) in sh.faces.iter().take(still).enumerate() {
            let corners = f.corners.map(|c| {
                let p = brick.orient.apply(c) + offset;
                pack_pos(p.to_array())
            });
            let own = sh.face_own.get(i).copied().flatten();
            let colour = match (paint, sh.face_paint.get(i)) {
                (Some(p), Some(&k)) => p.as_lit(k as usize, brick.kind.colour),
                _ => own.unwrap_or(base),
            };
            let mut plant = 0;
            if let Some(sway) = sh.sway {
                plant = 1 << 31 | ((sway == Sway::Up) as u32) << 30;
                for (k, &c) in f.corners.iter().enumerate() {
                    plant |= (sway.share(c, sh.bounds.size()) as u32) << (22 + 2 * k);
                }
            }
            self.free.push(FreeQuad {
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
            let side = self.layers[layer(colour)].side(face, p[a]);
            side.studs.push((
                p[(a + 1) % 3],
                p[(a + 2) % 3],
                colour.0 as u32 | (hot as u32) << 16,
            ));
        }
    }

    /// The top of a key sensor's cap, the box `local` of colour `cap`: strips
    /// round the glyph, and those of it.
    fn add_label(&mut self, brick: &SectionBrick, sh: &BrickShape, local: UnitBox, cap: Colour) {
        let up = face_of(brick.orient.apply_dir(Dir::PosY));
        let planes = &mut self.layers[layer(cap)];
        let key = brickstead_common::power::Key::of_state(brick.state);
        let placed = sh.placement_offset(brick.orient) + brick.pos.get();
        for (strip, legend) in label_strips(local, key) {
            let b = brick.orient.apply_box(strip).translate(placed);
            let colour = if legend {
                brickstead_common::colour::BLACK
            } else {
                cap
            };
            for (face, plane, rect) in faces(b).filter(|f| f.0 == up) {
                planes.side(face, plane).emit.push(Emitter {
                    rect,
                    colour: colour.0,
                    under: None,
                    grain: 0,
                    fluid: 0,
                });
            }
        }
    }
}

/// As [`mesh_section`], leaving out turning parts drawn turning (§5.5)
/// if `still_only`: those are drawn on their own (see [`turning`]).
pub fn mesh_section_with(
    reg: &ShapeRegistry,
    world: &World,
    pos: SectionPos,
    still_only: bool,
) -> SectionMesh {
    mesh_gliding(reg, world, pos, still_only, &Gliding::default())
}

/// The same with its water on its way to where it is, as `glide` has it.
pub fn mesh_gliding(
    reg: &ShapeRegistry,
    world: &World,
    pos: SectionPos,
    still_only: bool,
    glide: &Gliding,
) -> SectionMesh {
    let Some(section) = world.section(pos) else {
        return SectionMesh::default();
    };
    let mut faces = Collected::default();
    for (_, brick) in section.iter() {
        let sh = shape_of(reg, brick.kind.shape);
        if still_only && sh.kinetic.is_some_and(|k| k.spins) {
            continue;
        }
        let still = match still_only {
            true => turning::still_faces(reg, &brick, sh),
            false => sh.faces.len(),
        };
        faces.add(&brick, sh, still, glide.cooled.stamp(brick.pos.get()));
    }
    let Collected {
        mut layers,
        mut free,
        mut extent,
    } = faces;
    let mut slopes = None;
    if !section.water().is_empty() {
        slopes = Some(water_faces(reg, world, pos, &mut layers[1], glide));
        let all = UnitBox::new(
            IVec3::ZERO,
            IVec3::splat(brickstead_common::lattice::SECTION_SIZE),
        );
        extent = Some(extent.map_or(all, |e| {
            UnitBox::new(e.min.min(all.min), e.max.max(all.max))
        }));
    }
    use brickstead_worldgen::SEA_LEVEL;
    let wash = washed(reg, world, pos);
    if !wash.is_empty() {
        let plane = (SEA_LEVEL - pos.origin().y) as i32;
        let side = layers[1].side(2, plane);
        side.over = wash.len();
        side.emit.extend(wash.into_iter().map(|rect| Emitter {
            rect,
            colour: brickstead_common::colour::WATER.0,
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

    let origin = pos.origin();
    hide_covered(reg, world, origin, extent, &mut layers);
    rock::hide(reg, world, pos, &mut layers);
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
        for &(face, plane, ref side) in &planes.sides {
            if n == 1 && face == 2 {
                let y = origin.y + plane as i64;
                let mut share =
                    |c: [(i32, i32); 4]| top_bits(&mut shares, reg, world, origin, y, c);
                let drops = |bit, edge, lo, hi| falls_past(planes, plane, bit, edge, lo, hi);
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
    if let Some(mut slopes) = slopes {
        fit_walls(&mut clear.quads, &slopes, glide.stamp());
        clear.quads.append(&mut slopes.quads);
    }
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
    let lava = brickstead_common::colour::LAVA.0;
    out.lava = clear.quads.iter().any(|q| q.colour as u16 == lava);
    out.faces = Some(by_face(&mut out.quads));
    out.quads.append(&mut clear.quads);
    out.quads.append(&mut glass.quads);
    out.studs.append(&mut clear.studs);
    out.studs.append(&mut glass.studs);
    out
}

/// Take what's against a brick off the faces of `layers`: everything touching
/// our bricks hides them, own bricks included. Opaque bricks hide any face
/// against them; see-through ones only see-through faces. (But one sees the
/// water in an aquarium from the side. Not under or in ice.)
fn hide_covered(
    reg: &ShapeRegistry,
    world: &World,
    origin: glam::I64Vec3,
    extent: UnitBox,
    layers: &mut [Planes; 3],
) {
    let query = UnitBox::new(extent.min - 1, extent.max + 1).to_world(origin);
    world.query(reg, query, |_, brick| {
        let at = (brick.pos - origin).as_ivec3();
        let sh = shape_of(reg, brick.kind.shape);
        let colours = box_colours(sh, brick.kind.colour, brick.state);
        // Where it doesn't cover what it's against, that still shows.
        let gaps = (Dir::ALL.iter())
            .filter(|&&d| sh.gaps >> d as u8 & 1 != 0)
            .fold(0u8, |g, &d| g | 1 << face_of(brick.orient.apply_dir(d)));
        let boxes = drawn_solid(sh, brick.orient, brick.kind.colour, brick.state);
        for (b, colour) in boxes.zip(colours) {
            // Opaque boxes hide any face against them, see-through ones
            // only see-through faces; one not drawn, none.
            let Some(colour) = colour else { continue };
            let hides = if is_clear(colour) || is_crystal(colour) {
                1
            } else {
                0
            };
            for (face, plane, rect) in faces(b.translate(at)) {
                if gaps >> face & 1 != 0 {
                    continue;
                }
                let pane = is_glass(colour) && colour != brickstead_common::colour::ICE;
                let pane = pane && !matches!(face, 2 | 3);
                for (k, planes) in layers.iter_mut().enumerate().skip(hides) {
                    if let Some(side) = planes.get_mut(face ^ 1, plane) {
                        if pane && k == 1 {
                            side.glazed.push(rect);
                        } else {
                            side.hide.push(rect);
                        }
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
                if let Some(side) = layers[1].get_mut(face ^ 1, plane) {
                    side.hide.push(rect);
                }
            }
        }
    });
}

/// Whether the water drops away past an edge of its top at `plane` (as
/// [`Drops`]): a wall of it goes down from there.
fn falls_past(planes: &Planes, plane: i32, bit: u8, edge: i32, lo: i32, hi: i32) -> bool {
    let wall = match bit {
        1 => 5,
        2 => 4,
        4 => 1,
        _ => 0,
    };
    let Some(side) = planes.get(wall, edge) else {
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
    // (A unit or two is only its level, to the nearest one.)
    let tall = |r: &Rect| 3 <= if wall >= 4 { r.v1 - r.v0 } else { r.u1 - r.u0 };
    // Not where something stands against it (ice on the
    // sea: the water under it is lower, but doesn't drop).
    side.emit
        .iter()
        .any(|e| is_fluid(Colour(e.colour)) && at(&e.rect) && tall(&e.rect))
        && !side.hide.iter().chain(&side.glazed).any(at)
}

pub(crate) fn pack_pos(p: [i32; 3]) -> u32 {
    debug_assert!(p.iter().all(|&c| (0..1024).contains(&c)), "{p:?}");
    p[0] as u32 | (p[1] as u32) << 10 | (p[2] as u32) << 20
}

#[cfg(test)]
mod tests;
