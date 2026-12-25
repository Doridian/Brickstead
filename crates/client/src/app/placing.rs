//! Setting a plan down (docs/building.md §2): its ghost where the player
//! points, turned, mirrored, nudged or held in place, till it's built into
//! the world or set down loose.
//!
//! The ghost is meshed once for each way it's turned, by another thread, and
//! moved from then on. What of it has no room is looked for by another
//! thread too, whenever it's somewhere else, one look at a time.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use glam::{DVec3, I64Vec3, IVec3};
use superbrick_common::colour::{self, COLOURS};
use superbrick_common::connect;
use superbrick_common::craft::Craft;
use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use superbrick_common::orientation::{Dir, Orientation};
use superbrick_common::plan::{Bill, Plan, Pose, Posed};
use superbrick_common::protocol::WireBrick;
use superbrick_common::shape::{ShapeId, ShapeRegistry};
use superbrick_common::survival::bag::Bag;
use superbrick_common::world::{Brick, World};
use web_time::Instant;

use super::App;
use super::works::Job;
use crate::build::Step;
use crate::input::bindings::Act;
use crate::plans::later::Later;
use crate::plans::model::Model;
use crate::plans::{Entry, shapes, trowel_for};
use crate::sound::Sound;
use crate::ui::bar::{BAD, Bar, PLAIN, Way};
use crate::ui::inventory::display_name;
use crate::ui::library::{count, pieces_of};

/// How far in front of the player it's shown if they don't point at
/// anything, how far off what they point at may be, and how much room it
/// leaves them (units).
const AHEAD: f64 = 500.0;
const FAR: f64 = 4000.0;
const ROOM: f64 = 60.0;
/// Where nothing's moved it's looked at again so often for whether there's
/// room.
const AGAIN: Duration = Duration::from_millis(700);

/// What came of looking at where it would go.
struct Look {
    /// How many pieces have no room, and how many would have nothing to hold
    /// them once those are left out.
    blocked: usize,
    hangs: usize,
    /// Whether any of it holds on to what's there.
    holds: bool,
    /// Those of either kind, to show.
    model: Model,
}

/// It as it's shown, turned and all, and which of its pieces hold on to
/// which, by their numbers.
struct Shown {
    posed: Arc<Posed>,
    joins: Vec<Vec<u32>>,
}

impl Shown {
    fn new(reg: &ShapeRegistry, posed: Posed) -> Self {
        let mut world = World::new();
        for b in &posed.bricks {
            let _ = world.place(reg, *b);
        }
        let numbers = posed.bricks.iter().zip(0u32..);
        let numbers: HashMap<_, _> = numbers.map(|(b, k)| (b.key(), k)).collect();
        let joined = |b: &Brick| {
            let to = connect::connected(reg, &world, b).into_iter();
            to.filter_map(|n| numbers.get(&n.key()).copied()).collect()
        };
        Self {
            joins: posed.bricks.iter().map(joined).collect(),
            posed: Arc::new(posed),
        }
    }
}

pub(super) struct Placing {
    name: String,
    plan: Arc<Plan>,
    /// What it takes.
    bill: Arc<Bill>,
    not_loose: Option<&'static str>,
    loose: bool,
    pose: Pose,
    /// Where the middle of its bottom goes, by where they point; whether it
    /// stays there; and how far from that it's been nudged.
    at: DVec3,
    held: bool,
    nudge: I64Vec3,
    /// It as it's shown, in which pose that is, and the next.
    posed: Option<(Pose, Arc<Shown>)>,
    posing: Option<(Pose, Later<(Shown, Model)>)>,
    /// Where it was last looked at, when, and what of it had no room.
    looking: Option<(I64Vec3, Later<Look>)>,
    looked: Option<(I64Vec3, Instant)>,
    blocked: usize,
    hangs: usize,
    holds: bool,
}

/// Which quarter turn of `plan` has it face the way `ahead` does: its seat,
/// if it has one, else what was its front (-z).
fn facing(reg: &ShapeRegistry, plan: &Plan, ahead: DVec3) -> u8 {
    let seat = |b: &Brick| reg.get(b.kind.shape).is_some_and(|s| s.is_seat());
    let front = (plan.bricks.iter())
        .filter_map(|b| b.brick(reg))
        .find(seat)
        .map_or(IVec3::NEG_Z, |b| b.orient.apply(IVec3::NEG_Z))
        .as_dvec3();
    let along = |k: &u8| (Orientation::yaw(*k).quat() * front).dot(ahead);
    (0..4)
        .max_by(|a, b| along(a).total_cmp(&along(b)))
        .unwrap_or(0)
}

