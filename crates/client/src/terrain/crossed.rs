//! Players building in one place at once, at random and with the network
//! slow: they all end up with the same world, and with the one that
//! somebody who comes later gets. So does who comes in the middle of it.

use std::collections::BTreeSet;

use brickstead_common::cable;
use brickstead_common::orientation::Orientation;
use brickstead_common::power;
use brickstead_common::protocol::ClientEnd;
use brickstead_common::rules::{Crashes, Rules};
use brickstead_server::Server;
use web_time::Instant;

use super::*;

const KINDS: [cable::CableKind; 5] = [
    cable::CableKind::Fiber,
    cable::CableKind::Wire,
    cable::CableKind::Belt,
    cable::CableKind::Rope,
    cable::CableKind::Hose,
];

/// Random numbers, the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % n
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.roll(all.len())])
    }

    fn within(&mut self, r: i64) -> i64 {
        self.roll(2 * r as usize + 1) as i64 - r
    }
}

struct Player {
    end: ClientEnd,
    t: Terrain,
    eye: DVec3,
    seq: u32,
    done: Vec<EditOp>,
    /// On their way, and the tick they arrive in.
    out: VecDeque<(u32, ClientMsg)>,
    came: VecDeque<(u32, ServerMsg)>,
    /// How often they had to be sent land again.
    resent: usize,
}

