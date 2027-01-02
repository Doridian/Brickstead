//! Survival (docs/survival.md): what players carry, how long mining takes
//! them, what hurts them, and dying. In a creative world none of it does
//! anything.
//!
//! What a player's own moves do to them (falling, drowning) their game says,
//! as it's the one that moves them. All they get and give is decided here.

use std::collections::{HashMap, VecDeque};

use brickstead_common::colour::DARK_GREY;
use brickstead_common::goals::{Feat, Progress};
use brickstead_common::lattice::{
    MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, UNITS_PER_STUD, WorldBox, exists, split,
};
use brickstead_common::layer::Layer;
use brickstead_common::protocol::{EditOp, PlayerId, REACH, ServerMsg, WireBrick};
use brickstead_common::rules::Death;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, ShapeId};
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::gear::Kit;
use brickstead_common::survival::health::{Harm, Health};
use brickstead_common::water::Q;
use brickstead_common::world::{Brick, BrickKey};
use glam::swizzles::Vec3Swizzles as _;
use glam::{DVec3, I64Vec3, IVec2};

use crate::saving::{LIVES_FILE, LIVES_MAGIC, LIVES_MAGIC_1, read_with};
use crate::{Saves, Server, TICK_HZ};

/// A brick may be done this many ticks early: messages don't take equally
/// long. It isn't gained again with every one ([`AtWork::busy_until`]).
const EARLY: f64 = 6.0;
/// At most so many edits wait till they're due, and so many bricks just
/// built come down at once again.
const MOST_LATE: usize = 16;
const JUST_BUILT: usize = 64;
/// Where someone says they are and where they are by now, apart (units).
const MOVED_ON: f64 = 250.0;
/// Faster than this (units a second), nobody gets along or up on foot, on a
/// rope or gliding. Falling isn't minded.
const FASTEST: f64 = 7000.0;
/// So far (units) they may be ahead of that, in all and not with every
/// message: what's said while the network stalls comes at once.
const AHEAD: f64 = 2.0 * FASTEST;
/// However long (seconds) they've said nothing, they've come no further than
/// in this: standing still isn't said.
const SILENT: f64 = 3.0;
/// Whoever drives is no further than this (units) from what they drive: they
/// see where it was a moment ago.
const ABOARD: f64 = 3000.0;
/// Ticks after getting up (or joining), and having the land round about, in
/// which nothing hurts: unless they hit someone. With the network slow that
/// land takes a while, but it's not waited for longer than till they've been
/// safe for so long in all.
const SAFE: u64 = 3 * TICK_HZ as u64;
pub(crate) const SAFE_AT_MOST: u64 = 15 * TICK_HZ as u64;
/// How long it is till who's moved by a mod is kept safe for that again: moved
/// all the time, nothing would ever hurt them.
const SAFE_AGAIN: u64 = 120 * TICK_HZ as u64;
/// The land round about: so many sections to each side. They have it with no
/// more messages than this on their way to them.
const ROUND_ABOUT: i32 = 2;
const HAS_IT: usize = 30;
/// A dropped bag is only its owner's for so long, in ticks; and is taken up
/// from so near (units).
const OWN: u64 = 10 * 60 * TICK_HZ as u64;
const PICKED: f64 = 90.0;
/// So many bags lie about at most: the oldest goes for another.
const MOST_DROPPED: usize = 200;
/// How far down (units) it's looked for what's under one: the land there may
/// have to be made first, and the tick waits.
const DEEPEST: i64 = 10_000;
/// Ticks between two looks at who's by a bag.
const LOOKS: u64 = 10;
/// A blow by hand: how far it reaches (units), ticks from one to the next,
/// and how hard it pushes (units a second).
const ARM: f64 = 170.0;
const BLOWS: u64 = TICK_HZ as u64 / 2;
const PUSH: f64 = 260.0;

#[derive(Default)]
pub(crate) struct Life {
    pub bag: Bag,
    pub health: Health,
    /// Where the bed is that they get up by (`beds.rs`).
    pub bed: Option<[i64; 3]>,
    /// How far they've got with their goals.
    pub goals: Progress,
}

/// A bag lying where somebody died.
#[derive(Clone, Debug, bitcode::Encode, bitcode::Decode)]
struct Dropped {
    at: [f64; 3],
    bag: Bag,
    owner: PlayerId,
    /// From this tick on it's anyone's.
    opens: u64,
}

