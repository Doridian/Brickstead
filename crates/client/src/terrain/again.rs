//! Drawing a section again when only some of it has changed: how its light
//! pipes, batteries and logic parts look, or which lamps light it. Lighting
//! a section takes four times as long as meshing it, and one lamp that
//! blinks lights eight of them, ten times a second: so what looks different
//! keeps its light, what's lit differently keeps its mesh, and the light of
//! lamps that blink is kept for the next time round.

use super::*;
use crate::jobs::{Lamps, Relit};
use crate::lit::Lights;

/// Why a section's to be drawn again: how some of its parts look, or which
/// lamps are lit near it. (Both may be so.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Why {
    pub looks: bool,
    pub lamps: bool,
}

/// Lit differently again within this long, its light is worth keeping.
const BLINKS: Duration = Duration::from_secs(3);
/// How much light is kept, in bytes (some 200 KB a section and way it's lit),
/// and of how many ways a section's been lit.
const KEPT: usize = if cfg!(target_arch = "wasm32") {
    32 << 20
} else {
    64 << 20
};
const WAYS: usize = 8;

/// The light of sections near lamps that blink, for the ways they've been
/// lit. It holds as long as nothing but lamps has changed near them.
#[derive(Default)]
pub(super) struct Blinking {
    sections: Map<SectionPos, Ways>,
    bytes: usize,
}

struct Ways {
    /// When its lamps last changed, and whether they had not long before.
    changed: Instant,
    blinks: bool,
    /// How it's lit by which lamps, the last used last.
    lit: Vec<(Lamps, Arc<Lights>)>,
}

impl Ways {
    fn bytes(&self) -> usize {
        self.lit.iter().map(|l| l.1.bytes()).sum()
    }
}

impl Blinking {
    /// The lamps near `pos` have changed.
    fn changed(&mut self, pos: SectionPos) {
        let now = Instant::now();
        let Some(ways) = self.sections.get_mut(&pos) else {
            let ways = Ways {
                changed: now,
                blinks: false,
                lit: Vec::new(),
            };
            self.sections.insert(pos, ways);
            return;
        };
        ways.blinks = now - ways.changed < BLINKS;
        ways.changed = now;
    }

    fn remove(&mut self, pos: SectionPos) {
        self.bytes -= self.sections.remove(&pos).map_or(0, |w| w.bytes());
    }

    pub fn forget(&mut self, gone: impl Fn(SectionPos) -> bool) {
        self.forget_but(|p, _| !gone(p));
    }

    fn forget_but(&mut self, stays: impl Fn(SectionPos, &Ways) -> bool) {
        let bytes = &mut self.bytes;
        self.sections.retain(|&p, ways| {
            let stays = stays(p, ways);
            *bytes -= if stays { 0 } else { ways.bytes() };
            stays
        });
    }

    fn get(&mut self, pos: SectionPos, lamps: &Lamps) -> Option<Arc<Lights>> {
        let lit = &mut self.sections.get_mut(&pos)?.lit;
        let k = lit.iter().position(|l| l.0 == *lamps)?;
        let found = lit.remove(k);
        let lights = found.1.clone();
        lit.push(found);
        Some(lights)
    }

    /// Keep that `lamps` light `pos` like this, if they blink and there's room.
    fn keep(&mut self, pos: SectionPos, lamps: Lamps, lights: &Arc<Lights>) {
        if self.bytes + lights.bytes() > KEPT {
            // (What blinks goes round and round: making room among that for
            // more of it would keep nothing long enough.)
            let now = Instant::now();
            self.forget_but(|_, ways| now - ways.changed < BLINKS);
        }
        let room = self.bytes + lights.bytes() <= KEPT;
        let ways = self.sections.get_mut(&pos).filter(|w| w.blinks && room);
        let Some(ways) = ways.filter(|w| w.lit.iter().all(|l| l.0 != lamps)) else {
            return;
        };
        self.bytes += lights.bytes();
        ways.lit.push((lamps, lights.clone()));
        if ways.lit.len() > WAYS {
            self.bytes -= ways.lit.remove(0).1.bytes();
        }
    }
}

