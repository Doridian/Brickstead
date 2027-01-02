//! Tests of the screens for running a game.

use brickstead_common::protocol::running::{self as wire, PAGE};
use brickstead_server::Upkeep;
use glam::Vec2;

use super::*;
use crate::ui::menu::Hit;

const SIZE: Vec2 = Vec2::new(1280.0, 800.0);

/// Paused in a game where we may do so much.
fn paused(op: bool, may_spectate: bool) -> Menu {
    let mut m = Menu::closed();
    m.stand(Some(Standing {
        op,
        may_spectate,
        own: None,
        world: Mode::Survival,
        debris: None,
    }));
    m.running.rules = Rules::new(Mode::Survival);
    m.show(Screen::Pause);
    m
}

fn has(m: &mut Menu, p: Press) -> bool {
    m.draw(SIZE, true);
    m.hits
        .iter()
        .any(|h| h.1 == Hit::Button(Button::Running(p)))
}

fn click(m: &mut Menu, hit: Hit) -> Vec<Admin> {
    m.draw(SIZE, true);
    let on = m.hits.iter().find(|h| h.1 == hit);
    let (rect, _) = *on.unwrap_or_else(|| panic!("no {hit:?}"));
    m.cursor = Some(rect.centre());
    assert_eq!(m.click(), None);
    m.take_asks()
}

fn press(m: &mut Menu, p: Press) -> Vec<Admin> {
    click(m, Hit::Button(Button::Running(p)))
}

fn person(n: u8) -> Person {
    Person {
        name: format!("Guest{n}"),
        here: true,
        id: [n; 16],
        ..Person::default()
    }
}

/// The server's answer to what the menu looks at now.
fn answer(m: &mut Menu, some: Vec<Listed>, count: u32) {
    let look = m.looks_at().unwrap();
    m.meet(People {
        look,
        count,
        some,
        allowlist: Some(false),
    });
}

/// With `who` open, among the players.
fn opened(who: Person) -> Menu {
    let mut m = paused(true, false);
    press(&mut m, Press::Players);
    answer(&mut m, vec![Listed::Player(who)], 1);
    click(&mut m, Hit::Row(0));
    m
}

fn done(who: u8, deed: Deed) -> Vec<Admin> {
    let who = auth::uuid(&[who; 16]);
    vec![Admin::Do { who, deed }]
}

#[test]
fn every_rule_is_there_and_can_be_all_it_could_be() {
    let names: Vec<_> = RULES.iter().map(|r| r.name).collect();
    let all: Vec<_> = Rules::NAMES.into_iter().chain([Upkeep::NAME]).collect();
    assert_eq!(names, all);
    for rule in RULES {
        let (Control::Pick(values) | Control::Steps(values)) = rule.control;
        for value in values {
            let mut upkeep = Upkeep::default();
            let set = upkeep.set(rule.name, value);
            let set = set.unwrap_or_else(|| Rules::default().set(rule.name, value));
            assert_eq!(set, Ok(()), "{} {value}", rule.name);
        }
        // What it can't be says what it can.
        if let (Control::Pick(values), Err(could)) =
            (&rule.control, Rules::default().set(rule.name, "?"))
        {
            for value in *values {
                assert!(could.contains(value), "{}: {could}", rule.name);
            }
            let n = could.split(" or ").flat_map(|c| c.split(", ")).count();
            assert_eq!(n, values.len(), "{}: {could}", rule.name);
        }
    }
}

#[test]
fn a_mode_is_only_offered_to_who_may_have_it() {
    let mut m = paused(false, false);
    assert!(!has(&mut m, Press::Mode) && has(&mut m, Press::Rules));
    let mut m = paused(false, true);
    press(&mut m, Press::Mode);
    let modes = [Some(Mode::Spectator), None];
    assert_eq!(m.running.modes(), modes);
    assert_eq!(click(&mut m, Hit::Row(0)), [Admin::Mode(modes[0])]);
    assert_eq!(click(&mut m, Hit::Row(1)), [Admin::Mode(None)]);
    let mut m = paused(true, false);
    press(&mut m, Press::Mode);
    assert_eq!(m.running.modes().len(), 4);
}

