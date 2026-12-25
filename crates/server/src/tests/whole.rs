//! Loose things set down as a job, and taken back.

use superbrick_common::colour::{COPPER, METAL, RED};
use superbrick_common::protocol::works::{Progress, Stage, Task, Want, Work};
use superbrick_common::rules::Mode;
use superbrick_common::survival::bag::{Bag, ROOM};
use superbrick_common::survival::health::Harm;

use super::works::{
    FLOOR, all_goals_done, bag, brick, finish, goal, progress, redo, undo, wire, world,
};
use super::*;

/// Two bricks with a battery and a switch on them, that stand on the floor.
fn thing(server: &Server) -> Vec<WireBrick> {
    vec![
        wire(server, "brick_2x4", RED, [60, 4, 40]),
        wire(server, "brick_2x4", RED, [60, 16, 40]),
        wire(server, "battery_1x1", RED, [60, 28, 40]),
        wire(server, "switch_off", RED, [60, 28, 60]),
    ]
}

/// Just what that takes: one battery's there, the switch has to be made.
fn all_it_takes() -> Bag {
    Bag {
        stuff: [(RED.0, 48), (COPPER.0, 2), (METAL.0, 1)].into(),
        parts: [("battery_1x1".to_string(), 1)].into(),
    }
}

/// A survival world with somebody who has just what `thing` takes, and is
/// through with all goals.
fn ready() -> (Server, ClientEnd, Vec<WireBrick>) {
    let (mut server, a) = world(Mode::Survival);
    all_goals_done(&mut server);
    *bag(&mut server) = all_it_takes();
    a.send(ClientMsg::Position(near())).unwrap();
    server.tick();
    let thing = thing(&server);
    (server, a, thing)
}

fn near() -> DVec3 {
    DVec3::new(20.0, FLOOR as f64 + 54.0, 20.0)
}

fn say(a: &ClientEnd, job: u32, bricks: &[WireBrick]) {
    let work = |w| a.send(ClientMsg::Work(w)).unwrap();
    work(Work::Begin {
        job,
        task: Task::Loose,
        bricks: bricks.len() as u32,
    });
    work(Work::Plan { job });
    work(Work::More {
        job,
        bricks: bricks.to_vec(),
    });
}

/// Tick `n` times: what was last said of a job.
fn go(server: &mut Server, a: &ClientEnd, n: u32) -> Option<Progress> {
    (0..n).for_each(|_| server.tick());
    progress(&drain(a)).pop()
}

fn stop(a: &ClientEnd, job: u32) {
    a.send(ClientMsg::Work(Work::Stop { job })).unwrap();
}

/// It's all in the bag and there's nothing there, or the other way round.
fn all_or_nothing(server: &mut Server) -> bool {
    let there = server.constructs.len();
    let has = bag(server).clone();
    assert!(
        (there, &has) == (0, &all_it_takes()) || there == 1 && has.is_empty(),
        "{there} there, and {has:?}"
    );
    there == 1
}

#[test]
fn a_loose_thing_is_there_at_once_when_its_pieces_have_taken_their_time() {
    let (mut server, a, thing) = ready();
    say(&a, 1, &thing);
    let mut ticks = 0;
    while !all_or_nothing(&mut server) {
        server.tick();
        ticks += 1;
        assert!(ticks < 60);
    }
    // (Bare hands do six pieces a second.)
    assert!((15..=25).contains(&ticks), "{ticks}");
    let p = progress(&drain(&a)).pop().unwrap();
    assert_eq!((p.state, p.done, p.of), (Stage::Finished, 4, 4));
    let c = &server.constructs[0];
    assert_eq!(c.bricks.len(), 4);
    // What's built has its batteries empty, or there'd be power for nothing.
    assert_eq!(c.fills_now().into_values().collect::<Vec<_>>(), [0.0]);
    assert!(server.brick_there(&thing[0]).is_none(), "it's not built in");
}

