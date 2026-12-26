//! Building much at once.

use brickstead_common::colour::{BLUE, METAL, PLANKS, RED, ROCK, TURF, WHITE};
use brickstead_common::goals;
use brickstead_common::plan::{MAX_BRICKS, MAX_SIZE};
use brickstead_common::protocol::works::{PART, Progress, Stage, Task, Want, Work};
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::shape::Colour;
use brickstead_common::survival::bag::{Bag, ROOM};

use super::*;

/// How high the floor of these tests is.
pub(super) const FLOOR: i64 = 3000;

/// A world with a floor of 8 × 4 big plates high up, that holds as the land
/// does, and somebody by it.
pub(super) fn world(mode: Mode) -> (Server, ClientEnd) {
    let mut server = Server::new(1, None);
    server.set_rules(Rules::new(mode));
    for x in 0..8 {
        for z in 0..4 {
            floor(&mut server, x * 80, z * 80);
        }
    }
    let at = DVec3::new(-20.0, FLOOR as f64 + 54.0, 20.0);
    let a = join(&mut server, at);
    settle_in(&mut server, &a);
    (server, a)
}

fn floor(server: &mut Server, x: i64, z: i64) {
    let b = Brick {
        flags: BrickFlags::NATURAL,
        ..brick(server, "plate_8x8", TURF, [x, 0, z])
    };
    let reach = server.reach(&b);
    server.load_around(reach);
    let r = server.world.place(&server.reg, b).unwrap();
    server.touched(r.section);
}

pub(super) fn brick(server: &Server, name: &str, colour: Colour, p: [i64; 3]) -> Brick {
    let at = I64Vec3::new(p[0], FLOOR + p[1], p[2]);
    piece(&server.reg, name, colour, Orientation::IDENTITY, at)
}

pub(super) fn wire(server: &Server, name: &str, colour: Colour, p: [i64; 3]) -> WireBrick {
    WireBrick::new(&brick(server, name, colour, p))
}

/// A wall of 2 × 4s on the floor, `long` and `high`, from the top down (the
/// way nobody could build it).
fn wall(server: &Server, long: i64, high: i64) -> Vec<WireBrick> {
    (0..high * long)
        .rev()
        .map(|k| {
            let (x, y) = (k % long, k / long);
            let at = [x * 20 + y % 2 * 10, 4 + 12 * y, 40];
            wire(server, "brick_2x4", RED, at)
        })
        .collect()
}

fn say(a: &ClientEnd, job: u32, task: Task, bricks: &[WireBrick]) {
    let n = bricks.len() as u32;
    let work = |w| a.send(ClientMsg::Work(w)).unwrap();
    work(Work::Begin {
        job,
        task,
        bricks: n,
    });
    for part in bricks.chunks(PART) {
        work(Work::More {
            job,
            bricks: part.to_vec(),
        });
    }
}

pub(super) fn progress(msgs: &[ServerMsg]) -> Vec<Progress> {
    let one = |m: &ServerMsg| match m {
        ServerMsg::Progress(p) => Some(p.clone()),
        _ => None,
    };
    msgs.iter().filter_map(one).collect()
}

/// Tick till job `job` is over (at most `ticks`): how it ended, how long that
/// took, and all that was said.
pub(super) fn finish(
    server: &mut Server,
    a: &ClientEnd,
    job: u32,
    ticks: u32,
) -> (Progress, u32, Vec<ServerMsg>) {
    let mut msgs = Vec::new();
    for k in 1..=ticks {
        server.tick();
        msgs.extend(drain(a));
        let over =
            |p: &Progress| p.job == job && matches!(p.state, Stage::Finished | Stage::Stopped);
        if let Some(p) = progress(&msgs).into_iter().find(over) {
            return (p, k, msgs);
        }
    }
    panic!("not over: {:?}", progress(&msgs).last());
}

pub(super) fn undo(a: &ClientEnd, job: u32) {
    a.send(ClientMsg::Work(Work::Undo { job })).unwrap();
}

pub(super) fn redo(a: &ClientEnd, job: u32) {
    a.send(ClientMsg::Work(Work::Redo { job })).unwrap();
}

fn is_there(server: &mut Server, w: &WireBrick) -> bool {
    let there = server.brick_there(w);
    there.is_some_and(|b| b.kind.colour.0 == w.colour)
}

fn count(server: &mut Server, all: &[WireBrick]) -> usize {
    all.iter().filter(|w| is_there(server, w)).count()
}

pub(super) fn bag(server: &mut Server) -> &mut Bag {
    &mut server.life(0).unwrap().bag
}

