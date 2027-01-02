use brickstead_common::protocol::{ClientMsg, Moved};
use brickstead_server::Server;
use web_time::Instant;

use super::*;

/// What each kind of job costs, on one thread, round the start of a few
/// worlds. Run with `cargo test --release -p brickstead-client --
/// --ignored --nocapture job_costs`.
#[test]
#[ignore]
fn job_costs() {
    const ROUND: i32 = 2;
    for seed in [1, 55] {
        let ctx = jobs::context(seed);
        let mut t = Terrain::with_context(ctx.clone());
        let round = |r: i32| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (x, z)));
        let took = |start: Instant, n: usize| {
            let all = start.elapsed().as_secs_f64() * 1000.0;
            format!("{n} in {all:.0} ms, {:.3} each", all / n.max(1) as f64)
        };
        let start = Instant::now();
        for (x, z) in round(ROUND + 1) {
            let (lo, hi) = ctx.wg.column_bounds(x, z);
            t.columns
                .insert(column(SectionPos(IVec3::new(x, hi, z))), hi);
            for y in lo..=hi {
                let pos = SectionPos(IVec3::new(x, y, z));
                let section = ctx.wg.generate(&ctx.reg, pos);
                let roof = light::roof(&ctx.reg, &section);
                t.roofs.insert(pos, roof);
                t.world.insert_section(pos, section);
            }
        }
        println!("seed {seed}\n  generate {}", took(start, t.roofs.len()));
        let near = |p: &SectionPos| p.0.x.abs().max(p.0.z.abs()) <= ROUND;
        let all: Vec<_> = (t.world.sections().map(|(p, _)| p)).filter(near).collect();
        // (The best of a few goes: others may be busy too.)
        let best = |what: &str, go: &mut dyn FnMut()| {
            let took = (0..7).map(|_| {
                let start = Instant::now();
                go();
                start.elapsed().as_secs_f64() * 1000.0
            });
            let ms = took.fold(f64::MAX, f64::min) / all.len() as f64;
            println!("  {what} {} in {ms:.2} ms each", all.len());
        };
        let mut size = [0; 2];
        best("mesh", &mut || {
            size = [0; 2];
            for &p in &all {
                let m = crate::mesh::mesh_section_with(&ctx.reg, &t.world, p, true);
                size[0] += m.quads.len();
                size[1] += m.studs.len();
            }
        });
        println!("    {} quads, {} studs", size[0], size[1]);
        best("light", &mut || {
            for &p in &all {
                let roofs = t.roofs_over(p);
                std::hint::black_box(light::light(&ctx.reg, &t.world, p, &roofs));
            }
        });
        for level in 1..=lod::MAX_LEVEL {
            let start = Instant::now();
            for (x, z) in round(2) {
                let layer = Layer::Ground;
                std::hint::black_box(lod::mesh(&ctx.wg, LodKey::new(layer, level, x, z), &[]));
            }
            println!("  lod {level}: {}", took(start, 25));
        }
    }
}

/// How long it takes from joining a world until all the land round the player
/// and far off stands, in singleplayer: what the job threads spent it on, and
/// how much memory all of it takes. Run like `job_costs`, by itself.
#[test]
#[ignore]
fn joining_costs() {
    let seed = std::env::var("BRICKSTEAD_SEED").map_or(1, |s| s.parse().unwrap());
    let mut server = Server::new(seed, None);
    server.work_ahead();
    let end = server.connect();
    let mut t = Terrain::new(seed);
    // (Where nobody starts, so the land is as it mostly is.)
    let cam = match std::env::var("BRICKSTEAD_CAMERA") {
        Ok(at) => {
            let at: Vec<f64> = at.split(',').map(|v| v.parse().unwrap()).collect();
            DVec3::new(at[0], at[1], at[2])
        }
        Err(_) => DVec3::new(20_000.0, 300.0, 9000.0),
    };
    let hello = ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    };
    end.send(hello).unwrap();
    let (mut meshes, mut bytes) = (0, 0);
    let mut on_event = |e| {
        if let TerrainEvent::Upload(_, m) = e {
            meshes += 1;
            bytes += m.quads.len() * 12 + m.studs.len() * 8 + m.free.len() * 20 + m.light.bytes();
        }
    };
    let start = Instant::now();
    let (mut idle_ticks, mut near, mut ticked) = (0, None, start);
    while idle_ticks < 100 {
        if ticked.elapsed() > Duration::from_millis(33) {
            ticked = Instant::now();
            end.send(ClientMsg::Position(cam)).unwrap();
            server.tick();
        }
        while let Some(msg) = end.try_recv().unwrap() {
            t.handle(msg, &mut on_event);
        }
        t.update(cam, &mut on_event);
        idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
        near = near.or_else(|| t.is_loaded().then(|| start.elapsed()));
        assert!(start.elapsed() < STUCK, "stuck");
        std::thread::sleep(Duration::from_millis(2));
    }
    let all = start.elapsed() - Duration::from_millis(200);
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let of = |what: &str| {
        let line = status.lines().find(|l| l.starts_with(what));
        line.map_or("?", |l| l[what.len()..].trim()).to_owned()
    };
    println!("seed {seed}: loaded after {near:.2?}, all there after {all:.2?}");
    println!("  {}", t.ctx.times.tell().unwrap_or_default());
    println!("  {meshes} meshes of {} MB", bytes >> 20);
    println!("  memory: {}, {} at most", of("VmRSS:"), of("VmHWM:"));
}

/// What meshing the sections of the backrooms' pools costs while the slides in
/// them run, on one thread, round nine places. Run like `job_costs`.
#[test]
#[ignore]
fn meshing_the_pools_costs() {
    let (mut wet, mut ms, mut quads, mut most) = (0, 0.0, 0, 0.0f64);
    for (x, z) in (0..9).map(|k| (k % 3, k / 3)) {
        let mut server = Server::new(192071750, None);
        let end = server.connect();
        let mut t = Terrain::new(192071750);
        let at = DVec3::new(x as f64, 0.0, z as f64) * 1900.0;
        let cam = DVec3::new(-2797.0, -28507.0, -4876.0) + at;
        let hello = ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [0; 16],
        };
        end.send(hello).unwrap();
        for _ in 0..900 {
            end.send(ClientMsg::Position(cam)).unwrap();
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut |_| {});
            }
            t.update(cam, &mut |_| {});
        }
        let near = |p: &SectionPos| (p.origin().as_dvec3() + 320.0 - cam).length() < 1400.0;
        let all: Vec<_> = (t.world.sections().map(|(p, _)| p)).filter(near).collect();
        for p in all {
            let took = (0..5).map(|_| {
                let start = Instant::now();
                let m = crate::mesh::mesh_section_with(&t.ctx.reg, &t.world, p, true);
                (start.elapsed().as_secs_f64() * 1000.0, m.quads.len())
            });
            let (best, n) = took.fold((f64::MAX, 0), |a, b| (a.0.min(b.0), b.1));
            (wet, ms, quads, most) = (wet + 1, ms + best, quads + n, most.max(best));
        }
    }
    println!(
        "{wet} sections, {:.2} ms each, {most:.2} at most, {} quads each",
        ms / wet as f64,
        quads / wet
    );
}