#[test]
fn stopping_dying_and_leaving_lose_nothing() {
    let (mut server, a, thing) = ready();
    say(&a, 1, &thing);
    go(&mut server, &a, 10);
    stop(&a, 1);
    let p = go(&mut server, &a, 30).unwrap();
    assert_eq!(p.state, Stage::Stopped);
    assert!(!all_or_nothing(&mut server));
    // There's nothing to undo of it.
    undo(&a, 1);
    let p = go(&mut server, &a, 30).unwrap();
    assert_eq!((p.state, p.of), (Stage::Stopped, 0));
    assert!(!all_or_nothing(&mut server));

    say(&a, 2, &thing);
    go(&mut server, &a, 10);
    a.send(ClientMsg::Hurt(Harm::Fall, 200)).unwrap();
    let p = go(&mut server, &a, 30).unwrap();
    assert_eq!(p.state, Stage::Stopped);
    assert!(server.constructs.iter().all(|c| c.bricks.len() != 4));

    let (mut server, a, thing) = ready();
    say(&a, 1, &thing);
    go(&mut server, &a, 10);
    drop(a);
    (0..30).for_each(|_| server.tick());
    assert!(server.clients.is_empty() && server.constructs.is_empty());
    let life = server.lives.all.values().next().unwrap();
    assert_eq!(life.bag, all_it_takes());
}

#[test]
fn it_takes_a_trowel_that_does_as_many_pieces() {
    let (mut server, a, _) = ready();
    let tower: Vec<_> = (0..17)
        .map(|k| wire(&server, "plate_1x1", RED, [60, 4 + 4 * k, 40]))
        .collect();
    say(&a, 1, &tower);
    let p = go(&mut server, &a, 40).unwrap();
    assert_eq!((p.state, p.done), (Stage::Waits(Want::Tool), 0));
    bag(&mut server).parts.insert("trowel".into(), 1);
    let (p, ..) = finish(&mut server, &a, 1, 90);
    assert_eq!((p.state, server.constructs.len()), (Stage::Finished, 1));
    assert_eq!(bag(&mut server).has(RED), 48 - 17);
}

#[test]
fn it_waits_for_whoever_is_too_far_off_for_their_trowel() {
    let (mut server, a, thing) = ready();
    let far = |by: f64| a.send(ClientMsg::Position(near() - DVec3::X * by)).unwrap();
    far(600.0);
    say(&a, 1, &thing);
    let p = go(&mut server, &a, 40).unwrap();
    assert_eq!(p.state, Stage::Waits(Want::Nearer));
    assert!(!all_or_nothing(&mut server));
    far(0.0);
    let (p, ..) = finish(&mut server, &a, 1, 60);
    assert_eq!(p.state, Stage::Finished);
    // Nor is it taken back from far off.
    far(600.0);
    undo(&a, 1);
    let p = go(&mut server, &a, 40).unwrap();
    assert_eq!(p.state, Stage::Waits(Want::Nearer), "{p:?}");
    assert!(all_or_nothing(&mut server));
}

#[test]
fn all_it_takes_has_to_be_there_as_it_is_begun_and_as_it_is_set_down() {
    let (mut server, a, thing) = ready();
    bag(&mut server).stuff.insert(RED.0, 47);
    say(&a, 1, &thing);
    let p = go(&mut server, &a, 40).unwrap();
    let want = Want::Stuff {
        colour: RED.0,
        more: 1,
    };
    assert_eq!((p.state, p.done), (Stage::Waits(want), 0));
    assert_eq!(server.constructs.len(), 0);
    bag(&mut server).stuff.insert(RED.0, 48);
    // (It looks a few times a second.)
    let going = |s: &mut Server| go(s, &a, 1).is_some_and(|p| p.state == Stage::Going);
    assert!((0..12).any(|_| going(&mut server)));
    // Used for something else just before it's there.
    bag(&mut server).parts.clear();
    let p = go(&mut server, &a, 60).unwrap();
    assert!(matches!(p.state, Stage::Waits(Want::Stuff { .. })), "{p:?}");
    let mut less = all_it_takes();
    less.parts.clear();
    assert_eq!(*bag(&mut server), less, "nothing's been taken of the rest");
    assert_eq!(server.constructs.len(), 0);
    *bag(&mut server) = all_it_takes();
    finish(&mut server, &a, 1, 30);
    assert!(all_or_nothing(&mut server));
}

