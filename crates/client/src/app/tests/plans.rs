//! Plans set down, marked, copied and built, against what the server's asked.

use std::time::Duration;

use superbrick_common::colour::GREEN;
use superbrick_common::craft::ready::piece;
use superbrick_common::orientation::Orientation;
use superbrick_common::plan::Plan;
use superbrick_common::protocol::works::{Progress, Stage, Task, Want, Work};
use superbrick_common::section::BrickFlags;

use super::*;
use crate::plans::shapes;

/// How long threads may take for what they're asked.
const LONG: Duration = Duration::from_secs(60);

/// Go on till `done` with it.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let from = Instant::now();
    while !done(app) {
        assert!(from.elapsed() < LONG, "still not {what}");
        app.see_to_plans(0.0);
        std::thread::yield_now();
    }
}

fn settled(app: &mut App) {
    // (It hears of what's changed.)
    app.see_to_plans(0.0);
    until(app, "settled", |a| !a.plans.is_busy());
}

/// A creative or survival world with a floor under where they look, and them
/// looking down at it.
pub(super) fn on_floor(mode: Mode) -> (App, ServerEnd) {
    let mut app = app();
    let server = enter(&mut app, mode, stuff(&[RED]), None);
    (app.grabbed, app.entered) = (true, None);
    let mut floor = Vec::new();
    for x in -8..8 {
        for z in -8..8 {
            let at = I64Vec3::new(80 * x, -4, 80 * z);
            let flags = BrickFlags::NATURAL;
            let b = piece(shapes(), "plate_8x8", GREEN, Orientation::IDENTITY, at);
            floor.push(Brick { flags, ..b });
        }
    }
    app.session.terrain_mut().unwrap().have(&floor);
    app.camera.pos = DVec3::new(5.0, 100.0, 105.0);
    (app.camera.yaw, app.camera.pitch) = (0.0, -0.7);
    // (No files of this computer's are looked at.)
    app.plans.library.fill(vec![tower()]);
    said(&server);
    (app, server)
}

fn bricks() -> Vec<Brick> {
    let at = |k: i64| I64Vec3::new(0, 12 * k, 0);
    let one = |k| piece(shapes(), "brick_2x4", RED, Orientation::IDENTITY, at(k));
    (0..3).map(one).collect()
}

fn tower() -> Plan {
    Plan::of(shapes(), "Tower", false, &bricks(), &[])
}

/// The jobs asked for: what, and with which bricks.
pub(super) fn jobs(said: &[ClientMsg]) -> Vec<(u32, Task, Vec<Brick>)> {
    let mut all: Vec<(u32, Task, Vec<Brick>)> = Vec::new();
    for msg in said {
        match msg {
            ClientMsg::Work(Work::Begin { job, task, .. }) => all.push((*job, *task, vec![])),
            ClientMsg::Work(Work::More { job, bricks }) => {
                let it = all.iter_mut().find(|j| j.0 == *job).unwrap();
                it.2.extend(bricks.iter().filter_map(|b| b.brick(shapes())));
            }
            _ => {}
        }
    }
    all
}

#[test]
fn a_plan_is_built_where_its_ghost_stands_and_taken_back_as_one() {
    let (mut app, server) = on_floor(Mode::Survival);
    app.place_named("tower");
    settled(&mut app);
    app.begin(Act::Turn, false);
    app.begin(Act::NudgeUp, false);
    app.begin(Act::NudgeDown, false);
    app.begin(Act::NudgeRight, false);
    settled(&mut app);
    // (Held where it was nudged to, however they look round.)
    app.camera.yaw = 2.0;
    settled(&mut app);
    app.begin(Act::Place, false);
    assert!(app.plans.placing.is_none());
    let said_now = said(&server);
    let is_plan = |m: &ClientMsg| matches!(m, ClientMsg::Work(Work::Plan { .. }));
    assert!(said_now.iter().any(is_plan), "it counts as one for goals");
    let all = jobs(&said_now);
    let [(job, Task::Lay, bricks)] = &all[..] else {
        panic!("{all:?}");
    };
    assert_eq!(bricks.len(), 3);
    assert_eq!(bricks.iter().map(|b| b.pos.y).min(), Some(0));
    assert!(app.works_bar().is_some());
    app.undo(false);
    let undone = Work::Undo { job: *job };
    assert!(said(&server).contains(&ClientMsg::Work(undone)));
}

#[test]
fn what_would_hang_in_the_air_is_not_begun() {
    let (mut app, server) = on_floor(Mode::Creative);
    app.place_named("tower");
    settled(&mut app);
    for _ in 0..5 {
        app.begin(Act::NudgeUp, false);
    }
    settled(&mut app);
    app.begin(Act::Place, false);
    assert!(app.plans.placing.is_some());
    assert_eq!(jobs(&said(&server)).len(), 0);
    app.begin(Act::Break, false);
    assert!(app.plans.placing.is_none());
}

