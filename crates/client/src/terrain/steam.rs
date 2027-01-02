//! Fluids that meet (`quench.rs` in the server). The server puts what has
//! hardened where there's still lava or aether, and only then says that's
//! gone; nothing else is put into either (what's built there has it taken
//! out first). So that's where steam goes up, and it's heard to hiss. Or it's
//! lava that went cold with no water by (`erupting.rs` in the server): that
//! glows on for a while (`cooling.rs`), and only steams if it rains.

use brickstead_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use brickstead_common::water::{Fluid, Q};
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
        if self.news.steam.len() + self.news.cooled.len() < MOST
            && spans.iter().any(|s| s.3.left(b.kind.colour))
        {
            let size = (self.ctx.reg.get(b.kind.shape))
                .map_or(IVec3::ZERO, |s| s.placed_bounds(b.orient).max);
            let top = DVec3::new(size.x as f64 / 2.0, size.y as f64, size.z as f64 / 2.0);
            let at = b.pos.as_dvec3() + top;
            if !spans.iter().any(|s| s.3 == Fluid::Lava) || self.water_by(b.pos, size) {
                self.news.steam.push(at);
                return;
            }
            self.news.cooled.push(at);
            let section = SectionPos::containing(b.pos);
            let local = (b.pos - section.origin()).as_ivec3();
            self.cooling.note(section, local, self.clock);
        }
    }

    /// Whether there's water (or what else puts out lava) beside what's `size`
    /// big at `pos`, or on it.
    fn water_by(&self, pos: I64Vec3, size: IVec3) -> bool {
        let stud = UNITS_PER_STUD as i64;
        let (x, z) = (pos.x.div_euclid(stud), pos.z.div_euclid(stud));
        let wide = |v: i32| (v as i64).div_euclid(stud);
        let (lo, hi) = (pos.y * Q, (pos.y + 2 * UNITS_PER_PLATE as i64) * Q);
        let mut round = (-1..=wide(size.x)).flat_map(|i| (-1..=wide(size.z)).map(move |k| (i, k)));
        round.any(|(i, k)| {
            let spans = self.world.fluid_spans(x + i, z + k, lo, hi);
            spans.iter().any(|s| s.3 != Fluid::Lava)
        })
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
    fn what_water_hardens_steams_and_what_goes_cold_or_is_built_does_not() {
        let mut t = Terrain::new(1);
        // (How much steams, and how much only went cold.)
        let mut told = |colour, fluid: Option<Fluid>, beside: Option<Fluid>, x: i64| {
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
            let wet = beside.map(|f| (lo, lo + 9, true, f));
            t.world.set_fluid(x - 1, 4, lo, lo + 64, wet.as_slice());
            let edit = ServerMsg::Edit {
                section,
                from_version: t.world.section(section).map_or(0, |s| s.version()),
                op: EditOp::Place(WireBrick::new(&b)),
                seq: None,
            };
            t.handle(edit, &mut |_| {});
            let news = t.take_news();
            (news.steam.len(), news.cooled.len())
        };
        let (lava, water) = (Some(Fluid::Lava), Some(Fluid::Water));
        assert_eq!(told(colour::OBSIDIAN, lava, water, 4), (1, 0));
        assert_eq!(told(colour::BASALT, lava, None, 8), (0, 1));
        assert_eq!(told(colour::BASALT, lava, lava, 12), (0, 1));
        assert_eq!(told(colour::ICE, Some(Fluid::Aether), None, 16), (1, 0));
        assert_eq!(told(colour::OBSIDIAN, None, None, 20), (0, 0));
        assert_eq!(told(colour::RED, lava, None, 24), (0, 0));
        assert_eq!(told(colour::ICE, water, None, 28), (0, 0));
    }
}
