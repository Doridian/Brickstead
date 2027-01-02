//! A world's folder, written to by a thread of its own: having the disk
//! confirm a write takes it a moment, and most of a second when others keep
//! it busy (up to 800 ms seen on a server with nobody on it), which a tick
//! doesn't have. What's still on its way is read from here, and the rest
//! from the files without waiting for what's being written to them.
//!
//! What's saved at once goes to a file of its own first ([`NOTE`]), then to
//! where it belongs. Should the server be stopped halfway, that's made up for
//! when the world's next opened: or a brick could be in somebody's bag and
//! still in the world, or in neither.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use brickstead_common::lattice::SectionPos;
use brickstead_common::region::{Backend, FsBackend, RegionError, RegionStore, region_of};
use glam::IVec3;

use crate::away::FILES;
use crate::metrics::tally::Saved;
use crate::saving::{
    BEAMS_FILE, BREAKERS_FILE, CLOCK_FILE, CONSTRUCTS_FILE, HOT_FILE, LIVES_FILE, PETS_FILE,
    PLAYERS_FILE, RULES_FILE, SIGNALS_FILE, Saves, away_file,
};

/// How long until what couldn't be written is tried again, unless there's
/// more to write before.
const AGAIN: Duration = Duration::from_secs(10);

/// The file with all of a save that's being written, empty once it is.
const NOTE: &str = "saving.bin";
const NOTE_MAGIC: &[u8] = b"SBW1";

/// Sections to write: each its blob and version.
type Sections = HashMap<SectionPos, (Vec<u8>, u64)>;

type Files = BTreeMap<String, Vec<u8>>;

/// What's in [`NOTE`], after its header.
#[derive(Default, bitcode::Encode, bitcode::Decode)]
struct Note {
    files: Vec<(String, Vec<u8>)>,
    sections: Vec<([i32; 3], Vec<u8>, u64)>,
}

impl Note {
    /// If any of it goes with any other: where players are and what time it
    /// is may be a little older or newer than the rest. Or if there's one
    /// `left`, which would else be done over what's written now.
    fn of(files: &Files, sections: &Sections, left: bool) -> Option<Self> {
        let apart = |n: &&String| [CLOCK_FILE, PLAYERS_FILE, RULES_FILE].contains(&n.as_str());
        let linked = files.keys().filter(|n| !apart(n)).count();
        (left || linked + usize::from(!sections.is_empty()) > 1).then(|| Self {
            files: (files.iter())
                .map(|(n, d)| (n.clone(), d.clone()))
                .collect(),
            sections: (sections.iter())
                .map(|(p, (blob, v))| (p.0.to_array(), blob.clone(), *v))
                .collect(),
        })
    }

    fn write(&self, backend: &mut impl Backend) -> std::io::Result<()> {
        let mut data = NOTE_MAGIC.to_vec();
        data.extend(bitcode::encode(self));
        backend.write_file(NOTE, &data)
    }
}

/// Do what was noted and maybe not done when the world was last open. If that
/// fails the world isn't to be opened: it's half saved, and the next save
/// would be noted over this one.
fn make_up<B: Backend>(store: &mut RegionStore<B>, backend: &mut B) -> std::io::Result<()> {
    let data = backend.read_file(NOTE)?.unwrap_or_default();
    if data.is_empty() {
        return Ok(());
    }
    let read = data.strip_prefix(NOTE_MAGIC).map(bitcode::decode::<Note>);
    let Some(Ok(note)) = read else {
        backend.write_file(&format!("unreadable.{NOTE}"), &data)?;
        backend.write_file(NOTE, &[])?;
        log::error!("the last save can't be finished: {NOTE} can't be read, and is put aside");
        return Ok(());
    };
    log::warn!("the world was being saved when it was last stopped: finishing that");
    for (name, data) in &note.files {
        // (It's a file from the disk, which says where to write.)
        if is_saved(name) {
            backend.write_file(name, data)?;
        } else {
            log::error!("the last save has a file {name:?}, which a world hasn't: it's left out");
        }
    }
    let sections = note.sections.iter();
    store
        .save(sections.map(|(p, b, v)| (SectionPos(IVec3::from_array(*p)), &b[..], *v)))
        .map_err(std::io::Error::other)?;
    backend.write_file(NOTE, &[])
}

