//! Whose turn it is to be meshed. Beside running water or a blinking lamp
//! there's always something to mesh again, and with few cores that's more
//! than they can do: all else must get its turn all the same.

use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::Map;

use super::Terrain;

/// About how much of the land that's sent is meshed: not its edge.
const MESHED: f32 = 0.7;
/// How much of the time all takes to load goes into what's far off.
const FAR: f32 = 0.2;

pub(super) struct Turns {
    /// How many times sections have been picked to be meshed.
    round: u32,
    /// The round each section was last shown in.
    shown: Map<SectionPos, u32>,
    /// Of the sections left waiting in the last round, the longest ago one
    /// was shown (0 for never; `MAX` with none waiting).
    oldest: u32,
}

impl Default for Turns {
    fn default() -> Self {
        Self {
            round: 0,
            shown: Map::default(),
            oldest: u32::MAX,
        }
    }
}

impl Turns {
    fn last(&self, pos: SectionPos) -> u32 {
        self.shown.get(&pos).copied().unwrap_or(0)
    }

    pub fn next_round(&mut self) {
        self.round += 1;
    }

    /// What `pos` goes by before how near it is: every other round it's how
    /// long ago it was shown, or what's near and always changing would be
    /// all that's ever meshed.
    pub fn rank(&self, pos: SectionPos) -> u32 {
        match self.round.is_multiple_of(2) {
            true => self.last(pos),
            false => 0,
        }
    }

    pub fn left_waiting(&mut self, left: &[SectionPos]) {
        let oldest = left.iter().map(|&p| self.last(p)).min();
        self.oldest = oldest.unwrap_or(u32::MAX);
    }

    /// Land has come that hasn't been shown.
    pub fn arrived(&mut self) {
        self.oldest = 0;
    }

    pub fn showed(&mut self, pos: SectionPos) {
        self.shown.insert(pos, self.round);
    }

    pub fn forget(&mut self, gone: impl Fn(&SectionPos) -> bool) {
        self.shown.retain(|p, _| !gone(p));
    }
}

impl Terrain {
    /// How many more sections may be meshed now. While there's land or far
    /// terrain to make, that takes at most half of what's done at once.
    pub(super) fn room_to_mesh(&self) -> usize {
        let cap = self.jobs.capacity();
        let most = match self.incoming.is_empty() && self.lod_queue.is_empty() {
            true => cap,
            false => cap.div_ceil(2),
        };
        let free = cap.saturating_sub(self.jobs.in_flight());
        free.min(most.saturating_sub(self.meshing.len()))
    }

    /// The round of meshing it's at, for `is_shown`.
    pub fn round(&self) -> u32 {
        self.turns.round
    }

    /// How much of what there is to load on coming into a world has been, 0 to
    /// 1, for a bar that shows it.
    pub fn along(&self) -> f32 {
        self.along
    }

    pub(super) fn so_far(&self) -> f32 {
        let reach = crate::lod::reach();
        let across = || -reach..=reach;
        let columns = across()
            .flat_map(|x| across().map(move |z| x * x + z * z))
            .filter(|&d| d <= reach * reach)
            .count();
        let come = self.columns.len() as f32 / columns as f32;
        // Each section's to be made and then meshed, but for those at the edge.
        let known = self.known.len();
        let near = known + self.loading.len() + self.incoming.len();
        let made = (known + self.meshed.len()) as f32 / ((1.0 + MESHED) * near.max(1) as f32);
        let left = self.lod_queue.len() + self.lod_meshing.len();
        let far = 1.0 - left as f32 / self.lod_wanted.len().max(1) as f32;
        (1.0 - FAR) * come.min(1.0) * made.min(1.0) + FAR * far.max(0.0)
    }

    /// Whether all that's come has been made and shown, and shown again
    /// since round `since` if it had changed (0: shown at all). Unlike
    /// `is_idle`, that comes true where something changes all the time.
    pub fn is_shown(&self, since: u32) -> bool {
        !self.columns.is_empty()
            && self.incoming.is_empty()
            && self.loading.is_empty()
            && self.lod_queue.is_empty()
            && self.lod_meshing.is_empty()
            && self.constructs.values().all(|c| c.shown)
            && self.turns.oldest > since
            && self.meshing.iter().all(|&p| self.turns.last(p) > since)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use brickstead_common::layer::Layer;
    use brickstead_common::protocol::{SectionData, ServerMsg};
    use brickstead_worldgen::GEN_VERSION;
    use glam::{DVec3, IVec3};
    use web_time::Instant;

    use super::*;
    use crate::jobs::Jobs;

    /// Someone comes where all they see changes in every frame, on a machine
    /// with two cores to spare.
    #[test]
    fn all_land_is_shown_beside_what_never_stops_changing() {
        let mut t = Terrain::new(1);
        t.jobs = Jobs::with_workers(t.ctx.clone(), 2);
        let ground = t.ctx.wg.surface_height(5, 5);
        let cam = DVec3::new(5.0, ground as f64, 5.0);
        let mid = SectionPos::containing(cam.as_i64vec3()).0;
        for d in (-2..=2).flat_map(|z| (-2..=2).map(move |x| IVec3::new(x, 0, z))) {
            let at = mid + d;
            let top = ServerMsg::Column {
                x: at.x,
                z: at.z,
                top: at.y + 1,
                layer: Layer::of(at.y),
                buried: 0,
            };
            t.handle(top, &mut |_| {});
            for y in -1..=1 {
                let section = ServerMsg::Section {
                    pos: SectionPos(at + IVec3::Y * y),
                    data: SectionData::Pristine {
                        gen_version: GEN_VERSION,
                    },
                };
                t.handle(section, &mut |_| {});
            }
        }
        // Once all of it's there, and then once it's all been shown again.
        for again in [false, true] {
            let since = if again { t.round() } else { 0 };
            let start = Instant::now();
            let mut along = t.along();
            while {
                t.update(cam, |_| {});
                assert!((along..=1.0).contains(&t.along()));
                along = t.along();
                // (There's a lot of it, and it's slow to make in a test.)
                t.lod_queue.clear();
                !t.is_shown(since)
            } {
                for p in t.meshed.clone() {
                    t.relight(p);
                }
                // (Seconds, unless the machine's very busy. Without its
                // turns it takes for ever.)
                assert!(
                    start.elapsed() < Duration::from_secs(600),
                    "again {again}: {} sections never came",
                    t.incoming.len() + t.loading.len()
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(!t.is_idle(), "it goes on changing");
        }
    }
}
