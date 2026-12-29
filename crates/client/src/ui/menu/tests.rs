use super::servers::Row;
use super::*;
use brickstead_common::hub::{Account, User};

#[test]
fn menus_go_where_their_buttons_say() {
    let mut m = Menu::new();
    let size = Vec2::new(1280.0, 800.0);
    let click_on = |m: &mut Menu, label: &str| {
        m.draw(size, false);
        let (rect, _) = *m
            .hits
            .iter()
            .find(|(_, h)| matches!(h, Hit::Button(b) if b.label() == label))
            .unwrap_or_else(|| panic!("no {label} button"));
        m.cursor = Some(rect.centre());
        m.click()
    };
    // HDR's button is there only where there's HDR.
    m.draw(size, false);
    let hdr = |m: &Menu| m.hits.iter().any(|h| h.1 == Hit::Button(Button::Hdr));
    assert!(!hdr(&m));
    m.hdr = Some("HDR: off");
    assert_eq!(click_on(&mut m, "Settings"), None);
    assert_eq!(click_on(&mut m, "Graphics"), None);
    assert_eq!(click_on(&mut m, "HDR"), Some(Action::Hdr));
    assert!(hdr(&m));
    m.key(&Key::Named(NamedKey::Enter), None);
    assert_eq!(m.options.graphics, crate::graphics::Graphics::LIGHT);
    assert_eq!(click_on(&mut m, "Defaults"), None);
    assert_eq!(m.options, Options::default());
    assert_eq!(click_on(&mut m, "Back"), None);
    m.draw(size, false);
    // A slider goes with the mouse while it's held.
    let (r, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Setting(0)).unwrap();
    m.cursor = Some(r.centre());
    m.click();
    assert_eq!(m.options.volume, 50);
    m.cursor = Some(r.min);
    m.slide();
    m.release();
    assert_eq!(m.options.volume, 0);
    m.cursor = Some(r.centre());
    m.slide();
    assert_eq!((m.options.volume, Options::load().volume), (0, 0));
    m.key(&Key::Named(NamedKey::ArrowRight), None);
    assert_eq!(m.options.volume, 5);
    assert_eq!(click_on(&mut m, "Defaults"), None);
    assert_eq!(m.options, Options::default());
    m.key(&Key::Named(NamedKey::Escape), None);
    assert_eq!(m.screen(), Some(&Screen::Main));
    assert_eq!(click_on(&mut m, "Multiplayer"), None);
    assert_eq!(m.screen(), Some(&Screen::Servers { public: false }));
    assert_eq!(click_on(&mut m, "Public servers"), None);
    assert_eq!(click_on(&mut m, "My servers"), None);
    assert_eq!(click_on(&mut m, "Add server"), None);
    // Typing goes in the address, replacing the last one; Tab moves
    // to the hash.
    m.key(&Key::Character("x".into()), Some("example.org"));
    m.key(&Key::Named(NamedKey::Tab), None);
    m.key(&Key::Character("a".into()), Some("ab"));
    m.key(&Key::Named(NamedKey::Backspace), None);
    assert_eq!(
        m.screen(),
        Some(&Screen::Join {
            address: "example.org".into(),
            hash: "a".into()
        })
    );
    // That's no key: it says so, and what was typed is still there.
    assert_eq!(click_on(&mut m, "Join"), None);
    assert!(matches!(m.screen(), Some(Screen::Message(..))));
    assert_eq!(click_on(&mut m, "OK"), None);
    m.key(&Key::Named(NamedKey::Tab), None);
    m.key(&Key::Character("a".into()), Some(&"0a".repeat(32)));
    assert_eq!(
        click_on(&mut m, "Join"),
        Some(Action::Join {
            address: "example.org".into(),
            key: Some([10; 32]),
            cert: None
        })
    );
    // Saved, picked from the list and joined with a second click.
    assert_eq!(click_on(&mut m, "Save"), None);
    assert_eq!(m.screen(), Some(&Screen::Servers { public: false }));
    m.rows = vec![Row {
        name: "Example".into(),
        address: "example.org".into(),
        key: Some([10; 32]),
        cert: None,
        saved: Some(m.saved.len() - 1),
        near: false,
        health: None,
        official: false,
        listed: None,
    }];
    m.draw(size, false);
    let (row, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Row(0)).unwrap();
    m.cursor = Some(row.centre());
    assert_eq!(m.click(), None);
    assert!(matches!(m.click(), Some(Action::Join { key: Some(_), .. })));
    let before = m.saved.len();
    assert_eq!(click_on(&mut m, "Remove"), None);
    assert_eq!(known::list().len(), before - 1);

    // A name nobody could have isn't kept.
    assert_eq!(click_on(&mut m, "Account"), None);
    m.key(&Key::Character("x".into()), Some("no good"));
    assert_eq!(click_on(&mut m, "Save"), None);
    assert!(matches!(m.screen(), Some(Screen::Message(..))));
    m.key(&Key::Named(NamedKey::Escape), None);
    m.key(&Key::Character("x".into()), Some("Better"));
    assert_eq!(click_on(&mut m, "Save"), None);
    assert_eq!(profile::with(|p| p.name().to_string()), "Better");
    // With an account the name's the account's, and isn't typed.
    let member = Account {
        user: User {
            id: String::new(),
            name: "Member".into(),
        },
        certificate: String::new(),
        expires: u64::MAX,
    };
    let hub = "https://m.example";
    profile::with(|p| {
        p.set("Better", hub).unwrap();
        let asked = p.asking().unwrap();
        assert!(p.set_account(&asked, Some(member)));
    });
    assert_eq!(click_on(&mut m, "Account"), None);
    m.draw(size, false);
    assert!(!m.hits.iter().any(|(_, h)| *h == Hit::Field(0)));
    m.key(&Key::Named(NamedKey::Tab), None);
    m.key(&Key::Character("x".into()), Some(hub));
    assert_eq!(click_on(&mut m, "Save"), None);
    let names = profile::with(|p| (p.name().to_string(), p.own_name().to_string()));
    assert_eq!(names, ("Member".into(), "Better".into()));
    m.key(&Key::Named(NamedKey::Escape), None);
    assert_eq!(m.screen(), Some(&Screen::Main));

    // A new world's name starts as "New world", selected.
    m.show(Screen::Create {
        name: "New world".into(),
        seed: String::new(),
        mode: Mode::Creative,
    });
    m.key(&Key::Character("C".into()), Some("Castle"));
    assert!(matches!(m.screen(), Some(Screen::Create { name, .. }) if name == "Castle"));
    m.show(Screen::Create {
        name: "New world".into(),
        seed: String::new(),
        mode: Mode::Creative,
    });
    m.draw(size, false);
    let (field, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Field(0)).unwrap();
    m.cursor = Some(field.centre());
    m.click();
    m.key(&Key::Named(NamedKey::Backspace), None);
    assert!(matches!(m.screen(), Some(Screen::Create { name, .. }) if name == "New worl"));

    let mut p = Menu::closed();
    assert!(!p.is_open());
    p.show(Screen::Pause);
    p.fill = Some(true);
    assert_eq!(click_on(&mut p, "Fullscreen"), None);
    assert!(p.options.fullscreen);
    assert_eq!(click_on(&mut p, "Fullscreen"), None);
    assert!(!p.options.fullscreen);
    p.lan = Some(None);
    assert_eq!(click_on(&mut p, "Open to LAN"), Some(Action::OpenLan));
    // Once it is, there's nothing to press.
    p.lan = Some(Some(4433));
    p.draw(size, true);
    assert!(!p.hits.iter().any(|h| h.1 == Hit::Button(Button::OpenLan)));
    assert_eq!(click_on(&mut p, "Main menu"), Some(Action::Leave));
    assert_eq!(click_on(&mut p, "Back to game"), Some(Action::Resume));
    assert_eq!(
        p.key(&Key::Named(NamedKey::Escape), None),
        Some(Action::Resume)
    );
}

