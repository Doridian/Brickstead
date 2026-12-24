//! Copying in creative worlds: setting down a vehicle (or anything else
//! that's one thing) that a player has copied, and cutting one away.

use glam::{DVec3, I64Vec3};
use superbrick_common::craft::{self, Craft, MAX_VEHICLE_SIZE};
use superbrick_common::lattice::UNITS_PER_BRICK;
use superbrick_common::protocol::ServerMsg;
use superbrick_common::world::Brick;

use crate::landing::SETTLE_REACH;
use crate::{Server, TICK_HZ};

/// Ticks between one thing a player sets down and their next: each is a new
/// body, and told to everybody.
const BETWEEN: u64 = TICK_HZ as u64 / 3;
/// How far up it may go to be clear of what's there, in bricks: not so far
/// that whoever set it down doesn't see where it went.
const LIFTS: i64 = 12;

impl Server {
    /// Whether client `i` may cut and paste here: they're told if not.
    fn may_copy(&mut self, i: usize) -> bool {
        let creative = !self.rules.survival();
        if !creative {
            let msg = "only creative worlds have copying".to_owned();
            self.clients[i].send(ServerMsg::Chat(msg));
        }
        creative && self.alive(i)
    }

    /// Client `i` cuts construct `id`: it's gone.
    pub(crate) fn cut(&mut self, i: usize, id: u32) {
        let (Some(eye), true) = (self.clients[i].pos, self.may_copy(i)) else {
            return;
        };
        let Some(k) = self.constructs.iter().position(|c| c.id == id) else {
            return;
        };
        let c = &self.constructs[k];
        if c.ride.is_some() || c.rotor.is_some() || self.distance_to(c.body, eye) > SETTLE_REACH {
            return;
        }
        self.take_berth(k);
        let c = self.constructs.remove(k);
        self.physics.remove_body(c.body);
        self.constructs_unsaved = true;
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone { id, landed: None });
        }
    }

    /// Client `i` sets down `craft`, loose, where it says its bricks are or
    /// as far over that as there's room.
    pub(crate) fn paste(&mut self, i: usize, craft: &Craft) {
        let (Some(eye), true) = (self.clients[i].pos, self.may_copy(i)) else {
            return;
        };
        if (self.clients[i].pasted).is_some_and(|t| self.ticks < t + BETWEEN) {
            return;
        }
        self.clients[i].pasted = Some(self.ticks);
        let sound = craft.sound(&self.reg);
        let near = |(bricks, _): &(Vec<Brick>, _)| {
            craft::around(&self.reg, bricks).is_some_and(|b| {
                let middle = ((b.min + b.max) / 2).as_dvec3();
                middle.distance(eye) < SETTLE_REACH + MAX_VEHICLE_SIZE as f64 / 2.0
            })
        };
        let Some((bricks, cables)) = sound.filter(near) else {
            let msg = "that can't be set down here".to_owned();
            self.clients[i].send(ServerMsg::Chat(msg));
            return;
        };
        let Some(up) = self.clear_over(&bricks) else {
            let msg = "there's no room to set that down here".to_owned();
            self.clients[i].send(ServerMsg::Chat(msg));
            return;
        };
        let bricks = (bricks.iter())
            .map(|b| Brick {
                pos: b.pos + up,
                ..*b
            })
            .collect();
        let cables = (cables.iter())
            .map(|c| c.moved(|p| p + up, |d| d))
            .collect();
        self.add_construct(bricks, cables, Default::default(), None);
    }

    /// How far up `bricks` have to go to be in nothing: not the world's
    /// bricks, nor where another loose thing is.
    fn clear_over(&mut self, bricks: &[Brick]) -> Option<I64Vec3> {
        let bounds = self.around(bricks);
        self.load_around(bounds);
        let loose: Vec<(DVec3, DVec3)> = (self.constructs.iter())
            .map(|c| self.physics.bounds(c.body))
            .map(|b| (b.min.as_dvec3(), b.max.as_dvec3()))
            .collect();
        (0..=LIFTS)
            .map(|n| I64Vec3::Y * n * UNITS_PER_BRICK as i64)
            .find(|&up| {
                let (lo, hi) = ((bounds.min + up).as_dvec3(), (bounds.max + up).as_dvec3());
                let hit = |&(a, b): &(DVec3, DVec3)| a.cmplt(hi).all() && b.cmpgt(lo).all();
                if loose.iter().any(hit) {
                    return false;
                }
                bricks.iter().all(|b| {
                    let b = Brick {
                        pos: b.pos + up,
                        ..*b
                    };
                    self.load_around(self.reach(&b));
                    !self.in_the_way(&b)
                })
            })
    }
}