/// Where the middle of the bottom of something `size` big goes for somebody
/// who looks along `dir` from `eye` at `hit` (a point, which way the face
/// there faces, and how low the brick with it goes): on it or against it, but
/// not on top of them.
fn spot(size: DVec3, (eye, dir): (DVec3, DVec3), hit: Option<(DVec3, Dir, f64)>) -> DVec3 {
    let ahead = dir.with_y(0.0).try_normalize().unwrap_or(DVec3::NEG_Z);
    let half = size / 2.0;
    let mut at = match hit {
        None => (eye + ahead * AHEAD).with_y(eye.y - crate::camera::EYE),
        Some((p, Dir::PosY, _)) => p,
        Some((p, Dir::NegY, _)) => p - DVec3::Y * size.y,
        Some((p, side, bottom)) => (p + side.vec().as_dvec3() * half).with_y(bottom),
    };
    // (More for what's big, or one would see but a wall of it.)
    let deep = half.x * ahead.x.abs() + half.z * ahead.z.abs();
    let near = deep * 1.5 + ROOM;
    let out = (at - eye).with_y(0.0);
    // (Against a wall it stays, however near: it's the player who moves.)
    let on_top = hit.is_none_or(|(_, face, _)| matches!(face, Dir::PosY | Dir::NegY));
    if on_top && out.dot(ahead) < near {
        at += ahead * (near - out.dot(ahead));
    }
    at
}

/// How it fits in `world` with its lowest corner at `corner`.
fn look(reg: &ShapeRegistry, world: &World, shown: &Shown, corner: I64Vec3) -> Look {
    let bricks = &shown.posed.bricks;
    let there = |b: &Brick| Brick {
        pos: b.pos + corner,
        ..*b
    };
    let room = |b: &&Brick| {
        let b = there(b);
        connect::gives_way(reg, &b, &world.overlapping(reg, &b))
    };
    let fits: Vec<bool> = bricks.iter().map(|b| room(&b)).collect();
    // From what holds on to the world, all that holds on to that.
    let sound = |k: &usize| fits[*k] && connect::placeable(reg, world, &there(&bricks[*k]));
    let mut held = vec![false; bricks.len()];
    let mut next: Vec<usize> = (0..bricks.len()).filter(sound).collect();
    let holds = !next.is_empty();
    next.iter().for_each(|&k| held[k] = true);
    while let Some(k) = next.pop() {
        for &n in &shown.joins[k] {
            let n = n as usize;
            if fits[n] && !std::mem::replace(&mut held[n], true) {
                next.push(n);
            }
        }
    }
    let some = |which: &dyn Fn(usize) -> bool| -> Vec<Brick> {
        let all = bricks.iter().enumerate();
        all.filter(|(k, _)| which(*k)).map(|(_, b)| *b).collect()
    };
    let blocked = some(&|k| !fits[k]);
    let hangs = some(&|k| holds && fits[k] && !held[k]);
    let mut model = Model::in_colour(reg, &blocked, colour::RED);
    let orange = Model::in_colour(reg, &hangs, colour::ORANGE);
    model.parts.extend(orange.parts);
    Look {
        blocked: blocked.len(),
        hangs: hangs.len(),
        holds,
        model,
    }
}

/// What there isn't in `bag` of what `bill` says, in words, if anything: what
/// most is missing of first.
fn missing(bill: &Bill, bag: &Bag) -> Option<String> {
    let (stuff, found) = bill.short(shapes(), bag);
    let colour = |c: u16| COLOURS.get(c as usize).map_or("", |c| c.name);
    let shape = |s: u16| shapes().get(ShapeId(s)).map_or("", |s| &s.name);
    let stuff = stuff.into_iter().map(|(c, n)| (n, colour(c)));
    let mut all: Vec<_> = stuff
        .chain(found.into_iter().map(|(s, n)| (n, shape(s))))
        .collect();
    all.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let named = |(n, name): &(u32, &str)| format!("{} {}", count(*n as usize), display_name(name));
    let mut names: Vec<String> = all.iter().take(3).map(named).collect();
    if all.len() > names.len() {
        names.push(format!("{} more kinds", all.len() - names.len()));
    }
    (!names.is_empty()).then(|| format!("Missing from your bag: {}", names.join(", ")))
}

