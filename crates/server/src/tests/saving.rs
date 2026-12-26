//! What lasts, and what can't be read.

use super::*;

#[test]
fn edits_survive_a_restart_and_stream_as_full_sections() {
    let dir = std::env::temp_dir().join(format!("brickstead-server-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Box<dyn Saves> { Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())) };

    let section = {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::ZERO);
        server.tick();
        drain(&a);
        let brick = tower_brick(&mut server, 0);
        a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
        server.tick();
        edits(&drain(&a))[0].0
        // Dropping the server saves.
    };

    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let full: Vec<_> = drain(&a)
        .into_iter()
        .filter_map(|m| match m {
            ServerMsg::Section {
                pos,
                data: SectionData::Full(blob),
            } => Some((pos, blob)),
            _ => None,
        })
        .collect();
    assert_eq!(full.len(), 1);
    assert_eq!(full[0].0, section);
    let raw = compress::decompress(&full[0].1).unwrap();
    let (decoded, meta) = encode::decode(&raw, &server.reg).unwrap();
    assert!(!meta.pristine);
    let pristine = server.wg.generate(&server.reg, section);
    assert_eq!(decoded.len(), pristine.len() + 1);

    // And the brick is still there to be removed.
    let brick = tower_brick(&mut server, 0);
    a.send(ClientMsg::Edit(0, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert_eq!(edits(&drain(&a)).len(), 1);
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What can't be read (of another version, say) isn't lost when the world's
/// saved over it.
#[test]
fn unreadable_files_are_put_aside() {
    let (dir, saves) = temp_saves("unreadable");
    std::fs::create_dir_all(&dir).unwrap();
    let old = b"SBC0 constructs of long ago";
    std::fs::write(dir.join("constructs.bin"), old).unwrap();
    Server::new(1, Some(saves())).save();
    let kept = std::fs::read(dir.join("unreadable.constructs.bin")).unwrap();
    assert_eq!(kept, old);
    let _ = std::fs::remove_dir_all(dir);
}

/// Nor are players sent a section that can't be: they get the generator's.
#[test]
fn unreadable_sections_are_made_anew() {
    let (dir, saves) = temp_saves("unreadable-section");
    let at = SectionPos::containing(Server::new(1, None).spawn().as_i64vec3());
    saves().save(&[(at, vec![1, 2, 3], 1)]).unwrap();
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::ZERO);
    let mut got = None;
    for _ in 0..200 {
        server.tick();
        for m in drain(&a) {
            if let ServerMsg::Section { pos, data, .. } = m
                && pos == at
            {
                got = Some(data);
            }
        }
    }
    assert!(matches!(got, Some(SectionData::Pristine { .. })), "{got:?}");
    let name = format!("unreadable.{}.{}.{}.bin", at.0.x, at.0.y, at.0.z);
    assert_eq!(std::fs::read(dir.join(name)).unwrap(), [1, 2, 3]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A saved section that can't be read isn't lost when what took its place
/// is saved.
#[test]
fn unreadable_sections_are_kept() {
    let (dir, saves) = temp_saves("unreadable-kept");
    let pos = protocol::section_in(0, 0, 0);
    let bad = vec![1u8, 2, 3, 4, 5];
    saves().save(&[(pos, bad.clone(), 1)]).unwrap();
    for _ in 0..2 {
        let mut server = Server::new(1, Some(saves()));
        server.load(pos);
        server.touched(pos);
    }
    assert_eq!(
        std::fs::read(dir.join("unreadable.0.0.0.bin")).unwrap(),
        bad
    );
    let _ = std::fs::remove_dir_all(dir);
}
