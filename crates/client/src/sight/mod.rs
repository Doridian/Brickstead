//! How far lights that move about see: those in others' hands, and lamps on
//! vehicles. What's flooded through the bricks (`light.rs`) takes 8 ms a
//! section, too long for what's elsewhere the next moment, so these are
//! added up in the shader (parts/hand_lights.wgsl), and each has a small map
//! of how far it is to the first brick in every direction, for that to know
//! what's behind a wall.
//!
//! Maps are traced on the job threads, through the bricks at stud × plate
//! resolution, and again whenever a light has moved a little, or a moment has
//! passed (bricks come and go). Loose things aren't in them: a vehicle hides
//! nothing.

use std::collections::HashMap;
use std::time::Duration;

use brickstead_common::lattice::{SECTION_SIZE, SectionPos, UnitBox};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::threads::Mutex;
use brickstead_common::world::World;
use glam::{DVec3, I64Vec3, IVec3, Vec3};
use web_time::Instant;

use crate::tools::light::{Shines, Source};

/// How many moving lights are drawn at once (the `hand_`
/// arrays of parts/globals.wgsl).
pub const MOST: usize = 12;
/// Directions along a map's side (`SIGHT_SIDE` in parts/hand_lights.wgsl).
pub const SIDE: usize = 64;
/// How far it is where there's nothing.
const OPEN: f32 = 1e9;

/// Distances, row by row.
pub type Map = Box<[f32; SIDE * SIDE]>;

/// How many gaps there are between them, those past its edges too.
pub const GAPS: usize = (SIDE + 1) * (SIDE + 1);

/// `map` as the shader has it: for each gap the distances in the four
/// directions round it, so that it's looked up once for every light and not
/// four times. (`sight_cell` there says which they are over the edges, for a
/// `beam` or for what shines all round.)
pub fn gaps(map: &Map, beam: bool) -> Vec<[f32; 4]> {
    let last = SIDE as i32 - 1;
    let on = |v: i32| (0..=last).contains(&v);
    let cell = |mut x: i32, mut y: i32| {
        if !beam {
            if !on(x) {
                (x, y) = (x.clamp(0, last), last - y);
            }
            if !on(y) {
                (x, y) = (last - x, y.clamp(0, last));
            }
        }
        (x.clamp(0, last) + SIDE as i32 * y.clamp(0, last)) as usize
    };
    (-1..=last)
        .flat_map(|y| (-1..=last).map(move |x| (x, y)))
        .map(|(x, y)| [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| map[cell(x + i, y + j)]))
        .collect()
}

/// Whose light it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The player's own, near enough their eye that what it doesn't reach
    /// they don't see.
    Own,
    Player(u32),
    /// A construct's, the so manieth of it, and its beams.
    Lamp(u32, usize),
    Headlamp(u32, usize),
    /// The beam of a lamp that stands here.
    Beam(I64Vec3),
    /// A bolt's: gone before it'd be known what it falls on.
    Bolt(u32),
}

impl Whose {
    /// Whether it's drawn without looking what's in its way.
    fn is_plain(self) -> bool {
        matches!(self, Whose::Own | Whose::Bolt(_))
    }
}

/// A light, and the point it's surely on the same side of a wall as: a hand
/// may be through one.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub whose: Whose,
    pub shines: Shines,
    /// Which way it will in a moment: what it falls on then is looked for.
    pub soon: DVec3,
    pub by: DVec3,
}

/// From where, and which way, a map was traced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub from: DVec3,
    pub dir: DVec3,
    /// Half as wide as it is, a unit off, for a beam.
    pub wide: f32,
}

/// A light as it's drawn, in its place among the others, and what its map was
/// traced from, if it needs one.
pub type Shown = Option<(Shines, Option<Look>)>;

/// The lights to draw, and the maps that are new, by place.
pub type Drawn = ([Shown; MOST], Vec<(usize, Map)>);

