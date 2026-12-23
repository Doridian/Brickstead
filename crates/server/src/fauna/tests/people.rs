//! How they take people, and being somebody's.

use superbrick_common::fauna::Bond;

use super::*;

/// Someone running straight at them is let less near than someone running
/// past.
#[test]
fn running_at_them_frightens_more_than_running_past() {
    let flees = |way: DVec3, from: DVec3| {
        let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 2600.0));
        let g = s.put(Species::Deer, 0, DVec3::ZERO, |a| a.len() >= 3);
        s.run(30);
        let mid = middle(&s.of(g));
        (0..60).any(|k| {
            s.feet = mid + from + way * 300.0 * (k as f64 - 60.0) / 30.0;
            s.step();
            s.f.groups[&g].alarm.is_some()
        })
    };
    assert!(flees(DVec3::NEG_X, DVec3::X * 1150.0));
    assert!(!flees(DVec3::Z, DVec3::X * 1150.0));
}

fn fed_until_tame(s: &mut Scene, species: Species) -> u16 {
    let g = s.put(species, 0, DVec3::ZERO, |a| a.len() == 1 && !a[0].young);
    let id = s.of(g)[0].id;
    let need = species.traits().trusts_after.unwrap();
    for n in 0..need {
        s.feet = s.f.animals[s.f.slots[&id]].at + DVec3::new(150.0, 0.0, 0.0);
        let said = s.f.greet(1, id, s.now).unwrap();
        assert_eq!(said.contains("yours"), n + 1 == need, "{said}");
        // Not all at once.
        assert!(n + 1 == need || s.f.greet(1, id, s.now).unwrap().contains("still eating"));
        s.run(100);
    }
    id
}

#[test]
fn a_fox_fed_often_enough_is_a_pet_follows_and_stays() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 300.0));
    let id = fed_until_tame(&mut s, Species::Fox);
    // It comes along, behind.
    for _ in 0..300 {
        s.feet.x += 140.0 / 30.0;
        s.step();
    }
    s.run(60);
    let at = |s: &Scene| s.f.animals[s.f.slots[&id]].at;
    assert!(at(&s).distance(s.feet) < 200.0, "{} {}", at(&s), s.feet);
    // Told to, it waits.
    s.f.greet(1, id, s.now);
    s.run(30);
    let there = at(&s);
    for _ in 0..300 {
        s.feet.x -= 140.0 / 30.0;
        s.step();
    }
    assert!(at(&s).distance(there) < 5.0);
    // And it's nobody else's.
    let w = Fauna::watcher(2, [9; 16], there, 0.0);
    s.f.see(w, 0.1, s.now.tick);
    assert!(s.f.greet(2, id, s.now).unwrap().contains("somebody else"));
}

#[test]
fn pets_are_saved_and_come_back() {
    let mut s = Scene::new(meadow(), DVec3::new(0.0, 0.0, 300.0));
    let id = fed_until_tame(&mut s, Species::Cat);
    s.f.pet_command(1, &["name", "Tom"]);
    let data = s.f.to_save().expect("something to save");
    s.f.has_saved(data.clone());
    assert_eq!(s.f.to_save(), None, "nothing new");
    let _ = id;
    // Another day; its owner's back, and others have come.
    let mut f = Fauna::new(5, Some(data));
    (f.on, f.wild, f.map) = (true, false, meadow());
    let mut now = s.now;
    for _ in 0..40 {
        now.tick += 1;
        f.see(Fauna::watcher(3, [1; 16], s.feet, 0.0), 0.03, now.tick);
        f.tick(now);
    }
    assert!(f.animals.is_empty(), "it follows its owner, who isn't here");
    for _ in 0..40 {
        now.tick += 1;
        f.see(Fauna::watcher(4, ME, s.feet, 0.0), 0.03, now.tick);
        f.tick(now);
    }
    assert_eq!(f.animals.len(), 1);
    let pet = f.animals[0].pet.as_ref().unwrap();
    assert_eq!((pet.owner, pet.name.as_deref()), (ME, Some("Tom")));
    assert_eq!(f.animals[0].species, Species::Cat);
    // What isn't a list of pets is no harm.
    assert!(
        Fauna::new(5, Some(b"SBA1nonsense".to_vec()))
            .away
            .is_empty()
    );
}

