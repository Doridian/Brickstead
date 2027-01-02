//! The server's copy of the world, a section at a time: loaded when needed
//! from the saves or the generator, dropped when nobody's near.

use brickstead_common::compress;
use brickstead_common::encode::{self, SectionMeta};
use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::layer::{Layer, Mask, Slab, slab};
use brickstead_common::quick::Set;
use brickstead_common::section::Section;
use brickstead_common::shape::ShapeRegistry;
use brickstead_worldgen::GEN_VERSION;
use glam::{I64Vec3, IVec2, IVec3, swizzles::Vec3Swizzles as _};

use crate::Server;
use crate::ahead::{Done, Job};

/// A section (none: an empty one) as it's saved and sent.
pub(crate) fn pack(reg: &ShapeRegistry, section: Option<&Section>, meta: SectionMeta) -> Vec<u8> {
    let empty = Section::new();
    compress::compress(&encode::encode(section.unwrap_or(&empty), reg, meta))
}

/// The section saved at `pos` as `blob`. None if it can't be read, or it was
/// saved so long ago that the land round it has to be looked at too
/// (`Server::read_section` does, and says what's wrong).
pub(crate) fn read(reg: &ShapeRegistry, pos: SectionPos, blob: &[u8]) -> Option<Section> {
    let raw = compress::decompress(blob).ok()?;
    let (section, meta) = encode::decode(&raw, reg).ok()?;
    (!crate::old_void::had_no_rock(pos, meta.gen_version)).then_some(section)
}

impl Server {
    /// Take in the terrain made since the last tick.
    pub(crate) fn take_ahead(&mut self) {
        while let Some(done) = self.ahead.as_mut().and_then(|a| a.next()) {
            // Changed meanwhile, a section's no longer as generated.
            let fresh = |s: &Self, p| !s.loaded.contains(p) && !s.modified.contains(p);
            match done {
                Done::Bounds(col, bounds) => {
                    self.columns.insert(col, bounds);
                }
                Done::Shown(col, shown) => {
                    self.shown.insert(col, shown);
                }
                Done::Built(pos, parts) => {
                    if fresh(self, &pos) && !self.grid.has(pos) {
                        self.grid.set_parts(pos, parts);
                    }
                }
                Done::Saved(pos, parts) => self.learn_saved(pos, parts),
                Done::Whole(pos, section, parts) => {
                    if fresh(self, &pos) {
                        self.loaded.insert(pos);
                        if self.is_news(pos) {
                            self.grid.set_parts(pos, parts);
                        }
                        self.take_in_known(pos, *section);
                    }
                }
                Done::Berths(col, list) => self.berths.learn(col, list),
                Done::Ground(col, tile) => self.fauna.learn(col, tile),
                Done::Sun(of, points) => self.seen(of, &points),
                Done::Lights(at, list) => self.learn_lights(at, list),
                Done::Strain(parts) => self.give_way(parts),
                Done::Far(lot, found) => self.far.learn(lot, found, self.ticks),
            }
        }
    }

    /// Whether how high and deep column `col` and those round it reach is
    /// known, so that it can be streamed; if not they're being worked out.
    pub(crate) fn is_surveyed(&mut self, col: Slab) -> bool {
        let Some(ahead) = &mut self.ahead else {
            return true; // As it goes.
        };
        let (layer, at) = col;
        if layer.is_deep() {
            let known = self.shown.contains_key(&col);
            if !known {
                ahead.ask(Job::Bounds(col));
            }
            return known;
        }
        let mut known = true;
        for z in -1..=1 {
            for x in -1..=1 {
                let near = (layer, at + IVec2::new(x, z));
                if !self.columns.contains_key(&near) {
                    ahead.ask(Job::Bounds(near));
                    known = false;
                }
            }
        }
        known
    }

