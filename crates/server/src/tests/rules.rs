//! The world's rules.

use superbrick_common::rules::{Mode, Rules};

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