/// What a frame has to do when 200 bricks go at once, as when part of a
/// building falls. Run like `job_costs`.
#[test]
#[ignore]
fn a_fall_costs() {
    let ctx = jobs::context(1);
    let mut t = Terrain::with_context(ctx.clone());
    let (_, top) = ctx.wg.column_bounds(0, 0);
    for z in -1..=1 {
        for x in -1..=1 {
            let top = ctx.wg.column_bounds(x, z).1;
            t.columns.insert((Layer::Ground, IVec2::new(x, z)), top);
            for y in top - 4..=top {
                let pos = SectionPos(IVec3::new(x, y, z));
                let section = ctx.wg.generate(&ctx.reg, pos);
                t.roofs.insert(pos, light::roof(&ctx.reg, &section));
                t.world.insert_section(pos, section);
                t.known.insert(pos);
                t.meshed.insert(pos);
            }
        }
    }
    let pos = SectionPos(IVec3::new(0, top - 1, 0));
    let section = t.world.section(pos).unwrap();
    let bricks: Vec<_> = (section.iter().take(200))
        .map(|(_, b)| {
            let pos = pos.origin() + b.pos.get().as_i64vec3();
            WireBrick::new(&Brick {
                kind: b.kind,
                pos,
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            })
        })
        .collect();
    let from = section.version();
    let start = Instant::now();
    for (k, b) in bricks.iter().enumerate() {
        t.handle(
            ServerMsg::Edit {
                section: pos,
                from_version: from + k as u64,
                op: EditOp::Remove(*b),
                seq: None,
            },
            &mut |_| {},
        );
    }
    println!("{} edits in {:?}", bricks.len(), start.elapsed());
    assert_eq!(t.world.section(pos).unwrap().version(), from + 200);
    for n in [20, 200] {
        let start = Instant::now();
        let spawn = ServerMsg::ConstructSpawn {
            id: n as u32,
            bricks: bricks[..n].to_vec(),
            centre: bricks[0].pos,
            cables: Vec::new(),
        };
        t.handle(spawn, &mut |_| {});
        println!("a construct of {n} in {:?}", start.elapsed());
    }
}

/// Tests waiting longer than this on the world give up. (A busy CI
/// machine can take minutes over what takes seconds here.)
const STUCK: Duration = Duration::from_secs(600);

/// Each frame: when, and what it showed.
type Frames = Vec<(Instant, Vec<Shown>)>;

/// What a frame showed, for `bricks_are_never_drawn_twice_or_not_at_all`.
#[derive(Debug, PartialEq)]
enum Shown {
    Section(SectionPos),
    Construct(u32),
    Settle(u32),
    Gone(u32),
}

/// A tower cut through falls as a construct and lands on its stump:
/// the construct shows in the frame its section is shown without its
/// bricks, and on landing it glides into place, then goes in the frame
/// its section shows them back in. So its bricks never flicker.
#[test]
fn bricks_are_never_drawn_twice_or_not_at_all() {
    use brickstead_common::protocol::WireBrick;
    let mut server = Server::new(1, None);
    let end = server.connect();
    let mut t = Terrain::new(1);
    let ground = t.ctx.wg.surface_height(5, 5);
    let cam = DVec3::new(5.0, ground as f64 + 200.0, 5.0);
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    end.send(ClientMsg::Position(cam)).unwrap();
    let mut frames: Frames = Vec::new();
    // Run until idle (and while `more`), keeping what's shown.
    let run = |server: &mut Server,
               t: &mut Terrain,
               frames: &mut Frames,
               more: &dyn Fn(&Frames) -> bool| {
        let start = Instant::now();
        let mut idle = 0;
        while idle < 5 || more(frames) {
            let mut shown = Vec::new();
            let mut on = |e: TerrainEvent| match e {
                TerrainEvent::Upload(p, _) | TerrainEvent::Remove(p, _) => {
                    shown.push(Shown::Section(p))
                }
                TerrainEvent::Construct(id, ..) => shown.push(Shown::Construct(id)),
                TerrainEvent::ConstructSettle(id, ..) => shown.push(Shown::Settle(id)),
                TerrainEvent::ConstructGone(id) => shown.push(Shown::Gone(id)),
                _ => {}
            };
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on);
            }
            t.update(cam, &mut on);
            frames.push((Instant::now(), shown));
            idle = if t.is_idle() && t.holds.is_empty() {
                idle + 1
            } else {
                0
            };
            assert!(start.elapsed() < STUCK, "stuck");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    run(&mut server, &mut t, &mut frames, &|_: &Frames| false);
    // However slowly this meshes from here on, wait for it: what's shown
    // together is the point, not how soon. (Not before: the boats moored
    // here wait for sections deep down that never come.)
    t.hold_max = Duration::from_secs(60);
    let (_, _, dist) = t.raycast(cam, DVec3::NEG_Y, 1000.0).expect("ground");
    let top = (cam.y - dist).round() as i64;
    let reg = &t.ctx.reg;
    let brick = |k: i64| {
        WireBrick::new(&Brick {
            kind: brickstead_common::shape::BrickKind {
                shape: reg.by_name("brick_1x1").unwrap(),
                colour: brickstead_common::colour::RED,
            },
            pos: I64Vec3::new(0, top + 12 * k, 0),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        })
    };
    let tower: Vec<_> = (0..5).map(brick).collect();
    for (i, b) in tower.iter().enumerate() {
        end.send(ClientMsg::Edit(i as u32, EditOp::Place(*b)))
            .unwrap();
    }
    run(&mut server, &mut t, &mut frames, &|_: &Frames| false);
    // Cut from straight above: the three above fall onto the stump.
    let from = frames.len();
    end.send(ClientMsg::Edit(9, EditOp::Remove(tower[1])))
        .unwrap();
    // Fallen onto its stump and come to rest, it's set down (G).
    let falling = |f: &Frames| f.len() < from + 150;
    run(&mut server, &mut t, &mut frames, &falling);
    let id = frames[from..]
        .iter()
        .flat_map(|(_, s)| s)
        .find_map(|e| match e {
            Shown::Construct(id) => Some(*id),
            _ => None,
        })
        .expect("it fell");
    end.send(ClientMsg::Position(DVec3::new(
        5.0,
        top as f64 + 100.0,
        60.0,
    )))
    .unwrap();
    end.send(ClientMsg::Settle { id }).unwrap();
    let landing = |f: &Frames| !f[from..].iter().any(|(_, s)| s.contains(&Shown::Gone(id)));
    run(&mut server, &mut t, &mut frames, &landing);
    let after = &frames[from..];
    let at = |want: &dyn Fn(&Shown) -> bool| after.iter().position(|(_, s)| s.iter().any(want));
    let section = SectionPos::containing(tower[2].pos.into());
    let spawned = at(&|e| *e == Shown::Construct(id)).unwrap();
    let first_mesh = at(&|e| *e == Shown::Section(section)).unwrap();
    assert_eq!(
        spawned, first_mesh,
        "shown with its section meshed without it"
    );
    let settle = at(&|e| *e == Shown::Settle(id)).unwrap_or_else(|| {
        panic!(
            "glides into place: {:?}",
            after
                .iter()
                .map(|f| &f.1)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        )
    });
    let gone = at(&|e| *e == Shown::Gone(id)).unwrap();
    assert!(after[gone].0 - after[settle].0 >= Duration::from_secs_f64(SETTLE_GLIDE * 0.9));
    let landed = SectionPos::containing(tower[1].pos.into());
    let meshed = after[settle..]
        .iter()
        .position(|(_, s)| s.contains(&Shown::Section(landed)))
        .map(|i| i + settle);
    assert_eq!(
        meshed,
        Some(gone),
        "gone with its section meshed with it in"
    );
}

