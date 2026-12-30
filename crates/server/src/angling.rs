//! What players do to sea life, by hand, with a net or a rod, and with what
//! they've caught; and what some of it does to them. How it lives is in
//! `fauna/bands/`.
//!
//! All of this is as clients ask for it: what's too far off, not there or
//! asked for too often is let be.

use std::collections::HashSet;

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::{Deed, Line, REACH, Touch, Who};
use brickstead_common::goals::Feat;
use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::protocol::{PlayerId, ServerMsg};
use brickstead_common::shape::ShapeId;
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::health::Harm;
use brickstead_common::water::{Fluid, Q};
use brickstead_worldgen::noise::mix;
use glam::DVec3;

use crate::Server;

/// How much further (units) than one can reach something may be: it's moved
/// since, and so have they.
const SLACK: f64 = 150.0;
/// How near one has to be to hold on.
const HOLDS: f64 = 170.0;
/// How far a line's cast, and how far off one can be till it's lost.
const CAST: f64 = 1500.0;
const LOST: f64 = 1900.0;
/// How deep (units) the bait hangs.
const HANGS: f64 = 45.0;
/// From how far they come for it.
const LURES: f64 = 950.0;
/// How long (ticks) one's on the hook until it's off again, and how long it
/// has to get there.
const ON: u64 = 80;
const COMES: u64 = 450;
/// How far round (studs) where one's let go it's looked how far the water
/// goes, each way.
const POOL: i64 = 12;

/// A line that's out.
#[derive(Debug)]
pub(crate) struct Cast {
    float: DVec3,
    hook: DVec3,
    /// When something comes for the bait, or gives up on it.
    due: u64,
    fish: Option<u16>,
    /// Since when it has it.
    bite: Option<u64>,
}

impl Server {
    /// Client `i` does something to sea life.
    pub(crate) fn touch(&mut self, i: usize, touch: Touch) {
        let (Some(eye), Some(player)) = (self.clients[i].pos, self.clients[i].player) else {
            return;
        };
        let (id, now) = (self.clients[i].id, self.fauna_now());
        if touch == Touch::LetGo {
            self.fauna.hold_band(id, None);
            return;
        }
        if !self.fauna.may_touch(id, now) {
            return;
        }
        match touch {
            Touch::Do(how, who) => {
                let reach = if how == Deed::Hold { HOLDS } else { REACH } + SLACK;
                if let Some((kind, _)) = self.fauna.sea_there(who, eye, reach, now) {
                    self.handle_one(i, player, how, (who, kind), eye);
                } else if how == Deed::Feed
                    && let Who::Member { band, member, .. } = who
                    && let Some(species) = self.fauna.other_there(who, eye, reach, now)
                    && let Some(said) = self.fauna.feed_other(id, band, member, now)
                {
                    // (One of a herd or a swarm.)
                    self.say(i, said);
                    if species.eats() {
                        self.did(i, Feat::Greeted);
                    }
                }
            }
            Touch::LetGo => {}
            Touch::Free { piece, at } => self.let_free(i, player, piece, DVec3::from_array(at)),
            Touch::Eat(piece) => self.eat(i, player, piece),
            Touch::Cast(Some(at)) => self.cast(i, DVec3::from_array(at), eye),
            Touch::Cast(None) => self.pull_in(i, player),
        }
    }

    fn handle_one(
        &mut self,
        i: usize,
        player: PlayerId,
        how: Deed,
        (who, kind): (Who, Kind),
        eye: DVec3,
    ) {
        let (id, now) = (self.clients[i].id, self.fauna_now());
        match (how, who) {
            (Deed::Feed, _) => {
                let said = match who {
                    Who::Member { band, member, .. } => self.fauna.feed_band(id, band, member, now),
                    Who::One(a) => self.fauna.greet(id, a, now),
                };
                if let Some(said) = said {
                    self.say(i, said);
                    if kind.eats() {
                        self.did(i, Feat::Greeted);
                    }
                }
            }
            (Deed::Net, _) => {
                // (What sits on the bottom is picked up by hand.)
                if kind.swims().is_some() && !self.has_part(i, "fishing_net") {
                    return;
                }
                self.bag_catch(i, player, who);
            }
            (Deed::Hit, _) => {
                self.fauna.strike_sea(id, who, eye, now);
            }
            (Deed::Hold, Who::Member { band, member, .. }) => {
                self.fauna.hold_band(id, Some((band, member)));
            }
            (Deed::Hold, Who::One(_)) => {}
        }
    }

    fn say(&mut self, i: usize, said: String) {
        self.clients[i].send(ServerMsg::Chat(said));
    }