/// With their half hearts, and where their bed is.
type LifeBefore = (PlayerId, Bag, u8, Option<[i64; 3]>);

#[derive(bitcode::Encode, bitcode::Decode)]
struct Saved {
    /// And their goals, by name.
    lives: Vec<(LifeBefore, Vec<(String, u32)>)>,
    dropped: Vec<Dropped>,
}

/// The form of [`LIVES_MAGIC_1`].
#[derive(bitcode::Encode, bitcode::Decode)]
struct Saved1 {
    lives: Vec<LifeBefore>,
    dropped: Vec<Dropped>,
}

/// What's in the file, of either form.
fn read_lives(data: &[u8]) -> Result<Saved, String> {
    if let Some(rest) = data.strip_prefix(LIVES_MAGIC) {
        return bitcode::decode(rest).map_err(|e| e.to_string());
    }
    let Some(rest) = data.strip_prefix(LIVES_MAGIC_1) else {
        return Err("it's of another version".into());
    };
    let old: Saved1 = bitcode::decode(rest).map_err(|e| e.to_string())?;
    Ok(Saved {
        lives: old.lives.into_iter().map(|l| (l, Vec::new())).collect(),
        dropped: old.dropped,
    })
}

/// Everyone who has ever been here, and the bags lying about.
#[derive(Default)]
pub(crate) struct Lives {
    pub all: HashMap<PlayerId, Life>,
    dropped: Vec<Dropped>,
    pub unsaved: bool,
}

impl Lives {
    pub fn load(saves: &mut Option<Box<dyn Saves>>) -> Self {
        let saved = read_with(saves, LIVES_FILE, |s| s.load_lives(), read_lives);
        let Some(saved) = saved else {
            return Self::default();
        };
        let life = |((id, mut bag, halves, bed), goals): (LifeBefore, Vec<_>)| {
            bag.sort();
            let health = Health::of(halves);
            let goals = Progress(goals.into_iter().collect());
            let life = Life {
                bag,
                health,
                bed,
                goals,
            };
            (id, life)
        };
        let mut dropped = saved.dropped;
        dropped.iter_mut().for_each(|d| d.bag.sort());
        Self {
            all: saved.lives.into_iter().map(life).collect(),
            dropped,
            unsaved: false,
        }
    }

    /// What's in the bags lying about.
    #[cfg(test)]
    pub fn dropped_bags(&self) -> impl Iterator<Item = &Bag> {
        self.dropped.iter().map(|d| &d.bag)
    }

    /// As it was saved before there were goals.
    #[cfg(test)]
    pub fn to_save_1(&self) -> Vec<u8> {
        let life = |(id, l): (&PlayerId, &Life)| (*id, l.bag.clone(), l.health.halves, l.bed);
        let mut data = LIVES_MAGIC_1.to_vec();
        data.extend(bitcode::encode(&Saved1 {
            lives: self.all.iter().map(life).collect(),
            dropped: self.dropped.clone(),
        }));
        data
    }

    pub fn to_save(&self) -> Vec<u8> {
        let life = |(id, l): (&PlayerId, &Life)| {
            let goals = l.goals.0.iter().map(|(name, n)| (name.clone(), *n));
            let before = (*id, l.bag.clone(), l.health.halves, l.bed);
            (before, goals.collect())
        };
        let mut data = LIVES_MAGIC.to_vec();
        data.extend(bitcode::encode(&Saved {
            lives: self.all.iter().map(life).collect(),
            dropped: self.dropped.clone(),
        }));
        data
    }
}