/// The whole way, as players do it: feeding over the wire, and the world
/// closed and opened again.
#[test]
fn a_tamed_cat_is_there_when_the_world_is_opened_again() {
    use superbrick_common::protocol::{ClientEnd, ClientMsg};
    use superbrick_common::region::{FsBackend, RegionStore};
    use superbrick_worldgen::GEN_VERSION;

    let dir = std::env::temp_dir().join(format!("superbrick-pets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let eye = DVec3::new(0.0, EYE, 0.0);
    let open = |dir: &std::path::Path| {
        let saves = Box::new(RegionStore::new(FsBackend::new(dir).unwrap()));
        let mut server = crate::Server::new(5, Some(saves));
        (server.fauna.on, server.fauna.wild, server.fauna.map) = (true, false, meadow());
        let end = server.connect();
        let gen_version = GEN_VERSION;
        end.send(ClientMsg::Hello {
            gen_version,
            player: ME,
        })
        .unwrap();
        end.send(ClientMsg::Position(eye)).unwrap();
        (server, end)
    };
    let yours = |end: &ClientEnd| {
        std::iter::from_fn(|| end.try_recv().ok().flatten())
            .filter_map(|m| match m {
                ServerMsg::Animals { here, .. } => Some(here),
                _ => None,
            })
            .flatten()
            .filter(|i| i.bond == Bond::Yours)
            .last()
    };
    let (mut server, end) = open(&dir);
    for _ in 0..6 {
        server.tick();
    }
    let now = server.fauna_now();
    let p = DVec3::new(0.0, 0.0, -200.0);
    server.fauna.settle(now, Species::Cat, 1, p).unwrap();
    let animal = server.fauna.animals[0].id;
    for _ in 0..Species::Cat.traits().trusts_after.unwrap() {
        end.send(ClientMsg::Greet { animal }).unwrap();
        for _ in 0..100 {
            server.tick();
        }
    }
    assert_eq!(yours(&end).unwrap().id, animal);
    end.send(ClientMsg::Chat("/pet name Tiger".into())).unwrap();
    server.tick();
    drop((server, end));
    let (mut server, end) = open(&dir);
    for _ in 0..30 {
        server.tick();
    }
    let cat = yours(&end).expect("it's back");
    assert_eq!((cat.species, cat.variant), (Species::Cat, 1));
    assert_eq!(cat.name.as_deref(), Some("Tiger"));
    drop((server, end));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The whole way to the client: who walks is told of the blow, who flies
/// isn't.
#[test]
fn a_blow_reaches_the_client_of_someone_walking_only() {
    use superbrick_common::protocol::{ClientMsg, Hotbar, Kept};
    use superbrick_worldgen::GEN_VERSION;

    let shoved = |walking: bool| {
        let mut server = crate::Server::new(5, None);
        (server.fauna.on, server.fauna.wild, server.fauna.map) = (true, false, meadow());
        let kept = Kept {
            pitch: 0.0,
            walking,
            speed: 30.0,
            hotbar: Hotbar {
                pages: Vec::new(),
                page: 0,
                selected: 0,
                empty: true,
                orient: 0,
            },
        };
        server.kept.insert(ME, kept);
        let end = server.connect();
        end.send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player: ME,
        })
        .unwrap();
        let eye = DVec3::new(0.0, EYE, 0.0);
        end.send(ClientMsg::Position(eye)).unwrap();
        for _ in 0..6 {
            server.tick();
        }
        let now = server.fauna_now();
        let p = DVec3::new(0.0, 0.0, -300.0);
        while server.fauna.animals.len() != 1 {
            server.fauna.remove(|_| true);
            server.fauna.settle(now, Species::Bear, 2, p).unwrap();
        }
        (0..30 * 15).any(|_| {
            server.tick();
            std::iter::from_fn(|| end.try_recv().ok().flatten())
                .any(|m| matches!(m, ServerMsg::Shove(v) if v[2] > 200.0 && v[1] > 50.0))
        })
    };
    assert!(shoved(true));
    assert!(!shoved(false));
}

/// They let someone crouched nearer than someone walking up to them, and
/// someone crawling nearer still; crouching doesn't hide a run.
#[test]
fn the_lower_one_goes_the_nearer_they_let_one() {
    use superbrick_common::protocol::Posture;
    let near = |posture, speed| {
        let mut w = Fauna::watcher(1, ME, DVec3::ZERO, 0.0);
        (w.posture, w.speed) = (posture, speed);
        mind::manner(&w, DVec3::X * 200.0)
    };
    let walking = near(Posture::Standing, 140.0);
    let crouched = near(Posture::Crouched, 63.0);
    let crawling = near(Posture::Prone, 35.0);
    assert!(crawling < crouched && crouched < 0.5 * walking);
    assert!(near(Posture::Crouched, 300.0) > crouched);
}