    /// Whether client `i` has such a part: out of survival everybody does.
    fn has_part(&self, i: usize, name: &str) -> bool {
        let life = (self.clients[i].player).and_then(|p| self.lives.all.get(&p));
        !self.survives(i) || life.is_some_and(|l| l.bag.holds(name))
    }

    /// Client `i` takes one part `name` out of their bag, if there's one.
    fn use_part(&mut self, i: usize, player: PlayerId, name: &str) -> bool {
        if !self.survives(i) {
            return true;
        }
        let life = self.lives.all.get_mut(&player);
        let had = life.is_some_and(|l| l.bag.take_one(name));
        if had {
            self.lives.unsaved = true;
            self.clients[i].at_work.bag_unsent = true;
        }
        had
    }

    /// Client `i` has caught `who`: into the bag with it.
    fn bag_catch(&mut self, i: usize, player: PlayerId, who: Who) {
        let now = self.fauna_now();
        let kind = match self.fauna.catch(player, who, now) {
            Ok(kind) => kind,
            Err(why) => return self.say(i, why),
        };
        let Some(piece) = kind.piece() else { return };
        let name = kind.name();
        if !self.survives(i) {
            self.say(i, format!("you caught a {name}: it's among the tools"));
            return;
        }
        let mut got = Bag::default();
        got.parts.insert(piece.into(), 1);
        self.put_in_bag(i, &mut got);
        if got.is_empty() {
            self.say(i, format!("you caught a {name}: it's in your bag"));
        } else {
            self.say(i, format!("your bag's full: the {name} got away"));
        }
    }

    /// Which kind piece `piece` is, if it's one that's been caught, and its
    /// name.
    fn caught(&self, piece: u16) -> Option<(Kind, String)> {
        let name = &self.reg.get(ShapeId(piece))?.name;
        Some((Kind::of_piece(name)?, name.clone()))
    }

    fn let_free(&mut self, i: usize, player: PlayerId, piece: u16, at: DVec3) {
        let Some((kind, name)) = self.caught(piece) else {
            return;
        };
        let near = self.clients[i]
            .pos
            .is_some_and(|p| p.distance(at) < REACH + SLACK);
        // (NaN isn't near.)
        if !near {
            return;
        }
        let pool = if self.fauna.lives_at(at) {
            None
        } else if let Some(pool) = self.pool_at(at) {
            Some(pool)
        } else {
            return self.say(i, format!("a {} needs deeper water", kind.name()));
        };
        if !self.use_part(i, player, &name) {
            return;
        }
        let now = self.fauna_now();
        let said = match self.fauna.free(player, kind, at, pool, now) {
            Some(true) => format!("the {} lives here from now on", kind.name()),
            Some(false) => format!(
                "off it goes: {} is all you can keep",
                crate::fauna::bands::KEPT
            ),
            None => {
                let mut back = Bag::default();
                back.parts.insert(name, 1);
                if self.survives(i) {
                    self.put_in_bag(i, &mut back);
                }
                "there are too many animals about".into()
            }
        };
        self.say(i, said);
    }

    fn eat(&mut self, i: usize, player: PlayerId, piece: u16) {
        let Some((kind, name)) = self.caught(piece) else {
            return;
        };
        if !self.survives(i) {
            return;
        }
        if kind.mends() == 0 {
            return self.say(i, format!("nobody eats a {}", kind.name()));
        }
        let hurt = self
            .lives
            .all
            .get(&player)
            .is_some_and(|l| l.health.is_hurt());
        if !hurt {
            return self.say(i, "you're fine: keep it for when you're hurt".into());
        }
        if self.use_part(i, player, &name)
            && let Some(l) = self.lives.all.get_mut(&player)
        {
            l.health.mend(kind.mends());
            let halves = l.health.halves;
            self.clients[i].send(ServerMsg::Health(halves, None));
        }
    }

