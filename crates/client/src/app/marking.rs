//! Marking a box in the world to make a plan of (docs/building.md §2): one
//! corner, the one across from it, and then any side moved by looking at it
//! and pulling.

use std::sync::Arc;

use glam::{DVec3, I64Vec3};
use superbrick_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use superbrick_common::orientation::Dir;
use superbrick_common::plan::take::{Taken, boxed, fitted};
use superbrick_common::plan::{MAX_BRICKS, MAX_SIZE, Plan};
use superbrick_common::protocol::WireBrick;
use superbrick_common::protocol::works::Task;

use super::App;
use crate::build::Step;
use crate::input::bindings::Act;
use crate::plans::frame::frame;
use crate::plans::later::Later;
use crate::plans::model::Model;
use crate::plans::shapes;
use crate::ui::bar::{BAD, Bar, PLAIN};
use crate::ui::library::{count, pieces_of};

/// How far off a corner can be pointed at, and where it is if nothing's
/// there (units).
const FAR: f64 = 4000.0;
const AHEAD: f64 = 300.0;

/// What a box is counted in: a stud by a plate by a stud.
const CELL: I64Vec3 = I64Vec3::new(
    UNITS_PER_STUD as i64,
    UNITS_PER_PLATE as i64,
    UNITS_PER_STUD as i64,
);

/// A side that's being pulled: where it was taken hold of, and how the box
/// was then.
#[derive(Clone, Copy)]
struct Pull {
    side: Dir,
    from: DVec3,
    was: WorldBox,
}

/// How much is in it.
struct Counted {
    of: (WorldBox, bool),
    taken: Arc<Taken>,
}

#[derive(Default)]
pub(super) struct Marking {
    /// The first corner's cell, till there's a second.
    first: Option<I64Vec3>,
    /// The box as it's shown, and whether it's more than being pointed at.
    shown: Option<WorldBox>,
    set: bool,
    /// The side looked at.
    lit: Option<Dir>,
    pull: Option<Pull>,
    land: bool,
    counted: Option<Counted>,
    counting: Option<((WorldBox, bool), Later<Taken>)>,
    fitting: Option<Later<Option<WorldBox>>>,
    /// What the frame drawn is of.
    drawn: Option<(WorldBox, Option<Dir>)>,
}

/// The cell `at` is in.
fn cell(at: DVec3) -> I64Vec3 {
    at.floor().as_i64vec3().div_euclid(CELL) * CELL
}

/// The box from one cell to another, both in it, as big as a plan may be.
fn between(a: I64Vec3, b: I64Vec3) -> WorldBox {
    let most = I64Vec3::splat(MAX_SIZE) / CELL * CELL - CELL;
    let b = b.clamp(a - most, a + most);
    WorldBox {
        min: a.min(b),
        max: a.max(b) + CELL,
    }
}

/// The side of `b` that somebody at `eye` who looks along `dir` looks at, and
/// how far off that is: from inside, the one before them.
fn side_at(b: WorldBox, eye: DVec3, dir: DVec3) -> Option<(Dir, f64)> {
    let (lo, hi) = (b.min.as_dvec3() - eye, b.max.as_dvec3() - eye);
    // (Along an axis one doesn't look at all: always in, or never.)
    let near_to = |d: f64| if d.abs() < 1e-9 { 1e-9 } else { d };
    let along = DVec3::from_array(dir.to_array().map(near_to));
    let (a, b) = (lo / along, hi / along);
    let (enter, leave) = (a.min(b), a.max(b));
    let (at, out) = (enter.max_element(), leave.min_element());
    if at > out || out <= 0.0 {
        return None;
    }
    let sides = [
        [Dir::NegX, Dir::PosX],
        [Dir::NegY, Dir::PosY],
        [Dir::NegZ, Dir::PosZ],
    ];
    let inside = at <= 0.0;
    let (t, which) = if inside { (out, leave) } else { (at, enter) };
    let axis = (0..3).find(|&k| which[k] == t)?;
    let far = (along[axis] > 0.0) == inside;
    Some((sides[axis][far as usize], t))
}

/// How far along `axis` from `from` is nearest to what somebody at `eye`
/// looks at along `dir`. None if they look along it.
fn along(from: DVec3, axis: DVec3, eye: DVec3, dir: DVec3) -> Option<f64> {
    let (between, turn) = (from - eye, axis.dot(dir));
    let apart = 1.0 - turn * turn;
    if apart < 0.01 {
        return None;
    }
    let t = (turn * between.dot(dir) - between.dot(axis)) / apart;
    t.is_finite().then_some(t)
}

