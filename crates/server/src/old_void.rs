//! What was built in the empty space there was between the ground and hell,
//! under hell and high in the sky before there was rock there
//! (`rock_since`). It all stays, brick for brick, in
//! the room its section leaves: each saved one keeps the air it was saved
//! with, and the rock that'd be in the way of something built is taken out
//! of those beside it, once, when they're first come near. The bedrock
//! there was under the ground turns to the rock it's in.

use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::layer::{
    FLOOR, GROUND_FROM, HELL_TO, HELL_TOP, Layer, ROOMS_TO, SPACE_FROM, Slab,
};
use brickstead_common::quick::Set;
use brickstead_common::section::{BrickFlags, Section};
use brickstead_common::shape::BrickKind;
use brickstead_common::{colour, compress, encode};
use glam::{DVec3, I64Vec3};

use crate::Server;
use crate::sections::{pack, sections_round};

/// The generator's version that first made rock between the ground and hell,
/// and that which first made the backrooms and space.
const DEEP_SINCE: u16 = 2;
const REALMS_SINCE: u16 = 4;

/// Under this it's the backrooms, and over this space (units).
const ROOMS_TOP: i64 = (ROOMS_TO as i64 + 1) * SECTION_SIZE as i64;
const SPACE_BOTTOM: i64 = SPACE_FROM as i64 * SECTION_SIZE as i64;

/// The room left round what's built: to stand on it or beside it, up and
/// down, and to the sides.
const HEADROOM: i64 = 60;
const BESIDE: i64 = 24;

/// Which version of the generator first made rock in sections `y` high, or
/// right beside: for those where it wasn't the first.
fn rock_since(y: i32) -> Option<u16> {
    match y {
        HELL_TO..=GROUND_FROM => Some(DEEP_SINCE),
        ..=ROOMS_TO | SPACE_FROM.. => Some(REALMS_SINCE),
        _ => None,
    }
}

/// Whether section `pos`, saved by generator `version`, may have had empty
/// space in it where there's rock.
pub(crate) fn had_no_rock(pos: SectionPos, version: u16) -> bool {
    rock_since(pos.0.y).is_some_and(|since| version < since)
}

/// The heights (units) between which section `y`'s rock may be taken out:
/// not hell's own, and not the ground.
fn soft(y: i32) -> (i64, i64) {
    match y {
        ..=ROOMS_TO => (i64::MIN, ROOMS_TOP),
        SPACE_FROM.. => (SPACE_BOTTOM, i64::MAX),
        _ => (HELL_TOP, FLOOR),
    }
}

/// Whether there's rock at height `y` that wasn't always there.
fn is_new(y: f64) -> bool {
    (HELL_TOP as f64..FLOOR as f64).contains(&y) || y < ROOMS_TOP as f64 || y >= SPACE_BOTTOM as f64
}

/// Whether `it` may reach into what wasn't always rock.
pub(crate) fn reaches_in(it: &crate::saving::Stored) -> bool {
    let y = it.at[1];
    y + it.reach > HELL_TOP as f64 && y - it.reach < FLOOR as f64
        || is_new(y - it.reach)
        || is_new(y + it.reach)
}

impl Server {
    /// Have what's saved round section `pos` make room before it's made or
    /// loaded.
    pub(crate) fn settle_round(&mut self, pos: SectionPos) {
        if self.saves.is_none() || rock_since(pos.0.y).is_none() {
            return;
        }
        // (A storey of the backrooms is a layer of its own.)
        let mut layers = [-1, 0, 1].map(|d| Layer::of(pos.0.y + d)).to_vec();
        layers.dedup();
        for d in (-1..=1).flat_map(|z| (-1..=1).map(move |x| glam::IVec2::new(x, z))) {
            let at = glam::IVec2::new(pos.0.x, pos.0.z) + d;
            for &layer in &layers {
                self.built((layer, at));
            }
        }
    }

    /// Slab `col` has saved sections from `lo` to `hi`: see to those that
    /// were saved with empty space round them.
    pub(crate) fn settle_old(&mut self, col: Slab, (lo, hi): (i32, i32)) {
        for y in (lo..=hi).filter(|&y| rock_since(y).is_some()) {
            let pos = brickstead_common::protocol::section_in(col.1.x, y, col.1.y);
            if !self.loaded.contains(&pos) && self.is_old(pos) {
                self.sink(pos);
            }
        }
    }

