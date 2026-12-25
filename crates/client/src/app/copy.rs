//! Copy, cut and paste for vehicles and whatever else is one thing, and the
//! ready-made ones in the inventory. What's copied is a plan like any other
//! (`library.rs`), and pasting sets it down like one (`placing.rs`).

use superbrick_common::craft::{Craft, ready};
use superbrick_common::plan::{MAX_BRICKS, Plan};
use superbrick_common::section::BrickFlags;

use super::App;
use super::library::Wish;
use crate::input::bindings::Act;
use crate::plans::later::Later;
use crate::plans::shapes;
use crate::ui::library::count;

impl App {
    /// Copy what's under the crosshair: a loose thing, or all that's joined
    /// to the brick there. `cut`, it's done away with too.
    pub(super) fn copy(&mut self, cut: bool) {
        if cut && self.session.survival() {
            self.chat.push("only creative worlds have cutting".into());
            return;
        }
        let loose = self.aimed_construct().map(|c| c.0);
        let copy = self.keys().name(Act::Copy);
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let copying = match (loose, self.aimed_brick()) {
            (Some(id), _) => {
                let Some(craft) = terrain.craft(id) else {
                    return;
                };
                if cut {
                    self.session.cut(id);
                }
                Later::of("copy", move || {
                    Ok(Plan::of_craft(shapes(), "Vehicle", true, &craft))
                })
            }
            (None, Some(_)) if cut => {
                let mark = self.keys().name(Act::Mark);
                self.chat.push(format!(
                    "only what's loose can be cut: copy this with {copy}, or mark a box \
                     with {mark}"
                ));
                return;
            }
            (None, Some(b)) if b.flags.contains(BrickFlags::NATURAL) => {
                let mark = self.keys().name(Act::Mark);
                self.chat.push(format!(
                    "that's the land: aim at something built, or mark a box with {mark}"
                ));
                return;
            }
            (None, Some(b)) => {
                // (Sections are shared, not copied.)
                let world = terrain.world().clone();
                Later::of("copy", move || {
                    let joined = Craft::joined_upto(shapes(), &world, b, MAX_BRICKS);
                    let plan = joined.map(|c| Plan::of_craft(shapes(), "Copy", false, &c));
                    let most = count(MAX_BRICKS);
                    plan.ok_or_else(|| format!("too big to copy: more than {most} pieces"))
                })
            }
            (None, None) => {
                (self.chat).push("aim at a vehicle or something built to copy it".into());
                return;
            }
        };
        self.plans.library.read();
        self.plans.copying = Some(copying);
        self.tick();
    }

    /// `plan` is what was copied last.
    pub(super) fn copied(&mut self, plan: Plan) {
        self.plans.library.read();
        self.plans.copying = Some(Later::of("copy", move || Ok(plan)));
        self.tick();
    }

    /// Set down what was copied last: its ghost is where the player points.
    pub(super) fn paste(&mut self) {
        let library = &self.plans.library;
        let coming = self.plans.copying.is_some() || library.is_coming();
        if library.copied().is_none() && !coming {
            let keys = self.keys();
            let (copy, plans) = (keys.name(Act::Copy), keys.name(Act::Plans));
            self.chat.push(format!(
                "nothing's copied: aim at something built and press {copy}, or pick a plan \
                 with {plans}"
            ));
            return;
        }
        self.plans.wish = Some(Wish::Copied);
        self.tick();
    }

    /// Set down ready-made vehicle `k`.
    pub(super) fn set_down_ready(&mut self, k: usize) {
        let (Some(name), Some(how)) = (ready::NAMES.get(k), ready::HOW.get(k)) else {
            return;
        };
        let get_in = self.keys().name(Act::Use);
        (self.chat).push(format!("a {name}: {how} ({get_in} on its seat gets in)"));
        self.plans.library.read();
        self.plans.wish = Some(Wish::Ready(k));
    }
}
