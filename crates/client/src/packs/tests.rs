use super::*;

/// The example packs, as a server reads them.
pub(crate) fn blasters() -> brickstead_server::packs::Packs {
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs");
    brickstead_server::packs::Packs::read(std::path::Path::new(at))
}

fn things() -> Vec<Arc<Held>> {
    blasters().things.into_iter().map(Arc::new).collect()
}

fn piece(of: Hash, at: usize, file: &[u8]) -> Piece {
    let end = (at + PIECE).min(file.len());
    Piece {
        of,
        at: at as u32,
        all: file.len() as u32,
        bytes: file[at..end].to_vec(),
    }
}

/// `things` whose first model is `file`.
fn with(file: &[u8]) -> Vec<Arc<Held>> {
    let mut all = things();
    Arc::make_mut(&mut all[0]).model = hash(file);
    all
}

#[test]
fn files_come_one_at_a_time_and_models_first() {
    let all = things();
    let mut files = Files::default();
    assert_eq!(files.next(&all, &[]), Some(all[0].model));
    assert_eq!(files.next(&all, &[]), None);
}

#[test]
fn a_file_is_put_together_from_its_pieces_in_their_order() {
    let file: Vec<u8> = (0..40_000u32).map(|k| (k * 7) as u8).collect();
    let all = with(&file);
    let mut files = Files::default();
    let of = files.next(&all, &[]).unwrap();
    for at in (0..file.len()).step_by(PIECE) {
        assert!(files.get(&of).is_none());
        files.take(&piece(of, at, &file), &all, &[]);
    }
    assert_eq!(&files.get(&of).unwrap()[..], &file[..]);
}

#[test]
fn what_isnt_what_it_says_is_neither_kept_nor_asked_for_again() {
    let file = vec![7u8; 100];
    let all = with(&file);
    let other = vec![8u8; 100];
    for bad in [
        piece(hash(&file), 0, &other),
        Piece {
            at: 5,
            ..piece(hash(&file), 0, &file)
        },
        Piece {
            all: 50,
            ..piece(hash(&file), 0, &file)
        },
        Piece {
            all: u32::MAX,
            ..piece(hash(&file), 0, &file)
        },
        Piece {
            bytes: Vec::new(),
            ..piece(hash(&file), 0, &file)
        },
        Piece {
            bytes: vec![0; PIECE + 1],
            all: BYTES as u32,
            ..piece(hash(&file), 0, &file)
        },
    ] {
        let mut files = Files::default();
        let of = files.next(&all, &[]).unwrap();
        // (Nobody asked for that one.)
        files.take(&piece(hash(&other), 0, &other), &all, &[]);
        assert!(files.get(&hash(&other)).is_none());
        files.take(&bad, &all, &[]);
        assert!(files.get(&of).is_none());
        assert_ne!(files.next(&all, &[]), Some(of));
        // Another server may have it.
        files.leave();
        assert_eq!(files.next(&all, &[]), Some(of));
    }
}

#[test]
fn packs_that_change_make_room_for_their_new_files() {
    let mut files = Files::default();
    for k in 0..40u8 {
        let file = vec![k; BYTES / 2];
        let all = with(&file);
        let of = files.next(&all, &[]).unwrap();
        for at in (0..file.len()).step_by(PIECE) {
            files.take(&piece(of, at, &file), &all, &[]);
        }
        assert!(files.get(&of).is_some() && room(&files.all) <= HERE);
    }
}

/// Each server is asked for its own, whoever else sent the same before, and
/// once: joined again, its files are still there, if that wasn't long ago.
#[test]
fn files_are_known_to_the_server_that_sent_them_and_no_other() {
    let mut files = Files::default();
    let file = vec![7; BYTES];
    let all = with(&file);
    let fetch = |files: &mut Files| {
        let of = files.next(&all, &[]).unwrap();
        for at in (0..file.len()).step_by(PIECE) {
            files.take(&piece(of, at, &file), &all, &[]);
        }
        assert!(files.get(&of).is_some());
    };
    for server in 0..20u8 {
        files.meet(Some([server; 32]));
        assert!(files.get(&hash(&file)).is_none(), "asked {server} for none");
        fetch(&mut files);
        // (Nothing's lost by hearing who it is again.)
        files.meet(Some([server; 32]));
        assert!(files.get(&hash(&file)).is_some());
        files.leave();
        assert!(files.get(&hash(&file)).is_none());
        let kept: usize = files.left.iter().map(|l| room(&l.1)).sum();
        assert!(kept <= KEPT, "{kept}");
    }
    files.meet(Some([19; 32]));
    assert!(files.get(&hash(&file)).is_some(), "the last one's are gone");
    files.meet(Some([0; 32]));
    assert!(files.get(&hash(&file)).is_none());
    // A world of one's own isn't told of either.
    files.meet(None);
    fetch(&mut files);
    files.meet(Some([1; 32]));
    assert!(files.get(&hash(&file)).is_none());
}

#[test]
fn bolts_and_models_have_something_to_draw() {
    for t in things() {
        let bolt = bolt_of(&t);
        assert!(bolt.free.len() > 10);
    }
    // (And what makes no sense nothing.)
    assert!(model_of(&[1, 2, 3]).free.is_empty());
}

#[test]
fn a_models_see_through_faces_are_drawn_after_the_rest() {
    let packs = blasters();
    for t in &packs.things {
        let m = model_of(&packs.files[&t.model]);
        let firm = m.free.len() - m.glass_free as usize;
        assert!(m.glass_free > 0 && firm > 0, "{}", t.name);
        for (k, q) in m.free.iter().enumerate() {
            let c = Colour(q.colour_edges as u16);
            assert_eq!(is_glass(c) || is_crystal(c), k >= firm, "{}", t.name);
        }
    }
}
