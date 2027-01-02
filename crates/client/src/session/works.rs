//! Building much at once (docs/building.md §1): asking the server for a job,
//! and how those asked for get on.

use std::collections::BTreeMap;

use brickstead_common::cable::Cable;
use brickstead_common::protocol::works::{PART, Progress, Stage, Task, Work};
use brickstead_common::protocol::{ClientMsg, WireBrick};

use super::Session;

/// So much of what's over is kept till it's taken.
const NEWS: usize = 256;

#[derive(Default)]
pub struct Works {
    last: u32,
    /// Those under way or waiting for their turn, as the server last said.
    going: BTreeMap<u32, Progress>,
    /// How those that are over ended, till it's taken.
    over: Vec<Progress>,
}

impl Works {
    pub(super) fn hear(&mut self, p: Progress) {
        if matches!(p.state, Stage::Going | Stage::Waits(_)) {
            // (It's ours to ask for them.)
            if p.job > self.last {
                return;
            }
            self.going.insert(p.job, p);
            return;
        }
        self.going.remove(&p.job);
        if self.over.len() < NEWS {
            self.over.push(p);
        }
    }

    /// The jobs that aren't over, the first asked for first.
    pub fn going(&self) -> impl Iterator<Item = &Progress> {
        self.going.values()
    }

    /// The jobs that have ended since last asked, and how.
    pub fn take_over(&mut self) -> Vec<Progress> {
        std::mem::take(&mut self.over)
    }

    fn begun(&mut self, job: u32, of: u32) {
        let p = Progress {
            job,
            done: 0,
            left_out: 0,
            of,
            state: Stage::Going,
        };
        self.going.insert(job, p);
    }
}

impl Session {
    /// Ask for `task` to be done with `bricks`, and for `cables` to be strung
    /// once they're laid: the job's number, to stop or undo it by. (What's
    /// more than a job may be the server refuses.)
    pub fn work(&mut self, task: Task, bricks: &[WireBrick], cables: &[Cable]) -> Option<u32> {
        self.work_with(None, task, bricks, cables)
    }

    /// The same for a plan that's set down, built in or `loose`.
    pub fn work_plan(
        &mut self,
        loose: bool,
        bricks: &[WireBrick],
        cables: &[Cable],
    ) -> Option<u32> {
        let task = if loose { Task::Loose } else { Task::Lay };
        self.ask(true, None, task, bricks, cables)
    }

    /// The same, with a piece that's just been put there by itself: it goes
    /// too when the job's undone.
    pub fn work_with(
        &mut self,
        first: Option<WireBrick>,
        task: Task,
        bricks: &[WireBrick],
        cables: &[Cable],
    ) -> Option<u32> {
        self.ask(false, first, task, bricks, cables)
    }

    fn ask(
        &mut self,
        plan: bool,
        first: Option<WireBrick>,
        task: Task,
        bricks: &[WireBrick],
        cables: &[Cable],
    ) -> Option<u32> {
        if bricks.is_empty() || !self.is_playing() {
            return None;
        }
        self.works.last += 1;
        let job = self.works.last;
        let say = |w| self.send(ClientMsg::Work(w));
        say(Work::Begin {
            job,
            task,
            bricks: bricks.len() as u32,
        });
        if plan {
            say(Work::Plan { job });
        }
        if let Some(brick) = first {
            say(Work::With { job, brick });
        }
        for part in cables.chunks(PART) {
            say(Work::Cables {
                job,
                cables: part.to_vec(),
            });
        }
        for part in bricks.chunks(PART) {
            say(Work::More {
                job,
                bricks: part.to_vec(),
            });
        }
        self.works.begun(job, (bricks.len() + cables.len()) as u32);
        Some(job)
    }

    /// Leave a job as far as it is.
    pub fn stop_work(&mut self, job: u32) {
        self.send(ClientMsg::Work(Work::Stop { job }));
    }

    /// Undo what a job did (stopping it if it's under way), or do it again.
    pub fn undo_work(&mut self, job: u32, redo: bool) {
        self.send(ClientMsg::Work(if redo {
            Work::Redo { job }
        } else {
            Work::Undo { job }
        }));
        self.works.begun(job, 0);
    }
}
