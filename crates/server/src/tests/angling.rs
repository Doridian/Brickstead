//! What players do to sea life, as they ask the server for it.

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::{Deed, Touch, Who};
use brickstead_common::layer::Layer;
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::survival::health::{Harm, MOST};

use super::flowing::{still_water, walled_pool};
use super::*;
use crate::ground::Tile;

const SEED: u64 = 154415763;
/// In a warm sea, some way under.
const EYE: DVec3 = DVec3::new(15781.0, -400.0, 48059.0);
const ME: PlayerId = [3; 16];

/// A player there, and the sea round them as animals know it.
fn at_sea(mode: Mode) -> (Server, ClientEnd) {
    let mut server = Server::new(SEED, None);
    server.set_rules(Rules {
        danger: false,
        ..Rules::new(mode)
    });
    (server.fauna.on, server.fauna.wild) = (true, false);
    let sea = |_, _| (-900, Some(SEA_LEVEL));
    let c = SectionPos::containing(EYE.as_i64vec3()).0;
    for k in 0..121 {
        let c = glam::IVec2::new(c.x + k % 11 - 5, c.z + k / 11 - 5);
        let tile = Tile::made(c, sea);
        server.fauna.map.tiles.insert((Layer::Ground, c), tile);
    }
    let end = join_as(&mut server, EYE, ME);
    settle_in(&mut server, &end);
    (server, end)
}

/// `/animal KIND`, and which band that is.
fn summon(server: &mut Server, end: &ClientEnd, kind: Kind) -> u16 {
    let now = server.fauna_now();
    let id = server.clients[0].id;
    let said = (server.fauna).summon(id, &kind.name().replace(' ', "-"), now);
    let ours = |l: &&u16| server.fauna.bands.all[*l].kind == kind;
    let band = server.fauna.bands.all.keys().find(ours);
    let band = *band.unwrap_or_else(|| panic!("{said}"));
    server.tick();
    drain(end);
    band
}

/// The nearest of them, as the player sees it.
fn nearest(server: &Server, band: u16) -> (Who, DVec3) {
    let b = &server.fauna.bands.all[&band].band;
    let when = server.ticks as f64;
    let eye = server.clients[0].pos.unwrap();
    let all = b.members().map(|k| (k, b.place(k, when).unwrap()));
    let near = all.min_by(|a, b| a.1.distance(eye).total_cmp(&b.1.distance(eye)));
    let (k, at) = near.unwrap();
    let member = k as u8;
    (Who::Member { band, member, when }, at)
}

fn does(server: &mut Server, end: &ClientEnd, touch: Touch) -> Vec<ServerMsg> {
    end.send(ClientMsg::Touch(touch)).unwrap();
    server.tick();
    drain(end)
}

fn bag(server: &Server, name: &str) -> u32 {
    server.lives.all.get(&ME).map_or(0, |l| l.bag.count(name))
}

fn give(server: &mut Server, name: &str) {
    let life = server.lives.all.entry(ME).or_default();
    life.bag.parts.insert(name.into(), 1);
}

/// Next to one of them, wherever they've got to.
fn beside(server: &mut Server, band: u16) -> Who {
    let (_, at) = nearest(server, band);
    server.clients[0].pos = Some(at + DVec3::new(0.0, 0.0, 150.0));
    nearest(server, band).0
}

