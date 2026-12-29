//! Which lamps throw a beam (`beam` in common), as players see however far
//! off they are: far from its bricks a client knows only the seed's
//! lighthouses, so it's told of all that's otherwise. That's one that's been
//! switched off, broken or changed, a lamp players have built one of, and one
//! on a construct that's been put away (`away.rs`); of those about, clients
//! have the bricks.
//!
//! A lamp is looked at when something near it has changed, or it has gone on
//! or off, a few each tick. What was found stays known when its section is
//! forgotten, and is saved.

use std::collections::VecDeque;

use brickstead_common::beam::{self, Beam};
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::protocol::{BeamOf, ServerMsg, Shining};
use brickstead_common::quick::{Map, Set};
use brickstead_common::world::{Brick, World};
use brickstead_common::{colour, compress};
use brickstead_worldgen::lighthouses::{self, Lighthouse};
use glam::{I64Vec3, IVec2, IVec3};

use crate::Server;
use crate::ahead::Job;
use crate::constructs::Construct;
use crate::grid::Changes;
use crate::saving::{Saves, read_with};

const MAGIC: &[u8] = b"BSB1";
/// How often it's looked whether there are more to know (ticks).
const EVERY: u64 = 15;
/// Sections whose lamps are listed in a tick at most, and lamps looked at: at
/// most 0.4 ms (`looking_at_sixty_four_lamps`), where the land's there and the
/// seed's lighthouses are known, which threads see to.
const SECTIONS: usize = 8;
const LAMPS: usize = 64;
/// How far from a lamp's place what matters to it may be (units).
const NEAR: i64 = 60;
/// A construct's beams, at most.
const LOOSE: usize = 6;

/// What a file of them holds.
#[derive(Default, bitcode::Encode, bitcode::Decode)]
struct Saved {
    lamps: Vec<([i64; 3], Option<Beam>)>,
    away: Vec<(u32, Vec<Beam>)>,
}

#[derive(Default)]
pub(crate) struct Beams {
    /// Whether the seed's lighthouses are looked for: tests of other things
    /// do without.
    pub on: bool,
    /// The lamps that aren't as the seed has them, by section: their beams, or
    /// none where the seed has one.
    lamps: Map<SectionPos, Map<I64Vec3, Option<Beam>>>,
    /// Those of constructs put away.
    away: Map<u32, Vec<Beam>>,
    /// The seed's lighthouses, by square.
    seeded: Map<IVec2, Vec<Lighthouse>>,
    /// Sections whose lamps are to be looked at, and lamps.
    sections: Queue<SectionPos>,
    queue: Queue<I64Vec3>,
    /// What players are yet to be told.
    news: Vec<(BeamOf, Shining)>,
    unsaved: bool,
}

/// Things to do, each once.
struct Queue<T> {
    list: VecDeque<T>,
    set: Set<T>,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            list: VecDeque::new(),
            set: Set::default(),
        }
    }
}

impl<T: Copy + Eq + std::hash::Hash> Queue<T> {
    fn push(&mut self, t: T) {
        if self.set.insert(t) {
            self.list.push_back(t);
        }
    }

    fn pop(&mut self) -> Option<T> {
        let t = self.list.pop_front()?;
        self.set.remove(&t);
        Some(t)
    }
}

/// The square section `pos` is in.
fn square(pos: SectionPos) -> IVec2 {
    let at = pos.origin();
    lighthouses::square(at.x, at.z)
}

impl Beams {
    pub fn load(saves: &mut Option<Box<dyn Saves>>) -> Self {
        let read = |data: &[u8]| {
            let rest = data.strip_prefix(MAGIC).ok_or("it's of another version")?;
            let raw = compress::decompress(rest).map_err(|e| e.to_string())?;
            bitcode::decode::<Saved>(&raw).map_err(|e| e.to_string())
        };
        let name = crate::saving::BEAMS_FILE;
        let saved = read_with(saves, name, |s| s.load_beams(), read).unwrap_or_default();
        let mut out = Self {
            on: !cfg!(test),
            ..Self::default()
        };
        let sane = |b: &Option<Beam>| b.is_none_or(|b| b.sane());
        for (p, b) in saved.lamps.into_iter().filter(|l| sane(&l.1)) {
            let p = I64Vec3::from_array(p);
            let section = out.lamps.entry(SectionPos::containing(p)).or_default();
            section.insert(p, b);
        }
        for (id, mut all) in saved.away {
            all.retain(Beam::sane);
            out.away.insert(id, all);
        }
        out
    }

