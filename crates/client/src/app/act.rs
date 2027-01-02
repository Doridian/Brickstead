//! What the player does to the world: building, breaking, using what's
//! there, the tool in hand, and the sound of it.

use std::time::Duration;

use brickstead_common::fauna::{Deed, Touch, Who};
use brickstead_common::plumb::PUMPS;
use brickstead_common::power;
use brickstead_common::protocol::{EditOp, WireBrick};
use brickstead_common::shape::{BrickKind, BrickShape, Colour, ShapeId, TORCH};
use web_time::Instant;
use winit::event::MouseButton;

use super::App;
use crate::build::{REACH, Step};
use crate::input::bindings::Act;
use crate::sound::Sound;

/// Holding a mouse button breaks or places again after `REPEAT_DELAY`,
/// then every `REPEAT_EVERY`.
pub(super) const REPEAT_DELAY: Duration = Duration::from_millis(350);
pub(super) const REPEAT_EVERY: Duration = Duration::from_millis(200);

impl App {
    /// Make an edit of our own, which can be undone.
    /// False if it can't be.
    pub(super) fn edit(&mut self, op: EditOp) -> bool {
        self.edit_sound(op);
        let done = self.session.edit(op);
        if done {
            self.settle_up(op);
            self.history.record(op);
        }
        done
    }

    /// Break (left), place (right) or pick (middle) at the crosshair.
    pub(super) fn click(&mut self, button: MouseButton) {
        if self.is_dead() {
            self.get_up();
            return;
        }
        if self.session.looks_on() {
            return;
        }
        let survival = self.session.survival();
        let mines = survival && button == MouseButton::Left;
        // An empty hand only picks, or mines.
        if self.builder.empty() && button != MouseButton::Middle && !mines {
            return;
        }
        if mines && (self.hit_foe() || self.hit_sea()) {
            self.spent_press();
            return;
        }
        // Nor does a tool build or break.
        if self.fly.gear.held().is_some() && button != MouseButton::Middle {
            return;
        }
        if mines && self.hit_player() {
            self.spent_press();
            return;
        }
        // A rope something's tied up with comes off it, if it's in front.
        if button == MouseButton::Left
            && let Some((id, rope)) = self.aimed_mooring()
        {
            self.edit_sound(EditOp::Uncable(rope));
            self.session.untie(id, rope);
            self.spent_press();
            return;
        }
        // Loose things aren't built on or broken, but set down first.
        if let Some((_, brick)) = self.aimed_construct() {
            if matches!(button, MouseButton::Middle) {
                if let Some(t) = self.session.terrain() {
                    self.builder.pick_brick(t.registry(), &brick);
                }
            } else {
                let key = self.keys().name(Act::Settle);
                self.chat.push(format!(
                    "that's loose: press {key} to set it into the world first"
                ));
            }
            return;
        }
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let (eye, dir) = self.aim();
        if let (MouseButton::Right, Some(kind)) = (button, self.spool()) {
            if self.has_part() {
                self.string_cable(kind);
            }
            return;
        }
        // A cable in front of what's aimed at comes down first.
        if button == MouseButton::Left {
            let brick_at = terrain.raycast(eye, dir, REACH).map(|h| h.2);
            if let Some((c, at)) =
                crate::cables::aimed(terrain.registry(), terrain.world(), eye, dir, REACH)
                && brick_at.is_none_or(|b| at < b)
            {
                self.edit(EditOp::Uncable(c));
                self.spent_press();
                return;
            }
        }
        // (Pressed, not held: then it's a row that has come to its end.)
        let unfit = (self.builder.place_brick(terrain, eye, dir))
            .filter(|_| button == MouseButton::Right && self.held.is_none());
        let op = match button {
            MouseButton::Left => self.builder.break_target(terrain, eye, dir),
            MouseButton::Right => self
                .builder
                .place_brick(terrain, eye, dir)
                .filter(|b| !self.inside_player(terrain, b))
                .map(|b| EditOp::Place(WireBrick::new(&b))),
            MouseButton::Middle => {
                self.builder.pick(terrain, eye, dir);
                None
            }
            _ => None,
        };
        if let Some(b) = unfit {
            self.say_if_unfit(&b);
        }
        // In survival it takes a while (`mine_on`), but for what's only just
        // been built.
        let op = op.filter(|op| match op {
            EditOp::Remove(w) => !survival || self.just_built(w),
            _ => true,
        });
        if survival && matches!(op, Some(EditOp::Remove(_))) {
            self.spent_press();
        }
        if let (Some(EditOp::Remove(w)), Some(terrain)) = (op, self.session.terrain())
            && let Some(brick) = w.brick(terrain.registry())
        {
            self.burst(&brick);
        }
        if let Some(op) = op.filter(|op| self.can_do(*op))
            && self.edit(op)
            && let EditOp::Place(w) = op
        {
            self.shaping.put = Some(w);
            self.tell_of_door(op);
            self.tell_of_pump(op);
        }
    }