#[test]
fn a_fish_netted_is_in_the_bag_and_eaten_mends() {
    let (mut server, end) = at_sea(Mode::Survival);
    let band = summon(&mut server, &end, Kind::Herring);
    let many = server.fauna.bands.all[&band].band.many();
    let who = beside(&mut server, band);
    // Without a net there's no catching them.
    does(&mut server, &end, Touch::Do(Deed::Net, who));
    assert_eq!(bag(&server, "fish_herring"), 0);
    give(&mut server, "fishing_net");
    for _ in 0..10 {
        server.tick();
    }
    let who = beside(&mut server, band);
    let msgs = does(&mut server, &end, Touch::Do(Deed::Net, who));
    assert_eq!(bag(&server, "fish_herring"), 1);
    assert!(
        msgs.iter().any(|m| matches!(m, ServerMsg::Bag(_))),
        "{msgs:?}"
    );
    assert_eq!(server.fauna.bands.all[&band].band.many(), many - 1);
    let piece = server.reg.by_name("fish_herring").unwrap().0;
    // Nobody eats who isn't hurt.
    for _ in 0..10 {
        server.tick();
    }
    does(&mut server, &end, Touch::Eat(piece));
    assert_eq!(bag(&server, "fish_herring"), 1);
    server.hurt(0, Harm::Fall, 6);
    for _ in 0..10 {
        server.tick();
    }
    does(&mut server, &end, Touch::Eat(piece));
    assert_eq!(bag(&server, "fish_herring"), 0);
    assert_eq!(server.lives.all[&ME].health.halves, MOST - 6 + 3);
    // That was the only one.
    for _ in 0..10 {
        server.tick();
    }
    does(&mut server, &end, Touch::Eat(piece));
    assert_eq!(server.lives.all[&ME].health.halves, MOST - 6 + 3);
}

#[test]
fn made_up_catches_do_nothing() {
    let (mut server, end) = at_sea(Mode::Survival);
    give(&mut server, "fishing_net");
    let band = summon(&mut server, &end, Kind::Herring);
    let many = server.fauna.bands.all[&band].band.many();
    let when = server.ticks as f64;
    let (_, at) = nearest(&server, band);
    let member = |member, when| Who::Member { band, member, when };
    let odd = [
        member(63, when),
        member(255, when),
        member(0, f64::NAN),
        member(0, when - 500.0),
        member(0, when + 500.0),
        Who::Member {
            band: band + 9,
            member: 0,
            when,
        },
        Who::One(77),
    ];
    for who in odd {
        for how in [Deed::Net, Deed::Feed, Deed::Hit, Deed::Hold] {
            for _ in 0..9 {
                server.tick();
            }
            server.clients[0].pos = Some(at + DVec3::X * 100.0);
            does(&mut server, &end, Touch::Do(how, who));
        }
    }
    let piece = server.reg.by_name("brick_2x4").unwrap().0;
    let nowhere = [f64::NAN, f64::INFINITY, 0.0];
    for touch in [
        Touch::Free { piece, at: nowhere },
        Touch::Free {
            piece: u16::MAX,
            at: at.to_array(),
        },
        Touch::Eat(u16::MAX),
        Touch::Eat(piece),
        Touch::Cast(Some(nowhere)),
        Touch::Cast(Some(at.to_array())),
        Touch::Cast(None),
        Touch::LetGo,
    ] {
        for _ in 0..9 {
            server.tick();
        }
        does(&mut server, &end, touch);
    }
    // Too far off.
    for _ in 0..9 {
        server.tick();
    }
    let (_, at) = nearest(&server, band);
    server.clients[0].pos = Some(at + DVec3::X * 1500.0);
    let who = nearest(&server, band).0;
    does(&mut server, &end, Touch::Do(Deed::Net, who));
    assert_eq!(server.fauna.bands.all[&band].band.many(), many);
    assert!(server.fauna.animals.is_empty() && bag(&server, "fish_herring") == 0);
    // And all at once: one of a hundred counts.
    for _ in 0..9 {
        server.tick();
    }
    beside(&mut server, band);
    for k in 0..100 {
        let who = member(k % 30, server.ticks as f64);
        end.send(ClientMsg::Touch(Touch::Do(Deed::Net, who)))
            .unwrap();
    }
    server.tick();
    let left = server.fauna.bands.all[&band].band.many();
    assert!(left >= many - 1, "{left} of {many}");
}

