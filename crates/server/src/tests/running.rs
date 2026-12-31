//! Running the server from the menus (`running.rs`).

use brickstead_common::auth::{self, Player};
use brickstead_common::protocol::running::{
    Admin, Deed, Listed, Look, PAGE, People, Person, Show, Standing,
};
use brickstead_common::rules::{Mode, Rules};

use super::*;

/// Player `n`, who comes from an address of their own.
fn who(n: u8) -> Player {
    Player {
        id: [n; 16],
        name: format!("Guest{n}"),
    }
}

fn guest(server: &mut Server, n: u8) -> ClientEnd {
    let end = server.join(who(n), [10, 0, 0, n].into()).unwrap();
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    end
}

/// Ticks till all's been told, by the thread that sends it too.
fn while_told(server: &mut Server, end: &ClientEnd) -> Vec<ServerMsg> {
    for _ in 0..12 {
        server.tick();
    }
    if let Some(post) = &server.post {
        let (mine, last) = in_process();
        post.send(vec![(last.sender(), vec![ServerMsg::Chat(String::new())])]);
        mine.recv().unwrap();
    }
    std::iter::from_fn(|| end.try_recv().ok().flatten()).collect()
}

fn ask(server: &mut Server, end: &ClientEnd, what: Admin) -> Vec<ServerMsg> {
    end.send(ClientMsg::Admin(what)).unwrap();
    while_told(server, end)
}

/// What came of `deed`, done to `who` as asked for from the menus.
fn deal(server: &mut Server, end: &ClientEnd, who: &str, deed: Deed) -> String {
    let who = who.to_string();
    let said = ask(server, end, Admin::Do { who, deed });
    done(&said).join("; ")
}

fn done(said: &[ServerMsg]) -> Vec<String> {
    let done = said.iter().filter_map(|m| match m {
        ServerMsg::Done(line) => Some(line.clone()),
        _ => None,
    });
    done.collect()
}

fn people(said: &[ServerMsg]) -> Option<People> {
    let mut all = said.iter().filter_map(|m| match m {
        ServerMsg::People(p) => Some(p.clone()),
        _ => None,
    });
    all.next_back()
}

fn look(server: &mut Server, end: &ClientEnd, show: Show, find: &str) -> Option<People> {
    let said = ask(server, end, Admin::Look(Some(Look::new(show, find, 0))));
    people(&said)
}

fn names(people: &People) -> Vec<&str> {
    (people.some.iter())
        .map(|l| match l {
            Listed::Player(p) => p.name.as_str(),
            Listed::Address(ip) => ip.as_str(),
        })
        .collect()
}

fn only(people: &People) -> &Person {
    match &people.some[..] {
        [Listed::Player(p)] => p,
        other => panic!("{other:?}"),
    }
}

fn standing(said: &[ServerMsg]) -> Option<Standing> {
    let mut all = said.iter().filter_map(|m| match m {
        ServerMsg::Standing(s) => Some(*s),
        _ => None,
    });
    all.next_back()
}

/// A server with an op, a guest and somebody banned who has been there.
fn world() -> (Server, ClientEnd, ClientEnd) {
    let mut server = Server::new(1, None);
    let op = guest(&mut server, 1);
    let other = guest(&mut server, 2);
    server.access.set_op(&who(1), true);
    server.access.claim_name(&who(3)).unwrap();
    server.access.ban(&who(3), "griefing", "Guest1");
    server.access.ban_ip([10, 9, 9, 9].into(), "Guest1");
    while_told(&mut server, &op);
    while_told(&mut server, &other);
    (server, op, other)
}