#[test]
fn what_comes_in_its_way_meanwhile_is_waited_for_and_then_it_is_given_up() {
    let (mut server, a, thing) = ready();
    say(&a, 1, &thing);
    assert_eq!(go(&mut server, &a, 8).unwrap().state, Stage::Going);
    // Higher than it goes up to be clear.
    let post: Vec<Brick> = (0..16)
        .map(|k| brick(&server, "brick_2x4", RED, [60, 4 + 12 * k, 40]))
        .collect();
    for b in &post {
        let r = server.world.place(&server.reg, *b).unwrap();
        server.touched(r.section);
    }
    let p = go(&mut server, &a, 40).unwrap();
    assert_eq!(p.state, Stage::Waits(Want::Way));
    let (p, ..) = finish(&mut server, &a, 1, 300);
    assert_eq!(p.state, Stage::Stopped);
    assert!(!all_or_nothing(&mut server));
    // And nobody's set in one.
    server.take_out_all(&post);
    a.send(ClientMsg::Position(DVec3::new(
        70.0,
        FLOOR as f64 + 30.0,
        60.0,
    )))
    .unwrap();
    say(&a, 2, &thing);
    let p = go(&mut server, &a, 40).unwrap();
    assert_eq!(p.state, Stage::Waits(Want::Way));
}

#[test]
fn undoing_gives_back_just_what_it_took_however_often() {
    let (mut server, a, thing) = ready();
    say(&a, 1, &thing);
    finish(&mut server, &a, 1, 60);
    for _ in 0..3 {
        assert!(all_or_nothing(&mut server));
        undo(&a, 1);
        for _ in 0..40 {
            server.tick();
            all_or_nothing(&mut server);
        }
        assert!(!all_or_nothing(&mut server));
        // (Twice is no more than once.)
        undo(&a, 1);
        redo(&a, 1);
        go(&mut server, &a, 40);
    }
    // Left halfway it stays, and can still be undone.
    undo(&a, 1);
    go(&mut server, &a, 8);
    stop(&a, 1);
    go(&mut server, &a, 30);
    assert!(all_or_nothing(&mut server));
    undo(&a, 1);
    go(&mut server, &a, 40);
    assert!(!all_or_nothing(&mut server));
    // Where there's no room in the bag, it waits.
    redo(&a, 1);
    go(&mut server, &a, 40);
    bag(&mut server).stuff.insert(METAL.0, ROOM);
    undo(&a, 1);
    let p = go(&mut server, &a, 40).unwrap();
    assert_eq!(p.state, Stage::Waits(Want::Room));
    assert_eq!(server.constructs.len(), 1);
    bag(&mut server).stuff.clear();
    go(&mut server, &a, 40);
    assert!(!all_or_nothing(&mut server));
}