impl Player {
    fn join(server: &mut Server, id: u8, eye: DVec3) -> Self {
        let end = server.connect();
        let hello = ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [id; 16],
        };
        end.send(hello).unwrap();
        end.send(ClientMsg::Reach(3)).unwrap();
        end.send(ClientMsg::Position(eye)).unwrap();
        Self {
            end,
            t: Terrain::new(1),
            eye,
            seq: 0,
            done: Vec::new(),
            out: VecDeque::new(),
            came: VecDeque::new(),
            resent: 0,
        }
    }

    /// Everything up to `tick` arrives; what's said takes `late` ticks.
    fn step(&mut self, tick: u32, late: u32) {
        // (Or water that has stopped trickling would be kept for ever.)
        self.t.clock = f64::from(tick) / 30.0;
        while let Some(m) = self.end.try_recv().unwrap() {
            self.came.push_back((tick + late, m));
        }
        while self.came.front().is_some_and(|m| m.0 <= tick) {
            let (_, m) = self.came.pop_front().unwrap();
            self.t.handle(m, &mut |_| {});
        }
        self.t.update(self.eye, |_| {});
        for m in self.t.take_outbox() {
            self.resent += usize::from(matches!(m, ClientMsg::Resend { .. }));
            self.out.push_back((tick + late, m));
        }
        while self.out.front().is_some_and(|m| m.0 <= tick) {
            self.end.send(self.out.pop_front().unwrap().1).unwrap();
        }
    }

    /// Whether the land they were sent is all there (meshed or not).
    fn has_all(&self) -> bool {
        !self.t.columns.is_empty() && self.t.incoming.is_empty() && self.t.loading.is_empty()
    }

    fn edit(&mut self, at: u32, op: EditOp) -> bool {
        self.seq += 1;
        let made = self.t.predict(self.seq, op);
        if made {
            self.out.push_back((at, ClientMsg::Edit(self.seq, op)));
        }
        made
    }

    fn built(&self, round: WorldBox) -> Vec<Brick> {
        let mut out = Vec::new();
        self.t.world.query(&self.t.ctx.reg, round, |_, b| {
            if !b
                .flags
                .contains(brickstead_common::section::BrickFlags::NATURAL)
            {
                out.push(b);
            }
        });
        out.sort_by_key(|b| (b.pos.to_array(), b.kind.shape.0));
        out
    }

    /// Do something, at random, round about `round`.
    fn act(&mut self, dice: &mut Dice, at: u32, round: WorldBox) {
        let ctx = self.t.ctx.clone();
        let reg = &ctx.reg;
        let built = self.built(round);
        match dice.roll(20) {
            0..=9 => {
                for _ in 0..40 {
                    let on = match dice.of(&built).filter(|_| dice.roll(4) > 0) {
                        Some(b) => b.pos,
                        None => {
                            let size = round.max - round.min;
                            let x = round.min.x + dice.roll(size.x as usize) as i64;
                            let z = round.min.z + dice.roll(size.z as usize) as i64;
                            let down = DVec3::new(x as f64, round.max.y as f64, z as f64);
                            let hit = self.t.raycast(down, DVec3::NEG_Y, 4000.0);
                            let Some((.., far)) = hit else { continue };
                            I64Vec3::new(x, round.max.y - far.round() as i64, z)
                        }
                    };
                    let by = I64Vec3::new(dice.within(4), dice.within(3), dice.within(4));
                    let grid = I64Vec3::new(10, 4, 10);
                    let w = WireBrick {
                        shape: dice.roll(reg.len()) as u16,
                        colour: dice.roll(12) as u16,
                        pos: ((on.div_euclid(grid) + by) * grid).to_array(),
                        orient: match dice.roll(3) {
                            0 => dice.roll(24) as u8,
                            _ => Orientation::yaw(dice.roll(4) as u8).index(),
                        },
                        state: 0,
                    };
                    let Some(b) = w.brick(reg) else { continue };
                    let op = EditOp::Place(WireBrick::new(&b));
                    if self.t.can_place(&b) && self.edit(at, op) {
                        self.done.push(op);
                        return;
                    }
                }
            }
            10..=12 => {
                if let Some(b) = dice.of(&built) {
                    let op = EditOp::Remove(WireBrick::new(&b));
                    if self.edit(at, op) {
                        self.done.push(op);
                    }
                }
            }
            13 | 14 => {
                if let Some(op) = self.done.pop() {
                    self.edit(at, op.inverse());
                }
            }
            15 | 16 => {
                let ends: Vec<_> = (built.iter())
                    .flat_map(|b| KINDS.map(|k| (k, cable::exits_of(reg, b, k))))
                    .flat_map(|(k, at)| at.unwrap_or_default().into_iter().map(move |e| (e, k)))
                    .collect();
                for _ in 0..100 {
                    let (Some(a), Some(b)) = (dice.of(&ends), dice.of(&ends)) else {
                        return;
                    };
                    let c = cable::Cable::new(a.0, b.0, a.1, brickstead_common::colour::RED);
                    if a.1 == b.1 && c.valid() && self.edit(at, EditOp::Cable(c)) {
                        self.done.push(EditOp::Cable(c));
                        return;
                    }
                }
            }
            17 => {
                let flips = |b: &&Brick| power::toggled(reg, b.kind.shape).is_some();
                let all: Vec<_> = built.iter().filter(flips).copied().collect();
                if let Some(b) = dice.of(&all) {
                    self.out
                        .push_back((at, ClientMsg::Toggle(WireBrick::new(&b))));
                }
            }
            _ => {
                let mut ids: Vec<u32> = self.t.constructs.keys().copied().collect();
                ids.sort_unstable();
                if let Some(id) = dice.of(&ids) {
                    self.out.push_back((at, ClientMsg::Settle { id }));
                }
            }
        }
    }

    /// All there is to compare, by what it's of.
    fn has(&self, round: WorldBox) -> [BTreeSet<String>; 6] {
        let t = &self.t;
        let bricks = |w: &World, near: &dyn Fn(SectionPos) -> bool| {
            let mut out = BTreeSet::new();
            for (p, s) in w.sections().filter(|(p, _)| near(*p)) {
                let o = p.origin();
                for (_, b) in s.iter() {
                    out.insert(format!(
                        "{:?} at {} {:?} {}",
                        b.kind,
                        o + b.pos.get().as_i64vec3(),
                        b.orient,
                        b.state
                    ));
                }
                out.extend(s.cables().iter().map(|c| format!("{:?}", c.world(p))));
            }
            out
        };
        let s = SECTION_SIZE as i64;
        let (lo, hi) = (round.min.div_euclid(I64Vec3::splat(s)), round.max / s);
        let near = |p: SectionPos| {
            let p = p.0.as_i64vec3();
            p.cmpge(lo - 1).all() && p.cmple(hi + 1).all()
        };
        let (mut water, mut versions) = (BTreeSet::new(), BTreeSet::new());
        for (p, s) in t.world.sections().filter(|(p, _)| near(*p)) {
            versions.insert(format!("{p:?} version {}", s.version()));
            for i in 0..64 * 64 {
                // (Not how high it is, or in how many spans: each holds that
                // steady against what they had, `water::steady`.)
                for s in s.water().column(i % 64, i / 64) {
                    water.insert(format!("{p:?} {i} {:?}", s.fluid));
                }
            }
        }
        let there: Set<_> = (self.built(round).iter())
            .filter(|b| t.power.roles().is_battery(b.kind.shape))
            .map(|b| b.pos)
            .collect();
        let loose = (t.constructs.iter())
            .map(|(id, c)| {
                let ropes = &c.ropes;
                let mut said: Vec<String> = (c.said.lit.iter().map(|p| format!("lit {p:?}")))
                    .chain(c.said.levels.iter().map(|p| format!("battery {p:?}")))
                    .chain(c.said.looks.iter().map(|p| format!("looks {p:?}")))
                    .collect();
                said.sort_unstable();
                format!(
                    "{id} {:?} at {:.2} turned {:.3} {:?} {ropes:?} {said:?}",
                    c.centre,
                    c.offset,
                    c.rot,
                    bricks(&c.world, &|_| true)
                )
            })
            .collect();
        let spins = t.spins.iter().map(|(p, w)| format!("{p} {w}")).collect();
        [
            bricks(&t.world, &near),
            versions,
            loose,
            spins,
            t.power.told(|p| there.contains(&p)),
            water,
        ]
    }
}