impl Placing {
    /// Whether what's shown isn't as it's to be yet.
    pub fn is_busy(&self) -> bool {
        let as_wanted = self.posed.as_ref().is_some_and(|p| p.0 == self.pose);
        let looked = self.looked.map(|l| l.0);
        !as_wanted || self.looking.is_some() || looked.is_none() || looked != self.corner()
    }

    /// Where its lowest corner goes.
    fn corner(&self) -> Option<I64Vec3> {
        let (_, shown) = self.posed.as_ref()?;
        Some(shown.posed.corner(self.at) + self.nudge)
    }

    /// What there is to say of it.
    fn lines(&self, bag: Option<&Bag>) -> Vec<(String, [f32; 3])> {
        let mut lines = Vec::new();
        let n = pieces_of(self.plan.bricks.len());
        let how = match (self.loose, self.held) {
            (true, false) => "loose",
            (true, true) => "loose, held in place",
            (false, false) => "built into the world",
            (false, true) => "built into the world, held in place",
        };
        lines.push((format!("{n}, {how}"), PLAIN));
        if self.blocked > 0 {
            let s = if self.blocked == 1 { "has" } else { "have" };
            let n = count(self.blocked);
            lines.push((format!("{n} of them {s} no room there (red)"), BAD));
        }
        if self.hangs > 0 && !self.loose {
            let n = count(self.hangs);
            lines.push((format!("With nothing to hold on to (orange): {n}"), BAD));
        }
        if !self.loose && !self.holds && self.looked.is_some() {
            lines.push((
                "Nothing here holds it: it needs something to go on".into(),
                BAD,
            ));
        }
        if let Some((_, shown)) = &self.posed
            && !shown.posed.unlike.is_empty()
        {
            let names = (shown.posed.unlike.iter()).filter_map(|(shape, n)| {
                let shape = shapes().get(ShapeId(*shape))?;
                Some(format!("{n} {}", display_name(&shape.name)))
            });
            let mut names: Vec<String> = names.collect();
            let more = names.len().saturating_sub(3);
            names.truncate(3);
            if more > 0 {
                names.push(format!("{more} more kinds"));
            }
            lines.push((format!("Not mirrored: {}", names.join(", ")), BAD));
        }
        let trowel = bag.and_then(|b| trowel_for(b, self.plan.bricks.len()));
        if let Some(name) = trowel {
            lines.push((format!("Takes a {name}, and there's none in your bag"), BAD));
        }
        if let Some(bag) = bag {
            lines.extend(missing(&self.bill, bag).map(|l| (l, BAD)));
        }
        lines
    }
}

impl App {
    /// Have `entry` be set down: its ghost follows where the player points.
    pub(super) fn place_plan(&mut self, entry: &Entry) {
        let ahead = self.camera.forward().as_dvec3().with_y(0.0);
        self.plans.marking = None;
        self.show_frame(None);
        self.plans.placing = Some(Placing {
            name: entry.plan.name.clone(),
            plan: entry.plan.clone(),
            bill: entry.bill.clone(),
            not_loose: entry.not_loose,
            loose: entry.plan.loose && entry.not_loose.is_none(),
            pose: Pose {
                mirrored: false,
                quarters: facing(shapes(), &entry.plan, ahead),
            },
            at: DVec3::ZERO,
            held: false,
            nudge: I64Vec3::ZERO,
            posed: None,
            posing: None,
            looking: None,
            looked: None,
            blocked: 0,
            hangs: 0,
            holds: false,
        });
        self.held = None;
        if let Some(r) = &mut self.renderer {
            r.set_plan_ghost(None);
        }
    }

    /// Nothing's set down any more.
    pub(super) fn stop_placing(&mut self) {
        self.plans.placing = None;
        if let Some(r) = &mut self.renderer {
            r.set_plan_ghost(None);
        }
        // (The ghost of what's being built comes back.)
        for job in &mut self.plans.jobs {
            job.show_again();
        }
    }

    /// Where something `size` big goes, by where they point.
    fn plan_spot(&self, size: DVec3) -> DVec3 {
        let (eye, dir) = self.aim();
        let terrain = self.session.terrain();
        let land = terrain.and_then(|t| {
            let (brick, face, far) = t.raycast_firm(eye, dir, FAR)?;
            let shape = t.registry().get(brick.kind.shape)?;
            let bottom = brick.pos.y + shape.placed_bounds(brick.orient).min.y as i64;
            Some((eye + dir * far, face, bottom as f64, far))
        });
        // (On something loose, wherever that leans, it's just there.)
        let loose = terrain
            .and_then(|t| t.raycast_constructs(eye, dir, FAR))
            .map(|h| (eye + dir * h.2, Dir::PosY, 0.0, h.2));
        let near = [land, loose].into_iter().flatten();
        let hit = near.min_by(|a, b| a.3.total_cmp(&b.3));
        spot(
            size,
            (eye, dir),
            hit.map(|(p, face, bottom, _)| (p, face, bottom)),
        )
    }

