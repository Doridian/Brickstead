//! What solar panels see of the sky (§5.2). A panel's sky is looked at
//! when its section is, and again when something over it changes; for the
//! panels of a vehicle, every so often as it goes, and less often as it
//! stands (`parked.rs`).
//!
//! What players have changed, and what's loaded, is looked at here and
//! now. The rest is as generated, however far up: that's done on the
//! threads that make terrain ahead (`ahead.rs`), if there are any.

use std::collections::HashSet;

use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::Layer;
use brickstead_common::sunlight::{self, Point};
use glam::{DVec3, IVec2};

use crate::Server;
use crate::ahead::{Panels, Skywards};

/// Sections with something over panels that are looked through per tick, if
/// one's panels don't take more: a saved one has to be unpacked, which takes
/// some 0.1 ms, and a town has hundreds over its roofs as somebody comes.
const PER_TICK: usize = 24;
/// Ticks between looks at what's over a vehicle being driven.
const VEHICLE_TICKS: u64 = 30;

impl Server {
    pub(crate) fn sunshine(&mut self) {
        let mut looked = 0;
        while looked < PER_TICK {
            let Some((pos, points)) = self.grid.next_unseen() else {
                break;
            };
            let Some(n) = self.look_up(Panels::Section(pos), points) else {
                // Being looked at already, or no room: later.
                self.grid.look_up(pos);
                break;
            };
            looked += n.max(1);
        }
        if !self.ticks.is_multiple_of(VEHICLE_TICKS) {
            return;
        }
        for k in 0..self.constructs.len() {
            if self.constructs[k].ride.is_some() {
                self.look_up_aboard(k);
            }
        }
    }

    /// Look at what's over construct `k`'s panels.
    pub(crate) fn look_up_aboard(&mut self, k: usize) {
        let c = &self.constructs[k];
        let points = c.machine.as_ref().map(|m| m.skywards());
        let Some(mut points) = points.filter(|p| !p.is_empty()) else {
            return;
        };
        // Where they are now: on their side or upside down, they see
        // nothing.
        let (moved, turned) = self.physics.pose(c.body);
        let centre = c.centre.as_dvec3();
        let up = (turned * DVec3::Y).y > 0.2;
        for p in &mut points {
            let at = moved + turned * (p.at.as_dvec3() - centre);
            p.at = at.ceil().as_i64vec3();
            p.shaded = !up;
        }
        let id = c.id;
        self.look_up(Panels::Construct(id), points);
    }

    /// Find what's over `of`'s panels: at once (`seen`), or as soon as a
    /// thread has. Returns how many sections were looked through for it, or
    /// none if it can't be done now.
    fn look_up(&mut self, of: Panels, mut points: Vec<Point>) -> Option<usize> {
        if (self.ahead.as_ref()).is_some_and(|a| !a.has_room_for_sun(of)) {
            return None;
        }
        let skip = self.look_past_changes(&mut points);
        let looked = skip.len();
        if points.iter().all(|p| p.shaded) {
            self.seen(of, &points);
        } else if let Some(ahead) = &mut self.ahead {
            ahead.ask_sun(of, Skywards { points, skip });
        } else {
            self.wg.shade(&self.reg, &mut points, &skip);
            self.seen(of, &points);
        }
        Some(looked)
    }

    /// Mark those of `points` that something changed, or loaded, is over.
    /// Returns the sections looked at.
    fn look_past_changes(&mut self, points: &mut [Point]) -> HashSet<SectionPos> {
        let mut skip = HashSet::new();
        let Some(lowest) = points.iter().map(|p| p.at.y).min() else {
            return skip;
        };
        // As high as anyone's built over them, into the layer above too.
        let layer = Layer::of(lowest.div_euclid(SECTION_SIZE as i64) as i32);
        let from = sunlight::sections_over(points, i32::MAX).next();
        let Some(from) = from.map(|p| p.0.y) else {
            return skip;
        };
        let columns: HashSet<IVec2> = sunlight::sections_over(points, from)
            .map(|p| IVec2::new(p.0.x, p.0.z))
            .collect();
        let mut top = i32::MIN;
        for l in [layer, layer.above()] {
            for &at in &columns {
                top = top.max(self.built((l, at)).map_or(i32::MIN, |b| b.1));
            }
        }
        for pos in sunlight::sections_over(points, top) {
            if self.loaded.contains(&pos) {
                if let Some(s) = self.world.section(pos) {
                    sunlight::shade(&self.reg, pos, s, points);
                }
            } else if let Some(s) = self.load_saved(pos) {
                sunlight::shade(&self.reg, pos, &s, points);
            } else {
                continue;
            }
            skip.insert(pos);
        }
        skip
    }

    /// `points` are `of`'s panels, and what's over them.
    pub(crate) fn seen(&mut self, of: Panels, points: &[Point]) {
        match of {
            Panels::Section(pos) => self.grid.seen(pos, points),
            Panels::Construct(id) => {
                let c = self.constructs.iter_mut().find(|c| c.id == id);
                if let Some(m) = c.and_then(|c| c.machine.as_mut()) {
                    m.shade(points);
                }
            }
        }
    }
}