/// What a client's about, for as long as they're here.
#[derive(Default)]
pub(crate) struct AtWork {
    /// The brick they're mining, and since what tick.
    mining: Option<(BrickKey, u64)>,
    /// The tick by which all they've mined so far takes them.
    busy_until: f64,
    /// Edits asked for before they were due: when they are, and their
    /// numbers.
    late: Vec<(u64, u32, EditOp)>,
    /// What they built last, which comes down again at once: it was
    /// likely put wrong.
    built: VecDeque<BrickKey>,
    /// The bag's changed since they were told.
    pub bag_unsent: bool,
    /// When they were last told that it's full.
    full_told: Option<u64>,
    /// Where they last were, and when.
    pub was: Option<(DVec3, u64)>,
    /// How far they were ahead of the fastest one can be, then.
    ahead: f64,
    /// How fast they went by that (units a second), and when something
    /// last ran into them.
    pub speed: DVec3,
    pub run_over: u64,
    /// Nothing hurts them till then; and since when that's put off, as they
    /// wait for the land round them.
    safe_until: u64,
    pub waits_since: Option<u64>,
    /// When they were last kept safe as a mod moved them.
    moved_safe: Option<u64>,
    hit_at: u64,
    /// The part of a half heart their armour has let through so far.
    owed: f32,
    /// Where they were when their goals were last looked at, and what's
    /// over of a metre since.
    pub looked_at: Option<DVec3>,
    pub metres: f64,
    /// When they last built or mined something.
    pub built_at: Option<u64>,
    /// How dangerous it is where they are (`wilds.rs`).
    pub danger: u8,
    /// The tick that was looked at.
    pub danger_seen: Option<u64>,
    /// The line they've cast (`angling.rs`).
    pub line: Option<crate::angling::Cast>,
}

impl AtWork {
    /// A mod puts them at `to`, where they may have to wait for the land.
    pub(crate) fn is_moved(&mut self, to: DVec3, now: u64) {
        self.was = Some((to, now));
        if self.moved_safe.is_none_or(|t| now >= t + SAFE_AGAIN) {
            (self.moved_safe, self.waits_since) = (Some(now), Some(now));
        }
    }

    /// Whether they've only just built it, so that it comes down at once.
    pub(crate) fn just_built(&self, key: &BrickKey) -> bool {
        self.built.contains(key)
    }

    /// They're to be told what's in their bag.
    pub(crate) fn tell_bag(&mut self) {
        self.bag_unsent = true;
    }

    /// Something that's to be mined from `now` on, taking so many ticks:
    /// when that's through, after all else they're at.
    pub(crate) fn busy_for(&mut self, now: f64, takes: f64) -> f64 {
        self.busy_until = self.busy_until.max(now) + takes;
        self.busy_until
    }
}

impl Server {
    pub(crate) fn life(&mut self, i: usize) -> Option<&mut Life> {
        let player = self.clients[i].player?;
        Some(self.lives.all.entry(player).or_default())
    }

    /// The gear client `i` has: none where there's no survival.
    pub(crate) fn kit(&self, i: usize) -> Kit {
        let life = (self.clients[i].player).and_then(|p| self.lives.all.get(&p));
        life.filter(|_| self.survives(i))
            .map_or_else(Kit::default, |l| Kit::of(&l.bag))
    }

    /// Whether client `i` can do anything: not while they're dead.
    pub(crate) fn alive(&self, i: usize) -> bool {
        let life = (self.clients[i].player).and_then(|p| self.lives.all.get(&p));
        !self.survives(i) || life.is_none_or(|l| l.health.alive())
    }

    fn near(&self, i: usize, at: I64Vec3, far: f64) -> bool {
        let pos = self.clients[i].pos;
        pos.is_some_and(|p| p.distance(at.as_dvec3()) < far + MOVED_ON)
    }

    /// Whether client `i` can get at what's at `at` with their hands.
    pub(crate) fn may_use(&self, i: usize, at: I64Vec3) -> bool {
        let far = REACH + MAX_BRICK_EXTENT as f64;
        exists(at) && (!self.survives(i) || (self.alive(i) && self.near(i, at, far)))
    }

    /// Client `i` asks for an edit, and its land is there: in survival it
    /// may have to wait till they can have done it, and takes or gives what
    /// it's made of.
    pub(crate) fn asks_now(&mut self, i: usize, seq: u32, op: EditOp) {
        if !self.survives(i) {
            self.edit(i, seq, op);
            return;
        }
        let due = self.due(i, op);
        match due {
            Some(due) if due <= self.ticks => self.do_edit(i, seq, op),
            Some(due) if self.clients[i].at_work.late.len() < MOST_LATE => {
                self.clients[i].at_work.late.push((due, seq, op));
            }
            _ => self.refuse(i, seq),
        }
    }

    /// Client `i` can't do what they've counted on having done.
    fn refuse(&mut self, i: usize, seq: u32) {
        let c = &mut self.clients[i];
        c.send(ServerMsg::Rejected { seq });
        c.at_work.bag_unsent = true;
    }

