//! The deep: what of it is sent, and what becomes of what was built there
//! while it was empty.

use brickstead_common::colour;
use brickstead_common::layer::{self, FLOOR, GROUND_FROM, HELL_TOP, Layer};
use brickstead_common::shape::BrickKind;

use super::*;

const SIZE: i64 = SECTION_SIZE as i64;

/// The middle of a section of the deep with none but solid ones round it, and
/// no pocket.
fn in_solid_rock(wg: &WorldGen, y: i32) -> DVec3 {
    let shown = |x: i32, y: i32, z: i32| {
        let l = Layer::of(y);
        wg.deep_shown(l, x, z) & layer::mask(l, y, y) != 0
    };
    let round = |x: i32| (0..125).all(|k| !shown(x + k % 5 - 2, y + k / 5 % 5 - 2, k / 25 - 2));
    let whole = |x: i32| {
        let origin = SectionPos(IVec3::new(x, y, 0)).origin();
        brickstead_worldgen::realms::pocket(wg.seed(), origin).is_none()
    };
    let x = (0..400).find(|&x| round(x) && whole(x)).expect("some");
    SectionPos(IVec3::new(x, y, 0)).origin().as_dvec3() + SIZE as f64 / 2.0
}

fn buried_in(msgs: &[ServerMsg]) -> HashMap<(i32, i32, Layer), layer::Mask> {
    let of = |m: &ServerMsg| match *m {
        ServerMsg::Column {
            x,
            z,
            layer,
            buried,
            ..
        } => Some(((x, z, layer), buried)),
        _ => None,
    };
    msgs.iter().filter_map(of).collect()
}

/// Whoever stands on the ground is sent nothing of the deep; whoever's in
/// it only what's round them and the chimneys, and is told which aren't.
#[test]
fn only_what_shows_of_the_deep_is_sent() {
    let mut server = Server::new(1, None);
    let above = join(&mut server, DVec3::new(10.0, 300.0, 10.0));
    server.tick();
    let msgs = drain(&above);
    assert!(buried_in(&msgs).keys().all(|k| !k.2.is_deep()));

    let at = in_solid_rock(&server.wg.clone(), -40);
    let digger = join(&mut server, at);
    for _ in 0..4 {
        server.tick();
    }
    let msgs = drain(&digger);
    let sent = sections_sent(&msgs);
    let here = SectionPos::containing(at.as_i64vec3());
    for d in (0..27).map(|k| IVec3::new(k % 3, k / 3 % 3, k / 9) - 1) {
        let of = sent.get(&SectionPos(here.0 + d));
        assert!(matches!(of, Some(SectionData::Pristine { .. })), "{d}");
    }
    let announced = buried_in(&msgs);
    assert!(announced.len() >= 3 * columns_within(STREAM_RADIUS));
    let mut buried = 0;
    for (&(x, z, l), &mask) in &announced {
        for y in l.span().0..=l.span().1 {
            let is = mask & layer::mask(l, y, y) != 0;
            let has = sent.contains_key(&protocol::section_in(x, y, z));
            assert!(is != has, "{x} {y} {z}: both or neither");
            buried += is as usize;
        }
    }
    assert!(sent.len() * 4 < buried, "{} sent, {buried} not", sent.len());
}

/// Digging on, one always has what's behind the next brick; and so has
/// somebody else who sees it.
#[test]
fn what_is_behind_is_there_before_one_digs_to_it() {
    let mut server = Server::new(1, None);
    let at = in_solid_rock(&server.wg.clone(), -40);
    let digger = join(&mut server, at);
    let other = join(&mut server, at + DVec3::X * 4.0 * SIZE as f64);
    for _ in 0..6 {
        server.tick();
    }
    let mut has: [HashSet<SectionPos>; 2] = [&digger, &other].map(|c| {
        let sent = sections_sent(&drain(c));
        sent.into_keys().collect()
    });
    let mut p = at;
    for step in 0..60 {
        p.x += 25.0;
        digger.send(ClientMsg::Position(p)).unwrap();
        let min = p.as_i64vec3() + I64Vec3::X * 30;
        let ahead = WorldBox { min, max: min + 10 };
        server.load_around(ahead);
        let mut dug = Vec::new();
        server.world.query(&server.reg, ahead, |_, b| dug.push(b));
        for (k, b) in dug.iter().enumerate() {
            let op = EditOp::Remove(WireBrick::new(b));
            digger
                .send(ClientMsg::Edit(step * 100 + k as u32, op))
                .unwrap();
        }
        server.tick();
        for (has, end) in has.iter_mut().zip([&digger, &other]) {
            let msgs = drain(end);
            for pos in sections_sent(&msgs).into_keys() {
                assert!(has.insert(pos), "{pos:?} sent twice");
            }
            for (section, ..) in edits(&msgs) {
                for d in (0..27).map(|k| IVec3::new(k % 3, k / 3 % 3, k / 9) - 1) {
                    let n = SectionPos(section.0 + d);
                    // (Of what's in reach of the other at all.)
                    let known = has.contains(&n);
                    assert!(known, "step {step}: {section:?} changed without {n:?}");
                }
            }
        }
    }
    assert!(server.modified.len() >= 2, "it dug through some sections");
}