#[test]
fn a_wall_said_from_the_top_down_is_built_from_what_holds() {
    let (mut server, a) = world(Mode::Creative);
    let wall = wall(&server, 20, 10);
    say(&a, 1, Task::Lay, &wall);
    let (p, _, msgs) = finish(&mut server, &a, 1, 60);
    assert_eq!((p.done, p.left_out, p.of), (200, 0, 200));
    assert_eq!(count(&mut server, &wall), 200);
    assert_follow_on(&msgs);
    // Each was held by something as it came, and none came loose after.
    let mut there = World::new();
    for x in 0..8 {
        let b = brick(&server, "plate_8x8", TURF, [x * 80, 0, 0]);
        there.place(&server.reg, b).unwrap();
    }
    for (_, _, op) in edits(&msgs) {
        let EditOp::Place(w) = op else {
            panic!("{op:?}")
        };
        let b = w.brick(&server.reg).unwrap();
        assert!(connect::placeable(&server.reg, &there, &b));
        there.place(&server.reg, b).unwrap();
    }
    for _ in 0..30 {
        server.tick();
    }
    assert!(server.constructs.is_empty());
}

/// An arch: its middle hangs from the sides, which aren't there yet when the
/// first of it is tried.
#[test]
fn what_hangs_from_above_waits_for_it() {
    let (mut server, a) = world(Mode::Creative);
    let mut all = Vec::new();
    for y in 0..3 {
        all.push(wire(&server, "brick_2x2", RED, [0, 4 + 12 * y, 0]));
    }
    all.push(wire(&server, "plate_2x8", RED, [0, 40, 0]));
    // Hanging under the plate's far end, and one more under that.
    let far = [0, 28, 60];
    all.push(wire(&server, "brick_2x2", BLUE, far));
    all.push(wire(&server, "brick_2x2", BLUE, [0, 16, 60]));
    // And one that nothing ever holds.
    all.push(wire(&server, "brick_2x2", WHITE, [200, 60, 60]));
    say(&a, 7, Task::Lay, &all);
    let (p, _, _) = finish(&mut server, &a, 7, 10);
    let turned = server.reg.by_name("plate_2x8").map(|s| {
        let s = server.reg.get(s).unwrap();
        s.bounds.size().z
    });
    assert_eq!(turned, Some(80), "the plate reaches there");
    assert_eq!((p.done, p.left_out), (6, 1));
    assert!(!is_there(&mut server, &all[6]));
}

#[test]
fn what_has_no_room_is_left_out_and_what_is_there_already_is_done() {
    let (mut server, a) = world(Mode::Creative);
    let wall = wall(&server, 4, 3);
    say(&a, 1, Task::Lay, &wall[6..]);
    finish(&mut server, &a, 1, 10);
    let other = wire(&server, "brick_2x2", BLUE, [100, 4, 40]);
    let into = wire(&server, "brick_1x1", BLUE, [0, 4, 40]);
    let mut all = wall.clone();
    all.extend([other, into]);
    say(&a, 2, Task::Lay, &all);
    let (p, _, _) = finish(&mut server, &a, 2, 10);
    assert_eq!((p.done, p.left_out), (13, 1));
    // Only what the second put there goes with it.
    undo(&a, 2);
    finish(&mut server, &a, 2, 10);
    assert_eq!(count(&mut server, &wall), 6);
    assert!(!is_there(&mut server, &other));
}

#[test]
fn a_whole_wall_is_undone_and_done_again() {
    let (mut server, a) = world(Mode::Creative);
    let wall = wall(&server, 10, 6);
    say(&a, 3, Task::Lay, &wall);
    finish(&mut server, &a, 3, 30);
    // Painted since by somebody, one's theirs; and one's gone.
    let b = join(&mut server, DVec3::new(0.0, FLOOR as f64 + 100.0, 0.0));
    let blue = WireBrick {
        colour: BLUE.0,
        ..wall[0]
    };
    say(&b, 1, Task::Paint, &[blue]);
    finish(&mut server, &b, 1, 10);
    b.send(ClientMsg::Edit(1, EditOp::Remove(wall[1]))).unwrap();
    undo(&a, 3);
    let (p, _, _) = finish(&mut server, &a, 3, 30);
    assert_eq!((p.done, p.left_out), (58, 2));
    assert_eq!(count(&mut server, &wall), 0);
    // (Nothing holds it any more.)
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(server.constructs.len(), 1);
    assert_eq!(server.constructs[0].bricks[0].kind.colour, BLUE);
    // (Where that lies now there's no room.)
    redo(&a, 3);
    let (p, _, _) = finish(&mut server, &a, 3, 600);
    assert_eq!((p.done, p.left_out), (57, 1));
    undo(&a, 3);
    finish(&mut server, &a, 3, 30);
    assert_eq!(count(&mut server, &wall), 0);
    // There's nothing left of it to undo.
    undo(&a, 3);
    let (p, _, _) = finish(&mut server, &a, 3, 2);
    assert_eq!((p.state, p.of), (Stage::Stopped, 0));
}

