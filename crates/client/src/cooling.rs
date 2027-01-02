//! Lava that went cold by itself glows on as rock for a while: first all
//! over, then only in the cracks of its crust, and then it's dark. The mesher
//! puts on such a brick's faces when it hardened, and the shaders do the rest
//! (`still_hot` in parts/lava.wgsl), so nothing's meshed anew for it till all
//! of a section's has cooled.

use std::sync::Arc;

use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::Map;
use glam::IVec3;

use crate::glide::ROUND;

/// Seconds till it's dark. (As in lava.wgsl.)
pub const COOLS: f64 = 30.0;
/// When it hardened is told in these parts of a second, in 13 bits.
const TICKS: f64 = 8.0;

/// By where each brick is in its section: when it hardened.
type Bricks = Map<IVec3, f64>;

/// What's cooling, by section, and when the last of it hardened.
#[derive(Default)]
pub struct Cooling {
    sections: Map<SectionPos, (f64, Arc<Bricks>)>,
}

impl Cooling {
    /// The brick at `at` in `pos` has hardened at `now`.
    pub fn note(&mut self, pos: SectionPos, at: IVec3, now: f64) {
        let (last, bricks) = self.sections.entry(pos).or_default();
        *last = now;
        let bricks = Arc::make_mut(bricks);
        bricks.retain(|_, since| now - *since < COOLS);
        bricks.insert(at, now);
    }

    pub fn by(&self, pos: SectionPos) -> Cooled {
        Cooled(self.sections.get(&pos).map(|s| s.1.clone()))
    }

    /// The sections where all of it is dark by `now`, which it forgets.
    pub fn cooled(&mut self, now: f64) -> Vec<SectionPos> {
        let mut out = Vec::new();
        self.sections.retain(|&p, (last, _)| {
            let glows = (0.0..COOLS).contains(&(now - *last));
            if !glows {
                out.push(p);
            }
            glows
        });
        out
    }

    pub fn forget(&mut self, gone: impl Fn(SectionPos) -> bool) {
        self.sections.retain(|&p, _| !gone(p));
    }
}

/// What a section's mesher is told of it.
#[derive(Default)]
pub struct Cooled(Option<Arc<Bricks>>);

impl Cooled {
    /// When the brick at `at` hardened, as the shaders are told: 0 if it's
    /// none of these.
    pub fn stamp(&self, at: IVec3) -> u16 {
        let since = self.0.as_ref().and_then(|b| b.get(&at));
        since.map_or(0, |s| 1 + (s.rem_euclid(ROUND) * TICKS) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rock_glows_from_when_it_hardened_till_all_of_its_section_is_dark() {
        let (here, a, b) = (SectionPos(IVec3::ZERO), IVec3::X, IVec3::Y);
        let mut c = Cooling::default();
        c.note(here, a, ROUND + 2.0);
        c.note(here, b, ROUND + 12.0);
        let told = c.by(here);
        assert_eq!([a, b, IVec3::Z].map(|p| told.stamp(p)), [17, 97, 0]);
        assert!(c.cooled(ROUND + 2.0 + COOLS).is_empty());
        c.note(here, IVec3::Z, ROUND + 3.0 + COOLS);
        assert_eq!(c.by(here).stamp(a), 0, "dark by then");
        assert_eq!(c.cooled(ROUND + 3.0 + 2.0 * COOLS), [here]);
        assert_eq!(c.by(here).stamp(b), 0);
    }

    #[test]
    fn when_it_hardened_fits_the_bits_there_are() {
        let here = SectionPos(IVec3::ZERO);
        let mut c = Cooling::default();
        c.note(here, IVec3::ZERO, ROUND - 0.001);
        assert!(c.by(here).stamp(IVec3::ZERO) < 1 << 13);
    }
}
