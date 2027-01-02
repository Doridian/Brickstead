use super::servers::Row;
use super::*;
use brickstead_common::hub::{Account, User};

/// Click the button called `label`, if need be after leafing on to it.
fn click_on(m: &mut Menu, label: &str) -> Option<Action> {
    for _ in 0..8 {
        m.draw(Vec2::new(1280.0, 800.0), false);
        let is_it = |h: &Hit| matches!(h, Hit::Button(b) if b.label() == label);
        if let Some((rect, _)) = m.hits.iter().find(|(_, h)| is_it(h)) {
            m.cursor = Some(m.slant.seen(rect.centre()));
            return m.click();
        }
        m.key(&Key::Named(NamedKey::PageDown), None);
    }
    panic!("no {label} button");
}

#[test]
fn menus_go_where_their_buttons_say() {
    let mut m = Menu::new();
    let size = Vec2::new(1280.0, 800.0);
    // HDR's button is there only where there's HDR.
    m.draw(size, false);
    let hdr = |m: &Menu| m.hits.iter().any(|h| h.1 == Hit::Button(Button::Hdr));
    assert!(!hdr(&m));
    m.hdr = Some("HDR: off");
    assert_eq!(click_on(&mut m, "Settings"), None);
    assert_eq!(click_on(&mut m, "Graphics"), None);
    assert_eq!(click_on(&mut m, "HDR"), Some(Action::Hdr));
    assert!(hdr(&m));
    m.field = 0;
    m.key(&Key::Named(NamedKey::Enter), None);
    assert_eq!(m.options.graphics, crate::graphics::Graphics::LIGHT);
    assert_eq!(click_on(&mut m, "Defaults"), None);
    assert_eq!(m.options, Options::default());
    // Back shuts the booklet, whatever chapter it's at.
    assert_eq!(click_on(&mut m, "Back"), None);
    assert_eq!(m.screen(), Some(&Screen::Main));
    assert_eq!(click_on(&mut m, "Settings"), None);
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
            cert: None,
            password: None,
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
            for r in m.draw(size, false).under {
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
        password: None,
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
        m.draw(size, false).under.len()
    };
    assert!(marks(true) > marks(false));
}

/// Fields are typed in as anywhere else: by mouse, and with the clipboard.
#[test]
fn fields_are_selected_in_by_mouse_and_copied_from() {
    let control = Mods {
        control: true,
        shift: false,
    };
    let mut m = Menu::new();
    m.show(Screen::Join {
        address: "example.org:4433".into(),
        hash: "abc".into(),
    });
    let copied = |m: &mut Menu| m.type_key(Some(KeyCode::KeyC), None, control);
    assert_eq!(copied(&mut m), Typed::Copy("example.org:4433".into()));
    m.draw(Vec2::new(1280.0, 800.0), false);
    let (field, _) = *m.hits.iter().find(|(_, h)| *h == Hit::Field(0)).unwrap();
    // Dragged from past its end to its very start, and off the field.
    m.cursor = Some(field.min + field.size * Vec2::new(0.95, 0.5));
    m.click();
    m.cursor = Some(field.min - 20.0);
    m.slide();
    m.release();
    assert_eq!(copied(&mut m), Typed::Copy("example.org:4433".into()));
    assert_eq!(
        m.type_key(Some(KeyCode::KeyV), Some("v"), control),
        Typed::Paste
    );
    m.paste("a.example\n");
    // And backwards from the first field to the last.
    let back = Mods {
        control: false,
        shift: true,
    };
    m.type_key(Some(KeyCode::Tab), None, back);
    assert_eq!(copied(&mut m), Typed::Copy("abc".into()));
    let cut = m.type_key(Some(KeyCode::KeyX), None, control);
    assert_eq!(cut, Typed::Copy("abc".into()));
    assert_eq!(
        m.screen(),
        Some(&Screen::Join {
            address: "a.example".into(),
            hash: String::new()
        })
    );
}

#[test]
fn a_world_is_only_opened_to_the_internet_with_a_password() {
    use open::{Open, Outside};
    let size = Vec2::new(1600.0, 900.0);
    let opened = |password: &str, internet| {
        let password = password.into();
        Some(Action::Open { password, internet })
    };
    let mut p = Menu::closed();
    p.show(Screen::Pause);
    p.lan = Some(Open::default());
    assert_eq!(click_on(&mut p, "Open to others"), None);
    assert_eq!(click_on(&mut p, "Open to LAN"), opened("", false));
    assert_eq!(click_on(&mut p, "Open to internet"), None);
    assert!(matches!(p.screen(), Some(Screen::Message(..))));
    assert_eq!(click_on(&mut p, "OK"), None);
    p.fill(" open sesame ");
    assert_eq!(
        click_on(&mut p, "Open to internet"),
        opened("open sesame", true)
    );
    // Once it is, there's its address to pass on, and nothing more to open.
    p.lan = Some(Open {
        port: Some(4433),
        password: "open sesame".into(),
        outside: Some(Outside::At {
            address: "192.0.2.1:4433".into(),
            link: "https://m.example/play".into(),
        }),
    });
    p.draw(size, true);
    let has = |b| p.hits.iter().any(|h| h.1 == Hit::Button(b));
    assert!(!has(Button::OpenLan) && !has(Button::OpenInternet));
    let copied = Action::CopyLink("https://m.example/play".into());
    assert_eq!(click_on(&mut p, "Copy link"), Some(copied));
}

#[test]
fn a_password_typed_goes_to_the_server_that_asked() {
    let mut m = Menu::new();
    let server = ("a.example".to_string(), Some([1; 32]), None);
    m.show(Screen::Password {
        server,
        password: String::new(),
        wrong: false,
    });
    assert_eq!(click_on(&mut m, "Join"), None);
    m.fill("sesame");
    let joined = click_on(&mut m, "Join");
    assert!(matches!(
        joined,
        Some(Action::Join { key: Some(k), password: Some(p), .. }) if k == [1; 32] && p == "sesame"
    ));
}