/// The first piece of a row is there as soon as it's clicked, but undone it
/// goes with the rest: if it's theirs, and only just built.
#[test]
fn what_a_row_began_with_goes_with_it() {
    for mode in [Mode::Creative, Mode::Survival] {
        let (mut server, a) = world(mode);
        bag(&mut server).stuff.insert(RED.0, 100);
        let row: Vec<_> = (0..12)
            .map(|k| wire(&server, "brick_1x1", RED, [10 * k, 4, 20]))
            .collect();
        let old = wire(&server, "brick_1x1", RED, [0, 4, 60]);
        let old_one = old.brick(&server.reg).unwrap();
        let r = server.world.place(&server.reg, old_one).unwrap();
        server.touched(r.section);
        a.send(ClientMsg::Edit(1, EditOp::Place(row[0]))).unwrap();
        for (job, first) in [(1, row[0]), (2, old)] {
            let work = |w| a.send(ClientMsg::Work(w)).unwrap();
            let rest = if job == 1 { &row[1..] } else { &row[1..2] };
            work(Work::Begin {
                job,
                task: Task::Lay,
                bricks: rest.len() as u32,
            });
            work(Work::With { job, brick: first });
            work(Work::More {
                job,
                bricks: rest.to_vec(),
            });
            let (p, ..) = finish(&mut server, &a, job, 200);
            assert_eq!((p.done, p.left_out), (rest.len() as u32, 0));
        }
        assert_eq!(count(&mut server, &row), 12);
        undo(&a, 2);
        // (The second had nothing left to do.)
        server.tick();
        drain(&a);
        assert_eq!(is_there(&mut server, &old), mode == Mode::Survival);
        undo(&a, 1);
        finish(&mut server, &a, 1, 200);
        assert_eq!(count(&mut server, &row), 0, "{mode:?}");
        redo(&a, 1);
        finish(&mut server, &a, 1, 200);
        assert_eq!(count(&mut server, &row), 12, "{mode:?}");
    }
}

#[test]
fn clearing_takes_out_the_land_in_the_way_and_undoing_puts_it_back() {
    let (mut server, a) = world(Mode::Creative);
    let ground = brick(&server, "plate_8x8", TURF, [0, 0, 0]);
    // Sunk into the floor, held by the plate beside it through one that's
    // across the join.
    let sunk = wire(&server, "plate_8x8", WHITE, [0, 0, 0]);
    let across = wire(&server, "brick_2x4", RED, [70, 4, 0]);
    let on_it = wire(&server, "brick_2x2", BLUE, [0, 4, 0]);
    say(&a, 1, Task::Lay, &[sunk]);
    let (p, _, _) = finish(&mut server, &a, 1, 5);
    assert_eq!((p.done, p.left_out), (0, 1));
    say(&a, 2, Task::Clear, &[sunk, across, on_it]);
    let (p, _, msgs) = finish(&mut server, &a, 2, 5);
    assert_eq!((p.done, p.left_out), (3, 0), "{:?}", edits(&msgs));
    assert!(is_there(&mut server, &sunk));
    undo(&a, 2);
    let (p, _, _) = finish(&mut server, &a, 2, 5);
    assert_eq!((p.done, p.left_out), (4, 0));
    let back = server.brick_there(&WireBrick::new(&ground)).unwrap();
    assert_eq!(
        back,
        Brick {
            flags: BrickFlags::NATURAL,
            ..ground
        }
    );
    // In survival nothing's cleared.
    server.set_rules(Rules::new(Mode::Survival));
    bag(&mut server).stuff.insert(WHITE.0, 1000);
    say(&a, 3, Task::Clear, &[sunk]);
    let (p, _, _) = finish(&mut server, &a, 3, 5);
    assert_eq!((p.done, p.left_out), (0, 1));
    assert!(server.brick_there(&WireBrick::new(&ground)).is_some());
}

#[test]
fn paint_changes_only_the_colour_and_holds_what_it_held() {
    let (mut server, a) = world(Mode::Creative);
    let wall = wall(&server, 6, 5);
    say(&a, 1, Task::Lay, &wall);
    finish(&mut server, &a, 1, 10);
    let blue: Vec<_> = (wall.iter())
        .map(|w| WireBrick {
            colour: BLUE.0,
            ..*w
        })
        .collect();
    let nowhere = wire(&server, "brick_2x4", BLUE, [300, 4, 0]);
    say(&a, 2, Task::Paint, &[&blue[..], &[nowhere]].concat());
    let (p, _, msgs) = finish(&mut server, &a, 2, 10);
    assert_eq!((p.done, p.left_out), (30, 1));
    assert_follow_on(&msgs);
    assert_eq!(count(&mut server, &blue), 30);
    undo(&a, 2);
    finish(&mut server, &a, 2, 10);
    assert_eq!(count(&mut server, &wall), 30);
    redo(&a, 2);
    finish(&mut server, &a, 2, 10);
    assert_eq!(count(&mut server, &blue), 30);
    for _ in 0..30 {
        server.tick();
    }
    assert!(server.constructs.is_empty());
    // The land stays land, whatever its colour.
    let ground = wire(&server, "plate_8x8", WHITE, [80, 0, 0]);
    say(&a, 3, Task::Paint, &[ground]);
    finish(&mut server, &a, 3, 10);
    let there = server.brick_there(&ground).unwrap();
    assert!(there.kind.colour == WHITE && there.flags.contains(BrickFlags::NATURAL));
}

