//! What's being built much at once, as the player sees it (docs/building.md
//! §1): how far it is, what it waits for, and of a plan the ghost of what
//! isn't there yet.

use std::sync::Arc;
use std::time::Duration;

use brickstead_common::colour::COLOURS;
use brickstead_common::plan::Posed;
use brickstead_common::protocol::works::{Progress, Stage, Want};
use brickstead_common::shape::{ShapeId, ShapeRegistry};
use brickstead_common::survival::bag::Bag;
use brickstead_common::world::{Brick, World};
use glam::I64Vec3;
use web_time::Instant;

use super::App;
use crate::input::bindings::Act;
use crate::plans::later::Later;
use crate::plans::model::Model;
use crate::plans::{shapes, trowel_for};
use crate::ui::bar::{BAD, Bar, PLAIN};
use crate::ui::inventory::display_name;
use crate::ui::library::count;

/// How often it's looked at what's still to come, at most.
const AGAIN: Duration = Duration::from_secs(1);
/// So many of the player's last jobs are known by name, for undoing.
const REMEMBERED: usize = 32;

/// What's still to come: how many pieces, and those as they're shown.
type Rest = (usize, Model);

/// A plan being built, or that was.
pub(super) struct Job {
    id: u32,
    name: String,
    /// It comes to be all at once, as one loose thing.
    loose: bool,
    /// How many bricks it has.
    pieces: usize,
    /// It, and where its lowest corner is, till it's built.
    plan: Option<(Arc<Posed>, I64Vec3)>,
    undoing: bool,
    /// How many were laid when it was last looked at, and when that was.
    looked: Option<(u32, Instant)>,
    looking: Option<Later<Rest>>,
    /// How many are shown as still to come.
    shown: Option<usize>,
}

/// What of `posed`, set down at `corner`, isn't in `world`.
fn rest(reg: &ShapeRegistry, world: &World, posed: &Posed, corner: I64Vec3) -> Rest {
    let isnt = |b: &&Brick| {
        let there = Brick {
            pos: b.pos + corner,
            ..**b
        };
        brickstead_common::power::there(reg, world, &there).is_none()
    };
    let left: Vec<Brick> = posed.bricks.iter().filter(isnt).copied().collect();
    (left.len(), Model::of(reg, &left, &[], posed.size))
}

/// What a job waits for, in words.
fn waits(want: Want, bag: &Bag, pieces: usize) -> String {
    let stuff = |colour: u16| {
        let name = COLOURS.get(colour as usize).map_or("", |c| c.name);
        display_name(name)
    };
    match want {
        Want::Stuff { colour, more } => {
            format!("Needs {} more {}", count(more as usize), stuff(colour))
        }
        Want::Piece(shape) => {
            let name = shapes().get(ShapeId(shape)).map(|s| display_name(&s.name));
            format!("Needs a {}", name.unwrap_or_default())
        }
        Want::Nearer => "Come nearer to go on".into(),
        Want::Tool => {
            let name = trowel_for(bag, pieces).unwrap_or("better trowel".into());
            format!("Needs a {name} in your bag")
        }
        Want::Room => "Your bag is full".into(),
        Want::Way => "Something's in the way".into(),
    }
}

impl Job {
    pub fn of_plan(id: u32, name: String, loose: bool, posed: Arc<Posed>, corner: I64Vec3) -> Self {
        Self {
            id,
            name,
            loose,
            pieces: posed.bricks.len(),
            plan: Some((posed, corner)),
            undoing: false,
            looked: None,
            looking: None,
            shown: None,
        }
    }

    /// Something else was shown in its ghost's place, and is no longer.
    pub fn show_again(&mut self) {
        (self.looked, self.looking, self.shown) = (None, None, None);
    }
}

impl App {
    /// Whether a plan being built has a ghost; and have it seen again after
    /// something else was in its place.
    pub(super) fn has_job_ghost(&self) -> bool {
        self.plans.jobs.iter().any(|j| j.plan.is_some())
    }

    pub(super) fn show_jobs_again(&mut self) {
        self.plans.jobs.iter_mut().for_each(Job::show_again);
    }

    /// What's come of what we're building; each frame.
    pub(super) fn hear_works(&mut self) {
        for over in self.session.works.take_over() {
            self.job_over(&over);
        }
        let going: Vec<Progress> = self.session.works.going().cloned().collect();
        let placing = self.plans.placing.is_some() || self.shaping.is_pulling();
        let world = self.session.terrain().map(|t| t.world());
        let (Some(world), Some(r)) = (world, &mut self.renderer) else {
            return;
        };
        // (One's shown: the first, as they're built one after the other.)
        let mut shown = placing;
        for job in &mut self.plans.jobs {
            let Some(p) = going.iter().find(|p| p.job == job.id) else {
                continue;
            };
            let Some((posed, corner)) = job.plan.as_ref().filter(|_| !shown) else {
                continue;
            };
            shown = true;
            if let Some(later) = &job.looking {
                if let Some((n, model)) = later.take() {
                    if job.shown != Some(n) {
                        r.set_plan_ghost((n > 0).then_some(&model));
                        r.move_plan_ghost(corner.as_dvec3());
                        job.shown = Some(n);
                    }
                    job.looking = None;
                } else if later.is_over() {
                    job.looking = None;
                }
            }
            let since = |(done, at): (u32, Instant)| done != p.done && at.elapsed() >= AGAIN;
            if job.looking.is_none() && job.looked.is_none_or(since) {
                job.looked = Some((p.done, Instant::now()));
                let (world, posed, corner) = (world.clone(), posed.clone(), *corner);
                let look = move || rest(shapes(), &world, &posed, corner);
                job.looking = Some(Later::of("left to build", look));
            }
        }
    }