#[test]
fn rules_are_for_all_to_see_and_for_ops_to_change() {
    let mut m = paused(false, true);
    press(&mut m, Press::Rules);
    click(&mut m, Hit::Row(1));
    assert!(!has(&mut m, Press::Value(0)));
    m.key(&Key::Named(NamedKey::ArrowRight), None);
    assert_eq!(m.take_asks(), []);

    let mut m = paused(true, false);
    press(&mut m, Press::Rules);
    let rule = |name: &str, value: &str| {
        vec![Admin::Rule {
            name: name.into(),
            value: value.into(),
        }]
    };
    assert_eq!(m.running.value("mode"), "survival");
    // What it is already isn't asked for.
    assert!(!has(&mut m, Press::Value(1)));
    assert_eq!(press(&mut m, Press::Value(0)), rule("mode", "creative"));
    click(&mut m, Hit::Row(2));
    assert_eq!(press(&mut m, Press::More), rule("toughness", "1.5"));
    m.running.rules.toughness = 1.3;
    assert_eq!(press(&mut m, Press::Less), rule("toughness", "1"));
    m.running.rules.toughness = 4.0;
    assert!(!has(&mut m, Press::More) && has(&mut m, Press::Less));
    // By keys, down to the last.
    for _ in 0..20 {
        m.key(&Key::Named(NamedKey::ArrowDown), None);
    }
    m.key(&Key::Named(NamedKey::ArrowLeft), None);
    assert_eq!(m.take_asks(), rule("debris", "720"));
    m.draw(SIZE, true);
    let last = Hit::Row(RULES.len() - 1);
    assert!(m.hits.iter().any(|h| h.1 == last), "it's in sight");
}

#[test]
fn only_what_would_work_is_offered() {
    let who = |change: fn(&mut Person)| {
        let mut who = person(1);
        change(&mut who);
        acts(&who)
    };
    use Act::*;
    assert_eq!(who(|_| {}), [Kick, Ban, Allow, Op]);
    assert_eq!(who(|p| p.op = true), [Kick, Deop]);
    assert_eq!(who(|p| (p.op, p.you) = (true, true)), [Deop]);
    assert_eq!(who(|p| (p.op, p.host) = (true, true)), []);
    let banned = who(|p| (p.ban, p.here) = (Some(wire::Ban::default()), false));
    assert_eq!(banned, [Pardon, Forget]);
    let stranger = who(|p| (p.id, p.here) = ([0; 16], false));
    assert_eq!(stranger, [Ban, Allow, Op]);
}

#[test]
fn bans_and_the_like_want_a_yes_first() {
    let mut m = opened(person(1));
    assert_eq!(press(&mut m, Press::Act(Act::Ban)), []);
    m.key(&Key::Character("x".into()), Some("griefing"));
    let why = "griefing".to_string();
    assert_eq!(press(&mut m, Press::Yes), done(1, Deed::Ban { why }));
    // Back at them, where what came of it shows.
    assert!(matches!(m.sheet(), Some(Sheet::Player(_))));
    let mut op = person(1);
    op.op = true;
    answer(&mut m, vec![Listed::Player(op)], 1);
    assert_eq!(press(&mut m, Press::Act(Act::Deop)), []);
    m.key(&Key::Named(NamedKey::Escape), None);
    assert_eq!(m.take_asks(), []);
    press(&mut m, Press::Act(Act::Deop));
    m.key(&Key::Named(NamedKey::Enter), None);
    assert_eq!(m.take_asks(), done(1, Deed::Deop));
    // The others are done at once.
    let mut m = opened(person(2));
    assert_eq!(press(&mut m, Press::Act(Act::Allow)), done(2, Deed::Allow));
    let survival = Some(Mode::Survival);
    let asked = press(&mut m, Press::ModeOf(survival));
    assert_eq!(asked, done(2, Deed::Mode(survival)));
}

#[test]
fn a_long_list_is_asked_for_as_it_is_scrolled() {
    let mut m = paused(true, false);
    press(&mut m, Press::Players);
    press(&mut m, Press::Show(Show::All));
    let page = |from: usize| -> Vec<Listed> {
        let all = (from..from + PAGE).map(|k| {
            let name = format!("Visitor{k}");
            let id = [k as u8; 16];
            Listed::Player(Person {
                name,
                id,
                ..Person::default()
            })
        });
        all.collect()
    };
    answer(&mut m, page(0), 500);
    m.scroll(-100.0);
    m.draw(SIZE, true);
    let look = m.looks_at().unwrap();
    assert_eq!((look.show, look.from), (Show::All, 96));
    assert_eq!(m.running.listed_at(100), None);
    m.meet(People {
        look,
        count: 500,
        some: page(96),
        allowlist: None,
    });
    m.draw(SIZE, true);
    click(&mut m, Hit::Row(103));
    assert!(matches!(m.sheet(), Some(Sheet::Player(p)) if p.name == "Visitor103"));
    // Back where it was; looking for somebody starts from the top.
    m.key(&Key::Named(NamedKey::Escape), None);
    assert_eq!(m.looks_at().unwrap().from, 96);
    m.key(&Key::Character("x".into()), Some("sitor4"));
    let look = m.looks_at().unwrap();
    assert_eq!((look.find.as_str(), look.from), ("sitor4", 0));
    assert_eq!(m.running.listed(), None);
}