#[test]
fn a_piece_is_swapped_for_another_of_its_size() {
    let (mut server, a) = world(Mode::Creative);
    let up = |y: i64| wire(&server, "brick_2x2", RED, [0, 4 + 12 * y, 40]);
    let wall: Vec<_> = (0..3).map(up).collect();
    say(&a, 1, Task::Lay, &wall);
    finish(&mut server, &a, 1, 10);
    // The lowest for one that's half as long: that's not the same box.
    let half = wire(&server, "brick_1x2", BLUE, [0, 4, 40]);
    say(&a, 2, Task::Swap, &[half]);
    let (p, _, _) = finish(&mut server, &a, 2, 10);
    assert_eq!((p.done, p.left_out), (0, 1));
    let round = wire(&server, "round_brick_2x2", BLUE, [0, 16, 40]);
    say(&a, 3, Task::Swap, &[round]);
    let (p, _, _) = finish(&mut server, &a, 3, 10);
    assert_eq!((p.done, p.left_out), (1, 0));
    assert!(server.brick_there(&round).is_some());
    for _ in 0..10 {
        server.tick();
    }
    assert!(server.constructs.is_empty(), "it holds what's on it");
    undo(&a, 3);
    let (p, _, _) = finish(&mut server, &a, 3, 10);
    assert_eq!((p.done, p.left_out), (1, 0));
    assert_eq!(count(&mut server, &wall), 3);
}

#[test]
fn what_a_job_leaves_without_hold_falls_once_it_is_through() {
    let (mut server, a) = world(Mode::Creative);
    let wall = wall(&server, 4, 6);
    say(&a, 1, Task::Lay, &wall);
    finish(&mut server, &a, 1, 10);
    // The lower half goes.
    say(&a, 2, Task::Take, &wall[12..]);
    let (p, _, _) = finish(&mut server, &a, 2, 10);
    assert_eq!((p.done, p.left_out), (12, 0));
    for _ in 0..10 {
        server.tick();
    }
    let loose: usize = server.constructs.iter().map(|c| c.bricks.len()).sum();
    assert_eq!(loose, 12);
}

#[test]
fn cables_come_down_with_their_pieces_and_go_back_up() {
    let (mut server, a) = world(Mode::Creative);
    let post = |server: &Server, x: i64| {
        let base = wire(server, "brick_1x1", RED, [x, 4, 0]);
        let plug = brick(server, "wire_connector", METAL, [x, 16, 0]);
        (base, plug)
    };
    let ((b1, p1), (b2, p2)) = (post(&server, 0), post(&server, 100));
    let exit = |p: &Brick| cable::all_exits(&server.reg, p)[0];
    let ((a1, d1), (a2, d2)) = (exit(&p1), exit(&p2));
    let cable = Cable::new((a1, d1), (a2, d2), cable::CableKind::Wire, RED);
    let all = [b1, WireBrick::new(&p1), b2, WireBrick::new(&p2)];
    let strung = |s: &Server| s.world.cables_near(cable.section(), 1).len();
    let work = |w| a.send(ClientMsg::Work(w)).unwrap();
    work(Work::Begin {
        job: 1,
        task: Task::Lay,
        bricks: 4,
    });
    work(Work::Cables {
        job: 1,
        cables: vec![cable],
    });
    work(Work::More {
        job: 1,
        bricks: all.to_vec(),
    });
    let (p, _, _) = finish(&mut server, &a, 1, 10);
    assert_eq!((p.done, p.left_out, strung(&server)), (5, 0, 1));
    say(&a, 2, Task::Take, &all[..2]);
    finish(&mut server, &a, 2, 10);
    assert_eq!(strung(&server), 0);
    undo(&a, 2);
    finish(&mut server, &a, 2, 10);
    assert_eq!(strung(&server), 1);
    undo(&a, 1);
    finish(&mut server, &a, 1, 10);
    assert_eq!((strung(&server), count(&mut server, &all)), (0, 0));
}

