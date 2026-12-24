//! What's left of one world in the next: nothing. The app has no window
//! here, and the test is the server.

use glam::I64Vec3;
use superbrick_common::colour::{BLACK, RED, ROCK};
use superbrick_common::protocol::{
    ClientMsg, EditOp, Kept, ServerEnd, ServerMsg, WireBrick, in_process,
};
use superbrick_common::rules::{Mode, Rules};
use superbrick_common::shape::{BrickKind, Colour, ShapeRegistry};
use superbrick_common::survival::bag::Bag;
use superbrick_common::survival::health::Harm;

use super::*;
use crate::ui::menu::Screen;

const SPAWN: DVec3 = DVec3::new(0.0, 500.0, 0.0);

fn app() -> App {
    App::new(
        Default::default(),
        Session::idle(),
        (SPAWN, Camera::new(SPAWN)),
        1,
    )
}

/// Go into a world by `mode` where `bag` is carried, with what was kept of
/// an earlier visit: the server's end of it.
fn enter(app: &mut App, mode: Mode, bag: Bag, kept: Option<Kept>) -> ServerEnd {
    let (end, server) = in_process();
    app.start(Session::blank(Some(end)), None);
    for msg in [
        ServerMsg::Welcome {
            seed: 1,
            gen_version: superbrick_worldgen::GEN_VERSION,
            spawn: SPAWN,
            yaw: None,
            kept,
            day: 0.5,
        },
        ServerMsg::Rules(Rules::new(mode)),
        ServerMsg::Bag(bag),
    ] {
        server.send(msg).unwrap();
    }
    // It's heard in one, and gone by in the next.
    app.frame();
    app.frame();
    assert_eq!(app.session.survival(), mode == Mode::Survival);
    server
}

fn stuff(all: &[Colour]) -> Bag {
    Bag {
        stuff: all.iter().map(|c| (c.0, 1000)).collect(),
        ..Default::default()
    }
}

fn brick(name: &str) -> Brick {
    let reg = ShapeRegistry::builtin();
    Brick {
        kind: BrickKind {
            shape: reg.by_name(name).unwrap(),
            colour: RED,
        },
        pos: I64Vec3::ZERO,
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    }
}

fn said(server: &ServerEnd) -> Vec<ClientMsg> {
    std::iter::from_fn(|| server.try_recv().ok().flatten()).collect()
}

#[test]
fn settings_open_in_one_world_are_shut_in_the_next() {
    let mut app = app();
    let _a = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.open_panel(Some(brick("key_sensor")));
    assert!(app.panel.is_some());
    let _b = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert!(app.panel.is_none() && !app.busy());
}

#[test]
fn a_fall_in_one_world_does_not_hurt_in_the_next() {
    let mut app = app();
    let falls = |server: &ServerEnd| {
        let fell = |m: &ClientMsg| matches!(m, ClientMsg::Hurt(Harm::Fall, _));
        said(server).iter().any(fell)
    };
    let a = enter(&mut app, Mode::Survival, Bag::default(), None);
    app.fly.fell(5000.0);
    app.survive(0.01);
    assert!(falls(&a));
    app.fly.fell(5000.0);
    let b = enter(&mut app, Mode::Survival, Bag::default(), None);
    app.frame();
    assert!(!falls(&b));
}

#[test]
fn a_new_player_moves_as_players_start_whatever_world_they_were_in() {
    let mut app = app();
    let fresh = (app.fly.walking, app.fly.speed());
    let _a = enter(&mut app, Mode::Survival, Bag::default(), None);
    app.fly.set_speed(77.0);
    assert!(app.fly.walking);
    let _b = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert_eq!((app.fly.walking, app.fly.speed()), fresh);
}

#[test]
fn only_what_is_new_in_the_bag_goes_to_the_hotbar() {
    let mut app = app();
    let slots = |app: &App| app.builder.showing();
    let start = slots(&app);
    let a = enter(&mut app, Mode::Survival, stuff(&[ROCK]), None);
    assert_eq!(slots(&app), start, "what they come with isn't new");
    // (One that no slot has.)
    let new = [BLACK, ROCK, RED]
        .into_iter()
        .chain((0..).map(Colour))
        .find(|c| superbrick_common::colour::is_buildable(*c) && start.iter().all(|s| s.1 != c.0))
        .unwrap();
    a.send(ServerMsg::Bag(stuff(&[ROCK, new]))).unwrap();
    app.frame();
    app.frame();
    assert!(slots(&app).iter().any(|s| s.1 == new.0));
    // The next world's bag has other things in it, none of them new.
    let _b = enter(&mut app, Mode::Survival, stuff(&[]), None);
    let _c = enter(&mut app, Mode::Survival, stuff(&[new]), None);
    assert_eq!(slots(&app), start);
}

