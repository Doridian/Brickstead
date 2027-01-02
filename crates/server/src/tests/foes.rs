//! What foes do to players and to what stands in the world, by the rules.

use brickstead_common::colour::{self, METAL};
use brickstead_common::rules::{Crashes, Mode, Rules};
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::health::{Harm, MOST};

use super::*;
use crate::fauna::Fauna;
use crate::fauna::foes::Deed;
use brickstead_common::fauna::{Blow, GIVES, How, On, Species};

/// What foes have done is seen to, and what their blows cracked gives.
fn see_through(server: &mut Server) {
    server.see_to_foes();
    server.ticks += GIVES;
    server.see_to_foes();
}

fn rules(ravages: Crashes) -> Rules {
    Rules {
        ravages,
        // (They're all near the middle, where it's calm else.)
        danger: false,
        ..Rules::new(Mode::Survival)
    }
}

/// A wall up by a player, half of it built and half of it the land's, after
/// blows enough to bring it all down: how many bricks of each are left.
fn left(rules: Rules) -> (usize, usize) {
    let mut server = Server::new(1, None);
    server.set_rules(rules);
    let brick = tower_brick(&mut server, 0);
    let foot = brick.position() + I64Vec3::new(200, 1500, 0);
    let mut wall = Vec::new();
    for up in 0..6 {
        for natural in [false, true] {
            let w = WireBrick {
                pos: (foot + I64Vec3::new(natural as i64 * 40, up * 12, 0)).to_array(),
                ..brick
            };
            let mut b = w.brick(&server.reg).unwrap();
            b.flags = if natural {
                BrickFlags::NATURAL
            } else {
                BrickFlags::default()
            };
            server.load_around(server.reach(&b));
            server.world.place(&server.reg, b).unwrap();
            wall.push(b);
        }
    }
    server.brief_foes();
    for _ in 0..40 {
        server.brief_foes();
        for _ in 0..30 {
            server.brief_foes();
        }
        let at = foot.as_dvec3() + DVec3::new(40.0, 36.0, 10.0);
        let deeds = &mut server.fauna.foes.deeds;
        deeds.push(Deed::Lands { at, strength: 8.0 });
        see_through(&mut server);
    }
    let there = |natural: bool| {
        let of = wall
            .iter()
            .filter(|b| b.flags.contains(BrickFlags::NATURAL) == natural);
        of.filter(|b| server.world.find(&server.reg, b.key()).is_some())
            .count()
    };
    (there(false), there(true))
}

#[test]
fn foes_break_what_the_rules_let_them() {
    assert_eq!(left(rules(Crashes::Nothing)), (6, 6));
    assert_eq!(left(rules(Crashes::Builds)), (0, 6));
    assert_eq!(left(rules(Crashes::Everything)), (0, 0));
    // Nor is there anything to it without hostiles, or in a creative world.
    let off = Rules {
        hostiles: false,
        ..rules(Crashes::Nothing)
    };
    assert_eq!(left(off), (6, 6));
}

/// While a great deal's falling they bring nothing more down.
#[test]
fn foes_wait_while_a_lot_is_falling() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Everything));
    let brick = tower_brick(&mut server, 0);
    let mut loose = Vec::new();
    for k in 0..90 {
        let w = WireBrick {
            pos: (brick.position() + I64Vec3::new(k % 10 * 60, 3000, k / 10 * 60)).to_array(),
            ..brick
        };
        let b = w.brick(&server.reg).unwrap();
        server.load_around(server.reach(&b));
        server.world.place(&server.reg, b).unwrap();
        loose.push(b);
    }
    for _ in 0..200 {
        server.brief_foes();
    }
    let at = brick.position().as_dvec3();
    let strength = 8.0;
    server.detach_unsupported(loose, None);
    server.all_fall();
    let before = server.fauna.foes.spare;
    server.fauna.foes.deeds.push(Deed::Lands { at, strength });
    see_through(&mut server);
    assert_eq!(server.fauna.foes.spare, before);
    server.constructs.clear();
    server.fauna.foes.deeds.push(Deed::Lands { at, strength });
    see_through(&mut server);
    assert!(server.fauna.foes.spare < before);
}