/// `b` with `side` moved out by `by` (units), to whole cells: never thinner
/// than one, nor bigger than a plan may be.
fn moved(b: WorldBox, side: Dir, by: f64) -> WorldBox {
    let n = side.vec().as_i64vec3();
    let axis = (0..3).find(|&k| n[k] != 0).unwrap_or(0);
    let (step, size) = (CELL[axis], b.max[axis] - b.min[axis]);
    let by = (by.clamp(-1e6, 1e6) / step as f64).round() as i64 * step;
    let by = by.clamp(step - size, (MAX_SIZE / step * step - size).max(0));
    let mut b = b;
    match n[axis] > 0 {
        true => b.max[axis] += by,
        false => b.min[axis] -= by,
    }
    b
}

impl Marking {
    /// Whether it's not all said yet of what's in it.
    pub fn is_busy(&self) -> bool {
        self.fitting.is_some()
            || (self.set && self.counted.as_ref().map(|c| c.of) != self.now())
            || self.shown.is_none()
    }

    fn now(&self) -> Option<(WorldBox, bool)> {
        self.shown.map(|b| (b, self.land))
    }

    /// What's in it as it is now, if that's known and can be kept; or why
    /// not.
    fn taken(&self) -> Result<Arc<Taken>, String> {
        let known = (self.counted.as_ref()).filter(|c| self.set && Some(c.of) == self.now());
        let Some(c) = known else {
            return Err("wait till it's counted".into());
        };
        if c.taken.too_many() {
            let most = count(MAX_BRICKS);
            return Err(format!("that's more than a plan can have: {most} pieces"));
        }
        if c.taken.bricks.is_empty() {
            return Err("there's nothing built in that box".into());
        }
        Ok(c.taken.clone())
    }

    fn lines(&self) -> Vec<(String, [f32; 3])> {
        let mut lines = Vec::new();
        let Some(b) = self.shown.filter(|_| self.first.is_some() || self.set) else {
            return vec![("Point at one corner".into(), PLAIN)];
        };
        let n = (b.max - b.min) / CELL;
        lines.push((
            format!("{} x {} studs, {} plates high", n.x, n.z, n.y),
            PLAIN,
        ));
        if !self.set {
            lines.push(("Point at the corner across from it".into(), PLAIN));
            return lines;
        }
        let Some(c) = &self.counted else {
            return lines;
        };
        let (n, most) = (pieces_of(c.taken.count), count(MAX_BRICKS));
        lines.push(match c.taken.too_many() {
            true => (format!("{n}: a plan can have {most}"), BAD),
            false => (n, PLAIN),
        });
        if c.taken.across > 0 {
            let n = count(c.taken.across);
            lines.push((format!("Sticking out, so not taken: {n}"), BAD));
        }
        if c.taken.land > 0 && c.taken.count == 0 {
            lines.push(("Only land in it".into(), BAD));
        }
        lines
    }
}

impl App {
    /// Have the player mark a box: they point at its corners.
    pub(super) fn start_marking(&mut self) {
        if self.plans.placing.is_some() {
            self.stop_placing();
        }
        self.plans.marking = Some(Marking::default());
        self.held = None;
        self.tick();
    }

    pub(super) fn stop_marking(&mut self) {
        self.plans.marking = None;
        self.show_frame(None);
    }

    pub(super) fn show_frame(&mut self, of: Option<(WorldBox, Option<Dir>)>) {
        let Some(r) = &mut self.renderer else {
            return;
        };
        // (The mirror's is there whenever nothing else has one.)
        let of = of.or_else(|| Some((self.shaping.frame()?, None)));
        let made: Option<(DVec3, Model)> = of.map(|(b, lit)| {
            let (from, model) = frame(b.max - b.min, lit);
            (b.min.as_dvec3() + from, model)
        });
        r.set_frame(made.as_ref().map(|(at, m)| (*at, m)));
    }

    /// The cell of what the player points at.
    fn aimed_cell(&self) -> I64Vec3 {
        let (eye, dir) = self.aim();
        let hit = (self.session.terrain())
            .and_then(|t| t.raycast_firm(eye, dir, FAR))
            .map(|h| (eye + dir * h.2, h.1));
        match hit {
            // (Just under the face: in the brick, not before it.)
            Some((at, face)) => cell(at - face.vec().as_dvec3() * 0.5),
            None => cell(eye + dir * AHEAD),
        }
    }