#[test]
fn a_line_cast_into_the_sea_gets_a_bite() {
    let (mut server, end) = at_sea(Mode::Survival);
    give(&mut server, "fishing_rod");
    let band = summon(&mut server, &end, Kind::Perch);
    let many = server.fauna.bands.all[&band].band.many();
    let at = (EYE - DVec3::Z * 60.0).to_array();
    let msgs = does(&mut server, &end, Touch::Cast(Some(at)));
    let float = |m: &ServerMsg| match m {
        ServerMsg::Line(l) => Some(*l),
        _ => None,
    };
    let out = msgs.iter().find_map(float).flatten().expect("a line's out");
    assert!(out.at[1] > at[1] && !out.bite, "{out:?}");
    let mut bites = false;
    for _ in 0..30 * 60 {
        server.tick();
        let told = drain(&end).iter().filter_map(float).next_back().flatten();
        if told.is_some_and(|l| l.bite) {
            bites = true;
            break;
        }
    }
    assert!(bites, "nothing bit in a minute");
    let msgs = does(&mut server, &end, Touch::Cast(None));
    assert!(msgs.contains(&ServerMsg::Line(None)));
    assert_eq!(bag(&server, "fish_perch"), 1);
    assert!(server.fauna.bands.all[&band].band.many() < many);
    assert!(server.fauna.animals.is_empty());
}

#[test]
fn a_fish_let_go_in_a_pool_lives_there_and_in_none_it_doesnt() {
    let mut server = Server::new(1, None);
    server.set_rules(Rules::new(Mode::Survival));
    (server.fauna.on, server.fauna.wild) = (true, false);
    let foot = I64Vec3::new(0, 3000, 0);
    let end = join_as(
        &mut server,
        foot.as_dvec3() + DVec3::new(40.0, 80.0, 40.0),
        ME,
    );
    settle_in(&mut server, &end);
    let here = crate::fauna::layer_of(foot.as_dvec3());
    for k in 0..9 {
        let c = glam::IVec2::new(k % 3 - 1, k / 3 - 1);
        let tile = Tile::made(c, |_, _| (2900, None));
        server.fauna.map.tiles.insert((here, c), tile);
    }
    let floor = walled_pool(&mut server, foot, 8, &[]);
    give(&mut server, "fish_clown");
    let eye = foot.as_dvec3() + DVec3::new(40.0, 60.0, 40.0);
    server.clients[0].pos = Some(eye);
    let piece = server.reg.by_name("fish_clown").unwrap().0;
    let at = DVec3::new(25.0, floor as f64 + 9.0, 25.0).to_array();
    does(&mut server, &end, Touch::Free { piece, at });
    assert_eq!(
        (server.fauna.animals.len(), bag(&server, "fish_clown")),
        (0, 1)
    );
    let id = Orientation::IDENTITY;
    // Its walls higher, and a spring on a brick in it.
    let grey = brickstead_common::colour::DARK_GREY;
    for k in 0..8 {
        for (x, z) in [(k, -1), (k, 8), (-1, k), (8, k)] {
            let at = foot + I64Vec3::new(x * 10, 16, z * 10);
            put_piece(&mut server, "brick_1x1", grey, id, at, true);
        }
    }
    let stand = foot + I64Vec3::new(40, 4, 40);
    put_piece(&mut server, "brick_1x1", grey, id, stand, true);
    let spring = stand + I64Vec3::Y * 12;
    let colour = brickstead_common::colour::MEDIUM_BLUE;
    put_piece(&mut server, "spring", colour, id, spring, false);
    still_water(&mut server, 3000);
    server.clients[0].pos = Some(eye);
    assert!(server.world.wet_at(DVec3::from_array(at)), "it's filled");
    let msgs = does(&mut server, &end, Touch::Free { piece, at });
    assert_eq!(server.fauna.animals.len(), 1, "{msgs:?}");
    assert_eq!(bag(&server, "fish_clown"), 0);
    for _ in 0..600 {
        server.clients[0].pos = Some(eye);
        server.tick();
        let p = server.fauna.animals[0].at;
        assert!(server.world.wet_at(p), "{p}");
    }
}

#[test]
fn what_sits_on_the_bottom_is_picked_up_with_bare_hands() {
    for (kind, part) in [
        (Kind::Crab, "fish_crab"),
        (Kind::Starfish, "fish_starfish"),
        (Kind::Seahorse, "fish_seahorse"),
    ] {
        let (mut server, end) = at_sea(Mode::Survival);
        // (They're put down on the bottom, wherever that is.)
        let band = summon(&mut server, &end, kind);
        let many = server.fauna.bands.all[&band].band.many();
        let who = beside(&mut server, band);
        does(&mut server, &end, Touch::Do(Deed::Net, who));
        assert_eq!(bag(&server, part), 1, "{kind:?}");
        let left = server.fauna.bands.all.get(&band);
        assert_eq!(left.map_or(0, |b| b.band.many()), many - 1);
        assert!(server.fauna.animals.is_empty());
    }
}