    /// The edits of client `i` that wait won't be made.
    fn refuse_late(&mut self, i: usize) {
        for (_, seq, _) in std::mem::take(&mut self.clients[i].at_work.late) {
            self.refuse(i, seq);
        }
        for seq in self.clients[i].waiting.drain() {
            self.refuse(i, seq);
        }
    }

    /// The brick `w` names, if it's there.
    pub(crate) fn brick_there(&mut self, w: &WireBrick) -> Option<Brick> {
        let key = w.key(&self.reg)?;
        self.load(split(key.pos).0);
        let r = self.world.find(&self.reg, key)?;
        self.world.get(r)
    }

    /// The tick from which client `i` may make `op`, if at all.
    fn due(&mut self, i: usize, op: EditOp) -> Option<u64> {
        let now = self.ticks;
        let at = match op {
            EditOp::Place(w) | EditOp::Remove(w) | EditOp::Configure { brick: w, .. } => {
                w.position()
            }
            // (One end's enough: they're strung from afar.)
            EditOp::Cable(c) | EditOp::Uncable(c) if self.may_use(i, c.a()) => c.a(),
            EditOp::Cable(c) | EditOp::Uncable(c) => c.b(),
        };
        if !self.may_use(i, at) {
            return None;
        }
        match op {
            EditOp::Place(w) => {
                let kind = w.brick(&self.reg)?.kind;
                let player = self.clients[i].player?;
                let bag = &self.lives.all.get(&player)?.bag;
                (bag.enough_for(&self.reg, kind) > 0).then_some(now)
            }
            EditOp::Remove(w) => {
                let brick = self.brick_there(&w)?;
                let kit = self.kit(i);
                let work = &mut self.clients[i].at_work;
                if work.built.contains(&brick.key()) {
                    return Some(now);
                }
                let (_, since) = work.mining.filter(|m| m.0 == brick.key())?;
                let shape = self.reg.get(brick.kind.shape)?;
                let takes = kit.seconds(shape, &brick)? * TICK_HZ as f32;
                let done = work.busy_until.max(since as f64) + takes as f64;
                work.busy_until = done;
                Some((done - EARLY).max(0.0).ceil() as u64)
            }
            EditOp::Cable(_) | EditOp::Uncable(_) | EditOp::Configure { .. } => Some(now),
        }
    }

    /// Make an edit that's due, and settle up for it.
    fn do_edit(&mut self, i: usize, seq: u32, op: EditOp) {
        // (It may have changed while this waited, or been mined by another.)
        let brick = match op {
            EditOp::Remove(w) => self.brick_there(&w),
            EditOp::Place(w) => w.brick(&self.reg),
            _ => None,
        };
        if !self.edit(i, seq, op) {
            // (They've counted on it.)
            self.clients[i].at_work.bag_unsent = true;
            return;
        }
        let Some(b) = brick else {
            return;
        };
        self.clients[i].at_work.bag_unsent = true;
        let built = matches!(op, EditOp::Place(_));
        let full = !self.settle_up(i, &b, built);
        if built {
            self.did_build(i, &b);
            return;
        }
        let found = b.flags.contains(BrickFlags::NATURAL);
        let work = &mut self.clients[i].at_work;
        if full {
            let again = 30 * TICK_HZ as u64;
            if work.full_told.is_none_or(|t| self.ticks > t + again) {
                work.full_told = Some(self.ticks);
                self.clients[i].send(ServerMsg::Chat("your bag is full".into()));
            }
        }
        // (What somebody built isn't found: it'd be mined over and over.)
        if found {
            self.did(i, Feat::Mined(b.kind.colour));
        }
        self.finds_more(i, &b);
    }