    /// Say how a door's opened, as the first one's put up.
    fn tell_of_door(&mut self, op: EditOp) {
        let reg = self.session.terrain().map(|t| t.registry());
        let shape = match (op, reg) {
            (EditOp::Place(w), Some(reg)) => reg.get(ShapeId(w.shape)),
            _ => None,
        };
        if !self.told_of_doors && shape.is_some_and(|s| s.is_door()) {
            self.told_of_doors = true;
            let key = self.keys().name(Act::Use);
            self.chat
                .push(format!("{key} on the door opens it, and shuts it"));
        }
    }

    /// Say how to see what one drives from outside, getting into the first.
    pub(super) fn tell_of_views(&mut self) {
        // (Who's found it needn't be told.)
        if !self.told_of_views && self.view == super::aim::View::First {
            self.told_of_views = true;
            let key = self.keys().name(Act::View);
            self.chat
                .push(format!("{key} shows it from behind, and from in front"));
        }
    }

    /// Say how a pump works, as the first one's put down.
    fn tell_of_pump(&mut self, op: EditOp) {
        let reg = self.session.terrain().map(|t| t.registry());
        let shape = match (op, reg) {
            (EditOp::Place(w), Some(reg)) => reg.get(ShapeId(w.shape)),
            _ => None,
        };
        let is_pump = |s: &BrickShape| PUMPS.contains(&s.name.as_str());
        if !self.told_of_pumps && shape.is_some_and(is_pump) {
            self.told_of_pumps = true;
            let key = self.keys().name(Act::Use);
            self.chat.push(format!(
                "it pumps the way of its arrow, and {key} turns that round. Join water pipes, a \
                 tank or a hose to its ends, and power to it: copper beside it, or a wire on top"
            ));
        }
    }

    /// A held button breaks or places again every so often.
    pub(super) fn click_again(&mut self, now: Instant) {
        if let Some((button, at)) = self.held
            && now >= at
        {
            if self.pointer_locked() && !self.chat.is_typing() {
                // (Mining goes on by itself.)
                if button != MouseButton::Left || !self.session.survival() {
                    self.click(button);
                    self.mirror_one();
                }
                self.held = Some((button, now + REPEAT_EVERY));
            } else {
                self.held = None;
            }
        }
    }

    /// The snap of a brick going on, or the pop of one coming off: lower
    /// for bigger bricks.
    pub(super) fn edit_sound(&mut self, op: EditOp) {
        let Some(reg) = self.session.terrain().map(|t| t.registry()) else {
            return;
        };
        let w = match op {
            EditOp::Place(w) | EditOp::Remove(w) => w,
            EditOp::Cable(_) => {
                self.audio.play(Sound::Place { size: 0.0 }, 0.7);
                return;
            }
            EditOp::Uncable(_) => {
                self.audio.play(Sound::Break { size: 0.0 }, 0.7);
                return;
            }
            EditOp::Configure { .. } => {
                self.tick();
                return;
            }
        };
        let Some((brick, shape)) = w.brick(reg).and_then(|b| Some((b, reg.get(b.kind.shape)?)))
        else {
            return;
        };
        let b = shape.placed_bounds(brick.orient);
        let volume = (b.max - b.min).as_vec3().element_product();
        // From a 1x1 plate (400) up to a 4x8 brick or so.
        let size = ((volume / 400.0).log2() / 7.0).clamp(0.0, 1.0);
        let sound = match op {
            EditOp::Remove(_) => Sound::Break { size },
            _ => Sound::Place { size },
        };
        self.audio.play(sound, 1.0);
        // A brick going into or coming out of water rings it.
        if let Some(terrain) = self.session.terrain() {
            let mid = (brick.pos.as_dvec3() * 2.0 + (b.min + b.max).as_dvec3()) / 2.0;
            let t = (Instant::now() - self.started).as_secs_f64();
            self.ripples.disturb(terrain, mid, 12.0, t, 0.8);
        }
    }

    /// Undo or redo our own last edit.
    pub(super) fn undo(&mut self, redo: bool) {
        let op = if redo {
            self.history.redo()
        } else {
            self.history.undo()
        };
        let op = match op {
            Some(Step::Edit(op)) => op,
            Some(Step::Work(job)) => {
                self.undo_job(job, redo);
                return;
            }
            None => return,
        };
        // (A door may be open since, or a switch thrown.)
        let op = match (op, self.session.terrain()) {
            (EditOp::Remove(w), Some(t)) => {
                let there = w.brick(t.registry());
                let there = there.and_then(|b| power::there(t.registry(), t.world(), &b));
                EditOp::Remove(there.map_or(w, |b| WireBrick::new(&b)))
            }
            _ => op,
        };
        if !self.can_do(op) {
            // Once there's what it takes, it can be done after all.
            if matches!(op, EditOp::Place(_)) {
                self.history.put_back(redo);
            }
            return;
        }
        self.edit_sound(op);
        if self.session.edit(op) {
            self.settle_up(op);
        }
    }

