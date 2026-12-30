//! The boats tied up at harbours' jetties (`worldgen::Berth`): constructs,
//! put out when a player first comes near and put away once nobody is, so
//! they cost nothing till then and aren't saved. That's until a player does
//! something to one (sets it down, or takes off a rope of its): from then on
//! it's a construct like any other, saved with them, and its berth is noted
//! as taken, never to be filled again. The jets in airstrips' hangars are
//! berths as well, with no ropes: they're a player's once driven or pushed.

use std::collections::{HashMap, HashSet};

use brickstead_common::cable::{self, Cable, CableKind, Mooring};
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, UNITS_PER_STUD, WorldBox};
use brickstead_common::layer::Layer;
use brickstead_common::orientation::Dir;
use brickstead_common::rules::Storms;
use brickstead_worldgen::swell::{SURGE, Sea};
use brickstead_worldgen::weather::whirl;
use brickstead_worldgen::{Berth, weather};
use glam::{DVec3, I64Vec3, IVec2};

use crate::Server;
use crate::ahead::Job;
use crate::driving::BOARD_REACH;
use crate::gusts::MOVES;
use crate::physics::Tie;
use crate::sections::sections_round;

/// How often (ticks) boats are put out and away.
pub const INTERVAL: u64 = 6;

/// How near (units) somebody has to be for a boat at its berth to rock on a
/// calm sea: further off, its few centimetres can't be told from none. A city's
/// port has twenty boats, which take 1.4 ms of the tick.
pub const ROCKS: f64 = 1600.0;

pub struct Berths {
    /// Whether there are any: tests of other things do without.
    pub on: bool,
    /// Those whose boats players have taken (`Berth::at`).
    taken: HashSet<(i64, i64)>,
    /// Those in the columns some client has, still to be looked at.
    waiting: HashMap<IVec2, Vec<Berth>>,
}

impl Berths {
    pub fn new(taken: Vec<(i64, i64)>) -> Self {
        Self {
            on: !cfg!(test),
            taken: taken.into_iter().collect(),
            waiting: HashMap::new(),
        }
    }

    /// Those taken, to save.
    pub fn taken(&self) -> Vec<(i64, i64)> {
        let mut all: Vec<_> = self.taken.iter().copied().collect();
        all.sort_unstable();
        all
    }

    /// The berths of column `col` have been worked out.
    pub fn learn(&mut self, col: IVec2, berths: Vec<Berth>) {
        self.waiting.insert(col, berths);
    }
}

/// What column `col` of sections spans along x and z (units).
pub fn area(col: IVec2) -> ((i64, i64), (i64, i64)) {
    let s = SECTION_SIZE as i64;
    let span = |c: i32| (c as i64 * s, (c as i64 + 1) * s);
    (span(col.x), span(col.y))
}

/// The column of sections the berth at `at` (studs) is in.
fn column(at: (i64, i64)) -> IVec2 {
    let of = |v: i64| (v * UNITS_PER_STUD as i64).div_euclid(SECTION_SIZE as i64) as i32;
    IVec2::new(of(at.0), of(at.1))
}

/// `ropes` on a construct built round `centre`, as its body feels them.
pub fn ties(ropes: &[Mooring], centre: I64Vec3) -> Vec<Tie> {
    (ropes.iter())
        .map(|m| Tie {
            to: m.rope.a().as_dvec3(),
            at: (m.rope.b() - centre).as_dvec3(),
            length: m.length as f64,
        })
        .collect()
}

impl Server {
    /// Put boats out where clients have come near, and away where all have
    /// gone.
    pub(crate) fn tend_berths(&mut self) {
        if !self.berths.on {
            return;
        }
        let near: HashSet<IVec2> = (self.clients.iter())
            .flat_map(|c| c.sent.keys())
            .filter(|col| col.0 == Layer::Ground)
            .map(|col| col.1)
            .collect();
        self.berths.waiting.retain(|col, _| near.contains(col));
        for k in (0..self.constructs.len()).rev() {
            let berth = self.constructs[k].berth;
            if berth.is_some_and(|at| !near.contains(&column(at))) {
                let c = self.constructs.remove(k);
                self.take_away(&c);
            }
        }
        for col in near {
            let Some(berths) = self.berths.waiting.get_mut(&col) else {
                match &mut self.ahead {
                    Some(ahead) => ahead.ask(Job::Berths(col)),
                    None => {
                        let (x, z) = area(col);
                        let berths = self.wg.berths(&self.reg, x, z);
                        self.berths.learn(col, berths);
                    }
                }
                continue;
            };
            // Looked at once each time someone comes: what's left waits for
            // the land round it to be made.
            let berths = std::mem::take(berths);
            let left = (berths.into_iter())
                .filter(|b| !self.berths.taken.contains(&b.at) && !self.put_out(b))
                .collect();
            self.berths.learn(col, left);
        }
    }