    pub fn save(&mut self, saves: &mut dyn Saves) {
        if !self.unsaved {
            return;
        }
        let lamps = self.lamps.values().flatten();
        let mut data = MAGIC.to_vec();
        data.extend(compress::compress(&bitcode::encode(&Saved {
            lamps: lamps.map(|(p, b)| (p.to_array(), *b)).collect(),
            away: self.away.iter().map(|(&id, b)| (id, b.clone())).collect(),
        })));
        match saves.save_beams(&data) {
            Ok(()) => self.unsaved = false,
            Err(err) => log::error!("saving beams: {err}"),
        }
    }

    /// All there is to tell someone who has joined.
    pub fn all(&self) -> ServerMsg {
        let lamps = self.lamps.values().flatten().map(|(p, b)| {
            let shows = b.map_or(Shining::Dark, Shining::Beam);
            (BeamOf::Lamp(p.to_array()), shows)
        });
        let away = self.away.iter().flat_map(|(&id, all)| told(id, all));
        ServerMsg::Beams(lamps.chain(away).collect())
    }

    /// Something in section `pos` has changed, or it's been read from the
    /// saves.
    pub fn look_at(&mut self, pos: SectionPos) {
        self.sections.push(pos);
    }

    /// Construct `id` is in the world again.
    pub fn back(&mut self, id: u32) {
        if let Some(all) = self.away.remove(&id) {
            let gone = told(id, &all).map(|(of, _)| (of, Shining::AsSeeded));
            self.news.extend(gone);
            self.unsaved = true;
        }
    }

    /// Of constructs away there are only `left`.
    pub fn only_of(&mut self, left: Set<u32>) {
        let gone: Vec<u32> = (self.away.keys().copied())
            .filter(|id| !left.contains(id))
            .collect();
        gone.into_iter().for_each(|id| self.back(id));
    }

    /// The seed's lighthouse whose lamp is at `p`, if its square is known.
    fn seeded_at(&self, p: I64Vec3) -> Option<Option<Lighthouse>> {
        let all = self.seeded.get(&square(SectionPos::containing(p)))?;
        Some(all.iter().find(|l| l.lamp == p).copied())
    }

    /// Whether what goes on at `p` may matter to a beam that's not known yet
    /// to be other than the seed has it: all other lamps there are, in every
    /// street, needn't be looked at.
    fn matters(&self, p: I64Vec3, modified: &Set<SectionPos>) -> bool {
        let pos = SectionPos::containing(p);
        let near = |l: &Lighthouse| (l.lamp - p).abs().max_element() < NEAR;
        modified.contains(&pos)
            || self.lamps.contains_key(&pos)
            || (self.seeded.get(&square(pos))).is_some_and(|all| all.iter().any(near))
    }

    /// Lamp `p` now throws `beam`, or none.
    fn found(&mut self, p: I64Vec3, beam: Option<Beam>, seeded: Option<Lighthouse>) {
        let pos = SectionPos::containing(p);
        let was = self.lamps.get(&pos).and_then(|s| s.get(&p)).copied();
        let as_seeded = match (&beam, &seeded) {
            (Some(b), Some(l)) => b.is_like(&l.beam),
            (None, None) => true,
            _ => false,
        };
        let is = (!as_seeded).then_some(beam);
        if was == is {
            return;
        }
        match is {
            Some(b) => {
                self.lamps.entry(pos).or_default().insert(p, b);
            }
            None => {
                if let Some(s) = self.lamps.get_mut(&pos) {
                    s.remove(&p);
                    if s.is_empty() {
                        self.lamps.remove(&pos);
                    }
                }
            }
        }
        let shows = match is {
            None => Shining::AsSeeded,
            Some(None) => Shining::Dark,
            Some(Some(b)) => Shining::Beam(b),
        };
        self.news.push((BeamOf::Lamp(p.to_array()), shows));
        self.unsaved = true;
    }
}

