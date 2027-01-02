//! What's left of one world in the next: nothing. The app has no window
//! here, and the test is the server.

use brickstead_common::colour::{BLACK, RED, ROCK};
use brickstead_common::protocol::{
    ClientMsg, EditOp, Kept, ServerEnd, ServerMsg, WireBrick, in_process,
};
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::shape::{BrickKind, Colour, ShapeRegistry};
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::health::Harm;
use glam::I64Vec3;

use super::*;
use crate::input::bindings::{Act, Bind, On};
use crate::ui::menu::Screen;

mod hostile;
mod plans;
mod shaping;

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
            gen_version: brickstead_worldgen::GEN_VERSION,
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
fn whoever_only_looks_on_flies_and_does_nothing_else() {
    let mut app = app();
    let server = enter(&mut app, Mode::Survival, Bag::default(), None);
    app.set_inventory(true);
    let spectator = Rules::new(Mode::Spectator);
    server.send(ServerMsg::Rules(spectator)).unwrap();
    app.frame();
    app.frame();
    assert!(!app.fly.walking && !app.inventory.is_open());
    said(&server);
    let _ = app.fly.act(Act::Fly, true);
    app.set_inventory(true);
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        app.click(button);
    }
    app.frame();
    assert!(!app.fly.walking && !app.inventory.is_open());
    let acts = |m: &ClientMsg| matches!(m, ClientMsg::Edit(..) | ClientMsg::Mine(_));
    assert!(!said(&server).iter().any(acts));
    // And on foot again as they play on.
    server
        .send(ServerMsg::Rules(Rules::new(Mode::Survival)))
        .unwrap();
    app.frame();
    app.frame();
    assert!(app.fly.walking && !app.fly.only_flies);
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
        .find(|c| brickstead_common::colour::is_buildable(*c) && start.iter().all(|s| s.1 != c.0))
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

/// In a world on a server, which then goes.
fn left_by_the_server(app: &mut App) {
    let server = enter(app, Mode::Creative, Bag::default(), None);
    app.joined = Some(rejoin::Joined {
        address: "localhost:1".into(),
        key: None,
        cert: None,
    });
    drop(server);
    app.frame();
    app.frame();
}

#[test]
fn a_server_that_goes_without_a_word_is_joined_again() {
    let mut app = app();
    left_by_the_server(&mut app);
    assert!(!app.session.is_playing());
    assert_eq!(app.menu.screen(), Some(&Screen::Rejoin(String::new())));
    // It's up, but not ready: that's said, and it's tried again.
    let (end, server) = in_process();
    app.enter(Session::blank(Some(end)), None);
    server.send(ServerMsg::Kicked("not yet".into())).unwrap();
    drop(server);
    app.frame();
    app.frame();
    assert_eq!(app.menu.screen(), Some(&Screen::Rejoin("Not yet".into())));
    // Then it lets them in, and they're back in the world.
    let (end, server) = in_process();
    app.enter(Session::blank(Some(end)), None);
    app.frame();
    assert!(app.menu.is_open());
    let welcome = ServerMsg::Welcome {
        seed: 1,
        gen_version: brickstead_worldgen::GEN_VERSION,
        spawn: SPAWN,
        yaw: None,
        kept: None,
        day: 0.5,
    };
    server.send(welcome).unwrap();
    app.frame();
    app.frame();
    assert!(app.session.is_playing() && !app.menu.is_open() && app.rejoin.is_none());
}

#[test]
fn a_server_is_not_joined_again_for_ever_nor_by_who_left() {
    let mut app = app();
    left_by_the_server(&mut app);
    app.go_on_rejoining(Instant::now() + std::time::Duration::from_secs(3600));
    assert!(matches!(app.menu.screen(), Some(Screen::Message(..))));
    assert!(app.rejoin.is_none());
    left_by_the_server(&mut app);
    let leave = app.menu.back().unwrap();
    app.menu_action(leave);
    assert_eq!(app.menu.screen(), Some(&Screen::Main));
    assert!(app.rejoin.is_none());
}

#[test]
fn whoever_was_told_to_go_does_not_join_again() {
    let mut app = app();
    let server = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.joined = Some(rejoin::Joined {
        address: "localhost:1".into(),
        key: None,
        cert: None,
    });
    server.send(ServerMsg::Kicked("banned".into())).unwrap();
    drop(server);
    app.frame();
    app.frame();
    let said = Screen::Message("Banned".into(), Box::new(Screen::Main));
    assert_eq!(app.menu.screen(), Some(&said));
}