    /// Client `i` has built `b`, or mined it: what it takes or gives goes out
    /// of their bag or into it. False if there wasn't room for it all.
    pub(crate) fn settle_up(&mut self, i: usize, b: &Brick, built: bool) -> bool {
        let Some(player) = self.clients[i].player else {
            return true;
        };
        let bag = &mut self.lives.all.entry(player).or_default().bag;
        let work = &mut self.clients[i].at_work;
        work.built_at = Some(self.ticks);
        self.lives.unsaved = true;
        if built {
            bag.spend(&self.reg, b.kind);
            work.built.push_back(b.key());
            if work.built.len() > JUST_BUILT {
                work.built.pop_front();
            }
            return true;
        }
        // (Started on once, it's mined once.)
        work.mining.take_if(|m| m.0 == b.key());
        let given = b.flags.contains(BrickFlags::GIVEN);
        let all = given || bag.gather(&self.reg, b.kind);
        // Whoever built it, what's put there next isn't it.
        for c in &mut self.clients {
            c.at_work.built.retain(|k| *k != b.key());
        }
        all
    }

    /// Client `i` starts on a brick, or stops.
    pub(crate) fn mine(&mut self, i: usize, brick: Option<WireBrick>) {
        let key = brick.and_then(|w| w.key(&self.reg));
        self.clients[i].at_work.mining = key.map(|k| (k, self.ticks));
    }

    /// Make a part for client `i` to hold.
    pub(crate) fn make(&mut self, i: usize, shape: u16) {
        if !self.survives(i) || !self.alive(i) {
            return;
        }
        let Some(player) = self.clients[i].player else {
            return;
        };
        let kind = BrickKind {
            shape: ShapeId(shape),
            colour: DARK_GREY,
        };
        let life = self.lives.all.entry(player).or_default();
        let made = life.bag.make(&self.reg, kind);
        // (Told either way: they may have thought they could.)
        self.clients[i].at_work.bag_unsent = true;
        if made {
            self.lives.unsaved = true;
            let name = self.reg.get(kind.shape).map(|s| s.name.clone());
            self.did(i, Feat::Made(&name.unwrap_or_default()));
        }
    }

    /// Client `i` is in creative from now on: nothing waits any more, and
    /// they aren't dead.
    pub(crate) fn end_survival(&mut self, i: usize) {
        self.refuse_late(i);
        if let Some(life) = self.life(i)
            && !life.health.alive()
        {
            life.health = Health::default();
            self.lives.unsaved = true;
        }
    }

    /// Tell client `i`, who's just come, how they are and what they have.
    pub(crate) fn tell_life(&mut self, i: usize) {
        let now = self.ticks;
        if !self.survives(i) {
            return;
        }
        // (What was built for nothing isn't undone for what it's made of.)
        self.drop_works(i);
        let Some(life) = self.life(i) else {
            return;
        };
        let (bag, halves, goals) = (life.bag.clone(), life.health.halves, life.goals.told());
        let c = &mut self.clients[i];
        c.at_work = AtWork {
            safe_until: now + SAFE,
            waits_since: Some(now),
            was: c.pos.map(|at| (at, now)),
            ..Default::default()
        };
        c.send(ServerMsg::Bag(bag));
        c.send(ServerMsg::Health(halves, None));
        c.send(ServerMsg::Goals(goals));
        let dropped = self.dropped_msg();
        self.clients[i].send(dropped);
    }

    fn dropped_msg(&self) -> ServerMsg {
        let at = |d: &Dropped| DVec3::from_array(d.at);
        ServerMsg::Dropped(self.lives.dropped.iter().map(at).collect())
    }

    fn tell_dropped(&mut self) {
        let msg = self.dropped_msg();
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
        self.lives.unsaved = true;
    }

    /// Client `i` stays safe while they wait for the land round them.
    fn keep_safe(&mut self, i: usize) {
        let now = self.ticks;
        let c = &mut self.clients[i];
        let Some(since) = c.at_work.waits_since else {
            return;
        };
        let most = since + SAFE_AT_MOST;
        c.at_work.safe_until = (now + SAFE).min(most);
        let has_land = c.end.unsent() + c.out.len() <= HAS_IT
            && c.pos.is_some_and(|p| {
                let at = SectionPos::containing(p.floor().as_i64vec3()).0;
                let round = -ROUND_ABOUT..=ROUND_ABOUT;
                (round
                    .clone()
                    .flat_map(|x| round.clone().map(move |z| IVec2::new(x, z))))
                .all(|d| c.sent.contains_key(&(Layer::of(at.y), at.xz() + d)))
            });
        if has_land || now >= most {
            c.at_work.waits_since = None;
        }
    }