/// What a worker needs to trace a map.
pub struct Ask {
    slot: usize,
    ticket: u32,
    light: Light,
    world: World,
}

pub struct Traced {
    slot: usize,
    ticket: u32,
    look: Look,
    map: Map,
}

struct Slot {
    whose: Whose,
    /// What its map was traced from.
    look: Option<Look>,
    /// What for and when the last was asked for, and whether that's still
    /// to come.
    asked: Option<(Shines, Instant)>,
    waits: bool,
    ticket: u32,
}

/// The lights drawn, and their maps.
#[derive(Default)]
pub struct Sights {
    slots: [Option<Slot>; MOST],
    fresh: Vec<(usize, Map)>,
    tickets: u32,
}

/// Traced again after this long, whatever it's done.
const STALE: Duration = Duration::from_millis(350);

impl Sights {
    /// Draw `lights`, the first [`MOST`] of them. `ask` is given what's to be
    /// traced.
    pub fn show(
        &mut self,
        lights: &[Light],
        world: &World,
        mut ask: impl FnMut(Ask),
    ) -> [Shown; MOST] {
        let lights = &lights[..lights.len().min(MOST)];
        for s in &mut self.slots {
            if s.as_ref()
                .is_some_and(|s| lights.iter().all(|l| l.whose != s.whose))
            {
                *s = None;
            }
        }
        let mut out = [None; MOST];
        for l in lights {
            let has = |s: &Option<Slot>| s.as_ref().is_some_and(|s| s.whose == l.whose);
            let Some(k) = (self.slots.iter().position(has))
                .or_else(|| self.slots.iter().position(Option::is_none))
            else {
                continue;
            };
            if l.whose.is_plain() {
                out[k] = Some((l.shines, None));
            }
            let slot = self.slots[k].get_or_insert(Slot {
                whose: l.whose,
                look: None,
                asked: None,
                waits: false,
                ticket: 0,
            });
            if l.whose.is_plain() {
                continue;
            }
            // (Until there's a map it isn't drawn: that's a frame or two.)
            out[k] = slot.look.map(|look| (l.shines, Some(look)));
            let due = slot.asked.is_none_or(|(was, when)| {
                // (For one that turns there's room beside it.)
                let (off, stale) = match l.shines.what {
                    Source::Beam { turns: true, .. } => (0.9925, STALE),
                    Source::Beam { .. } => (0.9998, 4 * STALE),
                    _ => (0.9998, STALE),
                };
                was.at.distance_squared(l.shines.at) > 16.0
                    || l.shines.beam() && was.dir.dot(l.soon) < off
                    || when.elapsed() > stale
            });
            if due && !slot.waits {
                self.tickets += 1;
                slot.ticket = self.tickets;
                let shines = Shines {
                    dir: l.soon,
                    ..l.shines
                };
                slot.asked = Some((shines, Instant::now()));
                slot.waits = true;
                ask(Ask {
                    slot: k,
                    ticket: slot.ticket,
                    light: Light { shines, ..*l },
                    world: about(world, &shines),
                });
            }
        }
        out
    }

    pub fn traced(&mut self, t: Traced) {
        let slot = self.slots[t.slot].as_mut();
        if let Some(slot) = slot.filter(|s| s.waits && s.ticket == t.ticket) {
            slot.waits = false;
            slot.look = Some(t.look);
            self.fresh.push((t.slot, t.map));
        }
    }

    /// Maps that have come since last asked, and whose place they're for.
    pub fn take_fresh(&mut self) -> Vec<(usize, Map)> {
        std::mem::take(&mut self.fresh)
    }
}