    /// Put the boat of berth `b` out, if it may be. False if that can't be
    /// told yet.
    fn put_out(&mut self, b: &Berth) -> bool {
        let bounds = (b.bricks.iter())
            .map(|b| self.reach(b))
            .reduce(|a, b| WorldBox {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            });
        let Some(bounds) = bounds.filter(|_| !self.is_out(b.at)) else {
            return true;
        };
        let mut ready = true;
        for part in self.physics.surroundings(bounds) {
            for pos in sections_round(part) {
                ready &= self.is_ready(pos);
            }
        }
        if !ready {
            return false;
        }
        // Another boat's swung into its place: not yet.
        let afloat = self.constructs.iter().any(|c| {
            let o = self.physics.bounds(c.body);
            o.min.cmplt(bounds.max).all() && o.max.cmpgt(bounds.min).all()
        });
        if afloat {
            return false;
        }
        // Not into something built there since.
        let blocked = b.bricks.iter().any(|b| self.in_the_way(b));
        let ropes: Vec<Mooring> = (b.ropes.iter())
            .filter(|m| self.is_stud(m.rope.a(), m.rope.dir_a()))
            .copied()
            .collect();
        // (Nor adrift, its bollards gone.)
        if blocked || ropes.len() < b.ropes.len().min(1) {
            return true;
        }
        let k = self.add_construct(b.bricks.clone(), b.cables.clone(), HashMap::new(), None);
        self.constructs[k].berth = Some(b.at);
        self.moor(k, ropes);
        true
    }

    /// Whether the swell at `at` is hardly any, as in fair weather, and no
    /// tornado blows there: that takes boats nobody's near, too.
    pub(crate) fn lies_calm(&self, at: DVec3) -> bool {
        let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
        let look = weather::at(self.seed, at.x, at.z, secs, forced);
        let blown = |t: whirl::Twister| t.down > 0.0 && t.wind(at).length() >= MOVES;
        Sea::felt(
            self.seed,
            at.x,
            at.z,
            look,
            self.rules.storms == Storms::Damage,
        )
        .most()
            < 3.0 * SURGE
            && !(whirl::twisters(self.seed, at.x, at.z, secs, forced).into_iter()).any(blown)
    }

    fn is_out(&self, at: (i64, i64)) -> bool {
        self.constructs.iter().any(|c| c.berth == Some(at))
    }

    /// Whether section `pos` is loaded. What's quickly loaded is; what has
    /// to be generated is made ahead, if it can be.
    pub(crate) fn is_ready(&mut self, pos: SectionPos) -> bool {
        if self.loaded.contains(&pos) {
            return true;
        }
        self.settle_round(pos);
        if self.loaded.contains(&pos) {
            return true;
        }
        let saved = (self.saves.as_mut()).is_some_and(|s| !matches!(s.load(pos), Ok(None)));
        match &mut self.ahead {
            Some(ahead) if !saved && !self.modified.contains(&pos) => {
                ahead.ask(Job::Whole(pos));
                false
            }
            _ => {
                self.load(pos);
                true
            }
        }
    }

    /// Whether there's a stud in the world at `p`, facing `d`.
    fn is_stud(&self, p: I64Vec3, d: Dir) -> bool {
        let min = p - d.vec().as_i64vec3();
        let mut found = false;
        let at = WorldBox { min, max: min + 1 };
        self.world.query(&self.reg, at, |_, b| {
            found |= cable::exits_of(&self.reg, &b, CableKind::Rope)
                .is_some_and(|e| e.contains(&(p, d)));
        });
        found
    }

    /// Construct `k` is tied to the world by `ropes` now, and nothing else.
    pub(crate) fn moor(&mut self, k: usize, ropes: Vec<Mooring>) {
        let c = &mut self.constructs[k];
        if c.ropes == ropes {
            return;
        }
        self.physics.tie(c.body, ties(&ropes, c.centre));
        c.ropes = ropes;
        let msg = c.moored_msg();
        for client in &mut self.clients {
            client.send(msg.clone());
        }
        self.constructs_unsaved = true;
    }

    /// Construct `k` is a player's from now on, if it was a boat at a berth.
    pub(crate) fn take_berth(&mut self, k: usize) {
        if let Some(at) = self.constructs[k].berth.take() {
            self.berths.taken.insert(at);
            self.constructs_unsaved = true;
        }
    }

    /// Client `i` unties `rope` from construct `id`.
    pub(crate) fn untie(&mut self, i: usize, id: u32, rope: Cable) {
        let Some(eye) = self.clients[i].pos else {
            return;
        };
        let near = |p: DVec3| p.distance(eye) < BOARD_REACH;
        if let Some(k) = self.constructs.iter().position(|c| c.id == id)
            && (near(rope.a().as_dvec3())
                || self.distance_to(self.constructs[k].body, eye) < BOARD_REACH)
        {
            self.constructs[k].tended = self.ticks;
            self.drop_ropes(k, |r| *r == rope);
        }
    }

    /// What had the studs `gone` in the world is gone: ropes tied there fall
    /// off.
    pub(crate) fn untie_from(&mut self, gone: impl Fn(I64Vec3) -> bool) {
        for k in 0..self.constructs.len() {
            self.drop_ropes(k, |r| gone(r.a()));
        }
    }

    fn drop_ropes(&mut self, k: usize, off: impl Fn(&Cable) -> bool) {
        let ropes = &self.constructs[k].ropes;
        let left: Vec<Mooring> = ropes.iter().filter(|m| !off(&m.rope)).copied().collect();
        if left.len() < ropes.len() {
            self.take_berth(k);
            self.moor(k, left);
        }
    }
}
