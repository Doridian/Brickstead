//! Tests of the whole server, by what they're about; and what they build
//! with.

use std::collections::{HashMap, HashSet};

use glam::{DVec2, DVec3, I64Vec3, IVec3};
use superbrick_common::cable::{self, Cable};
use superbrick_common::lattice::*;
use superbrick_common::orientation::{Dir, Orientation};
use superbrick_common::protocol::{self, *};
use superbrick_common::region::*;
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::weather::Weather;
use superbrick_common::world::{Brick, World};
use superbrick_common::{compress, connect, encode};
use superbrick_worldgen::*;

use super::*;

mod afloat;
mod apart;
mod constructs;
mod contraptions;
mod driving;
mod edits;
mod falling;
mod flowing;
mod harbour;
mod long_ticks;
mod players;
mod power;
mod rules;
mod saving;
mod showroom;
mod streaming;
mod survival;
mod turning;
mod untrusted;
mod upright;

fn drain(end: &ClientEnd) -> Vec<ServerMsg> {
    std::iter::from_fn(|| end.try_recv().unwrap()).collect()
}

/// Till whoever's just come has the land round them, and isn't safe any more.
pub(crate) fn settle_in(server: &mut Server, end: &ClientEnd) {
    for _ in 0..150 {
        server.tick();
        drain(end);
    }
}

pub(crate) fn join(server: &mut Server, at: DVec3) -> ClientEnd {
    static NEXT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    join_as(server, at, [n; 16])
}

fn join_as(server: &mut Server, at: DVec3, player: PlayerId) -> ClientEnd {
    // (In survival they're where they were, and not wherever they say.)
    if server.rules.survival() {
        let seen = Seen {
            pos: at.to_array(),
            yaw: 0.0,
        };
        server.seen.entry(player).or_insert(seen);
    }
    let client = server.connect();
    client
        .send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player,
        })
        .unwrap();
    client.send(ClientMsg::Position(at)).unwrap();
    client
}

fn columns_within(r: i32) -> usize {
    (-r..=r)
        .flat_map(|z| (-r..=r).map(move |x| (x, z)))
        .filter(|(x, z)| x * x + z * z <= r * r)
        .count()
}

/// A red 2x2 brick standing on the terrain at spawn.
/// The top of the natural terrain in the stud column at x, z in 0..10.
fn ground_top(server: &mut Server) -> i64 {
    let probe = WorldBox {
        min: I64Vec3::new(5, -10_000, 5),
        max: I64Vec3::new(6, 10_000, 6),
    };
    let h = server.wg.surface_height(5, 5);
    server.load_around(WorldBox {
        min: I64Vec3::new(0, h - 100, 0),
        max: I64Vec3::new(10, h + 100, 10),
    });
    let mut top = i64::MIN;
    let reg = &server.reg;
    server.world.query(reg, probe, |_, b| {
        if !b
            .flags
            .contains(superbrick_common::section::BrickFlags::NATURAL)
        {
            return;
        }
        let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max;
        top = top.max(b.pos.y + size.y as i64);
    });
    top
}

/// A 1×1 brick in a stack on the ground at x, z in 0..10: `n` bricks up
/// (0 sits on the ground).
fn tower_brick(server: &mut Server, n: i64) -> WireBrick {
    let y = ground_top(server) + 12 * n;
    brick_at(server, y)
}

fn brick_at(server: &Server, y: i64) -> WireBrick {
    let reg = &server.reg;
    WireBrick::new(&Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: reg.by_name("brick_1x1").unwrap(),
            colour: superbrick_common::colour::RED,
        },
        pos: I64Vec3::new(0, y, 0),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    })
}

fn edits(msgs: &[ServerMsg]) -> Vec<(SectionPos, u64, EditOp)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Edit {
                section,
                from_version,
                op,
                ..
            } => Some((*section, *from_version, *op)),
            _ => None,
        })
        .collect()
}

/// Each change to a section follows on from the one before, or players
/// would have to be sent it all again.
fn assert_follow_on(msgs: &[ServerMsg]) {
    let mut last: HashMap<SectionPos, u64> = HashMap::new();
    for m in msgs {
        let (ServerMsg::Edit {
            section,
            from_version,
            ..
        }
        | ServerMsg::Water {
            section,
            from_version,
            ..
        }) = m
        else {
            continue;
        };
        if let Some(was) = last.insert(*section, *from_version) {
            assert_eq!(*from_version, was + 1, "in {section:?}");
        }
    }
}

fn temp_saves(name: &str) -> (std::path::PathBuf, impl Fn() -> Box<dyn Saves>) {
    // (Tests run side by side, and two may ask for one name.)
    static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("superbrick-server-{name}-{}-{n}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let d = dir.clone();
    (dir, move || -> Box<dyn Saves> {
        Box::new(RegionStore::new(FsBackend::new(&d).unwrap()))
    })
}

fn sections_sent(msgs: &[ServerMsg]) -> HashMap<SectionPos, SectionData> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Section { pos, data } => Some((*pos, data.clone())),
            _ => None,
        })
        .collect()
}