/// Whatever the window's size, every button is on it.
#[test]
fn screens_fit_the_window() {
    let mut m = Menu::new();
    m.hdr = Some("HDR: off");
    m.fill = Some(true);
    for screen in [
        Screen::Main,
        Screen::Pause,
        Screen::report("It fell".into(), true),
        Screen::Worlds,
        Screen::Servers { public: true },
        Screen::Settings(Box::new(Screen::Main)),
        Screen::Graphics(Box::new(Screen::Main)),
        Screen::Keys(Box::new(Screen::Main)),
        Screen::account(),
    ] {
        m.show(screen.clone());
        for (w, h) in [
            (640.0, 480.0),
            (800.0, 600.0),
            (1280.0, 720.0),
            (1280.0, 800.0),
            (1920.0, 1080.0),
            (3840.0, 1528.0),
            (3840.0, 2160.0),
        ] {
            m.draw(Vec2::new(w, h), false);
            assert!(!m.hits.is_empty());
            for (r, hit) in &m.hits {
                let end = r.min + r.size;
                let on = r.min.cmpge(Vec2::ZERO).all() && end.x <= w && end.y <= h;
                assert!(on, "{hit:?} of {screen:?} at {w}x{h}: {r:?}");
            }
        }
    }
}

/// On a phone held upright there's less across than down.
#[test]
fn menus_go_on_a_phone_held_either_way() {
    for size in [Vec2::new(642.0, 1390.0), Vec2::new(1390.0, 642.0)] {
        for screen in [
            Screen::Main,
            Screen::Pause,
            Screen::report("It fell".into(), true),
            Screen::Servers { public: false },
            Screen::Servers { public: true },
            Screen::account(),
            Screen::Settings(Box::new(Screen::Main)),
            Screen::Graphics(Box::new(Screen::Main)),
            Screen::Keys(Box::new(Screen::Main)),
            Screen::Rejoin("This server is full".into()),
        ] {
            let mut m = Menu::new();
            m.touch = true;
            m.fill = Some(true);
            m.show(screen.clone());
            for r in m.draw(size, false) {
                let [x, y, w, h] = r.rect;
                assert!(
                    x >= 0.0 && y >= 0.0 && x + w <= size.x && y + h <= size.y,
                    "{screen:?} at {size}: {:?}",
                    r.rect
                );
            }
        }
    }
}