    /// Have the ghost be as it's to be, and where; each frame.
    pub(super) fn update_placing(&mut self) {
        let showing = self.grabbed || self.dev.picture.is_some();
        let spot = match &self.plans.placing {
            Some(p) if !p.held && showing => p.posed.as_ref().map(|(_, s)| s.posed.size.as_dvec3()),
            _ => None,
        }
        .map(|size| self.plan_spot(size));
        let world = self.session.terrain().map(|t| t.world());
        let Some(p) = &mut self.plans.placing else {
            return;
        };
        if let Some(at) = spot {
            p.at = at;
        }
        if let Some((pose, later)) = &p.posing {
            if let Some((shown, model)) = later.take() {
                if let Some(r) = &mut self.renderer {
                    r.set_plan_ghost(Some(&model));
                }
                // (Just come: where they point is known by its size.)
                let first = p.posed.is_none();
                p.posed = Some((*pose, Arc::new(shown)));
                (p.posing, p.looking, p.looked) = (None, None, None);
                (p.blocked, p.hangs) = (0, 0);
                if first {
                    if let Some(r) = &mut self.renderer {
                        r.move_plan_ghost(DVec3::splat(1e7));
                    }
                    return;
                }
            } else if later.is_over() {
                p.posing = None;
            }
        }
        if p.posing.is_none() && p.posed.as_ref().is_none_or(|(pose, _)| *pose != p.pose) {
            let (plan, pose) = (p.plan.clone(), p.pose);
            let made = Later::of("ghost", move || {
                let posed = plan.posed(shapes(), pose);
                let model = Model::of(shapes(), &posed.bricks, &posed.cables, posed.size);
                (Shown::new(shapes(), posed), model)
            });
            p.posing = Some((pose, made));
        }
        let Some(corner) = p.corner() else {
            return;
        };
        if let Some(r) = &mut self.renderer {
            r.move_plan_ghost(corner.as_dvec3());
        }
        if let Some((at, later)) = &p.looking {
            if let Some(look) = later.take() {
                // (Of somewhere it no longer is, it's shown all the same: the
                // next is on its way.)
                let same = p.looked.is_some_and(|l| l.0 == *at)
                    && (p.blocked, p.hangs) == (look.blocked, look.hangs);
                (p.blocked, p.hangs, p.holds) = (look.blocked, look.hangs, look.holds);
                if let Some(r) = self.renderer.as_mut().filter(|_| !same) {
                    r.set_blocked((look.blocked + look.hangs > 0).then_some(&look.model));
                }
                p.looked = Some((*at, Instant::now()));
                p.looking = None;
            } else if later.is_over() {
                p.looking = None;
            }
        }
        // (What's loose goes up till there's room for it.)
        if p.loose {
            if p.blocked + p.hangs > 0
                && let Some(r) = &mut self.renderer
            {
                r.set_blocked(None);
            }
            (p.blocked, p.hangs, p.looking) = (0, 0, None);
            p.looked = Some((corner, Instant::now()));
        }
        let known = |(at, when): &(I64Vec3, Instant)| *at == corner && when.elapsed() < AGAIN;
        if p.looking.is_none()
            && !p.looked.as_ref().is_some_and(known)
            && let (Some(world), Some((_, shown))) = (world, &p.posed)
        {
            // (Sections are shared, not copied.)
            let (world, shown) = (world.clone(), shown.clone());
            let looked = Later::of("room", move || look(shapes(), &world, &shown, corner));
            p.looking = Some((corner, looked));
        }
    }