#[test]
fn an_update_interrupts_nobody_and_goes_back_to_the_server() {
    use updating::Way;
    let mut app = app();
    app.menu.show(Screen::Main);
    assert!(app.is_free() && app.way_back().is_none());
    app.menu.show(Screen::Servers { public: false });
    assert!(!app.is_free());
    // Playing it's in the way, waiting for the server it isn't.
    let server = enter(&mut app, Mode::Creative, Bag::default(), None);
    let joined = rejoin::Joined {
        address: "localhost:1".into(),
        key: None,
        cert: None,
    };
    app.joined = Some(joined.clone());
    assert!(!app.is_free());
    assert_eq!(app.way_back(), Some(Way::Server(joined.clone())));
    drop(server);
    app.frame();
    app.frame();
    assert!(app.is_free());
    assert_eq!(app.way_back(), Some(Way::Server(joined.clone())));
    // The next page waits for it as this one did.
    let mut next = self::app();
    next.go_back(Way::Server(joined.clone()));
    assert!(next.rejoin.is_some());
    assert_eq!(next.way_back(), Some(Way::Server(joined)));
    assert_eq!(next.menu.screen(), Some(&Screen::Rejoin(String::new())));
}

#[test]
fn whoever_was_told_to_go_is_not_brought_back_by_an_update() {
    let mut app = app();
    let server = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.joined = Some(rejoin::Joined {
        address: "localhost:1".into(),
        key: None,
        cert: None,
    });
    server.send(ServerMsg::Kicked("banned".into())).unwrap();
    drop(server);
    app.frame();
    app.frame();
    assert!(!app.is_free() && app.way_back().is_none());
    app.menu.show(Screen::Main);
    assert!(app.is_free() && app.way_back().is_none());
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

/// In a vehicle that turns, the view turns with it; in one that goes head over
/// heels, it doesn't spin round.
#[test]
fn a_driver_turns_as_their_seat_does_but_not_as_it_goes_over() {
    let view = |frames: &dyn Fn(f64) -> glam::DQuat| {
        let (mut last, mut yaw, mut most) = (None, 0.0, 0.0f64);
        for k in 0..=600 {
            let ahead = frames(k as f64 / 600.0) * DVec3::NEG_Z;
            let (faces, turned) = super::frame::turned_with(last, ahead);
            last = Some(faces);
            yaw += turned;
            most = most.max(turned.abs());
        }
        (yaw, most)
    };
    use std::f64::consts::TAU;
    // Twice round to the left.
    let (yaw, most) = view(&|k| glam::DQuat::from_rotation_y(2.0 * TAU * k));
    assert!(
        (yaw - 2.0 * TAU).abs() < 1e-6 && most < 0.05,
        "{yaw} {most}"
    );
    // Head over heels, a touch askew.
    let (yaw, most) =
        view(&|k| glam::DQuat::from_rotation_x(-TAU * k) * glam::DQuat::from_rotation_y(0.01));
    assert!(yaw.abs() < 0.2 && most < 0.1, "{yaw} {most}");
}

/// In a seat they don't stand on what it's on any more, and there's no going
/// elsewhere from it.
#[test]
fn whoever_sits_does_not_stand_too_nor_go_elsewhere() {
    let mut app = app();
    let ride = brickstead_common::protocol::Ride {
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

/// A survival world with something at (0, 400, 0) to build on, and where the
/// first brick goes.
fn enter_land(app: &mut App, bag: Bag) -> (ServerEnd, WireBrick) {
    let server = enter(app, Mode::Survival, bag, None);
    let terrain = app.session.terrain_mut().unwrap();
    terrain.put("plate_4x4", ROCK, I64Vec3::new(0, 400, 0));
    let on_it = WireBrick {
        pos: [0, 404, 0],
        ..WireBrick::new(&brick("brick_1x1"))
    };
    (server, on_it)
}

fn up(w: WireBrick, n: i64) -> WireBrick {
    let pos = [w.pos[0], w.pos[1] + 12 * n, w.pos[2]];
    WireBrick { pos, ..w }
}

/// The numbers of the edits `server` has been asked for.
fn asked(server: &ServerEnd) -> Vec<u32> {
    let seq = |m| match m {
        ClientMsg::Edit(seq, _) => Some(seq),
        _ => None,
    };
    said(server).into_iter().filter_map(seq).collect()
}

/// With the network slow, the bag that comes after one brick doesn't know of
/// the next.
#[test]
fn what_is_on_its_way_stays_out_of_the_bag() {
    let mut app = app();
    let mut bag = stuff(&[RED]);
    bag.stuff.insert(RED.0, 6);
    let (a, w) = enter_land(&mut app, bag.clone());
    let section = EditOp::Place(w).section();
    let world = app.session.terrain().unwrap().world();
    let from_version = world.section(section).unwrap().version();
    app.edit(EditOp::Place(w));
    app.edit(EditOp::Place(up(w, 1)));
    assert_eq!(app.session.bag().has(RED), 0);
    let seq = asked(&a);
    assert_eq!(seq.len(), 2);
    a.send(ServerMsg::Edit {
        section,
        from_version,
        op: EditOp::Place(w),
        seq: Some(seq[0]),
    })
    .unwrap();
    app.frame();
    assert_eq!(app.session.bag().has(RED), 0);
    bag.stuff.insert(RED.0, 3);
    a.send(ServerMsg::Bag(bag.clone())).unwrap();
    app.frame();
    assert_eq!(
        app.session.bag().has(RED),
        0,
        "the other's not heard of yet"
    );
    assert!(!app.can_do(EditOp::Place(up(w, 2))));
    // Refused, that comes back.
    a.send(ServerMsg::Rejected { seq: seq[1] }).unwrap();
    a.send(ServerMsg::Bag(bag)).unwrap();
    app.frame();
    assert_eq!(app.session.bag().has(RED), 3);
}

/// Somebody else's may stand there instead, which only mining takes down.
#[test]
fn what_was_refused_is_neither_just_built_nor_undone() {
    let mut app = app();
    let (a, w) = enter_land(&mut app, stuff(&[RED]));
    app.edit(EditOp::Place(w));
    assert!(app.just_built(&w));
    let seq = asked(&a)[0];
    a.send(ServerMsg::Rejected { seq }).unwrap();
    app.frame();
    app.frame();
    assert!(!app.just_built(&w));
    assert_eq!(app.history.undo(), None);
}

#[test]
fn what_there_was_too_little_for_can_be_undone_later() {
    let mut app = app();
    let (a, w) = enter_land(&mut app, stuff(&[RED]));
    app.history.record(EditOp::Remove(w));
    a.send(ServerMsg::Bag(Bag::default())).unwrap();
    app.frame();
    app.undo(false);
    assert!(asked(&a).is_empty());
    a.send(ServerMsg::Bag(stuff(&[RED]))).unwrap();
    app.frame();
    app.undo(false);
    assert_eq!(asked(&a).len(), 1);
}

#[test]
fn who_was_flying_when_survival_began_comes_down_unhurt() {
    let mut app = app();
    let a = enter(&mut app, Mode::Creative, Bag::default(), None);
    assert!(!app.fly.walking);
    let rules = ServerMsg::Rules(Rules::new(Mode::Survival));
    a.send(rules).unwrap();
    app.frame();
    app.frame();
    let falls = |app: &mut App| {
        app.fly.fell(5000.0);
        app.survive(0.01);
        let fell = |m: &ClientMsg| matches!(m, ClientMsg::Hurt(Harm::Fall, _));
        said(&a).iter().any(fell)
    };
    assert!(!falls(&mut app));
    assert!(falls(&mut app), "only the first");
}

#[test]
fn a_gamepad_gets_one_up_after_dying() {
    use brickstead_common::power::Key;
    let mut app = app();
    let a = enter(&mut app, Mode::Survival, Bag::default(), None);
    a.send(ServerMsg::Health(0, None)).unwrap();
    app.pads.hold(Key::PAD_A.bit());
    app.frame();
    app.survive(2.0);
    let rises = |a: &ServerEnd| said(a).contains(&ClientMsg::Rise);
    assert!(!rises(&a), "held since they jumped");
    app.pads.hold(0);
    app.survive(0.1);
    app.pads.hold(Key::PAD_A.bit());
    app.survive(0.1);
    assert!(rises(&a));
}

/// Rather than an empty one under its name, that isn't saved.
#[test]
fn a_world_that_cant_be_opened_says_so() {
    let file = std::env::temp_dir().join(format!("brickstead-no-folder-{}", std::process::id()));
    std::fs::write(&file, "").unwrap();
    let world = crate::worlds::WorldInfo {
        // (No folder can be made in a file.)
        id: file.join("world").to_str().unwrap().into(),
        name: "Home".into(),
        seed: 1,
        played: None,
        mode: None,
    };
    let mut app = app();
    app.start(Session::singleplayer(&world), None);
    app.frame();
    app.frame();
    std::fs::remove_file(&file).unwrap();
    let Some(Screen::Message(why, _)) = app.menu.screen() else {
        panic!("nothing said");
    };
    assert!(why.contains("\"Home\" can't be opened"), "{why}");
}

#[test]
fn the_player_list_shows_while_its_key_is_held_and_nothing_opens() {
    let mut app = app();
    let _server = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.grabbed = true;
    let tab = On::from(winit::keyboard::KeyCode::Tab);
    app.begin(app.keys().find(tab, app.mods).unwrap(), false);
    app.frame();
    assert!(app.list_held);
    app.end(tab);
    assert!(!app.list_held);
    for opened in [Act::Chat, Act::Inventory] {
        app.begin(Act::Players, false);
        app.begin(opened, false);
        app.frame();
        assert!(app.busy() && !app.list_held, "{opened:?}");
        app.chat.close();
        app.set_inventory(false);
    }
    app.begin(Act::Players, false);
    app.menu.show(Screen::Pause);
    app.frame();
    assert!(!app.list_held);
}

#[test]
fn whatever_key_breaking_and_walking_are_on_they_stop_as_it_is_let_go() {
    let mut app = app();
    let _server = enter(&mut app, Mode::Creative, Bag::default(), None);
    (app.grabbed, app.entered) = (true, None);
    let code = winit::keyboard::KeyCode::Comma;
    let bind = Bind::new(code.into());
    app.menu.options.keys.set(Act::Break, &[bind]);
    app.begin(app.keys().find(bind.on, app.mods).unwrap(), false);
    assert_eq!(app.held.map(|h| h.0), Some(MouseButton::Left));
    app.end(bind.on);
    assert!(app.held.is_none());
    // The mouse button it was on does nothing now.
    app.mouse(true, MouseButton::Left);
    assert!(app.held.is_none());
    app.menu.options.keys.set(Act::Break, &[]);
    app.menu.options.keys.set(Act::Sprint, &[bind]);
    app.begin(Act::Sprint, false);
    assert!(app.fly.sprinting());
    app.end(bind.on);
    assert!(!app.fly.sprinting());
}

#[test]
fn walking_goes_on_while_either_of_its_keys_is_held() {
    use winit::keyboard::KeyCode;
    let mut app = app();
    let _server = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.grabbed = true;
    let (one, other) = (On::from(KeyCode::ControlLeft), On::from(KeyCode::Comma));
    app.menu.options.keys.add(Act::Sprint, Bind::new(other));
    app.begin(Act::Sprint, false);
    app.down = vec![other];
    app.end(one);
    assert!(app.fly.sprinting());
    app.down.clear();
    app.end(other);
    assert!(!app.fly.sprinting());
}

#[test]
fn using_nothing_leaves_the_inventory_shut_and_says_its_key_once() {
    let mut app = app();
    let _server = enter(&mut app, Mode::Creative, Bag::default(), None);
    app.grabbed = true;
    for _ in 0..2 {
        app.begin(Act::Use, false);
        assert!(!app.inventory.is_open());
    }
    let lines = app.chat.lines(Instant::now(), 1280.0, "T");
    let said = lines
        .iter()
        .filter(|l| l.0.contains("I opens the inventory"));
    assert_eq!(said.count(), 1, "{lines:?}");
    app.begin(Act::Inventory, false);
    assert!(app.inventory.is_open());
    app.begin(Act::Use, false);
    assert!(app.inventory.is_open());
    app.begin(Act::Inventory, false);
    assert!(!app.inventory.is_open());
}

#[test]
fn hints_in_the_chat_name_the_key_that_is_bound() {
    let mut app = app();
    let _server = enter(&mut app, Mode::Creative, Bag::default(), None);
    let code = winit::keyboard::KeyCode::KeyH;
    (app.menu.options.keys).set(Act::Settle, &[Bind::new(code.into())]);
    app.settle();
    let lines = app.chat.lines(Instant::now(), 1280.0, "T");
    assert!(lines[0].0.contains("press H to set it"), "{lines:?}");
}

#[test]
fn the_bound_break_key_fires_after_the_server_hears_which_rifle_we_hold() {
    use brickstead_common::protocol::{Holding, RifleSkin};
    let mut app = app();
    let server = enter(&mut app, Mode::Creative, Bag::default(), None);
    (app.grabbed, app.entered) = (true, None);
    app.builder.set_shape(brick("rifle_bricked_up").kind.shape);
    app.take_tool(false);
    let bind = Bind::new(winit::keyboard::KeyCode::Comma.into());
    app.menu.options.keys.set(Act::Break, &[bind]);
    app.begin(app.keys().find(bind.on, app.mods).unwrap(), false);
    app.end(bind.on);
    app.fly.gear.step_rifle(&app.camera, false, 1. / 60.);
    app.hear_server();
    let msgs = said(&server);
    let held = msgs
        .iter()
        .position(|m| {
            matches!(
                m,
                ClientMsg::Hold(
                    Holding::Rifle {
                        skin: RifleSkin::BrickedUp,
                        ..
                    },
                    _
                )
            )
        })
        .unwrap();
    let shot = msgs
        .iter()
        .position(|m| matches!(m, ClientMsg::Shoot(_)))
        .unwrap();
    assert!(held < shot);
    app.begin(Act::Place, false);
    app.fly.gear.step_rifle(&app.camera, false, 0.25);
    assert!(app.fly.gear.rifle.aiming());
    app.begin(Act::Turn, false);
    assert!(app.fly.gear.rifle.reloading());
    assert!(!app.fly.gear.rifle.aiming());
    app.set_inventory(true);
    assert!(!app.fly.gear.rifle.reloading());
}

/// All there is to it, with a server as it is: a game that never heard of a
/// pack's thing gets it, holds it and fires it.
#[test]
fn a_game_that_never_heard_of_it_gets_a_blaster_and_fires_it() {
    use brickstead_common::protocol::Holding;
    let mut app = app();
    let packs = crate::packs::tests::blasters();
    let mut server = brickstead_server::Server::with_packs(1, None, packs);
    let end = server.connect();
    let hello = ClientMsg::Hello {
        gen_version: brickstead_worldgen::GEN_VERSION,
        player: [5; 16],
    };
    end.send(hello).unwrap();
    app.start(Session::blank(Some(end)), None);
    let mut go_on = |app: &mut App| {
        server.tick();
        app.hear_server();
        app.take_spawn(Instant::now());
        app.session.skip_loading();
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    let has_all = |app: &App| {
        let mut all = app.packs.things.iter().flat_map(|t| t.files());
        !app.packs.things.is_empty() && all.all(|h| app.packs.files.get(&h).is_some())
    };
    for _ in 0..3000 {
        go_on(&mut app);
        if has_all(&app) {
            break;
        }
    }
    assert!(has_all(&app));
    for t in &app.packs.things {
        let model = app.packs.files.get(&t.model).unwrap();
        assert!(brickstead_common::pack::model::faces(model).is_some());
    }
    let called = crate::ui::inventory::display_name("blasters:pistol");
    assert_eq!(called, "Blaster pistol");
    let reg = app.session.terrain().unwrap().registry();
    let shape = reg.by_name("blasters:pistol").unwrap();
    app.builder.set_shape(shape);
    app.take_tool(false);
    app.fly.gear.button(true, true);
    app.camera.pitch = 1.2;
    app.fly.gear.step_blaster(&app.camera, false, 1.0 / 60.0);
    let holds = app.fly.gear.holding();
    assert!(matches!(holds, Holding::Given { aiming: false, .. }));
    assert!(app.session.grips(holds).is_some());
    go_on(&mut app);
    assert_eq!(app.bolts.placed(0).count(), 1);
    app.show_fights(0.05);
    assert_eq!(app.bolts.lights(app.camera.pos).len(), 1);
}

#[test]
fn packs_that_make_no_sense_are_a_reason_to_leave_not_to_break() {
    use brickstead_common::pack::Held;
    let mut bad: Vec<Vec<Held>> = Vec::new();
    let good = crate::packs::tests::blasters().things;
    for change in [
        |t: &mut Held| t.name = "../x".into(),
        |t: &mut Held| t.grips.scale = f32::NAN,
        |t: &mut Held| t.boxes.clear(),
        |t: &mut Held| t.fires.as_mut().unwrap().pace = f32::INFINITY,
        |t: &mut Held| t.fires.as_mut().unwrap().bolt.colour = 60_000,
    ] {
        let mut all = good.clone();
        change(&mut all[1]);
        bad.push(all);
    }
    bad.push(vec![good[0].clone(); 2]);
    for things in bad {
        let (end, server) = in_process();
        let mut app = app();
        app.start(Session::blank(Some(end)), None);
        server.send(ServerMsg::Packs(things)).unwrap();
        app.hear_server();
        assert!(app.lost && app.packs.things.is_empty());
        let why = app.session.take_ended().unwrap();
        assert!(why.contains("packs the game can't take"), "{why}");
    }
}
