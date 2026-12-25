//! Rows, walls and brushes by the button that places, against what the
//! server's asked.

use superbrick_common::protocol::works::{Task, Work};

use super::plans::{jobs, on_floor};
use super::*;
use crate::shaping::Way;

fn right(app: &mut App, down: bool) {
    match down {
        true => app.begin(Act::Place, false),
        false => app.end(On::from(MouseButton::Right)),
    }
}

/// Go on till what's pulled is shown as it is.
fn shown(app: &mut App) {
    let from = Instant::now();
    app.update_pull();
    while app.shaping.is_busy() {
        assert!(from.elapsed().as_secs() < 60);
        app.update_pull();
        std::thread::yield_now();
    }
}

fn placed(said: &[ClientMsg]) -> Vec<WireBrick> {
    (said.iter())
        .filter_map(|m| match m {
            ClientMsg::Edit(_, EditOp::Place(w)) => Some(*w),
            _ => None,
        })
        .collect()
}

#[test]
fn a_click_is_one_piece_whatever_the_way() {
    for way in Way::ALL.into_iter().filter(|w| !w.brushes()) {
        let (mut app, server) = on_floor(Mode::Creative);
        app.shaping.way = way;
        right(&mut app, true);
        // (A hand that shakes a little.)
        app.camera.yaw += 0.01;
        shown(&mut app);
        right(&mut app, false);
        let said = said(&server);
        assert_eq!(placed(&said).len(), 1, "{way:?}");
        assert!(jobs(&said).is_empty(), "{way:?}");
        app.undo(false);
        assert!(app.history.undo().is_none(), "{way:?}");
    }
}

#[test]
fn a_row_is_asked_for_as_it_is_let_go_and_undone_as_one() {
    let (mut app, server) = on_floor(Mode::Creative);
    right(&mut app, true);
    app.camera.yaw = -0.9;
    shown(&mut app);
    let bar = app.pulling_bar().unwrap();
    assert!(bar.title.starts_with("Row: "), "{}", bar.title);
    let before = said(&server);
    let first = placed(&before);
    assert_eq!((first.len(), jobs(&before).len()), (1, 0));
    right(&mut app, false);
    let after = said(&server);
    let all = jobs(&after);
    let [(job, Task::Lay, bricks)] = &all[..] else {
        panic!("{all:?}");
    };
    assert!(bricks.len() > 1);
    assert!(bricks.iter().all(|b| WireBrick::new(b) != first[0]));
    let with = Work::With {
        job: *job,
        brick: first[0],
    };
    assert!(after.contains(&ClientMsg::Work(with)));
    app.undo(false);
    assert!(said(&server).contains(&ClientMsg::Work(Work::Undo { job: *job })));
    assert!(app.history.undo().is_none());
}

#[test]
fn what_is_pulled_can_be_left_and_the_first_piece_stays() {
    for way in 0..3 {
        let (mut app, server) = on_floor(Mode::Creative);
        app.shaping.way = Way::Wall;
        right(&mut app, true);
        app.camera.yaw = -0.6;
        shown(&mut app);
        match way {
            0 => app.begin(Act::Break, false),
            1 => app.set_inventory(true),
            _ => app.set_picker(true),
        }
        app.update_pull();
        right(&mut app, false);
        let said = said(&server);
        assert_eq!((placed(&said).len(), jobs(&said).len()), (1, 0), "{way}");
    }
}

#[test]
fn hands_do_a_short_row_and_a_trowel_a_longer_one() {
    let far = |trowel: &[&str]| {
        let (mut app, server) = on_floor(Mode::Survival);
        let mut bag = stuff(&[RED]);
        for t in trowel {
            bag.parts.insert(t.to_string(), 1);
        }
        server.send(ServerMsg::Bag(bag)).unwrap();
        app.frame();
        // One stud at a time.
        app.builder
            .set_shape(crate::plans::shapes().by_name("brick_1x1").unwrap());
        right(&mut app, true);
        app.camera.yaw = -std::f32::consts::FRAC_PI_2;
        app.camera.pitch = 0.0;
        shown(&mut app);
        let bar = app.pulling_bar().unwrap();
        let short = bar.lines.iter().any(|l| l.0.contains("without a"));
        right(&mut app, false);
        (jobs(&said(&server))[0].2.len(), short)
    };
    let hands = far(&[]);
    assert_eq!(hands, (16, true));
    let (n, _) = far(&["trowel"]);
    assert!(n > 2 * hands.0, "{n}");
}

#[test]
fn a_brush_paints_what_it_went_over() {
    let (mut app, server) = on_floor(Mode::Creative);
    app.shaping.way = Way::Paint;
    app.builder.set_colour(BLACK.0);
    // (The land stays as it is.)
    right(&mut app, true);
    shown(&mut app);
    right(&mut app, false);
    assert!(jobs(&said(&server)).is_empty());
    let there = Brick {
        pos: I64Vec3::new(0, 0, -20),
        ..brick("brick_2x4")
    };
    app.session.terrain_mut().unwrap().have(&[there]);
    app.builder.set_colour(RED.0);
    // The same colour: there's nothing to do.
    right(&mut app, true);
    shown(&mut app);
    right(&mut app, false);
    assert!(jobs(&said(&server)).is_empty());
    app.builder.set_colour(BLACK.0);
    right(&mut app, true);
    shown(&mut app);
    shown(&mut app);
    right(&mut app, false);
    let all = jobs(&said(&server));
    let [(_, Task::Paint, bricks)] = &all[..] else {
        panic!("{all:?}");
    };
    let painted = WireBrick {
        colour: BLACK.0,
        ..WireBrick::new(&there)
    };
    assert_eq!(bricks.len(), 1);
    assert_eq!(WireBrick::new(&bricks[0]), painted);
}

#[test]
fn a_mirror_has_a_click_be_two_pieces_undone_as_one() {
    let (mut app, server) = on_floor(Mode::Creative);
    app.begin(Act::Mirror, false);
    assert!(app.shaping.mirror.is_some());
    app.camera.yaw = 0.7;
    right(&mut app, true);
    right(&mut app, false);
    let told = said(&server);
    let all = jobs(&told);
    assert_eq!((placed(&told).len(), all.len(), all[0].2.len()), (1, 1, 1));
    app.undo(false);
    assert!(app.history.undo().is_none());
    let _next = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert!(app.shaping.mirror.is_none());
}

#[test]
fn a_way_is_picked_by_its_number() {
    let (mut app, _server) = on_floor(Mode::Creative);
    app.begin(Act::Ways, false);
    assert!(app.busy());
    app.picker_key(winit::keyboard::KeyCode::Digit4, None);
    assert_eq!(app.shaping.way, Way::ALL[3]);
    assert!(!app.busy());
}
