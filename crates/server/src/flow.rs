//! Water that flows back into holes, as in a sandbox game's infinite sea:
//! a gap below sea level next to water (beside it or above it) fills with
//! water after a moment, and the water then runs on into the gaps next to
//! that, sideways and down. Gaps are checked in cells one stud across and
//! a plate high, each filled with a 1×1 water plate. Only holes opened
//! where water was or next to it are checked, so dry rooms built below the
//! sea stay dry until they're breached.

use std::collections::VecDeque;

use glam::I64Vec3;
use superbrick_common::colour;
use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use superbrick_common::orientation::Orientation;
use superbrick_common::protocol::{EditOp, WireBrick};
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::BrickKind;
use superbrick_common::world::Brick;
use superbrick_common::worldgen::SEA_LEVEL;

use crate::Server;

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;
/// Ticks before a gap next to water fills: how fast water runs.
pub const FLOW_TICKS: u64 = 3;
/// Most cells checked per tick.
const FLOW_BUDGET: usize = 256;
/// Most cells waiting: a breach into a huge dry space floods it bit by bit.
const FLOW_MAX: usize = 100_000;

/// Cells waiting to be checked: when, and the cell's corner.
#[derive(Default)]
pub struct Flow {
    queue: VecDeque<(u64, I64Vec3)>,
}

impl Flow {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// The cells (corners) a box covers, below the sea.
fn cells(b: WorldBox) -> impl Iterator<Item = I64Vec3> {
    let lo = I64Vec3::new(
        b.min.x.div_euclid(STUD) * STUD,
        b.min.y.div_euclid(PLATE) * PLATE,
        b.min.z.div_euclid(STUD) * STUD,
    );
    let top = b.max.y.min(SEA_LEVEL);
    (lo.y..top).step_by(PLATE as usize).flat_map(move |y| {
        (lo.z..b.max.z).step_by(STUD as usize).flat_map(move |z| {
            (lo.x..b.max.x)
                .step_by(STUD as usize)
                .map(move |x| I64Vec3::new(x, y, z))
        })
    })
}

fn cell_box(c: I64Vec3) -> WorldBox {
    WorldBox {
        min: c,
        max: c + I64Vec3::new(STUD, PLATE, STUD),
    }
}

impl Server {
    /// `b` left the world (or will have by the time the cells are
    /// checked): water may flow into where it was.
    pub(crate) fn flow_into(&mut self, b: &Brick) {
        if self.flow.queue.len() >= FLOW_MAX {
            return;
        }
        let due = self.ticks + FLOW_TICKS;
        for bx in self.boxes_of(b) {
            if bx.min.y >= SEA_LEVEL {
                continue;
            }
            for c in cells(bx) {
                self.flow.queue.push_back((due, c));
            }
        }
    }

    /// Whether any water brick meets `region`.
    fn water_in(&self, region: WorldBox) -> bool {
        let mut wet = false;
        self.world.query(&self.reg, region, |_, o| {
            if wet || !colour::is_water(o.kind.colour) {
                return;
            }
            wet = self
                .boxes_of(&o)
                .iter()
                .any(|x| x.min.cmplt(region.max).all() && x.max.cmpgt(region.min).all());
        });
        wet
    }

    /// Fill the cells that are due, if they're still empty and next to
    /// water; the water then runs on from each filled cell.
    pub(crate) fn flow(&mut self) {
        let Some(plate) = self.reg.by_name("plate_1x1") else {
            return;
        };
        let mut budget = FLOW_BUDGET;
        while budget > 0
            && let Some(&(due, c)) = self.flow.queue.front()
            && due <= self.ticks
        {
            self.flow.queue.pop_front();
            budget -= 1;
            if c.y + PLATE > SEA_LEVEL {
                continue;
            }
            let water = Brick {
                kind: BrickKind {
                    shape: plate,
                    colour: colour::WATER,
                },
                pos: c,
                orient: Orientation::IDENTITY,
                flags: BrickFlags::NATURAL,
                state: 0,
            };
            let near = cell_box(c);
            self.load_around(WorldBox {
                min: near.min - I64Vec3::new(STUD, PLATE, STUD),
                max: near.max + I64Vec3::new(STUD, PLATE, STUD),
            });
            if !matches!(self.world.find_overlap(&self.reg, &water), Ok(None)) {
                continue;
            }
            // Water comes from beside or above, never up from below.
            let sources = [
                I64Vec3::new(STUD, 0, 0),
                I64Vec3::new(-STUD, 0, 0),
                I64Vec3::new(0, 0, STUD),
                I64Vec3::new(0, 0, -STUD),
                I64Vec3::new(0, PLATE, 0),
            ];
            let fed = sources.iter().any(|&d| self.water_in(cell_box(c + d)));
            if !fed {
                continue;
            }
            let Ok(r) = self.world.place(&self.reg, water) else {
                continue;
            };
            let (section, from_version) = self.touched(r.section);
            self.broadcast_edit(
                section,
                from_version,
                EditOp::Place(WireBrick::new(&water)),
                None,
            );
            self.wake_near(near);
            // On to the cells it can run into: sideways and down.
            let due = self.ticks + FLOW_TICKS;
            for d in &sources[..4] {
                self.flow.queue.push_back((due, c + *d));
            }
            self.flow
                .queue
                .push_back((due, c - I64Vec3::new(0, PLATE, 0)));
        }
    }
}