/// Where nothing's been made yet a blow waits for it, and the tick doesn't.
#[test]
fn a_blow_waits_for_the_land_it_breaks() {
    let mut server = Server::new(1, None);
    server.work_ahead();
    server.set_rules(rules(Crashes::Everything));
    let ground = server.wg.surface_height(5000, 5000) as f64;
    let at = DVec3::new(5000.0, ground, 5000.0);
    let _a = join(&mut server, at + DVec3::Y * 60.0);
    server.tick();
    let strength = 8.0;
    let there = SectionPos::containing(at.as_i64vec3());
    assert!(!server.loaded.contains(&there));
    for _ in 0..200 {
        server.brief_foes();
    }
    // (As much as it can be: it only gets less by breaking something.)
    let before = server.fauna.foes.spare;
    server.fauna.foes.deeds.push(Deed::Lands { at, strength });
    server.see_to_foes();
    assert!(!server.loaded.contains(&there), "made in the tick");
    let start = std::time::Instant::now();
    while server.fauna.foes.spare >= before && start.elapsed().as_secs() < 60 {
        for l in &mut server.fauna.foes.landing {
            l.tries = 45;
        }
        server.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(server.fauna.foes.spare < before, "nothing broke");
}

/// However many there are at it, so much goes in a second and no more.
#[test]
fn what_they_break_in_a_second_is_bounded() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Everything));
    let brick = tower_brick(&mut server, 0);
    let at = brick.position().as_dvec3();
    server.load_around(server.reach(&brick.brick(&server.reg).unwrap()));
    for _ in 0..200 {
        server.brief_foes();
    }
    let before = server.fauna.foes.spare;
    for _ in 0..50 {
        let strength = 500.0;
        server.fauna.foes.deeds.push(Deed::Lands { at, strength });
    }
    see_through(&mut server);
    let gone = before - server.fauna.foes.spare;
    assert!(gone > 0.0 && gone <= before, "{gone} of {before}");
    assert!((0.0..=60.0).contains(&before));
}

/// Those near are told of a blow as it falls, and a moment later of the
/// bricks that went, in their colours; those far off of nothing.
#[test]
fn bricks_crack_before_they_give_and_all_near_are_told() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Everything));
    let brick = tower_brick(&mut server, 0);
    let at = brick.position().as_dvec3();
    let near = [90.0, 400.0].map(|up| join(&mut server, at + DVec3::Y * up));
    let far = join(&mut server, at + DVec3::X * 9000.0);
    let b = brick.brick(&server.reg).unwrap();
    server.load_around(server.reach(&b));
    server.world.place(&server.reg, b).unwrap();
    for _ in 0..150 {
        server.tick();
        for a in near.iter().chain([&far]) {
            drain(a);
        }
    }
    server.fauna.foes.spare = 60.0;
    let blow = Blow {
        strength: 8.0,
        ..Blow::new(How::Club, On::Bricks, at, DVec3::X)
    };
    let lands = Deed::Lands { at, strength: 8.0 };
    server.fauna.foes.deeds.extend([Deed::Falls(blow), lands]);
    server.see_to_foes();
    server
        .clients
        .iter_mut()
        .for_each(crate::players::Client::flush);
    let told = |a: &ClientEnd| {
        let all = drain(a).into_iter().filter_map(|m| match m {
            ServerMsg::Blows(b) => Some(b),
            _ => None,
        });
        all.collect::<Vec<_>>()
    };
    let there = |s: &Server| s.world.find(&s.reg, brick.brick(&s.reg).unwrap().key());
    assert!(there(&server).is_some(), "gone at once");
    for a in &near {
        let all = told(a);
        assert_eq!(all.len(), 1);
        assert_eq!((&all[0].fell[..], all[0].gave.len()), (&[blow][..], 0));
    }
    server.ticks += GIVES;
    server.see_to_foes();
    server
        .clients
        .iter_mut()
        .for_each(crate::players::Client::flush);
    assert!(there(&server).is_none(), "still there");
    for a in &near {
        let all = told(a);
        assert_eq!((all.len(), all[0].fell.len()), (1, 0));
        let gave: Vec<_> = all[0].gave[0].bricks().collect();
        assert!(gave.iter().any(|b| b.1 == brick.colour), "{gave:?}");
    }
    assert!(told(&far).is_empty());
}