#[test]
fn who_is_no_op_gets_nothing_done_and_hears_of_nobody_but_who_is_here() {
    let (mut server, _op, other) = world();
    let before = (*server.rules(), server.access.changes());
    let deeds = [
        Deed::Op,
        Deed::Deop,
        Deed::Kick { why: String::new() },
        Deed::Ban { why: String::new() },
        Deed::Pardon,
        Deed::Allow,
        Deed::Disallow,
        Deed::BanIp,
        Deed::Forget,
        Deed::Mode(Some(Mode::Creative)),
    ];
    for deed in deeds {
        for n in 1..=3 {
            let said = deal(&mut server, &other, &who(n).name, deed.clone());
            assert_eq!(said, "only ops can do that");
        }
    }
    for what in [
        Admin::Allowlist(true),
        Admin::PardonIp("10.9.9.9".into()),
        Admin::Rule {
            name: "fighting".into(),
            value: "on".into(),
        },
        Admin::Mode(Some(Mode::Survival)),
        Admin::Mode(Some(Mode::Spectator)),
    ] {
        let said = done(&ask(&mut server, &other, what)).join("; ");
        assert!(said.starts_with("only ops can"), "{said}");
    }
    assert_eq!((*server.rules(), server.access.changes()), before);
    assert_eq!(server.clients.len(), 2);

    for show in [
        Show::All,
        Show::Banned,
        Show::Ops,
        Show::Allowed,
        Show::One([3; 16]),
        Show::One([1; 16]),
    ] {
        let told = look(&mut server, &other, show, "").unwrap();
        let plain = |n: u8| {
            Listed::Player(Person {
                name: who(n).name,
                here: true,
                you: n == 2,
                ..Default::default()
            })
        };
        assert_eq!(told.some, [plain(1), plain(2)], "{show:?}");
        assert_eq!((told.count, told.allowlist), (2, None));
    }
}

#[test]
fn deeds_from_the_menus_do_what_their_commands_do() {
    let (mut server, op, _other) = world();
    let one = |server: &mut Server, n: u8| {
        let told = look(server, &op, Show::One([n; 16]), "").unwrap();
        only(&told).clone()
    };
    let eve = one(&mut server, 3);
    assert!(!eve.here && eve.ban.unwrap().why == "griefing");
    // By name or by id.
    let id = auth::uuid(&[3; 16]);
    let said = deal(&mut server, &op, &id, Deed::Pardon);
    assert_eq!(said, "Guest3 may join again");
    assert_eq!(one(&mut server, 3).ban, None);
    let guest = who(2).name;
    deal(&mut server, &op, &guest, Deed::Allow);
    assert!(one(&mut server, 2).allowed);
    deal(&mut server, &op, &guest, Deed::Disallow);
    assert!(!one(&mut server, 2).allowed);
    let creative = Deed::Mode(Some(Mode::Creative));
    deal(&mut server, &op, &auth::uuid(&[2; 16]), creative);
    assert_eq!(one(&mut server, 2).mode, Some(Mode::Creative));
    deal(&mut server, &op, &guest, Deed::Mode(None));
    assert_eq!(one(&mut server, 2).mode, None);
    // An op isn't banned before they're none any more.
    deal(&mut server, &op, &guest, Deed::Op);
    assert!(one(&mut server, 2).op);
    let ban = || Deed::Ban {
        why: "  no\u{7} manners ".into(),
    };
    assert!(deal(&mut server, &op, &guest, ban()).contains("/ops remove"));
    deal(&mut server, &op, &guest, Deed::Deop);
    assert!(deal(&mut server, &op, &guest, ban()).starts_with("banned Guest2"));
    let banned = one(&mut server, 2);
    assert!(!banned.here);
    let ban = banned.ban.unwrap();
    assert_eq!(
        (ban.why.as_str(), ban.by.as_str()),
        ("no manners", "Guest1")
    );
    let free = deal(&mut server, &op, &guest, Deed::Forget);
    assert!(free.contains("free") && server.access.find(&guest).is_none());

    let said = ask(&mut server, &op, Admin::Allowlist(true));
    assert_eq!(done(&said), ["the allowlist is on"]);
    let all = look(&mut server, &op, Show::Allowed, "").unwrap();
    assert_eq!((all.allowlist, all.count), (Some(true), 0));
    ask(&mut server, &op, Admin::Allowlist(false));
    let kicked = guest_kicked(&mut server, &op);
    assert_eq!(kicked, "you were kicked: go to bed");
}

