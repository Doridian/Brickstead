//! The world's rules.

use brickstead_common::rules::{Mode, Rules};

use super::*;

#[test]
fn rules_are_told_changed_by_ops_and_kept() {
    let (dir, saves) = temp_saves("rules");
    let told = |end: &ClientEnd| -> Vec<Rules> {
        (drain(end).into_iter())
            .filter_map(|m| match m {
                ServerMsg::Rules(r) => Some(r),
                _ => None,
            })
            .collect()
    };
    {
        let mut server = Server::new(1, Some(saves()));
        let host = join(&mut server, DVec3::ZERO);
        server.tick();
        // A world from before there were any.
        assert_eq!(told(&host), [Rules::default()]);
        host.send(ClientMsg::Chat("/rule mode survival".into()))
            .unwrap();
        host.send(ClientMsg::Chat("/rule mode hard".into()))
            .unwrap();
        server.tick();
        let now = told(&host);
        assert!(now.len() == 1 && now[0].mode == Mode::Survival);
        // Who isn't an op can look, not change.
        assert!(server.rule(None, &["mode"]).contains("survival"));
        assert!(
            server
                .rule(None, &["mode", "creative"])
                .contains("only ops")
        );
        assert!(server.rules().survival());
    }
    let server = Server::new(1, Some(saves()));
    assert!(server.rules().survival());
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Somebody who sends for a tornado is told if the rules have it break
/// nothing, and which would do it.
#[test]
fn whoever_asks_for_a_tornado_hears_that_the_rules_have_it_break_nothing() {
    let mut server = Server::new(1, None);
    let host = join(&mut server, DVec3::ZERO);
    let mut says = |line: &str| -> String {
        host.send(ClientMsg::Chat(line.into())).unwrap();
        // (Nobody may chat all the time.)
        for _ in 0..20 {
            server.tick();
        }
        let said = drain(&host).into_iter().filter_map(|m| match m {
            ServerMsg::Chat(line) => Some(line),
            _ => None,
        });
        said.collect::<Vec<_>>().join(" ")
    };
    assert!(says("/weather tornado").contains("Storms break nothing here"));
    says("/rule storms damage");
    for line in ["/weather tornado", "/weather hurricane"] {
        let said = says(line);
        assert!(!said.is_empty() && !said.contains("nothing"), "{said}");
    }
    assert!(!says("/weather storm").contains("nothing"));
}

/// One player can build in creative in a survival world, and goes back to
/// surviving with what they had; the others don't notice.
#[test]
fn one_player_can_be_in_creative_in_a_survival_world() {
    let mode = |end: &ClientEnd| -> Option<Mode> {
        let all = drain(end);
        let rules = |m: &ServerMsg| match m {
            ServerMsg::Rules(r) => Some(r.mode),
            _ => None,
        };
        all.iter().filter_map(rules).next_back()
    };
    let mut server = Server::new(1, None);
    server.set_rules(Rules::new(Mode::Survival));
    let a = join(&mut server, DVec3::ZERO);
    let b = join(&mut server, DVec3::ZERO);
    server.tick();
    assert_eq!(
        (mode(&a), mode(&b)),
        (Some(Mode::Survival), Some(Mode::Survival))
    );
    let say = |server: &mut Server, s: &str| {
        // (One line a while: the chat takes no more.)
        for _ in 0..TICK_HZ {
            server.tick();
        }
        a.send(ClientMsg::Chat(s.into())).unwrap();
        server.tick();
    };
    say(&mut server, "/gamemode creative");
    assert_eq!((mode(&a), mode(&b)), (Some(Mode::Creative), None));
    assert!(!server.survives(0) && server.survives(1));
    server.hurt(0, brickstead_common::survival::health::Harm::Fall, 4);
    server.tick();
    let hurt = |m: &ServerMsg| matches!(m, ServerMsg::Health(..));
    assert!(!drain(&a).iter().any(hurt), "nothing hurts in creative");
    // The world's other rules reach them as before, but not its mode.
    server.set_rules(Rules {
        fighting: true,
        ..Rules::new(Mode::Survival)
    });
    server.tick();
    assert_eq!(mode(&a), Some(Mode::Creative));
    say(&mut server, "/gamemode sideways");
    assert!(!server.survives(0));
    say(&mut server, "/gamemode world");
    assert!(server.survives(0));
    let all = drain(&a);
    assert!(all.iter().any(hurt), "they're told how they are");
}