/// Tick until construct `id` is asleep (at most `ticks`), passing on the
/// messages `a` gets. Returns them and whether it fell asleep.
fn rest(server: &mut Server, a: &ClientEnd, id: u32, ticks: u32) -> (Vec<ServerMsg>, bool) {
    let mut msgs = Vec::new();
    for _ in 0..ticks {
        server.tick();
        msgs.extend(drain(a));
        let c = server
            .constructs
            .iter()
            .find(|c| c.id == id)
            .expect("still a construct");
        if c.asleep {
            return (msgs, true);
        }
    }
    (msgs, false)
}

/// Settle construct `id` from `at`; returns the bricks it placed.
fn settle(server: &mut Server, a: &ClientEnd, id: u32, at: DVec3) -> Vec<WireBrick> {
    let (built, centre) = server
        .constructs
        .iter()
        .find(|c| c.id == id)
        .map(|c| (c.bricks.clone(), c.centre))
        .expect("a construct");
    a.send(ClientMsg::Position(at)).unwrap();
    a.send(ClientMsg::Settle { id }).unwrap();
    server.tick();
    let msgs = drain(a);
    let landed = msgs.iter().find_map(|m| match m {
        ServerMsg::ConstructGone { id: i, landed } if *i == id => Some(*landed),
        _ => None,
    });
    let Some(Some((offset, rot))) = landed else {
        panic!("settled, saying where: {landed:?}");
    };
    // Drawn at that pose, each brick's middle is where it was placed.
    let reg = &server.reg;
    let middle = |b: &Brick| {
        let bounds = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
        b.pos.as_dvec3() + (bounds.min + bounds.max).as_dvec3() / 2.0
    };
    let rot = glam::Quat::from_array(rot).as_dquat();
    let placed: Vec<Brick> = edits(&msgs)
        .into_iter()
        .filter_map(|(_, _, op)| match op {
            EditOp::Place(w) => w.brick(reg),
            _ => None,
        })
        .collect();
    // (Some may be lost landing, but each placed is one of them.)
    let c = centre.as_dvec3();
    for p in &placed {
        assert!(
            built.iter().any(|b| b.kind.shape == p.kind.shape
                && (c + offset + rot * (middle(b) - c)).distance(middle(p)) < 0.5),
            "{:?} placed at {}, drawn landing elsewhere",
            p.kind,
            middle(p)
        );
    }
    assert_follow_on(&msgs);
    edits(&msgs)
        .into_iter()
        .filter_map(|(_, _, op)| match op {
            EditOp::Place(w) => Some(w),
            _ => None,
        })
        .collect()
}

/// What a client has been told is lit: lamps and light pipes (carrying
/// any signal, of either sign).
fn lit(msgs: &[ServerMsg], lamps: &mut HashSet<[i64; 3]>, pipes: &mut HashSet<[i64; 3]>) {
    for m in msgs {
        if let ServerMsg::Lit {
            reset,
            lamps_on,
            lamps_off,
            pipes: levels,
            ..
        } = m
        {
            if *reset {
                lamps.clear();
                pipes.clear();
            }
            lamps.extend(lamps_on);
            for p in lamps_off {
                lamps.remove(p);
            }
            for &(p, l) in levels {
                if l == 0 {
                    pipes.remove(&p);
                } else {
                    pipes.insert(p);
                }
            }
        }
    }
}

/// Build `name` straight into the world at `p` (in front of spawn, up in
/// the air), as the demo does.
fn put(
    server: &mut Server,
    name: &str,
    colour: superbrick_common::shape::Colour,
    p: [i64; 3],
) -> Brick {
    put_with(server, name, colour, p, Default::default())
}

/// As [`put`], with these flags (natural, to hold up what's on it).
fn put_with(
    server: &mut Server,
    name: &str,
    colour: superbrick_common::shape::Colour,
    p: [i64; 3],
    flags: BrickFlags,
) -> Brick {
    let b = Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: server.reg.by_name(name).unwrap(),
            colour,
        },
        pos: I64Vec3::new(p[0], 3000 + p[1], p[2] - 300),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags,
        state: 0,
    };
    server.load_around(WorldBox {
        min: b.pos - 400,
        max: b.pos + 400,
    });
    let r = server.world.place(&server.reg, b).unwrap();
    server.touched(r.section);
    b
}

