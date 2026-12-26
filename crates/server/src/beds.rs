//! Beds (docs/survival.md §4): whoever dies gets up by the one they used
//! last, for as long as it stands.

use brickstead_common::goals::Feat;
use brickstead_common::lattice::WorldBox;
use brickstead_common::protocol::{Posture, ServerMsg, WireBrick};
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use crate::Server;

/// The room to stand in (units): how far to each side of the middle.
const HALF: f64 = 8.0;
/// How far beside a bed one gets up, from its edge (units).
const BESIDE: f64 = 12.0;

impl Server {
    /// Client `i` means to get up by the bed `w` from now on.
    pub(crate) fn rest(&mut self, i: usize, w: WireBrick) {
        let at = w.position();
        if !self.may_use(i, at) || self.bed_at(at).is_none() {
            return;
        }
        let Some(life) = self.life(i) else {
            return;
        };
        life.bed = Some(at.to_array());
        self.lives.unsaved = true;
        let line = "if you die, you'll get up by this bed";
        self.clients[i].send(ServerMsg::Chat(line.into()));
        self.did(i, Feat::Rested);
    }

    /// The bed whose corner is at `at`, if there's one.
    fn bed_at(&mut self, at: I64Vec3) -> Option<Brick> {
        let there = WorldBox {
            min: at,
            max: at + 1,
        };
        self.load_around(there);
        let mut bed = None;
        self.world.query(&self.reg, there, |_, b| {
            let is_bed = self.reg.get(b.kind.shape).is_some_and(|s| s.is_bed());
            if is_bed && b.pos == at {
                bed = Some(b);
            }
        });
        bed
    }

    /// Where client `i`'s eye is when they get up by their bed: on it, or
    /// beside it if there's no room. If there's none either, or the bed's
    /// gone, they're told so.
    pub(crate) fn by_their_bed(&mut self, i: usize) -> Option<DVec3> {
        let at = I64Vec3::from_array(self.life(i)?.bed?);
        let Some(bed) = self.bed_at(at) else {
            if let Some(life) = self.life(i) {
                life.bed = None;
            }
            self.lives.unsaved = true;
            self.clients[i].send(ServerMsg::Chat("your bed is gone".into()));
            return None;
        };
        let shape = self.reg.get(bed.kind.shape)?;
        // (What one lies on is the first of its boxes.)
        let on = shape.placed_boxes(bed.orient).next()?.to_world(bed.pos);
        let all = shape.placed_bounds(bed.orient).to_world(bed.pos);
        let (lo, hi) = (all.min.as_dvec3(), all.max.as_dvec3());
        let mid = (lo + hi) / 2.0;
        let out = (hi - lo) / 2.0 + BESIDE;
        let beside = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z]
            .map(|d| (mid + d * out).with_y(lo.y))
            .into_iter();
        let lying = mid.with_y(on.max.y as f64);
        let found = std::iter::once(lying)
            .chain(beside)
            .find(|&feet| self.room_to_stand(feet));
        if found.is_none() {
            let line = "there's no room to get up by your bed";
            self.clients[i].send(ServerMsg::Chat(line.into()));
        }
        found.map(|feet| feet + DVec3::Y * Posture::Standing.eye())
    }

    /// Whether nothing solid is where someone would stand at `feet`.
    fn room_to_stand(&mut self, feet: DVec3) -> bool {
        let body = body(feet, Posture::Standing.height());
        self.load_around(body);
        let mut free = true;
        self.world.query(&self.reg, body, |_, b| {
            let Some(shape) = self.reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                return;
            };
            free &= !(shape.placed_boxes(b.orient)).any(|o| o.to_world(b.pos).intersects(body));
        });
        free
    }
}

/// The room somebody `tall` takes with their feet at `feet`.
pub(crate) fn body(feet: DVec3, tall: f64) -> WorldBox {
    WorldBox {
        min: (feet - DVec3::new(HALF, 0.0, HALF)).ceil().as_i64vec3(),
        max: (feet + DVec3::new(HALF, tall, HALF)).floor().as_i64vec3(),
    }
}