/// What somebody hears who's kicked with a reason, by their id.
fn guest_kicked(server: &mut Server, op: &ClientEnd) -> String {
    let end = guest(server, 4);
    while_told(server, &end);
    let why = "go to bed".to_string();
    let said = deal(server, op, &auth::uuid(&[4; 16]), Deed::Kick { why });
    assert_eq!(said, "kicked Guest4");
    let last = while_told(server, &end).pop();
    match last {
        Some(ServerMsg::Kicked(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn addresses_are_banned_and_pardoned_and_never_told_of_otherwise() {
    let (mut server, op, _other) = world();
    let told = look(&mut server, &op, Show::Banned, "").unwrap();
    assert_eq!(names(&told), ["10.9.9.9", "Guest3"]);
    let here = look(&mut server, &op, Show::Here, "").unwrap();
    assert_eq!(names(&here), ["Guest1", "Guest2"]);
    let may: Vec<bool> = (here.some.iter())
        .map(|l| matches!(l, Listed::Player(p) if p.can_ban_ip))
        .collect();
    assert_eq!(may, [false, true], "not their own");
    let said = deal(&mut server, &op, &who(2).name, Deed::BanIp);
    assert_eq!(said, "banned 10.0.0.2");
    assert_eq!(server.clients.len(), 1);
    for ip in ["10.0.0.2", "10.9.9.9"] {
        let said = ask(&mut server, &op, Admin::PardonIp(ip.into()));
        assert_eq!(done(&said), [format!("{ip} may join again")]);
    }
    let told = look(&mut server, &op, Show::Banned, "").unwrap();
    assert_eq!(names(&told), ["Guest3"]);
}

#[test]
fn an_open_list_follows_what_others_change_and_a_closed_one_does_not() {
    let (mut server, op, _other) = world();
    look(&mut server, &op, Show::All, "").unwrap();
    assert_eq!(people(&while_told(&mut server, &op)), None, "nothing new");
    server.console("ops add Guest2");
    let told = people(&while_told(&mut server, &op)).unwrap();
    let is_op = |l: &Listed| matches!(l, Listed::Player(p) if p.name == "Guest2" && p.op);
    assert!(told.some.iter().any(is_op));
    let _third = guest(&mut server, 5);
    let told = people(&while_told(&mut server, &op)).unwrap();
    assert!(names(&told).contains(&"Guest5"));
    ask(&mut server, &op, Admin::Look(None));
    server.console("ops remove Guest2");
    assert_eq!(people(&while_told(&mut server, &op)), None);
    // Who's no op any more sees no more than others do.
    look(&mut server, &op, Show::Banned, "").unwrap();
    server.console("ops remove Guest1");
    let told = while_told(&mut server, &op);
    assert!(!standing(&told).unwrap().op);
    assert_eq!(
        names(&people(&told).unwrap()),
        ["Guest1", "Guest2", "Guest5"]
    );
}

#[test]
fn hundreds_who_have_been_here_come_a_page_at_a_time() {
    let (mut server, op, _other) = world();
    for n in 0..500u16 {
        let mut id = [7; 16];
        id[..2].copy_from_slice(&n.to_le_bytes());
        let name = format!("Visitor{n:03}");
        server.access.claim_name(&Player { id, name }).unwrap();
    }
    let told = look(&mut server, &op, Show::All, "").unwrap();
    assert_eq!((told.count, told.some.len()), (503, PAGE));
    assert_eq!(names(&told)[..3], ["Guest1", "Guest2", "Guest3"]);
    let last = Look::new(Show::All, "", 448);
    let told = people(&ask(&mut server, &op, Admin::Look(Some(last)))).unwrap();
    assert_eq!(names(&told).last(), Some(&"Visitor499"));
    let told = look(&mut server, &op, Show::All, "sitor49").unwrap();
    assert_eq!((told.count, names(&told)[0]), (10, "Visitor490"));
}

#[test]
fn rules_change_from_the_menus_and_everyone_hears_of_it() {
    let (mut server, op, other) = world();
    let rule = |name: &str, value: &str| Admin::Rule {
        name: name.into(),
        value: value.into(),
    };
    let said = ask(&mut server, &op, rule("mode", "survival"));
    assert_eq!(done(&said), ["mode is survival"]);
    assert_eq!(standing(&said).unwrap().world, Mode::Survival);
    let said = while_told(&mut server, &other);
    let line = "Guest1 changed the rules: mode is survival";
    assert!(said.contains(&ServerMsg::Chat(line.into())));
    let said = ask(&mut server, &op, rule("debris", "24"));
    assert_eq!(standing(&said).unwrap().debris, Some(24));
    let said = ask(&mut server, &op, rule("debris", "never"));
    assert!(done(&said)[0].contains("it can be"));
    assert_eq!(server.upkeep().debris, Some(24));
}

#[test]
fn players_choose_their_mode_as_far_as_they_may() {
    let (mut server, op, other) = world();
    server.set_rules(Rules {
        spectating: true,
        ..Rules::new(Mode::Survival)
    });
    let told = standing(&while_told(&mut server, &other)).unwrap();
    assert!(!told.op && told.may_spectate);
    assert_eq!(told.modes(), [Mode::Spectator]);
    let said = ask(&mut server, &other, Admin::Mode(Some(Mode::Spectator)));
    assert_eq!(standing(&said).unwrap().own, Some(Mode::Spectator));
    // Looking on, they still can.
    let said = ask(&mut server, &other, Admin::Mode(None));
    assert_eq!(standing(&said).unwrap().own, None);
    ask(&mut server, &other, Admin::Mode(Some(Mode::Creative)));
    assert!(server.survives(1));
    // Once an op has set it, it isn't theirs to choose.
    let creative = Deed::Mode(Some(Mode::Creative));
    deal(&mut server, &op, &who(2).name, creative);
    let told = standing(&while_told(&mut server, &other)).unwrap();
    assert!(!told.may_spectate && told.modes().is_empty());
    let said = ask(&mut server, &op, Admin::Mode(Some(Mode::Creative)));
    assert_eq!(standing(&said).unwrap().own, Some(Mode::Creative));
}

#[test]
fn the_host_runs_their_world_and_nobody_can_do_them_harm() {
    let mut server = Server::new(1, None);
    let host = join_as(&mut server, DVec3::ZERO, [9; 16]);
    let _other = guest(&mut server, 1);
    server.access.set_op(&who(1), true);
    while_told(&mut server, &host);
    let told = look(&mut server, &host, Show::Here, "player").unwrap();
    let them = only(&told);
    assert!(them.host && them.you && them.op && !them.can_ban_ip);
    let id = auth::uuid(&[9; 16]);
    let kick = Deed::Kick { why: String::new() };
    assert!(deal(&mut server, &host, &id, kick).contains("isn't here"));
    let creative = Deed::Mode(Some(Mode::Survival));
    deal(&mut server, &host, &id, creative);
    assert!(server.survives(0));
}

#[test]
fn a_dedicated_server_says_which_rules_its_settings_hold() {
    let mut server = Server::new(1, None);
    server.dedicated(vec!["mode".into()]);
    let a = guest(&mut server, 1);
    let said = while_told(&mut server, &a);
    assert!(said.contains(&ServerMsg::Dedicated(vec!["mode".into()])));
}

#[test]
fn no_more_is_done_at_once_than_somebody_would_ask() {
    let (mut server, op, _other) = world();
    for k in 0..500 {
        let who = who(2).name;
        let deed = if k % 2 == 0 {
            Deed::Allow
        } else {
            Deed::Disallow
        };
        op.send(ClientMsg::Admin(Admin::Do { who, deed })).unwrap();
        op.send(ClientMsg::Admin(Admin::Look(Some(Look::new(
            Show::All,
            "",
            k,
        )))))
        .unwrap();
    }
    let said = while_told(&mut server, &op);
    let answers = done(&said).len();
    assert!((8..=9).contains(&answers), "{answers}");
    let lists = said.iter().filter(|m| matches!(m, ServerMsg::People(_)));
    assert!(lists.count() <= 2);
    // And a while later they may again.
    for _ in 0..100 {
        server.tick();
    }
    let guest = who(2).name;
    assert!(deal(&mut server, &op, &guest, Deed::Allow).contains("allowlist"));
}