#[test]
fn nobody_is_built_in() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(RED.0, 1000);
    let feet = [40, 4, 40];
    let row: Vec<_> = (0..3)
        .map(|k| wire(&server, "brick_2x2", RED, [20 * k, 4, 40]))
        .collect();
    let stand = DVec3::new(50.0, FLOOR as f64 + 54.0, 50.0);
    a.send(ClientMsg::Position(stand)).unwrap();
    say(&a, 1, Task::Lay, &row);
    let mut said = Vec::new();
    for _ in 0..60 {
        server.tick();
        said.extend(progress(&drain(&a)));
    }
    assert_eq!(count(&mut server, &row), 2);
    assert_eq!(said.last().unwrap().state, Stage::Waits(Want::Way));
    // Once they step aside it's laid.
    a.send(ClientMsg::Position(stand + DVec3::Z * 60.0))
        .unwrap();
    let (p, _, _) = finish(&mut server, &a, 1, 30);
    assert_eq!(p.done, 3);
    // Something loose there isn't waited for forever.
    let lying = brick(&server, "brick_2x2", BLUE, [feet[0] + 60, 6, feet[2]]);
    server.add_construct(vec![lying], Vec::new(), HashMap::new(), None);
    let there = wire(&server, "brick_2x2", RED, [feet[0] + 60, 4, feet[2]]);
    say(&a, 2, Task::Lay, &[there]);
    let (p, ticks, _) = finish(&mut server, &a, 2, 600);
    assert_eq!((p.done, p.left_out), (0, 1));
    assert!(ticks > 200, "{ticks}");
}

#[test]
fn bare_hands_do_a_short_row_and_a_trowel_a_wall() {
    let (mut server, a) = world(Mode::Survival);
    all_goals_done(&mut server);
    bag(&mut server).stuff.insert(RED.0, 24 * 40);
    let row = wall(&server, 10, 1);
    say(&a, 1, Task::Lay, &row);
    let (p, ticks, _) = finish(&mut server, &a, 1, 120);
    assert_eq!(p.done, 10);
    assert!((40..60).contains(&ticks), "six a second: {ticks}");
    assert_eq!(bag(&mut server).has(RED), 24 * 30);

    let all = wall(&server, 10, 3);
    say(&a, 2, Task::Lay, &all);
    for _ in 0..20 {
        server.tick();
    }
    let last = progress(&drain(&a)).pop().unwrap();
    assert_eq!((last.state, last.done), (Stage::Waits(Want::Tool), 0));
    bag(&mut server).parts.insert("trowel".into(), 1);
    let (p, ticks, _) = finish(&mut server, &a, 2, 120);
    assert_eq!(p.done, 30);
    assert!((50..75).contains(&ticks), "ten a second: {ticks}");
    assert_eq!(bag(&mut server).has(RED), 24 * 10);
}

#[test]
fn a_job_waits_for_material_and_goes_on_with_it() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(RED.0, 24 * 4 + 5);
    let row = wall(&server, 10, 1);
    say(&a, 1, Task::Lay, &row);
    let mut msgs = Vec::new();
    for _ in 0..90 {
        server.tick();
        msgs.extend(drain(&a));
    }
    let last = progress(&msgs).pop().unwrap();
    assert_eq!(last.done, 4);
    let wants = Want::Stuff {
        colour: RED.0,
        more: 24 * 6 - 5,
    };
    assert_eq!(last.state, Stage::Waits(wants));
    bag(&mut server).stuff.insert(RED.0, 24 * 6);
    let (p, _, _) = finish(&mut server, &a, 1, 90);
    assert_eq!((p.done, bag(&mut server).has(RED)), (10, 0));
    // What can only be found is asked for by its name.
    let coin = wire(&server, "coin", RED, [100, 4, 0]);
    say(&a, 2, Task::Lay, &[coin]);
    for _ in 0..5 {
        server.tick();
    }
    let last = progress(&drain(&a)).pop().unwrap();
    assert_eq!(last.state, Stage::Waits(Want::Piece(coin.shape)));
}

#[test]
fn whoever_goes_off_is_waited_for() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(RED.0, 24 * 40);
    let row = wall(&server, 12, 1);
    say(&a, 1, Task::Lay, &row);
    for _ in 0..12 {
        server.tick();
    }
    let was = server.clients[0].pos.unwrap();
    a.send(ClientMsg::Position(was - DVec3::X * 1200.0))
        .unwrap();
    for _ in 0..30 {
        server.tick();
    }
    let last = progress(&drain(&a)).pop().unwrap();
    assert_eq!(last.state, Stage::Waits(Want::Nearer));
    let done = count(&mut server, &row);
    assert!((1..6).contains(&done), "{done}");
    a.send(ClientMsg::Position(was)).unwrap();
    let (p, _, _) = finish(&mut server, &a, 1, 90);
    assert_eq!(p.done, 12);
}

