//! The backrooms' circuits (`circuit.rs` in common) that the server says are
//! dead: the tubes on them are drawn dark, and light nothing, and it's heard
//! when the ones over one's head go.

use brickstead_common::circuit::Circuit;
use brickstead_common::colour;
use brickstead_worldgen::realms::rooms;

use super::*;

/// The middle of a breaker's box from its corner (units): near enough,
/// whichever way it's turned.
const MIDDLE: DVec3 = DVec3::new(7.0, 12.0, 7.0);

/// What's happened to them, and to doors, since it was last asked.
#[derive(Default)]
pub struct News {
    pub changed: Vec<(Circuit, bool)>,
    /// Where a box blew up.
    pub blown: Vec<DVec3>,
    /// Breakers that somebody switched on or off (`doors.rs`).
    pub levers: Vec<DVec3>,
    /// Doors that somebody opened (true) or shut (`doors.rs`).
    pub doors: Vec<(DVec3, bool)>,
    /// Where fluids met, and something hardened (`steam.rs`): its top.
    pub steam: Vec<DVec3>,
    /// The same where lava went cold by itself, or in the rain.
    pub cooled: Vec<DVec3>,
    /// Where water came that wasn't there (`glide.rs`).
    pub fronts: Vec<crate::glide::Front>,
}

impl Terrain {
    pub(super) fn circuits(
        &mut self,
        dead: Vec<Circuit>,
        back: Vec<Circuit>,
        blown: Vec<[i64; 3]>,
    ) {
        let news = dead.into_iter().map(|c| (c, false));
        let mut again: Set<SectionPos> = Set::default();
        for (c, on) in news.chain(back.into_iter().map(|c| (c, true))) {
            if !self.power.switch(c, on) {
                continue;
            }
            self.news.changed.push((c, on));
            for pos in c.sections() {
                self.lit_by(pos, c, &mut again);
            }
        }
        for p in again {
            self.again(p, None);
        }
        let at = blown.into_iter().map(|p| I64Vec3::from_array(p).as_dvec3());
        self.news.blown.extend(at.map(|p| p + MIDDLE));
    }

    /// Add to `out` the sections that the tubes on `c` in `pos` light.
    fn lit_by(&self, pos: SectionPos, c: Circuit, out: &mut Set<SectionPos>) {
        let Some(section) = self.world.section(pos) else {
            return;
        };
        let tubes = section
            .iter()
            .filter(|(_, b)| b.kind.colour == colour::TUBE);
        // (Many are side by side, and light the same.)
        let mut near: Vec<I64Vec3> = Vec::new();
        for (_, b) in tubes {
            let at = pos.origin() + b.pos.get().as_i64vec3();
            if rooms::circuit(self.seed(), at) == Some(c) {
                near.push(at);
            }
        }
        for at in near {
            out.extend(again::lit_from(at, at + 1));
        }
    }

    pub fn take_news(&mut self) -> News {
        std::mem::take(&mut self.news)
    }

    /// Whether the lamps round `p`, in the backrooms, are out for want of
    /// their breaker.
    pub fn is_cut_off(&self, p: DVec3) -> bool {
        self.power.is_cut_off(p.floor().as_i64vec3())
    }
}