    /// Do `act` to what's being set down, if it's about that.
    pub(super) fn placing_act(&mut self, act: Act) -> bool {
        let by = self.nudge_by(act);
        let Some(p) = &mut self.plans.placing else {
            return false;
        };
        match act {
            Act::Place | Act::Paste => {
                self.set_plan_down();
                return true;
            }
            Act::Break => self.stop_placing(),
            Act::Turn => p.pose.quarters = (p.pose.quarters + 1) % 4,
            Act::Tip => {
                p.pose.mirrored = !p.pose.mirrored;
                // (It's mirrored before it's turned: seen from here, left
                // for right.)
                if p.pose.quarters % 2 == 1 {
                    p.pose.quarters = (p.pose.quarters + 2) % 4;
                }
            }
            Act::Hold => {
                p.held = !p.held;
                if !p.held {
                    p.nudge = I64Vec3::ZERO;
                }
            }
            Act::Settle => match p.not_loose {
                Some(why) if !p.loose => self.chat.push(why.into()),
                _ => (p.loose, p.looked) = (!p.loose, None),
            },
            _ => match by {
                Some(by) => {
                    // (Nudged, it's where they want it.)
                    p.held = true;
                    p.nudge += by;
                }
                None => return false,
            },
        }
        self.tick();
        true
    }

    /// Which way `act` nudges, as they look at it: by a stud, or a plate.
    pub(super) fn nudge_by(&self, act: Act) -> Option<I64Vec3> {
        let f = self.camera.forward();
        let ahead = if f.x.abs() > f.z.abs() {
            I64Vec3::X * f.x.signum() as i64
        } else {
            I64Vec3::Z * f.z.signum() as i64
        };
        let right = I64Vec3::new(-ahead.z, 0, ahead.x);
        let (stud, plate) = (UNITS_PER_STUD as i64, UNITS_PER_PLATE as i64);
        Some(match act {
            Act::NudgeForward => ahead * stud,
            Act::NudgeBack => -ahead * stud,
            Act::NudgeRight => right * stud,
            Act::NudgeLeft => -right * stud,
            Act::NudgeUp => I64Vec3::Y * plate,
            Act::NudgeDown => -I64Vec3::Y * plate,
            _ => return None,
        })
    }

    /// Set it down where its ghost is.
    fn set_plan_down(&mut self) {
        let Some(p) = &self.plans.placing else {
            return;
        };
        let (Some(corner), Some((pose, posed))) = (p.corner(), &p.posed) else {
            return;
        };
        let posed = &posed.posed;
        if *pose != p.pose || p.looked.is_none() {
            // (Its ghost isn't there yet.)
            return;
        }
        if !p.loose && !p.holds {
            self.chat
                .push("nothing there holds it: it needs studs to go on, or something built".into());
            return;
        }
        let (bricks, cables) = posed.at(corner);
        if p.loose && !self.session.survival() {
            self.session.paste(Craft::new(&bricks, &cables));
        } else {
            let wire: Vec<WireBrick> = bricks.iter().map(WireBrick::new).collect();
            let Some(job) = self.session.work_plan(p.loose, &wire, &cables) else {
                return;
            };
            self.history.record(Step::Work(job));
            let job = Job::of_plan(job, p.name.clone(), p.loose, posed.clone(), corner);
            self.plans.jobs.push(job);
        }
        self.audio.play(Sound::Place { size: 1.0 }, 1.0);
        self.stop_placing();
    }

    /// What the bar over the world says of it.
    pub(super) fn placing_bar(&self) -> Option<Bar> {
        let p = self.plans.placing.as_ref()?;
        let survival = self.session.survival();
        let way = |acts: &[Act], label| self.way(acts, label);
        let mut ways = vec![
            way(
                &[Act::Place],
                if p.loose || !survival {
                    "Set down"
                } else {
                    "Build"
                },
            ),
            way(&[Act::Turn], "Turn"),
            way(&[Act::Tip], "Mirror"),
            way(
                &[Act::Hold],
                if p.held {
                    "Let follow"
                } else {
                    "Hold in place"
                },
            ),
        ];
        if p.loose || p.not_loose.is_none() {
            ways.push(way(
                &[Act::Settle],
                if p.loose { "Build in" } else { "Loose" },
            ));
        }
        ways.push(self.nudge_way("Nudge"));
        ways.push(way(&[Act::Break], "Put away"));
        Some(Bar {
            title: p.name.clone(),
            lines: p.lines(survival.then(|| self.session.bag())),
            along: None,
            ways,
        })
    }

    pub(super) fn way(&self, acts: &[Act], label: &'static str) -> Way {
        Way {
            acts: acts.to_vec(),
            keys: acts.first().map_or(String::new(), |a| self.keys().name(*a)),
            label,
        }
    }

