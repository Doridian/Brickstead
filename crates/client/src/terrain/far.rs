//! Far terrain, and the columns it stands in for.

use super::*;

/// How far (in columns) the camera goes past its column before far
/// terrain is chosen for the next.
const LOD_SLACK: f64 = 0.25;
/// How much nearer (units) than the server starts sending a layer at it's
/// taken to be here.
const DETAIL_MARGIN: f64 = 300.0;

impl Terrain {
    /// The layers drawn in full detail round the camera, rather than all
    /// as far terrain.
    pub fn detail(&self) -> &[Layer] {
        &self.detail
    }

    /// The columns all of whose bricks are here and shown.
    pub fn whole(&self) -> &Set<Slab> {
        &self.whole
    }

    /// See which columns have become `whole` since last time. They stay it,
    /// whatever's meshed again later.
    pub(super) fn update_whole(&mut self) {
        let new: Vec<Slab> = (self.columns.keys())
            // (There's no far terrain of the deep to stand in for it.)
            .filter(|c| !c.0.is_deep() && !self.whole.contains(c))
            .copied()
            .collect();
        if new.is_empty() {
            return;
        }
        // Columns with some still on the way, and with some to be meshed.
        // (Not those that can't be: the lowest have nothing under them.)
        let on_the_way: Set<Slab> = (self.incoming.iter().map(|(p, _)| p))
            .chain(&self.loading)
            .map(|p| column(*p))
            .collect();
        let here = |&(layer, at): &Slab| {
            let around = (-1..=1).flat_map(|z| (-1..=1).map(move |x| IVec2::new(x, z)));
            // (All of a column is sent at once, its top last.)
            around.map(|d| (layer, at + d)).all(|c| {
                let top = self.columns.get(&c);
                !on_the_way.contains(&c)
                    && top.is_some_and(|&y| {
                        y < layer.span().0
                            || self
                                .known
                                .contains(&SectionPos(IVec3::new(c.1.x, y, c.1.y)))
                    })
            })
        };
        let mut new: Set<Slab> = new.into_iter().filter(here).collect();
        if new.is_empty() {
            return;
        }
        // (One that's being meshed again has its old mesh up: where water
        // runs, that's all the time.)
        let shown = |p: &SectionPos| self.meshed.contains(p) || self.extents.contains_key(p);
        let held = (self.holds.iter()).flat_map(|h| h.stash.iter().filter_map(|e| e.section()));
        for p in (self.meshing.iter().copied().filter(|p| !shown(p))).chain(held) {
            new.remove(&column(p));
        }
        for p in self.unmeshed.iter().filter(|p| !shown(p)) {
            if new.contains(&column(*p)) && self.ready(*p) {
                new.remove(&column(*p));
            }
        }
        self.whole.extend(new);
    }