/// The same with the sea's floor and its ice as they are there.
fn at_real_sea(mode: Mode) -> (Server, ClientEnd) {
    let (mut server, end) = at_sea(mode);
    let wg = brickstead_worldgen::WorldGen::new(SEED, &server.reg);
    let store = crate::ground::Store::default();
    let c = SectionPos::containing(EYE.as_i64vec3()).0;
    for k in 0..121 {
        let at = glam::IVec2::new(c.x + k % 11 - 5, c.z + k / 11 - 5);
        let slab = (Layer::Ground, at);
        let tile = crate::ground::tile(&wg, &server.reg, &store, slab, Default::default());
        server.fauna.map.tiles.insert(slab, tile);
    }
    (server, end)
}

/// The client has them 26 over it, and up to 56 higher if that's what it
/// takes to have their head out (`head_out` in its `angling.rs`).
#[test]
fn whoever_holds_on_gets_to_breathe() {
    // (Which bands come depends on when they're called.)
    let mut mates = 0;
    for (kind, n) in [Kind::Manta, Kind::Turtle]
        .into_iter()
        .flat_map(|k| (0..6).map(move |n| (k, n)))
    {
        let (mut server, end) = at_real_sea(Mode::Survival);
        for _ in 0..n {
            server.tick();
        }
        let band = summon(&mut server, &end, kind);
        beside(&mut server, band);
        // The lowest of them.
        let when = server.ticks as f64;
        let b = &server.fauna.bands.all[&band].band;
        let high = |m: &usize| b.place(*m, when).unwrap().y;
        let member = (b.members()).min_by(|a, b| high(a).total_cmp(&high(b)));
        let member = member.unwrap();
        mates += b.many() - 1;
        server.clients[0].pos = b.place(member, when);
        let who = Who::Member {
            band,
            member: member as u8,
            when,
        };
        does(&mut server, &end, Touch::Do(Deed::Hold, who));
        assert_eq!(server.fauna.bands.all[&band].holders(), 1);
        let (mut under, mut longest) = (0, 0);
        for k in 0..1500 {
            let t = server.ticks as f64;
            let b = &server.fauna.bands.all[&band].band;
            let at = b.place(member, t).unwrap() + DVec3::Y * 26.0;
            server.clients[0].pos = Some(at);
            server.tick();
            drain(&end);
            let deep = at.y + 56.0 < SEA_LEVEL as f64;
            under = if deep { under + 1 } else { 0 };
            // (Coming up from 250 down.)
            if k > 270 {
                longest = longest.max(under);
            }
        }
        let secs = longest as f64 / 30.0;
        assert!(secs < 5.0, "{kind:?} {n}: {secs} s under water");
    }
    assert!(mates > 0, "some have others with them");
}

/// Each of these hung still for 10 to 80 seconds by some wall there, as long
/// as they kept to where they'd meant to go.
#[test]
fn nothing_in_the_real_sea_hangs_about_still() {
    let mut bites = 0;
    for kind in [Kind::Shark, Kind::Manta, Kind::Tuna] {
        for y in [-250.0, -320.0, -530.0, -670.0] {
            let (mut server, end) = at_real_sea(Mode::Survival);
            let eye = EYE.with_y(y);
            server.clients[0].pos = Some(eye);
            server.tick();
            let band = summon(&mut server, &end, kind);
            let (mut was, mut still) = (DVec3::ZERO, 0);
            for _ in 0..2700 {
                server.lives.all.entry(ME).or_default().health = Default::default();
                server.clients[0].pos = Some(eye);
                server.tick();
                let sent = drain(&end);
                let bitten = sent.iter().any(|m| matches!(m, ServerMsg::Shove(_)));
                bites += bitten as usize;
                let at = server.fauna.bands.all[&band].at(server.ticks);
                still = if at.distance(was) < 0.1 { still + 1 } else { 0 };
                assert!(still < 90, "{kind:?} from {y} at {at}");
                was = at;
            }
        }
    }
    assert!(bites > 0, "and the shark bites");
}
