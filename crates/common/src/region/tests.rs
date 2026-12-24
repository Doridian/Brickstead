use super::*;

/// In-memory storage that can "crash": once `budget` bytes have been
/// written, the write in progress stops part-way and fails.
#[derive(Clone, Default)]
struct MemStorage {
    bytes: Vec<u8>,
    budget: Option<usize>,
}

impl Storage for MemStorage {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let o = offset as usize;
        let src = self
            .bytes
            .get(o..o + buf.len())
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(src);
        Ok(())
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        let (n, crash) = match &mut self.budget {
            Some(b) if *b < data.len() => (std::mem::take(b), true),
            Some(b) => {
                *b -= data.len();
                (data.len(), false)
            }
            None => (data.len(), false),
        };
        let o = offset as usize;
        if self.bytes.len() < o + n {
            self.bytes.resize(o + n, 0);
        }
        self.bytes[o..o + n].copy_from_slice(&data[..n]);
        if crash {
            return Err(io::Error::other("simulated crash"));
        }
        Ok(())
    }

    fn size(&mut self) -> io::Result<u64> {
        Ok(self.bytes.len() as u64)
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.bytes.truncate(len as usize);
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn blob(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_add((i * 7) as u8)).collect()
}

fn put(r: &mut Region<MemStorage>, index: usize, data: &[u8], version: u64) {
    r.put(&[Put {
        index,
        data: Some(data),
        version,
    }])
    .unwrap();
}

fn reopen(r: Region<MemStorage>) -> Region<MemStorage> {
    let mut s = r.storage;
    s.budget = None;
    Region::open(s).unwrap()
}

#[test]
fn round_trip_and_reopen() {
    let mut r = Region::open(MemStorage::default()).unwrap();
    assert_eq!(r.get(3).unwrap(), None);
    put(&mut r, 3, &blob(1, 1000), 7);
    put(&mut r, 511, &blob(2, 10), 8);
    let mut r = reopen(r);
    assert_eq!(r.get(3).unwrap(), Some(blob(1, 1000)));
    assert_eq!(r.get(511).unwrap(), Some(blob(2, 10)));
    assert_eq!(r.version(3), Some(7));
    assert_eq!(r.get(4).unwrap(), None);

    r.put(&[Put {
        index: 3,
        data: None,
        version: 0,
    }])
    .unwrap();
    let mut r = reopen(r);
    assert_eq!(r.get(3).unwrap(), None);
    assert_eq!(r.get(511).unwrap(), Some(blob(2, 10)));
}

#[test]
fn index_covers_region() {
    let mut seen = std::collections::HashSet::new();
    for z in -8..0 {
        for y in 8..16 {
            for x in 0..8 {
                let pos = SectionPos(IVec3::new(x, y, z));
                assert_eq!(region_of(pos), IVec3::new(0, 1, -1));
                assert!(seen.insert(Region::<MemStorage>::index(pos)));
            }
        }
    }
    assert_eq!(seen.len(), ENTRIES);
}

#[test]
fn freed_space_is_reused() {
    let mut r = Region::open(MemStorage::default()).unwrap();
    put(&mut r, 0, &blob(1, 3000), 1);
    put(&mut r, 1, &blob(2, 3000), 1);
    // Replacing 0 writes elsewhere; its old slots become free afterwards.
    put(&mut r, 0, &blob(3, 3000), 2);
    let len = r.storage_mut().bytes.len();
    // Fits in entry 0's old slots, so the file doesn't grow.
    put(&mut r, 2, &blob(4, 3000), 1);
    assert_eq!(r.storage_mut().bytes.len(), len);
    for (i, seed) in [(0, 3), (1, 2), (2, 4)] {
        assert_eq!(r.get(i).unwrap(), Some(blob(seed, 3000)));
    }
}

#[test]
fn a_crash_at_any_point_keeps_the_old_or_the_new_state() {
    let mut base = Region::open(MemStorage::default()).unwrap();
    put(&mut base, 0, &blob(1, 700), 1);
    put(&mut base, 1, &blob(2, 300), 1);
    let before = base.storage.clone();

    // A batch replacing one entry, adding one and deleting one.
    let batch = |r: &mut Region<MemStorage>| {
        r.put(&[
            Put {
                index: 0,
                data: Some(&blob(3, 900)),
                version: 2,
            },
            Put {
                index: 5,
                data: Some(&blob(4, 100)),
                version: 2,
            },
            Put {
                index: 1,
                data: None,
                version: 0,
            },
        ])
    };
    let total = 900 + 100 + HEADER_BYTES;

    let mut olds = 0;
    for budget in 0..=total {
        let mut s = before.clone();
        s.budget = Some(budget);
        let mut r = Region::open(s).unwrap();
        let ok = batch(&mut r).is_ok();
        let mut r = reopen(r);
        let old = [
            r.get(0).unwrap() == Some(blob(1, 700)),
            r.get(1).unwrap() == Some(blob(2, 300)),
            r.get(5).unwrap().is_none(),
        ];
        let new = [
            r.get(0).unwrap() == Some(blob(3, 900)),
            r.get(1).unwrap().is_none(),
            r.get(5).unwrap() == Some(blob(4, 100)),
        ];
        if ok {
            assert_eq!(new, [true; 3], "budget {budget}");
        } else if old == [true; 3] {
            olds += 1;
        } else {
            // Only the full header write may complete the batch.
            assert_eq!(new, [true; 3], "budget {budget}: mixed state");
        }
    }
    assert!(
        olds >= total - 1,
        "{olds} of {total} crashes kept the old state"
    );
}

#[test]
fn corrupt_data_fails_its_checksum() {
    let mut r = Region::open(MemStorage::default()).unwrap();
    put(&mut r, 9, &blob(1, 500), 1);
    let at = (DATA_START * SLOT) as usize + 10;
    r.storage_mut().bytes[at] ^= 0xff;
    assert!(matches!(r.get(9), Err(RegionError::Checksum(9))));
}

