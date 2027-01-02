//! How lava that lies on something goes on: it's thick, so it gathers no speed
//! (as water does, `running.rs`) and never thins out to a film. It creeps:
//!
//! - It only comes on to dry ground where it has piled up (`FRONT`), and down
//!   a step leaves some of it behind (`STAYS`). So it goes down a slope as a
//!   tongue with a front as thick as that, and as fast as more comes after it;
//!   what comes to rest there is thick enough to be seen, and to be rock.
//! - How much of it goes on is told to clients as how fast it runs, as they
//!   draw it hotter for that.
//! - Where there's lava beside it, it levels out as anything does, so what's
//!   poured into a hollow comes to lie flat in it.

use brickstead_common::water::CELL;

use super::cells::Held;
use super::running::WHOLE;
use super::{BESIDE, Cell, Running};

/// Less than this (steps) doesn't come on to dry ground on a level with it.
const FRONT: i64 = 40;
/// And this much stays where it goes down a step.
const STAYS: i64 = 32;
/// How much of the rest (of 256) goes a round, and of a difference to the lava
/// beside.
const GOES: i64 = 130;
const EVENS: i64 = 51;

impl Running<'_> {
    /// Have what's in `c`, `mine`, on something that holds it up, creep on for
    /// a round. Returns whether any moved.
    pub(super) fn creep(&mut self, c: Cell, mine: Held) -> bool {
        let (a, natural, fluid) = mine;
        // Where it can go: how high that's filled, whether it's down a step,
        // and whether the land's own takes it in.
        let mut lower = [((0, 0, 0), 0, false, false); 4];
        let mut n = 0;
        for (dx, dz) in BESIDE {
            let to = (c.0 + dx, c.1, c.2 + dz);
            if self.shut((c, mine), to) {
                continue;
            }
            let (h, lands, _) = self.held(to);
            let under = (to.0, to.1 - 1, to.2);
            let (b, under_lands, f) = self.held(under);
            let full = b >= CELL && f == fluid;
            let sea = lands || h == 0 && full && under_lands;
            if natural && sea {
                continue;
            }
            let down = !sea && !self.cells.stops(self.land, under);
            lower[n] = (to, if down { 0 } else { h }, down, sea);
            n += 1;
        }
        // (Down first, then the lowest.)
        lower[..n].sort_by_key(|&(_, h, down, _)| (!down, h));
        let mut left = a;
        let mut way = [0; 2];
        for &(to, h, down, sea) in &lower[..n] {
            let here = if natural { a } else { left };
            let goes = match (down, h) {
                (true, _) if here > STAYS => ((here - STAYS) * GOES / 256).max(1),
                (false, 0) if here >= FRONT => (here * EVENS / 256).max(1),
                (false, 1..) if h + 1 < here => ((here - h) * EVENS / 256).max(1),
                _ => continue,
            };
            let goes = if sea {
                goes
            } else {
                let h = self.held(to).0;
                let goes = goes.min(CELL - h);
                self.hold(to, h + goes, fluid);
                goes
            };
            left -= goes;
            way = [way[0] + goes * (to.0 - c.0), way[1] + goes * (to.2 - c.2)];
        }
        let moved = left != a;
        if !natural {
            let speed = way.map(|v| (v * WHOLE / a) as i16);
            self.cells.set_speed(self.land, c, speed);
        }
        if moved && self.hot {
            self.crept.push(c);
        }
        if moved && !natural {
            self.hold(c, left, fluid);
        }
        moved
    }
}