/// What to say of construct `id`'s, that's away.
fn told(id: u32, all: &[Beam]) -> impl Iterator<Item = (BeamOf, Shining)> {
    let one = move |(k, b): (usize, &Beam)| (BeamOf::Away(id, k as u8), Shining::Beam(*b));
    all.iter().enumerate().map(one)
}

/// All within `NEAR` of the lamp at `p`.
fn about(p: I64Vec3) -> WorldBox {
    WorldBox {
        min: p - NEAR,
        max: p + 2 * NEAR,
    }
}

impl Server {
    /// Look at the lamps `changes` or edits may have changed, a few of them,
    /// and tell everyone of beams that are new, other or gone.
    pub(crate) fn tend_beams(&mut self, changes: &Changes) {
        let (on, off) = &changes.lamps;
        for &p in on.iter().chain(off) {
            if self.beams.matters(p, &self.modified) {
                self.beams.queue.push(p);
            }
        }
        for &(p, _) in &changes.spins {
            if self.beams.matters(p, &self.modified) {
                self.beams.look_at(SectionPos::containing(p));
            }
        }
        if self.beams.on && self.ticks.is_multiple_of(EVERY) {
            self.want_lights();
        }
        for _ in 0..SECTIONS {
            let Some(pos) = self.beams.sections.pop() else {
                break;
            };
            self.list_lamps(pos);
        }
        for _ in 0..LAMPS.min(self.beams.queue.list.len()) {
            if let Some(p) = self.beams.queue.pop()
                && !self.look_at_lamp(p)
            {
                self.beams.queue.push(p);
            }
        }
        if self.beams.news.is_empty() {
            return;
        }
        let msg = ServerMsg::Beams(std::mem::take(&mut self.beams.news));
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
    }

    /// Have the lighthouses found that players may see.
    fn want_lights(&mut self) {
        let at = self.clients.iter().filter_map(|c| c.pos);
        let home: Set<IVec2> = at
            .map(|p| lighthouses::square(p.x as i64, p.z as i64))
            .collect();
        // (One at a time: the other terrain comes first.)
        let want = (home.into_iter().flat_map(lighthouses::squares_round))
            .find(|at| !self.beams.seeded.contains_key(at));
        if let Some(at) = want {
            self.want_square(at);
        }
    }

    /// Have those of square `at` found, by a thread if there's one.
    pub(crate) fn want_square(&mut self, at: IVec2) {
        match &mut self.ahead {
            Some(ahead) => ahead.ask(Job::Lights(at)),
            // (Tests of other things have none.)
            None => {
                let all = lighthouses::in_square(&self.wg, at);
                self.learn_lights(at, all);
            }
        }
    }

    /// The seed has `all` in square `at`. Those in sections that aren't as
    /// generated are looked at, near or not: they may have been changed before
    /// anyone kept note of beams, or a new version may have moved them there.
    pub(crate) fn learn_lights(&mut self, at: IVec2, all: Vec<Lighthouse>) {
        for l in &all {
            let pos = SectionPos::containing(l.lamp);
            if self.is_changed(pos) {
                self.beams.queue.push(l.lamp);
            }
        }
        self.beams.seeded.insert(at, all);
    }

    /// Whether section `pos`, or the one under it, which may have what powers
    /// it, isn't as generated.
    fn is_changed(&mut self, pos: SectionPos) -> bool {
        [pos, SectionPos(pos.0 - IVec3::Y)].iter().any(|p| {
            let saves = self.saves.as_mut();
            self.modified.contains(p) || saves.is_some_and(|s| matches!(s.load(*p), Ok(Some(_))))
        })
    }