/// Whether a world has a file called `name`.
fn is_saved(name: &str) -> bool {
    SAVED.contains(&name)
        || (0..FILES).any(|k| away_file(k) == name)
        || crate::mods::is_file(name)
}

/// All the files there are beside the regions, mods' and those of
/// [`away_file`].
const SAVED: [&str; 10] = [
    BEAMS_FILE,
    BREAKERS_FILE,
    CLOCK_FILE,
    CONSTRUCTS_FILE,
    HOT_FILE,
    LIVES_FILE,
    PETS_FILE,
    PLAYERS_FILE,
    RULES_FILE,
    SIGNALS_FILE,
];

#[derive(Default)]
struct Waiting {
    files: Files,
    sections: Sections,
    /// There's more to come that goes with these.
    begun: bool,
    /// Those being written.
    now: Arc<Sections>,
    /// The regions written to since they were last read.
    written: HashSet<IVec3>,
    /// The last write failed.
    failed: bool,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    waiting: Mutex<Waiting>,
    more: Condvar,
    saved: Arc<Saved>,
}

impl Shared {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().expect("not poisoned")
    }
}

/// Dropping it waits until all is written.
pub struct Behind<B: Backend + Send + 'static = FsBackend>
where
    B::Storage: Send,
{
    shared: Arc<Shared>,
    /// For reading. It knows nothing of what the thread's writing, but
    /// those sections are read from `shared`; others stay where they were,
    /// unless the file's being made smaller.
    store: RegionStore<B>,
    /// Held by the thread while it writes sections.
    writing: Arc<Mutex<()>>,
    /// For the files beside the regions.
    files: B,
    thread: Option<JoinHandle<()>>,
}

impl Behind {
    /// The world in `dir`, made if it isn't there.
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        Self::new(|| FsBackend::new(dir))
    }
}

impl<B: Backend + Send + 'static> Behind<B>
where
    B::Storage: Send,
{
    /// `backend` opens the same place each time.
    fn new(backend: impl Fn() -> std::io::Result<B>) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let writing = Arc::new(Mutex::new(()));
        let thread = {
            let (shared, writing) = (shared.clone(), writing.clone());
            let (mut store, mut files) = (RegionStore::new(backend()?), backend()?);
            make_up(&mut store, &mut files)?;
            std::thread::Builder::new()
                .name("saving".into())
                .spawn(move || write(&shared, &writing, store, files))?
        };
        Ok(Self {
            shared,
            store: RegionStore::new(backend()?),
            writing,
            files: backend()?,
            thread: Some(thread),
        })
    }

    /// How writing goes, kept up to date.
    pub fn saved(&self) -> Arc<Saved> {
        self.shared.saved.clone()
    }

    fn save_file(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
        debug_assert!(is_saved(name), "{name} wouldn't be made up for");
        let mut w = self.shared.waiting();
        w.files.insert(name.into(), data.to_vec());
        drop(w);
        self.shared.more.notify_one();
        Ok(())
    }

    /// What `read` finds in region files. Should it find one half changed,
    /// it waits till that's done and looks again.
    fn read<T>(
        &mut self,
        read: impl Fn(&mut RegionStore<B>) -> Result<T, RegionError>,
    ) -> Result<T, RegionError> {
        self.catch_up();
        read(&mut self.store).or_else(|_| {
            let writing = self.writing.clone();
            let _done = writing.lock().expect("not poisoned");
            self.store.close_all();
            self.catch_up();
            read(&mut self.store)
        })
    }

    /// Have what's been written since read anew.
    fn catch_up(&mut self) {
        for key in std::mem::take(&mut self.shared.waiting().written) {
            self.store.reopen(key);
        }
    }

    /// (Only asked for as a world's opened, before anything's saved.)
    fn load_file(&mut self, name: &str) -> std::io::Result<Option<Vec<u8>>> {
        self.files.read_file(name)
    }
}