    /// Choose far-terrain nodes for the camera's column, build missing ones
    /// with whatever job capacity sections left, and once the new set is
    /// complete swap it in for the old all at once (so nothing flickers
    /// out meanwhile, and old and new never overlap).
    pub(super) fn update_lod(&mut self, cam: DVec3, emit: &mut impl FnMut(TerrainEvent)) {
        let s = SectionPos::containing(cam.floor().as_i64vec3()).0;
        let mut centre = IVec2::new(s.x, s.z);
        // Kept until the camera is a little way past its column, so one
        // going back and forth over the edge doesn't swap sets each time.
        if let Some(&(c, ..)) = self.lod_centre.as_ref() {
            let p = glam::DVec2::new(cam.x, cam.z) / SECTION_SIZE as f64;
            let lo = c.as_dvec2() - LOD_SLACK;
            let hi = c.as_dvec2() + 1.0 + LOD_SLACK;
            if p.cmpge(lo).all() && p.cmplt(hi).all() {
                centre = c;
            }
        }
        // A layer has full detail (in the middle) as long as it's surely
        // been sent, a little nearer than the server starts at.
        // (Either changes a bit further on the way out than on the way in,
        // so hovering there doesn't swap sets over and over.)
        let (was_detail, was_shown) = match &self.lod_centre {
            Some((_, detail, shown)) => (&detail[..], &shown[..]),
            None => Default::default(),
        };
        let height = brickstead_server::STREAM_HEIGHT;
        let detail: Detail = Layer::near(cam.y, height)
            .filter(|l| {
                let slack = if was_detail.contains(l) {
                    DETAIL_MARGIN / 2.0
                } else {
                    0.0
                };
                l.distance(cam.y) < l.within(cam.y, height) - DETAIL_MARGIN + slack
            })
            .collect();
        let shown: Detail = lod::layers(cam.y)
            .filter(|l| {
                l.changes_seen_from(cam.y)
                    || was_shown.contains(l)
                        && [-DETAIL_MARGIN, DETAIL_MARGIN]
                            .iter()
                            .any(|d| l.changes_seen_from(cam.y + d))
            })
            .collect();
        let now = (centre, detail, shown);
        if self.lod_centre.as_ref() != Some(&now) || self.builds.take_new() {
            self.detail = now.1.clone();
            self.lod_wanted = (now.2.iter())
                .flat_map(|&l| self.builds.select(l, cam))
                .collect();
            self.lod_centre = Some(now);
            let mut queue: Vec<LodKey> = self
                .lod_wanted
                .iter()
                .copied()
                .filter(|k| !self.lod_shown.contains(k) && !self.lod_meshing.contains(k))
                .collect();
            let p = glam::DVec2::new(cam.x, cam.z) / SECTION_SIZE as f64;
            queue.sort_by(|a, b| b.distance_to(p).total_cmp(&a.distance_to(p)));
            self.lod_queue = queue;
            let wanted = &self.lod_wanted;
            self.lod_ready.retain(|k, _| wanted.contains(k));
        }
        let cap = self.jobs.capacity();
        while self.jobs.in_flight() < cap {
            let Some(key) = self.lod_queue.pop() else {
                break;
            };
            self.lod_meshing.insert(key);
            self.builds.fresh(key);
            self.jobs.submit(Job::Lod(key, self.builds.of(key)));
        }
        self.remake_lods();
        let complete = self.lod_queue.is_empty()
            && !self.lod_meshing.iter().any(|k| self.lod_wanted.contains(k));
        // Where nothing's shown yet (come from far off, say) they needn't
        // wait for one another: the nearest come first. (One that has to
        // when it comes has to until the set is complete, as nothing's taken
        // away before. Looking at each every frame took up to 5 ms.)
        for key in std::mem::take(&mut self.lod_came) {
            if complete || self.lod_shown.iter().any(|s| s.overlaps(key)) {
                continue;
            }
            if let Some(mesh) = self.lod_ready.remove(&key) {
                self.lod_shown.insert(key);
                emit(TerrainEvent::UploadLod(key, mesh));
            }
        }
        if complete {
            for (key, mesh) in self.lod_ready.drain() {
                self.lod_shown.insert(key);
                emit(TerrainEvent::UploadLod(key, mesh));
            }
        }
        if complete && self.lod_shown.len() > self.lod_wanted.len() {
            let wanted = &self.lod_wanted;
            self.lod_shown.retain(|k| {
                let keep = wanted.contains(k);
                if !keep {
                    emit(TerrainEvent::RemoveLod(*k));
                }
                keep
            });
        }
    }

    /// Section `pos` looks like `shown` from afar, or if none as the seed has
    /// it.
    pub(super) fn seen_afar(&mut self, pos: SectionPos, shown: Option<Vec<u8>>) {
        self.builds.told(pos, shown);
        // (And what its lamps may light beside it.)
        let round = |far: i32| (-far..=far).flat_map(move |z| (-far..=far).map(move |x| (x, z)));
        let mut keys: Vec<LodKey> = (1..=lod::MAX_LEVEL)
            .flat_map(|level| {
                let far = (level <= lod::GLOW_LEVEL) as i32;
                round(far)
                    .map(move |(x, z)| LodKey::of(SectionPos(pos.0 + IVec3::new(x, 0, z)), level))
            })
            .collect();
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            if self.lod_shown.contains(&key)
                || self.lod_meshing.contains(&key)
                || self.lod_ready.contains_key(&key)
            {
                self.builds.outdated(key);
            }
        }
    }

    /// Have nodes made again whose builds have changed, a few at a time.
    fn remake_lods(&mut self) {
        let most = (self.jobs.capacity() / 4).max(1);
        while self.builds.remaking() < most && self.jobs.in_flight() < self.jobs.capacity() {
            let (shown, ready) = (&self.lod_shown, &self.lod_ready);
            let there = |k: &LodKey| shown.contains(k) || ready.contains_key(k);
            let Some(key) = self.builds.next(there, |k| self.lod_meshing.contains(k)) else {
                break;
            };
            self.jobs.submit(Job::Lod(key, self.builds.of(key)));
        }
    }

    /// Node `key` has been made again.
    pub(super) fn show_remade(
        &mut self,
        key: LodKey,
        mesh: LodMesh,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        if self.lod_shown.contains(&key) {
            emit(TerrainEvent::UploadLod(key, mesh));
        } else if let Some(ready) = self.lod_ready.get_mut(&key) {
            *ready = mesh;
        } else if self.lod_meshing.remove(&key) && self.lod_wanted.contains(&key) {
            // (Gone and wanted again meanwhile. The other's no newer.)
            self.lod_ready.insert(key, mesh);
            self.lod_came.push(key);
        }
    }
}
