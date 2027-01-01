//! Works: building much at once (docs/building.md §1). A client says what's
//! to be laid, taken down or painted, and it's done here a bit each tick, by
//! the same rules as single edits.
//!
//! A job goes in stages: what comes down, then what's swapped, then what's
//! laid, then cables. Laying starts with the lowest and tries each piece
//! once. What nothing holds yet is kept by where its studs are, and tried
//! again as soon as something's laid that it fits on, so all that can be held
//! is, in one go through the job, and nothing ever hangs in the air.
//!
//! What a job did is remembered, for undoing it: that's a job too, of the
//! opposite of each thing. Nothing's taken from the bag or put there but with
//! the piece it's for, so stopping, leaving or dying halfway gains nobody
//! anything and loses nothing.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use brickstead_common::cable::Cable;
use brickstead_common::connect;
use brickstead_common::goals::Feat;
use brickstead_common::lattice::WorldBox;
use brickstead_common::plan::{Bill, MAX_BRICKS, MAX_CABLES, MAX_SIZE};
use brickstead_common::protocol::works::{PART, Progress, Stage, Task, Want, Work};
use brickstead_common::protocol::{ServerMsg, WireBrick};
use brickstead_common::quick::{Map, Set};
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use brickstead_common::survival::bag::{Cost, cost};
use brickstead_common::survival::trowel::{self, TROWELS, Trowel};
use brickstead_common::world::{Brick, BrickKey};
use glam::{DVec3, I64Vec3};
// (The standard one there's none of in a browser, where this runs too.)
use web_time::Instant;

use crate::edits::Changing;
use crate::{Server, TICK_HZ};

mod laying;
mod whole;

use whole::Whole;

/// What's done of all jobs in a tick, by about how long each thing takes
/// (microseconds, `much_is_built_at_once`): looking at a piece,
/// putting one there or taking it out, the first change in a section, and
/// having to make a section.
/// (Counted, as a browser's own world has no clock for it. Elsewhere it's timed
/// too: small pieces packed closely take four times as long.)
///
/// With 40 players near, and one or ten building 20,000 or 5000 pieces each on
/// a busy machine, the longest tick took 15.3 ms, 9.9 of them the ticking
/// thread's own (0.3 with nothing going on), whether laying, painting or taking
/// down. By count alone it was up to 27, and 42 when all were looked at as they
/// were said. 20,000 are laid in under five seconds.
const A_TICK: usize = 4000;
const TIME: Duration = Duration::from_millis(5);
/// However long the sections changed in the last tick took to look over, this
/// much is left for the pieces.
const LEAST_TIME: Duration = Duration::from_millis(1);
const LOOK: usize = 1;
const CHANGE: usize = 10;
const SECTION: usize = 150;
const MAKE: usize = 1500;
/// So many jobs of a player wait at most, and so many pieces in them.
const MOST_JOBS: usize = 32;
const MOST_PIECES: usize = 2 * MAX_BRICKS;
/// So many are remembered, with so many pieces.
const MOST_KEPT: usize = 256;
const MOST_KEPT_PIECES: usize = 3 * MAX_BRICKS;
/// Ticks between two tries of what had to wait.
const AGAIN: u64 = 10;
/// Someone (or something) in the way is waited for so long (ticks).
const PATIENCE: u64 = 8 * TICK_HZ as u64;
/// A job that waits for longer lets fall what it took the hold from.
const HOLDS_ON: u64 = 10 * TICK_HZ as u64;
/// How a job gets on is said every so many ticks, and so is what's in the
/// bag meanwhile.
const SAYS: u64 = 6;
/// So many pieces at once are looked at for whether anything holds them.
const LOOSE: usize = 300;
/// Where someone says they are is a little behind (units).
const BEHIND: f64 = 100.0;
/// How far in creative (units): as big as a plan may be.
const CREATIVE_REACH: f64 = MAX_SIZE as f64;
/// Half as wide as a player is (units).
const HALF_WIDE: f64 = 4.0;

/// Something a job is to do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Lay(Brick),
    Take(Brick),
    /// What's there of this shape, in this place, is to be of this colour.
    Paint(Brick),
    /// This, instead of the one piece that fills the same box.
    Swap(Brick),
    /// This one (the first) is to be that again.
    Back(Brick, Brick),
    String(Cable),
    Unstring(Cable),
}

impl Step {
    /// Which stage of a job it belongs to.
    fn stage(&self) -> usize {
        match self {
            Step::Unstring(_) => 0,
            Step::Take(_) => 1,
            Step::Paint(_) | Step::Swap(_) | Step::Back(..) => 2,
            Step::Lay(_) => 3,
            Step::String(_) => 4,
        }
    }