    /// The water round `at`, if it's in some: from corner to corner of what
    /// one can swim about in.
    fn pool_at(&self, at: DVec3) -> Option<(DVec3, DVec3)> {
        let (stud, q) = (UNITS_PER_STUD as f64, Q as f64);
        let (x, z) = ((at.x / stud).floor() as i64, (at.z / stud).floor() as i64);
        let high = |x: i64, z: i64| {
            let (lo, hi) = (((at.y - 300.0) * q) as i64, ((at.y + 300.0) * q) as i64);
            let y = (at.y * q).floor() as i64;
            let mut one: Option<(i64, i64)> = None;
            for s in self.world.fluid_spans(x, z, lo, hi) {
                if s.3 != Fluid::Water {
                    continue;
                }
                one = match one {
                    Some((lo, hi)) if s.0 <= hi => Some((lo, s.1)),
                    Some((lo, hi)) if lo <= y && y < hi => Some((lo, hi)),
                    _ => Some((s.0, s.1)),
                };
            }
            let (lo, hi) = one.filter(|o| o.0 <= y && y < o.1)?;
            Some((lo as f64 / q, hi as f64 / q))
        };
        let (mut lo, mut hi) = high(x, z)?;
        // As far as it's water at this height, a side at a time.
        let (mut x0, mut x1, mut z0, mut z1) = (x, x, z, z);
        let mut open = [true; 4];
        while open.contains(&true) {
            for side in 0..4 {
                if !open[side] {
                    continue;
                }
                let row: Vec<(i64, i64)> = match side {
                    0 => (z0..=z1).map(|z| (x0 - 1, z)).collect(),
                    1 => (z0..=z1).map(|z| (x1 + 1, z)).collect(),
                    2 => (x0..=x1).map(|x| (x, z0 - 1)).collect(),
                    _ => (x0..=x1).map(|x| (x, z1 + 1)).collect(),
                };
                let (mut a, mut b) = (lo, hi);
                let all = row.iter().all(|&(x, z)| {
                    high(x, z).is_some_and(|h| {
                        (a, b) = (a.max(h.0), b.min(h.1));
                        b - a >= 12.0
                    })
                });
                let wide = [x - x0, x1 - x, z - z0, z1 - z][side];
                if !all || wide >= POOL {
                    open[side] = false;
                    continue;
                }
                (lo, hi) = (a, b);
                match side {
                    0 => x0 -= 1,
                    1 => x1 += 1,
                    2 => z0 -= 1,
                    _ => z1 += 1,
                }
            }
        }
        let min = DVec3::new(x0 as f64 * stud + 8.0, lo + 5.0, z0 as f64 * stud + 8.0);
        let max = DVec3::new(
            (x1 + 1) as f64 * stud - 8.0,
            hi - 5.0,
            (z1 + 1) as f64 * stud - 8.0,
        );
        (max.cmpgt(min).all()).then_some((min, max))
    }

    fn cast(&mut self, i: usize, at: DVec3, eye: DVec3) {
        // (NaN isn't near.)
        let near = at.distance(eye) < CAST + SLACK;
        if !near || !self.has_part(i, "fishing_rod") {
            return;
        }
        // (The sea is no more than on the animals' map where nothing's built:
        // its sections aren't loaded.)
        let wet = |p: DVec3| self.world.wet_at(p) || self.fauna.water_at(p).is_some();
        if !wet(at) {
            return self.say(i, "there's no water to cast into there".into());
        }
        // Up to the surface, and down as far as the bait hangs.
        let most = |way: f64, far: f64| {
            let steps = (far / 4.0) as usize;
            let there = |k: &usize| wet(at + DVec3::Y * way * 4.0 * *k as f64);
            (1..=steps).take_while(there).count() as f64 * 4.0
        };
        let float = match self.fauna.water_at(at) {
            Some((_, top)) => at.with_y(top - 2.0),
            None => at + DVec3::Y * most(1.0, 400.0),
        };
        let down = (most(-1.0, HANGS + 10.0) + float.y - at.y - 8.0).clamp(0.0, HANGS);
        let hook = float - DVec3::Y * down;
        let due = self.ticks + self.some_ticks(i, 90, 300);
        let old = self.clients[i].at_work.line.replace(Cast {
            float,
            hook,
            due,
            fish: None,
            bite: None,
        });
        self.lets_off(old);
        self.tell_line(i);
    }

    /// From `least` to `most` ticks, by chance.
    fn some_ticks(&self, i: usize, least: u64, most: u64) -> u64 {
        let own = (self.clients[i].id as u64) << 40;
        least + mix(self.seed ^ self.ticks ^ own) % (most - least)
    }

    /// Whatever was after that bait isn't any more.
    fn lets_off(&mut self, line: Option<Cast>) {
        if let Some(fish) = line.and_then(|l| l.fish) {
            let now = self.fauna_now();
            self.fauna.lure(fish, None, now);
        }
    }

    fn tell_line(&mut self, i: usize) {
        let line = self.clients[i].at_work.line.as_ref();
        let line = line.map(|l| Line {
            at: l.float.to_array(),
            bite: l.bite.is_some(),
        });
        self.clients[i].send(ServerMsg::Line(line));
    }

    fn pull_in(&mut self, i: usize, player: PlayerId) {
        let Some(line) = self.clients[i].at_work.line.take() else {
            return;
        };
        self.tell_line(i);
        match line {
            Cast {
                fish: Some(fish),
                bite: Some(_),
                ..
            } => self.bag_catch(i, player, Who::One(fish)),
            line => self.lets_off(Some(line)),
        }
    }

