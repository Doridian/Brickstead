//! Load for a dedicated server: players that join, fly about, look round
//! and build, to see how many it keeps up with (it warns when it can't).
//!
//! cargo run --release -p superbrick-server --example bots -- URL [players] [seconds] [deep]
//!
//! With `deep` they're spread through the hard rock over hell instead, each
//! digging its own shaft down, two bricks a second (the world has to be a
//! creative one; with a pick that rock takes four seconds a brick).
//!
//! It must let in as many (`max_players`) without accounts, and this many
//! from one address.

use std::time::{Duration, Instant};

use anyhow::Context;
use glam::{DVec3, I64Vec3};
use superbrick_common::auth::Identity;
use superbrick_common::lattice::{SectionPos, WorldBox};
use superbrick_common::protocol::{ClientMsg, EditOp, ServerMsg, WireBrick};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::{Brick, World};
use superbrick_server::net::{self, Joined, Login, Target};
use superbrick_worldgen::{GEN_VERSION, WorldGen};

/// Units a second: a brisk flight.
const SPEED: f64 = 600.0;

/// One that digs: what it knows of the world, as a client does.
struct Digger {
    wg: WorldGen,
    world: World,
    made: std::collections::HashSet<SectionPos>,
}

impl Digger {
    /// The highest brick in the way of a shaft a person wide, down to a bit
    /// under `eye`.
    fn next(&mut self, reg: &ShapeRegistry, eye: DVec3) -> anyhow::Result<Option<Brick>> {
        let at = eye.floor().as_i64vec3();
        let way = WorldBox {
            min: at - I64Vec3::new(20, 80, 20),
            max: at + I64Vec3::new(20, 10, 20),
        };
        // (A brick may be of the section before.)
        let (lo, hi) = (
            SectionPos::containing(way.min - 80),
            SectionPos::containing(way.max),
        );
        for x in lo.0.x..=hi.0.x {
            for (y, z) in (lo.0.y..=hi.0.y).flat_map(|y| (lo.0.z..=hi.0.z).map(move |z| (y, z))) {
                let pos = SectionPos(glam::IVec3::new(x, y, z));
                if !self.made.insert(pos) {
                    continue;
                }
                for (_, b) in self.wg.generate(reg, pos).iter() {
                    let b = Brick {
                        kind: b.kind,
                        pos: pos.origin() + b.pos.get().as_i64vec3(),
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    };
                    self.world.place(reg, b).ok().context("it doesn't fit")?;
                }
            }
        }
        let mut found: Option<(_, Brick)> = None;
        self.world.query(reg, way, |r, b| {
            if found.as_ref().is_none_or(|f| f.1.pos.y < b.pos.y) {
                found = Some((r, b));
            }
        });
        Ok(found.map(|(r, b)| {
            self.world.remove(reg, r);
            b
        }))
    }
}

struct Bot {
    joined: Joined,
    digger: Option<Digger>,
    from: DVec3,
    heading: f64,
    edits: u32,
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let url = args.next().context("whose server? https://host:port")?;
    let players: usize = args.next().map_or(Ok(20), |n| n.parse())?;
    let secs: u64 = args.next().map_or(Ok(30), |n| n.parse())?;
    let deep = args.next().is_some_and(|a| a == "deep");
    let rt = tokio::runtime::Runtime::new()?;
    let reg = ShapeRegistry::builtin();
    let brick = reg.by_name("brick_2x4").context("no brick to build with")?;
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
            hub: None,
            account: None,
        };
        let joined = rt.block_on(net::connect(&target, &login))?;
        joined.end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })?;
        bots.push(Bot {
            joined,
            digger: None,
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
                    ServerMsg::Welcome { seed, .. } if deep => {
                        // From just under the ground to just over hell.
                        let down = (i as f64 + 0.5) / players as f64;
                        let out = 3000.0 + 900.0 * i as f64;
                        b.from = DVec3::new(
                            out * b.heading.cos(),
                            -4500.0 - 41_000.0 * down,
                            out * b.heading.sin(),
                        );
                        b.digger = Some(Digger {
                            wg: WorldGen::new(seed, &reg),
                            world: World::new(),
                            made: Default::default(),
                        });
                    }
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
            if let Some(d) = &mut b.digger {
                b.joined.end.send(ClientMsg::Position(b.from))?;
                // (A brick at a time, once the last one's gone; and like
                // anybody they first look round them where they've come to.)
                let turn = (beat + i as u64).is_multiple_of(5);
                if asked[i].is_none() && turn && t > 8.0 {
                    match d.next(&reg, b.from)? {
                        Some(next) => {
                            b.edits += 1;
                            asked[i] = Some(Instant::now());
                            let op = EditOp::Remove(WireBrick::new(&next));
                            b.joined.end.send(ClientMsg::Edit(b.edits, op))?;
                        }
                        None => b.from.y -= 24.0,
                    }
                }
                continue;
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
        "{messages} messages, {sections} sections; edits: {placed} done, {refused} refused, \
         answered in {:.1} ms (99%: {:.1} ms)",
        at(0.5).unwrap_or_default(),
        at(0.99).unwrap_or_default(),
    );
    Ok(())
}
