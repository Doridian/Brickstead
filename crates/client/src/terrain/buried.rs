//! The deep's sections we aren't sent: solid rock with nothing to show.
//! Where one's beside something that is drawn, a block of rock stands in
//! for it, so that nothing of the two sides between them is drawn and no
//! light gets through; and what's under one is in the dark.

use brickstead_common::layer::{DEEP_TO, Mask, storey};
use brickstead_common::section::Section;

use super::*;
use crate::mesh::rock::block;

/// All of a section's cells roofed over.
const COVERED: Roof = [u64::MAX; 16];

impl Terrain {
    /// The server has announced a slab, and which of its sections it won't
    /// send.
    pub(super) fn announced(&mut self, col: Slab, top: i32, buried: Mask) {
        self.columns.insert(col, top);
        if col.0.is_deep() {
            self.buried.insert(col, buried);
        }
        self.dirty = true;
        self.look_whole = true;
    }

    /// Section `pos` is on its way. If it was `buried`, it isn't any more.
    pub(super) fn unearthed(&mut self, pos: SectionPos, data: &SectionData) {
        let Some((_, bit)) = storey(pos.0.y) else {
            return;
        };
        let Some(buried) = self.buried.get_mut(&column(pos)) else {
            return;
        };
        if *buried & bit != 0 {
            *buried &= !bit;
            // (As generated it looks no different from outside.)
            if matches!(data, SectionData::Full(_)) {
                self.bared.insert(pos);
            }
        }
    }

    /// Section `pos` has come: what's round it was drawn as beside rock, if
    /// it was `buried`.
    pub(super) fn laid_bare(&mut self, pos: SectionPos) {
        if self.bared.remove(&pos) {
            for n in neighbourhood(pos) {
                self.relight(n);
            }
        }
    }

    pub(crate) fn is_buried(&self, pos: SectionPos) -> bool {
        storey(pos.0.y).is_some_and(|(_, bit)| {
            (self.buried.get(&column(pos))).is_some_and(|buried| buried & bit != 0)
        })
    }

    /// Whether `pos` is one of the deep's, in a slab that's announced, and
    /// not one we never get.
    pub(super) fn is_coming(&self, pos: SectionPos) -> bool {
        self.buried.contains_key(&column(pos)) && !self.is_buried(pos)
    }