/// An address with its key is joined with that, and not without if it's cut
/// short.
#[test]
fn an_address_brings_its_servers_key() {
    let mut m = Menu::new();
    let mut join = |address: String, hash: String| {
        m.show(Screen::Join { address, hash });
        let action = m.press(Button::Join);
        (action, matches!(m.screen(), Some(Screen::Message(..))))
    };
    let (ours, others) = ("0a".repeat(32), "0b".repeat(32));
    let with_key = Action::Join {
        address: "example.org:4433".into(),
        key: Some([10; 32]),
        cert: None,
    };
    let typed = format!(" example.org:4433#{ours}");
    assert_eq!(join(typed.clone(), String::new()).0, Some(with_key.clone()));
    assert_eq!(join(typed.clone(), ours).0, Some(with_key));
    assert_eq!(join(typed.clone(), others), (None, true));
    assert_eq!(join(typed[..60].into(), String::new()), (None, true));
}

#[test]
fn an_official_server_has_a_checkmark() {
    let mut m = Menu::new();
    m.show(Screen::Servers { public: true });
    let size = Vec2::new(1280.0, 720.0);
    let mut marks = |official: bool| {
        m.rows = vec![Row {
            name: "Bricks".into(),
            address: "example.org".into(),
            key: Some([10; 32]),
            cert: None,
            saved: None,
            near: false,
            health: None,
            official,
            listed: None,
        }];
        assert_eq!(m.rows[0].about().contains("official"), official);
        m.draw(size, false).len()
    };
    assert!(marks(true) > marks(false));
}
