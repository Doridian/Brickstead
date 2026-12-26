//! Big things coming loose, over more than one tick.

use super::long_ticks::on_a_post;
use super::*;

/// A building of 1800 bricks or so up in the air, on the post returned;
/// what's natural is loaded, and `a` stands by.
fn building(saves: Option<Box<dyn Saves>>) -> (Server, ClientEnd, Brick, Vec<Brick>) {
    let mut server = Server::new(1, saves);
    let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 1000;
    let a = join(&mut server, DVec3::new(-300.0, up as f64, 0.0));
    let post = on_a_post(&mut server, I64Vec3::new(0, up, 0), 1800, 3);
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    let all = standing(&server);
    assert!(all.len() > 1700 && all.contains(&post));
    (server, a, post, all)
}

/// The bricks up in the air there that aren't natural.
fn standing(server: &Server) -> Vec<Brick> {
    let up = server.wg.surface_height(0, 0) + 900;
    let round = WorldBox {
        min: I64Vec3::new(-1000, up, -1000),
        max: I64Vec3::new(1000, up + 3000, 1000),
    };
    let mut all = Vec::new();
    server.world.query(&server.reg, round, |_, b| {
        if !b.flags.contains(BrickFlags::NATURAL) {
            all.push(b);
        }
    });
    all.sort_by_key(|b| b.pos.to_array());
    all
}

fn cut(a: &ClientEnd, b: &Brick) {
    let op = EditOp::Remove(WireBrick::new(b));
    a.send(ClientMsg::Edit(1, op)).unwrap();
}

/// All `all` but the post, as they were.
fn without(all: &[Brick], post: &Brick) -> Vec<Brick> {
    all.iter().filter(|b| *b != post).copied().collect()
}

#[test]
fn a_big_building_falls_a_few_ticks_late_and_all_at_once() {
    let (mut server, a, post, all) = building(None);
    let above = without(&all, &post);
    cut(&a, &post);
    let mut late = 0;
    loop {
        server.tick();
        let msgs = drain(&a);
        assert_follow_on(&msgs);
        let gone = edits(&msgs).len();
        let spawned = (msgs.iter())
            .filter(|m| matches!(m, ServerMsg::ConstructSpawn { .. }))
            .count();
        if spawned > 0 {
            assert_eq!((gone, spawned), (above.len(), 1));
            break;
        }
        assert_eq!(gone, usize::from(late == 0), "the post, and no more");
        assert_eq!(standing(&server), above, "it stands whole till then");
        late += 1;
        assert!(late < 10);
    }
    assert!(late > 0, "it takes more than a tick");
    assert!(standing(&server).is_empty());
    let mut fell = server.constructs[0].bricks.clone();
    fell.sort_by_key(|b| b.pos.to_array());
    assert_eq!(fell, above);
}

#[test]
fn a_building_saved_as_it_comes_loose_is_neither_lost_nor_left_hanging() {
    let (dir, saves) = temp_saves("coming-loose");
    let (mut server, a, post, all) = building(Some(saves()));
    // (Nor does it wait for land that isn't there yet.)
    server.work_ahead();
    server.fauna.on = false;
    cut(&a, &post);
    server.tick();
    assert!(server.constructs.is_empty() && !server.falls.is_empty());
    // The server stops there.
    drop(server);
    let mut server = Server::new(1, Some(saves()));
    server.fetch_all();
    assert_eq!(server.constructs.len(), 1);
    let mut fell = server.constructs[0].bricks.clone();
    fell.sort_by_key(|b| b.pos.to_array());
    let mut above = without(&all, &post);
    above.iter_mut().for_each(|b| b.flags = Default::default());
    fell.iter_mut().for_each(|b| b.flags = Default::default());
    assert_eq!(fell, above);
    let up = post.pos;
    server.load_around(WorldBox {
        min: up - 700,
        max: up + 3000,
    });
    assert!(standing(&server).is_empty(), "nor is it there twice");
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nothing_is_saved_while_something_is_about_to_fall() {
    let (dir, saves) = temp_saves("about-to-fall");
    let (mut server, a, post, _) = building(Some(saves()));
    while !(server.ticks + 1).is_multiple_of(SAVE_INTERVAL) {
        server.tick();
    }
    cut(&a, &post);
    server.tick();
    assert!(!server.falls.is_empty());
    assert!(!server.unsaved.is_empty(), "it waits");
    for _ in 0..10 {
        server.tick();
    }
    assert_eq!(server.constructs.len(), 1);
    assert!(server.unsaved.is_empty(), "and then is");
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_building_propped_up_before_it_falls_stays() {
    let (mut server, a, post, all) = building(None);
    cut(&a, &post);
    server.tick();
    assert!(!server.falls.is_empty());
    let op = EditOp::Place(WireBrick::new(&post));
    a.send(ClientMsg::Edit(2, op)).unwrap();
    for _ in 0..10 {
        server.tick();
    }
    assert!(server.constructs.is_empty() && server.falls.is_empty());
    assert_eq!(standing(&server), all);
}

#[test]
fn a_building_falls_though_somebody_goes_on_building_on_it() {
    let (mut server, a, post, all) = building(None);
    cut(&a, &post);
    let top = all.iter().max_by_key(|b| b.pos.y).unwrap();
    for k in 0..12 {
        server.tick();
        let mut on = *top;
        on.pos.y += 12 * (k + 1);
        let op = EditOp::Place(WireBrick::new(&on));
        a.send(ClientMsg::Edit(2, op)).unwrap();
    }
    assert!(!server.constructs.is_empty());
    let fell: usize = server.constructs.iter().map(|c| c.bricks.len()).sum();
    let (left, edits) = (standing(&server).len(), edits(&drain(&a)));
    let built = |e: &&(SectionPos, u64, EditOp)| matches!(e.2, EditOp::Place(_));
    let built = edits.iter().filter(built).count();
    assert!(built > 0);
    assert_eq!(fell + left, all.len() - 1 + built, "none lost or made");
}

/// With threads to make it, the land is there before it's needed.
#[test]
fn a_building_waits_for_the_land_it_falls_to() {
    let (mut server, a, post, all) = building(None);
    server.work_ahead();
    server.fauna.on = false;
    let bounds = (all.iter().map(|b| server.reach(b)))
        .reduce(|a, b| WorldBox {
            min: a.min.min(b.min),
            max: a.max.max(b.max),
        })
        .unwrap();
    let round = server.physics.surroundings(bounds);
    let ready = |server: &mut Server| round.iter().all(|&part| server.make_ahead(part));
    assert!(!ready(&mut server), "there's land to be made");
    cut(&a, &post);
    let mut ticks = 0;
    while server.constructs.is_empty() {
        server.tick();
        ticks += 1;
        assert!(ticks < 40, "but it doesn't wait for good");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // (On a machine too busy to make it in time it falls all the same.)
    assert!(ticks > 15 || ready(&mut server), "{ticks}");
}

/// Air that's known by how high its column reaches is what would have been
/// made.
#[test]
fn over_the_highest_there_is_in_a_column_there_is_nothing() {
    let server = Server::new(1, None);
    for k in 0..60 {
        let at = glam::IVec2::new(k * 7 - 200, k * 13 % 101 - 50);
        let layer = brickstead_common::layer::Layer::Ground;
        let (_, top) = server.wg.layer_bounds(layer, at.x, at.y);
        for y in top + 1..=layer.span().1.min(top + 3) {
            let section = server
                .wg
                .generate(&server.reg, SectionPos(IVec3::new(at.x, y, at.y)));
            assert!(section.is_empty(), "{at} {y}");
        }
    }
}