#[test]
fn what_is_no_longer_as_it_was_set_down_is_not_undone() {
    type Change = fn(&mut Server);
    let changes: [(&str, Change); 5] = [
        ("a piece lost", |s| s.constructs[0].bricks.truncate(3)),
        ("another in its place", |s| {
            let brick = s.reg.by_name("brick_1x1").unwrap();
            s.constructs[0].bricks[2].kind.shape = brick;
        }),
        ("charged", |s| {
            s.constructs[0].fills.values_mut().for_each(|f| *f = 0.5);
        }),
        ("in pieces", |s| s.constructs[0].id += 100),
        ("gone", |s| s.do_away_with(0)),
    ];
    for (what, change) in changes {
        let (mut server, a, thing) = ready();
        say(&a, 1, &thing);
        finish(&mut server, &a, 1, 60);
        change(&mut server);
        let there = server.constructs.len();
        undo(&a, 1);
        let (p, ..) = finish(&mut server, &a, 1, 60);
        assert_eq!((p.done, p.left_out), (0, 4), "{what}");
        assert_eq!(server.constructs.len(), there, "{what}");
        assert!(bag(&mut server).is_empty(), "{what}");
        // Nor is there anything to do again.
        redo(&a, 1);
        go(&mut server, &a, 40);
        assert_eq!(server.constructs.len(), there, "{what}");
    }
    // A switch that's been thrown is the same switch.
    let (mut server, a, thing) = ready();
    say(&a, 1, &thing);
    finish(&mut server, &a, 1, 60);
    let on = server.reg.by_name("switch_on").unwrap();
    let off = server.reg.by_name("switch_off").unwrap();
    let c = &mut server.constructs[0];
    let switch = c.bricks.iter_mut().find(|b| b.kind.shape == off).unwrap();
    switch.kind.shape = on;
    undo(&a, 1);
    finish(&mut server, &a, 1, 60);
    assert!(!all_or_nothing(&mut server));
    // So is a door that's been opened, though it's elsewhere then.
    let (mut server, a, _) = ready();
    bag(&mut server).stuff.insert(RED.0, 1000);
    let door = [
        wire(&server, "brick_2x4", RED, [60, 4, 40]),
        wire(&server, "door_1x4x6", RED, [60, 16, 40]),
    ];
    // (Turned so that it opens towards where places are counted from.)
    let turned = (0..4).find_map(|k| {
        let mut b = door[1].brick(&server.reg)?;
        b.orient = Orientation::yaw(k);
        let open = superbrick_common::power::flipped(&server.reg, &b)?;
        (open.pos != b.pos).then(|| WireBrick::new(&b))
    });
    let door = [door[0], turned.unwrap()];
    say(&a, 1, &door);
    finish(&mut server, &a, 1, 60);
    let c = &mut server.constructs[0];
    let is_door = |b: &&mut Brick| server.reg.get(b.kind.shape).unwrap().is_door();
    let door = c.bricks.iter_mut().find(is_door).unwrap();
    let was = door.pos;
    *door = superbrick_common::power::flipped(&server.reg, door).unwrap();
    assert_ne!(door.pos, was);
    undo(&a, 1);
    finish(&mut server, &a, 1, 60);
    assert!(server.constructs.is_empty());
    assert_eq!(bag(&mut server).stuff[&RED.0], 1000);
}

#[test]
fn a_loose_plan_reaches_the_goal_for_plans_and_counts_once() {
    let (mut server, a) = world(Mode::Survival);
    a.send(ClientMsg::Position(near())).unwrap();
    server.tick();
    let row: Vec<_> = (0..10)
        .map(|k| wire(&server, "brick_2x4", RED, [60, 4 + 12 * k, 40]))
        .collect();
    bag(&mut server).stuff.insert(RED.0, 240);
    say(&a, 1, &row);
    go(&mut server, &a, 10);
    assert!(!goal(&mut server, "plan").1);
    finish(&mut server, &a, 1, 90);
    assert!(goal(&mut server, "plan").1);
    assert_eq!(goal(&mut server, "bricks_1").0, 10);
    undo(&a, 1);
    finish(&mut server, &a, 1, 90);
    redo(&a, 1);
    finish(&mut server, &a, 1, 90);
    assert_eq!(server.constructs.len(), 1);
    assert_eq!(goal(&mut server, "bricks_1").0, 10);
}

#[test]
fn what_is_not_one_thing_is_not_set_down_loose() {
    let (mut server, a, thing) = ready();
    let mut apart = thing.clone();
    apart[3].pos[0] += 100;
    let mut nothing = thing.clone();
    nothing[1].shape = u16::MAX;
    let mut twice = thing.clone();
    twice.push(thing[0]);
    for (k, bad) in [apart, nothing, twice].iter().enumerate() {
        let job = k as u32 + 1;
        say(&a, job, bad);
        let (p, ..) = finish(&mut server, &a, job, 40);
        assert_eq!(p.state, Stage::Stopped, "{k}");
        assert!(!all_or_nothing(&mut server));
    }
}

#[test]
fn in_creative_it_takes_no_time_and_nothing() {
    let (mut server, a) = world(Mode::Creative);
    let thing = thing(&server);
    say(&a, 1, &thing);
    let (p, ticks, _) = finish(&mut server, &a, 1, 10);
    assert_eq!((p.state, server.constructs.len()), (Stage::Finished, 1));
    assert!(ticks <= 2);
    // (Whoever sets one down after the other has to wait a moment.)
    say(&a, 2, &thing);
    server.tick();
    assert_eq!(server.constructs.len(), 1);
    undo(&a, 1);
    go(&mut server, &a, 30);
    assert_eq!(server.constructs.len(), 1, "that's the second");
    undo(&a, 2);
    go(&mut server, &a, 30);
    assert_eq!(server.constructs.len(), 0);
}
