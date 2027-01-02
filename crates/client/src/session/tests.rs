//! Tests of `session.rs`.

use super::*;

/// A world opened to the network lets others in, who hear when it
/// closes.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn worlds_open_to_the_local_network() {
    use brickstead_common::auth::Identity;
    use brickstead_server::net;

    let id = format!("test-lan-{}", std::process::id());
    let world = crate::worlds::WorldInfo {
        id: id.clone(),
        name: "Ours".into(),
        seed: 3,
        played: None,
        mode: None,
    };
    let mut host = Session::singleplayer(&world);
    // (Guests who come before it's under way may be told that it's too busy:
    // on a slow computer its first tick takes longer than they're kept.)
    while host.pace().is_none() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let at = |host: &Session| host.lan().map(|o| o.port);
    assert_eq!(at(&host), Some(None));
    // Not to the internet without a password.
    assert!(host.open("", true).is_err() && host.open("short", true).is_err());
    assert_eq!(at(&host), Some(None));
    let port = host.open("open sesame", false).unwrap();
    assert_eq!(at(&host), Some(Some(port)));
    let name = crate::net::profile::with(|p| p.name().to_string());

    let rt = tokio::runtime::Runtime::new().unwrap();
    let target = net::Target {
        url: format!("https://127.0.0.1:{port}"),
        key: None,
        cert: None,
    };
    let join_with = |name: &str, password: Option<&str>| {
        let login = net::Login {
            identity: Identity::generate(),
            name: name.into(),
            hub: None,
            account: None,
            password: password.map(Into::into),
        };
        rt.block_on(net::connect(&target, &login))
    };
    let refused = join_with("Guest", None).err().expect("it has a password");
    assert!(refused.to_string().contains("has a password"), "{refused}");
    // Opened again without, it has none.
    assert_eq!(host.open("", false).unwrap(), port);
    let join = |name: &str| join_with(name, None);
    let refused = join(&name).err().expect("that's the host's name");
    assert!(refused.to_string().contains("another name"), "{refused}");
    let guest = join("Guest").unwrap();
    assert_eq!(guest.status.name, format!("Ours ({name})"));
    guest
        .end
        .send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })
        .unwrap();
    let mut names = Vec::new();
    while names.len() < 2 {
        if let ServerMsg::Names(n) = guest.end.recv().unwrap() {
            names.extend(n.into_iter().map(|n| n.1));
        }
    }
    names.sort();
    let mut both = [name, "Guest".to_string()];
    both.sort();
    assert_eq!(names, both);
    drop(host);
    let told = std::iter::from_fn(|| guest.end.recv().ok())
        .any(|m| matches!(m, ServerMsg::Kicked(why) if why.contains("host")));
    assert!(told);
    let _ = std::fs::remove_dir_all(crate::worlds::root().join(id));
    // (Only if there's nothing else in it.)
    let _ = std::fs::remove_dir(crate::worlds::root());
}

#[test]
fn angles_turn_the_short_way() {
    let pi = std::f32::consts::PI;
    assert!((angle_between(0.1, -0.1) + 0.2).abs() < 1e-6);
    assert!((angle_between(pi - 0.1, -pi + 0.1) - 0.2).abs() < 1e-6);
    assert!((angle_between(-pi + 0.1, pi - 0.1) + 0.2).abs() < 1e-6);
}

/// A server takes the first place it's told for where they are.
#[test]
fn where_we_are_is_not_said_before_the_server_has_put_us_there() {
    let (end, server) = brickstead_common::protocol::in_process();
    let mut session = Session::blank(Some(end));
    let as_we_are = (Holding::Nothing, HandLight::None, Posture::Standing);
    let at = DVec3::Y * 2000.0;
    session.go_on(at, (0.0, 0.0), as_we_are, |_| {}).unwrap();
    while let Ok(Some(msg)) = server.try_recv() {
        assert!(!matches!(msg, ClientMsg::Position(_)), "{msg:?}");
    }
}

/// Whoever drives is drawn in the seat of what they drive, not where they
/// last said they were, some way behind it; and where they say once they've
/// got out.
#[test]
fn drivers_are_drawn_in_their_seats() {
    use brickstead_common::protocol::{PlayerNews, PlayerState, Sighting, WireBrick};
    use brickstead_common::shape::BrickKind;
    let (end, server) = brickstead_common::protocol::in_process();
    let mut session = Session::blank(Some(end));
    let terrain = Terrain::new(1);
    let shape = terrain.registry().by_name("seat_2x2").unwrap();
    session.terrain = Some(terrain);
    let seat = |x: i64| {
        let brick = brickstead_common::world::Brick {
            kind: BrickKind {
                shape,
                colour: brickstead_common::colour::RED,
            },
            pos: glam::I64Vec3::new(x, 40_000, 0),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        ServerMsg::ConstructSpawn {
            id: x as u32,
            bricks: vec![WireBrick::new(&brick)],
            centre: brick.pos.to_array(),
            cables: Vec::new(),
        }
    };
    // Two of them, 300 apart, and somebody getting into the second.
    server.send(seat(100)).unwrap();
    server.send(seat(400)).unwrap();
    let mut who = PlayerState {
        id: 7,
        pos: DVec3::new(405.0, 40_034.0, 5.0),
        yaw: 0.0,
        pitch: 0.0,
        holding: Holding::Nothing,
        light: HandLight::None,
        posture: Posture::Standing,
        kit: Default::default(),
        seated: true,
    };
    let hear = |session: &mut Session, who: PlayerState, by: f64| {
        server
            .send(ServerMsg::Players(PlayerNews {
                here: vec![Sighting::new(&who)],
                gone: Vec::new(),
            }))
            .unwrap();
        let as_we_are = (Holding::Nothing, HandLight::None, Posture::Standing);
        session
            .go_on(who.pos, (0.0, 0.0), as_we_are, |_| {})
            .unwrap();
        let rot = glam::DQuat::IDENTITY;
        let drawn = [(100, DVec3::ZERO, rot), (400, DVec3::X * by, rot)];
        session.constructs_drawn(drawn.into_iter());
        session.players().next().unwrap().1.eye
    };
    let at = hear(&mut session, who, 0.0);
    for by in [-120.0, -260.0, -300.0, 900.0] {
        let now = hear(&mut session, who, by);
        assert!(now.distance(at + DVec3::X * by) < 1e-6, "{by}: {now}");
    }
    // Nearer to one, they got into the other: once they say where they sit.
    who.seated = false;
    hear(&mut session, who, 0.0);
    (who.seated, who.pos) = (true, DVec3::new(170.0, 40_050.0, 60.0));
    let first = hear(&mut session, who, 0.0);
    assert!(first.x < 200.0, "{first}");
    who.pos = at;
    assert_eq!(hear(&mut session, who, 0.0), at);
    // And stay there as it goes, whatever they last said.
    assert_eq!(hear(&mut session, who, 900.0), at + DVec3::X * 900.0);
    who.seated = false;
    who.pos.x = 1500.0;
    hear(&mut session, who, 900.0);
    std::thread::sleep(Duration::from_millis(60));
    let out = hear(&mut session, who, 1800.0);
    assert!((1306.0..1500.0).contains(&out.x), "{out}");
}