    /// A job's done, or was stopped.
    fn job_over(&mut self, p: &Progress) {
        let job = self.plans.jobs.iter_mut().find(|j| j.id == p.job);
        let (mut undone, named) = (false, job.is_some());
        let loose = job.as_ref().is_some_and(|j| j.loose);
        let mut name = "It".to_string();
        if let Some(job) = job {
            undone = std::mem::take(&mut job.undoing);
            name.clone_from(&job.name);
            job.show_again();
            if job.plan.take().is_some()
                && self.plans.placing.is_none()
                && let Some(r) = &mut self.renderer
            {
                r.set_plan_ghost(None);
            }
        }
        let mut say = match (p.state, undone) {
            (Stage::Stopped, _) if loose => format!("{name}: stopped, and nothing's used up"),
            (Stage::Stopped, _) => format!("{name}: stopped, with {} laid", count(p.done as usize)),
            (_, true) if loose && p.left_out > 0 => {
                format!("{name} isn't as it was set down any more, so it stays")
            }
            (_, true) => format!("{name}: taken back"),
            _ => format!("{name} is done"),
        };
        if p.left_out > 0 && !undone {
            let s = if p.left_out == 1 { "" } else { "s" };
            let n = count(p.left_out as usize);
            say += &format!(", but {n} piece{s} had no room or nothing to hold on to");
        }
        if !undone && p.done > 0 && !(loose && p.state == Stage::Stopped) {
            say += &format!(" ({} takes it back)", self.keys().name(Act::Undo));
        }
        // (A row or a wall is small, and seen to be there.)
        if named || p.left_out > 0 {
            self.chat.push(say);
        }
        let jobs = &mut self.plans.jobs;
        let over = jobs.len().saturating_sub(REMEMBERED);
        jobs.drain(..over);
    }

    /// Take back all that job `job` did, or do it again.
    pub(super) fn undo_job(&mut self, job: u32, redo: bool) {
        self.session.undo_work(job, redo);
        if let Some(j) = self.plans.jobs.iter_mut().find(|j| j.id == job) {
            j.undoing = !redo;
            j.show_again();
            if j.plan.take().is_some()
                && self.plans.placing.is_none()
                && let Some(r) = &mut self.renderer
            {
                r.set_plan_ghost(None);
            }
        }
        self.tick();
    }

    /// Leave what's being built as it is. False if nothing is.
    pub(super) fn stop_building(&mut self) -> bool {
        let Some(job) = self.session.works.going().next().map(|p| p.job) else {
            return false;
        };
        self.session.stop_work(job);
        self.tick();
        true
    }

    /// What the bar over the world says of the first job.
    pub(super) fn works_bar(&self) -> Option<Bar> {
        let mut going = self.session.works.going();
        let p = going.next()?;
        let job = self.plans.jobs.iter().find(|j| j.id == p.job);
        let mut lines = Vec::new();
        let undoing = job.is_some_and(|j| j.undoing);
        if p.of > 0 {
            let done = count((p.done + p.left_out).min(p.of) as usize);
            let what = if undoing { " taken back" } else { "" };
            lines.push((format!("{done} of {}{what}", count(p.of as usize)), PLAIN));
        }
        if let Stage::Waits(want) = p.state {
            let pieces = job.map_or(p.of as usize, |j| j.pieces);
            lines.push((waits(want, self.session.bag(), pieces), BAD));
        }
        let more = going.count();
        if more > 0 {
            lines.push((format!("{more} more after that"), PLAIN));
        }
        let along = (p.done + p.left_out) as f32 / p.of.max(1) as f32;
        Some(Bar {
            title: job.map_or("Building".into(), |j| j.name.clone()),
            lines,
            along: Some(along),
            ways: vec![self.way(&[Act::Hold], "Stop")],
        })
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour::RED;
    use brickstead_common::craft::ready::piece;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::plan::{Plan, Pose};

    use super::*;

    #[test]
    fn what_is_built_is_no_longer_shown_as_still_to_come() {
        let reg = shapes();
        let at = |x, y| I64Vec3::new(x, y, 0);
        let up = Orientation::IDENTITY;
        let bricks: Vec<Brick> = (0..4)
            .map(|k| piece(reg, "brick_2x4", RED, up, at(0, 12 * k)))
            .collect();
        let posed = Plan::of(reg, "Tower", false, &bricks, &[]).posed(reg, Pose::default());
        let corner = at(700, 40);
        let (mut world, there) = (World::new(), posed.at(corner).0);
        assert_eq!(rest(reg, &world, &posed, corner).0, 4);
        for b in &there[..3] {
            world.place(reg, *b).unwrap();
        }
        let (n, model) = rest(reg, &world, &posed, corner);
        assert!(n == 1 && !model.parts.is_empty());
        world.place(reg, there[3]).unwrap();
        assert_eq!(rest(reg, &world, &posed, corner).0, 0);
    }
}