    pub(super) fn nudge_way(&self, label: &'static str) -> Way {
        let acts = [
            Act::NudgeForward,
            Act::NudgeBack,
            Act::NudgeLeft,
            Act::NudgeRight,
            Act::NudgeUp,
            Act::NudgeDown,
        ];
        let names = acts.map(|a| self.keys().name(a));
        let usual = ["Arrow up", "Arrow down", "Arrow left", "Arrow right"];
        let keys = match names[..4] == usual {
            true => format!("Arrows, {}, {}", names[4], names[5]),
            false => names.join(", "),
        };
        Way {
            acts: acts.to_vec(),
            keys,
            label,
        }
    }
}

#[cfg(test)]
mod tests {
    use superbrick_common::craft::{around, ready};

    use super::*;

    /// Whichever way one looks, it's set down in front of one, facing that
    /// way, and never where one stands.
    #[test]
    fn what_is_set_down_faces_away_and_leaves_room() {
        let reg = shapes();
        let eye = DVec3::new(500.0, 1050.0, -300.0);
        for (name, bricks, cables, _) in ready::vehicles(reg, I64Vec3::ZERO) {
            let plan = Plan::of(reg, name, true, &bricks, &cables);
            for k in 0..8 {
                let a = k as f64 * std::f64::consts::FRAC_PI_4 + 0.1;
                let ahead = DVec3::new(-a.sin(), 0.0, -a.cos());
                let down = (ahead - DVec3::Y * 4.0).normalize();
                for (dir, hit) in [
                    (ahead, None),
                    (down, Some((eye + down * 51.0, Dir::PosY, 0.0))),
                ] {
                    let pose = Pose {
                        mirrored: false,
                        quarters: facing(reg, &plan, ahead),
                    };
                    let posed = plan.posed(reg, pose);
                    let at = spot(posed.size.as_dvec3(), (eye, dir), hit);
                    let (bricks, _) = posed.at(posed.corner(at));
                    let b = around(reg, &bricks).unwrap();
                    let (lo, hi) = (b.min.as_dvec3(), b.max.as_dvec3());
                    let gap = (lo - eye).max(eye - hi).with_y(0.0);
                    assert!(gap.max_element() > 20.0, "{name} {k}: {lo} {hi}");
                    let seat = (bricks.iter())
                        .find(|b| reg.get(b.kind.shape).unwrap().is_seat())
                        .unwrap();
                    let front = seat.orient.apply(IVec3::NEG_Z).as_dvec3();
                    assert!(front.dot(ahead) > 0.7, "{name} {k}");
                }
            }
        }
    }

    #[test]
    fn against_a_wall_it_starts_where_the_wall_ends() {
        let size = DVec3::new(80.0, 24.0, 40.0);
        let (eye, dir) = (DVec3::new(300.0, 40.0, 5.0), DVec3::NEG_X);
        let wall = Some((DVec3::new(100.0, 40.0, 5.0), Dir::PosX, 24.0));
        assert_eq!(spot(size, (eye, dir), wall), DVec3::new(140.0, 24.0, 5.0));
    }

    #[test]
    fn what_has_no_room_is_told_apart_and_what_stands_on_nothing_holds_nowhere() {
        use superbrick_common::colour::{GREEN, RED};
        use superbrick_common::craft::ready::piece;
        let reg = shapes();
        let up = Orientation::IDENTITY;
        let at = |x, y| I64Vec3::new(x, y, 0);
        // Two, and one on the second.
        let bricks =
            [(0, 0), (100, 0), (100, 12)].map(|(x, y)| piece(reg, "brick_2x4", RED, up, at(x, y)));
        let posed = Plan::of(reg, "Two", false, &bricks, &[]).posed(reg, Pose::default());
        let posed = Shown::new(reg, posed);
        let mut world = World::new();
        for x in [0, 100] {
            let ground = piece(reg, "plate_4x4", GREEN, up, at(x, 0));
            world.place(reg, ground).unwrap();
        }
        let on = look(reg, &world, &posed, at(0, 4));
        assert_eq!((on.blocked, on.hangs, on.holds), (0, 0, true));
        world
            .place(reg, piece(reg, "plate_1x1", GREEN, up, at(100, 4)))
            .unwrap();
        let on = look(reg, &world, &posed, at(0, 4));
        assert_eq!((on.blocked, on.hangs, on.holds), (1, 1, true));
        assert!(!on.model.parts.is_empty());
        let over = look(reg, &world, &posed, at(0, 400));
        assert_eq!((over.blocked, over.hangs, over.holds), (0, 0, false));
    }
}