/// The thread's work: write what's waiting until told to stop.
fn write<B: Backend>(
    shared: &Shared,
    writing: &Mutex<()>,
    mut store: RegionStore<B>,
    mut backend: B,
) {
    // Whether there's a note of a save that wasn't all done.
    let mut left = false;
    loop {
        let (files, sections, last) = {
            let mut w = shared.waiting();
            loop {
                if w.begun {
                    w = shared.more.wait(w).expect("not poisoned");
                    continue;
                }
                let none = w.files.is_empty() && w.sections.is_empty();
                if w.stop && none {
                    return;
                }
                if w.stop || !(none || w.failed) {
                    break;
                }
                if none {
                    w = shared.more.wait(w).expect("not poisoned");
                } else {
                    w = (shared.more.wait_timeout(w, AGAIN).expect("not poisoned")).0;
                    w.failed = false;
                }
            }
            w.now = Arc::new(std::mem::take(&mut w.sections));
            (std::mem::take(&mut w.files), w.now.clone(), w.stop)
        };
        let start = Instant::now();
        let note = Note::of(&files, &sections, left);
        // (If there's no writing that, there's none of the rest either.)
        let noted = note.as_ref().map_or(Ok(()), |n| n.write(&mut backend));
        if let Err(err) = &noted {
            log::error!("saving {NOTE}: {err}");
        }
        let mut failed = Vec::new();
        for (name, data) in files {
            if noted.is_err() {
                failed.push((name, data));
            } else if let Err(err) = backend.write_file(&name, &data) {
                log::error!("saving {name}: {err}");
                failed.push((name, data));
            }
        }
        let saved = sections.is_empty()
            || noted.is_ok() && {
                let _busy = writing.lock().expect("not poisoned");
                let saved = store.save(sections.iter().map(|(&p, (b, v))| (p, &b[..], *v)));
                if let Err(err) = &saved {
                    log::error!("saving sections: {err}");
                }
                saved.is_ok()
            };
        if note.is_some() {
            let done = saved && failed.is_empty() && backend.write_file(NOTE, &[]).is_ok();
            left = !done;
        }
        let all = saved && failed.is_empty();
        shared.saved.wrote(start.elapsed(), all);
        let mut w = shared.waiting();
        w.now = Arc::default();
        w.written.extend(sections.keys().map(|&p| region_of(p)));
        w.failed = !all;
        if w.failed && last {
            log::error!("giving up: the last changes aren't saved");
            return;
        }
        // Kept for another go, unless there's newer.
        for (name, data) in failed {
            w.files.entry(name).or_insert(data);
        }
        if !saved {
            for (&pos, blob) in sections.iter() {
                w.sections.entry(pos).or_insert_with(|| blob.clone());
            }
        }
    }
}

impl<B: Backend + Send + 'static> Drop for Behind<B>
where
    B::Storage: Send,
{
    fn drop(&mut self) {
        let mut w = self.shared.waiting();
        (w.stop, w.begun) = (true, false);
        drop(w);
        self.shared.more.notify_one();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the last changes may not be saved");
        }
    }
}