#[test]
fn somebody_who_has_not_been_here_is_let_in_by_name() {
    let mut m = paused(true, false);
    press(&mut m, Press::Players);
    m.key(&Key::Character("x".into()), Some("Newcomer"));
    assert!(!has(&mut m, Press::Stranger));
    answer(&mut m, Vec::new(), 0);
    press(&mut m, Press::Stranger);
    assert_eq!(m.looks_at(), None);
    let who = "Newcomer".to_string();
    let deed = Deed::Allow;
    let asked = press(&mut m, Press::Act(Act::Allow));
    assert_eq!(asked, [Admin::Do { who, deed }]);
}

#[test]
fn addresses_are_let_in_again_from_the_list_of_bans() {
    let mut m = paused(true, false);
    press(&mut m, Press::Players);
    press(&mut m, Press::Show(Show::Banned));
    answer(&mut m, vec![Listed::Address("10.0.0.1".into())], 1);
    assert_eq!(click(&mut m, Hit::Row(0)), []);
    let asked = press(&mut m, Press::Yes);
    assert_eq!(asked, [Admin::PardonIp("10.0.0.1".into())]);
    assert_eq!(m.sheet(), Some(&Sheet::Players));
}

#[test]
fn who_is_no_op_or_none_any_more_sees_who_is_here_and_no_more() {
    let mut m = opened(person(1));
    let standing = m.running.standing.map(|s| Standing { op: false, ..s });
    m.stand(standing);
    assert_eq!(m.sheet(), Some(&Sheet::Players));
    let mut m = paused(false, false);
    press(&mut m, Press::Players);
    assert_eq!(m.looks_at().unwrap().show, Show::Here);
    answer(&mut m, vec![Listed::Player(person(1))], 1);
    assert!(!has(&mut m, Press::Show(Show::Banned)) && !has(&mut m, Press::Allowlist));
    click(&mut m, Hit::Row(0));
    assert_eq!(m.sheet(), Some(&Sheet::Players));
    // Nor is there a list in a world of one's own.
    m.running.alone = true;
    m.show(Screen::Pause);
    assert!(!has(&mut m, Press::Players));
}

#[test]
fn these_screens_go_on_windows_and_phones_of_any_size() {
    let mut full = person(1);
    full.name = "W".repeat(48);
    full.can_ban_ip = true;
    full.mode = Some(Mode::Spectator);
    let mut banned = person(2);
    banned.here = false;
    banned.ban = Some(wire::Ban {
        why: "a long story ".repeat(15),
        by: "Somebody".into(),
    });
    let sure = |act| Sheet::Sure {
        who: full.clone(),
        act,
        why: "they did it again ".repeat(5),
    };
    let sheets = [
        Sheet::Mode,
        Sheet::Rules,
        Sheet::Players,
        Sheet::Player(full.clone()),
        Sheet::Player(banned.clone()),
        sure(Act::Ban),
        sure(Act::BanIp),
    ];
    for (w, h) in [
        (640.0, 480.0),
        (800.0, 600.0),
        (1280.0, 720.0),
        (1920.0, 1080.0),
        (3840.0, 2160.0),
        (642.0, 1390.0),
        (1390.0, 642.0),
        (844.0, 390.0),
        (390.0, 844.0),
    ] {
        let mut m = paused(true, false);
        m.running.held = Some(vec!["mode".into()]);
        m.running.said = Some("it went well enough, all in all ".repeat(9));
        for sheet in &sheets {
            m.open(sheet.clone());
            if *sheet == Sheet::Players {
                let all = [&full, &banned].map(|p| Listed::Player(p.clone()));
                answer(&mut m, all.to_vec(), 500);
            }
            for r in m.draw(Vec2::new(w, h), true).under {
                let [x, y, rw, rh] = r.rect;
                let on = x >= 0.0 && y >= 0.0 && x + rw <= w + 0.5 && y + rh <= h + 0.5;
                assert!(on, "{sheet:?} at {w}x{h}: {:?}", r.rect);
            }
            let back = Hit::Button(Button::Back);
            assert!(m.hits.iter().any(|h| h.1 == back));
        }
    }
}

#[test]
fn a_finger_hits_a_row_on_a_phone_held_sideways() {
    let mut m = paused(true, false);
    for sheet in [Sheet::Rules, Sheet::Players] {
        let people = sheet == Sheet::Players;
        m.open(sheet);
        if people {
            answer(&mut m, vec![Listed::Address("10.0.0.1".into())], 1);
        }
        m.draw(Vec2::new(844.0, 390.0), true);
        assert!(m.hits.iter().all(|h| h.0.size.y >= 40.0));
    }
}
