//! Loose things (vehicles, or anything else that's one thing): cutting one
//! away in creative worlds, and what a job needs to set one down.

use brickstead_common::cable::Cable;
use brickstead_common::lattice::UNITS_PER_BRICK;
use brickstead_common::power::Roles;
use brickstead_common::protocol::ServerMsg;
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use crate::landing::SETTLE_REACH;
use crate::{Server, TICK_HZ};

/// Ticks between one thing a player sets down and their next: each is a new
/// body, and told to everybody.
pub(crate) const BETWEEN: u64 = TICK_HZ as u64 / 3;
/// How far up it may go to be clear of what's there, in bricks: not so far
/// that whoever set it down doesn't see where it went.
const LIFTS: i64 = 12;
/// The same in units.
pub(crate) const HIGHEST: i64 = LIFTS * UNITS_PER_BRICK as i64;

impl Server {
    /// Whether client `i` may cut here: they're told if not.
    fn may_copy(&mut self, i: usize) -> bool {
        let creative = !self.survives(i);
        if !creative {
            let msg = "copying is for creative mode".to_owned();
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
        self.do_away_with(k);
    }

    /// Do away with construct `k`.
    pub(crate) fn do_away_with(&mut self, k: usize) {
        self.take_berth(k);
        let c = self.constructs.remove(k);
        self.take_away(&c);
        self.constructs_unsaved = true;
    }

    /// Have `bricks` with their `cables` be a loose thing, `up` from where
    /// they are, its batteries as `full` (0 to 1): its bricks then, and its
    /// number.
    pub(crate) fn set_loose(
        &mut self,
        bricks: &[Brick],
        cables: &[Cable],
        up: I64Vec3,
        full: f32,
    ) -> (Vec<Brick>, u32) {
        let bricks: Vec<Brick> = (bricks.iter())
            .map(|b| Brick {
                pos: b.pos + up,
                ..*b
            })
            .collect();
        let cables = (cables.iter())
            .map(|c| c.moved(|p| p + up, |d| d))
            .collect();
        let roles = Roles::new(&self.reg);
        let fills = (bricks.iter())
            .filter(|b| roles.is_battery(b.kind.shape))
            .map(|b| (b.pos, full))
            .collect();
        let k = self.add_construct(bricks.clone(), cables, fills, None);
        (bricks, self.constructs[k].id)
    }

    /// How far up `bricks` have to go to be in nothing: not the world's
    /// bricks, nor where another loose thing is.
    pub(crate) fn clear_over(&mut self, bricks: &[Brick]) -> Option<I64Vec3> {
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