#[test]
fn compaction_shrinks_and_keeps_data() {
    let mut r = Region::open(MemStorage::default()).unwrap();
    for i in 0..40 {
        put(&mut r, i, &blob(i as u8, 5000), 1);
    }
    // Delete most entries at the front, keep a few late ones.
    let dels: Vec<_> = (0..36)
        .map(|index| Put {
            index,
            data: None,
            version: 0,
        })
        .collect();
    r.put(&dels).unwrap();
    assert!(r.needs_compaction().unwrap());
    let before = r.storage_mut().bytes.len();
    r.compact().unwrap();
    let after = r.storage_mut().bytes.len();
    assert!(after < before / 4, "{before} -> {after}");
    assert!(!r.needs_compaction().unwrap());
    let mut r = reopen(r);
    for i in 36..40 {
        assert_eq!(r.get(i).unwrap(), Some(blob(i as u8, 5000)));
    }
}

#[test]
fn garbage_is_not_a_region() {
    let s = MemStorage {
        bytes: vec![0xab; 50_000],
        budget: None,
    };
    assert!(matches!(Region::open(s), Err(RegionError::NoValidHeader)));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn file_store_round_trip() {
    let dir = std::env::temp_dir().join(format!("superbrick-region-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let a = SectionPos(IVec3::new(3, -2, 17));
    let b = SectionPos(IVec3::new(-100, 5, 0));
    {
        let mut store = RegionStore::new(FsBackend::new(&dir).unwrap());
        let (da, db) = (blob(1, 1234), blob(2, 99));
        store.save([(a, &da[..], 1), (b, &db[..], 4)]).unwrap();
    }
    let mut store = RegionStore::new(FsBackend::new(&dir).unwrap());
    // Looking at an unsaved region doesn't create its file.
    assert_eq!(store.load(SectionPos(IVec3::splat(1000))).unwrap(), None);
    assert_eq!(store.load(a).unwrap(), Some(blob(1, 1234)));
    assert_eq!(store.load(b).unwrap(), Some(blob(2, 99)));
    assert_eq!(store.load(SectionPos(IVec3::new(3, -2, 16))).unwrap(), None);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    store.close_all();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn memory_backend_keeps_sections_and_reports_changed_files() {
    let files = SharedFiles::default();
    let pos = SectionPos(IVec3::new(3, -1, 40));
    let mut store = RegionStore::new(MemBackend {
        files: files.clone(),
    });
    assert_eq!(store.load(pos).unwrap(), None);
    store.save([(pos, &b"hello"[..], 1)]).unwrap();
    store.backend_mut().write_file("players.bin", b"p").unwrap();
    let dirty = files.lock().unwrap().take_dirty();
    assert_eq!(
        dirty,
        vec!["players.bin".to_owned(), "r.0.-1.5.sbr".to_owned()]
    );
    assert!(files.lock().unwrap().take_dirty().is_empty());

    // A fresh store over a copy of the files (as after a reload) sees it.
    let copy = MemFiles {
        files: files.lock().unwrap().files.clone(),
        ..Default::default()
    };
    let mut again = RegionStore::new(MemBackend {
        files: std::sync::Arc::new(std::sync::Mutex::new(copy)),
    });
    assert_eq!(again.load(pos).unwrap().as_deref(), Some(&b"hello"[..]));
    assert_eq!(
        again
            .backend_mut()
            .read_file("players.bin")
            .unwrap()
            .as_deref(),
        Some(&b"p"[..])
    );
}

/// A column's lowest and highest saved sections are found however far
/// apart, with nothing saved between, and by a store that's just opened.
#[test]
fn a_columns_saves_are_found_across_gaps() {
    let files = SharedFiles::default();
    let store = || {
        RegionStore::new(MemBackend {
            files: files.clone(),
        })
    };
    let at = |x, y| SectionPos(IVec3::new(x, y, -3));
    let data = blob(1, 100);
    let mut a = store();
    for p in [at(5, -70), at(5, 2), at(5, 78), at(6, 90)] {
        a.save([(p, &data[..], 1)]).unwrap();
    }
    for (x, mut s) in [(3, a), (2, store())] {
        assert_eq!(s.saved_range(5, -3, -75, 79).unwrap(), Some((-70, 78)));
        assert_eq!(s.saved_range(5, -3, -6, 8).unwrap(), Some((2, 2)));
        assert_eq!(s.saved_range(5, -3, 3, i32::MAX).unwrap(), Some((78, 78)));
        assert_eq!(s.saved_range(5, -3, 79, i32::MAX).unwrap(), None);
        assert_eq!(s.saved_range(4, -3, i32::MIN, i32::MAX).unwrap(), None);
        // And what's saved since.
        s.save([(at(x, 40), &data[..], 1)]).unwrap();
        assert_eq!(s.saved_range(x, -3, -6, 79).unwrap(), Some((40, 40)));
    }
}

#[test]
fn a_big_world_doesnt_have_all_its_files_open() {
    let files = SharedFiles::default();
    let mut store = RegionStore::new(MemBackend { files });
    let at = |k: i32| SectionPos(IVec3::new(k * REGION_SIZE, 0, 0));
    let far = 3 * MOST_OPEN as i32;
    for k in 0..far {
        store.save([(at(k), &k.to_le_bytes()[..], 1)]).unwrap();
        assert!(store.regions.len() <= MOST_OPEN);
    }
    for k in 0..far {
        assert_eq!(store.load(at(k)).unwrap(), Some(k.to_le_bytes().to_vec()));
        assert!(store.regions.len() <= MOST_OPEN);
    }
}
