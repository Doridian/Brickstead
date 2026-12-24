//! Copying: what's set down and what's cut away.

use superbrick_common::craft::{Craft, around, ready};
use superbrick_common::rules::Mode;

use super::*;

/// A server with somebody `up` over the ground, and ready vehicle `k` set
/// on the ground by them.
fn by_the_ground(k: usize) -> (Server, ClientEnd, Craft) {
    let mut server = Server::new(1, None);
    let ground = server.wg.surface_height(0, 0);
    let at = DVec3::new(0.0, ground as f64 + 60.0, 0.0);
    let a = join(&mut server, at);
    server.tick();
    let (_, bricks, cables, _) = ready::vehicles(&server.reg, I64Vec3::ZERO).swap_remove(k);
    let craft = Craft::new(&bricks, &cables)
        .set_at(&server.reg, at + DVec3::X * 300.0, Orientation::IDENTITY)
        .unwrap();
    drain(&a);
    (server, a, craft)
}

/// A pasted vehicle comes loose, whole and wired, clear of what's there;
/// a second in the same place goes over the first; and it can be driven,
/// and cut away when nobody drives it.
#[test]
fn a_pasted_vehicle_is_there_to_drive_and_can_be_cut() {
    let (mut server, a, craft) = by_the_ground(1);
    a.send(ClientMsg::Paste(craft.clone())).unwrap();
    server.tick();
    // (At once is too soon.)
    a.send(ClientMsg::Paste(craft.clone())).unwrap();
    server.tick();
    assert_eq!(server.constructs.len(), 1, "{:?}", drain(&a));
    for _ in 0..12 {
        server.tick();
    }
    a.send(ClientMsg::Paste(craft.clone())).unwrap();
    server.tick();
    assert_eq!(server.constructs.len(), 2);
    let boxes: Vec<_> = (server.constructs.iter())
        .map(|c| around(&server.reg, &c.bricks).unwrap())
        .collect();
    assert!(boxes[1].min.y > boxes[0].min.y, "{boxes:?}");
    let c = &server.constructs[0];
    assert_eq!(c.bricks.len(), craft.bricks.len());
    assert_eq!(c.cables.len(), craft.cables.len());
    let is_seat = |b: &&Brick| server.reg.get(b.kind.shape).unwrap().is_seat();
    let (id, seat) = (c.id, *c.bricks.iter().find(is_seat).unwrap());
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    assert!(server.constructs[0].ride.is_some(), "it's driven");
    a.send(ClientMsg::Cut { id }).unwrap();
    server.tick();
    assert_eq!(server.constructs.len(), 2, "not from under its driver");
    a.send(ClientMsg::Leave).unwrap();
    a.send(ClientMsg::Cut { id }).unwrap();
    server.tick();
    assert!(server.constructs.iter().all(|c| c.id != id));
    let gone =
        |m: &ServerMsg| matches!(m, ServerMsg::ConstructGone { id: i, landed: None } if *i == id);
    assert!(drain(&a).iter().any(gone));
}

/// Nothing's pasted in a survival world, nor far away, nor in pieces.
#[test]
fn only_sound_things_near_by_in_creative_worlds_are_pasted() {
    let (mut server, a, craft) = by_the_ground(0);
    let far = craft
        .set_at(&server.reg, DVec3::X * 90_000.0, Orientation::IDENTITY)
        .unwrap();
    let mut apart = craft.clone();
    apart.bricks[0].pos[1] += 400;
    for bad in [far, apart] {
        a.send(ClientMsg::Paste(bad)).unwrap();
        for _ in 0..12 {
            server.tick();
        }
        assert!(server.constructs.is_empty());
    }
    server.rules.mode = Mode::Survival;
    a.send(ClientMsg::Paste(craft)).unwrap();
    server.tick();
    assert!(server.constructs.is_empty());
}