impl<B: Backend + Send + 'static> Saves for Behind<B>
where
    B::Storage: Send,
{
    fn begin(&mut self) {
        self.shared.waiting().begun = true;
    }

    fn whole(&mut self) {
        self.shared.waiting().begun = false;
        self.shared.more.notify_one();
    }

    fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError> {
        {
            let w = self.shared.waiting();
            if let Some((blob, _)) = w.sections.get(&pos).or_else(|| w.now.get(&pos)) {
                return Ok(Some(blob.clone()));
            }
        }
        self.read(|store| store.load(pos))
    }

    fn save(&mut self, sections: &[(SectionPos, Vec<u8>, u64)]) -> Result<(), RegionError> {
        let mut w = self.shared.waiting();
        for (pos, blob, version) in sections {
            w.sections.insert(*pos, (blob.clone(), *version));
        }
        self.shared.more.notify_one();
        Ok(())
    }

    fn saved_range(
        &mut self,
        x: i32,
        z: i32,
        from: i32,
        to: i32,
    ) -> Result<Option<(i32, i32)>, RegionError> {
        // Looked at first: what's being written may be done meanwhile, but
        // is then in the files.
        let coming = {
            let w = self.shared.waiting();
            (w.sections.keys().chain(w.now.keys()))
                .filter(|p| p.0.x == x && p.0.z == z && (from..=to).contains(&p.0.y))
                .map(|p| (p.0.y, p.0.y))
                .reduce(widest)
        };
        let saved = self.read(|store| store.saved_range(x, z, from, to))?;
        Ok(saved.into_iter().chain(coming).reduce(widest))
    }

    fn saved_in(&mut self, x: i32, z: i32) -> Result<Vec<SectionPos>, RegionError> {
        // (First, as in `saved_range`.)
        let mut all: HashSet<SectionPos> = {
            let w = self.shared.waiting();
            (w.sections.keys().chain(w.now.keys()))
                .filter(|p| (region_of(**p).x, region_of(**p).z) == (x, z))
                .copied()
                .collect()
        };
        all.extend(self.read(|store| store.saved_in(x, z))?);
        Ok(all.into_iter().collect())
    }

    fn set_aside(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
        if self.files.read_file(name)?.is_none() {
            self.files.write_file(name, data)?;
        }
        Ok(())
    }

    fn load_players(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(PLAYERS_FILE)
    }

    fn save_players(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(PLAYERS_FILE, data)
    }

    fn load_constructs(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(CONSTRUCTS_FILE)
    }

    fn save_constructs(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(CONSTRUCTS_FILE, data)
    }

    fn load_away(&mut self, k: u32) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(&away_file(k))
    }

    fn save_away(&mut self, k: u32, data: &[u8]) -> std::io::Result<()> {
        self.save_file(&away_file(k), data)
    }

    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(SIGNALS_FILE)
    }

    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(SIGNALS_FILE, data)
    }

    fn load_beams(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(BEAMS_FILE)
    }

    fn save_beams(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(BEAMS_FILE, data)
    }

    fn load_breakers(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(BREAKERS_FILE)
    }

    fn save_breakers(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(BREAKERS_FILE, data)
    }

    fn load_hot(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(HOT_FILE)
    }

    fn save_hot(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(HOT_FILE, data)
    }

    fn load_clock(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(CLOCK_FILE)
    }

    fn save_clock(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(CLOCK_FILE, data)
    }

    fn load_pets(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(PETS_FILE)
    }

    fn save_pets(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(PETS_FILE, data)
    }

    fn load_lives(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(LIVES_FILE)
    }

    fn save_lives(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(LIVES_FILE, data)
    }

    fn load_rules(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(RULES_FILE)
    }

    fn save_rules(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.save_file(RULES_FILE, data)
    }

    fn load_named(&mut self, file: &str) -> std::io::Result<Option<Vec<u8>>> {
        self.load_file(file)
    }

    fn save_named(&mut self, file: &str, data: &[u8]) -> std::io::Result<()> {
        self.save_file(file, data)
    }
}

