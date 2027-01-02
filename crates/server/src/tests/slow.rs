//! Playing over a slow line.

use std::collections::VecDeque;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use brickstead_common::auth::{self, Accept, ServerStatus};

use brickstead_common::colour as c;
use brickstead_common::orientation::Orientation;

use super::*;
use crate::net::{self, Door, Joined, Listener, Login, Target};

/// A line to the server at `port` that takes `delay` each way and no more
/// than `rate` bytes a second from there, with a fifth of a second's worth of
/// room for what waits; more is lost. Returns its own port, and what keeps
/// it up.
fn line(port: u16, rate: f64, delay: Duration) -> (u16, Arc<()>) {
    const ROOM: f64 = 0.2;
    let near = UdpSocket::bind("127.0.0.1:0").unwrap();
    let far = UdpSocket::bind("127.0.0.1:0").unwrap();
    far.connect(("127.0.0.1", port)).unwrap();
    for s in [&near, &far] {
        s.set_nonblocking(true).unwrap();
    }
    let ours = near.local_addr().unwrap().port();
    let held = Arc::new(());
    let up_for = Arc::downgrade(&held);
    std::thread::spawn(move || {
        let (mut up, mut down) = (VecDeque::new(), VecDeque::new());
        let mut player = None;
        let mut free = Instant::now();
        let mut buf = [0; 65536];
        while up_for.strong_count() > 0 {
            let now = Instant::now();
            while let Ok((n, from)) = near.recv_from(&mut buf) {
                player = Some(from);
                up.push_back((now + delay, buf[..n].to_vec()));
            }
            while let Ok(n) = far.recv(&mut buf) {
                if free < now + Duration::from_secs_f64(ROOM) {
                    free = free.max(now) + Duration::from_secs_f64(n as f64 / rate);
                    down.push_back((free + delay, buf[..n].to_vec()));
                }
            }
            while up.front().is_some_and(|p| p.0 <= now) {
                let _ = far.send(&up.pop_front().unwrap().1);
            }
            while down.front().is_some_and(|p| p.0 <= now) {
                let _ = near.send_to(&down.pop_front().unwrap().1, player.unwrap());
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    });
    (ours, held)
}

/// How long answers take while a town's sent, and how long that does.
#[test]
#[ignore = "a measurement"]
fn how_late_answers_come_on_a_slow_line() {
    let (dir, saves) = temp_saves("slow");
    let mut server = Server::new(2, Some(saves()));
    let town = super::town::build(&mut server);
    // Much more than a town up in the air over it, as years might leave.
    let mut some = 1u64;
    let mut up_to = |n: i64| {
        some = some
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (some >> 33) as i64 % n
    };
    let corner =
        town.floor.div_euclid(I64Vec3::splat(640)) * 640 + I64Vec3::new(-6400, 1920, -6400);
    for k in 0..1800 {
        let section = corner + I64Vec3::new(k % 30, k / 900, k / 30 % 30) * 640;
        let pos = SectionPos::containing(section);
        server.load(pos);
        for _ in 0..500 {
            let brick = Brick {
                kind: brickstead_common::shape::BrickKind {
                    shape: server.reg.by_name("brick_1x1").unwrap(),
                    colour: [c::RED, c::WHITE, c::DARK_GREY, c::GREEN][up_to(4) as usize],
                },
                pos: section + I64Vec3::new(up_to(64) * 10, up_to(150) * 4, up_to(64) * 10),
                orient: Orientation::IDENTITY,
                flags: Default::default(),
                state: 0,
            };
            let _ = server.world.place(&server.reg, brick);
        }
        server.touched(pos);
    }
    for _ in 0..30 {
        server.tick();
    }
    server.save();
    drop(server);
    let at = (town.floor + I64Vec3::new(town.span / 2, 100, town.span / 2)).as_dvec3();
    for (mbit, ms) in [(2.0, 25), (5.0, 25), (100.0, 50), (50.0, 100)] {
        let mut server = Server::new(2, Some(saves()));
        server.work_ahead();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let door = Door::new(
            auth::Identity::generate(),
            Some(Accept::Keys),
            ServerStatus::default(),
        );
        let door = Arc::new(door);
        let listener = rt
            .block_on(async {
                let here = "127.0.0.1:0".parse().unwrap();
                Listener::bind(here, net::self_signed().unwrap(), door.clone())
            })
            .map(Arc::new)
            .unwrap();
        let (connect, requests) = mpsc::channel();
        rt.spawn(listener.clone().run(connect));
        let (port, _held) = line(
            listener.local_addr().port(),
            mbit * 1e6 / 8.0,
            Duration::from_millis(ms),
        );
        let target = Target {
            url: format!("https://127.0.0.1:{port}"),
            key: Some(door.identity.public()),
            cert: None,
        };
        let login = Login {
            identity: auth::Identity::generate(),
            name: "Slow".into(),
            hub: None,
            account: None,
            password: None,
        };
        let joining = rt.spawn(async move { net::connect(&target, &login).await });
        let tick = |server: &mut Server| {
            while let Ok(r) = requests.try_recv() {
                server.admit(r);
            }
            let began = Instant::now();
            server.tick();
            std::thread::sleep(Duration::from_millis(33).saturating_sub(began.elapsed()));
        };
        while !joining.is_finished() {
            tick(&mut server);
        }
        let Joined { end, .. } = rt.block_on(joining).unwrap().unwrap();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        })
        .unwrap();
        end.send(ClientMsg::Position(at)).unwrap();
        let since = Instant::now();
        let (mut asked, mut waits, mut bytes, mut arrived) = (None, Vec::new(), 0, Vec::new());
        let mut seq = 0;
        while since.elapsed() < Duration::from_secs(30) {
            tick(&mut server);
            while let Ok(Some(m)) = end.try_recv() {
                let land = protocol::Weigh::land(&m);
                if land > 0 {
                    bytes += land;
                    arrived.push((since.elapsed().as_secs_f64(), land));
                }
                if matches!(m, ServerMsg::Rejected { .. })
                    && let Some(at) = asked.take()
                {
                    waits.push((
                        since.elapsed().as_secs_f64(),
                        Instant::elapsed(&at).as_secs_f64(),
                    ));
                }
            }
            if asked.is_none() && since.elapsed().as_secs_f64() > 0.3 {
                seq += 1;
                asked = Some(Instant::now());
                // (Up in the air.)
                let brick = WireBrick {
                    shape: server.reg.by_name("brick_2x4").unwrap().0,
                    colour: 0,
                    pos: [at.x as i64 / 10 * 10, at.y as i64 / 4 * 4 + 100, 0],
                    orient: 0,
                    state: 0,
                };
                end.send(ClientMsg::Edit(seq, EditOp::Place(brick)))
                    .unwrap();
            }
        }
        // By when nine tenths of it were there.
        let most = (arrived.iter()).scan(0, |sum, &(t, n)| {
            *sum += n;
            Some((t, *sum))
        });
        let most = most
            .skip_while(|m| m.1 * 10 < bytes * 9)
            .map(|m| m.0)
            .next();
        let most = most.expect("some land");
        let meanwhile = || waits.iter().filter(|w| w.0 - w.1 < most).map(|w| w.1);
        // For who asks at any moment, not each that was asked: while one takes
        // long no other is.
        let mean = meanwhile().map(|w| w * w).sum::<f64>() / meanwhile().sum::<f64>();
        println!(
            "{mbit} Mbit/s, {ms} ms each way: 90% of {} kB of land after {most:.1} s; answers \
             meanwhile after {mean:.2} s, at most {:.2} s",
            bytes / 1000,
            meanwhile().fold(0.0, f64::max),
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}