#[test]
fn vehicles_are_set_down_loose_at_once_or_as_a_job_in_survival() {
    for mode in [Mode::Creative, Mode::Survival] {
        let (mut app, server) = on_floor(mode);
        app.set_down_ready(2);
        settled(&mut app);
        let bar = app.placing_bar().unwrap();
        let told = |what: &str| bar.lines.iter().any(|l| l.0.starts_with(what));
        let survival = mode == Mode::Survival;
        assert_eq!(told("Missing from your bag: "), survival, "{:?}", bar.lines);
        app.begin(Act::Place, false);
        assert!(app.plans.placing.is_none());
        let said_now = said(&server);
        let pasted = said_now.iter().any(|m| matches!(m, ClientMsg::Paste(_)));
        assert_eq!(pasted, !survival);
        let jobs = jobs(&said_now);
        assert_eq!(jobs.len(), survival as usize);
        let Some((job, task, bricks)) = jobs.first() else {
            continue;
        };
        assert!(*task == Task::Loose && bricks.len() > 5);
        app.undo(false);
        assert!(said(&server).contains(&ClientMsg::Work(Work::Undo { job: *job })));
    }
}

#[test]
fn what_is_joined_is_copied_and_pasted_as_a_whole() {
    let (mut app, server) = on_floor(Mode::Creative);
    app.paste();
    assert!(app.plans.wish.is_none(), "there's nothing yet");
    app.session.terrain_mut().unwrap().have(&bricks());
    app.camera.pos = DVec3::new(5.0, 20.0, 105.0);
    app.camera.pitch = 0.0;
    app.copy(false);
    // (Pressed at once, it's set down when it's there.)
    app.paste();
    settled(&mut app);
    let n = app.plans.library.copied().map(|e| e.plan.bricks.len());
    assert_eq!(n, Some(3));
    // Three in a tower have no room in one another.
    let placing = app.plans.placing.as_ref().unwrap();
    assert!(!placing.is_busy());
    app.camera.yaw = 2.0;
    app.camera.pitch = -0.7;
    settled(&mut app);
    app.begin(Act::Paste, false);
    let all = jobs(&said(&server));
    assert_eq!((all.len(), all[0].2.len()), (1, 3));
}

#[test]
fn a_marked_box_is_pulled_bigger_and_cut_out() {
    let (mut app, server) = on_floor(Mode::Creative);
    app.session.terrain_mut().unwrap().have(&bricks());
    app.camera.pos = DVec3::new(5.0, 6.0, 305.0);
    app.camera.pitch = 0.0;
    app.begin(Act::Mark, false);
    settled(&mut app);
    // From the lowest brick to the highest, then as big as they are.
    for y in [6.0, 30.0] {
        app.camera.pos.y = y;
        settled(&mut app);
        app.begin(Act::Place, false);
        app.end(On::from(MouseButton::Right));
        settled(&mut app);
    }
    app.begin(Act::Cut, false);
    assert!(
        app.plans.marking.is_some(),
        "a brick that sticks out isn't taken"
    );
    app.begin(Act::Turn, false);
    settled(&mut app);
    let count = |app: &App| app.marking_bar().unwrap().lines[1].0.clone();
    assert_eq!(count(&app), "3 pieces");
    // The near side's pulled in by looking elsewhere, and that leaves some
    // out; and back.
    app.camera.pos = DVec3::new(305.0, 6.0, 10.0);
    app.camera.yaw = std::f32::consts::FRAC_PI_2;
    settled(&mut app);
    for _ in 0..2 {
        app.begin(Act::NudgeForward, false);
    }
    settled(&mut app);
    assert_eq!(count(&app), "0 pieces");
    for _ in 0..2 {
        app.begin(Act::NudgeBack, false);
    }
    settled(&mut app);
    assert_eq!(count(&app), "3 pieces");
    app.begin(Act::Cut, false);
    assert!(app.plans.marking.is_none());
    settled(&mut app);
    let all = jobs(&said(&server));
    assert_eq!((all.len(), all[0].1, all[0].2.len()), (1, Task::Take, 3));
    assert!(app.plans.library.copied().is_some());
}

#[test]
fn what_a_job_waits_for_is_said_and_it_can_be_stopped() {
    let (mut app, server) = on_floor(Mode::Survival);
    app.place_named("Tower");
    settled(&mut app);
    app.begin(Act::Place, false);
    let job = jobs(&said(&server))[0].0;
    let mut progress = Progress {
        job,
        done: 1,
        left_out: 0,
        of: 3,
        state: Stage::Waits(Want::Stuff {
            colour: RED.0,
            more: 1200,
        }),
    };
    server.send(ServerMsg::Progress(progress.clone())).unwrap();
    app.frame();
    let bar = app.works_bar().unwrap();
    let lines: Vec<&str> = bar.lines.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(lines, ["1 of 3", "Needs 1,200 more red"]);
    app.begin(Act::Hold, false);
    assert!(said(&server).contains(&ClientMsg::Work(Work::Stop { job })));
    progress.state = Stage::Stopped;
    server.send(ServerMsg::Progress(progress)).unwrap();
    app.frame();
    app.see_to_plans(0.0);
    assert!(app.works_bar().is_none());
}

#[test]
fn nothing_of_plans_goes_along_to_the_next_world() {
    let (mut app, _server) = on_floor(Mode::Creative);
    app.set_library(true);
    app.place_named("Tower");
    assert!(app.busy());
    let _b = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert!(!app.busy() && app.plans.placing.is_none());
    app.begin(Act::Mark, false);
    let _c = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert!(app.plans.marking.is_none());
}