/// Some 1600 bricks on a post near `mid`, as `p` sees the land: the
/// post's lowest first, by which all of it hangs.
fn great_building(p: &Player, mid: I64Vec3) -> Vec<Brick> {
    let ctx = p.t.ctx.clone();
    let brick = |pos: I64Vec3| {
        let w = WireBrick {
            shape: ctx.reg.by_name("brick_2x4").expect("there is one").0,
            colour: 1,
            pos: pos.to_array(),
            orient: 0,
            state: 0,
        };
        w.brick(&ctx.reg).expect("a brick")
    };
    let spots = (-12..12).flat_map(|z| (-12..12).map(move |x| (x, z)));
    let foot = (spots.map(|(x, z)| mid + I64Vec3::new(10 * x, 0, 10 * z)))
        .filter_map(|at| {
            let from = DVec3::new(at.x as f64 + 5.0, p.eye.y, at.z as f64 + 5.0);
            let (.., far) = p.t.raycast(from, DVec3::NEG_Y, 4000.0)?;
            let top = (from.y - far).round() as i64;
            Some(I64Vec3::new(at.x, top, at.z))
        })
        .find(|&at| p.t.can_place(&brick(at)))
        .expect("somewhere to stand");
    let up = |k: i64| foot + I64Vec3::Y * 12 * k;
    let mut all: Vec<Brick> = (0..12).map(|k| brick(up(k))).collect();
    for k in 0..16 {
        let across = (-5..5).flat_map(|x| (-5..5).map(move |z| (x, z)));
        all.extend(across.map(|(x, z)| {
            let (dx, dz) = (20 * x + 10 * (k % 2), 40 * z + 20 * (k % 2));
            brick(up(12 + k) + I64Vec3::new(dx, 0, dz))
        }));
    }
    all
}

/// What happens beside building.
#[derive(Clone, Copy, Default)]
struct Besides {
    /// A third player comes halfway through, and builds too.
    joining: bool,
    /// What falls breaks, and breaks what it falls on.
    rough: bool,
    /// A great building comes down as the third player joins.
    collapse: bool,
}