    /// Whether `pos` was saved before there was rock there.
    fn is_old(&mut self, pos: SectionPos) -> bool {
        let Some(since) = rock_since(pos.0.y) else {
            return false;
        };
        let blob = self.saves.as_mut().and_then(|s| s.load(pos).ok().flatten());
        blob.and_then(|b| compress::decompress(&b).ok())
            .and_then(|raw| encode::generated_by(&raw))
            .is_some_and(|v| v < since)
    }

    /// See to old section `pos`: from now on it's saved as one with rock round it.
    fn sink(&mut self, pos: SectionPos) {
        let Some((_, section)) = self.read_section(pos) else {
            return;
        };
        self.loaded.insert(pos);
        self.modified.insert(pos);
        // (Saved again, so it's done once.)
        self.unsaved.insert(pos);
        let origin = pos.origin();
        let built: Vec<WorldBox> = (section.iter())
            .filter(|(_, b)| !b.flags.contains(BrickFlags::NATURAL))
            .map(|(_, b)| {
                let b = b.bounds(&self.reg);
                WorldBox {
                    min: origin + b.min.as_i64vec3(),
                    max: origin + b.max.as_i64vec3(),
                }
            })
            .collect();
        self.take_in(pos, section);
        self.make_room(&built, |p| p != pos);
    }

    /// Take the rock out of the way of `built`, in the sections
    /// that `may`, but for those saved while it was empty: they have room.
    fn make_room(&mut self, built: &[WorldBox], may: impl Fn(SectionPos) -> bool) {
        let rooms: Vec<WorldBox> = (built.iter())
            .map(|b| WorldBox {
                min: b.min - I64Vec3::new(BESIDE, HEADROOM, BESIDE),
                max: b.max + I64Vec3::new(BESIDE, HEADROOM, BESIDE),
            })
            .collect();
        let near: Set<SectionPos> = rooms.iter().flat_map(|b| sections_round(*b)).collect();
        let mut near: Vec<SectionPos> = (near.into_iter())
            .filter(|p| rock_since(p.0.y).is_some() && may(*p))
            .collect();
        near.retain(|p| !self.is_old(*p));
        for pos in near {
            let mut section = if self.loaded.contains(&pos) {
                self.world.section(pos).cloned().unwrap_or_default()
            } else if let Some(saved) = self.load_saved(pos) {
                // (Room was made in it for something else before.)
                saved
            } else {
                self.wg.generate(&self.reg, pos)
            };
            let origin = pos.origin();
            let whole = WorldBox {
                min: origin,
                max: origin + SECTION_SIZE as i64,
            };
            let mut gone = Set::default();
            let (low, high) = soft(pos.0.y);
            for room in &rooms {
                let min = room.min.max(I64Vec3::new(i64::MIN, low, i64::MIN));
                let max = room.max.min(I64Vec3::new(i64::MAX, high, i64::MAX));
                if min.cmpge(max).any() || !sections_round(WorldBox { min, max }).any(|p| p == pos)
                {
                    continue;
                }
                let local = brickstead_common::lattice::UnitBox::new(
                    (min.max(whole.min) - origin).as_ivec3(),
                    (max - origin)
                        .min(I64Vec3::splat(2 * SECTION_SIZE as i64))
                        .as_ivec3(),
                );
                section.query(&self.reg, local, |slot, b| {
                    if b.flags.contains(BrickFlags::NATURAL) {
                        gone.insert(slot);
                    }
                });
            }
            if gone.is_empty() {
                continue;
            }
            for slot in gone {
                section.remove(&self.reg, slot);
            }
            self.loaded.insert(pos);
            self.modified.insert(pos);
            self.unsaved.insert(pos);
            self.note_built(pos);
            self.world.remove_section(pos);
            self.take_in(pos, section);
        }
    }