/// Streaming from an in-process server meshes everything inside the
/// streamed radius and goes idle; moving away forgets it all again.
#[test]
fn streams_from_server_to_idle() {
    let mut server = Server::new(1, None);
    let end = server.connect();
    let mut t = Terrain::new(1);
    let cam = DVec3::ZERO;
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    end.send(ClientMsg::Position(cam)).unwrap();

    let shown = std::cell::RefCell::new(Set::default());
    let mut on_event = |e| match e {
        // (Again for a section something changed around since, which
        // depends on what came first; it replaces the old one.)
        TerrainEvent::Upload(p, _) => {
            shown.borrow_mut().insert(p);
        }
        // Empty meshes were never uploaded but are removed too.
        TerrainEvent::Remove(p, _) => {
            shown.borrow_mut().remove(&p);
        }
        _ => {}
    };
    let start = Instant::now();
    let mut idle_ticks = 0;
    while idle_ticks < 5 {
        server.tick();
        while let Some(msg) = end.try_recv().unwrap() {
            t.handle(msg, &mut on_event);
        }
        t.update(cam, &mut on_event);
        idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
        assert!(start.elapsed() < STUCK, "stuck");
        std::thread::sleep(Duration::from_millis(2));
    }
    // Every column whose whole neighbourhood was streamed is meshed.
    let r = brickstead_server::STREAM_RADIUS;
    let streamed = |x: i32, z: i32| x * x + z * z <= r * r;
    let shown_cols: Set<_> = shown.borrow().iter().map(|&p| column(p).1).collect();
    let mut expected = 0;
    for z in -r..=r {
        for x in -r..=r {
            if (-1..=1).all(|dz| (-1..=1).all(|dx| streamed(x + dx, z + dz))) {
                expected += 1;
                assert!(shown_cols.contains(&IVec2::new(x, z)), "column {x},{z}");
            }
        }
    }
    assert!(expected > 50);
    assert!(t.unmeshed.iter().all(|&p| !t.ready(p)));
    // Far terrain is complete, and the shown columns reach past where
    // it fades in, with nothing standing in for them any more.
    assert!(!t.lod_wanted.is_empty());
    assert_eq!(t.lod_shown, t.lod_wanted);
    let centre = column(SectionPos::containing(cam.floor().as_i64vec3())).1;
    for z in -r..=r {
        for x in -r..=r {
            let near = (IVec2::new(x, z) - centre).abs().as_dvec2() * SECTION_SIZE as f64;
            if (near - SECTION_SIZE as f64).max(glam::DVec2::ZERO).length() < lod::fade().1 {
                assert!(
                    shown_cols.contains(&IVec2::new(x, z)),
                    "column {x},{z} inside the fade"
                );
                let slab = (Layer::Ground, IVec2::new(x, z));
                assert!(t.whole().contains(&slab), "column {x},{z} isn't whole");
            }
        }
    }
    // What's meshed again (all the time, where water runs) is shown as it was
    // meanwhile.
    let (meshed, unmeshed) = (t.meshed.clone(), t.unmeshed.clone());
    t.whole.clear();
    for p in &meshed {
        t.relight(*p);
    }
    t.update_whole();
    assert!(t.whole().contains(&(Layer::Ground, centre)));
    (t.meshed, t.unmeshed) = (meshed, unmeshed);

    end.send(ClientMsg::Position(DVec3::new(1e7, 0.0, 0.0)))
        .unwrap();
    server.tick();
    while let Some(msg) = end.try_recv().unwrap() {
        t.handle(msg, &mut on_event);
    }
    assert!(shown.borrow().is_empty());
    assert!(t.world.sections().next().is_none());
}

/// Flying across sections while jobs are in flight never leaves stale
/// meshes, and settles on exactly the right set.
#[test]
fn flying_keeps_meshes_consistent() {
    let mut server = Server::new(1, None);
    let end = server.connect();
    let mut t = Terrain::new(1);
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();

    let shown = std::cell::RefCell::new(Set::default());
    let mut on_event = |e| match e {
        // (Again when something changed round it: that replaces it.)
        TerrainEvent::Upload(p, _) => {
            shown.borrow_mut().insert(p);
        }
        TerrainEvent::Remove(p, _) => {
            shown.borrow_mut().remove(&p);
        }
        _ => {}
    };
    let mut step = |t: &mut Terrain, cam: DVec3| {
        end.send(ClientMsg::Position(cam)).unwrap();
        server.tick();
        while let Some(msg) = end.try_recv().unwrap() {
            t.handle(msg, &mut on_event);
        }
        t.update(cam, &mut on_event);
    };

    // Fly diagonally, a third of a section per tick, without waiting.
    let mut cam = DVec3::ZERO;
    for _ in 0..60 {
        cam += DVec3::new(213.0, 0.0, 150.0);
        step(&mut t, cam);
    }
    let start = Instant::now();
    let mut idle_ticks = 0;
    while idle_ticks < 5 {
        step(&mut t, cam);
        idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
        assert!(start.elapsed() < STUCK, "stuck");
        std::thread::sleep(Duration::from_millis(2));
    }

    let c = SectionPos::containing(cam.as_i64vec3()).0;
    let centre = IVec2::new(c.x, c.z);
    let r = brickstead_server::STREAM_RADIUS;
    let streamed = |p: IVec2| (p - centre).length_squared() <= r * r;
    // The server only forgets columns past a larger radius.
    let f = brickstead_server::FORGET_RADIUS;
    let kept = |p: IVec2| (p - centre).length_squared() <= f * f;
    let meshable =
        |p: IVec2| (-1..=1).all(|dz| (-1..=1).all(|dx| streamed(p + IVec2::new(dx, dz))));
    let shown_cols: Set<_> = shown.borrow().iter().map(|&p| column(p).1).collect();
    for col in &shown_cols {
        assert!(kept(*col), "stale column {col}");
    }
    for z in -r..=r {
        for x in -r..=r {
            let col = centre + IVec2::new(x, z);
            if meshable(col) {
                assert!(shown_cols.contains(&col), "missing column {col}");
            }
        }
    }
    // Nothing left over from the flight.
    assert!(t.known.iter().all(|&p| kept(column(p).1)));
    assert!(t.columns.keys().all(|&(_, col)| kept(col)));
}

/// Two constructs come at once wait for the same meshes, and neither
/// longer than it takes to make them.
#[test]
fn changes_waiting_for_one_section_are_shown_together() {
    let mut t = Terrain::new(1);
    let pos = SectionPos(IVec3::ZERO);
    t.meshing.insert(pos);
    let around = WorldBox {
        min: pos.origin(),
        max: pos.origin() + 10,
    };
    let mut shown = Vec::new();
    let mut emit = |e: TerrainEvent| {
        shown.push(match e {
            TerrainEvent::ConstructGone(id) => id,
            TerrainEvent::Upload(..) | TerrainEvent::Remove(..) => 0,
            _ => return,
        })
    };
    for id in [7, 8, 9] {
        t.hold(id, Some(around), 0.0);
        t.out(TerrainEvent::ConstructGone(id), &mut emit);
    }
    t.release(&mut emit);
    t.show(pos, SectionMesh::default(), Vec::new(), &mut emit);
    t.release(&mut emit);
    assert!(t.holds.is_empty());
    assert_eq!(shown, [0, 7, 8, 9]);
}