/// `rounds` of it at `at` (its height the ground's), with the dice at `seed`.
fn build_together(seed: u64, at: (i64, i64), rounds: u32, besides: Besides) {
    let mut dice = Dice(seed);
    let mut server = Server::new(1, None);
    if besides.rough {
        server.set_rules(Rules {
            breaking: true,
            crashes: Crashes::Everything,
            ..Rules::default()
        });
    }
    let ground =
        brickstead_worldgen::WorldGen::new(1, &ShapeRegistry::builtin()).surface_height(at.0, at.1);
    let mid = I64Vec3::new(at.0, ground, at.1);
    let round = WorldBox {
        min: mid - I64Vec3::new(150, 100, 150),
        max: mid + I64Vec3::new(150, 300, 150),
    };
    let eye = mid.as_dvec3() + DVec3::Y * 350.0;
    let mut all = vec![
        Player::join(&mut server, 1, eye),
        Player::join(&mut server, 2, eye),
    ];
    let mut tick = 0;
    let start = Instant::now();
    let settle = |server: &mut Server, all: &mut Vec<Player>, tick: &mut u32| {
        let mut quiet = 0;
        while quiet < 20 {
            *tick += 1;
            server.tick();
            let mut still = true;
            for p in all.iter_mut() {
                p.step(*tick, 0);
                still &= p.has_all() && p.came.is_empty() && p.out.is_empty();
            }
            quiet = if still { quiet + 1 } else { 0 };
            assert!(start.elapsed() < Duration::from_secs(600), "stuck");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    settle(&mut server, &mut all, &mut tick);
    let mut post = None;
    if besides.collapse {
        let mut left = great_building(&all[0], mid);
        post = Some(EditOp::Place(WireBrick::new(&left[0])));
        let before = left.len();
        while !left.is_empty() {
            // (Each has to hold on to one that's there.)
            let p = &mut all[0];
            let mut most = 50;
            left.retain(|b| {
                let op = EditOp::Place(WireBrick::new(b));
                let made = most > 0 && p.t.can_place(b) && p.edit(tick, op);
                most -= usize::from(made);
                !made
            });
            if most == 50 {
                // (A hill may be in the way of a few.)
                assert!(left.len() * 20 < before, "{} don't fit", left.len());
                break;
            }
            tick += 1;
            server.tick();
            all.iter_mut().for_each(|p| p.step(tick, 0));
        }
        settle(&mut server, &mut all, &mut tick);
        assert_eq!(all[0].t.dropped, 0, "all of it stands");
    }
    for round_no in 0..rounds {
        if round_no == rounds / 2 {
            if let Some(post) = post {
                all[0].edit(tick + 1, post.inverse());
            }
            if besides.joining {
                all.push(Player::join(&mut server, 3, eye));
            }
        }
        tick += 1;
        server.tick();
        for p in &mut all {
            let late = 1 + dice.roll(4) as u32;
            // (In order, whatever takes longer.)
            let from = |q: Option<u32>| q.map_or(0, |t| t.saturating_sub(tick));
            let late = late.max(from(p.came.back().map(|m| m.0)));
            let late = late.max(from(p.out.back().map(|m| m.0)));
            if dice.roll(2) == 0 {
                p.act(&mut dice, tick + late, round);
            }
            p.step(tick, late);
        }
    }
    settle(&mut server, &mut all, &mut tick);
    all.push(Player::join(&mut server, 4, eye));
    settle(&mut server, &mut all, &mut tick);
    let whats = ["bricks", "sections", "constructs", "turning", "looks"];
    let has: Vec<_> = all.iter().map(|p| p.has(round)).collect();
    println!(
        "seed {seed} at {at:?}: {:?}, resent {:?}, dropped {:?}",
        has[0].each_ref().map(|h| h.len()),
        all.iter().map(|p| p.resent).collect::<Vec<_>>(),
        all.iter().map(|p| p.t.dropped).collect::<Vec<_>>()
    );
    for (i, p) in all.iter().enumerate() {
        assert!(p.t.predictions.is_empty(), "{i} waits for an answer");
        for (k, what) in whats.iter().enumerate() {
            let (a, b) = (&has[has.len() - 1][k], &has[i][k]);
            let more: Vec<_> = b.difference(a).take(6).collect();
            let less: Vec<_> = a.difference(b).take(6).collect();
            assert!(
                more.is_empty() && less.is_empty(),
                "seed {seed}: {i} has {what} {more:#?}, who came later {less:#?}"
            );
        }
        assert_eq!(p.resent, 0, "seed {seed}: {i} lost track");
    }
    // What's wet goes on changing where a spring runs, and who has seen it
    // trickle keeps it a while: only what differs each time one looks is wrong.
    let mut wrong: Vec<Option<BTreeSet<String>>> = vec![None; all.len()];
    for _ in 0..6 {
        for _ in 0..60 {
            tick += 1;
            server.tick();
            all.iter_mut().for_each(|p| p.step(tick, 0));
        }
        let wet: Vec<_> = all.iter().map(|p| p.has(round)[5].clone()).collect();
        for (wrong, sees) in wrong.iter_mut().zip(&wet) {
            let mut differs: BTreeSet<_> = sees
                .symmetric_difference(&wet[wet.len() - 1])
                .cloned()
                .collect();
            if let Some(before) = wrong {
                differs.retain(|d| before.contains(d));
            }
            *wrong = Some(differs);
        }
    }
    for (i, wrong) in wrong.iter().flatten().enumerate() {
        let some: Vec<_> = wrong.iter().take(6).collect();
        assert!(
            some.is_empty(),
            "seed {seed}: {i} has other water: {some:#?}"
        );
    }
}

/// At a corner of sections, far out where numbers are negative.
#[test]
fn builders_in_each_others_way_end_up_with_the_same_world() {
    let far = -640 * 1600;
    build_together(7, (far, far), 400, Besides::default());
}

/// With `SEED` that one only: some five minutes in release on five cores,
/// and far longer in a debug build.
#[test]
#[ignore = "takes long"]
fn many_builders_end_up_with_the_same_world() {
    let from = std::env::var("SEED").ok().and_then(|s| s.parse().ok());
    let mut failed = Vec::new();
    for seed in from.map_or(1..21, |s| s..s + 1) {
        let besides = Besides {
            joining: true,
            rough: seed % 2 == 0,
            collapse: seed % 3 == 0,
        };
        std::thread::scope(|s| {
            let places = [(0, 0), (-640 * 1600, 640 * 3), (640 * 900, -640 * 2)];
            let runs = places.map(|at| {
                let run = s.spawn(move || build_together(seed, at, 1500, besides));
                (at, run)
            });
            for (at, run) in runs {
                if run.join().is_err() {
                    failed.push((seed, at));
                }
            }
        });
    }
    assert!(failed.is_empty(), "{failed:?}");
}