    /// `section`, saved at `pos` by generator `version`, as it's to be with
    /// rock round it; none if there's nothing left of it to keep.
    pub(crate) fn sunk(&self, pos: SectionPos, section: Section, version: u16) -> Option<Section> {
        if !had_no_rock(pos, version) {
            return Some(section);
        }
        if !matches!(Layer::of(pos.0.y), Layer::Ground | Layer::Hell) {
            // Whatever was built there is gone again.
            let bare = section.is_empty() && section.cables().is_empty();
            let dry = section.water().columns().next().is_none();
            return (!bare || !dry).then_some(section);
        }
        if pos.0.y != GROUND_FROM {
            return Some(section);
        }
        // The bottom of the ground: its bedrock's rock like any other, and
        // unless something was built under it, it goes on down.
        let floor = (FLOOR - pos.origin().y) as i32;
        let mut section = section;
        let bedrock: Vec<_> = (section.iter())
            .filter(|(_, b)| {
                b.kind.colour == colour::BLACK && b.flags.contains(BrickFlags::NATURAL)
            })
            .collect();
        for (slot, mut b) in bedrock {
            section.remove(&self.reg, slot);
            b.kind = BrickKind {
                colour: colour::DEEP_ROCK,
                ..b.kind
            };
            section.insert(&self.reg, b);
        }
        let under = |b: &brickstead_common::section::SectionBrick| b.pos.get().y < floor;
        let dry = section.water().columns().next().is_none();
        if dry && section.cables().is_empty() && !section.iter().any(|(_, b)| under(&b)) {
            for (_, b) in self.wg.generate(&self.reg, pos).iter() {
                if under(&b) {
                    section.insert(&self.reg, b);
                }
            }
        }
        Some(section)
    }

    /// The saved blob of `section`, changed by [`sunk`](Self::sunk).
    pub(crate) fn sunk_blob(&self, section: &Section) -> Vec<u8> {
        let meta = encode::SectionMeta {
            gen_version: brickstead_worldgen::GEN_VERSION,
            pristine: false,
        };
        pack(&self.reg, Some(section), meta)
    }

    /// Clear the rock from round constructs that were left hanging in what
    /// was empty space: those with something of theirs inside it. (Worlds
    /// that old have all of them in `constructs.bin`, so at its first opening
    /// they're all here, and later on those put away have their room.)
    pub(crate) fn dig_out_constructs(&mut self) {
        let mut stuck = Vec::new();
        for k in 0..self.constructs.len() {
            let body = self.constructs[k].body;
            let b = self.physics.bounds(body);
            if !is_new(b.min.y as f64) && !is_new(b.max.y as f64) {
                continue;
            }
            let (pos, rot) = self.physics.pose(body);
            let c = &self.constructs[k];
            let middles: Vec<DVec3> = (c.bricks.iter())
                .filter_map(|b| {
                    let shape = self.reg.get(b.kind.shape)?;
                    let of = shape.placed_bounds(b.orient).to_world(b.pos);
                    let mid = (of.min + of.max).as_dvec3() / 2.0;
                    Some(pos + rot * (mid - c.centre.as_dvec3()))
                })
                .collect();
            if middles.iter().any(|&p| self.is_in_rock(p)) {
                stuck.push(b);
            }
        }
        if !stuck.is_empty() {
            log::info!("cleared the rock from round {} constructs", stuck.len());
            for b in &stuck {
                self.load_around(*b);
            }
            self.make_room(&stuck, |_| true);
        }
    }

    /// Whether `p` is inside a brick of the ground's.
    pub(crate) fn is_in_rock(&mut self, p: DVec3) -> bool {
        let min = p.floor().as_i64vec3();
        let at = WorldBox { min, max: min + 1 };
        self.load_around(at);
        let mut inside = false;
        self.world.query(&self.reg, at, |_, b| {
            inside |= b.flags.contains(BrickFlags::NATURAL);
        });
        inside
    }

    /// Whether `p` is in rock that wasn't always there.
    pub(crate) fn is_shut_in(&mut self, p: DVec3) -> bool {
        is_new(p.y) && self.is_in_rock(p)
    }

    /// Where client `i` comes back to, if they left at `eye`: not into rock
    /// that wasn't there when they did. None if that's still where it was.
    pub(crate) fn out_of_the_rock(&mut self, i: usize, eye: DVec3) -> Option<DVec3> {
        if !self.is_shut_in(eye) {
            return None;
        }
        Some(self.by_their_bed(i).unwrap_or_else(|| self.free_spawn(i)))
    }
}