/// The sections `shines` could be seen in, and those next to them.
fn about(world: &World, shines: &Shines) -> World {
    let mut out = World::new();
    let reach = shines.reach();
    let of = |v: DVec3| (v / SECTION_SIZE as f64).floor().as_ivec3();
    let (lo, hi) = (of(shines.at - reach) - 1, of(shines.at + reach) + 1);
    // From a section's middle to its corners, and as far again beside it.
    let round = 1.5 * SECTION_SIZE as f64 * 3f64.sqrt();
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                let c = IVec3::new(x, y, z);
                let to = (c.as_dvec3() + 0.5) * SECTION_SIZE as f64 - shines.at;
                if shines.beam() {
                    let along = to.dot(shines.dir);
                    let off = (to - shines.dir * along).length();
                    // (A map is square, so its corners are further out.)
                    if along < -round || off > along.max(0.0) * shines.wide() as f64 * 1.42 + round
                    {
                        continue;
                    }
                }
                if let Some(s) = world.section_arc(SectionPos(c)) {
                    out.insert_section(SectionPos(c), s.clone());
                }
            }
        }
    }
    out
}

/// Two directions square to `d` and each other (`beside` in
/// parts/hand_lights.wgsl).
fn beside(d: Vec3) -> (Vec3, Vec3) {
    let up = if d.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let x = up.cross(d).normalize();
    (x, d.cross(x))
}

/// The way direction (`x`, `y`) of a map goes (`sight_way` there): for a beam
/// a window before it, for others all round, folded into a square.
fn way(x: usize, y: usize, beam: Option<(Vec3, f32)>) -> Vec3 {
    let f = |v: usize| (v as f32 + 0.5) * 2.0 / SIDE as f32 - 1.0;
    let (u, v) = (f(x), f(y));
    if let Some((d, wide)) = beam {
        let (a, b) = beside(d);
        return (d + (a * u + b * v) * wide).normalize();
    }
    let z = 1.0 - u.abs() - v.abs();
    let fold = (-z).max(0.0);
    Vec3::new(u - fold.copysign(u), v - fold.copysign(v), z).normalize()
}

// A section's sub-cells: studs by plates by studs.
const SUB: IVec3 = IVec3::new(10, 4, 10);
const ACROSS: IVec3 = IVec3::new(
    SECTION_SIZE / SUB.x,
    SECTION_SIZE / SUB.y,
    SECTION_SIZE / SUB.z,
);
/// Units along the larger cells that are passed at once where they're empty.
const LUMP: i32 = 40;
const LUMPS: i32 = SECTION_SIZE / LUMP;

/// What of a section stops light: a bit for every sub-cell along x, for each y
/// and z; and the lumps with any in them.
struct Solid {
    rows: Vec<u64>,
    lumps: Vec<u16>,
}