    /// Have the lamps in section `pos` looked at, those near it in others, and
    /// those that were there.
    fn list_lamps(&mut self, pos: SectionPos) {
        let beams = &mut self.beams;
        let (lo, hi) = (
            pos.origin() - NEAR,
            pos.origin() + SECTION_SIZE as i64 + NEAR,
        );
        for k in 0..27 {
            let near = SectionPos(pos.0 + IVec3::new(k % 3, k / 3 % 3, k / 9) - 1);
            let known = beams.lamps.get(&near).into_iter().flat_map(Map::keys);
            let known: Vec<I64Vec3> = known.copied().collect();
            let there = (self.world.section(near)).filter(|_| !self.grid.is_bare(near));
            let there = there.into_iter().flat_map(|s| {
                (s.iter())
                    .filter(|(_, b)| b.kind.colour == colour::LAMP)
                    .map(|(_, b)| near.origin() + b.pos.get().as_i64vec3())
            });
            let all = known.into_iter().chain(there);
            all.filter(|p| p.cmpge(lo).all() && p.cmplt(hi).all())
                .for_each(|p| beams.queue.push(p));
        }
        let seeded = beams.seeded.get(&square(pos)).into_iter().flatten();
        for l in seeded.filter(|l| l.lamp.cmpge(lo).all() && l.lamp.cmplt(hi).all()) {
            beams.queue.push(l.lamp);
        }
    }

    /// See what lamp `p` throws. False if that can't be told yet.
    fn look_at_lamp(&mut self, p: I64Vec3) -> bool {
        let pos = SectionPos::containing(p);
        if !self.grid.has(pos) && !self.is_changed(pos) {
            // Wires far from everyone are forgotten, and what was known of
            // the lamp stays so.
            return true;
        }
        if !self.beams.on {
            return true;
        }
        let Some(seeded) = self.beams.seeded_at(p) else {
            self.want_square(square(SectionPos::containing(p)));
            return false;
        };
        if self.ahead.is_some() && !self.make_ahead(about(p)) {
            return false;
        }
        self.load_around(about(p));
        let mut lamp = None;
        let one = WorldBox {
            min: p,
            max: p + 40,
        };
        self.world.query(&self.reg, one, |_, b| {
            if b.pos == p && b.kind.colour == colour::LAMP {
                lamp = Some(b);
            }
        });
        if lamp.is_some() && !self.grid.has(pos) {
            self.grid.want(pos);
            return false;
        }
        let lit = self.grid.lit_lamps().contains(&p);
        let thrown = (lamp.filter(|_| lit)).and_then(|l| beam::thrown(&self.reg, &self.world, &l));
        let beam = thrown.map(|(mut beam, by)| {
            let speed = by.and_then(|by| self.grid.spinning().get(&by).copied());
            match (&mut beam.turn, speed) {
                (Some(t), Some(speed)) => t.speed = speed,
                (turn, _) => *turn = None,
            }
            beam
        });
        self.beams.found(p, beam, seeded);
        true
    }

    /// Keep the beams of construct `c`, about to be put away, for players to
    /// see where it's left.
    pub(crate) fn leave_beams(&mut self, c: &Construct) {
        let lamps: Vec<&Brick> = (c.bricks.iter())
            .filter(|b| b.kind.colour == colour::LAMP)
            .collect();
        if lamps.is_empty() {
            return;
        }
        let mut world = World::new();
        for b in &c.bricks {
            // (They fitted when they were built.)
            let _ = world.place(&self.reg, *b);
        }
        let (at, rot) = self.physics.pose(c.body);
        let thrown = lamps
            .iter()
            .filter_map(|l| beam::thrown(&self.reg, &world, l));
        let placed = thrown.map(|(b, _)| Beam {
            at: (at + rot * (b.at() - c.centre.as_dvec3())).to_array(),
            along: (rot * b.along(0.0)).as_vec3().normalize().to_array(),
            turn: None,
            ..b
        });
        let mut all = beam::merged(placed.filter(Beam::sane));
        all.truncate(LOOSE);
        if all.is_empty() {
            return;
        }
        self.beams.news.extend(told(c.id, &all));
        self.beams.away.insert(c.id, all);
        self.beams.unsaved = true;
    }
}
