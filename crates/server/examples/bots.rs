//! Load for a dedicated server: players that join, fly about, look round
//! and build, to see how many it keeps up with (it warns when it can't).
//!
//! cargo run --release -p superbrick-server --example bots -- URL [players] [seconds]
//!
//! It must let in as many (`max_players`) without accounts, and this many
//! from one address.

use std::time::{Duration, Instant};

use anyhow::Context;
use glam::DVec3;
use superbrick_common::auth::Identity;
use superbrick_common::protocol::{ClientMsg, EditOp, ServerMsg, WireBrick};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::worldgen::GEN_VERSION;
use superbrick_server::net::{self, Joined, Login, Target};

/// Units a second: a brisk flight.
const SPEED: f64 = 600.0;

struct Bot {
    joined: Joined,
    from: DVec3,
    heading: f64,
    edits: u32,
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let url = args.next().context("whose server? https://host:port")?;
    let players: usize = args.next().map_or(Ok(20), |n| n.parse())?;
    let secs: u64 = args.next().map_or(Ok(30), |n| n.parse())?;
    let rt = tokio::runtime::Runtime::new()?;
    let brick = ShapeRegistry::builtin()
        .by_name("brick_2x4")
        .context("no brick to build with")?;
    let target = Target {
        url,
        key: None,
        cert: None,
    };
    let mut bots = Vec::new();
    for n in 0..players {
        let login = Login {
            identity: Identity::generate(),
            name: format!("Bot_{n}"),
            master: None,
            account: None,
        };
        let joined = rt.block_on(net::connect(&target, &login))?;
        joined.end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })?;
        bots.push(Bot {
            joined,
            from: DVec3::ZERO,
            heading: n as f64 * 2.399963,
            edits: 0,
        });
    }
    println!("{players} joined");
    let (mut sections, mut messages, mut placed, mut refused) = (0u64, 0u64, 0u64, 0u64);
    // How long the server took to answer an edit, in milliseconds.
    let mut waits: Vec<f64> = Vec::new();
    let mut asked = vec![None; players];
    let start = Instant::now();
    let mut beat = 0u64;
    while start.elapsed() < Duration::from_secs(secs) {
        let t = start.elapsed().as_secs_f64();
        for (i, b) in bots.iter_mut().enumerate() {
            while let Some(msg) = b.joined.end.try_recv()? {
                messages += 1;
                match msg {
                    ServerMsg::Welcome { spawn, .. } => b.from = spawn,
                    ServerMsg::Section { .. } => sections += 1,
                    ServerMsg::Edit { seq: Some(_), .. } | ServerMsg::Rejected { .. } => {
                        if matches!(msg, ServerMsg::Rejected { .. }) {
                            refused += 1;
                        } else {
                            placed += 1;
                        }
                        if let Some(at) = asked[i].take() {
                            let wait: Duration = Instant::elapsed(&at);
                            waits.push(wait.as_secs_f64() * 1e3);
                        }
                    }
                    _ => {}
                }
            }
            let ahead = DVec3::new(b.heading.cos(), 0.0, b.heading.sin());
            let at = b.from + ahead * SPEED * t;
            b.joined.end.send(ClientMsg::Position(at))?;
            b.joined.end.send(ClientMsg::Look {
                yaw: (t + i as f64) as f32 % 6.0,
                pitch: 0.0,
            })?;
            // Two bricks a second or so each, up in the air by them (which
            // the server has to look into, and refuses).
            if (beat + i as u64).is_multiple_of(5) && asked[i].is_none() {
                b.edits += 1;
                let p = at.floor().as_i64vec3();
                let stud = superbrick_common::lattice::UNITS_PER_STUD as i64;
                asked[i] = Some(Instant::now());
                b.joined.end.send(ClientMsg::Edit(
                    b.edits,
                    EditOp::Place(WireBrick {
                        shape: brick.0,
                        colour: 0,
                        pos: [
                            p.x.div_euclid(stud) * stud,
                            p.y.div_euclid(4) * 4,
                            p.z.div_euclid(stud) * stud,
                        ],
                        orient: 0,
                        state: 0,
                    }),
                ))?;
            }
        }
        beat += 1;
        std::thread::sleep(Duration::from_millis(100));
    }
    waits.sort_by(f64::total_cmp);
    let at = |p: f64| waits.get((waits.len() as f64 * p) as usize).copied();
    println!(
        "{messages} messages, {sections} sections; edits: {placed} placed, {refused} refused, \
         answered in {:.1} ms (99%: {:.1} ms)",
        at(0.5).unwrap_or_default(),
        at(0.99).unwrap_or_default(),
    );
    Ok(())
}