impl Solid {
    /// Of section `pos` of `world`; none if nothing in it does.
    fn of(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Option<Self> {
        let mut rows = Vec::new();
        for k in 0..27 {
            let d = IVec3::new(k % 3, k / 3 % 3, k / 9) - 1;
            let Some(section) = world.section(SectionPos(pos.0 + d)) else {
                continue;
            };
            let off = d * SECTION_SIZE;
            let ours = UnitBox::new(-off, IVec3::splat(SECTION_SIZE) - off);
            section.query(reg, ours, |_, b| {
                let Some(shape) = reg.get(b.kind.shape) else {
                    return;
                };
                let base = (shape.paint.as_ref()).map_or(b.kind.colour, |p| p.base());
                if !crate::light::stops(base) {
                    return;
                }
                let own = shape.paint.as_ref().map_or(&[][..], |p| &p.boxes);
                for (i, s) in shape.placed_solid(b.orient).enumerate() {
                    // (One sees through a tank's glass.)
                    if own.get(i).is_some_and(|&c| !crate::light::stops(c)) {
                        continue;
                    }
                    let s = s.translate(b.pos.get() + off);
                    // Those whose middles are in it.
                    let ceil = |v: IVec3| -(-v).div_euclid(SUB);
                    let lo = ceil(s.min - SUB / 2).max(IVec3::ZERO);
                    let hi = ceil(s.max - SUB / 2).min(ACROSS);
                    if lo.cmpge(hi).any() {
                        continue;
                    }
                    if rows.is_empty() {
                        rows = vec![0u64; (ACROSS.y * ACROSS.z) as usize];
                    }
                    let bits = (!0u64 >> (64 - (hi.x - lo.x))) << lo.x;
                    for z in lo.z..hi.z {
                        for y in lo.y..hi.y {
                            rows[(y + ACROSS.y * z) as usize] |= bits;
                        }
                    }
                }
            });
        }
        if rows.is_empty() {
            return None;
        }
        let mut lumps = vec![0u16; (LUMPS * LUMPS) as usize];
        for (i, &row) in rows.iter().enumerate() {
            let (y, z) = (i as i32 % ACROSS.y, i as i32 / ACROSS.y);
            let at = &mut lumps[(y * SUB.y / LUMP + LUMPS * (z * SUB.z / LUMP)) as usize];
            for x in 0..LUMPS {
                let wide = LUMP / SUB.x;
                if row >> (x * wide) & ((1 << wide) - 1) != 0 {
                    *at |= 1 << x;
                }
            }
        }
        Some(Self { rows, lumps })
    }

    fn lump(&self, c: IVec3) -> bool {
        self.lumps[(c.y + LUMPS * c.z) as usize] >> c.x & 1 != 0
    }

    fn sub(&self, c: IVec3) -> bool {
        self.rows[(c.y + ACROSS.y * c.z) as usize] >> c.x & 1 != 0
    }
}

/// The cells `size` large a ray passes from `t` to `end`, those of a box from
/// `low` on of `n` a side: `f` is given each, and from where to where the ray
/// is in it, until it finds something.
fn along<T>(
    (o, d): (Vec3, Vec3),
    (low, size, n): (Vec3, Vec3, IVec3),
    (mut t, end): (f32, f32),
    mut f: impl FnMut(IVec3, f32, f32) -> Option<T>,
) -> Option<T> {
    let step = IVec3::new(
        d.x.signum() as i32,
        d.y.signum() as i32,
        d.z.signum() as i32,
    );
    // (Rounding may have the point just outside.)
    let at = ((o + d * t - low) / size).floor().as_ivec3();
    let mut c = at.clamp(IVec3::ZERO, n - 1);
    let each = (size / d).abs();
    let edge = low + (c + step.max(IVec3::ZERO)).as_vec3() * size;
    let mut next = (edge - o) / d;
    for a in 0..3 {
        if d[a] == 0.0 {
            next[a] = f32::INFINITY;
        }
    }
    loop {
        let a = (0..3)
            .min_by(|&a, &b| next[a].total_cmp(&next[b]))
            .unwrap_or(0);
        let out = next[a].clamp(t, end);
        if let Some(found) = f(c, t, out) {
            return Some(found);
        }
        c[a] += step[a];
        if out >= end || c[a] < 0 || c[a] >= n[a] {
            return None;
        }
        t = out;
        next[a] += each[a];
    }
}

/// Sections looked through lately, so that a light going by them doesn't have
/// each looked through every time. (80 KB apiece.)
#[derive(Default)]
pub struct Cache(Mutex<HashMap<SectionPos, (u64, Kept)>>);
type Kept = Option<std::sync::Arc<Solid>>;
const KEPT: usize = 256;

impl Cache {
    fn get(&self, reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Kept {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        let mut any = false;
        for k in 0..27 {
            let d = IVec3::new(k % 3, k / 3 % 3, k / 9) - 1;
            let s = world.section_arc(SectionPos(pos.0 + d));
            any |= s.is_some();
            s.map(|s| (std::sync::Arc::as_ptr(s) as usize, s.version()))
                .hash(&mut h);
        }
        if !any {
            return None;
        }
        let is = h.finish();
        let lock = || self.0.lock().expect("lock poisoned");
        if let Some((was, solid)) = lock().get(&pos)
            && *was == is
        {
            return solid.clone();
        }
        let solid = Solid::of(reg, world, pos).map(std::sync::Arc::new);
        let mut kept = lock();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(pos, (is, solid.clone()));
        solid
    }
}

/// The bricks about a light, its place being 0.
struct Around<'a> {
    reg: &'a ShapeRegistry,
    world: &'a World,
    cache: &'a Cache,
    at: DVec3,
    seen: HashMap<IVec3, Kept>,
}

impl Around<'_> {
    /// How far it is along `d` from `o` to something solid, no further than
    /// `reach`. What it starts in doesn't count.
    fn far(&mut self, o: Vec3, d: Vec3, reach: f32) -> Option<f32> {
        const SIZE: f32 = SECTION_SIZE as f32;
        const HALF: i32 = 64;
        let home = (self.at / SIZE as f64).floor().as_ivec3();
        let low = home - HALF;
        let base = (low.as_i64vec3() * SECTION_SIZE as i64).as_dvec3();
        let low_at = (base - self.at).as_vec3();
        let mut within = true;
        let grid = (low_at, Vec3::splat(SIZE), IVec3::splat(2 * HALF));
        along((o, d), grid, (0.0, reach), |s, t, end| {
            let pos = low + s;
            let kept = (self.seen.entry(pos))
                .or_insert_with(|| self.cache.get(self.reg, self.world, SectionPos(pos)));
            let Some(solid) = kept else {
                within = false;
                return None;
            };
            let corner = (pos.as_i64vec3() * SECTION_SIZE as i64).as_dvec3();
            let corner = (corner - self.at).as_vec3();
            let lumps = (corner, Vec3::splat(LUMP as f32), IVec3::splat(LUMPS));
            along((o, d), lumps, (t, end), |l, t, end| {
                if !solid.lump(l) {
                    within = false;
                    return None;
                }
                let from = l * LUMP / SUB;
                let subs = (
                    corner + (l * LUMP).as_vec3(),
                    SUB.as_vec3(),
                    IVec3::splat(LUMP) / SUB,
                );
                along((o, d), subs, (t, end), |c, t, _| {
                    let hit = solid.sub(from + c);
                    within &= hit;
                    (hit && !within).then_some(t)
                })
            })
        })
    }
}