#[test]
fn a_blow_of_theirs_hurts_and_says_whose_it_was() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Nothing));
    let brick = tower_brick(&mut server, 0);
    let a = join(&mut server, brick.position().as_dvec3() + DVec3::Y * 90.0);
    settle_in(&mut server, &a);
    let client = server.clients[0].id;
    server.fauna.foes.deeds.push(Deed::Hurt {
        client,
        by: Species::RustHound,
        halves: 3,
        push: DVec3::X * 100.0,
    });
    server.see_to_foes();
    server.tick();
    let told = ServerMsg::Health(MOST - 3, Some(Harm::Foe(Species::RustHound)));
    let msgs = drain(&a);
    assert!(msgs.contains(&told), "{msgs:?}");
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::Shove(_))));
    let line = Harm::Foe(Species::RustHound).told("Ann");
    assert_eq!(line, "Ann was torn up by a rust hound");
}

#[test]
fn whoever_beats_one_gets_something_for_it() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Nothing));
    let brick = tower_brick(&mut server, 0);
    let a = join(&mut server, brick.position().as_dvec3() + DVec3::Y * 90.0);
    settle_in(&mut server, &a);
    let client = server.clients[0].id;
    let species = Species::Wrecker;
    let deed = Deed::Beaten {
        client,
        species,
        variant: 0,
        grade: 0,
        took: None,
    };
    server.fauna.foes.deeds.push(deed);
    server.see_to_foes();
    let bag = &server.life(0).unwrap().bag;
    assert!(bag.has(METAL) > 0 && bag.holds("gold_bar"));
}

/// A tenth of what there's most of, if that's worth it.
#[test]
fn what_a_snatchbox_took_is_back_once_its_beaten() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Nothing));
    let brick = tower_brick(&mut server, 0);
    let a = join(&mut server, brick.position().as_dvec3() + DVec3::Y * 90.0);
    settle_in(&mut server, &a);
    let client = server.clients[0].id;
    let bag = |s: &mut Server, n: u32| {
        let bag = &mut s.life(0).unwrap().bag;
        bag.stuff.clear();
        bag.stuff.extend([(METAL.0, n), (colour::ROCK.0, n / 2)]);
    };
    let deed = Deed::Snatches { client, by: 7 };
    bag(&mut server, 100);
    server.fauna.foes.deeds.push(deed);
    server.see_to_foes();
    assert_eq!(server.life(0).unwrap().bag.has(METAL), 100);
    bag(&mut server, 2000);
    let deed = Deed::Snatches { client, by: 7 };
    server.fauna.foes.deeds.push(deed);
    server.see_to_foes();
    assert_eq!(server.life(0).unwrap().bag.has(METAL), 1800);
    let deed = Deed::Beaten {
        client,
        species: Species::Snatchbox,
        variant: 1,
        grade: 0,
        took: Some((METAL.0, 200)),
    };
    server.fauna.foes.deeds.push(deed);
    server.see_to_foes();
    // (A goal reached may give some as well.)
    assert!(server.life(0).unwrap().bag.has(METAL) >= 2000);
}

/// In a creative world there's nothing they'd do.
#[test]
fn foes_leave_those_in_a_creative_world_alone() {
    let mut server = Server::new(1, None);
    let mut creative = Rules::new(Mode::Creative);
    (creative.hostiles, creative.ravages) = (true, Crashes::Everything);
    server.set_rules(creative);
    server.brief_foes();
    assert!(!server.fauna.foes.on);
    let feet = DVec3::ZERO;
    let w = Fauna::watcher(1, [1; 16], feet, 0.0);
    assert!(!w.prey);
}

