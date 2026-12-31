//! Fluids that meet (`quench.rs` in the server). The server puts what has
//! hardened where there's still lava or aether, and only then says that's
//! gone; nothing else is put into either (what's built there has it taken
//! out first). So that's where steam goes up, and it's heard to hiss.

use brickstead_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use brickstead_common::water::Q;
use brickstead_common::world::Brick;

use super::*;

/// Most of it kept till it's drawn: nobody may be looking.
const MOST: usize = 256;

impl Terrain {
    /// The server has made `op`, to `brick`.
    pub(super) fn quenched(&mut self, op: EditOp, brick: &Option<Brick>) {
        let (EditOp::Place(_), Some(b)) = (op, brick) else {
            return;
        };
        let (x, y, z) = (b.pos.x, b.pos.y, b.pos.z);
        let stud = UNITS_PER_STUD as i64;
        let (lo, hi) = (y * Q, (y + UNITS_PER_PLATE as i64) * Q);
        let spans = (self.world).fluid_spans(x.div_euclid(stud), z.div_euclid(stud), lo, hi);
        if self.news.steam.len() < MOST && spans.iter().any(|s| s.3.left(b.kind.colour)) {
            let size = (self.ctx.reg.get(b.kind.shape))
                .map_or(IVec3::ZERO, |s| s.placed_bounds(b.orient).max);
            let top = DVec3::new(size.x as f64 / 2.0, size.y as f64, size.z as f64 / 2.0);
            self.news.steam.push(b.pos.as_dvec3() + top);
        }
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::lattice::SectionPos;
    use brickstead_common::protocol::WireBrick;
    use brickstead_common::shape::BrickKind;
    use brickstead_common::water::Fluid;

    use super::*;

    #[test]
    fn what_hardens_in_lava_steams_and_what_is_built_does_not() {
        let mut t = Terrain::new(1);
        let mut steam = |colour, fluid: Option<Fluid>, x: i64| {
            let b = Brick {
                kind: BrickKind {
                    shape: t.ctx.reg.by_name("plate_2x2").unwrap(),
                    colour,
                },
                pos: I64Vec3::new(x * 10, 40_012, 40),
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            };
            let section = SectionPos::containing(b.pos);
            t.columns.insert(column(section), section.0.y);
            t.known.insert(section);
            let lo = b.pos.y * Q;
            let spans: Vec<_> = fluid.map(|f| (lo, lo + 9, true, f)).into_iter().collect();
            t.world.set_fluid(x, 4, lo, lo + 64, &spans);
            let edit = ServerMsg::Edit {
                section,
                from_version: t.world.section(section).map_or(0, |s| s.version()),
                op: EditOp::Place(WireBrick::new(&b)),
                seq: None,
            };
            t.handle(edit, &mut |_| {});
            t.take_news().steam.len()
        };
        assert_eq!(steam(colour::OBSIDIAN, Some(Fluid::Lava), 4), 1);
        assert_eq!(steam(colour::ICE, Some(Fluid::Aether), 8), 1);
        assert_eq!(steam(colour::OBSIDIAN, None, 12), 0);
        assert_eq!(steam(colour::RED, Some(Fluid::Lava), 16), 0);
        assert_eq!(steam(colour::ICE, Some(Fluid::Water), 20), 0);
    }
}