    /// Have the terrain round section `at` made, for whoever's there to
    /// build on.
    pub(crate) fn make_round(&mut self, at: IVec3) {
        if self.ahead.is_none() {
            return;
        }
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    // (Loaded now if it's saved: made anew it would lack
                    // what players have built there.)
                    self.is_ready(SectionPos(at + IVec3::new(x, y, z)));
                }
            }
        }
    }

    /// Load every section whose bricks could overlap `b`.
    pub(crate) fn load_around(&mut self, b: WorldBox) {
        for pos in sections_round(b) {
            self.load(pos);
        }
    }

    /// Have the sections whose bricks could overlap `b` made ahead, those
    /// that aren't loaded. Whether all are.
    pub(crate) fn make_ahead(&mut self, b: WorldBox) -> bool {
        if self.ahead.is_none() {
            return false;
        }
        let mut ready = true;
        for pos in sections_round(b) {
            ready &= self.loaded.contains(&pos) || self.take_in_air(pos) || self.is_ready(pos);
        }
        ready
    }

    /// Have section `pos` loaded if it's known to be nothing but air, which
    /// takes no making. Whether it was.
    pub(crate) fn take_in_air(&mut self, pos: SectionPos) -> bool {
        // (Known by how high its column is found to reach, to stream it.)
        let over = (self.columns.get(&slab(pos))).is_some_and(|&(_, top)| pos.0.y > top);
        let changed = |s: &mut Self| {
            let saves = s.saves.as_mut();
            s.modified.contains(&pos) || saves.is_some_and(|s| !matches!(s.load(pos), Ok(None)))
        };
        if !over || changed(self) {
            return false;
        }
        self.loaded.insert(pos);
        if !self.grid.has(pos) {
            self.grid.set(&self.reg, pos, None);
        }
        self.flow.came_or_went(pos);
        true
    }

    /// Load every section whose bricks could overlap any of `parts`, the
    /// crew making those that aren't saved.
    pub(crate) fn load_all(&mut self, parts: &[WorldBox]) {
        let mut making = Vec::new();
        for pos in parts.iter().flat_map(|b| sections_round(*b)) {
            if self.loaded.contains(&pos) || self.take_in_air(pos) {
                continue;
            }
            self.settle_round(pos);
            if self.loaded.contains(&pos) {
                continue;
            }
            let saved = (self.saves.as_mut()).is_some_and(|s| !matches!(s.load(pos), Ok(None)));
            if saved || self.modified.contains(&pos) {
                self.load(pos);
            } else {
                self.loaded.insert(pos);
                making.push(pos);
            }
        }
        if making.is_empty() {
            return;
        }
        let (wg, reg) = (self.wg.clone(), self.physics.reg.clone());
        let make = move |pos| (pos, wg.generate(&reg, pos));
        for (pos, section) in self.physics.crew.map(making, make) {
            self.take_in(pos, section);
        }
    }

    /// Bring a section into `world`: from the saves, else the generator.
    pub(crate) fn load(&mut self, pos: SectionPos) {
        if self.loaded.contains(&pos) {
            return;
        }
        self.settle_round(pos);
        if !self.loaded.insert(pos) {
            return;
        }
        let section = match self.load_saved(pos) {
            Some(s) => {
                self.modified.insert(pos);
                s
            }
            None => self.wg.generate(&self.reg, pos),
        };
        self.take_in(pos, section);
    }

    /// Put a section just loaded into `world`.
    pub(crate) fn take_in(&mut self, pos: SectionPos, section: Section) {
        if self.is_news(pos) {
            self.grid.set(&self.reg, pos, Some(&section));
        }
        self.take_in_known(pos, section);
    }

    /// Whether the grid doesn't know what's in section `pos`, which is just
    /// loaded. Under the ground and in the sky it may only think so: for a
    /// section sent to somebody far off it asks the generator what's built
    /// there (`WorldGen::built`), and that only tells of springs elsewhere
    /// than on the ground.
    fn is_news(&self, pos: SectionPos) -> bool {
        !self.grid.has(pos) || Layer::of(pos.0.y) != Layer::Ground
    }

    /// Put a section into `world` whose parts the grid has.
    fn take_in_known(&mut self, pos: SectionPos, section: Section) {
        self.flow.came_or_went(pos);
        let saved = self.modified.contains(&pos);
        if !section.is_empty() {
            self.world.insert_section(pos, section);
            if saved {
                self.wake_loose(pos);
                self.find_films(pos);
            }
        }
        self.wake_beside(pos);
    }

    pub(crate) fn load_saved(&mut self, pos: SectionPos) -> Option<Section> {
        self.read_section(pos).map(|(_, section)| section)
    }

    /// The section saved at `pos`, as it's saved and read.
    pub(crate) fn read_section(&mut self, pos: SectionPos) -> Option<(Vec<u8>, Section)> {
        let blob = match self.saves.as_mut()?.load(pos) {
            Ok(blob) => blob?,
            Err(err) => {
                log::error!("loading section {:?}: {err}", pos.0);
                return None;
            }
        };
        let decoded = compress::decompress(&blob)
            .map_err(|e| e.to_string())
            .and_then(|raw| encode::decode(&raw, &self.reg).map_err(|e| e.to_string()));
        match decoded {
            Ok((section, meta)) if meta.gen_version < GEN_VERSION => {
                let version = section.version();
                let section = self.sunk(pos, section, meta.gen_version)?;
                // (Most are as they were.)
                let blob = if section.version() == version {
                    blob
                } else {
                    self.sunk_blob(&section)
                };
                Some((blob, section))
            }
            Ok((section, _)) => Some((blob, section)),
            Err(err) => {
                log::error!("decoding saved section {:?}: {err}", pos.0);
                // The generator's takes its place, and may be saved over
                // it: keep what was there.
                let name = format!("unreadable.{}.{}.{}.bin", pos.0.x, pos.0.y, pos.0.z);
                let saves = self.saves.as_mut().expect("loaded from");
                if let Err(err) = saves.set_aside(&name, &blob) {
                    log::error!("keeping {name}: {err}");
                }
                None
            }
        }
    }

    /// The compressed blob of a loaded section.
    pub(crate) fn blob(&self, pos: SectionPos) -> Vec<u8> {
        pack(&self.reg, self.world.section(pos), self.meta(pos))
    }

    /// What's saved and sent of section `pos` besides what's in it.
    pub(crate) fn meta(&self, pos: SectionPos) -> SectionMeta {
        SectionMeta {
            gen_version: GEN_VERSION,
            pristine: !self.modified.contains(&pos),
        }
    }

    /// The lowest and highest sections of a slab that players have changed,
    /// in this run or one before (found in the saves' region headers), if
    /// any.
    pub(crate) fn built(&mut self, col: Slab) -> Option<(i32, i32)> {
        if let Some(&range) = self.built.get(&col) {
            return range;
        }
        let (layer, at) = col;
        let (mut range, mut old) = (None, None);
        // (Those saved are found there: no need to go through all.)
        let changed = match self.saves {
            Some(_) => &self.unsaved,
            None => &self.modified,
        };
        for p in changed.iter().filter(|&&p| slab(p) == col) {
            range = wider(range, p.0.y);
        }
        if let Some(saves) = self.saves.as_mut() {
            let (from, to) = layer.span();
            match saves.saved_range(at.x, at.y, from, to) {
                Ok(saved) => {
                    old = saved;
                    for y in saved.into_iter().flat_map(|(lo, hi)| [lo, hi]) {
                        range = wider(range, y);
                    }
                }
                Err(err) => log::error!("finding column ({}, {}) in saves: {err}", at.x, at.y),
            }
        }
        self.built.insert(col, range);
        if let Some(saved) = old {
            self.settle_old(col, saved);
        }
        self.built.get(&col).copied().flatten()
    }

    /// `section` has been changed: its slab reaches at least there.
    pub(crate) fn note_built(&mut self, section: SectionPos) {
        if let Some(range) = self.built.get_mut(&slab(section)) {
            *range = wider(*range, section.0.y);
        }
        *self.changes.entry(slab(section)).or_default() += 1;
        self.fauna.changed(slab(section), self.ticks);
        self.far.changed(section, self.ticks);
    }

    /// Drop loaded sections no client is near, once they're safe to lose:
    /// unmodified (the generator makes them again) or saved.
    pub(crate) fn unload_far(&mut self) {
        // (One loaded again may count its versions anew.)
        self.blobs.clear();
        let can_save = self.saves.is_some();
        let near: Set<Slab> = self
            .clients
            .iter()
            .flat_map(|c| c.sent.keys().copied())
            .collect();
        // (Nor what's round constructs, or it would be made again at once.)
        let round: Set<SectionPos> = self.physics.sections().collect();
        let far: Vec<SectionPos> = self
            .loaded
            .iter()
            .copied()
            .filter(|p| !near.contains(&slab(*p)) && !round.contains(p))
            .filter(|p| !self.modified.contains(p) || (can_save && !self.unsaved.contains(p)))
            .collect();
        let mut waste = Vec::new();
        for pos in &far {
            self.loaded.remove(pos);
            waste.extend(self.world.remove_section(*pos));
            self.flow.came_or_went(*pos);
        }
        if let Some(ahead) = &self.ahead {
            ahead.discard(waste);
        }
        if !far.is_empty() {
            log::debug!("unloaded {} sections", far.len());
        }
    }

    /// Forget what's been found out about land far from everyone, some of it
    /// each `turn`: it's found out again when someone comes back. (Without
    /// this it'd be kept for all the land anyone's ever been over.)
    pub(crate) fn forget_far(&mut self, turn: usize) {
        // By squares of 16 sections, more than anyone's sent of any side.
        let square = |at: IVec2| at.div_euclid(IVec2::splat(16));
        let mut near: Set<IVec2> = Set::default();
        for pos in self.clients.iter().filter_map(|c| c.pos) {
            let at = square(SectionPos::containing(pos.floor().as_i64vec3()).0.xz());
            for z in -1..=1 {
                near.extend((-1..=1).map(|x| at + IVec2::new(x, z)));
            }
        }
        let is_near = |at: IVec2| near.contains(&square(at));
        self.columns.sift(turn, |col| is_near(col.1));
        self.built.sift(turn, |col| is_near(col.1));
        self.shown.sift(turn, |col| is_near(col.1));

        // Wires go all together, or those left would have the others looked
        // at again. Ones that players changed stay: what's built goes on
        // working with nobody there.
        let stays = |s: &Self, p: &SectionPos| is_near(p.0.xz()) || s.loaded.contains(p);
        let mut looked_at: Set<SectionPos> = Set::default();
        for pos in self.grid.some(turn) {
            if looked_at.contains(&pos) || stays(self, &pos) {
                continue;
            }
            let Some(all) = self.grid.along_with(pos) else {
                continue;
            };
            looked_at.extend(&all);
            let wired = !self.grid.is_bare(pos);
            if !wired
                || !all
                    .iter()
                    .any(|p| stays(self, p) || self.modified.contains(p))
            {
                self.grid.forget(&all);
            }
        }
    }

    /// Surface section range of a column, cached.
    pub(crate) fn bounds(&mut self, col: Slab) -> (i32, i32) {
        if let Some(&bounds) = self.columns.get(&col) {
            return bounds;
        }
        let bounds = self.wg.layer_bounds(col.0, col.1.x, col.1.y);
        self.columns.insert(col, bounds);
        bounds
    }

    /// The sections of a storey of the deep that have something to show as
    /// they're generated, cached.
    pub(crate) fn shown(&mut self, col: Slab) -> Mask {
        if let Some(&shown) = self.shown.get(&col) {
            return shown;
        }
        let shown = self.wg.deep_shown(col.0, col.1.x, col.1.y);
        self.shown.insert(col, shown);
        shown
    }
}

/// Every section whose bricks could overlap `b`.
pub(crate) fn sections_round(b: WorldBox) -> impl Iterator<Item = SectionPos> {
    sections_in(section_range(b))
}

/// The first and last of those.
pub(crate) fn section_range(b: WorldBox) -> (IVec3, IVec3) {
    let s = SECTION_SIZE as i64;
    let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
    let lo = ((b.min - reach).div_euclid(I64Vec3::splat(s)) + 1).as_ivec3();
    let hi = (b.max - 1).div_euclid(I64Vec3::splat(s)).as_ivec3();
    (lo, hi)
}

pub(crate) fn sections_in((lo, hi): (IVec3, IVec3)) -> impl Iterator<Item = SectionPos> {
    (lo.z..=hi.z).flat_map(move |z| {
        (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| SectionPos(IVec3::new(x, y, z))))
    })
}

/// `range` (lowest and highest), widened to take in `y`.
pub(crate) fn wider(range: Option<(i32, i32)>, y: i32) -> Option<(i32, i32)> {
    Some(range.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))))
}