fn widest(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    (a.0.min(b.0), a.1.max(b.1))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use brickstead_common::region::Storage;

    use super::*;

    /// A disk that takes its time over files, and may refuse them, or not
    /// be done with sections while it's `busy`.
    struct Slow {
        disk: FsBackend,
        refuse: Arc<AtomicBool>,
        busy: Arc<AtomicBool>,
    }

    struct SlowFile(std::fs::File, Arc<AtomicBool>);

    /// The longest it's busy, for a test that waits for it to fail.
    const BUSY: Duration = Duration::from_secs(20);

    impl Storage for SlowFile {
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.read_at(offset, buf)
        }
        fn write_at(&mut self, offset: u64, data: &[u8]) -> std::io::Result<()> {
            self.0.write_at(offset, data)
        }
        fn size(&mut self) -> std::io::Result<u64> {
            self.0.size()
        }
        fn truncate(&mut self, len: u64) -> std::io::Result<()> {
            self.0.truncate(len)
        }
        fn sync(&mut self) -> std::io::Result<()> {
            let since = Instant::now();
            while self.1.load(Ordering::Relaxed) && since.elapsed() < BUSY {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.0.sync()
        }
    }

    const SLOW: Duration = Duration::from_millis(150);

    impl Backend for Slow {
        type Storage = SlowFile;
        fn open(&mut self, r: IVec3, create: bool) -> std::io::Result<Option<SlowFile>> {
            let file = self.disk.open(r, create)?;
            Ok(file.map(|f| SlowFile(f, self.busy.clone())))
        }
        fn regions(&mut self) -> std::io::Result<Vec<IVec3>> {
            self.disk.regions()
        }
        fn read_file(&mut self, name: &str) -> std::io::Result<Option<Vec<u8>>> {
            self.disk.read_file(name)
        }
        fn write_file(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
            std::thread::sleep(SLOW);
            if self.refuse.load(Ordering::Relaxed) {
                return Err(std::io::Error::other("full"));
            }
            self.disk.write_file(name, data)
        }
    }

    fn at(y: i32) -> SectionPos {
        SectionPos(IVec3::new(3, y, -4))
    }

    #[test]
    fn what_was_saved_is_read_while_others_are_written() {
        let dir = std::env::temp_dir().join(format!("brickstead-reads-{}", std::process::id()));
        let busy = Arc::new(AtomicBool::new(false));
        let mut s = Behind::new(|| {
            Ok(Slow {
                disk: FsBackend::new(&dir)?,
                refuse: Arc::default(),
                busy: busy.clone(),
            })
        })
        .unwrap();
        let written = |s: &Behind<Slow>| {
            while {
                let w = s.shared.waiting();
                !(w.sections.is_empty() && w.now.is_empty())
            } {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // (Not there yet: that mustn't be remembered.)
        assert_eq!(s.load(at(1)).unwrap(), None);
        s.save(&[(at(1), vec![1; 90_000], 1)]).unwrap();
        written(&s);
        for version in 2..6 {
            busy.store(true, Ordering::Relaxed);
            let now = [(at(2), vec![version; 90_000], version as u64)];
            s.save(&now).unwrap();
            // Till the thread's at it.
            while !s.shared.waiting().sections.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
            let start = Instant::now();
            assert_eq!(s.load(at(1)).unwrap(), Some(vec![1; 90_000]));
            assert_eq!(s.load(at(3)).unwrap(), None);
            assert_eq!(s.saved_range(3, -4, -9, 9).unwrap(), Some((1, 2)));
            let mut all = s.saved_in(0, -1).unwrap();
            all.sort_by_key(|p| p.0.y);
            assert_eq!(all, [at(1), at(2)]);
            assert_eq!(s.saved_in(0, 0).unwrap(), []);
            assert!(start.elapsed() < BUSY, "waited");
            busy.store(false, Ordering::Relaxed);
            written(&s);
            assert_eq!(s.load(at(2)).unwrap(), Some(vec![version; 90_000]));
        }
        // Moved about in the file, as that's made smaller.
        s.save(&[(at(1), vec![7], 2), (at(2), vec![8], 9)]).unwrap();
        written(&s);
        assert_eq!(s.load(at(1)).unwrap(), Some(vec![7]));
        assert_eq!(s.load(at(2)).unwrap(), Some(vec![8]));
        drop(s);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_doesnt_wait_for_the_disk_and_nothing_is_lost() {
        let dir = std::env::temp_dir().join(format!("brickstead-behind-{}", std::process::id()));
        let refuse = Arc::new(AtomicBool::new(true));
        let open = || {
            Behind::new(|| {
                Ok(Slow {
                    disk: FsBackend::new(&dir)?,
                    refuse: refuse.clone(),
                    busy: Arc::default(),
                })
            })
            .unwrap()
        };
        let mut s = open();
        let start = Instant::now();
        s.save_clock(b"one").unwrap();
        s.save(&[(at(1), vec![1; 9000], 1), (at(5), vec![5], 1)])
            .unwrap();
        // It's there at once, wherever it's got to.
        for _ in 0..50 {
            assert_eq!(s.load(at(1)).unwrap(), Some(vec![1; 9000]));
            assert_eq!(s.saved_range(3, -4, -9, 9).unwrap(), Some((1, 5)));
            assert_eq!(s.saved_range(3, -4, 2, 4).unwrap(), None);
        }
        s.save(&[(at(1), vec![2], 2)]).unwrap();
        assert_eq!(s.load(at(1)).unwrap(), Some(vec![2]));
        assert_eq!(s.load(at(2)).unwrap(), None);
        assert!(start.elapsed() < SLOW, "waited");
        // What was refused is kept for when it isn't.
        std::thread::sleep(2 * SLOW);
        refuse.store(false, Ordering::Relaxed);
        s.save_pets(b"cat").unwrap();
        drop(s);
        let mut s = open();
        assert_eq!(s.load_clock().unwrap().as_deref(), Some(&b"one"[..]));
        assert_eq!(s.load_pets().unwrap().as_deref(), Some(&b"cat"[..]));
        assert_eq!(s.load(at(1)).unwrap(), Some(vec![2]));
        assert_eq!(s.load(at(5)).unwrap(), Some(vec![5]));
        assert_eq!(s.saved_range(3, -4, -9, 9).unwrap(), Some((1, 5)));
        drop(s);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A disk that's gone after so many more writes, as if the server had been
    /// killed then.
    struct Dying(FsBackend, Arc<std::sync::atomic::AtomicI32>);

    impl Dying {
        fn go_on(&self) -> std::io::Result<()> {
            match self.1.fetch_sub(1, Ordering::Relaxed) {
                1.. => Ok(()),
                _ => Err(std::io::Error::other("gone")),
            }
        }
    }

    impl Backend for Dying {
        type Storage = std::fs::File;
        fn open(&mut self, r: IVec3, create: bool) -> std::io::Result<Option<std::fs::File>> {
            if create {
                self.go_on()?;
            }
            self.0.open(r, create)
        }
        fn regions(&mut self) -> std::io::Result<Vec<IVec3>> {
            self.0.regions()
        }
        fn read_file(&mut self, name: &str) -> std::io::Result<Option<Vec<u8>>> {
            self.0.read_file(name)
        }
        fn write_file(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
            self.go_on()?;
            self.0.write_file(name, data)
        }
    }

    fn save_as(s: &mut impl Saves, v: u8) {
        s.begin();
        s.save_lives(&[v]).unwrap();
        s.save_constructs(&[v]).unwrap();
        s.save_away(7, &[v]).unwrap();
        s.save_hot(&[v]).unwrap();
        s.save_named("mod.king.bin", &[v]).unwrap();
        s.save_named("mods.bin", &[v]).unwrap();
        // (The thread doesn't start on half of it.)
        std::thread::sleep(Duration::from_millis(5));
        s.save(&[(at(1), vec![v], v as u64), (at(99), vec![v], v as u64)])
            .unwrap();
        s.whole();
    }

    #[test]
    fn a_save_is_only_finished_in_the_files_a_world_has() {
        for name in ["hot.bin", "away.0.bin", "mods.bin", "mod.king_2.bin"] {
            assert!(is_saved(name), "{name}");
        }
        for name in [
            "",
            "saving.bin",
            "mod..bin",
            "mod.../x.bin",
            "mod.A.bin",
            "mod.a.b.bin",
            "../mods.bin",
            "/mods.bin",
            "r.0.0.0.sbr",
        ] {
            assert!(!is_saved(name), "{name}");
        }
    }

    /// What's in a bag isn't in the world as well, nor gone from both.
    #[test]
    fn a_world_stopped_while_it_is_saved_is_all_before_or_all_after() {
        let dir = std::env::temp_dir().join(format!("brickstead-halfway-{}", std::process::id()));
        let mut after = 0;
        for writes in 0..13 {
            let _ = std::fs::remove_dir_all(&dir);
            save_as(&mut Behind::open(&dir).unwrap(), 1);
            let left = Arc::new(std::sync::atomic::AtomicI32::new(writes));
            let mut s = Behind::new(|| Ok(Dying(FsBackend::new(&dir)?, left.clone()))).unwrap();
            save_as(&mut s, 2);
            drop(s);
            // With no room on the disk it isn't opened half saved.
            let noted = std::fs::read(dir.join(NOTE)).is_ok_and(|n| !n.is_empty());
            let full = Behind::new(|| Ok(Dying(FsBackend::new(&dir)?, Arc::default())));
            assert_eq!(full.is_err(), noted, "after {writes} writes");
            drop(full);
            let mut s = Behind::open(&dir).unwrap();
            let found = [
                s.load_lives().unwrap(),
                s.load_constructs().unwrap(),
                s.load_away(7).unwrap(),
                s.load_hot().unwrap(),
                s.load_named("mod.king.bin").unwrap(),
                s.load_named("mods.bin").unwrap(),
                s.load(at(1)).unwrap(),
                s.load(at(99)).unwrap(),
            ];
            let all = |v| found.iter().all(|f| *f == Some(vec![v]));
            assert!(all(1) || all(2), "after {writes} writes: {found:?}");
            assert!(all(2) || after == 0);
            after += u32::from(all(2));
        }
        assert!((1..13).contains(&after), "{after}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