#[test]
fn bags_lying_in_one_world_are_not_seen_in_the_next() {
    let mut app = app();
    let a = enter(&mut app, Mode::Survival, Bag::default(), None);
    let far = SPAWN + DVec3::X * 1e6;
    a.send(ServerMsg::Dropped(vec![SPAWN, far])).unwrap();
    app.frame();
    assert_eq!(app.bags_lying().collect::<Vec<_>>(), [SPAWN]);
    // Nor in the same one, once it's creative.
    let rules = |mode| ServerMsg::Rules(Rules::new(mode));
    a.send(rules(Mode::Creative)).unwrap();
    app.frame();
    assert_eq!(app.bags_lying().count(), 0);
    let _b = enter(&mut app, Mode::Survival, Bag::default(), None);
    assert_eq!(app.bags_lying().count(), 0);
}

#[test]
fn what_was_just_built_is_so_in_its_own_world_only() {
    let mut app = app();
    let placed = WireBrick::new(&brick("brick_2x4"));
    let a = enter(&mut app, Mode::Survival, stuff(&[RED]), None);
    app.settle_up(EditOp::Place(placed));
    assert!(app.just_built(&placed));
    // The server forgets it too, when the rules change.
    a.send(ServerMsg::Rules(Rules::new(Mode::Creative)))
        .unwrap();
    app.frame();
    app.frame();
    assert!(!app.just_built(&placed));
    a.send(ServerMsg::Rules(Rules::new(Mode::Survival)))
        .unwrap();
    app.frame();
    app.settle_up(EditOp::Place(placed));
    assert!(app.just_built(&placed));
    let _b = enter(&mut app, Mode::Survival, stuff(&[RED]), None);
    assert!(!app.just_built(&placed));
}

#[test]
fn a_server_is_only_told_to_keep_what_is_from_its_own_world() {
    let mut app = app();
    let keeps = |server: &ServerEnd| {
        let kept = |m| match m {
            ClientMsg::Keep(k) => Some(k),
            _ => None,
        };
        said(server)
            .into_iter()
            .filter_map(kept)
            .collect::<Vec<_>>()
    };
    let a = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.builder.set_colour(ROCK.0);
    app.fly.set_speed(77.0);
    app.send_kept(true);
    let ours = keeps(&a).pop().unwrap();
    assert_eq!(ours.speed, 77.0);
    let b = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.send_kept(true);
    assert!(
        keeps(&b)
            .iter()
            .all(|k| k.speed != 77.0 && k.hotbar != ours.hotbar)
    );
    // (Each hears it, also where it's the same as in the last.)
    let same = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.send_kept(true);
    assert_eq!(keeps(&same).len(), 1);
    // And who comes back has it all as it was, which needn't be said.
    let c = enter(&mut app, Mode::Creative, Bag::default(), Some(ours.clone()));
    app.send_kept(true);
    assert_eq!(keeps(&c), []);
    assert_eq!(app.fly.speed(), 77.0);
}

#[test]
fn a_connection_lost_as_they_leave_is_not_lost_in_the_next_world() {
    let mut app = app();
    let a = enter(&mut app, Mode::Creative, Bag::default(), None);
    drop(a);
    app.frame();
    assert!(app.lost);
    let _b = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert!(app.session.is_playing() && !app.menu.is_open());
    // Unless they stay: then it's said.
    app.lost = true;
    app.frame();
    assert!(!app.session.is_playing());
    assert!(matches!(app.menu.screen(), Some(Screen::Message(..))));
}

/// Or undoing it would take out what was there before.
#[test]
fn what_could_not_be_built_is_not_undone() {
    let mut app = app();
    let _server = enter(&mut app, Mode::Creative, Bag::default(), None);
    // (There's no land here, so nothing it could go on.)
    app.edit(EditOp::Place(WireBrick::new(&brick("brick_1x1"))));
    assert_eq!(app.history.undo(), None);
}

/// In a seat they don't stand on what it's on any more, and there's no going
/// elsewhere from it.
#[test]
fn whoever_sits_does_not_stand_too_nor_go_elsewhere() {
    let mut app = app();
    let ride = superbrick_common::protocol::Ride {
        id: 1,
        seat: [0.0; 3],
        forward: [0.0, 0.0, -1.0],
    };
    let a = enter(&mut app, Mode::Survival, Bag::default(), None);
    a.send(ServerMsg::Riding(Some(ride))).unwrap();
    app.frame();
    assert!(app.session.riding().is_some());
    app.fly.aboard = Some((1, SPAWN, glam::DQuat::IDENTITY));
    app.frame();
    assert_eq!(app.fly.aboard, None);

    let b = enter(&mut app, Mode::Creative, Bag::default(), None);
    let at = app.camera.pos;
    b.send(ServerMsg::Riding(Some(ride))).unwrap();
    app.frame();
    app.say("/tp 1 2 3".into());
    assert_eq!(app.camera.pos, at);
    b.send(ServerMsg::Riding(None)).unwrap();
    app.frame();
    app.say("/tp 1 2 3".into());
    assert_eq!(app.camera.pos, DVec3::new(100.0, 200.0, 300.0));
}