/// Something breaks up over land that's being meshed: it goes as its pieces
/// come, wherever it was built. But what's set back into the world waits for
/// that to show it.
#[test]
fn what_breaks_up_goes_as_its_pieces_come() {
    use brickstead_common::colour::RED;
    let mut t = Terrain::new(1);
    let kind = brickstead_common::shape::BrickKind {
        shape: t.ctx.reg.by_name("brick_1x1").unwrap(),
        colour: RED,
    };
    let at = I64Vec3::new(0, 40_000, 0);
    let brick = Brick {
        kind,
        pos: at,
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    let spawn = |id| ServerMsg::ConstructSpawn {
        id,
        bricks: vec![brickstead_common::protocol::WireBrick::new(&brick)],
        centre: at.to_array(),
        cables: Vec::new(),
    };
    let there = |id, x| {
        ServerMsg::ConstructsMove(vec![Moved::new(id, DVec3::X * x, glam::DQuat::IDENTITY)])
    };
    let gone = |id| ServerMsg::ConstructGone { id, landed: None };
    let far = 100.0 * SECTION_SIZE as f64;
    let mut shown = Vec::new();
    let mut tell = |t: &mut Terrain, msgs: Vec<ServerMsg>| {
        shown.clear();
        let mut on = |e: TerrainEvent| match e {
            TerrainEvent::Construct(id, ..) => shown.push(Shown::Construct(id)),
            TerrainEvent::ConstructGone(id) => shown.push(Shown::Gone(id)),
            _ => {}
        };
        for msg in msgs {
            t.handle(msg, &mut on);
        }
        t.make_all(&mut on);
        std::mem::take(&mut shown)
    };
    let all = tell(&mut t, vec![spawn(1), there(1, far)]);
    assert_eq!(all, [Shown::Construct(1)]);
    // Where it was built and where it is.
    for x in [0.0, far] {
        let p = at + (DVec3::X * x).as_i64vec3();
        t.unmeshed.insert(SectionPos::containing(p));
    }
    let all = tell(&mut t, vec![gone(1), spawn(2), there(2, far)]);
    assert_eq!(all, [Shown::Gone(1), Shown::Construct(2)]);
    // Something in the world of its kind, where it is: it went there.
    t.put("brick_1x1", RED, at + (DVec3::X * far).as_i64vec3());
    assert_eq!(tell(&mut t, vec![gone(2)]), []);
}

/// What it breaks into may take a while to mesh: till it's all there, what
/// broke stays. And one that's gone before it's meshed never shows.
#[test]
fn what_breaks_up_stays_till_its_pieces_are_meshed() {
    let mut t = Terrain::new(1);
    let brick = WireBrick {
        shape: 0,
        colour: 0,
        pos: [0, 40_000, 0],
        orient: 0,
        state: 0,
    };
    let spawn = |id| ServerMsg::ConstructSpawn {
        id,
        bricks: vec![brick],
        centre: brick.pos,
        cables: Vec::new(),
    };
    let gone = |id| ServerMsg::ConstructGone { id, landed: None };
    t.handle(spawn(1), &mut |_| {});
    t.make_all(&mut |_| {});
    let mut shown = Vec::new();
    let mut on = |e: TerrainEvent| shown.push(e.construct().unwrap());
    for msg in [gone(1), spawn(2), spawn(3), spawn(4), gone(4)] {
        t.handle(msg, &mut on);
    }
    // (As in an update, with no mesh come yet.)
    t.join_broken();
    t.make_constructs();
    t.release(&mut on);
    assert_eq!(t.holds.len(), 1, "together");
    t.make_all(&mut on);
    shown.sort_unstable();
    assert_eq!(shown, [1, 2, 3, 4]);
    assert!(t.holds.is_empty());
}

/// An id comes again: a mesh of the one before isn't taken for its.
#[test]
fn a_mesh_that_comes_late_isnt_the_next_ones() {
    let mut t = Terrain::new(1);
    let spawn = |x| ServerMsg::ConstructSpawn {
        id: 1,
        bricks: vec![WireBrick {
            shape: 0,
            colour: 0,
            pos: [x, 40_000, 0],
            orient: 0,
            state: 0,
        }],
        centre: [x, 40_000, 0],
        cables: Vec::new(),
    };
    let mut centres = Vec::new();
    let mut on = |e: TerrainEvent| {
        if let TerrainEvent::Construct(_, (centre, _), ..) = e {
            centres.push(centre.x);
        }
    };
    t.handle(spawn(0), &mut on);
    t.make_constructs();
    t.handle(
        ServerMsg::ConstructGone {
            id: 1,
            landed: None,
        },
        &mut on,
    );
    t.handle(spawn(1000), &mut on);
    t.make_all(&mut on);
    assert_eq!(centres, [1000.0]);
}

/// Meshes held back for a construct go with the land they're of.
#[test]
fn nothing_held_back_is_shown_of_land_left_behind() {
    let mut t = Terrain::new(1);
    let [left, stays] = [0, 1].map(|x| SectionPos(IVec3::new(x, 0, 0)));
    t.unmeshed.extend([left, stays]);
    let around = WorldBox {
        min: left.origin(),
        max: stays.origin() + SECTION_SIZE as i64,
    };
    t.hold(7, Some(around), 0.0);
    let mut shown = Vec::new();
    let mut emit = |e: TerrainEvent| shown.extend(e.section());
    for p in [left, stays] {
        t.unmeshed.remove(&p);
        t.meshing.insert(p);
    }
    t.show(left, SectionMesh::default(), Vec::new(), &mut emit);
    t.going.insert(column(left));
    t.forget_going(&mut emit);
    t.show(stays, SectionMesh::default(), Vec::new(), &mut emit);
    t.release(&mut emit);
    // (It may be taken away, though it was never shown.)
    assert_eq!(shown.iter().filter(|&&p| p == left).count(), 1);
    assert!(shown.contains(&stays));
}

/// An edit lights again the sections its light can reach, and where it
/// changes what a section roofs over, the sections below that.
#[test]
fn edits_relight_what_their_light_reaches() {
    use brickstead_common::shape::{BrickKind, Colour};
    let mut t = Terrain::new(1);
    let ctx = t.ctx.clone();
    let reg = &ctx.reg;
    // A column of five known, meshed sections, and its neighbours.
    for z in -1..=1 {
        for x in -1..=1 {
            t.columns.insert((Layer::Ground, IVec2::new(x, z)), 0);
            for y in -4..=0 {
                let p = SectionPos(IVec3::new(x, y, z));
                t.known.insert(p);
                t.meshed.insert(p);
            }
        }
    }
    // A plate in the top section, near its +x side, roofing a column.
    let brick = Brick {
        kind: BrickKind {
            shape: reg.by_name("plate_2x2").unwrap(),
            colour: Colour(0),
        },
        pos: I64Vec3::new(600, 300, 300),
        orient: brickstead_common::orientation::Orientation::yaw(0),
        flags: brickstead_common::section::BrickFlags::default(),
        state: 0,
    };
    t.world.place(reg, brick).unwrap();
    t.remesh_brick(&brick);
    let again = |t: &Terrain, x, y, z| t.unmeshed.contains(&SectionPos(IVec3::new(x, y, z)));
    assert!(again(&t, 1, 0, 0), "the neighbour its light reaches");
    assert!(!again(&t, -1, 0, 0), "beyond its light");
    assert!(
        again(&t, 0, -3, 0) && again(&t, 1, -4, 0),
        "the sections it roofs over"
    );
    assert!(t.roofs.contains_key(&SectionPos(IVec3::ZERO)));

    // Once something higher covers the same cells, nothing below changes.
    for y in -4..=0 {
        for x in -1..=1 {
            let p = SectionPos(IVec3::new(x, y, 0));
            if t.unmeshed.remove(&p) {
                t.meshed.insert(p);
            }
        }
    }
    t.columns.insert((Layer::Ground, IVec2::ZERO), 1);
    t.roofs.insert(SectionPos(IVec3::Y), [u64::MAX; 16]);
    t.world.remove(reg, t.world.find(reg, brick.key()).unwrap());
    t.remesh_brick(&brick);
    assert!(!again(&t, 0, -3, 0), "already covered from above");
}

/// A layer's edge doesn't wait for sections of the next that were never
/// sent, and what's empty has nothing to be meshed for.
#[test]
fn a_layers_edge_meshes_without_the_next() {
    let mut t = Terrain::new(1);
    let first = Layer::Ground.span().0;
    for z in -1..=1 {
        for x in -1..=1 {
            let at = IVec2::new(x, z);
            // The ground's here, but only from its third section up.
            t.columns.insert((Layer::Ground, at), 0);
            t.columns.insert((Layer::Deep(16), at), first - 1);
            t.known.insert(SectionPos(IVec3::new(x, first + 2, z)));
            for y in first - 3..first {
                t.known.insert(SectionPos(IVec3::new(x, y, z)));
            }
        }
    }
    let edge = SectionPos(IVec3::new(0, first - 1, 0));
    assert!(t.ready(edge));
    // But within a layer, it waits.
    assert!(!t.ready(SectionPos(IVec3::new(0, first + 2, 0))));
    t.unmeshed.insert(edge);
    t.dirty = true;
    t.update(DVec3::ZERO, |_| {});
    assert!(t.meshed.contains(&edge), "empty: meshed at once");
}

/// Something built at the bottom of one layer shades the top of the
/// next one down.
#[test]
fn roofs_shade_across_a_layers_edge() {
    use brickstead_common::shape::{BrickKind, Colour};
    let mut t = Terrain::new(1);
    let ctx = t.ctx.clone();
    let first = Layer::Air.span().0;
    for (layer, top) in [(Layer::Ground, first - 1), (Layer::Air, first)] {
        t.columns.insert((layer, IVec2::ZERO), top);
    }
    for y in first - 4..=first {
        let p = SectionPos(IVec3::new(0, y, 0));
        t.known.insert(p);
        t.meshed.insert(p);
    }
    let brick = Brick {
        kind: BrickKind {
            shape: ctx.reg.by_name("plate_2x2").unwrap(),
            colour: Colour(0),
        },
        pos: I64Vec3::new(300, first as i64 * SECTION_SIZE as i64 + 300, 300),
        orient: brickstead_common::orientation::Orientation::yaw(0),
        flags: brickstead_common::section::BrickFlags::default(),
        state: 0,
    };
    t.world.place(&ctx.reg, brick).unwrap();
    t.remesh_brick(&brick);
    for y in first - 4..first {
        assert!(t.unmeshed.contains(&SectionPos(IVec3::new(0, y, 0))), "{y}");
    }
}

/// Edits from the server land in the client's world and the sections
/// they touch are meshed again, including above the generated surface.
#[test]
fn edits_apply_and_remesh() {
    use brickstead_common::protocol::{EditOp, WireBrick};

    let mut server = Server::new(1, None);
    let end = server.connect();
    let mut t = Terrain::new(1);
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    let cam = DVec3::ZERO;
    end.send(ClientMsg::Position(cam)).unwrap();

    let uploads = std::cell::RefCell::new(Vec::new());
    let mut on_event = |e| {
        if let TerrainEvent::Upload(p, _) = e {
            uploads.borrow_mut().push(p);
        }
    };
    let mut settle = |t: &mut Terrain| {
        let start = Instant::now();
        let mut idle_ticks = 0;
        while idle_ticks < 5 {
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut on_event);
            }
            t.update(cam, &mut on_event);
            for msg in t.take_outbox() {
                end.send(msg).unwrap();
            }
            idle_ticks = if t.is_idle() { idle_ticks + 1 } else { 0 };
            assert!(start.elapsed() < STUCK, "stuck");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    settle(&mut t);

    // A tower of 1×1 bricks from the ground to two sections up.
    let top = ground_top(&t, 0, 0);
    let n = 2 * SECTION_SIZE as i64 / 12 + 1;
    let tower: Vec<_> = (0..=n).map(|k| one_by_one([0, top + 12 * k, 0])).collect();
    let (low, high) = (tower[0], tower[n as usize]);
    for b in &tower {
        end.send(ClientMsg::Edit(0, EditOp::Place(*b))).unwrap();
    }
    uploads.borrow_mut().clear();
    settle(&mut t);

    // All in the client's world; the top is what a raycast finds.
    let reg = ShapeRegistry::builtin();
    assert!(t.world.find(&reg, low.key(&reg).unwrap()).is_some());
    let down = DVec3::NEG_Y;
    let hit = |t: &Terrain, y: i64| {
        t.raycast(DVec3::new(5.0, y as f64, 5.0), down, 100.0)
            .map(|(b, face, _)| (WireBrick::new(&b), face))
    };
    let above = high.pos[1] + 50;
    assert_eq!(hit(&t, above), Some((high, Dir::PosY)));
    let high_section = SectionPos::containing(high.position());
    assert!(uploads.borrow().contains(&high_section));
    assert!(
        uploads
            .borrow()
            .contains(&SectionPos::containing(low.position()))
    );

    // Removing the top one takes it away again.
    end.send(ClientMsg::Edit(0, EditOp::Remove(high))).unwrap();
    settle(&mut t);
    assert_eq!(hit(&t, above), Some((tower[n as usize - 1], Dir::PosY)));
    assert!(t.known.contains(&high_section));
}

#[test]
fn predicted_edits_show_at_once_and_settle() {
    use brickstead_common::protocol::{EditOp, WireBrick};

    let mut server = Server::new(1, None);
    let end = server.connect();
    // A second player, who only edits.
    let other = server.connect();
    let mut t = Terrain::new(1);
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    let cam = DVec3::ZERO;
    end.send(ClientMsg::Position(cam)).unwrap();
    let mut pump = |t: &mut Terrain, ticks: usize| {
        for _ in 0..ticks {
            server.tick();
            while let Some(msg) = end.try_recv().unwrap() {
                t.handle(msg, &mut |_| {});
            }
            t.update(cam, &mut |_| {});
            for msg in t.take_outbox() {
                end.send(msg).unwrap();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let start = Instant::now();
    while !t.is_idle() || start.elapsed() < Duration::from_millis(200) {
        pump(&mut t, 1);
        assert!(start.elapsed() < STUCK, "stuck");
    }

    let ground = ground_top(&t, 0, 0);
    let brick = one_by_one([0, ground, 0]);
    let section = SectionPos::containing(brick.position());
    let version = |t: &Terrain| t.world.section(section).unwrap().version();
    let hit = |t: &Terrain| {
        t.raycast(
            DVec3::new(5.0, (ground + 80) as f64, 5.0),
            DVec3::NEG_Y,
            100.0,
        )
        .map(|(b, _, _)| WireBrick::new(&b))
    };
    let v0 = version(&t);

    // Shown before the server has heard of it.
    assert!(t.predict(1, EditOp::Place(brick)));
    assert_eq!(hit(&t), Some(brick));
    // A second copy can't be predicted: it overlaps the first.
    assert!(!t.predict(2, EditOp::Place(brick)));

    // Confirmed: one brick, one version step, nothing left pending.
    end.send(ClientMsg::Edit(1, EditOp::Place(brick))).unwrap();
    pump(&mut t, 3);
    assert_eq!(hit(&t), Some(brick));
    assert_eq!(version(&t), v0 + 1);
    assert!(t.predictions.is_empty());
    assert_eq!(t.dropped, 0, "a confirmed edit isn't a conflict");

    // Another player gets a brick into the same spot first: ours is
    // refused, and theirs replaces our prediction.
    let ours = one_by_one([40, ground_top(&t, 40, 0), 0]);
    let ours_section = SectionPos::containing(ours.position());
    let ours_v0 = t.world.section(ours_section).unwrap().version();
    let theirs = WireBrick { colour: 4, ..ours };
    assert!(t.predict(3, EditOp::Place(ours)));
    other
        .send(ClientMsg::Edit(1, EditOp::Place(theirs)))
        .unwrap();
    pump(&mut t, 1);
    end.send(ClientMsg::Edit(3, EditOp::Place(ours))).unwrap();
    pump(&mut t, 3);
    let at = |t: &Terrain, x: f64| {
        t.raycast(
            DVec3::new(x, (ours.pos[1] + 80) as f64, 5.0),
            DVec3::NEG_Y,
            100.0,
        )
        .map(|(b, _, _)| WireBrick::new(&b))
    };
    assert_eq!(at(&t, 45.0), Some(theirs));
    assert!(t.predictions.is_empty());
    assert_eq!(t.dropped, 1);
    // Only theirs changed its section.
    let ours_v = t.world.section(ours_section).unwrap().version();
    assert_eq!(ours_v, ours_v0 + 1);

    // Built over grass: that's gone at once too, and the server's edits
    // (the grass's, then the brick's) come out at the same.
    let y = ground_top(&t, 0, 20);
    let grass = WireBrick {
        shape: t.ctx.reg.by_name("grass_tall").unwrap().0,
        ..one_by_one([0, y, 20])
    };
    let over = one_by_one([0, y, 20]);
    end.send(ClientMsg::Edit(4, EditOp::Place(grass))).unwrap();
    pump(&mut t, 3);
    let find = |t: &Terrain, w: WireBrick| {
        let b = w.brick(&t.ctx.reg).unwrap();
        t.world
            .find(&t.ctx.reg, b.key())
            .and_then(|r| t.world.get(r))
    };
    assert!(find(&t, grass).is_some());
    let v = version(&t);
    assert!(t.predict(5, EditOp::Place(over)));
    assert_eq!(find(&t, over).map(|b| WireBrick::new(&b)), Some(over));
    t.rewind();
    assert_eq!(find(&t, grass).map(|b| WireBrick::new(&b)), Some(grass));
    assert_eq!(version(&t), v);
    t.replay();
    end.send(ClientMsg::Edit(5, EditOp::Place(over))).unwrap();
    pump(&mut t, 3);
    assert_eq!(find(&t, over).map(|b| WireBrick::new(&b)), Some(over));
    assert_eq!(version(&t), v + 2);
    assert!(t.predictions.is_empty());
    assert_eq!(t.dropped, 1);
    drop(other);
}

/// The top of the natural terrain in the stud column at x..x+10,
/// z..z+10, as the client has it.
fn ground_top(t: &Terrain, x: i64, z: i64) -> i64 {
    let reg = &t.ctx.reg;
    let probe = WorldBox {
        min: I64Vec3::new(x + 5, -100_000, z + 5),
        max: I64Vec3::new(x + 6, 100_000, z + 6),
    };
    let mut top = i64::MIN;
    t.world.query(reg, probe, |_, b| {
        if b.flags
            .contains(brickstead_common::section::BrickFlags::NATURAL)
        {
            let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max;
            top = top.max(b.pos.y + size.y as i64);
        }
    });
    assert!(top > i64::MIN, "no ground at {x}, {z}");
    top
}

/// A red 1×1 brick with its minimum corner at `pos`.
fn one_by_one(pos: [i64; 3]) -> brickstead_common::protocol::WireBrick {
    let reg = ShapeRegistry::builtin();
    brickstead_common::protocol::WireBrick::new(&Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: reg.by_name("brick_1x1").unwrap(),
            colour: brickstead_common::shape::Colour(2),
        },
        pos: I64Vec3::from_array(pos),
        orient: brickstead_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    })
}

#[test]
fn walking_lands_steps_up_ledges_and_stops_at_walls() {
    use crate::input::bindings::Act;

    use crate::camera::{Camera, FlyController};

    let mut t = Terrain::new(1);
    let reg = ShapeRegistry::builtin();
    let place = |t: &mut Terrain, name: &str, pos: [i64; 3]| {
        let b = Brick {
            kind: brickstead_common::shape::BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: brickstead_common::shape::Colour(5),
            },
            pos: I64Vec3::from_array(pos),
            orient: Default::default(),
            flags: brickstead_common::section::BrickFlags::NATURAL,
            state: 0,
        };
        t.world.place(&reg, b).unwrap();
    };
    // A floor at y = 100, from z = 0 to 400, then a one-brick ledge,
    // then a two-brick wall further on.
    for z in (0..400).step_by(80) {
        for x in (0..80).step_by(80) {
            place(&mut t, "brick_8x8", [x, 88, z]);
        }
    }
    for x in (0..80).step_by(80) {
        place(&mut t, "brick_8x8", [x, 100, 160]);
        place(&mut t, "brick_8x8", [x, 100, 320]);
        place(&mut t, "brick_8x8", [x, 112, 320]);
    }
    for y in -1..=1 {
        t.known.insert(SectionPos(IVec3::new(0, y, 0)));
        t.known.insert(SectionPos(IVec3::new(0, y, -1)));
    }

    let mut cam = Camera::new(DVec3::new(40.0, 300.0, 40.0));
    // Facing +z.
    cam.yaw = std::f32::consts::PI;
    let mut fly = FlyController::default();
    fly.act(Act::Fly, true);
    let dt = 1.0 / 60.0;
    let run = |fly: &mut FlyController, cam: &mut Camera, secs: f64| {
        for _ in 0..(secs / dt as f64) as usize {
            fly.update(cam, dt, Some(&t));
        }
    };
    // Falls to the floor: eye 50 above its top.
    run(&mut fly, &mut cam, 2.0);
    assert!((cam.pos.y - 150.0).abs() < 1e-6, "{}", cam.pos.y);

    // Walks forward onto the ledge without jumping, off it again, and
    // stops at the wall, which is two bricks high.
    fly.act(Act::Forward, true);
    // The view glides up after: never more than a little a frame.
    let (mut seen, mut most) = (cam.pos.y, 0.0f64);
    for _ in 0..72 {
        run(&mut fly, &mut cam, 1.5 * dt as f64);
        let now = cam.pos.y + fly.lag();
        most = most.max((now - seen).abs());
        seen = now;
    }
    assert!((0.5..3.0).contains(&most), "{most} in a frame");
    assert!((seen - cam.pos.y).abs() < 0.5, "and gets there");
    assert!(
        (cam.pos.y - 162.0).abs() < 1e-6,
        "on the ledge: {}",
        cam.pos
    );
    run(&mut fly, &mut cam, 2.0);
    assert!((cam.pos.y - 150.0).abs() < 1e-6, "{}", cam.pos);
    assert!(
        (cam.pos.z - (320.0 - 4.0)).abs() < 1e-6,
        "at the wall: {}",
        cam.pos.z
    );

    // Jumping gets over it.
    fly.act(Act::Up, true);
    run(&mut fly, &mut cam, 0.4);
    fly.act(Act::Up, false);
    fly.act(Act::Forward, false);
    run(&mut fly, &mut cam, 1.0);
    assert!(cam.pos.z > 330.0, "{}", cam.pos.z);
    assert!((cam.pos.y - 174.0).abs() < 1e-6, "on the wall: {}", cam.pos);
}

/// The sea wets what its waves reach as they stand, and carries it.
#[test]
fn the_eye_is_never_right_at_the_waters_surface() {
    use crate::water::{clear_of_surface, under};

    let mut t = Terrain::new(1);
    t.world.flood(WorldBox {
        min: I64Vec3::new(0, 100, 0),
        max: I64Vec3::new(80, 140, 80),
    });
    let at = |y: f64| DVec3::new(40.0, y, 40.0);
    for k in -30..30 {
        let y = 140.0 + k as f64 * 0.1;
        let eye = clear_of_surface(&t, at(y));
        assert!((eye.y - 140.0).abs() > 0.8, "{y} {eye}");
        assert!((eye.y - y).abs() <= 0.91, "{y} {eye}");
        // The same side as it was, and it's told so.
        assert_eq!(eye.y < 140.0, y < 140.0, "{y} {eye}");
        assert_eq!(under(&t, eye).is_some(), y < 140.0, "{y}");
    }
    assert_eq!(clear_of_surface(&t, at(120.0)), at(120.0));
}

#[test]
fn the_sea_is_as_high_as_its_waves() {
    use brickstead_worldgen::SEA_LEVEL;
    use brickstead_worldgen::swell::{Sea, strength};

    use crate::physics::{Surface, carried};
    use crate::water::under;

    let mut t = Terrain::new(1);
    t.world.flood(WorldBox {
        min: I64Vec3::new(-160, SEA_LEVEL - 100, -160),
        max: I64Vec3::new(240, SEA_LEVEL, 240),
    });
    let level = SEA_LEVEL as f64;
    let over = DVec3::new(40.0, level + 6.0, 40.0);
    let below = DVec3::new(40.0, level - 6.0, 40.0);
    assert_eq!(under(&t, over), None);
    assert_eq!(under(&t, below), Some(Fluid::Water));
    let sea = Sea::new(strength(
        brickstead_worldgen::weather::Look::forced(brickstead_common::weather::Weather::Storm),
        1.0,
    ));
    let (mut crests, mut troughs) = (0, 0);
    for k in 0..400 {
        let secs = k as f64 * 0.1;
        t.surface = Some(Surface {
            sea,
            sizes: None,
            secs,
            wake: 0.0,
        });
        let h = sea.height(40.0, 40.0, secs);
        if h > 8.0 {
            crests += 1;
            assert_eq!(under(&t, over), Some(Fluid::Water), "{h}");
            assert!(carried(&t, over).length() > 5.0);
        } else if h < -8.0 {
            troughs += 1;
            assert_eq!(under(&t, below), None, "{h}");
        }
    }
    assert!(crests > 20 && troughs > 20, "{crests} {troughs}");
    // Far down it's calm, and beside the sea nothing's carried.
    assert_eq!(under(&t, below - DVec3::Y * 60.0), Some(Fluid::Water));
    assert_eq!(carried(&t, over + DVec3::X * 300.0), DVec3::ZERO);
    // By the shore there's less of it, and it wets no higher.
    let edge = DVec3::new(239.0, level + 9.0, 40.0);
    for k in 0..400 {
        t.surface = Some(Surface {
            sea,
            sizes: None,
            secs: k as f64 * 0.1,
            wake: 0.0,
        });
        assert_eq!(under(&t, edge), None);
    }
}

#[test]
fn walkers_sink_slowly_in_water_and_swim_up() {
    use crate::input::bindings::Act;

    use crate::camera::{Camera, FlyController};

    let mut t = Terrain::new(1);
    let reg = ShapeRegistry::builtin();
    let place = |t: &mut Terrain, pos: [i64; 3], colour| {
        let b = Brick {
            kind: brickstead_common::shape::BrickKind {
                shape: reg.by_name("brick_8x8").unwrap(),
                colour,
            },
            pos: I64Vec3::from_array(pos),
            orient: Default::default(),
            flags: brickstead_common::section::BrickFlags::NATURAL,
            state: 0,
        };
        t.world.place(&reg, b).unwrap();
    };
    // A floor topped at y = 100 with 120 units of water on it.
    place(&mut t, [0, 88, 0], brickstead_common::colour::GREEN);
    t.world.flood(WorldBox {
        min: I64Vec3::new(0, 100, 0),
        max: I64Vec3::new(80, 220, 80),
    });
    for y in -1..=1 {
        t.known.insert(SectionPos(IVec3::new(0, y, 0)));
    }
    let mut cam = Camera::new(DVec3::new(40.0, 400.0, 40.0));
    let mut fly = FlyController::default();
    fly.act(Act::Fly, true);
    let dt = 1.0 / 60.0;
    let run = |fly: &mut FlyController, cam: &mut Camera, secs: f64| {
        let mut lowest = f64::MAX;
        for _ in 0..(secs / dt as f64) as usize {
            fly.update(cam, dt, Some(&t));
            lowest = lowest.min(cam.pos.y);
        }
        lowest
    };
    // Falls in, then sinks no faster than swimming pace.
    run(&mut fly, &mut cam, 0.7);
    let y = cam.pos.y;
    assert!(y < 270.0, "in the water: {y}");
    run(&mut fly, &mut cam, 0.5);
    assert!(y - cam.pos.y <= 0.5 * 60.0 + 1.0, "sank {}", y - cam.pos.y);
    // Comes to rest on the floor.
    run(&mut fly, &mut cam, 5.0);
    assert!((cam.pos.y - 150.0).abs() < 1e-6, "{}", cam.pos.y);
    // Space swims back up to the surface.
    fly.act(Act::Up, true);
    run(&mut fly, &mut cam, 3.0);
    assert!(cam.pos.y > 220.0 + 50.0 - 56.0, "{}", cam.pos.y);
}

impl Terrain {
    /// Put a brick of `shape` at `pos`, as if the server had sent it.
    pub fn put(&mut self, shape: &str, colour: brickstead_common::shape::Colour, pos: I64Vec3) {
        let ctx = self.ctx.clone();
        let brick = Brick {
            kind: brickstead_common::shape::BrickKind {
                shape: ctx.reg.by_name(shape).expect("a shape there is"),
                colour,
            },
            pos,
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        self.world.place(&ctx.reg, brick).expect("room for it");
        self.know(pos);
    }

    /// The bricks of every loose construct, by its number.
    pub fn loose(&self) -> Vec<(u32, Vec<Brick>)> {
        let of = |c: &constructs::Loose| {
            let all = c.world.sections().flat_map(|(p, s)| {
                (s.iter()).map(move |(_, b)| Brick {
                    kind: b.kind,
                    pos: p.origin() + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                })
            });
            all.collect()
        };
        let mut all: Vec<_> = (self.constructs.iter())
            .map(|(id, c)| (*id, of(c)))
            .collect();
        all.sort_unstable_by_key(|c| c.0);
        all
    }

    /// Take the brick at `pos` away again.
    pub fn take(&mut self, pos: I64Vec3) {
        let ctx = self.ctx.clone();
        let near = WorldBox {
            min: pos,
            max: pos + 1,
        };
        let mut found = Vec::new();
        self.world.query(&ctx.reg, near, |r, _| found.push(r));
        for r in found {
            self.world.remove(&ctx.reg, r);
        }
    }

    /// Everything round `pos` has arrived.
    pub fn know(&mut self, pos: I64Vec3) {
        let at = SectionPos::containing(pos).0;
        for d in 0..27 {
            let d = glam::IVec3::new(d % 3 - 1, d / 3 % 3 - 1, d / 9 - 1);
            self.known.insert(SectionPos(at + d));
        }
    }

    /// The land as it's generated, `round` sections round `pos`.
    pub fn lay_land(&mut self, pos: I64Vec3, round: i32) {
        let ctx = self.ctx.clone();
        let at = SectionPos::containing(pos).0;
        for x in -round..=round {
            for y in -round..=round {
                for z in -round..=round {
                    let p = SectionPos(at + glam::IVec3::new(x, y, z));
                    self.world.insert_section(p, ctx.wg.generate(&ctx.reg, p));
                    self.known.insert(p);
                }
            }
        }
    }
}

/// A propeller whose motor is worked by a key turns while its fibre's lit,
/// the way that says, and stands while it isn't: pushing a parked hovercraft
/// along doesn't turn it. (Power comes to its motor by a wire.)
#[test]
fn propellers_turn_as_their_fibres_say() {
    use brickstead_common::cable::{self, Cable, CableKind};
    use brickstead_common::colour as c;
    use brickstead_common::orientation::{Dir, Orientation};
    use brickstead_common::shape::BrickKind;
    let mut t = Terrain::new(1);
    let reg = brickstead_common::shape::ShapeRegistry::builtin();
    let piece = |name: &str, colour, min: [i64; 3]| {
        let shape = reg.by_name(name).unwrap();
        let orient = Orientation::IDENTITY;
        let lo = reg.get(shape).unwrap().placed_bounds(orient).min;
        Brick {
            kind: BrickKind { shape, colour },
            pos: I64Vec3::new(0, 40_000, 0) + I64Vec3::from_array(min) - lo.as_i64vec3(),
            orient,
            flags: Default::default(),
            state: 0,
        }
    };
    let exit = |b: &Brick, d: Dir| {
        let all = cable::exits(&reg, b).unwrap().0;
        all.into_iter().find(|e| e.1 == d).unwrap()
    };
    let key = piece("key_sensor", c::DARK_GREY, [0, 4, 60]);
    let motor = piece("motor", c::DARK_GREY, [30, 4, 20]);
    let plug = piece("wire_connector", c::DARK_GREY, [60, 4, 60]);
    let bricks = [
        piece("plate_8x8", c::COPPER, [0, 0, 20]),
        piece("battery_2x2", c::BLACK, [0, 4, 30]),
        piece("propeller", c::RED, [10, -16, 10]),
        key,
        motor,
        plug,
    ];
    let fibre = Cable::new(
        exit(&key, Dir::PosY),
        exit(&motor, Dir::NegX),
        CableKind::Fiber,
        c::WHITE,
    );
    let port = cable::exits_of(&reg, &motor, CableKind::Wire).unwrap()[0];
    let wire = Cable::new(exit(&plug, Dir::PosX), port, CableKind::Wire, c::BLACK);
    let mut spins = Vec::new();
    let mut on = |e: TerrainEvent| {
        if let TerrainEvent::Construct(_, _, _, turners, _) = e {
            spins.push(turners.iter().find_map(|t| t.spin));
        }
    };
    let spawn = ServerMsg::ConstructSpawn {
        id: 1,
        bricks: bricks.iter().map(WireBrick::new).collect(),
        centre: bricks[0].pos.to_array(),
        cables: vec![fibre, wire],
    };
    t.handle(spawn, &mut on);
    t.make_all(&mut on);
    let batteries = vec![(bricks[1].pos.to_array(), 3)];
    for level in [100, -50, 0] {
        let lit = ServerMsg::ConstructLit {
            id: 1,
            lamps: Vec::new(),
            crewed: true,
            pipes: vec![(fibre.a().to_array(), level)],
            batteries: batteries.clone(),
            looks: Vec::new(),
        };
        t.handle(lit, &mut on);
        t.make_all(&mut on);
    }
    let [None, Some(ahead), Some(back), None] = spins[..] else {
        panic!("{spins:?}");
    };
    assert!((back + ahead / 2.0).abs() < 1e-3, "{ahead} {back}");
}

/// A section that has just come isn't taken for solid rock before it's meshed:
/// what's lit by where it is there isn't black for a moment.
#[test]
fn whats_in_a_section_that_just_came_is_lit() {
    let mut t = Terrain::new(1);
    let at = I64Vec3::new(0, 4000, 0);
    t.put("brick_1x1", brickstead_common::colour::RED, at);
    let pos = SectionPos::containing(at);
    t.known.insert(pos);
    let over = at.as_dvec3() + DVec3::new(100.0, 100.0, 100.0);
    let sky = |t: &Terrain| crate::lit_air::LitAir::new(t).at(over).map(|l| l[0]);
    assert_eq!(sky(&t), Some(1.0));
    t.meshed.insert(pos);
    assert_eq!(sky(&t), None);
}

/// An eye in the water of a hall without windows has no daylight about it, by
/// the wall either, with the open sky right behind that. Without a roof it has.
#[test]
fn its_dark_in_a_pool_under_a_roof_up_to_the_wall() {
    use brickstead_common::colour::{DARK_GREY, WHITE};
    for roof in [true, false] {
        let mut t = Terrain::new(1);
        let (wide, high) = (12, 10);
        for x in -1..=wide {
            for z in -1..=wide {
                let wall = x < 0 || z < 0 || x == wide || z == wide;
                for y in 0..=high {
                    if (wall || y == 0 || y == high) && (roof || y < high) {
                        let at = I64Vec3::new(20 * x, 4000 + 12 * y, 20 * z);
                        t.put("brick_2x2", if wall { DARK_GREY } else { WHITE }, at);
                    }
                }
            }
        }
        for at in [[120.0, 120.0], [20.0, 120.0], [230.0, 230.0]] {
            let eye = DVec3::new(at[0], 4040.0, at[1]);
            t.meshed.insert(SectionPos::containing(eye.as_i64vec3()));
            let open = crate::lit_air::LitAir::new(&t).open(eye, true);
            assert_eq!(open < 0.5, roof, "at {eye}: {open}");
        }
    }
}
