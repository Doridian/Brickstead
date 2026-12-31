//! Load for a dedicated server: players that join, fly about, look round
//! and build, to see how many it keeps up with (it warns when it can't).
//!
//! cargo run --release -p brickstead-server --example bots -- URL [players] [seconds] [deep|far|meek]
//!
//! With `deep` they're spread through the hard rock over hell instead, each
//! digging its own shaft down, two bricks a second (the world has to be a
//! creative one; with a pick that rock takes four seconds a brick).
//!
//! With `far` they stand about on the land in fives, each five where it's
//! more dangerous (docs/progression.md §1), turning round slowly, hitting
//! what foe they can reach (not with `meek`) and getting up again when they
//! die; it says what they met. (In survival nobody gets there at once: have
//! the world creative as they join, and say `/rule mode survival` in the
//! server's console then.)
//!
//! It must let in as many (`max_players`) without accounts, and this many
//! from one address.

use std::time::{Duration, Instant};

use anyhow::Context;
use brickstead_common::auth::Identity;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::protocol::{ClientMsg, EditOp, ServerMsg, WireBrick};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::{Brick, World};
use brickstead_server::net::{self, Joined, Login, Target};
use brickstead_worldgen::{GEN_VERSION, WorldGen};
use glam::{DVec3, I64Vec3};

/// Units a second: a brisk flight.
const SPEED: f64 = 600.0;

/// One that stands about where it's dangerous: the foes it knows of, how
/// many there have been, how often it was hurt, and how often it died.
#[derive(Default)]
struct Stander {
    danger: u8,
    foes: Vec<u16>,
    met: std::collections::BTreeMap<String, usize>,
    halves: u8,
    lost: u32,
    died: u32,
    beaten: u32,
}

impl Stander {
    /// Somewhere on land, out along `heading` till it's `danger`, and the
    /// `n`th of those who are there.
    fn place(seed: u64, reg: &ShapeRegistry, heading: f64, danger: u8, n: usize) -> DVec3 {
        let wg = WorldGen::new(seed, reg);
        let ahead = DVec3::new(heading.cos(), 0.0, heading.sin());
        for k in 1..4000 {
            let p = ahead * 500.0 * k as f64;
            let up = brickstead_worldgen::biome::land_height(seed, p.x, p.z);
            if up > 80.0 && brickstead_worldgen::danger::danger(seed, p) == danger {
                let at = p + DVec3::new(60.0 * n as f64, 0.0, 0.0);
                let up = wg.surface_height(at.x as i64, at.z as i64);
                return at.with_y(up as f64 + 60.0);
            }
        }
        DVec3::ZERO
    }

    fn told(&mut self, msg: &ServerMsg) {
        match msg {
            ServerMsg::Animals(news) => {
                self.foes.retain(|id| !news.gone.contains(id));
                for i in news.here.iter().filter(|i| i.species.hostile()) {
                    if !self.foes.contains(&i.id) {
                        self.foes.push(i.id);
                        let called = i.species.graded(i.variant, i.grade);
                        *self.met.entry(called).or_default() += 1;
                    }
                }
            }
            ServerMsg::Health(halves, _) => {
                self.lost += self.halves.saturating_sub(*halves) as u32;
                self.died += (*halves == 0 && self.halves > 0) as u32;
                self.halves = *halves;
            }
            ServerMsg::Chat(line) if line.starts_with("you beat") => self.beaten += 1,
            _ => {}
        }
    }
}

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
    stander: Option<Stander>,
    from: DVec3,
    heading: f64,
    edits: u32,
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let url = args.next().context("whose server? https://host:port")?;
    let players: usize = args.next().map_or(Ok(20), |n| n.parse())?;
    let secs: u64 = args.next().map_or(Ok(30), |n| n.parse())?;
    let how = args.next();
    let deep = how.as_deref() == Some("deep");
    let meek = how.as_deref() == Some("meek");
    let far = meek || how.as_deref() == Some("far");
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
            password: None,
        };
        let joined = rt.block_on(net::connect(&target, &login))?;
        joined.end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: Default::default(),
        })?;
        bots.push(Bot {
            joined,
            digger: None,
            stander: None,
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
                if let Some(s) = &mut b.stander {
                    s.told(&msg);
                }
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
                    ServerMsg::Welcome { seed, .. } if far => {
                        let danger = 1 + (i / 5 % 5) as u8;
                        let heading = (i / 5) as f64 * 2.399963;
                        b.from = Stander::place(seed, &reg, heading, danger, i % 5);
                        b.stander = Some(Stander {
                            danger,
                            halves: brickstead_common::survival::health::MOST,
                            ..Default::default()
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
            if let Some(s) = &mut b.stander {
                b.joined.end.send(ClientMsg::Position(b.from))?;
                let yaw = (t * 0.4 + i as f64) as f32 % 6.0;
                b.joined.end.send(ClientMsg::Look { yaw, pitch: 0.0 })?;
                if (beat + i as u64).is_multiple_of(5) {
                    if s.halves == 0 {
                        b.joined.end.send(ClientMsg::Rise)?;
                    }
                    // (The server says which are near enough.)
                    for &id in s.foes.iter().filter(|_| !meek) {
                        b.joined.end.send(ClientMsg::HitFoe(id))?;
                    }
                }
                continue;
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
                let stud = brickstead_common::lattice::UNITS_PER_STUD as i64;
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
    for danger in 1..=brickstead_worldgen::danger::MOST {
        let there =
            || (bots.iter().filter_map(|b| b.stander.as_ref())).filter(|s| s.danger == danger);
        let (n, sum) = (there().count(), |f: fn(&Stander) -> u32| {
            there().map(f).sum::<u32>()
        });
        if n > 0 {
            let most = there().max_by_key(|s| s.met.values().sum::<usize>());
            println!(
                "danger {danger}: {n} players, {} hearts lost, {} died, {} foes beaten; one met {:?}",
                sum(|s| s.lost) / 2,
                sum(|s| s.died),
                sum(|s| s.beaten),
                most.map(|s| &s.met).into_iter().collect::<Vec<_>>(),
            );
        }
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
