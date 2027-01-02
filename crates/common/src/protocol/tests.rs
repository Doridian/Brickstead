//! Tests of the messages and how they travel.

use glam::DVec3;

use super::running::*;
use super::works::*;
use super::*;
use crate::shape::ShapeRegistry;

/// A task that waits for messages is woken for what comes, once for all
/// that's sent together, and when nobody's left to send any.
#[test]
fn who_waits_for_messages_is_woken() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::task::{Context, Poll, Wake, Waker};
    #[derive(Default)]
    struct Woken(AtomicUsize);
    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Relaxed);
        }
    }
    let woken = Arc::new(Woken::default());
    let waker = Waker::from(woken.clone());
    let mut cx = Context::from_waker(&waker);
    let (client, server) = in_process();
    let (tx, (_answers, mut rx)) = (server.sender(), client.into_parts());
    let chat = |n: usize| ServerMsg::Chat(n.to_string());
    assert_eq!(rx.poll_recv(&mut cx), Poll::Pending);
    assert_eq!(woken.0.load(Relaxed), 0);
    tx.send_all((0..3).map(chat)).unwrap();
    assert_eq!(woken.0.load(Relaxed), 1);
    for n in 0..3 {
        assert_eq!(rx.poll_recv(&mut cx), Poll::Ready(Ok(chat(n))));
    }
    assert_eq!(rx.poll_recv(&mut cx), Poll::Pending);
    drop(tx);
    // (The server's own end is there yet.)
    assert_eq!(rx.poll_recv(&mut cx), Poll::Pending);
    let before = woken.0.load(Relaxed);
    drop(server);
    assert_eq!(woken.0.load(Relaxed), before + 1);
    assert_eq!(rx.poll_recv(&mut cx), Poll::Ready(Err(Disconnected)));
}

/// However close together one's sent and the other goes to sleep.
#[test]
fn nobody_sleeps_through_a_message() {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    const MANY: usize = 50_000;
    let (client, server) = in_process();
    let (_answers, mut rx) = client.into_parts();
    let sender = std::thread::spawn(move || {
        for k in 0..MANY {
            server.send(ServerMsg::Goal(0, k as u32, false)).unwrap();
            if k % 7 == 0 {
                std::thread::yield_now();
            }
        }
    });
    let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut got = 0;
    loop {
        match rx.poll_recv(&mut cx) {
            Poll::Ready(Ok(_)) => got += 1,
            Poll::Ready(Err(_)) => break,
            Poll::Pending => {
                let since = std::time::Instant::now();
                std::thread::park_timeout(std::time::Duration::from_secs(20));
                assert!(since.elapsed().as_secs() < 15, "slept on after {got}");
            }
        }
    }
    sender.join().unwrap();
    assert_eq!(got, MANY);
}

#[test]
fn frames_split_anywhere_reassemble() {
    let msgs = vec![
        ClientMsg::Look {
            yaw: 0.5,
            pitch: -0.25,
        },
        ClientMsg::Position(DVec3::new(1.0, 2.0, 3.0)),
        ClientMsg::Resend {
            x: -3,
            z: 9,
            layer: Layer::Air,
        },
    ];
    let wire: Vec<u8> = msgs.iter().flat_map(frame).collect();
    for cut in 0..wire.len() {
        let mut buf = wire[..cut].to_vec();
        let mut got: Vec<ClientMsg> = take_frames(&mut buf)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        buf.extend(&wire[cut..]);
        got.extend(take_frames(&mut buf).into_iter().map(Result::unwrap));
        assert_eq!(got, msgs, "cut at {cut}");
        assert!(buf.is_empty());
    }
    // Made one after another in the same memory they're the same.
    let (mut framer, mut out) = (Framer::default(), Vec::new());
    msgs.iter().for_each(|m| framer.add(m, &mut out).unwrap());
    assert_eq!(out, wire);
    // One that wouldn't be taken is left out.
    let long = ClientMsg::Chat("x".repeat(1 << 20));
    assert!(framer.add(&long, &mut out).is_err());
    framer.add(&msgs[0], &mut out).unwrap();
    assert_eq!(out, [wire, frame(&msgs[0])].concat());
    // An absurd length is refused.
    let mut bad = u32::MAX.to_le_bytes().to_vec();
    bad.push(0);
    assert!(take_frames::<ClientMsg>(&mut bad)[0].is_err());
}