    /// What stands in for section `n` where `beside` is drawn, if we don't
    /// have it: rock, in the deep and all round it.
    pub(super) fn stand_in(
        &self,
        n: SectionPos,
        beside: SectionPos,
    ) -> Option<&'static Arc<Section>> {
        let deep = |p: SectionPos| Layer::of(p.0.y).is_deep();
        (!self.known.contains(&n) && (deep(n) || deep(beside))).then(|| block(&self.ctx.reg))
    }

    /// The cells of column (x, z) that something from section `from` on up
    /// covers. In the deep and in hell what we don't have does: there's rock
    /// all the way up to the ground. The backrooms are roofed over whatever
    /// happens.
    pub(super) fn covered(&self, x: i32, z: i32, from: i32, layer: Layer) -> Roof {
        let mut out = [0; 16];
        let mut from = from;
        let mut add = |t: &Self, y: i32| {
            if let Some(r) = t.roofs.get(&SectionPos(IVec3::new(x, y, z))) {
                for (o, w) in out.iter_mut().zip(r) {
                    *o |= w;
                }
            }
            out == COVERED
        };
        let mut layer = layer;
        if layer.is_rooms() {
            return COVERED;
        }
        if layer.is_deep() || layer == Layer::Hell {
            while from <= DEEP_TO {
                if !self.known.contains(&SectionPos(IVec3::new(x, from, z))) || add(self, from) {
                    return COVERED;
                }
                from += 1;
            }
            layer = Layer::Ground;
            if !self.columns.contains_key(&(layer, IVec2::new(x, z))) {
                return COVERED;
            }
        }
        // What's in this layer and the one above, if that's here.
        for l in [layer, layer.above()] {
            if let Some(&top) = self.columns.get(&(l, IVec2::new(x, z))) {
                for y in from.max(l.span().0)..=top {
                    if add(self, y) {
                        return COVERED;
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::protocol::{ClientEnd, ClientMsg, EditOp, WireBrick};
    use brickstead_common::section::SectionBrick;
    use brickstead_common::world::Brick;
    use brickstead_server::Server;
    use brickstead_worldgen::realms;
    use web_time::Instant;

    use super::*;

    const SEED: u64 = 1;

    fn join(server: &mut Server, id: u8, at: DVec3) -> ClientEnd {
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [id; 16],
        })
        .unwrap();
        end.send(ClientMsg::Position(at)).unwrap();
        end
    }

    /// Everything the server has to say to `t` taken in and drawn. What's
    /// drawn is added to `drawn`.
    fn settle(
        server: &mut Server,
        end: &ClientEnd,
        t: &mut Terrain,
        cam: DVec3,
    ) -> Set<SectionPos> {
        let mut drawn = Set::default();
        let mut on_event = |e| {
            if let TerrainEvent::Upload(p, _) = e {
                drawn.insert(p);
            }
        };
        let start = Instant::now();
        let mut idle = 0;
        while idle < 5 {
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on_event);
            }
            t.update(cam, &mut on_event);
            idle = if t.is_idle() { idle + 1 } else { 0 };
            assert!(start.elapsed().as_secs() < 120, "stuck");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        drawn
    }

    /// Whether `pos` is rock through and through, and shut in on all sides.
    /// (Pockets keep to the inside of their sections.)
    fn is_solid(t: &Terrain, pos: SectionPos) -> bool {
        let shows = |p: SectionPos| {
            let shown = t.ctx.wg.deep_shown(Layer::of(p.0.y), p.0.x, p.0.z);
            storey(p.0.y).is_none_or(|(_, bit)| shown & bit != 0)
        };
        !neighbourhood(pos).any(shows) && realms::pocket(SEED, pos.origin()).is_none()
    }

    /// Whether nothing's to be seen of `pos`: it's solid, and there's no
    /// crystal about to see through.
    fn is_out_of_sight(t: &Terrain, pos: SectionPos) -> bool {
        let crystal = |p: SectionPos| {
            let bricks = t.world.section(p).into_iter().flat_map(|s| s.iter());
            bricks
                .into_iter()
                .any(|(_, b)| colour::is_crystal(b.kind.colour))
        };
        is_solid(t, pos) && !neighbourhood(pos).any(crystal)
    }

    /// Some way down there's hardly anything to draw: solid rock has no
    /// faces, also where what's beside it was never sent, and it's dark. What
    /// somebody else digs out, further off than we were sent anything, comes
    /// and is drawn, with all its walls.
    #[test]
    fn rock_we_arent_sent_isnt_drawn_until_its_dug() {
        let mut t = Terrain::new(SEED);
        let at = |x: i32| SectionPos(IVec3::new(x, -20, 0));
        let both = |x: &i32| is_solid(&t, at(*x)) && is_solid(&t, at(x + 3));
        let x = (0..400).find(both).expect("some");
        let middle = |p: SectionPos| p.origin().as_dvec3() + SECTION_SIZE as f64 / 2.0;
        let (here, there) = (at(x), at(x + 3));

        let mut server = Server::new(SEED, None);
        let end = join(&mut server, 1, middle(here));
        let drawn = settle(&mut server, &end, &mut t, middle(here));
        assert!(t.known.contains(&here) && !t.known.contains(&there));
        assert!(t.is_buried(there));
        assert!(
            t.world
                .section(here)
                .is_some_and(|s| s.iter().count() > 1000)
        );
        for p in &drawn {
            assert!(!is_out_of_sight(&t, *p), "{p:?} has faces");
        }
        assert_eq!(
            t.covered(here.0.x, 0, here.0.y + 1, Layer::of(here.0.y)),
            COVERED
        );

        // Somebody digs, three sections on.
        let other = join(&mut server, 2, middle(there));
        for _ in 0..4 {
            server.tick();
        }
        let mid = IVec3::splat(SECTION_SIZE / 2);
        let near = |b: &SectionBrick| (b.pos.get() - mid).abs().max_element();
        let rock = t.ctx.wg.generate(&t.ctx.reg, there);
        let (_, b) = rock.iter().min_by_key(|(_, b)| near(b)).unwrap();
        let dug = Brick {
            kind: b.kind,
            pos: there.origin() + b.pos.get().as_i64vec3(),
            orient: b.orient,
            flags: b.flags,
            state: b.state,
        };
        let op = EditOp::Remove(WireBrick::new(&dug));
        other.send(ClientMsg::Edit(1, op)).unwrap();
        let drawn = settle(&mut server, &end, &mut t, middle(here));
        assert!(drawn.contains(&there), "{drawn:?}");
        assert!(!t.is_buried(there));
        assert!(t.world.find(&t.ctx.reg, dug.key()).is_none());
        // (Nothing but the hole: its neighbours still have nothing to show.)
        for p in drawn.iter().filter(|p| **p != there) {
            assert!(!is_out_of_sight(&t, *p), "{p:?} has faces");
        }
    }
}