    /// Bring the box up to what's pointed at; each frame.
    pub(super) fn update_marking(&mut self) {
        if self.plans.marking.is_none() {
            return;
        }
        let showing = self.grabbed || self.dev.picture.is_some();
        let aimed = self.aimed_cell();
        let (eye, dir) = self.aim();
        let world = self.session.terrain().map(|t| t.world());
        let Some(m) = &mut self.plans.marking else {
            return;
        };
        if let Some(later) = &m.fitting {
            match later.take() {
                Some(Some(b)) => (m.shown, m.fitting) = (Some(b), None),
                Some(None) => {
                    m.fitting = None;
                    self.chat.push("there's nothing built in that box".into());
                }
                None if later.is_over() => m.fitting = None,
                None => {}
            }
        }
        if !m.set {
            if showing || m.shown.is_none() {
                m.shown = Some(between(m.first.unwrap_or(aimed), aimed));
            }
        } else if let Some(p) = m.pull {
            let by = along(p.from, p.side.vec().as_dvec3(), eye, dir);
            if let Some(by) = by {
                m.shown = Some(moved(p.was, p.side, by));
            }
        } else if showing {
            let at = m.shown.and_then(|b| side_at(b, eye, dir));
            m.lit = at.map(|a| a.0);
        }
        if let Some((of, later)) = &m.counting {
            if let Some(taken) = later.take() {
                let taken = Arc::new(taken);
                m.counted = Some(Counted { of: *of, taken });
                m.counting = None;
            } else if later.is_over() {
                m.counting = None;
            }
        }
        let known = m.counted.as_ref().map(|c| c.of);
        if m.set
            && m.counting.is_none()
            && let (Some(of), Some(world)) = (m.now().filter(|n| known != Some(*n)), world)
        {
            let world = world.clone();
            let counted = move || boxed(shapes(), &world, of.0, of.1);
            m.counting = Some((of, Later::of("count", counted)));
        }
        let drawn = m.shown.map(|b| (b, m.lit));
        if m.drawn != drawn {
            m.drawn = drawn;
            self.show_frame(drawn);
        }
    }

    /// Let go of the side that's being pulled.
    pub(super) fn let_go_side(&mut self) {
        if let Some(m) = &mut self.plans.marking {
            m.pull = None;
        }
    }

    /// Do `act` to the box that's being marked, if it's about that.
    pub(super) fn marking_act(&mut self, act: Act) -> bool {
        let nudge = self.nudge_by(act);
        let (eye, dir) = self.aim();
        let aimed = self.aimed_cell();
        let world = self.session.terrain().map(|t| t.world().clone());
        let creative = !self.session.survival();
        let Some(m) = &mut self.plans.marking else {
            return false;
        };
        match act {
            Act::Place if m.set => {
                let side = m.shown.and_then(|b| Some((b, side_at(b, eye, dir)?)));
                m.pull = side.map(|(was, (side, far))| Pull {
                    side,
                    from: eye + dir * far,
                    was,
                });
            }
            Act::Place => match m.first {
                None => m.first = Some(aimed),
                Some(first) => {
                    m.shown = Some(between(first, aimed));
                    m.set = true;
                }
            },
            // (A step back each time.)
            Act::Break if m.set => *m = Marking::default(),
            Act::Break if m.first.is_some() => m.first = None,
            Act::Break => self.stop_marking(),
            Act::Turn if m.set => {
                if let (Some(b), Some(world)) = (m.shown, world) {
                    let fit = move || fitted(shapes(), &world, b);
                    m.fitting = Some(Later::of("fit", fit));
                }
            }
            Act::Tip => m.land = !m.land,
            Act::Mark if m.set => self.take_box(true, false),
            Act::Mark => self.stop_marking(),
            Act::Copy if m.set => self.take_box(false, false),
            Act::Cut if m.set && creative => self.take_box(false, true),
            Act::Cut => (self.chat).push("only creative worlds have cutting".into()),
            Act::Copy | Act::Turn => {}
            _ => {
                let Some(by) = nudge else {
                    return false;
                };
                if let Some(b) = m.shown.filter(|_| m.set) {
                    // The side looked at if that can go that way, else the
                    // one that faces it.
                    let facing = |d: &Dir| d.vec().as_i64vec3() == by.signum();
                    let along = |d: &Dir| d.vec().as_i64vec3().abs() == by.signum().abs();
                    let side = (m.lit.filter(along)).or_else(|| Dir::ALL.into_iter().find(facing));
                    if let Some(side) = side {
                        let out = by.dot(side.vec().as_i64vec3());
                        m.shown = Some(moved(b, side, out as f64));
                    }
                }
            }
        }
        self.tick();
        true
    }