    /// Something their own game says hurt client `i`.
    pub(crate) fn hurt_self(&mut self, i: usize, harm: Harm, halves: u8) {
        if matches!(harm, Harm::Fall | Harm::Drowning | Harm::Heat | Harm::Crash) {
            self.hurt(i, harm, halves);
        }
    }

    /// Client `i` loses `halves` half hearts, and maybe the last.
    pub(crate) fn hurt(&mut self, i: usize, harm: Harm, halves: u8) {
        if !self.survives(i)
            || halves == 0
            || !self.alive(i)
            || self.ticks < self.clients[i].at_work.safe_until
        {
            return;
        }
        let kit = self.kit(i);
        let halves = kit.through(harm, halves, &mut self.clients[i].at_work.owed);
        let Some(life) = self.life(i) else {
            return;
        };
        let died = life.health.hurt(halves);
        let left = life.health.halves;
        self.lives.unsaved = true;
        self.clients[i].send(ServerMsg::Health(left, Some(harm)));
        if died {
            self.die(i, harm);
        }
    }

    fn die(&mut self, i: usize, harm: Harm) {
        self.clients[i].at_work.mining = None;
        self.refuse_late(i);
        self.stop_works(i);
        let c = &mut self.clients[i];
        let (id, eye) = (c.id, c.pos);
        let (posture, player) = (c.posture, c.player);
        let line = harm.told(&c.name);
        log::info!("{line}");
        self.release(id);
        self.chat(line);
        let (Some(eye), Some(player)) = (eye, player) else {
            return;
        };
        if self.rules.death != Death::Drop {
            return;
        }
        let mine = &mut self.lives.all.entry(player).or_default().bag;
        // (Gear is never lost.)
        let gear = mine.split_gear();
        let bag = std::mem::replace(mine, gear);
        self.clients[i].at_work.bag_unsent = true;
        if bag.is_empty() {
            return;
        }
        if self.lives.dropped.len() >= MOST_DROPPED {
            self.lives.dropped.remove(0);
        }
        let at = self.comes_down(eye - DVec3::Y * posture.eye());
        self.lives.dropped.push(Dropped {
            at: at.to_array(),
            bag,
            owner: player,
            opens: self.ticks + OWN,
        });
        self.tell_dropped();
    }

    /// The last bag moved to `p`, and where they all lie, for tests.
    #[cfg(test)]
    pub(crate) fn lay_bag(&mut self, p: DVec3) {
        self.lives.dropped.last_mut().expect("a bag").at = p.to_array();
        self.lives.unsaved = true;
    }

    #[cfg(test)]
    pub(crate) fn bags(&self) -> Vec<DVec3> {
        let at = |d: &Dropped| DVec3::from_array(d.at);
        self.lives.dropped.iter().map(at).collect()
    }

    /// Bags that lay in what's rock by now (`old_void.rs`) are put on the
    /// ground over them: shut in down there nobody would find them.
    pub(crate) fn dig_out_bags(&mut self) {
        for d in 0..self.lives.dropped.len() {
            let at = DVec3::from_array(self.lives.dropped[d].at);
            if !self.is_shut_in(at + DVec3::Y * 10.0) {
                continue;
            }
            let ground = self.wg.surface_height(at.x as i64, at.z as i64);
            let up = self.comes_down(at.with_y(ground as f64 + 200.0));
            self.lives.dropped[d].at = up.to_array();
            self.lives.unsaved = true;
        }
    }