/// Trace what's asked for.
pub fn trace(reg: &ShapeRegistry, cache: &Cache, ask: Ask) -> Traced {
    let Light { shines, by, .. } = ask.light;
    let mut around = Around {
        reg,
        world: &ask.world,
        cache,
        at: by,
        seen: HashMap::new(),
    };
    // Not from beyond a wall that a hand's through.
    // (A lamp's own beam starts where it's said to.)
    let own = matches!(shines.what, Source::Beam { .. });
    let out = if own { DVec3::ZERO } else { shines.at - by }.as_vec3();
    let far = out.length();
    let from = if far > 0.1 {
        let d = out / far;
        let free = around.far(Vec3::ZERO, d, far + 2.0);
        d * free.map_or(far, |t| (t - 2.0).max(0.0))
    } else {
        Vec3::ZERO
    };
    let beam = (shines.beam()).then(|| (shines.dir.as_vec3().normalize(), shines.wide()));
    let reach = shines.reach() as f32;
    let mut map = Box::new([OPEN; SIDE * SIDE]);
    for (i, out) in map.iter_mut().enumerate() {
        let d = way(i % SIDE, i / SIDE, beam);
        if let Some(t) = around.far(from, d, reach) {
            *out = t;
        }
    }
    Traced {
        slot: ask.slot,
        ticket: ask.ticket,
        look: Look {
            from: by + from.as_dvec3(),
            dir: shines.dir,
            wide: shines.wide(),
        },
        map,
    }
}

#[cfg(test)]
mod tests;
