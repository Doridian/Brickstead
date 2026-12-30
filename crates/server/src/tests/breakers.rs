//! The boxes that the backrooms' lamps have their breakers in.

use brickstead_common::circuit::{BREAKERS, Circuit};
use brickstead_common::orientation::Orientation;
use brickstead_common::world::Brick;
use brickstead_worldgen::realms::rooms;

use super::*;

const SEED: u64 = 4;

/// A box of the first storey, switched on, and what's wired to it.
fn a_box(server: &mut Server) -> (Brick, Vec<Circuit>) {
    let on = server.reg.by_name(BREAKERS[0]).unwrap();
    for (x, z) in (0..16).map(|k| (k % 4, k / 4)) {
        let pos = SectionPos::containing(I64Vec3::new(x * 640, rooms::TOP - 1, z * 640));
        server.load(pos);
        let section = server.world.section(pos).unwrap();
        let found = section.iter().find(|(_, b)| b.kind.shape == on);
        if let Some((_, b)) = found {
            let at = pos.origin() + b.pos.get().as_i64vec3();
            let brick = Brick {
                kind: b.kind,
                pos: at,
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            };
            return (brick, rooms::wired_to(SEED, at));
        }
    }
    panic!("no box in sixteen sections");
}

/// What someone who's been told all this knows is dead, and how many boxes
/// blew up.
fn told(msgs: &[ServerMsg], dead: &mut HashSet<Circuit>) -> usize {
    let mut bangs = 0;
    for m in msgs {
        if let ServerMsg::Circuits {
            dead: d,
            back,
            blown,
        } = m
        {
            dead.extend(d);
            dead.retain(|c| !back.contains(c));
            bangs += blown.len();
        }
    }
    bangs
}

fn ticks(server: &mut Server, n: u32, a: &ClientEnd, dead: &mut HashSet<Circuit>) -> usize {
    let one = |_| {
        server.tick();
        told(&drain(a), dead)
    };
    (0..n).map(one).sum()
}

/// To everyone, however far off, to who comes later, and after a restart.
#[test]
fn a_breaker_that_is_hit_goes_off_with_a_bang_and_its_lamps_stay_dark() {
    let (dir, saves) = temp_saves("breakers");
    let mut server = Server::new(SEED, Some(saves()));
    let (brick, wired) = a_box(&mut server);
    assert!(!wired.is_empty());
    let all: HashSet<Circuit> = wired.iter().copied().collect();
    let before = brick.pos.as_dvec3() + brick.orient.apply(IVec3::Z).as_dvec3() * 40.0;
    let a = join(&mut server, before);
    let b = join(&mut server, DVec3::new(30_000.0, 900.0, 0.0));
    let mut dead = HashSet::new();
    assert_eq!(ticks(&mut server, 60, &b, &mut dead), 0);
    assert!(dead.is_empty());
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&brick))))
        .unwrap();
    assert_eq!(ticks(&mut server, 10, &b, &mut dead), 1);
    assert_eq!(dead, all);
    drop((a, b));
    drop(server);

    let mut server = Server::new(SEED, Some(saves()));
    let a = join(&mut server, before);
    let mut dead = HashSet::new();
    assert_eq!(ticks(&mut server, 60, &a, &mut dead), 0);
    assert_eq!(dead, all, "still, after a restart");
    // Another one in its place.
    a.send(ClientMsg::Edit(0, EditOp::Place(WireBrick::new(&brick))))
        .unwrap();
    assert_eq!(ticks(&mut server, 10, &a, &mut dead), 0);
    assert!(dead.is_empty(), "there's a new one");
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_breaker_can_be_switched_off_and_on_and_is_safe_to_take_out_when_off() {
    let mut server = Server::new(SEED, None);
    let (brick, wired) = a_box(&mut server);
    let before = brick.pos.as_dvec3() + brick.orient.apply(IVec3::Z).as_dvec3() * 40.0;
    let a = join(&mut server, before);
    let mut dead = HashSet::new();
    ticks(&mut server, 60, &a, &mut dead);
    let off = brickstead_common::power::flipped(&server.reg, &brick).unwrap();
    a.send(ClientMsg::Toggle(WireBrick::new(&brick))).unwrap();
    assert_eq!(ticks(&mut server, 10, &a, &mut dead), 0);
    assert_eq!(dead.len(), wired.len());
    a.send(ClientMsg::Toggle(WireBrick::new(&off))).unwrap();
    ticks(&mut server, 10, &a, &mut dead);
    assert!(dead.is_empty());
    a.send(ClientMsg::Toggle(WireBrick::new(&brick))).unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&off))))
        .unwrap();
    // (Both at once: it was on when that began, but went off first.)
    ticks(&mut server, 10, &a, &mut dead);
    assert_eq!(dead.len(), wired.len());
}

/// One that's built elsewhere has nothing on it.
#[test]
fn a_breaker_on_the_land_does_nothing() {
    let mut server = Server::new(SEED, None);
    assert!(rooms::wired_to(SEED, I64Vec3::new(40, 400, 40)).is_empty());
    let kind = server.reg.by_name(BREAKERS[0]).unwrap();
    let b = Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: kind,
            colour: brickstead_common::colour::RED,
        },
        pos: I64Vec3::new(40, 400, 40),
        orient: Orientation::yaw(0),
        flags: Default::default(),
        state: 0,
    };
    server.breakers.note(&b, true);
    server.tick();
    assert_eq!(
        server.breakers.all(),
        Server::new(SEED, None).breakers.all()
    );
}
