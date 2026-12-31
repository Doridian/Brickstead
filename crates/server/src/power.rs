//! Power and logic in the world (`grid.rs`): finding the parts, and telling
//! players what's lit.

use brickstead_common::protocol::ServerMsg;
use glam::I64Vec3;

use crate::Server;
use crate::ahead::{self, Job};
use crate::grid;

impl Server {
    /// Look at a few more sections for their electrical parts, and tell
    /// everyone what went on or off.
    pub(crate) fn power(&mut self) {
        let most = (self.ahead.as_ref()).map_or(usize::MAX, |a| {
            a.room().saturating_sub(ahead::KEPT_FOR_WHOLE)
        });
        for pos in self.grid.next_wanted(grid::INDEX_PER_TICK.min(most)) {
            if self.loaded.contains(&pos) {
                self.grid.set(&self.reg, pos, self.world.section(pos));
            } else if let Some(s) = self.load_saved(pos) {
                self.modified.insert(pos);
                self.grid.set(&self.reg, pos, Some(&s));
                self.beams.look_at(pos);
            } else {
                if let Some(ahead) = &mut self.ahead {
                    ahead.ask(Job::Built(pos));
                    continue;
                }
                let built = self.wg.built(&self.reg, pos);
                self.grid.set(&self.reg, pos, Some(&built));
            }
        }
        self.sunshine();
        let changes = self
            .grid
            .update(self.day(), self.ticks.is_multiple_of(grid::GATE_TICKS));
        self.tend_beams(&changes);
        self.far
            .lamps_changed(&changes.lamps, &self.grid, self.ticks);
        if changes.is_empty() {
            return;
        }
        self.signals_unsaved |= !changes.pipes.is_empty() || !changes.batteries.is_empty();
        let arr = |v: &[I64Vec3]| v.iter().map(|p| p.to_array()).collect::<Vec<_>>();
        let msg = ServerMsg::Lit {
            reset: false,
            lamps_on: arr(&changes.lamps.0),
            lamps_off: arr(&changes.lamps.1),
            pipes: changes
                .pipes
                .iter()
                .map(|&(p, l)| (p.to_array(), l))
                .collect(),
            spins: changes
                .spins
                .iter()
                .map(|&(p, w)| (p.to_array(), w))
                .collect(),
            batteries: changes
                .batteries
                .iter()
                .map(|&(p, l)| (p.to_array(), l))
                .collect(),
            looks: changes
                .looks
                .iter()
                .map(|&(p, l)| (p.to_array(), l.0))
                .collect(),
        };
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
    }
}