    /// Where a bag dropped at `p` comes to lie: on what's under it, solid or
    /// not. Up in the air (out of a vehicle, say) nobody would get at it.
    fn comes_down(&mut self, p: DVec3) -> DVec3 {
        const HIGH: i64 = SECTION_SIZE as i64 / 2;
        const STUD: i64 = UNITS_PER_STUD as i64;
        let from = p.floor().as_i64vec3();
        for k in 0..DEEPEST / HIGH {
            let top = from.y - k * HIGH;
            // (Half a player to each side: they may stand on an edge.)
            let under = WorldBox {
                min: I64Vec3::new(from.x - 5, top - HIGH, from.z - 5),
                max: I64Vec3::new(from.x + 5, top + 1, from.z + 5),
            };
            self.load_around(under);
            let mut on = None;
            self.world.query(&self.reg, under, |_, b| {
                let Some(shape) = self.reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                    return;
                };
                for o in shape.placed_boxes(b.orient).map(|o| o.to_world(b.pos)) {
                    if o.intersects(under) {
                        on = on.max(Some(o.max.y.min(from.y)));
                    }
                }
            });
            let (x, z) = (from.x.div_euclid(STUD), from.z.div_euclid(STUD));
            let wet = self.world.fluid_spans(x, z, under.min.y * Q, top * Q);
            let wet = wet.iter().filter(|f| !f.3.rises()).map(|f| f.1 / Q).max();
            if let Some(y) = on.max(wet) {
                return p.with_y(p.y.min(y as f64));
            }
        }
        p
    }

    /// Client `i`, dead, gets up by their bed, or at the world's spawn.
    pub(crate) fn rise(&mut self, i: usize) {
        if self.alive(i) {
            return;
        }
        let bed = self.by_their_bed(i);
        let at = bed.unwrap_or_else(|| self.free_spawn(i));
        let now = self.ticks;
        if let Some(life) = self.life(i) {
            life.health = Health::default();
            let halves = life.health.halves;
            let c = &mut self.clients[i];
            // (What they still say of where they lay is sent back.)
            c.at_work.was = Some((at, now));
            c.at_work.safe_until = now + SAFE;
            c.at_work.waits_since = Some(now);
            c.send(ServerMsg::Health(halves, None));
            c.send(ServerMsg::Place(at));
            self.lives.unsaved = true;
            self.moved(i, at);
        }
    }

    /// Whether a blow from one player may hurt another.
    pub(crate) fn can_fight(&self, i: usize, k: usize) -> bool {
        self.rules.fighting
            && i != k
            && self.survives(i)
            && self.survives(k)
            && self.alive(i)
            && self.alive(k)
            && self.ticks >= self.clients[k].at_work.safe_until
    }

    /// Whoever attacks gives up the shelter they had on joining.
    pub(crate) fn attacks(&mut self, i: usize) {
        let work = &mut self.clients[i].at_work;
        (work.safe_until, work.waits_since) = (0, None);
    }

    /// Client `i` hits player `id`.
    pub(crate) fn hit(&mut self, i: usize, id: u32) {
        let c = &self.clients[i];
        let Some(k) = self.clients.iter().position(|o| o.id == id && !o.gone) else {
            return;
        };
        if !self.can_fight(i, k) || self.ticks < c.at_work.hit_at + BLOWS {
            return;
        }
        let (Some(from), Some(to)) = (c.pos, self.clients[k].pos) else {
            return;
        };
        if from.distance(to) > ARM + MOVED_ON / 2.0 {
            return;
        }
        let work = &mut self.clients[i].at_work;
        work.hit_at = self.ticks;
        self.attacks(i);
        let push = (to - from).with_y(0.0).normalize_or_zero() * PUSH + DVec3::Y * PUSH / 2.0;
        self.clients[k].send(ServerMsg::Shove(push.as_vec3().to_array()));
        self.hurt(k, Harm::Player, self.kit(i).blow_to_player());
    }

    /// Client `i` hits foe `id`.
    pub(crate) fn hit_foe(&mut self, i: usize, id: u16) {
        if !self.rules_for(i).foes()
            || !self.alive(i)
            || self.ticks < self.clients[i].at_work.hit_at + BLOWS
        {
            return;
        }
        let (client, now) = (self.clients[i].id, self.fauna_now());
        let (reach, blow) = (ARM + MOVED_ON / 2.0, self.kit(i).blow());
        if self.fauna.strike_foe(client, id, blow, reach, now) {
            let work = &mut self.clients[i].at_work;
            work.hit_at = self.ticks;
            self.attacks(i);
        }
    }

    /// Whether foes go for client `i`: not while nothing hurts them.
    pub(crate) fn is_prey(&self, i: usize) -> bool {
        let c = &self.clients[i];
        let life = c.player.and_then(|p| self.lives.all.get(&p));
        self.rules_for(i).foes()
            && !c.gone
            && life.is_none_or(|l| l.health.alive())
            && self.ticks >= c.at_work.safe_until
    }

    /// Client `i` gets what's in `got`, as far as there's room.
    pub(crate) fn put_in_bag(&mut self, i: usize, got: &mut Bag) {
        let Some(player) = self.clients[i].player else {
            return;
        };
        let bag = &mut self.lives.all.entry(player).or_default().bag;
        bag.take_from(&self.reg, got);
        self.lives.unsaved = true;
        self.clients[i].at_work.bag_unsent = true;
    }

    /// Whether client `i` could be at `p`, going by where they were. If
    /// not they're put back there. (It's there against the plainest of
    /// cheats: walls and the way up aren't looked at.)
    pub(crate) fn could_be(&mut self, i: usize, p: DVec3) -> bool {
        if !p.is_finite() || !exists(p.as_i64vec3()) {
            return false;
        }
        if !self.survives(i) {
            return true;
        }
        if !self.alive(i) {
            // (Where they died is what they see till they get up.)
            return false;
        }
        let now = self.ticks;
        let id = self.clients[i].id;
        let ridden =
            (self.constructs.iter()).find(|k| k.ride.as_ref().is_some_and(|r| r.client == id));
        if let Some(body) = ridden.map(|k| k.body) {
            if self.distance_to(body, p) > ABOARD {
                let at = self.physics.pose(body).0;
                self.clients[i].at_work.was = Some((at, now));
                return false;
            }
        } else if let Some((was, then)) = self.clients[i].at_work.was {
            let c = &mut self.clients[i];
            let secs = (now - then) as f64 / TICK_HZ as f64;
            let could = FASTEST * secs.min(SILENT);
            let by = p - was;
            let went = by.with_y(0.0).length().max(by.y);
            let ahead = (c.at_work.ahead + went - could).max(0.0);
            if ahead > AHEAD {
                c.send(ServerMsg::Place(was));
                return false;
            }
            c.at_work.ahead = ahead;
        }
        let c = &mut self.clients[i];
        if let Some((was, then)) = c.at_work.was
            && now > then
        {
            c.at_work.speed = (p - was) * TICK_HZ as f64 / (now - then) as f64;
        }
        c.at_work.was = Some((p, now));
        true
    }

    /// The tick's share of it: edits that are due, mending, and bags.
    pub(crate) fn live(&mut self) {
        if !(0..self.clients.len()).any(|i| self.survives(i)) {
            return;
        }
        for i in 0..self.clients.len() {
            if !self.survives(i) {
                continue;
            }
            self.keep_safe(i);
            let now = self.ticks;
            let late = &mut self.clients[i].at_work.late;
            let due: Vec<_> = late.extract_if(.., |l| l.0 <= now).collect();
            for (_, seq, op) in due {
                self.do_edit(i, seq, op);
            }
            let Some(life) = self.life(i) else {
                continue;
            };
            if life.health.rest(1.0 / TICK_HZ as f32) {
                let halves = life.health.halves;
                self.clients[i].send(ServerMsg::Health(halves, None));
                self.lives.unsaved = true;
            }
        }
        if self.ticks.is_multiple_of(LOOKS) {
            self.pick_up();
        }
        self.look_at_goals();
        for i in 0..self.clients.len() {
            if std::mem::take(&mut self.clients[i].at_work.bag_unsent)
                && let Some(life) = self.life(i)
            {
                let bag = life.bag.clone();
                self.clients[i].send(ServerMsg::Bag(bag));
            }
        }
    }

    /// Bags lying about go to who's by them.
    fn pick_up(&mut self) {
        let mut any = false;
        for d in 0..self.lives.dropped.len() {
            for i in 0..self.clients.len() {
                let bag = &self.lives.dropped[d];
                let (Some(eye), Some(player)) = (self.clients[i].pos, self.clients[i].player)
                else {
                    continue;
                };
                let feet = eye - DVec3::Y * self.clients[i].posture.eye();
                if feet.distance(DVec3::from_array(bag.at)) > PICKED
                    || (bag.owner != player && self.ticks < bag.opens)
                    || !(self.survives(i) && self.alive(i))
                {
                    continue;
                }
                let bag = &mut self.lives.dropped[d].bag;
                let before = bag.full(&self.reg);
                let mine = &mut self.lives.all.entry(player).or_default().bag;
                mine.take_from(&self.reg, bag);
                if bag.full(&self.reg) < before {
                    self.clients[i].at_work.bag_unsent = true;
                    self.lives.unsaved = true;
                }
                any |= bag.is_empty();
            }
        }
        if any {
            self.lives.dropped.retain(|d| !d.bag.is_empty());
            self.tell_dropped();
        }
    }
}