/// A piece turned by `orient` whose bounds start at `min`.
pub(crate) fn piece(
    reg: &ShapeRegistry,
    name: &str,
    colour: superbrick_common::shape::Colour,
    orient: superbrick_common::orientation::Orientation,
    min: I64Vec3,
) -> Brick {
    use superbrick_common::power::{Key, key_state};
    // "key_w" and the like: a key sensor set to that key; "key_w-" one
    // driving at -100%.
    let (name, back) = name.strip_suffix('-').map_or((name, false), |n| (n, true));
    let (shape, mut state) = reg
        .by_name(name)
        .map(|s| (s, 0))
        .or_else(|| {
            let key = match name.strip_prefix("key_")? {
                "w" => Key::W,
                "a" => Key::A,
                "s" => Key::S,
                "d" => Key::D,
                "space" => Key::SPACE,
                "shift" => Key::SHIFT,
                _ => return None,
            };
            Some((reg.by_name("key_sensor")?, key.code()))
        })
        .unwrap_or_else(|| panic!("{name}"));
    if back {
        state = key_state(Key::of_state(state), -1.0);
    }
    let lo = reg.get(shape).unwrap().placed_bounds(orient).min;
    Brick {
        kind: superbrick_common::shape::BrickKind { shape, colour },
        pos: min - lo.as_i64vec3(),
        orient,
        flags: Default::default(),
        state,
    }
}

/// The turn that points a piece's front (-z) along `d`.
fn facing(d: superbrick_common::orientation::Dir) -> superbrick_common::orientation::Orientation {
    use superbrick_common::orientation::{Dir, Orientation};
    (0..4)
        .map(Orientation::yaw)
        .find(|o| o.apply_dir(Dir::NegZ) == d)
        .unwrap()
}

/// The `k`-th of `b`'s cable exits facing `d`: for a motor facing that
/// way, 0 is its forward input and 1 its backward.
fn exit_of(
    reg: &ShapeRegistry,
    b: &Brick,
    d: superbrick_common::orientation::Dir,
    k: usize,
) -> (I64Vec3, superbrick_common::orientation::Dir) {
    cable::exits(reg, b)
        .unwrap_or_else(|| panic!("{b:?} takes no cable"))
        .0
        .into_iter()
        .filter(|e| e.1 == d)
        .nth(k)
        .unwrap_or_else(|| panic!("{b:?} has no exit {k} facing {d:?}"))
}

/// A fibre between two exits.
fn fiber(
    a: (I64Vec3, superbrick_common::orientation::Dir),
    b: (I64Vec3, superbrick_common::orientation::Dir),
) -> Cable {
    Cable::new(
        a,
        b,
        cable::CableKind::Fiber,
        superbrick_common::colour::WHITE,
    )
}

/// A raft like the one above (a deck, a seat, a windscreen) with its
/// corner at (x, z), lifted out over the sea to fall in.
fn raft(server: &mut Server, x: i64, z: i64) -> (u32, crate::physics::BodyId) {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    use superbrick_worldgen::SEA_LEVEL;
    let reg = ShapeRegistry::builtin();
    let v = |dx: i64, dy: i64, dz: i64| I64Vec3::new(x + dx, SEA_LEVEL + 30 + dy, z + dz);
    let id = Orientation::IDENTITY;
    let bricks = vec![
        piece(&reg, "plate_8x8", c::MEDIUM_BLUE, id, v(0, 0, 0)),
        piece(
            &reg,
            "plate_4x8",
            c::MEDIUM_BLUE,
            facing(Dir::NegX),
            v(0, 0, 80),
        ),
        piece(&reg, "seat_2x2", c::BLACK, id, v(30, 4, 50)),
        piece(&reg, "slope_2x2", c::WHITE, id, v(30, 4, 30)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(0, 4, 70)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(40, 4, 70)),
    ];
    let k = server.lift_out(bricks, None);
    (server.constructs[k].id, server.constructs[k].body)
}

fn waves_most() -> f64 {
    superbrick_worldgen::waves::MOST
}

/// Place `name` with its lowest corner at `min`, straight into the world
/// (natural, to hold up what's on it, if asked).
fn put_piece(
    server: &mut Server,
    name: &str,
    colour: superbrick_common::shape::Colour,
    orient: superbrick_common::orientation::Orientation,
    min: I64Vec3,
    natural: bool,
) -> Brick {
    let reg = ShapeRegistry::builtin();
    let mut b = piece(&reg, name, colour, orient, min);
    if natural {
        b.flags = BrickFlags::NATURAL;
    }
    server.load_around(WorldBox {
        min: b.pos - 400,
        max: b.pos + 400,
    });
    let r = server
        .world
        .place(&server.reg, b)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    server.touched(r.section);
    b
}

/// Put a red 1x1 brick at `at` as if a player had.
fn put_at(server: &mut Server, at: I64Vec3) -> SectionPos {
    let pos = SectionPos::containing(at);
    server.load(pos);
    let brick = Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: server.reg.by_name("brick_1x1").unwrap(),
            colour: superbrick_common::colour::RED,
        },
        pos: at,
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    };
    server.world.place(&server.reg, brick).unwrap();
    server.touched(pos);
    pos
}