#[test]
fn messages_round_trip_on_the_wire() {
    let client = [
        ClientMsg::Hello {
            gen_version: 3,
            player: [7; 16],
        },
        ClientMsg::Position(DVec3::new(1.5, -2e9, 7.25)),
        ClientMsg::Look {
            yaw: 1.25,
            pitch: 0.0,
        },
        ClientMsg::Edit(
            7,
            EditOp::Remove(WireBrick {
                shape: 3,
                colour: 0,
                pos: [-1, 1 << 40, 5],
                orient: 23,
                state: 0,
            }),
        ),
        ClientMsg::Resend {
            x: 1,
            z: 2,
            layer: Layer::Sky,
        },
        ClientMsg::Hold(Holding::Picks(None), HandLight::None),
        ClientMsg::Hold(Holding::Glider(true), HandLight::None),
        ClientMsg::Hold(Holding::Gloves(Some(DVec3::X)), HandLight::None),
        ClientMsg::Pose(Posture::Prone),
        ClientMsg::Hold(
            Holding::Rifle {
                skin: RifleSkin::BrickedUp,
                aiming: true,
                reloading: false,
            },
            HandLight::None,
        ),
        ClientMsg::Shoot(DVec3::NEG_Z),
        ClientMsg::Want([9; 32]),
        ClientMsg::Hold(
            Holding::Given {
                thing: 2,
                aiming: true,
            },
            HandLight::None,
        ),
        ClientMsg::Hold(Holding::Compass, HandLight::Torch),
        ClientMsg::Admin(Admin::Look(Some(Look::new(Show::One([3; 16]), "", 0)))),
        ClientMsg::Admin(Admin::Do {
            who: "Eve".into(),
            deed: Deed::Ban { why: "why".into() },
        }),
        ClientMsg::Work(Work::Begin {
            job: 7,
            task: Task::Paint,
            bricks: 20_000,
        }),
        ClientMsg::Work(Work::Undo { job: 7 }),
    ];
    for m in client {
        assert_eq!(from_wire::<ClientMsg>(&to_wire(&m)).unwrap(), m);
    }
    let server = [
        ServerMsg::EmptyRifle(RifleSkin::Superbrick),
        ServerMsg::Shot {
            who: Some(42),
            from: DVec3::Y,
            to: DVec3::X,
            hit: Impact::Brick {
                colour: 3,
                strength: 0.8,
            },
            of: None,
        },
        ServerMsg::Packs(vec![crate::pack::tests::blaster("a:b")]),
        ServerMsg::Piece {
            of: [3; 32],
            at: 16,
            all: 19,
            bytes: vec![1, 2, 3],
        },
        ServerMsg::Fired {
            who: 3,
            thing: 1,
            from: DVec3::Y,
            dir: DVec3::X,
        },
        ServerMsg::Spent(1),
        ServerMsg::PackSounds(vec![crate::pack::Sounds {
            takes: vec![[3; 32]],
            loud: 0.5,
            varies: 0.1,
            heard: 90.0,
        }]),
        ServerMsg::Sound {
            which: 2,
            at: DVec3::Y,
        },
        ServerMsg::Welcome {
            seed: u64::MAX,
            gen_version: 1,
            spawn: DVec3::new(0.5, -1e9, 7.0),
            yaw: Some(1.0),
            kept: Some(Kept {
                pitch: 0.25,
                walking: true,
                speed: 30.0,
                hotbar: Hotbar {
                    pages: vec![vec![("brick_2x4".into(), 4)]],
                    page: 1,
                    selected: 2,
                    empty: true,
                    orient: 5,
                },
            }),
            day: 0.75,
        },
        ServerMsg::Rules(crate::rules::Rules::new(crate::rules::Mode::Survival)),
        ServerMsg::Goals(vec![(0, 3), (50, u32::MAX)]),
        ServerMsg::Goal(7, 12, false),
        ServerMsg::Players(PlayerNews {
            here: vec![Sighting::new(&PlayerState {
                id: 3,
                pos: DVec3::new(-1.5, 2.0, 1e12),
                yaw: -2.5,
                pitch: 0.5,
                seated: true,
                holding: Holding::Hook(Some(DVec3::new(1.0, 2.0, -3.0))),
                light: HandLight::Flashlight,
                posture: Posture::Crouched,
                kit: Kit {
                    tools: 3,
                    sword: 0,
                    armour: 1,
                },
            })],
            gone: vec![4],
        }),
        ServerMsg::Column {
            x: -4,
            z: i32::MAX,
            top: -1,
            layer: Layer::Hell,
            buried: 0,
        },
        ServerMsg::Section {
            pos: section_in(1, -2, 3),
            data: SectionData::Pristine { gen_version: 1 },
        },
        ServerMsg::Section {
            pos: section_in(0, 0, 0),
            data: SectionData::Full(vec![1, 2, 3, 255]),
        },
        ServerMsg::ForgetColumn {
            x: 9,
            z: -9,
            layer: Layer::Deep(3),
        },
        ServerMsg::People(People {
            look: Look::new(Show::Banned, "e", 64),
            count: 66,
            some: vec![
                Listed::Player(Person {
                    name: "Eve".into(),
                    ban: Some(Ban::default()),
                    ..Default::default()
                }),
                Listed::Address("10.0.0.1".into()),
            ],
            allowlist: Some(true),
        }),
    ];
    for m in server {
        assert_eq!(from_wire::<ServerMsg>(&to_wire(&m)).unwrap(), m);
    }
}