/// A world as it was saved when the space there was empty: a brick beam
/// along `x`, 2 studs wide, of `n` bricks 4 studs long from `at` on.
fn old_beam(saves: &mut dyn Saves, reg: &ShapeRegistry, at: I64Vec3, n: i64) -> Vec<Brick> {
    let shape = reg.by_name("brick_2x4").unwrap();
    let mut world = World::new();
    let bricks: Vec<Brick> = (0..n)
        .map(|k| Brick {
            kind: BrickKind {
                shape,
                colour: colour::RED,
            },
            pos: at + I64Vec3::X * 40 * k,
            orient: Orientation::yaw(1),
            flags: Default::default(),
            state: 0,
        })
        .collect();
    for b in &bricks {
        world.place(reg, *b).expect("fits");
    }
    save_old(saves, reg, &world);
    bricks
}

/// Save all of `world` as generator 1 did.
fn save_old(saves: &mut dyn Saves, reg: &ShapeRegistry, world: &World) {
    let meta = encode::SectionMeta {
        gen_version: 1,
        pristine: false,
    };
    let sections: Vec<_> = (world.sections())
        .map(|(p, s)| (p, sections::pack(reg, Some(s), meta), s.version()))
        .collect();
    saves.save(&sections).unwrap();
}

/// All of the ground's bricks that share room with `b`.
fn rock_in(server: &mut Server, b: WorldBox) -> usize {
    server.load_around(b);
    let mut found = 0;
    server.world.query(&server.reg, b, |_, b| {
        found += b.flags.contains(BrickFlags::NATURAL) as usize;
    });
    found
}