    /// Keep what's in the box, or have it be what was copied; and with
    /// `cut`, take it down.
    fn take_box(&mut self, keep: bool, cut: bool) {
        let Some(m) = &self.plans.marking else {
            return;
        };
        let taken = match m.taken() {
            Ok(taken) => taken,
            Err(why) => return self.chat.push(why),
        };
        let name = if keep { "New plan" } else { "Copy" };
        let plan = Plan::of(shapes(), name, false, &taken.bricks, &taken.cables);
        if cut {
            let wire: Vec<WireBrick> = taken.bricks.iter().map(WireBrick::new).collect();
            if let Some(job) = self.session.work(Task::Take, &wire, &[]) {
                self.history.record(Step::Work(job));
            }
        }
        self.stop_marking();
        if keep {
            self.keep_and_name(plan);
        } else {
            self.copied(plan);
        }
    }

    /// What the bar over the world says of it.
    pub(super) fn marking_bar(&self) -> Option<Bar> {
        let m = self.plans.marking.as_ref()?;
        let mut ways = Vec::new();
        if m.set {
            ways.push(self.way(&[Act::Mark], "Keep as a plan"));
            ways.push(self.way(&[Act::Copy], "Copy"));
            ways.push(self.way(&[Act::Place], "Hold to pull a side"));
            ways.push(self.way(&[Act::Turn], "Fit to what's built"));
            let land = if m.land {
                "Leave land and plants"
            } else {
                "Land and plants too"
            };
            ways.push(self.way(&[Act::Tip], land));
            ways.push(self.nudge_way("Move a side"));
        } else {
            ways.push(self.way(&[Act::Place], "Corner"));
        }
        let back = m.first.is_some() || m.set;
        ways.push(self.way(&[Act::Break], if back { "Start over" } else { "Stop" }));
        Some(Bar {
            title: "Mark a box to keep".into(),
            lines: m.lines(),
            along: None,
            ways,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(min: [i64; 3], max: [i64; 3]) -> WorldBox {
        WorldBox {
            min: I64Vec3::from_array(min),
            max: I64Vec3::from_array(max),
        }
    }

    #[test]
    fn a_box_has_both_its_corners_in_it_whichever_way_they_lie() {
        let corner = |x, y, z| cell(DVec3::new(x, y, z));
        let (one, other) = (corner(-3.0, 9.0, 25.0), corner(31.0, -1.0, 4.0));
        let all = b([-10, -4, 0], [40, 12, 30]);
        assert_eq!(between(one, other), all);
        assert_eq!(between(other, one), all);
        assert_eq!(between(one, one), b([-10, 8, 20], [0, 12, 30]));
        let huge = between(one, corner(1e9, 1e9, -1e9));
        assert!((huge.max - huge.min).max_element() <= MAX_SIZE);
    }

    #[test]
    fn one_looks_at_the_near_side_from_without_and_the_far_from_within() {
        let all = b([0, 0, 0], [100, 40, 100]);
        let at = |eye: [f64; 3], dir: DVec3| {
            side_at(all, DVec3::from_array(eye), dir).map(|(d, t)| (d, t.round()))
        };
        assert_eq!(
            at([50.0, 20.0, 300.0], DVec3::NEG_Z),
            Some((Dir::PosZ, 200.0))
        );
        assert_eq!(
            at([50.0, 20.0, 50.0], DVec3::NEG_Z),
            Some((Dir::NegZ, 50.0))
        );
        assert_eq!(
            at([50.0, 90.0, 50.0], DVec3::NEG_Y),
            Some((Dir::PosY, 50.0))
        );
        assert_eq!(at([-50.0, 20.0, 50.0], DVec3::X), Some((Dir::NegX, 50.0)));
        assert_eq!(at([-50.0, 20.0, 50.0], DVec3::NEG_X), None);
        assert_eq!(at([-50.0, 90.0, 50.0], DVec3::X), None);
    }

    #[test]
    fn a_side_goes_where_one_looks_and_never_through_the_other() {
        let all = b([0, 0, 0], [100, 40, 100]);
        // From the side, one looks 60 units further along than it is.
        let (eye, from) = (
            DVec3::new(160.0, 20.0, 500.0),
            DVec3::new(100.0, 20.0, 50.0),
        );
        let by = along(from, DVec3::X, eye, DVec3::NEG_Z).unwrap();
        assert_eq!(moved(all, Dir::PosX, by), b([0, 0, 0], [160, 40, 100]));
        assert_eq!(along(from, DVec3::X, eye, DVec3::X), None);
        assert_eq!(moved(all, Dir::NegX, 14.0), b([-10, 0, 0], [100, 40, 100]));
        assert_eq!(moved(all, Dir::PosY, -900.0), b([0, 0, 0], [100, 4, 100]));
        let huge = moved(all, Dir::NegY, 1e12);
        assert!(huge.max.y - huge.min.y <= MAX_SIZE);
    }
}