impl Terrain {
    /// Have `p` drawn again, if it has been: all of it, or (`why`) only what
    /// that takes.
    pub(super) fn again(&mut self, p: SectionPos, why: Option<Why>) {
        let first = if self.meshing.contains(&p) {
            self.remesh.insert(p)
        } else if self.meshed.remove(&p) {
            self.unmeshed.insert(p);
            self.dirty = true;
            true
        } else {
            false
        };
        match why {
            Some(why) if first => {
                self.partly.insert(p, why);
            }
            // (If it isn't in there, all of it is to be.)
            Some(why) => {
                if let Some(w) = self.partly.get_mut(&p) {
                    w.looks |= why.looks;
                    w.lamps |= why.lamps;
                }
            }
            None => self.wholly(p),
        }
        if why.is_some_and(|w| w.lamps) {
            self.blinking.changed(p);
        }
    }

    /// Whatever's to be drawn again of `p`, it's all of it.
    pub(super) fn wholly(&mut self, p: SectionPos) {
        self.partly.remove(&p);
        self.blinking.remove(p);
    }

    /// `lamp` went on or off.
    pub(super) fn lamp_changed(&mut self, lamp: I64Vec3) {
        let own = SectionPos::containing(lamp);
        for p in lit_from(lamp, lamp + 1) {
            let why = Why {
                looks: p == own,
                lamps: true,
            };
            self.again(p, Some(why));
        }
    }

    /// Draw `pos` again, for `why`: with a job, unless how it's lit is kept.
    pub(super) fn draw_again(
        &mut self,
        pos: SectionPos,
        why: Why,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        let mut light = Relit::Not;
        if why.lamps
            && let Some(extents) = self.extents.get(&pos).cloned()
        {
            let origin = pos.origin();
            let reach = light::REACH as i64;
            let lamps = self.power.lamps_in(WorldBox {
                min: origin - reach,
                max: origin + SECTION_SIZE as i64 + reach,
            });
            light = match self.blinking.get(pos, &lamps) {
                Some(lights) => Relit::Kept(lamps, lights),
                None => Relit::New(lamps, extents, Box::new(self.roofs_over(pos))),
            };
        }
        self.unmeshed.remove(&pos);
        self.meshing.insert(pos);
        match light {
            Relit::Not if !why.looks => self.shown_again(pos, None, None, emit),
            Relit::Kept(lamps, lights) if !why.looks => {
                self.shown_again(pos, None, Some((lamps, lights)), emit);
            }
            light => {
                let world = self.snapshot(pos);
                self.jobs.submit(Job::Again(pos, world, why.looks, light));
            }
        }
    }

    /// What was asked for of `pos` again is done.
    pub(super) fn shown_again(
        &mut self,
        pos: SectionPos,
        mesh: Option<SectionMesh>,
        light: Option<(Lamps, Arc<Lights>)>,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        if !self.meshing.remove(&pos) {
            return;
        }
        let mut events = Vec::new();
        if let Some(mesh) = mesh {
            events.push(TerrainEvent::Recolour(pos, mesh));
        }
        // (If all of it's to be drawn again, this may be light of what was.)
        let whole = self.remesh.contains(&pos) && !self.partly.contains_key(&pos);
        if let Some((lamps, lights)) = light {
            if !whole {
                self.blinking.keep(pos, lamps, &lights);
            }
            if let Some(l) = &lights.levels {
                self.levels.insert(pos, l.clone());
            }
            events.push(TerrainEvent::Relight(pos, lights));
        }
        self.done_with(pos);
        self.emit_or_hold(pos, events, emit);
    }

    /// `pos` has been meshed, and may have to be again.
    pub(super) fn done_with(&mut self, pos: SectionPos) {
        self.turns.showed(pos);
        if self.remesh.remove(&pos) {
            self.unmeshed.insert(pos);
            self.dirty = true;
        } else {
            self.meshed.insert(pos);
        }
    }

    /// Show `events` of section `pos`, or hold them back with a change to
    /// bricks it shows.
    pub(super) fn emit_or_hold(
        &mut self,
        pos: SectionPos,
        events: Vec<TerrainEvent>,
        emit: &mut impl FnMut(TerrainEvent),
    ) {
        self.join_holds(pos);
        // (Or with what's held of it from before, which would undo them.)
        let held = self.holds.iter().rposition(|h| {
            h.waiting.contains(&pos) || h.stash.iter().any(|e| e.section() == Some(pos))
        });
        let Some(held) = held else {
            return events.into_iter().for_each(emit);
        };
        self.holds[held].stash.extend(events);
        if !self.unmeshed.contains(&pos) {
            for h in &mut self.holds {
                h.waiting.remove(&pos);
            }
        }
    }

