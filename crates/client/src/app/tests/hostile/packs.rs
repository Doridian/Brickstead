//! What a server that means harm can't do to a game with its packs.

use brickstead_common::pack::{self, Sounds, model};

use super::*;

fn wanted(server: &ServerEnd) -> Vec<brickstead_common::pack::Hash> {
    let of = |m| match m {
        ClientMsg::Want(h) => Some(h),
        _ => None,
    };
    said(server).into_iter().filter_map(of).collect()
}

#[test]
fn a_server_that_sends_rubbish_for_a_file_doesnt_keep_the_next_from_sending_it() {
    let mut app = app();
    let things = crate::packs::tests::blasters().things;
    let bad = joined_with(&mut app, &things);
    let asked = wanted(&bad);
    assert_eq!(asked, [things[0].model]);
    let rubbish = ServerMsg::Piece {
        of: asked[0],
        at: 0,
        all: 3,
        bytes: vec![1, 2, 3],
    };
    bad.send(rubbish).unwrap();
    app.hear_server();
    // Another, honest, with the same pack.
    let good = joined_with(&mut app, &things);
    let asked = wanted(&good);
    assert!(
        asked.contains(&things[0].model),
        "the honest server is never asked for the model the other spoilt"
    );
}

#[test]
fn nothing_of_one_servers_packs_is_left_on_the_next() {
    let mut app = app();
    let things = crate::packs::tests::blasters().things;
    let first = joined_with(&mut app, &things);
    assert_eq!(app.packs.things.len(), things.len());
    drop(first);
    let second = joined(&mut app);
    let asked = wanted(&second);
    assert!(app.packs.things.is_empty(), "the first one's things");
    assert!(asked.is_empty(), "told the second what the first had");
}

/// What mods play is the server's word for it, as all else.
#[test]
fn sounds_of_mods_are_bounded_and_gone_with_their_server() {
    let sounds = |n: usize, loud| ServerMsg::PackSounds(vec![Sounds { loud, ..a_sound() }; n]);
    let mut app = app();
    let first = joined(&mut app);
    for (n, loud) in [(pack::SOUNDS + 1, 0.5), (1, f32::NAN), (1, 9.0)] {
        first.send(sounds(n, loud)).unwrap();
        app.hear_server();
        assert!(app.packs.sounds.is_empty());
    }
    first.send(sounds(2, 0.5)).unwrap();
    for which in [0, 2, 255] {
        for at in [SPAWN, DVec3::NAN, DVec3::splat(1e300)] {
            for _ in 0..100 {
                first.send(ServerMsg::Sound { which, at }).unwrap();
            }
        }
    }
    app.hear_server();
    assert!(app.session.made.len() <= 64);
    assert!(app.session.made.iter().all(|m| m.1 == SPAWN));
    assert_eq!(app.packs.sounds.len(), 2);
    assert_eq!(wanted(&first), a_sound().takes);
    let second = joined(&mut app);
    assert!(app.packs.sounds.is_empty() && app.session.made.is_empty());
    assert!(wanted(&second).is_empty());
}

pub(super) fn a_sound() -> Sounds {
    Sounds {
        takes: vec![[7; 32]],
        loud: 0.5,
        varies: 0.0,
        heard: 100.0,
    }
}

#[test]
fn a_name_as_long_as_a_message_isnt_shown_to_the_player() {
    let mut app = app();
    let mut things = crate::packs::tests::blasters().things;
    things[0].name = "\u{1}".repeat(100_000);
    let msg = ServerMsg::Packs(things);
    let wire = to_wire(&msg);
    assert!(wire.len() <= ServerMsg::most(wire[0]));
    let (end, server) = in_process();
    app.start(Session::blank(Some(end)), None);
    server.send(from_wire(&wire).unwrap()).unwrap();
    app.hear_server();
    let why = app.session.take_ended().unwrap();
    assert!(why.len() < 1000, "{} bytes to show", why.len());
}

/// Packs that are others each frame are taken now and then, and the same ones
/// not at all.
#[test]
fn packs_that_change_all_the_time_are_taken_once_a_second() {
    let mut app = app();
    let mut things = crate::packs::tests::blasters().things;
    let server = joined_with(&mut app, &things);
    let title = |app: &App| app.packs.things[0].title.clone();
    for k in 0..100 {
        things[0].title = format!("Pistol {k}");
        server.send(ServerMsg::Packs(things.clone())).unwrap();
        app.hear_server();
    }
    assert_eq!(title(&app), crate::packs::tests::blasters().things[0].title);
    std::thread::sleep(Duration::from_millis(1050));
    app.hear_server();
    assert_eq!(title(&app), "Pistol 99");
    let known = app.packs.things[0].clone();
    std::thread::sleep(Duration::from_millis(1050));
    server.send(ServerMsg::Packs(things)).unwrap();
    app.hear_server();
    let kept = std::sync::Arc::ptr_eq(&known, &app.packs.things[0]);
    assert!(kept, "the same ones were taken again");
}

#[test]
fn a_face_has_a_side_it_faces() {
    // Its first three corners in a line, and the fourth beside it: there's
    // something to see, and the shader makes its normal of the first three.
    let at = |x: u32, y: u32| x | y << 10;
    let face = model::Face {
        corners: [at(0, 0), at(100, 0), at(200, 0), at(100, 300)],
        colour: RED.0,
    };
    let taken = model::faces(&model::file(&[face])).is_some();
    assert!(!taken, "a face whose normal is NaN");
}

/// What the main thread does for packs that are said to have changed, every
/// frame: the meshes of as much as there can be.
#[test]
#[ignore = "a measurement"]
fn what_packs_that_change_every_frame_cost() {
    let mut all = Vec::new();
    for k in 0..model::FACES as u32 {
        let at = |x: u32, y: u32| x | y << 10 | (k % 1024) << 20;
        all.push(model::Face {
            corners: [at(0, 0), at(1023, 0), at(1023, 1023), at(0, 1023)],
            colour: RED.0,
        });
    }
    let file = model::file(&all);
    let since = Instant::now();
    for _ in 0..THINGS {
        assert_eq!(crate::packs::model_of(&file).free.len(), model::FACES);
    }
    println!(
        "{} models of {} faces: {:?}",
        THINGS,
        model::FACES,
        since.elapsed()
    );
    println!("{} pieces of a file", file.len().div_ceil(PIECE));
}