#[test]
fn taking_down_gives_what_mining_gives_and_takes_as_long() {
    let (mut server, a) = world(Mode::Survival);
    let row = wall(&server, 4, 1);
    for w in &row {
        let b = w.brick(&server.reg).unwrap();
        let r = server.world.place(&server.reg, b).unwrap();
        server.touched(r.section);
    }
    say(&a, 1, Task::Take, &row);
    let (p, ticks, _) = finish(&mut server, &a, 1, 200);
    assert_eq!((p.done, bag(&mut server).has(RED)), (4, 4 * 24));
    // (0.8 s each.)
    assert!((90..110).contains(&ticks), "{ticks}");
    // Undone, it goes back into the wall.
    undo(&a, 1);
    finish(&mut server, &a, 1, 60);
    assert_eq!(count(&mut server, &row), 4);
    assert_eq!(*bag(&mut server), Bag::default());
    // With a full bag it waits, and nothing's lost.
    bag(&mut server).stuff.insert(ROCK.0, ROOM);
    redo(&a, 1);
    for _ in 0..60 {
        server.tick();
    }
    let last = progress(&drain(&a)).pop().unwrap();
    assert_eq!((last.state, last.done), (Stage::Waits(Want::Room), 0));
}

/// All there is of a colour in the bag and in the world stays the same,
/// whatever's done and undone, stopped halfway, or by leaving.
#[test]
fn nothing_is_gained_or_lost_by_undoing_stopping_or_leaving() {
    let (mut server, a) = world(Mode::Survival);
    // (What goals give would be in the way.)
    all_goals_done(&mut server);
    let all = 24 * 40;
    bag(&mut server).stuff.insert(RED.0, all);
    bag(&mut server).stuff.insert(BLUE.0, all);
    bag(&mut server).parts.insert("trowel".into(), 1);
    let wall = wall(&server, 10, 4);
    let blue: Vec<_> = (wall.iter())
        .map(|w| WireBrick {
            colour: BLUE.0,
            ..*w
        })
        .collect();
    let check = |server: &mut Server| {
        for (w, c) in [(&wall, RED), (&blue, BLUE)] {
            let built = count(server, w) as u32 * 24;
            assert_eq!(built + bag(server).has(c), all, "{c:?}");
        }
    };
    let go = |server: &mut Server, ticks: u32| {
        for _ in 0..ticks {
            server.tick();
            check(server);
        }
    };
    say(&a, 1, Task::Lay, &wall);
    go(&mut server, 40);
    // Undone in the middle of it, and stopped in the middle of that.
    undo(&a, 1);
    go(&mut server, 10);
    a.send(ClientMsg::Work(Work::Stop { job: 1 })).unwrap();
    go(&mut server, 5);
    let left = count(&mut server, &wall);
    assert!((1..14).contains(&left), "{left}");
    // What was undone is done again; and then all's undone.
    redo(&a, 1);
    go(&mut server, 60);
    assert!(count(&mut server, &wall) >= left);
    undo(&a, 1);
    undo(&a, 1);
    redo(&a, 1);
    undo(&a, 1);
    go(&mut server, 200);
    assert_eq!(count(&mut server, &wall), 0);
    say(&a, 2, Task::Lay, &wall);
    go(&mut server, 150);
    say(&a, 3, Task::Paint, &blue);
    go(&mut server, 40);
    undo(&a, 3);
    go(&mut server, 150);
    assert_eq!(count(&mut server, &wall), 40);
    say(&a, 4, Task::Take, &wall);
    go(&mut server, 90);
    drop(a);
    server.tick();
    assert!(server.clients.is_empty());
    let life = server.lives.all.values().next().unwrap();
    let has = life.bag.has(RED);
    let loose: usize = server.constructs.iter().map(|c| c.bricks.len()).sum();
    let there = count(&mut server, &wall) + loose;
    assert_eq!(there as u32 * 24 + has, all);
}

#[test]
fn what_was_built_for_nothing_is_not_undone_for_material() {
    let (mut server, a) = world(Mode::Creative);
    let wall = wall(&server, 5, 2);
    say(&a, 1, Task::Lay, &wall);
    finish(&mut server, &a, 1, 10);
    server.set_rules(Rules::new(Mode::Survival));
    undo(&a, 1);
    let (p, _, _) = finish(&mut server, &a, 1, 5);
    assert_eq!((p.state, p.of), (Stage::Stopped, 0));
    assert_eq!(*bag(&mut server), Bag::default());
}

#[test]
fn ore_and_rock_are_not_painted_out_of_the_ground() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(PLANKS.0, 100);
    let ground = wire(&server, "plate_8x8", PLANKS, [0, 0, 0]);
    let shape = server.brick_there(&ground).unwrap();
    let reg = ShapeRegistry::builtin();
    let takes =
        brickstead_common::survival::material::seconds(reg.get(shape.kind.shape).unwrap(), &shape);
    say(&a, 1, Task::Paint, &[ground]);
    let (p, ticks, _) = finish(&mut server, &a, 1, 100);
    assert_eq!(p.done, 1);
    assert!(ticks as f32 >= takes.unwrap() * 30.0 - 1.0, "{ticks}");
}

