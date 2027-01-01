//! Builds that break under their own weight (`strain.rs`).

use brickstead_common::colour::RED;
use brickstead_common::rules::{Mode, Rules};

use super::*;

/// A world with the rule `collapse` as said, and in it an arm of `long`
/// 2 × 4 bricks that jut out of a natural one, half of each on the last.
fn arm(collapse: bool, long: i64) -> (Server, ClientEnd, Vec<Brick>) {
    let mut server = Server::new(1, None);
    server.set_rules(Rules {
        collapse,
        ..Rules::new(Mode::Creative)
    });
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    let bricks: Vec<Brick> = (0..long)
        .map(|i| {
            let natural = if i == 0 {
                BrickFlags::NATURAL
            } else {
                Default::default()
            };
            put_with(
                &mut server,
                "brick_2x4",
                RED,
                [0, i % 2 * 12, i * 20],
                natural,
            )
        })
        .collect();
    let joined = connect::connected(&server.reg, &server.world, &bricks[1]).len();
    assert_eq!(joined, 2, "it's on the one and under the next");
    server.strain(&bricks[long as usize - 1..]);
    (server, a, bricks)
}

/// How many of `bricks` are still in the world after so many seconds.
fn standing(server: &mut Server, bricks: &[Brick], secs: u32) -> usize {
    for _ in 0..secs * TICK_HZ {
        server.tick();
    }
    let there = |b: &&Brick| server.world.find(&server.reg, b.key()).is_some();
    bricks.iter().filter(there).count()
}

#[test]
fn an_arm_too_long_falls_and_a_short_one_stays() {
    let (mut server, _a, bricks) = arm(true, 10);
    assert_eq!(standing(&mut server, &bricks, 3), 10);
    let (mut server, _a, bricks) = arm(true, 30);
    // There's time to put something under it.
    assert_eq!(standing(&mut server, &bricks, 0), 30);
    for _ in 0..TICK_HZ / 2 {
        server.tick();
    }
    assert!(server.constructs.is_empty());
    let left = standing(&mut server, &bricks, 2);
    assert!((1..5).contains(&left), "{left} are left");
    let fell: Vec<_> = server.constructs.iter().map(|c| c.bricks.len()).collect();
    assert_eq!(fell.iter().sum::<usize>(), 30 - left);
    // (Of two joints that bear as good as the same both may go.)
    assert!(fell[0] >= 25, "the rest falls as one: {fell:?}");
}

#[test]
fn nothing_breaks_under_its_weight_where_the_rule_is_off() {
    let (mut server, _a, bricks) = arm(false, 30);
    assert_eq!(standing(&mut server, &bricks, 3), 30);
}

#[test]
fn what_hangs_on_both_ends_holds_till_one_goes() {
    let (mut server, _a, bricks) = arm(true, 25);
    let end = [0, 0, 25 * 20];
    let end = put_with(
        &mut server,
        "brick_2x4",
        RED,
        [0, 12, end[2]],
        BrickFlags::NATURAL,
    );
    assert_eq!(standing(&mut server, &bricks, 3), 25);
    server.break_bricks(&[end]);
    assert!(standing(&mut server, &bricks, 3) < 5);
}