    /// Section `pos` and those round it, as they look now, for a job.
    pub(super) fn snapshot(&mut self, pos: SectionPos) -> World {
        let mut snapshot = World::new();
        for n in neighbourhood(pos) {
            if let Some(s) = self.world.section_arc(n) {
                snapshot.insert_section(n, self.power.as_drawn(n, s, &self.ctx.reg));
            } else if let Some(rock) = self.stand_in(n, pos) {
                snapshot.insert_section(n, rock.clone());
            }
        }
        snapshot
    }
}

/// The sections that light from or around the box `lo..hi` reaches: further
/// than its bricks touch.
pub(super) fn lit_from(lo: I64Vec3, hi: I64Vec3) -> impl Iterator<Item = SectionPos> {
    let reach = light::REACH as i64;
    let s = I64Vec3::splat(SECTION_SIZE as i64);
    let lo = (lo - reach).div_euclid(s).as_ivec3();
    let hi = (hi + reach).div_euclid(s).as_ivec3();
    let along = move |x| (lo.y..=hi.y).map(move |y| IVec3::new(x, y, 0));
    (lo.z..=hi.z).flat_map(move |z| {
        (lo.x..=hi.x)
            .flat_map(along)
            .map(move |p| SectionPos(p.with_z(z)))
    })
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour as c;

    use super::*;
    use crate::lit::Light;
    use crate::mesh::Turner;

    /// Where the sections drawn here are: over all land, so that nothing else
    /// has to be there first.
    const HERE: SectionPos = SectionPos(IVec3::new(0, 62, 0));

    fn light_of(bytes: usize) -> Arc<Lights> {
        Arc::new(Lights {
            mesh: Light {
                texels: vec![0; bytes],
                ..Default::default()
            },
            turners: Vec::new(),
            levels: None,
        })
    }

    /// What's on the screen, as the renderer keeps it.
    #[derive(Default)]
    struct Screen {
        sections: Map<SectionPos, (SectionMesh, Vec<Turner>)>,
        whole: usize,
        partly: usize,
    }

    impl Screen {
        fn show(&mut self, e: TerrainEvent) {
            match e {
                TerrainEvent::Upload(p, mesh) => {
                    self.whole += 1;
                    self.sections.entry(p).or_default().0 = mesh;
                }
                TerrainEvent::Turners(p, turners) if self.sections.contains_key(&p) => {
                    self.sections.get_mut(&p).unwrap().1 = turners;
                }
                TerrainEvent::Remove(p, _) => {
                    self.sections.remove(&p);
                }
                TerrainEvent::Recolour(p, mut mesh) => {
                    self.partly += 1;
                    let shown = &mut self.sections.get_mut(&p).expect("it was shown").0;
                    mesh.light = std::mem::take(&mut shown.light);
                    *shown = mesh;
                }
                TerrainEvent::Relight(p, lights) => {
                    self.partly += 1;
                    let shown = self.sections.get_mut(&p).expect("it was shown");
                    shown.0.light = lights.mesh.clone();
                    let there = shown.1.iter_mut().filter(|t| !t.mesh.is_empty());
                    let mut n = 0;
                    for (t, l) in there.zip(&lights.turners) {
                        t.mesh.light = l.clone();
                        n += 1;
                    }
                    assert_eq!(n, lights.turners.len(), "light for each that turns");
                }
                _ => {}
            }
        }

        /// Everything that's shown, to compare.
        fn all(&self) -> std::collections::BTreeMap<[i32; 3], String> {
            let mesh = |m: &SectionMesh| {
                let (light, part) = (&m.light.texels, m.light.part);
                format!("{:?} {:?} {part:?} {light:?}", m.quads, m.studs)
            };
            let one = |(p, (m, turners)): (&SectionPos, &(SectionMesh, Vec<Turner>))| {
                let turners = turners.iter().map(|t| mesh(&t.mesh));
                (p.0.to_array(), mesh(m) + &turners.collect::<String>())
            };
            self.sections.iter().map(one).collect()
        }
    }

    /// Until all that's to be drawn has been.
    fn settle(t: &mut Terrain, screen: &mut Screen) {
        // (So far up that there's little far terrain to make, if any.)
        let cam = DVec3::Y * 1e9;
        let start = Instant::now();
        while t.dirty || !t.meshing.is_empty() || !t.holds.is_empty() {
            t.update(cam, |e| screen.show(e));
            assert!(start.elapsed() < Duration::from_secs(600), "stuck");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Two lamps over a floor that spans sections, one near a border, and a
    /// propeller; all drawn.
    fn lamps() -> (Terrain, Screen, [I64Vec3; 2]) {
        let mut t = Terrain::new(1);
        for z in -2..=2 {
            for x in -2..=2 {
                t.columns.insert((Layer::Ground, IVec2::new(x, z)), 0);
            }
        }
        let at = HERE.origin();
        for x in 0..4 {
            let floor = at + I64Vec3::new(480 + x * 80, 40, 80);
            t.put("plate_8x8", c::RED, floor);
        }
        t.put("propeller", c::BLUE, at + I64Vec3::new(500, 60, 100));
        let lamps = [600, 760].map(|x| at + I64Vec3::new(x, 44, 100));
        for l in lamps {
            t.put("brick_1x1", c::LAMP, l);
        }
        let all: Vec<_> = t.world.sections().map(|(p, _)| p).collect();
        t.unmeshed.extend(all);
        t.dirty = true;
        let mut screen = Screen::default();
        settle(&mut t, &mut screen);
        assert_eq!(screen.sections.len(), 2);
        assert!(screen.sections.values().any(|s| !s.1.is_empty()));
        (t, screen, lamps)
    }

    /// The server says that `lamp` went on or off.
    fn switch(t: &mut Terrain, screen: &mut Screen, lamp: I64Vec3, on: bool) {
        // (However long that took to draw here, it's soon after the last.)
        for ways in t.blinking.sections.values_mut() {
            ways.changed = Instant::now();
        }
        let lamps = |yes| {
            if yes {
                vec![lamp.to_array()]
            } else {
                Vec::new()
            }
        };
        let lit = ServerMsg::Lit {
            reset: false,
            lamps_on: lamps(on),
            lamps_off: lamps(!on),
            pipes: Vec::new(),
            spins: Vec::new(),
            batteries: Vec::new(),
            looks: Vec::new(),
        };
        t.handle(lit, &mut |e| screen.show(e));
        settle(t, screen);
    }

    fn kept(t: &Terrain) -> usize {
        let all = t.blinking.sections.values().map(Ways::bytes).sum();
        assert_eq!(t.blinking.bytes, all, "it knows how much it keeps");
        all
    }

    #[test]
    fn what_is_drawn_again_in_part_looks_as_if_all_of_it_was() {
        let (mut t, mut screen, [a, b]) = lamps();
        let dark = screen.all();
        let whole = screen.whole;
        // Often enough that every way they're lit has been kept and is shown
        // again from that.
        let mut full = 0;
        for round in 0..3 {
            for (lamp, on) in [(a, true), (b, true), (a, false), (b, false)] {
                switch(&mut t, &mut screen, lamp, on);
                assert_eq!(screen.whole, whole, "nothing's drawn wholly again");
                let shown = screen.all();
                assert_eq!(shown == dark, (lamp, on) == (b, false));
                let mut anew = Screen::default();
                let world = t.world.sections().map(|(p, _)| p).collect::<Vec<_>>();
                for p in world {
                    let job = Job::Mesh(
                        p,
                        t.snapshot(p),
                        Box::new(t.roofs_over(p)),
                        Default::default(),
                    );
                    t.jobs.submit(job);
                    let done = loop {
                        match t.jobs.poll() {
                            // (Far terrain may still be on its way.)
                            Some(Done::Lod(..) | Done::Lights(..)) => {}
                            Some(done) => break done,
                            None => std::thread::sleep(Duration::from_millis(1)),
                        }
                    };
                    let Done::Meshed(p, mesh, turners, _, _) = done else {
                        panic!("not what was asked for");
                    };
                    anew.show(TerrainEvent::Upload(p, mesh));
                    anew.show(TerrainEvent::Turners(p, turners));
                }
                assert!(shown == anew.all(), "round {round}, {lamp} {on}");
            }
            if round == 1 {
                full = kept(&t);
            }
        }
        assert!(full > 0);
        assert_eq!(kept(&t), full, "every way was known by then");
    }

    #[test]
    fn an_edit_throws_away_the_light_kept_near_it() {
        let (mut t, mut screen, [a, _]) = lamps();
        for on in [true, false, true, false] {
            switch(&mut t, &mut screen, a, on);
        }
        assert!(kept(&t) > 0);
        let above = a + I64Vec3::Y * 40;
        t.put("plate_8x8", c::WHITE, above);
        let find = t.world.sections().flat_map(|(p, s)| {
            s.iter().map(move |(_, b)| Brick {
                kind: b.kind,
                pos: p.origin() + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            })
        });
        let brick = find.into_iter().find(|b| b.pos == above).unwrap();
        t.remesh_brick(&brick);
        assert_eq!(kept(&t), 0);
        let whole = screen.whole;
        settle(&mut t, &mut screen);
        assert!(screen.whole > whole);
        // And what's lit after is lit with it there.
        switch(&mut t, &mut screen, a, true);
        let shown = screen.all();
        for p in [HERE, SectionPos(HERE.0 + IVec3::X)] {
            t.relight(p);
        }
        settle(&mut t, &mut screen);
        assert!(shown == screen.all());
    }

    #[test]
    fn light_kept_has_an_end() {
        let mut kept = Blinking::default();
        let size = KEPT / 20;
        let light = light_of(size);
        let at = |x| SectionPos(IVec3::X * x);
        let blink = |kept: &mut Blinking, x: i32, way: i64| {
            kept.changed(at(x));
            kept.keep(at(x), vec![I64Vec3::X * way], &light);
        };
        // What changes once isn't kept.
        blink(&mut kept, 0, 0);
        assert_eq!(kept.bytes, 0);
        // Of one section only so many ways are.
        for way in 0..3 * WAYS as i64 {
            blink(&mut kept, 0, way);
        }
        assert_eq!(kept.bytes, WAYS * size);
        assert!(kept.get(at(0), &vec![I64Vec3::ZERO]).is_none());
        // What there's no room for isn't, and what's there stays.
        for x in 0..100 {
            blink(&mut kept, x, 0);
            blink(&mut kept, x, 1);
            assert!(kept.bytes <= KEPT);
        }
        assert_eq!(kept.sections[&at(0)].lit.len(), WAYS);
        assert!(kept.sections[&at(99)].lit.is_empty());
        // Until it's stopped blinking.
        for ways in kept.sections.values_mut() {
            ways.changed = Instant::now();
        }
        std::thread::sleep(BLINKS);
        blink(&mut kept, 200, 0);
        blink(&mut kept, 200, 1);
        assert_eq!(kept.bytes, size);
        assert_eq!(kept.sections.len(), 1);
        kept.remove(at(200));
        assert_eq!(kept.bytes, 0);
    }

    #[test]
    fn light_comes_after_the_mesh_held_back_before_it() {
        let mut t = Terrain::new(1);
        let other = SectionPos(HERE.0 + IVec3::X);
        t.meshing.extend([HERE, other]);
        let around = WorldBox {
            min: HERE.origin(),
            max: other.origin() + SECTION_SIZE as i64,
        };
        t.hold(7, Some(around), 0.0);
        let shown = std::cell::RefCell::new(Vec::new());
        let mut emit = |e: TerrainEvent| {
            shown.borrow_mut().push(match e {
                TerrainEvent::Remove(p, _) => (p, "mesh"),
                TerrainEvent::Relight(p, _) => (p, "light"),
                _ => return,
            })
        };
        t.show(HERE, SectionMesh::default(), Vec::new(), &mut emit);
        t.meshed.remove(&HERE);
        t.meshing.insert(HERE);
        let light = Some((Vec::new(), light_of(0)));
        t.shown_again(HERE, None, light, &mut emit);
        t.release(&mut emit);
        assert!(shown.borrow().is_empty(), "the other isn't there yet");
        t.show(other, SectionMesh::default(), Vec::new(), &mut emit);
        t.release(&mut emit);
        let all = [(HERE, "mesh"), (HERE, "light"), (other, "mesh")];
        assert_eq!(*shown.borrow(), all);
    }
}