    /// What goes on at the lines that are out.
    fn mind_lines(&mut self) {
        let now = self.fauna_now();
        for i in 0..self.clients.len() {
            let Some(mut line) = self.clients[i].at_work.line.take() else {
                continue;
            };
            let near = |p: DVec3| p.distance(line.float) < LOST;
            let holds = self.clients[i].pos.is_some_and(near) && self.alive(i);
            if !holds || !self.has_part(i, "fishing_rod") {
                self.lets_off(Some(line));
                self.tell_line(i);
                continue;
            }
            let mut tell = false;
            match line.fish {
                None if self.ticks >= line.due => {
                    // (Tried again before long, if there's nobody about.)
                    line.due = self.ticks + self.some_ticks(i, 60, 150);
                    let id = self.clients[i].id;
                    if let Some((band, member)) = self.fauna.bites_near(line.hook, LURES, now)
                        && let Some(fish) = self.fauna.split(band, member, id, now)
                    {
                        self.fauna.lure(fish, Some(line.hook), now);
                        (line.fish, line.due) = (Some(fish), self.ticks + COMES);
                    }
                }
                Some(fish) => {
                    let there = self.fauna.is_at(fish, line.hook);
                    let since = line.bite.map(|t| self.ticks - t);
                    match (there, since) {
                        (Some(true), None) => {
                            (line.bite, tell) = (Some(self.ticks), true);
                        }
                        (Some(_), Some(t)) if t < ON => {}
                        (Some(false), None) if self.ticks < line.due => {}
                        _ => {
                            self.fauna.lure(fish, None, now);
                            (line.fish, tell) = (None, line.bite.take().is_some());
                            line.due = self.ticks + self.some_ticks(i, 90, 300);
                        }
                    }
                }
                None => {}
            }
            self.clients[i].at_work.line = Some(line);
            if tell {
                self.tell_line(i);
            }
        }
    }

    /// After the animals' tick: stings and bites, lines, and whether those
    /// kept somewhere still have their water.
    pub(crate) fn see_to_sea(&mut self) {
        for s in self.fauna.take_stings() {
            if let Some(i) = self.clients.iter().position(|c| c.id == s.client)
                && self.survives(i)
                && self.alive(i)
            {
                self.clients[i].send(ServerMsg::Shove(s.push.as_vec3().to_array()));
                self.hurt(i, Harm::Animal, s.halves);
            }
        }
        self.mind_lines();
        if self.ticks.is_multiple_of(8)
            && let Some((id, at)) = self.fauna.next_pool(self.ticks / 8)
        {
            let section =
                brickstead_common::lattice::SectionPos::containing(at.floor().as_i64vec3());
            if self.fauna.lives_at(at) {
                self.fauna.set_pool(id, Some(None));
            } else if self.world.section_arc(section).is_some() {
                let pool = self.pool_at(at);
                self.fauna.set_pool(id, pool.map(Some));
            }
        }
    }

    /// Tell the animals where hulls are in the water near players.
    pub(crate) fn show_hulls(&mut self) {
        const CELL: f64 = 1500.0;
        let cell = |p: DVec3| ((p.x / CELL).floor() as i64, (p.z / CELL).floor() as i64);
        let near: HashSet<(i64, i64)> = (self.clients.iter().filter_map(|c| c.pos))
            .flat_map(|p| {
                let (x, z) = cell(p);
                (0..9).map(move |k| (x + k % 3 - 1, z + k / 3 - 1))
            })
            .collect();
        let mut hulls = std::mem::take(&mut self.fauna.bands.hulls);
        hulls.clear();
        for c in &self.constructs {
            let (mid, _) = self.physics.pose(c.body);
            if !near.contains(&cell(mid)) {
                continue;
            }
            let b = self.physics.bounds(c.body);
            let (lo, hi) = (b.min.as_dvec3(), b.max.as_dvec3());
            let keel = lo.lerp(hi, 0.5).with_y(lo.y + 2.0);
            if !self.world.wet_at(keel) {
                continue;
            }
            // A few along it, if it's long.
            let long = if hi.x - lo.x > hi.z - lo.z {
                DVec3::X * (hi.x - lo.x)
            } else {
                DVec3::Z * (hi.z - lo.z)
            };
            let n = (long.length() / 220.0).ceil().clamp(1.0, 5.0) as u32;
            for k in 0..n {
                let part = (k as f64 + 0.5) / n as f64 - 0.5;
                // (Each is something of its own to be afraid of.)
                hulls.push((c.id << 3 | k, keel + long * part));
            }
        }
        self.fauna.bands.hulls = hulls;
    }
}
