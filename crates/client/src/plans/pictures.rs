//! The small pictures of plans, as long as they're looked at: each a model
//! made by another thread, a few at a time, and forgotten once there are many.

use std::sync::Arc;

use brickstead_common::plan::{Plan, Pose};

use super::later::Later;
use super::model::Model;
use super::shapes;

/// So many are made at once, and so many kept.
const AT_ONCE: usize = 2;
const MOST: usize = 48;

/// Which picture: a plan's small one, or its big one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Small(u64),
    Big(u64),
}

/// What to do with a picture's model.
pub enum Change {
    Show(Which, Model),
    Forget(Which),
}

#[derive(Default)]
pub struct Pictures {
    making: Vec<(Which, Later<Model>)>,
    /// Those there are, the one looked at last at the end.
    made: Vec<Which>,
}

/// The model of `plan` as it's kept.
fn model(plan: &Plan) -> Model {
    let posed = plan.posed(shapes(), Pose::default());
    Model::of(shapes(), &posed.bricks, &posed.cables, posed.size)
}

impl Pictures {
    /// These are looked at, most wanted first: what's new, and what's no
    /// longer kept.
    pub fn look(&mut self, at: &[(Which, Arc<Plan>)]) -> Vec<Change> {
        let mut changes = Vec::new();
        self.making.retain(|(which, later)| {
            if let Some(model) = later.take() {
                self.made.push(*which);
                changes.push(Change::Show(*which, model));
                return false;
            }
            // (One that fell over stays, rather than fall over each frame.)
            true
        });
        for (which, plan) in at {
            if let Some(k) = self.made.iter().position(|w| w == which) {
                let last = self.made.remove(k);
                self.made.push(last);
            } else if self.busy() < AT_ONCE && self.making.iter().all(|m| m.0 != *which) {
                let (plan, small) = (plan.clone(), matches!(which, Which::Small(_)));
                let made = Later::of("picture", move || match small {
                    true => model(&plan).small(),
                    false => model(&plan),
                });
                self.making.push((*which, made));
            }
        }
        // The big one is as big as they get: only the one looked at.
        let gone = |w: &Which, over: usize| match w {
            Which::Big(_) => at.iter().all(|a| a.0 != *w),
            Which::Small(_) => over > 0,
        };
        let small = |w: &&Which| matches!(w, Which::Small(_));
        let mut over = (self.made.iter().filter(small).count()).saturating_sub(MOST.max(at.len()));
        self.made.retain(|w| {
            let gone = gone(w, over);
            if gone {
                over = over.saturating_sub(1);
                changes.push(Change::Forget(*w));
            }
            !gone
        });
        changes
    }

    fn busy(&self) -> usize {
        self.making.iter().filter(|m| !m.1.is_over()).count()
    }

    /// Whether all of these are there.
    pub fn has(&self, all: &[(Which, Arc<Plan>)]) -> bool {
        all.iter().all(|a| self.made.contains(&a.0))
    }

    /// None are looked at.
    pub fn clear(&mut self) {
        self.making.clear();
        self.made.clear();
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::craft::{Craft, ready};

    use super::*;

    #[test]
    fn only_so_many_pictures_are_kept_and_one_big_one() {
        let (_, bricks, cables, _) = ready::vehicles(shapes(), glam::I64Vec3::ZERO).swap_remove(2);
        let craft = Craft::new(&bricks, &cables);
        let plan = Arc::new(Plan::of_craft(shapes(), "Cart", true, &craft));
        let mut p = Pictures::default();
        let mut shown = Vec::new();
        for id in 0..MOST as u64 + 5 {
            let at = [
                (Which::Big(id), plan.clone()),
                (Which::Small(id), plan.clone()),
            ];
            while !p.has(&at) {
                for c in p.look(&at) {
                    match c {
                        Change::Show(w, m) => {
                            assert!(!m.parts.is_empty());
                            shown.push(w);
                        }
                        Change::Forget(w) => shown.retain(|s| *s != w),
                    }
                }
                std::thread::yield_now();
            }
        }
        for c in p.look(&[]) {
            if let Change::Forget(w) = c {
                shown.retain(|s| *s != w);
            }
        }
        assert_eq!(shown.len(), MOST);
        assert!(shown.iter().all(|w| matches!(w, Which::Small(_))));
    }
}