    fn brick(&self) -> Option<&Brick> {
        match self {
            Step::Lay(b) | Step::Take(b) | Step::Paint(b) | Step::Swap(b) | Step::Back(_, b) => {
                Some(b)
            }
            Step::String(_) | Step::Unstring(_) => None,
        }
    }
}

const STAGES: usize = 5;

/// Something a job did.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Deed {
    Laid(Brick),
    Took(Brick),
    /// The first gave way to the second.
    Swapped(Brick, Brick),
    Strung(Cable),
    Unstrung(Cable),
}

impl Deed {
    /// What undoes it.
    fn back(self) -> Step {
        match self {
            Deed::Laid(b) => Step::Take(b),
            Deed::Took(b) => Step::Lay(b),
            Deed::Swapped(old, new) => Step::Back(new, old),
            Deed::Strung(c) => Step::Unstring(c),
            Deed::Unstrung(c) => Step::String(c),
        }
    }

    /// What it would be to undo the undoing: `step`, which was to undo
    /// something, wasn't done.
    fn undone_by(step: Step) -> Option<Self> {
        Some(match step {
            Step::Take(b) => Deed::Laid(b),
            Step::Lay(b) => Deed::Took(b),
            Step::Back(new, old) => Deed::Swapped(old, new),
            Step::Unstring(c) => Deed::Strung(c),
            Step::String(c) => Deed::Unstrung(c),
            Step::Paint(_) | Step::Swap(_) => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Do,
    Undo,
    Redo,
}

/// What came of trying a step.
enum Did {
    Done,
    /// There's no room, or it isn't there.
    LeftOut,
    /// Nothing holds it.
    Hangs,
    Later(Why),
    /// Not this tick: whatever comes next would have to wait too.
    NotYet,
}

/// What a step waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Land,
    Way,
    Room,
    Stuff,
    Piece(u16),
    Nearer,
    Tool,
}

/// A job under way, or waiting for its turn.
struct Run {
    job: u32,
    way: Way,
    /// What's been said of it and not looked at yet, and what it's to be.
    said: VecDeque<Vec<WireBrick>>,
    task: Task,
    /// It's a plan that's set down.
    plan: bool,
    /// The box round all that has been.
    bounds: Option<WorldBox>,
    /// Whether what's in the way goes.
    clear: bool,
    stages: [VecDeque<Step>; STAGES],
    /// What had to wait, till it's tried again.
    later: Vec<(Step, Why)>,
    again: u64,
    /// Pieces nothing holds yet, and by where their studs are which.
    hanging: Vec<Option<Brick>>,
    by_stud: Map<I64Vec3, Vec<u32>>,
    of: u32,
    done: u32,
    left_out: u32,
    did: Vec<Deed>,
    /// What it's put there itself, which it won't clear away again.
    own: Set<BrickKey>,
    /// Joined to what it took out, to be looked at once it's through.
    freed: Map<BrickKey, Brick>,
    /// The loose thing it's about, if it is; and whether that's no longer
    /// what it was, so that there's no undoing it.
    whole: Option<Box<Whole>>,
    /// Whether it's one thing at all, once a thread has looked.
    checking: Option<Receiver<Option<Box<Whole>>>>,
    spoilt: bool,
    /// How many of its things are cables.
    strings: u32,
    /// Since when nothing's got on, and what it waits for.
    waits: Option<(u64, Want)>,
}

impl Run {
    fn new(job: u32, way: Way, task: Task) -> Self {
        Self {
            job,
            way,
            said: VecDeque::new(),
            task,
            plan: false,
            bounds: None,
            clear: task == Task::Clear,
            stages: Default::default(),
            later: Vec::new(),
            again: 0,
            hanging: Vec::new(),
            by_stud: Map::default(),
            of: 0,
            done: 0,
            left_out: 0,
            did: Vec::new(),
            own: Set::default(),
            freed: Map::default(),
            whole: None,
            checking: None,
            spoilt: false,
            strings: 0,
            waits: None,
        }
    }

    fn add(&mut self, step: Step) {
        self.of += 1;
        self.strings += step.brick().is_none() as u32;
        self.stages[step.stage()].push_back(step);
    }

    /// Have each stage in the order it's best done in: what's laid from the
    /// bottom up, a section at a time (each one that's changed takes a while
    /// to look over), and what's taken down from the top.
    fn sort(&mut self, reg: &ShapeRegistry) {
        let section = brickstead_common::lattice::SECTION_SIZE as i64;
        let up = |s: &Step| {
            let b = s.brick().map_or(I64Vec3::ZERO, |b| b.pos);
            let at = b.div_euclid(I64Vec3::splat(section));
            // (What clips to walls after the walls.)
            let clips = (s.brick())
                .and_then(|b| reg.get(b.kind.shape))
                .is_some_and(|s| s.clips());
            (clips, at.y, at.x, at.z, b.y, b.x + b.z)
        };
        for (k, stage) in self.stages.iter_mut().enumerate() {
            let steps = stage.make_contiguous();
            steps.sort_by_cached_key(up);
            if k == 1 {
                steps.reverse();
            }
        }
    }

    /// How many pieces it keeps.
    fn size(&self) -> usize {
        let said: usize = self.said.iter().map(|s| s.len()).sum();
        said + self.of as usize + self.did.len()
    }

    /// How many bricks it's about: what a trowel's good for goes by that.
    fn pieces(&self) -> usize {
        match &self.whole {
            Some(w) => w.bricks.len(),
            None => (self.of - self.strings) as usize,
        }
    }

    /// Keep `b` till something it fits on is laid.
    fn hang(&mut self, b: Brick, reg: &ShapeRegistry) {
        let k = self.hanging.len() as u32;
        self.hanging.push(Some(b));
        for c in connect::connectors(reg, &b) {
            self.by_stud.entry(c.pos).or_default().push(k);
        }
    }

    /// Something was laid: what hung and has a stud where it has one is
    /// tried next.
    fn holds(&mut self, b: &Brick, reg: &ShapeRegistry) {
        if self.by_stud.is_empty() {
            return;
        }
        for c in connect::connectors(reg, b) {
            for k in self.by_stud.remove(&c.pos).into_iter().flatten() {
                if let Some(b) = self.hanging[k as usize].take() {
                    self.stages[3].push_front(Step::Lay(b));
                }
            }
        }
    }

    /// All it hasn't done.
    fn undone(&mut self) -> impl Iterator<Item = Step> {
        let hanging = std::mem::take(&mut self.hanging);
        let later = std::mem::take(&mut self.later);
        let steps = std::mem::take(&mut self.stages);
        (steps.into_iter().flatten())
            .chain(later.into_iter().map(|l| l.0))
            .chain(hanging.into_iter().flatten().map(Step::Lay))
    }

    fn progress(&self, state: Stage) -> Progress {
        let said: usize = self.said.iter().map(|s| s.len()).sum();
        Progress {
            job: self.job,
            done: self.done,
            left_out: self.left_out,
            of: self.of + said as u32,
            state,
        }
    }
}

/// What a job did, to undo; and what was undone of it, to do again.
#[derive(Default)]
struct Record {
    job: u32,
    done: Vec<Deed>,
    undone: Vec<Deed>,
    /// If it was about a loose thing, that.
    whole: Option<Box<Whole>>,
}

impl Record {
    fn size(&self) -> usize {
        self.done.len() + self.undone.len() + self.whole.as_ref().map_or(0, |w| w.len())
    }
}

/// A job that's being said.
struct Coming {
    bricks: u32,
    /// How many have been said.
    heard: u32,
    run: Run,
}

/// A player's jobs.
#[derive(Default)]
pub(crate) struct Works {
    coming: Option<Coming>,
    queue: VecDeque<Run>,
    kept: VecDeque<Record>,
    /// In survival: the tick from which there's time for the next piece.
    free_at: f64,
    /// Pieces undone that counted for goals when they were laid: as many of
    /// that kind don't count again (`count_laid`).
    counted: Map<BrickKind, u32>,
    /// Shared with the thread that looks whether something of theirs is one
    /// thing, as long as it does.
    checking: Arc<()>,
    /// What's being dug out, and when it's through.
    digging: Option<(BrickKey, f64)>,
    told: Option<(Progress, u64)>,
    /// The bag's changed since they were told.
    settled: bool,
}

/// Bricks to look at for whether anything still holds them, and whom they
/// fall away from.
type Loose = (Vec<Brick>, Option<DVec3>);

/// What's shared between players' jobs.
#[derive(Default)]
pub(crate) struct Shared {
    loose: VecDeque<Loose>,
    /// Whose turn it is to go first.
    turn: usize,
    /// How long looking over what sections were changed took last.
    looking: Duration,
}

impl Works {
    /// There's no job going on.
    pub fn is_idle(&self) -> bool {
        self.queue.is_empty()
    }
}

impl Shared {
    pub fn is_idle(&self) -> bool {
        self.loose.is_empty()
    }
}

/// What a tick's work for one player goes by.
struct Site {
    /// Whose job it is (their index).
    i: usize,
    survival: bool,
    eye: DVec3,
    trowel: &'static Trowel,
    left: usize,
    until: Option<Instant>,
    at: Changing,
    /// Where nothing's built: who's there, and what's loose.
    people: Vec<(DVec3, DVec3)>,
    loose: Vec<WorldBox>,
    /// Changed something in survival, so the bag's another.
    settled: bool,
}

impl Site {
    fn spend(&mut self, n: usize) {
        self.left = self.left.saturating_sub(n);
    }

    /// Whether there's no time left for more this tick.
    fn is_spent(&self) -> bool {
        self.left == 0 || self.until.is_some_and(|t| Instant::now() >= t)
    }

    /// Whether they reach something in `b`.
    fn reaches(&self, b: WorldBox) -> bool {
        let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
        let far = if self.survival {
            self.trowel.reach
        } else {
            CREATIVE_REACH
        };
        self.eye.clamp(min, max).distance(self.eye) <= far + BEHIND
    }
}

impl Server {
    /// Client `i` says something of a job.
    pub(crate) fn hear_work(&mut self, i: usize, said: Work) {
        match said {
            Work::Begin { job, task, bricks } => self.begin(i, job, task, bricks),
            Work::More { job, bricks } => self.more(i, job, bricks),
            Work::Cables { job, cables } => {
                let Some(c) = &mut self.clients[i].works.coming else {
                    return;
                };
                let lays = c.run.task.lays();
                if c.run.job != job || !lays {
                    return;
                }
                let room = MAX_CABLES.saturating_sub(c.run.stages[4].len());
                for cable in cables.into_iter().filter(|c| c.exists()).take(room) {
                    c.run.add(Step::String(cable));
                }
            }
            Work::With { job, brick } => self.adopt(i, job, brick),
            Work::Plan { job } => {
                if let Some(c) = &mut self.clients[i].works.coming
                    && c.run.job == job
                    && c.run.task.lays()
                {
                    c.run.plan = true;
                }
            }
            Work::Stop { job } => {
                let works = &mut self.clients[i].works;
                if let Some(c) = works.coming.take_if(|c| c.run.job == job) {
                    self.tell_work(i, c.run.progress(Stage::Stopped));
                }
                if let Some(k) = works_at(&self.clients[i].works, job) {
                    self.stop_run(i, k);
                }
            }
            Work::Undo { job } => self.again(i, job, Way::Undo),
            Work::Redo { job } => self.again(i, job, Way::Redo),
        }
    }

    fn begin(&mut self, i: usize, job: u32, task: Task, bricks: u32) {
        let works = &mut self.clients[i].works;
        let old = works.coming.take();
        let taken = works_at(works, job).is_some();
        let waiting: usize = works.queue.iter().map(|r| r.size()).sum();
        works.kept.retain(|r| r.job != job);
        if let Some(c) = old {
            self.tell_work(i, c.run.progress(Stage::Stopped));
        }
        let run = Run::new(job, Way::Do, task);
        let fits = (1..=MAX_BRICKS).contains(&(bricks as usize));
        if !fits
            || taken
            || self.clients[i].works.queue.len() >= MOST_JOBS
            || waiting + bricks as usize > MOST_PIECES
        {
            self.tell_work(i, run.progress(Stage::Stopped));
            return;
        }
        self.clients[i].works.coming = Some(Coming {
            bricks,
            heard: 0,
            run,
        });
    }

    fn more(&mut self, i: usize, job: u32, bricks: Vec<WireBrick>) {
        let works = &mut self.clients[i].works;
        let Some(mut c) = works.coming.take_if(|c| c.run.job == job) else {
            return;
        };
        c.heard = c.heard.saturating_add(bricks.len() as u32);
        if bricks.len() > PART || c.heard > c.bricks {
            self.tell_work(i, c.run.progress(Stage::Stopped));
            return;
        }
        c.run.said.push_back(bricks);
        if c.heard < c.bricks {
            works.coming = Some(c);
        } else {
            works.queue.push_back(c.run);
        }
    }

    /// What client `i` built by itself just before is part of their job `job`.
    fn adopt(&mut self, i: usize, job: u32, brick: WireBrick) {
        let there = brick.brick(&self.reg).filter(|b| {
            let there = self.world.find(&self.reg, b.key());
            let same = |t: Brick| t.kind == b.kind && !t.flags.contains(BrickFlags::NATURAL);
            there.and_then(|r| self.world.get(r)).is_some_and(same)
        });
        // (In survival undoing takes no longer than laying: that's only for
        // what they've really just built.)
        let survival = self.survives(i);
        let client = &mut self.clients[i];
        if let Some(b) = there
            && (!survival || client.at_work.just_built(&b.key()))
            && let Some(c) = &mut client.works.coming
            && (c.run.job, c.run.did.is_empty()) == (job, true)
            && c.run.task.lays()
        {
            c.run.did.push(Deed::Laid(b));
        }
    }

    /// Look at what's been said of `run`, as far as there's time. False if it
    /// makes no sense at all.
    fn take_in_job(&mut self, run: &mut Run, site: &mut Site) -> bool {
        while !site.is_spent()
            && let Some(bricks) = run.said.pop_front()
        {
            site.spend(bricks.len() / 2 * LOOK);
            for w in bricks {
                let Some(b) = w.brick(&self.reg) else {
                    run.of += 1;
                    run.left_out += 1;
                    continue;
                };
                let here = self.reach(&b);
                let all = run.bounds.map_or(here, |a| WorldBox {
                    min: a.min.min(here.min),
                    max: a.max.max(here.max),
                });
                // (With the unit each side that's for its studs.)
                if (all.max - all.min).max_element() > MAX_SIZE + 2 {
                    return false;
                }
                run.bounds = Some(all);
                run.add(match run.task {
                    Task::Lay | Task::Clear | Task::Loose => Step::Lay(b),
                    Task::Take => Step::Take(b),
                    Task::Paint => Step::Paint(b),
                    Task::Swap => Step::Swap(b),
                });
            }
            if run.said.is_empty() {
                run.sort(&self.reg);
            }
        }
        true
    }

    /// Undo job `job` of client `i`, or do it again.
    fn again(&mut self, i: usize, job: u32, way: Way) {
        // (Undone while it's under way, it's stopped and what it's done goes.)
        if way == Way::Undo
            && let Some(k) = works_at(&self.clients[i].works, job)
        {
            self.stop_run(i, k);
        }
        let works = &mut self.clients[i].works;
        let mut run = Run::new(job, way, Task::Lay);
        if let Some(r) = works.kept.iter_mut().find(|r| r.job == job)
            && works.queue.len() < MOST_JOBS
            && works.queue.iter().all(|r| r.job != job)
        {
            let deeds = match way {
                Way::Undo => std::mem::take(&mut r.done),
                _ => std::mem::take(&mut r.undone),
            };
            deeds.into_iter().for_each(|d| run.add(d.back()));
            let right = |w: &mut Box<Whole>| w.stands.is_some() == (way == Way::Undo);
            if let Some(w) = r.whole.take_if(right) {
                run.task = Task::Loose;
                run.of = w.len() as u32;
                run.whole = Some(w);
            }
        }
        if run.of == 0 {
            self.tell_work(i, run.progress(Stage::Stopped));
            return;
        }
        run.sort(&self.reg);
        self.clients[i].works.queue.push_back(run);
    }

    /// Leave job `k` of client `i`'s as far as it is.
    fn stop_run(&mut self, i: usize, k: usize) {
        if let Some(run) = self.clients[i].works.queue.remove(k) {
            self.end_run(i, run, Stage::Stopped);
        }
    }

    /// `run` of client `i` is over: remember what it did, and see what's lost
    /// its hold by it.
    fn end_run(&mut self, i: usize, mut run: Run, stage: Stage) {
        self.loosen(&mut run, self.clients[i].pos);
        self.tell_work(i, run.progress(stage));
        if run.plan && run.whole.is_none() && stage == Stage::Finished {
            // (Most of it has to be laid by this: what's there already is
            // no plan built.)
            let count = |of: fn(&Deed) -> bool| run.did.iter().filter(|d| of(d)).count() as u32;
            let bricks = count(|d| matches!(d, Deed::Laid(_)));
            let cables = count(|d| matches!(d, Deed::Strung(_)));
            if bricks > 0 && bricks + cables >= run.of / 2 {
                self.did(i, Feat::PlanBuilt(bricks));
            }
        }
        let works = &mut self.clients[i].works;
        works.digging = None;
        let at = works.kept.iter().position(|r| r.job == run.job);
        let mut record = at.and_then(|k| works.kept.remove(k)).unwrap_or_default();
        record.job = run.job;
        // What wasn't undone can still be.
        let not: Vec<Deed> = match run.way {
            Way::Do => Vec::new(),
            _ => run.undone().filter_map(Deed::undone_by).collect(),
        };
        match run.way {
            Way::Do => record.done = run.did,
            Way::Undo => {
                record.done.extend(not);
                record.undone.extend(run.did);
            }
            Way::Redo => {
                record.undone.extend(not);
                record.done.extend(run.did);
            }
        }
        // (One that never came to be, or was changed since, is nothing to
        // undo.)
        record.whole =
            (run.whole).filter(|w| !run.spoilt && (run.way != Way::Do || w.stands.is_some()));
        if record.size() > 0 {
            works.kept.push_back(record);
        }
        let mut all: usize = works.kept.iter().map(Record::size).sum();
        while all > MOST_KEPT_PIECES || works.kept.len() > MOST_KEPT {
            all -= works.kept.pop_front().map_or(0, |r| r.size());
        }
    }

    /// Have what `run` took the hold from looked at.
    fn loosen(&mut self, run: &mut Run, cutter: Option<DVec3>) {
        let freed: Vec<Brick> = std::mem::take(&mut run.freed).into_values().collect();
        self.strain(&freed);
        for part in freed.chunks(LOOSE) {
            self.works.loose.push_back((part.to_vec(), cutter));
        }
    }

    /// Have all that jobs took the hold from looked at.
    pub(crate) fn look_at_loose(&mut self) {
        for (bricks, cutter) in std::mem::take(&mut self.works.loose) {
            self.detach_unsupported(bricks, cutter);
        }
    }

    /// Client `i` has no jobs any more, nor anything to undo.
    pub(crate) fn drop_works(&mut self, i: usize) {
        self.stop_works(i);
        self.clients[i].works.kept.clear();
    }

    /// All jobs of client `i` stop where they are.
    pub(crate) fn stop_works(&mut self, i: usize) {
        if let Some(c) = self.clients[i].works.coming.take() {
            self.tell_work(i, c.run.progress(Stage::Stopped));
        }
        while !self.clients[i].works.queue.is_empty() {
            self.stop_run(i, 0);
        }
    }

    fn tell_work(&mut self, i: usize, p: Progress) {
        let now = self.ticks;
        let c = &mut self.clients[i];
        if let Some((last, then)) = &c.works.told {
            let same = last.job == p.job && last.state == p.state;
            let over = matches!(p.state, Stage::Finished | Stage::Stopped);
            if !over && (*last == p || same && now < then + SAYS) {
                return;
            }
        }
        c.works.told = Some((p.clone(), now));
        c.send(ServerMsg::Progress(p));
    }

    /// A tick's share of everybody's jobs.
    pub(crate) fn work(&mut self) {
        if let Some((bricks, cutter)) = self.works.loose.pop_front() {
            self.detach_unsupported(bricks, cutter);
        }
        let n = self.clients.len();
        let busy = |s: &Self, i: usize| !s.clients[i].works.queue.is_empty();
        let who: Vec<usize> = (0..n)
            .map(|k| (k + self.works.turn) % n)
            .filter(|&i| busy(self, i))
            .collect();
        self.works.turn = (self.works.turn + 1) % n.max(1);
        if who.is_empty() {
            return;
        }
        // (By the clock only on a server of its own, as with what's made
        // ahead: when what's done would vary else.)
        let clock = self.ahead.is_some().then(Instant::now);
        let end = clock.map(|t| t + TIME.saturating_sub(self.works.looking).max(LEAST_TIME));
        let (mut left, mut at) = (A_TICK, Changing::default());
        for (k, &i) in who.iter().enumerate() {
            // What one doesn't need the next may have.
            let of = who.len() - k;
            let share = left / of;
            let until = end.map(|end| {
                let now = Instant::now();
                now + end.saturating_duration_since(now) / of as u32
            });
            let site = self.site(i, share, until, std::mem::take(&mut at));
            let site = self.work_for(site);
            left -= share - site.left;
            at = site.at;
        }
        let looks = clock.map(|_| Instant::now());
        self.all_changed(at);
        self.works.looking = looks.map_or(Duration::ZERO, |t| t.elapsed());
    }

    /// What client `i`'s share of a tick goes by.
    fn site(&self, i: usize, share: usize, until: Option<Instant>, at: Changing) -> Site {
        let life = (self.clients[i].player).and_then(|p| self.lives.all.get(&p));
        Site {
            i,
            survival: self.survives(i),
            eye: self.clients[i].pos.unwrap_or_default(),
            trowel: life.map_or(&TROWELS[0], |l| trowel::best(&l.bag)),
            left: share,
            until,
            at,
            people: self.people_about(),
            loose: (self.constructs.iter())
                .map(|c| self.physics.bounds(c.body))
                .collect(),
            settled: false,
        }
    }

    /// Get on with the jobs of whoever `site` is of.
    fn work_for(&mut self, mut site: Site) -> Site {
        let i = site.i;
        if !self.alive(i) || self.spectates(i) || self.clients[i].gone {
            self.stop_works(i);
            return site;
        }
        if self.clients[i].pos.is_none() {
            return site;
        }
        while !site.is_spent()
            && let Some(mut run) = self.clients[i].works.queue.pop_front()
        {
            if !self.take_in_job(&mut run, &mut site) {
                self.end_run(i, run, Stage::Stopped);
                continue;
            }
            let over = if !run.said.is_empty() {
                None
            } else if run.task == Task::Loose {
                self.go_on_whole(&mut run, &mut site)
            } else {
                self.go_on(&mut run, &mut site).then_some(Stage::Finished)
            };
            if let Some(stage) = over {
                self.end_run(i, run, stage);
                continue;
            }
            let state = run.waits.map_or(Stage::Going, |w| Stage::Waits(w.1));
            self.tell_work(i, run.progress(state));
            if run.waits.is_some_and(|w| self.ticks > w.0 + HOLDS_ON) {
                self.loosen(&mut run, Some(site.eye));
            }
            self.clients[i].works.queue.push_front(run);
            break;
        }
        // (Not with every piece: it's all of the bag each time.)
        let works = &mut self.clients[i].works;
        works.settled |= site.settled;
        if works.settled && (works.queue.is_empty() || self.ticks.is_multiple_of(SAYS)) {
            works.settled = false;
            self.clients[i].at_work.tell_bag();
        }
        site
    }

    /// The boxes of those on foot, whom nothing's built into. (In creative
    /// they fly through what's built.)
    pub(crate) fn people_about(&self) -> Vec<(DVec3, DVec3)> {
        (0..self.clients.len())
            .filter(|&k| self.alive(k) && !self.spectates(k) && !self.clients[k].gone)
            .filter(|&k| {
                let kept = self.clients[k].player.and_then(|p| self.kept.get(&p));
                self.survives(k) || kept.is_some_and(|k| k.walking)
            })
            .filter_map(|k| {
                let c = &self.clients[k];
                let feet = c.pos? - DVec3::Y * c.posture.eye();
                let side = DVec3::new(HALF_WIDE, 0.0, HALF_WIDE);
                Some((feet - side, feet + side + DVec3::Y * c.posture.height()))
            })
            .collect()
    }

    /// Get on with `run` as far as `site` has time. Whether it's over.
    fn go_on(&mut self, run: &mut Run, site: &mut Site) -> bool {
        if site.survival && run.pieces() > site.trowel.most {
            self.wait(run, Want::Tool);
            return false;
        }
        if run.waits.is_some_and(|w| w.1 == Want::Tool) {
            run.waits = None;
        }
        loop {
            let Some(stage) = run.stages.iter().position(|s| !s.is_empty()) else {
                if run.later.is_empty() {
                    let hung = run.hanging.iter().flatten().count();
                    run.left_out += hung as u32;
                    run.hanging.clear();
                    return true;
                }
                return self.try_later(run, site);
            };
            // (A later stage has to wait for all of the ones before it.)
            let before = |l: &(Step, Why)| l.0.stage() < stage;
            if run.later.iter().any(before) {
                return self.try_later(run, site);
            }
            let mut got_on = false;
            while let Some(step) = run.stages[stage].pop_front() {
                site.spend(LOOK);
                match self.try_step(&step, run, site) {
                    Did::Done => {
                        run.done += 1;
                        got_on = true;
                    }
                    Did::LeftOut => run.left_out += 1,
                    Did::Hangs => {
                        if let Step::Lay(b) = step {
                            run.hang(b, &self.reg);
                        }
                    }
                    Did::Later(why) => run.later.push((step, why)),
                    Did::NotYet => {
                        run.stages[stage].push_front(step);
                        run.waits = None;
                        return false;
                    }
                }
                if site.is_spent() {
                    break;
                }
            }
            if got_on {
                run.waits = None;
            }
            if site.is_spent() {
                return false;
            }
        }
    }

    fn wait(&self, run: &mut Run, want: Want) {
        let since = run.waits.map_or(self.ticks, |w| w.0);
        run.waits = Some((since, want));
    }

    /// All that's left of this stage had to wait: say for what, and have it
    /// tried again in a while. Whether that's the end of it.
    fn try_later(&mut self, run: &mut Run, site: &mut Site) -> bool {
        if run.again == 0 {
            // It's just come to this.
            run.again = self.ticks + AGAIN;
            site.spend(run.later.len() / 20);
            match self.wanted(run, site) {
                Some(want) => self.wait(run, want),
                None => run.waits = None,
            }
            return false;
        }
        if self.ticks < run.again {
            return false;
        }
        run.again = 0;
        let only_way = run.later.iter().all(|l| l.1 == Why::Way);
        let long = |w: (u64, Want)| self.ticks > w.0 + PATIENCE;
        if only_way && run.waits.is_some_and(long) {
            run.left_out += run.later.len() as u32;
            run.later.clear();
            run.waits = None;
            return false;
        }
        for (step, _) in std::mem::take(&mut run.later) {
            run.stages[step.stage()].push_back(step);
        }
        // (Tried in the next tick: what waits for land would have it asked for
        // over and over else.)
        false
    }

    /// What the player has to see to for `run` to go on: what most of all.
    fn wanted(&self, run: &Run, site: &Site) -> Option<Want> {
        let has = |why: Why| run.later.iter().any(|l| l.1 == why);
        if has(Why::Tool) {
            return Some(Want::Tool);
        }
        // (While there's anything else to be had, that first.)
        if has(Why::Stuff) {
            return self.stuff_wanted(run, site);
        }
        let piece = |l: &(Step, Why)| match l.1 {
            Why::Piece(shape) => Some(Want::Piece(shape)),
            _ => None,
        };
        if let Some(want) = run.later.iter().find_map(piece) {
            return Some(want);
        }
        let of = [
            (Why::Nearer, Want::Nearer),
            (Why::Room, Want::Room),
            (Why::Way, Want::Way),
        ];
        of.into_iter().find(|w| has(w.0)).map(|w| w.1)
    }

    /// Which colour there's too little of for the rest of `run`, and by how
    /// much.
    fn stuff_wanted(&self, run: &Run, site: &Site) -> Option<Want> {
        let bag = &self.lives.all.get(&self.clients[site.i].player?)?.bag;
        let mut pieces: Map<(ShapeId, Colour), u32> = Map::default();
        let mut first = None;
        for (step, why) in &run.later {
            let Some(b) = step.brick() else { continue };
            *pieces.entry((b.kind.shape, b.kind.colour)).or_default() += 1;
            if *why == Why::Stuff {
                first.get_or_insert(*b);
            }
        }
        for b in run.hanging.iter().flatten() {
            *pieces.entry((b.kind.shape, b.kind.colour)).or_default() += 1;
        }
        // What one of them takes, so many times over.
        let mut needs: Map<u16, u32> = Map::default();
        for ((shape, colour), n) in pieces {
            let Some(s) = self.reg.get(shape) else {
                continue;
            };
            let made = n.saturating_sub(bag.parts.get(&s.name).copied().unwrap_or(0));
            match cost(s) {
                Cost::Own(k) => {
                    let of = needs.entry(colour.0).or_default();
                    *of = of.saturating_add(k.saturating_mul(made));
                }
                Cost::Recipe(list) => {
                    for (c, k) in list {
                        let of = needs.entry(c.0).or_default();
                        *of = of.saturating_add(k.saturating_mul(made));
                    }
                }
                Cost::Found => {}
            }
        }
        // Of what the first one lacks, what most is missing of.
        let one = Bill::of(&self.reg, &[WireBrick::new(&first?)]);
        let short = |&c: &u16| {
            let need = needs.get(&c).copied().unwrap_or(0);
            need.saturating_sub(bag.has(Colour(c)))
        };
        let colour = one.stuff.keys().copied().max_by_key(short)?;
        Some(Want::Stuff {
            colour,
            more: short(&colour).max(1),
        })
    }
}

#[cfg(test)]
impl crate::players::Client {
    /// Whether there's nothing under way or being said.
    pub(crate) fn works_are_none(&self) -> bool {
        self.works.coming.is_none() && self.works.queue.is_empty()
    }
}

/// Which of `works` waiting is job `job`.
fn works_at(works: &Works, job: u32) -> Option<usize> {
    works.queue.iter().position(|r| r.job == job)
}
