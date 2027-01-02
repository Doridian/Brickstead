//! How the sections that players have changed look from afar, as the server
//! says, and which of far terrain's nodes are to be made again with that.

use std::sync::Arc;
use std::time::Duration;

use brickstead_common::far::PLOT;
use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::Layer;
use brickstead_common::quick::{Map, Set};
use glam::{DVec3, IVec2};
use web_time::Instant;

use crate::lod::{self, LodKey};

/// How long a node waits for more to change in it before it's made again:
/// much comes at once.
const WAIT: Duration = Duration::from_millis(400);

/// Packed, as they came (`far::Shown`): unpacked, one takes half a megabyte.
type Sections = Map<SectionPos, Arc<[u8]>>;

#[derive(Default)]
pub(super) struct Builds {
    /// By layer and square of [`PLOT`] columns, as they're forgotten.
    all: Map<(Layer, IVec2), Sections>,
    /// The nodes there are with anything in them, of layers that have nothing
    /// else.
    alone: Set<LodKey>,
    /// Whether there are more of those since `take_new`.
    new: bool,
    /// Nodes to be made again, and since when.
    old: Map<LodKey, Instant>,
    remaking: Set<LodKey>,
}

/// Whether the seed has nothing in `layer`.
fn is_empty(layer: Layer) -> bool {
    matches!(layer, Layer::Air | Layer::Rim)
}

impl Builds {
    pub fn told(&mut self, pos: SectionPos, shown: Option<Vec<u8>>) {
        let layer = Layer::of(pos.0.y);
        let plot = IVec2::new(pos.0.x, pos.0.z).div_euclid(IVec2::splat(PLOT));
        let here = self.all.entry((layer, plot)).or_default();
        let Some(shown) = shown else {
            here.remove(&pos);
            return;
        };
        here.insert(pos, shown.into());
        if is_empty(layer) {
            for level in 1..=lod::MAX_LEVEL {
                self.new |= self.alone.insert(LodKey::of(pos, level));
            }
        }
    }

    /// How many sections there are, and how many bytes they take.
    pub fn size(&self) -> (usize, usize) {
        let all = || self.all.values().flat_map(|s| s.values());
        (all().count(), all().map(|data| data.len()).sum())
    }

    pub fn forget(&mut self, plot: (Layer, IVec2)) {
        self.all.remove(&plot);
        if is_empty(plot.0) {
            let left = self.all.iter().filter(|(k, _)| is_empty(k.0));
            self.alone = left
                .flat_map(|(_, s)| s.keys())
                .flat_map(|&p| (1..=lod::MAX_LEVEL).map(move |l| LodKey::of(p, l)))
                .collect();
        }
    }

    pub fn take_new(&mut self) -> bool {
        std::mem::take(&mut self.new)
    }

    /// The nodes of `layer` to draw round `cam`.
    pub fn select(&self, layer: Layer, cam: DVec3) -> Vec<LodKey> {
        if !is_empty(layer) {
            return lod::select(layer, cam);
        }
        if !self.alone.iter().any(|k| k.layer == layer) {
            return Vec::new();
        }
        let all = lod::select(layer, cam).into_iter();
        all.flat_map(|k| (0..lod::PARTS).map(move |part| LodKey { part, ..k }))
            .filter(|k| self.alone.contains(k))
            .collect()
    }

    /// What's changed in node `key`, and right beside it if lamps there may
    /// light some of it.
    pub fn of(&self, key: LodKey) -> Vec<(SectionPos, Arc<[u8]>)> {
        let span = key.span();
        let from = IVec2::new(key.x, key.z) * span;
        let plot = |at: IVec2| at.div_euclid(IVec2::splat(PLOT));
        let beside = (key.level <= lod::GLOW_LEVEL) as i32;
        let (lo, hi) = (from - beside, from + span - 1 + beside);
        let near =
            |p: &SectionPos| (lo.x..=hi.x).contains(&p.0.x) && (lo.y..=hi.y).contains(&p.0.z);
        let (lo, hi) = (plot(lo), plot(hi));
        let plots = (lo.y..=hi.y).flat_map(|z| (lo.x..=hi.x).map(move |x| IVec2::new(x, z)));
        plots
            .filter_map(|at| self.all.get(&(key.layer, at)))
            .flatten()
            .filter(|(p, _)| LodKey::of(**p, key.level) == key || beside > 0 && near(p))
            .map(|(p, data)| (*p, data.clone()))
            .collect()
    }

    /// Something has changed in node `key`.
    pub fn outdated(&mut self, key: LodKey) {
        self.old.entry(key).or_insert_with(Instant::now);
    }

    /// Node `key` is being made, with all there is.
    pub fn fresh(&mut self, key: LodKey) {
        self.old.remove(&key);
    }

    pub fn remaking(&self) -> usize {
        self.remaking.len()
    }

    /// A node to make again, of those that are `there`, and not just being
    /// made.
    pub fn next(
        &mut self,
        there: impl Fn(&LodKey) -> bool,
        made: impl Fn(&LodKey) -> bool,
    ) -> Option<LodKey> {
        self.old.retain(|k, _| there(k) || made(k));
        let ready = |k: &LodKey| !made(k) && !self.remaking.contains(k);
        let (&key, _) = (self.old.iter())
            .filter(|(k, since)| since.elapsed() > WAIT && ready(k))
            .min_by_key(|(k, since)| (k.level, **since))?;
        self.old.remove(&key);
        self.remaking.insert(key);
        Some(key)
    }

    /// Node `key` has been made: whether that was again.
    pub fn remade(&mut self, key: LodKey) -> bool {
        self.remaking.remove(&key)
    }
}