    /// Use what's aimed at. False if there's nothing there to.
    pub(super) fn use_aimed(&mut self) -> bool {
        if self.session.riding().is_some() || self.aimed_seat().is_some() {
            self.ride();
        } else if let Some(b) = self.aimed_switch() {
            self.session.toggle(WireBrick::new(&b));
            self.tick();
        } else if let Some(b) = self.aimed_bed() {
            self.session.rest(WireBrick::new(&b));
            self.tick();
        } else if let Some(b) = self.aimed_configurable() {
            self.open_panel(Some(b));
        } else if self.aimed_animal.is_some() {
            self.greet();
        } else {
            return self.greet_sea();
        }
        true
    }

    /// There's nothing there to use. Said once: whoever looks for the
    /// inventory there finds it.
    pub(super) fn nothing_to_use(&mut self) {
        if !std::mem::replace(&mut self.told_inventory, true) {
            let key = self.keys().name(Act::Inventory);
            self.chat
                .push(format!("nothing to use there; {key} opens the inventory"));
        }
    }

    /// Get into the seat under the crosshair and drive, or get out.
    pub(super) fn ride(&mut self) {
        if self.session.riding().is_some() {
            self.session.leave();
            return;
        }
        let Some((construct, seat)) = self.aimed_seat() else {
            let key = self.keys().name(Act::Use);
            self.chat
                .push(format!("aim at a seat and press {key} to drive"));
            return;
        };
        match construct {
            Some(id) => self.session.board_construct(id, WireBrick::new(&seat)),
            None => self.session.board(WireBrick::new(&seat)),
        }
        self.tick();
    }

    /// Set the construct under the crosshair back into the world.
    pub(super) fn settle(&mut self) {
        match self.aimed_construct() {
            Some((id, _)) => {
                self.session.settle(id);
                self.audio.play(Sound::Place { size: 1.0 }, 1.0);
            }
            None => {
                let key = self.keys().name(Act::Settle);
                self.chat.push(format!(
                    "aim at something loose and press {key} to set it into the world"
                ));
            }
        }
    }

    /// Feed the animal under the crosshair, or tell it to stay or come if
    /// it's ours.
    pub(super) fn greet(&mut self) {
        match self.aimed_animal {
            Some(Who::One(id)) => self.session.greet(id),
            Some(who) => self.session.touch(Touch::Do(Deed::Feed, who)),
            None => return,
        }
        self.tick();
    }

    /// The tool in the player's hand, as the hotbar has it: and what to do
    /// with it, the first time.
    pub(super) fn take_tool(&mut self, riding: bool) {
        self.light_up();
        let tool = (self.session.terrain()).and_then(|t| self.builder.tool(t.registry()));
        let Some(tool) = tool.filter(|_| !riding && !self.is_dead() && !self.session.looks_on())
        else {
            self.fly.gear.hold(None);
            if self.spool().is_none() {
                self.no_part();
            }
            return;
        };
        if !self.has_part() {
            self.fly.gear.hold(None);
            return;
        }
        let held = match tool {
            crate::tools::Tool::Given(k) => {
                self.packs.things.get(k as usize).map(|t| (k, t.clone()))
            }
            _ => None,
        };
        let gear = &mut self.fly.gear;
        if gear.blaster.held().map(|h| h.0) != held.as_ref().map(|h| h.0) {
            gear.blaster.take(held);
        }
        if self.fly.gear.hold(Some(tool)) && !self.tools_known.contains(&tool) {
            self.tools_known.push(tool);
            self.chat.push(tool.hint(self.keys(), self.touch.on));
        }
        if let Some(why) = self.fly.gear.take_word() {
            self.chat.push(why);
        }
    }

    /// Whether they have a flashlight to light the way with.
    fn has_flashlight(&self) -> bool {
        let name = crate::tools::Tool::Flashlight.name();
        !self.session.survival() || self.session.bag().holds(name)
    }

    /// Light the way with what's in hand, if anything there does: a torch, if
    /// there's one to build with, though not under water.
    fn light_up(&mut self) {
        let Some(terrain) = self.session.terrain().filter(|_| !self.is_dead()) else {
            self.fly.gear.light_up(false, false);
            return;
        };
        let reg = terrain.registry();
        let shape = self.builder.shape();
        let colour = Colour(self.builder.colour());
        let torch = !self.builder.empty()
            && !self.session.looks_on()
            && reg.get(shape).is_some_and(|s| s.name == TORCH)
            && (!self.session.survival()
                || self
                    .session
                    .bag()
                    .enough_for(reg, BrickKind { shape, colour })
                    > 0)
            && crate::water::under(terrain, self.camera.pos).is_none();
        let flashlight = self.has_flashlight();
        self.fly.gear.light_up(torch, flashlight);
    }

    /// The flashlight on or off, whatever's in hand.
    pub(super) fn flick(&mut self) {
        if self.has_flashlight() {
            self.fly.gear.flick();
        } else {
            self.chat
                .push("no flashlight: make one from the inventory".into());
        }
    }

    /// A mouse button pressed or let go with a tool in hand.
    pub(super) fn tool_button(&mut self, button: MouseButton, down: bool) {
        if down && self.fly.gear.held().is_some_and(|t| t.angles()) {
            self.angle(button == MouseButton::Left);
        }
        match button {
            MouseButton::Right => self.fly.gear.button(false, down),
            MouseButton::Left => self.fly.gear.button(true, down),
            _ => {}
        }
    }
}