#[test]
fn wire_bricks_are_checked() {
    let reg = ShapeRegistry::builtin();
    let ok = WireBrick {
        shape: reg.by_name("brick_2x4").unwrap().0,
        colour: 2,
        pos: [1, 2, 3],
        orient: 5,
        state: 0,
    };
    let b = ok.brick(&reg).unwrap();
    assert_eq!(WireBrick::new(&b), ok);
    assert!(WireBrick { orient: 24, ..ok }.brick(&reg).is_none());
    assert!(WireBrick { shape: 60000, ..ok }.brick(&reg).is_none());
    assert!(
        WireBrick {
            colour: 60000,
            ..ok
        }
        .brick(&reg)
        .is_none()
    );
    for colour in [
        crate::colour::ANODISED,
        crate::colour::POLYMER,
        crate::colour::SMOKED_LENS,
        crate::colour::WORN_ANODISED,
    ] {
        assert!(
            WireBrick {
                colour: colour.0,
                ..ok
            }
            .brick(&reg)
            .is_none()
        );
    }
    let nowhere = WireBrick {
        pos: [0, i64::MIN, 0],
        ..ok
    };
    assert!(nowhere.brick(&reg).is_none());
}

#[test]
fn pristine_sections_are_tiny() {
    let m = ServerMsg::Section {
        pos: section_in(-123, 4, 5678),
        data: SectionData::Pristine { gen_version: 1 },
    };
    let n = to_wire(&m).len();
    assert!(n <= 16, "{n} bytes");
}

#[test]
fn an_end_knows_how_far_behind_the_other_is() {
    let (client, server) = in_process();
    for _ in 0..3 {
        client.send(ClientMsg::Rise).unwrap();
    }
    server.recv().unwrap();
    assert_eq!((client.unsent(), server.unsent()), (2, 0));
    while server.try_recv().unwrap().is_some() {}
    assert_eq!(client.unsent(), 0);
}

#[test]
fn garbage_is_an_error_not_a_panic() {
    for bytes in [&[][..], &[0xff; 3], &[7; 64]] {
        let _ = from_wire::<ServerMsg>(bytes);
        let _ = from_wire::<ClientMsg>(bytes);
    }
}

/// Only what follows on, in one section and as nobody's answer, is put
/// together; and nothing changes places.
#[test]
fn edits_that_follow_on_go_as_one_message() {
    let op = |x| {
        EditOp::Place(WireBrick {
            shape: 1,
            colour: 2,
            pos: [x, 0, 0],
            orient: 0,
            state: 0,
        })
    };
    let edit = |s: i32, from_version, seq| ServerMsg::Edit {
        section: section_in(s, 0, 0),
        from_version,
        op: op(from_version as i64),
        seq,
    };
    let say = || ServerMsg::Chat("hello".into());
    let msgs = vec![
        edit(0, 5, None),
        edit(0, 6, None),
        edit(0, 7, None),
        edit(1, 8, None),
        edit(0, 8, Some(3)),
        edit(0, 9, None),
        say(),
        edit(0, 10, None),
        edit(0, 12, None),
    ];
    let first = ServerMsg::Edits {
        section: section_in(0, 0, 0),
        from_version: 5,
        ops: vec![op(5), op(6), op(7)],
    };
    let mut told = vec![first];
    told.extend(msgs[3..].iter().cloned());
    assert_eq!(condensed(msgs), told);
    assert_eq!(condensed(vec![say()]), vec![say()]);
}