/// What was built in the empty space keeps every brick, with room round it
/// and rock round that, however often the world's loaded.
#[test]
fn what_was_built_in_the_void_keeps_its_room() {
    let (dir, saves) = temp_saves("old-void");
    let y = -30 * SIZE + 300;
    let reg = ShapeRegistry::builtin();
    let bricks = old_beam(&mut *saves(), &reg, I64Vec3::Y * y, 50);
    for again in 0..3 {
        let mut server = Server::new(1, Some(saves()));
        let end = join(&mut server, DVec3::new(300.0, y as f64 + 40.0, 10.0));
        for _ in 0..5 {
            server.tick();
        }
        let sent = sections_sent(&drain(&end));
        for b in &bricks {
            server.load(SectionPos::containing(b.pos));
            assert!(server.world.find(&server.reg, b.key()).is_some(), "{b:?}");
            let bounds = server.reach(b);
            let walk = WorldBox {
                min: bounds.min,
                max: bounds.max + I64Vec3::Y * 40,
            };
            assert_eq!(rock_in(&mut server, walk), 0, "round {b:?}");
        }
        // They're sent what's been cleared, not as it's generated.
        for p in &server.modified {
            if (p.0.x..p.0.x + 1).contains(&0) {
                assert!(matches!(sent.get(p), Some(SectionData::Full(_))), "{p:?}");
            }
        }
        // And there's rock further off.
        let off = I64Vec3::new(300, y - SIZE, 0);
        let off = WorldBox {
            min: off,
            max: off + 40,
        };
        assert!(rock_in(&mut server, off) > 0);
        // (All of it's seen to the first time.)
        assert_eq!(server.unsaved.is_empty(), again > 0, "time {again}");
        server.save();
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// So does what was built where the backrooms and space are, by the
/// generators that made neither.
#[test]
fn what_was_built_where_the_new_realms_are_keeps_its_room() {
    use brickstead_worldgen::realms::{rooms, space::Rock};
    let reg = ShapeRegistry::builtin();
    // (Through a rock, and through the walls of a storey.)
    let rocks = Rock::near(1, I64Vec3::ZERO, I64Vec3::new(20_000, 95_000, 20_000));
    let rock = rocks.iter().find(|r| r.r > 250.0).expect("one").at;
    let rock = (rock.as_i64vec3() - I64Vec3::X * 600) / 40 * 40;
    let rooms = I64Vec3::Y * (rooms::TOP - 3 * SIZE + 100);
    for (name, from) in [("old-rooms", rooms), ("old-space", rock)] {
        let (dir, saves) = temp_saves(name);
        let bricks = old_beam(&mut *saves(), &reg, from, 30);
        for again in 0..2 {
            let mut server = Server::new(1, Some(saves()));
            join(&mut server, (from + I64Vec3::new(300, 70, 10)).as_dvec3());
            for _ in 0..5 {
                server.tick();
            }
            for b in &bricks {
                server.load(SectionPos::containing(b.pos));
                assert!(server.world.find(&server.reg, b.key()).is_some(), "{b:?}");
                let bounds = server.reach(b);
                let walk = WorldBox {
                    min: bounds.min,
                    max: bounds.max + I64Vec3::Y * 40,
                };
                assert_eq!(rock_in(&mut server, walk), 0, "{name}: {b:?}");
            }
            assert_eq!(server.unsaved.is_empty(), again > 0, "{name}, time {again}");
            server.save();
        }
        // And what's new is there, further off.
        let mut server = Server::new(1, None);
        let off = WorldBox {
            min: from - I64Vec3::new(0, 200, 300),
            max: from + I64Vec3::new(1200, 200, 300),
        };
        assert!(rock_in(&mut server, off) > 0, "{name}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Far, far down there's still a floor to stand on, sent to whoever's there.
#[test]
fn the_backrooms_go_on_as_far_down_as_there_is_anything() {
    use brickstead_worldgen::realms::rooms::Floor;
    for deep in [1_000_000_000i64, 60_000_000_000] {
        let mut server = Server::new(1, None);
        let floor = Floor::at(1, -deep).unwrap().floor;
        let end = join(&mut server, DVec3::new(25.0, floor as f64 + 50.0, 25.0));
        for _ in 0..40 {
            server.tick();
        }
        let sent = sections_sent(&drain(&end));
        let here = SectionPos::containing(I64Vec3::new(25, floor + 50, 25));
        assert!(sent.contains_key(&here), "{deep}: {} sent", sent.len());
        assert!(server.world.section(here).is_none_or(|s| !s.is_empty()));
    }
}

/// The old bedrock under a dug-out bit of ground is rock, and there's rock
/// under it; unless somebody had built down there.
#[test]
fn old_bedrock_turns_to_rock() {
    for hangs in [false, true] {
        let (dir, saves) = temp_saves("old-bedrock");
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(1, &reg);
        let pos = SectionPos(IVec3::new(3, GROUND_FROM, 3));
        let mut world = World::new();
        let floor = (FLOOR - pos.origin().y) as i32;
        // As generator 1 made it: nothing under its floor, bedrock on that.
        let old = wg.generate(&reg, pos);
        let bricks = old.iter().filter(|(_, b)| b.pos.get().y >= floor);
        let bricks = bricks.map(|(_, mut b)| {
            if b.pos.get().y < floor + 24 {
                b.kind.colour = colour::BLACK;
            }
            b
        });
        world.insert_section(pos, brickstead_common::section::Section::of(&reg, bricks));
        let lamp = Brick {
            kind: BrickKind {
                shape: reg.by_name("brick_2x2").unwrap(),
                colour: colour::RED,
            },
            pos: I64Vec3::new(pos.origin().x + 300, FLOOR - 12, pos.origin().z + 300),
            orient: Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        };
        if hangs {
            world.place(&reg, lamp).unwrap();
        }
        save_old(&mut *saves(), &reg, &world);
        let mut server = Server::new(1, Some(saves()));
        server.load(pos);
        let section = server.world.section(pos).unwrap();
        assert!(!section.iter().any(|(_, b)| b.kind.colour == colour::BLACK));
        let under = section.iter().any(|(_, b)| b.pos.get().y < 100);
        assert_eq!(under, !hangs);
        assert_eq!(server.world.find(&reg, lamp.key()).is_some(), hangs);
        drop(server);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Who left the game hanging in the empty space comes back to somewhere
/// with room; who stood on something there, to where they were.
#[test]
fn nobody_comes_back_inside_rock() {
    let (dir, saves) = temp_saves("old-player");
    let y = -30 * SIZE + 300;
    let reg = ShapeRegistry::builtin();
    old_beam(&mut *saves(), &reg, I64Vec3::Y * y, 30);
    let mut server = Server::new(1, Some(saves()));
    let on = DVec3::new(300.0, y as f64 + 12.0 + Posture::Standing.eye(), 10.0);
    let off = in_solid_rock(&server.wg.clone(), -50);
    for (n, at) in [(1u8, on), (2, off)] {
        let pos = at.to_array();
        server.seen.insert([n; 16], Seen { pos, yaw: 0.0 });
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: [n; 16],
        })
        .unwrap();
        server.tick();
        let msgs = drain(&end);
        let spawn = msgs.iter().find_map(|m| match m {
            ServerMsg::Welcome { spawn, .. } => Some(*spawn),
            _ => None,
        });
        let spawn = spawn.expect("welcome");
        assert_eq!(spawn == at, n == 1, "{n}: {spawn}");
        assert!(n == 1 || spawn.y > 0.0);
    }
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// A construct left hanging in the empty space has the rock cleared from
/// round it.
#[test]
fn constructs_in_the_void_have_room() {
    let (dir, saves) = temp_saves("old-construct");
    let at = I64Vec3::new(200, -30 * SIZE + 300, 200);
    {
        let mut server = Server::new(1, Some(saves()));
        let b = Brick {
            pos: at,
            ..brick_at(&server, 0).brick(&server.reg).unwrap()
        };
        let bricks = vec![b];
        server.add_construct(bricks, Vec::new(), HashMap::new(), None);
        server.save();
    }
    let mut server = Server::new(1, Some(saves()));
    assert_eq!(server.constructs.len(), 1);
    let b = server.physics.bounds(server.constructs[0].body);
    assert!(b.min.y > HELL_TOP);
    assert_eq!(rock_in(&mut server, b), 0);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// The tick doesn't make the land an edit is in: that waits for it, and so
/// does what's done after it.
#[test]
fn an_edit_waits_for_its_land_and_the_next_waits_behind_it() {
    let mut server = Server::new(1, None);
    server.work_ahead();
    let at = in_solid_rock(&server.wg.clone(), -40);
    let digger = join(&mut server, at);
    // (Far enough off that nobody's made them.)
    let here = SectionPos::containing(at.as_i64vec3()).0;
    let [far, near] = [40, 50].map(|x| SectionPos(here + IVec3::X * x));
    let brick = |server: &Server, pos: SectionPos| {
        let mut world = World::new();
        world.insert_section(pos, server.wg.generate(&server.reg, pos));
        let min = pos.origin() + SIZE / 2;
        let mut found = None;
        world.query(&server.reg, WorldBox { min, max: min + 10 }, |_, b| {
            found = Some(b)
        });
        EditOp::Remove(WireBrick::new(&found.expect("solid")))
    };
    let ops = [brick(&server, far), brick(&server, near)];
    server.load_around(WorldBox {
        min: near.origin(),
        max: near.origin() + SIZE,
    });
    assert!(!server.loaded.contains(&far));
    drain(&digger);
    for (k, op) in ops.into_iter().enumerate() {
        digger.send(ClientMsg::Edit(k as u32, op)).unwrap();
    }
    server.tick();
    assert!(!server.loaded.contains(&far), "made in the tick");
    let answers = |msgs: Vec<ServerMsg>| {
        let seq = |m: ServerMsg| match m {
            ServerMsg::Edit { seq, .. } => seq,
            ServerMsg::Rejected { seq } => panic!("{seq} refused"),
            _ => None,
        };
        msgs.into_iter().filter_map(seq).collect::<Vec<_>>()
    };
    assert!(answers(drain(&digger)).is_empty());
    let mut got = Vec::new();
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        server.tick();
        got.extend(answers(drain(&digger)));
    }
    assert_eq!(got, [0, 1]);
}