/// Whoever has a mode of their own is prey by that, not by the world's.
#[test]
fn foes_go_by_the_players_own_mode() {
    let mut server = Server::new(1, None);
    server.set_rules(rules(Crashes::Nothing));
    let brick = tower_brick(&mut server, 0);
    let a = join(&mut server, brick.position().as_dvec3() + DVec3::Y * 90.0);
    settle_in(&mut server, &a);
    let client = server.clients[0].id;
    let player = server.clients[0].player.unwrap();
    server.brief_foes();
    assert!(server.is_prey(0) && server.fauna.foes.on);
    server.change_modes(|s| {
        s.access
            .set_mode(player, "Ann", Some(Mode::Creative), false);
    });
    server.brief_foes();
    assert!(!server.is_prey(0) && !server.fauna.foes.on);
    drain(&a);
    server.fauna.foes.deeds.push(Deed::Hurt {
        client,
        by: Species::Cinder,
        halves: 2,
        push: DVec3::X * 100.0,
    });
    server.see_to_foes();
    let shoved = |m: &ServerMsg| matches!(m, ServerMsg::Shove(_));
    assert!(!drain(&a).iter().any(shoved));
}

/// All of it together, on the land as it is: somebody in a hut of bricks,
/// and a wrecker that has seen them. How many of the hut's bricks are gone
/// after a while.
fn hut_after(ravages: Crashes) -> usize {
    let mut server = Server::new(1, None);
    server.work_ahead();
    server.fauna.on = true;
    server.fauna.wild = false;
    server.set_rules(rules(ravages));
    // On level land of its own, well over what's there.
    let floor = server.wg.surface_height(0, 0) / 4 * 4 + 600;
    let feet = DVec3::new(0.0, floor as f64 + 4.0, 0.0);
    let reg = ShapeRegistry::builtin();
    let mut at_once = crate::edits::Changing::default();
    let mut put = |server: &mut Server, name: &str, at: I64Vec3, natural: bool| {
        let mut b = piece(&reg, name, colour::RED, Orientation::IDENTITY, at);
        if natural {
            b.flags = BrickFlags::NATURAL;
        }
        server.load_around(server.reach(&b));
        server.put_one_in(b, &mut at_once).ok().map(|_| b)
    };
    for x in -8..8 {
        for z in -8..8 {
            let at = I64Vec3::new(x * 80, floor, z * 80);
            put(&mut server, "plate_8x8", at, true).expect("room for the floor");
        }
    }
    let mut hut = Vec::new();
    for up in 0..8 {
        for k in -6..6 {
            let y = floor + 4 + up * 12;
            for (x, z) in [(k * 20, -120), (k * 20, 120), (-120, k * 20), (120, k * 20)] {
                let at = I64Vec3::new(x, y, z);
                hut.extend(put(&mut server, "brick_2x2", at, false));
            }
        }
    }
    server.all_changed(at_once);
    let a = join(&mut server, feet + DVec3::Y * 50.0);
    let start = std::time::Instant::now();
    let wide = brickstead_common::layer::slab(SectionPos::containing(feet.as_i64vec3()));
    while !server.fauna.map.tiles.contains_key(&wide) && start.elapsed().as_secs() < 60 {
        server.tick();
        drain(&a);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for t in 0..30 * 60 {
        // (They stay, however hurt.)
        server.life(0).unwrap().health = Default::default();
        if t == 200 {
            let now = server.fauna_now();
            let at = DVec3::new(0.0, (floor + 4) as f64, 330.0);
            let g = server.fauna.settle(now, Species::Wrecker, 0, at);
            let client = server.clients[0].id;
            server.fauna.set_on(g.expect("there's room"), client, now);
        }
        server.tick();
        drain(&a);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let there = |b: &&Brick| server.world.find(&server.reg, b.key()).is_some();
    hut.len() - hut.iter().filter(there).count()
}

#[test]
fn a_wrecker_breaks_into_a_hut_only_where_it_may() {
    assert_eq!(hut_after(Crashes::Nothing), 0);
    let gone = hut_after(Crashes::Builds);
    assert!(gone >= 5, "{gone}");
}