#[test]
fn senseless_jobs_come_to_nothing() {
    let (mut server, a) = world(Mode::Creative);
    let w = wire(&server, "brick_1x1", RED, [0, 4, 0]);
    let work = |w| a.send(ClientMsg::Work(w)).unwrap();
    let begin = |job, bricks| Work::Begin {
        job,
        task: Task::Lay,
        bricks,
    };
    let more = |job, bricks: Vec<WireBrick>| Work::More { job, bricks };
    let stopped = |server: &mut Server, what: &str| {
        server.tick();
        let said = progress(&drain(&a));
        assert!(
            said.iter().any(|p| p.state == Stage::Stopped),
            "{what}: {said:?}"
        );
        assert!(server.clients[0].works_are_none());
    };
    work(begin(1, 0));
    stopped(&mut server, "none at all");
    work(begin(1, MAX_BRICKS as u32 + 1));
    stopped(&mut server, "too many");
    work(begin(1, u32::MAX));
    stopped(&mut server, "far too many");
    work(begin(1, 2));
    work(more(1, vec![w; 3]));
    stopped(&mut server, "more than said");
    work(begin(1, 5000));
    work(more(1, vec![w; PART + 1]));
    stopped(&mut server, "too many at once");
    work(begin(1, 2));
    let far = WireBrick {
        pos: [MAX_SIZE + 100, w.pos[1], 0],
        ..w
    };
    work(more(1, vec![w, far]));
    stopped(&mut server, "too far apart");
    let edge = brickstead_common::lattice::FURTHEST;
    let out = WireBrick {
        pos: [edge, -edge, edge],
        ..w
    };
    work(begin(1, 2));
    work(more(1, vec![out, w]));
    stopped(&mut server, "at both ends of the world");
    // Of nobody's: nothing happens.
    work(more(9, vec![w]));
    work(Work::Stop { job: 9 });
    server.tick();
    assert!(drain(&a).is_empty());
    // What there's no such thing as is left out, the rest done.
    let none = WireBrick {
        shape: u16::MAX,
        ..w
    };
    let odd = WireBrick { orient: 99, ..w };
    let grey = WireBrick {
        colour: u16::MAX,
        ..w
    };
    let past = WireBrick {
        pos: [i64::MIN, i64::MAX, 0],
        ..w
    };
    say(&a, 2, Task::Lay, &[none, odd, grey, past, w, w]);
    let (p, _, _) = finish(&mut server, &a, 2, 5);
    assert_eq!((p.done, p.left_out, p.of), (2, 4, 6));
    // Far off it's waited for them to come.
    let far = WireBrick {
        pos: [900_000, 0, 0],
        ..w
    };
    say(&a, 3, Task::Take, &[far]);
    for _ in 0..12 {
        server.tick();
    }
    let last = progress(&drain(&a)).pop().unwrap();
    assert_eq!(last.state, Stage::Waits(Want::Nearer));
    // No end of jobs, or of what's in them.
    for job in 10..200 {
        say(&a, job, Task::Take, &[far]);
    }
    server.tick();
    let said = progress(&drain(&a));
    let refused = said.iter().filter(|p| p.state == Stage::Stopped).count();
    assert!(refused > 100, "{refused}");
}

/// Those who only look on, and the dead, build nothing.
#[test]
fn the_dead_leave_their_work() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(RED.0, 24 * 10);
    let row = wall(&server, 10, 1);
    say(&a, 1, Task::Lay, &row);
    for _ in 0..12 {
        server.tick();
    }
    let done = count(&mut server, &row);
    a.send(ClientMsg::Hurt(
        brickstead_common::survival::health::Harm::Fall,
        200,
    ))
    .unwrap();
    let (p, _, _) = finish(&mut server, &a, 1, 5);
    assert_eq!(p.state, Stage::Stopped);
    say(&a, 2, Task::Lay, &row);
    for _ in 0..30 {
        server.tick();
    }
    assert!((done..=done + 1).contains(&count(&mut server, &row)));
}

/// Have client 0 through with all goals, so that nothing's given for any.
pub(super) fn all_goals_done(server: &mut Server) {
    server.life(0).unwrap().goals = goals::Progress(
        (goals::GOALS.iter())
            .map(|g| (g.name.to_string(), u32::MAX))
            .collect(),
    );
}

/// How far client 0 is with the goal `name`, and whether that's reached.
pub(super) fn goal(server: &mut Server, name: &str) -> (u32, bool) {
    let goal = &goals::GOALS[goals::by_name(name).unwrap()];
    let goals = &server.life(0).unwrap().goals;
    (goals.got(goal), goals.is_done(goal))
}

#[test]
fn a_plan_built_in_survival_reaches_its_goal() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(RED.0, 24 * 40);
    let row = wall(&server, 10, 1);
    let plan = |job, bricks: &[WireBrick]| {
        let work = |w| a.send(ClientMsg::Work(w)).unwrap();
        work(Work::Begin {
            job,
            task: Task::Lay,
            bricks: bricks.len() as u32,
        });
        work(Work::Plan { job });
        let bricks = bricks.to_vec();
        work(Work::More { job, bricks });
    };
    // A row pulled is no plan, nor is one set down where it stands already,
    // nor one that's left halfway.
    say(&a, 1, Task::Lay, &row[..5]);
    finish(&mut server, &a, 1, 120);
    plan(2, &row[..5]);
    let (p, ..) = finish(&mut server, &a, 2, 120);
    assert_eq!((p.done, p.state), (5, Stage::Finished));
    plan(3, &row);
    for _ in 0..10 {
        server.tick();
    }
    a.send(ClientMsg::Work(Work::Stop { job: 3 })).unwrap();
    finish(&mut server, &a, 3, 5);
    assert!(!goal(&mut server, "plan").1);

    undo(&a, 3);
    finish(&mut server, &a, 3, 120);
    undo(&a, 1);
    finish(&mut server, &a, 1, 120);
    // Nor is a few pieces.
    plan(4, &row[..5]);
    finish(&mut server, &a, 4, 120);
    assert!(!goal(&mut server, "plan").1);
    undo(&a, 4);
    finish(&mut server, &a, 4, 120);
    plan(5, &row);
    finish(&mut server, &a, 5, 120);
    assert!(goal(&mut server, "plan").1);
}

#[test]
fn what_a_job_builds_counts_once_however_often_it_is_undone() {
    let (mut server, a) = world(Mode::Survival);
    bag(&mut server).stuff.insert(RED.0, 24 * 40);
    let row = wall(&server, 10, 1);
    say(&a, 1, Task::Lay, &row);
    finish(&mut server, &a, 1, 120);
    assert_eq!(goal(&mut server, "bricks_1").0, 10);
    undo(&a, 1);
    finish(&mut server, &a, 1, 120);
    redo(&a, 1);
    finish(&mut server, &a, 1, 120);
    undo(&a, 1);
    finish(&mut server, &a, 1, 120);
    // Nor as another job; but what's another kind of piece does.
    say(&a, 2, Task::Lay, &row);
    finish(&mut server, &a, 2, 120);
    assert_eq!(goal(&mut server, "bricks_1").0, 10);
    let more = wire(&server, "brick_2x2", RED, [0, 4, 100]);
    say(&a, 3, Task::Lay, &[more]);
    finish(&mut server, &a, 3, 120);
    assert_eq!(goal(&mut server, "bricks_1").0, 11);
}

/// Its frame stays, but an open door reaches out, so it's kept elsewhere.
#[test]
fn a_door_opened_since_is_the_one_that_was_built() {
    let (mut server, a) = world(Mode::Creative);
    let door = brick(&server, "door_1x4x6", RED, [40, 4, 40]);
    let open = brickstead_common::power::flipped(&server.reg, &door).unwrap();
    let blue = |b: &Brick| WireBrick {
        colour: BLUE.0,
        ..WireBrick::new(b)
    };
    let (door, painted, painted_open) = (WireBrick::new(&door), blue(&door), blue(&open));
    let open = WireBrick::new(&open);
    let use_it = |server: &mut Server, w: &WireBrick| {
        a.send(ClientMsg::Toggle(*w)).unwrap();
        server.tick();
    };
    say(&a, 1, Task::Lay, &[door]);
    finish(&mut server, &a, 1, 10);
    use_it(&mut server, &door);
    assert!(is_there(&mut server, &open));
    // It needn't be built again.
    say(&a, 2, Task::Lay, &[door]);
    let (p, _, _) = finish(&mut server, &a, 2, 10);
    assert_eq!((p.done, p.left_out), (1, 0));
    // Painted, it stays open, and so it does when that's undone, also if it
    // was painted shut.
    say(&a, 3, Task::Paint, &[painted]);
    finish(&mut server, &a, 3, 10);
    assert!(is_there(&mut server, &painted_open));
    undo(&a, 3);
    finish(&mut server, &a, 3, 10);
    assert!(is_there(&mut server, &open));
    use_it(&mut server, &open);
    say(&a, 4, Task::Paint, &[painted]);
    finish(&mut server, &a, 4, 10);
    use_it(&mut server, &painted);
    undo(&a, 4);
    finish(&mut server, &a, 4, 10);
    assert!(is_there(&mut server, &open));
    // Undone and taken down it's gone.
    say(&a, 5, Task::Take, &[door]);
    finish(&mut server, &a, 5, 10);
    assert_eq!(count(&mut server, &[door, open]), 0);
    say(&a, 6, Task::Lay, &[door]);
    finish(&mut server, &a, 6, 10);
    use_it(&mut server, &door);
    undo(&a, 6);
    finish(&mut server, &a, 6, 10);
    assert_eq!(count(&mut server, &[door, open]), 0);
    // And it's back as it was.
    redo(&a, 6);
    finish(&mut server, &a, 6, 10);
    assert!(is_there(&mut server, &open));
}
