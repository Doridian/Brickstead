//! Region files: section blobs saved in files of 8³ sections (§8.2).
//!
//! ```text
//! file   := header A | header B | data slots...
//! header := magic "SBRG" | format u16 | 0 u16 | generation u64
//!           | 512 × entry | crc32 u32          (padded to whole slots)
//! entry  := offset u32 (in slots; 0 = absent) | length u32 (bytes)
//!           | crc32 u32 (of the data) | section version u64
//! ```
//!
//! All integers are little-endian. Data lives in 256-byte slots. The
//! current header is the valid copy with the higher generation.
//!
//! **Crash safety without a journal:** a write puts the new data in space
//! the current header doesn't use, syncs, then writes the *other* header
//! copy with generation + 1, and syncs again. A crash before the header
//! write leaves the old header pointing at untouched data; a crash during
//! it leaves a copy with a bad checksum, so the old one stays current.
//!
//! Free space is never stored: it is whatever the current header doesn't
//! reference. Compaction moves entries from the end of the file into
//! earlier holes through the same write path, then truncates, so it is
//! crash-safe too and needs nothing from storage beyond positional I/O.
//!
//! This module stores opaque blobs (already encoded and compressed by
//! the caller), so the expensive work can stay on worker threads.

use std::collections::{BTreeSet, HashMap};
use std::io;

use glam::IVec3;
use thiserror::Error;

use crate::lattice::SectionPos;

/// Sections per region along each axis.
pub const REGION_SIZE: i32 = 8;
const ENTRIES: usize = (REGION_SIZE * REGION_SIZE * REGION_SIZE) as usize;
pub const SLOT: u64 = 256;
const MAGIC: &[u8; 4] = b"SBRG";
const FORMAT: u16 = 1;
const ENTRY_BYTES: usize = 20;
const HEADER_BYTES: usize = 4 + 2 + 2 + 8 + ENTRIES * ENTRY_BYTES + 4;
/// Slots per header copy.
const HEADER_SLOTS: u64 = (HEADER_BYTES as u64).div_ceil(SLOT);
/// First data slot, after both header copies.
const DATA_START: u64 = 2 * HEADER_SLOTS;
/// Compact when more than this share of the data area is dead...
const COMPACT_DEAD_RATIO: f64 = 0.4;
/// ...and the dead space is at least this many bytes.
const COMPACT_MIN_DEAD: u64 = 64 * 1024;

/// Positional I/O on one region file. Natively a `std::fs::File`; in the
/// browser an OPFS sync access handle (later).
pub trait Storage {
    /// Fill `buf` from `offset`. Reading past the end is an error.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Write `data` at `offset`, growing the file if needed.
    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()>;
    /// Current length in bytes.
    fn size(&mut self) -> io::Result<u64>;
    fn truncate(&mut self, len: u64) -> io::Result<()>;
    /// Make everything written so far durable.
    fn sync(&mut self) -> io::Result<()>;
}

#[derive(Debug, Error)]
pub enum RegionError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("region file has no valid header")]
    NoValidHeader,
    #[error("section {0} fails its checksum")]
    Checksum(usize),
    #[error("section {index} is {len} bytes, over the {max}-byte limit")]
    TooLarge {
        index: usize,
        len: usize,
        max: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    /// In slots; 0 means absent.
    offset: u32,
    len: u32,
    crc: u32,
    version: u64,
}

impl Entry {
    fn present(&self) -> bool {
        self.offset != 0
    }

    fn slots(&self) -> u64 {
        (self.len as u64).div_ceil(SLOT).max(1)
    }

    fn end(&self) -> u64 {
        self.offset as u64 + self.slots()
    }
}

#[derive(Clone, Debug)]
struct Header {
    generation: u64,
    entries: Vec<Entry>,
}

impl Header {
    fn empty() -> Self {
        Self {
            generation: 0,
            entries: vec![Entry::default(); ENTRIES],
        }
    }

    fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(HEADER_BYTES);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&FORMAT.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&self.generation.to_le_bytes());
        for e in &self.entries {
            b.extend_from_slice(&e.offset.to_le_bytes());
            b.extend_from_slice(&e.len.to_le_bytes());
            b.extend_from_slice(&e.crc.to_le_bytes());
            b.extend_from_slice(&e.version.to_le_bytes());
        }
        let crc = crc32fast::hash(&b);
        b.extend_from_slice(&crc.to_le_bytes());
        debug_assert_eq!(b.len(), HEADER_BYTES);
        b
    }

    /// `None` for anything but an intact header of a known format.
    fn decode(b: &[u8]) -> Option<Self> {
        let (body, crc) = b.split_at(HEADER_BYTES - 4);
        if &body[..4] != MAGIC || crc32fast::hash(body).to_le_bytes() != crc {
            return None;
        }
        let u16_at = |i: usize| u16::from_le_bytes(body[i..i + 2].try_into().unwrap());
        let u32_at = |i: usize| u32::from_le_bytes(body[i..i + 4].try_into().unwrap());
        let u64_at = |i: usize| u64::from_le_bytes(body[i..i + 8].try_into().unwrap());
        if u16_at(4) != FORMAT {
            return None;
        }
        let entries = (0..ENTRIES)
            .map(|i| {
                let o = 16 + i * ENTRY_BYTES;
                Entry {
                    offset: u32_at(o),
                    len: u32_at(o + 4),
                    crc: u32_at(o + 8),
                    version: u64_at(o + 12),
                }
            })
            .collect();
        Some(Self {
            generation: u64_at(8),
            entries,
        })
    }
}

/// One open region file.
pub struct Region<S: Storage> {
    storage: S,
    header: Header,
    /// Which header copy (0 = A, 1 = B) is current; writes go to the other.
    current: usize,
}

/// A change to one entry of a region.
pub struct Put<'a> {
    pub index: usize,
    /// `None` deletes the entry.
    pub data: Option<&'a [u8]>,
    pub version: u64,
}

impl<S: Storage> Region<S> {
    /// Open a region file; an empty file is a new, empty region.
    pub fn open(mut storage: S) -> Result<Self, RegionError> {
        if storage.size()? == 0 {
            return Ok(Self {
                storage,
                header: Header::empty(),
                current: 1,
            });
        }
        let mut copies = [None, None];
        let mut buf = vec![0; HEADER_BYTES];
        for (i, copy) in copies.iter_mut().enumerate() {
            if storage
                .read_at(i as u64 * HEADER_SLOTS * SLOT, &mut buf)
                .is_ok()
            {
                *copy = Header::decode(&buf);
            }
        }
        let current = match &copies {
            [Some(a), Some(b)] => (b.generation > a.generation) as usize,
            [Some(_), None] => 0,
            [None, Some(_)] => 1,
            [None, None] => return Err(RegionError::NoValidHeader),
        };
        let header = copies[current].take().expect("picked a valid copy");
        Ok(Self {
            storage,
            header,
            current,
        })
    }

    /// Index of a section within its region.
    pub fn index(pos: SectionPos) -> usize {
        let l = pos.0.rem_euclid(IVec3::splat(REGION_SIZE));
        (l.x + REGION_SIZE * (l.y + REGION_SIZE * l.z)) as usize
    }

    pub fn contains(&self, index: usize) -> bool {
        self.header.entries[index].present()
    }

    /// Stored section version, if present.
    pub fn version(&self, index: usize) -> Option<u64> {
        let e = self.header.entries[index];
        e.present().then_some(e.version)
    }

    pub fn get(&mut self, index: usize) -> Result<Option<Vec<u8>>, RegionError> {
        let e = self.header.entries[index];
        if !e.present() {
            return Ok(None);
        }
        let mut data = vec![0; e.len as usize];
        self.storage.read_at(e.offset as u64 * SLOT, &mut data)?;
        if crc32fast::hash(&data) != e.crc {
            return Err(RegionError::Checksum(index));
        }
        Ok(Some(data))
    }

    /// Apply a batch of changes atomically: after a crash, either all of
    /// them are visible or none.
    pub fn put(&mut self, puts: &[Put]) -> Result<(), RegionError> {
        let mut next = self.header.clone();
        // Space in use: everything the current header references, plus
        // what this batch has claimed so far.
        let mut used: Vec<(u64, u64)> = self
            .header
            .entries
            .iter()
            .filter(|e| e.present())
            .map(|e| (e.offset as u64, e.end()))
            .collect();
        for p in puts {
            let entry = match p.data {
                None => Entry::default(),
                Some(data) => {
                    let len = u32::try_from(data.len()).map_err(|_| RegionError::TooLarge {
                        index: p.index,
                        len: data.len(),
                        max: u32::MAX as usize,
                    })?;
                    let slots = (data.len() as u64).div_ceil(SLOT).max(1);
                    let offset = first_fit(&mut used, slots);
                    self.storage.write_at(offset * SLOT, data)?;
                    Entry {
                        offset: offset as u32,
                        len,
                        crc: crc32fast::hash(data),
                        version: p.version,
                    }
                }
            };
            next.entries[p.index] = entry;
        }
        self.commit(next)
    }

    fn commit(&mut self, mut next: Header) -> Result<(), RegionError> {
        self.storage.sync()?;
        next.generation = self.header.generation + 1;
        let target = 1 - self.current;
        self.storage
            .write_at(target as u64 * HEADER_SLOTS * SLOT, &next.encode())?;
        self.storage.sync()?;
        self.header = next;
        self.current = target;
        Ok(())
    }

    /// Bytes of the data area: (in use by live entries, total).
    pub fn usage(&mut self) -> Result<(u64, u64), RegionError> {
        let live = self
            .header
            .entries
            .iter()
            .filter(|e| e.present())
            .map(|e| e.slots() * SLOT)
            .sum();
        let total = self.storage.size()?.saturating_sub(DATA_START * SLOT);
        Ok((live, total))
    }

    pub fn needs_compaction(&mut self) -> Result<bool, RegionError> {
        let (live, total) = self.usage()?;
        let dead = total.saturating_sub(live);
        Ok(dead >= COMPACT_MIN_DEAD && dead as f64 > total as f64 * COMPACT_DEAD_RATIO)
    }

    /// Move entries towards the start of the file and truncate the tail.
    /// Each move is an ordinary crash-safe write.
    pub fn compact(&mut self) -> Result<(), RegionError> {
        // The entry that ends last, and the earliest hole that fits it.
        while let Some((index, e)) = self
            .header
            .entries
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, e)| e.present())
            .max_by_key(|(_, e)| e.offset)
        {
            let mut used: Vec<(u64, u64)> = self
                .header
                .entries
                .iter()
                .filter(|e| e.present())
                .map(|e| (e.offset as u64, e.end()))
                .collect();
            let to = first_fit(&mut used, e.slots());
            if to >= e.offset as u64 {
                break;
            }
            let data = self.get(index)?.expect("entry is present");
            self.put(&[Put {
                index,
                data: Some(&data),
                version: e.version,
            }])?;
        }
        let end = self
            .header
            .entries
            .iter()
            .filter(|e| e.present())
            .map(|e| e.end())
            .max()
            .unwrap_or(DATA_START);
        self.storage.truncate(end * SLOT)?;
        self.storage.sync()?;
        Ok(())
    }

    #[cfg(test)]
    fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }
}

/// Claim the first run of `slots` free slots after the headers, given the
/// used ranges (start, end) in slots; records the claim in `used`.
fn first_fit(used: &mut Vec<(u64, u64)>, slots: u64) -> u64 {
    used.sort_unstable();
    let mut at = DATA_START;
    for &(start, end) in used.iter() {
        if start >= at + slots {
            break;
        }
        at = at.max(end);
    }
    used.push((at, at + slots));
    at
}

/// Where region files live: opens the storage for a region key.
pub trait Backend {
    type Storage: Storage;
    /// Open a region's storage; `None` if it doesn't exist and `create` is
    /// false.
    fn open(&mut self, region: IVec3, create: bool) -> io::Result<Option<Self::Storage>>;

    /// Every region that has storage.
    fn regions(&mut self) -> io::Result<Vec<IVec3>>;

    /// A small file of other world data (such as players) by name, if
    /// there is one. Backends without such files have none.
    fn read_file(&mut self, name: &str) -> io::Result<Option<Vec<u8>>> {
        let _ = name;
        Ok(None)
    }

    /// Whether all that was written lasts, whatever happens next.
    fn is_written(&self) -> bool {
        true
    }

    /// Replace the file `name` with `data`, atomically.
    fn write_file(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        let _ = (name, data);
        Ok(())
    }
}

/// Region of the section at `pos`.
pub fn region_of(pos: SectionPos) -> IVec3 {
    pos.0.div_euclid(IVec3::splat(REGION_SIZE))
}

/// Most region files open at once: each has a file descriptor, of which a
/// process often has 1024 at most, and a server has two stores.
const MOST_OPEN: usize = 256;

/// All regions of a world, opened on demand.
pub struct RegionStore<B: Backend> {
    backend: B,
    regions: HashMap<IVec3, Region<B::Storage>>,
    /// The heights of the regions there are files for, by their x and z:
    /// so loads needn't ask for others, and a column's are found however
    /// far apart they are. Read when first needed.
    files: Option<HashMap<(i32, i32), BTreeSet<i32>>>,
}

impl<B: Backend> RegionStore<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            regions: HashMap::new(),
            files: None,
        }
    }

    /// The open region, opening its file if needed; `None` if it has no
    /// file and `create` is false.
    fn region(
        &mut self,
        key: IVec3,
        create: bool,
    ) -> Result<Option<&mut Region<B::Storage>>, RegionError> {
        if !self.regions.contains_key(&key) {
            let files = self.files()?.entry((key.x, key.z)).or_default();
            if !create && !files.contains(&key.y) {
                return Ok(None);
            }
            files.insert(key.y);
            let Some(storage) = self.backend.open(key, create)? else {
                return Ok(None);
            };
            let region = Region::open(storage)?;
            // (All of them, which is seldom: those in use are soon back.)
            if self.regions.len() >= MOST_OPEN {
                self.close_all();
            }
            self.regions.insert(key, region);
        }
        Ok(self.regions.get_mut(&key))
    }

    fn files(&mut self) -> io::Result<&mut HashMap<(i32, i32), BTreeSet<i32>>> {
        if self.files.is_none() {
            let mut files: HashMap<_, BTreeSet<i32>> = HashMap::new();
            for r in self.backend.regions()? {
                files.entry((r.x, r.z)).or_default().insert(r.y);
            }
            self.files = Some(files);
        }
        Ok(self.files.as_mut().expect("just read"))
    }

    /// The stored blob of a section, if it has been saved.
    pub fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError> {
        match self.region(region_of(pos), false)? {
            Some(r) => r.get(Region::<B::Storage>::index(pos)),
            None => Ok(None),
        }
    }

    /// The lowest and highest saved sections of column (x, z) from `from`
    /// to `to`, if any. Reads region headers only.
    pub fn saved_range(
        &mut self,
        x: i32,
        z: i32,
        from: i32,
        to: i32,
    ) -> Result<Option<(i32, i32)>, RegionError> {
        let at = region_of(SectionPos(IVec3::new(x, 0, z)));
        let (first, last) = (from.div_euclid(REGION_SIZE), to.div_euclid(REGION_SIZE));
        let ys: Vec<i32> = (self.files()?.get(&(at.x, at.z)))
            .map_or(Vec::new(), |f| f.range(first..=last).copied().collect());
        let mut range: Option<(i32, i32)> = None;
        for ry in ys {
            let Some(r) = self.region(at.with_y(ry), false)? else {
                continue;
            };
            let lo = ry * REGION_SIZE;
            for y in lo.max(from)..=(lo + REGION_SIZE - 1).min(to) {
                let pos = SectionPos(IVec3::new(x, y, z));
                if r.contains(Region::<B::Storage>::index(pos)) {
                    range = Some((range.map_or(y, |r| r.0), y));
                }
            }
        }
        Ok(range)
    }

    /// All that's saved in the regions at (x, z), however high. Reads their
    /// headers only.
    pub fn saved_in(&mut self, x: i32, z: i32) -> Result<Vec<SectionPos>, RegionError> {
        let ys: Vec<i32> =
            (self.files()?.get(&(x, z))).map_or(Vec::new(), |f| f.iter().copied().collect());
        let mut out = Vec::new();
        for y in ys {
            let key = IVec3::new(x, y, z);
            let Some(r) = self.region(key, false)? else {
                continue;
            };
            let there = (0..ENTRIES).filter(|&i| r.contains(i)).map(|i| {
                let (i, n) = (i as i32, REGION_SIZE);
                SectionPos(key * n + IVec3::new(i % n, i / n % n, i / n / n))
            });
            out.extend(there);
        }
        Ok(out)
    }

    /// Save blobs as (position, blob, section version). Each region's share
    /// of the batch is written atomically; regions that grew too sparse are
    /// compacted afterwards.
    pub fn save<'a>(
        &mut self,
        sections: impl IntoIterator<Item = (SectionPos, &'a [u8], u64)>,
    ) -> Result<(), RegionError> {
        let mut by_region: HashMap<IVec3, Vec<Put<'a>>> = HashMap::new();
        for (pos, data, version) in sections {
            by_region.entry(region_of(pos)).or_default().push(Put {
                index: Region::<B::Storage>::index(pos),
                data: Some(data),
                version,
            });
        }
        for (key, puts) in by_region {
            let region = self.region(key, true)?.expect("created on demand");
            region.put(&puts)?;
            if region.needs_compaction()? {
                region.compact()?;
            }
        }
        Ok(())
    }

    /// Another store has written to region `key` of the same place, and may
    /// have made it: it's opened anew when next needed.
    pub fn reopen(&mut self, key: IVec3) {
        self.regions.remove(&key);
        if let Some(files) = &mut self.files {
            files.entry((key.x, key.z)).or_default().insert(key.y);
        }
    }

    /// Close every open region file.
    pub fn close_all(&mut self) {
        self.regions.clear();
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
}

/// Region files in a directory, one file per region.
#[cfg(not(target_arch = "wasm32"))]
pub struct FsBackend {
    dir: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl FsBackend {
    pub fn new(dir: impl Into<std::path::PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Backend for FsBackend {
    type Storage = std::fs::File;

    fn open(&mut self, r: IVec3, create: bool) -> io::Result<Option<std::fs::File>> {
        let path = self.dir.join(region_name(r));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .open(path);
        match file {
            Ok(f) => Ok(Some(f)),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !create => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn regions(&mut self) -> io::Result<Vec<IVec3>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            out.extend(entry?.file_name().to_str().and_then(region_named));
        }
        Ok(out)
    }

    fn read_file(&mut self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.dir.join(name)) {
            Ok(data) => Ok(Some(data)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write_file(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        use std::io::Write;
        let tmp = self.dir.join(format!("{name}.tmp"));
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(tmp, self.dir.join(name))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage for std::fs::File {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        self.seek(SeekFrom::Start(offset))?;
        self.read_exact(buf)
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.seek(SeekFrom::Start(offset))?;
        self.write_all(data)
    }

    fn size(&mut self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.set_len(len)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.sync_data()
    }
}

/// Files of a world kept in memory, shared between a [`MemBackend`] and
/// whatever copies them somewhere lasting (the browser client mirrors
/// them to its origin-private file system).
#[derive(Default)]
pub struct MemFiles {
    pub files: HashMap<String, Vec<u8>>,
    /// Files changed since `take_dirty` last ran.
    dirty: std::collections::BTreeSet<String>,
    /// Those last taken are being copied.
    copying: bool,
}

impl MemFiles {
    /// The names of the files changed since the last call, in the order
    /// they're to be copied in. Say when they are ([`Self::copied`]).
    pub fn take_dirty(&mut self) -> Vec<String> {
        self.copying = !self.dirty.is_empty();
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// Whether file `name` isn't to be copied as those that `failed` weren't:
    /// the server counts on it that `constructs.bin` comes after all of
    /// `away.N.bin` (its `away.rs`), as it does by name.
    pub fn waits(name: &str, failed: &[String]) -> bool {
        name == "constructs.bin" && failed.iter().any(|f| f.starts_with("away."))
    }

    /// Those taken have been copied, but for `left`, which count as changed
    /// again.
    pub fn copied(&mut self, left: impl IntoIterator<Item = String>) {
        self.copying = false;
        self.dirty.extend(left);
    }
}

pub type SharedFiles = std::sync::Arc<std::sync::Mutex<MemFiles>>;

/// Region files (and other world files) in a [`MemFiles`].
pub struct MemBackend {
    pub files: SharedFiles,
}

fn region_name(r: IVec3) -> String {
    format!("r.{}.{}.{}.sbr", r.x, r.y, r.z)
}

/// The region a file called `name` holds, if it's a region's.
fn region_named(name: &str) -> Option<IVec3> {
    let mut parts = name.strip_prefix("r.")?.strip_suffix(".sbr")?.split('.');
    let mut next = || parts.next()?.parse().ok();
    let r = IVec3::new(next()?, next()?, next()?);
    (region_name(r) == name).then_some(r)
}

impl Backend for MemBackend {
    type Storage = MemStorage;

    fn open(&mut self, r: IVec3, create: bool) -> io::Result<Option<MemStorage>> {
        let name = region_name(r);
        let mut files = self.files.lock().expect("lock poisoned");
        if !files.files.contains_key(&name) {
            if !create {
                return Ok(None);
            }
            files.files.insert(name.clone(), Vec::new());
            files.dirty.insert(name.clone());
        }
        Ok(Some(MemStorage {
            files: self.files.clone(),
            name,
        }))
    }

    fn is_written(&self) -> bool {
        let files = self.files.lock().expect("lock poisoned");
        !files.copying && files.dirty.is_empty()
    }

    fn regions(&mut self) -> io::Result<Vec<IVec3>> {
        let files = self.files.lock().expect("lock poisoned");
        Ok(files.files.keys().filter_map(|n| region_named(n)).collect())
    }

    fn read_file(&mut self, name: &str) -> io::Result<Option<Vec<u8>>> {
        Ok(self
            .files
            .lock()
            .expect("lock poisoned")
            .files
            .get(name)
            .cloned())
    }

    fn write_file(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        let mut files = self.files.lock().expect("lock poisoned");
        files.files.insert(name.to_owned(), data.to_vec());
        files.dirty.insert(name.to_owned());
        Ok(())
    }
}

/// One region file of a [`MemBackend`].
pub struct MemStorage {
    files: SharedFiles,
    name: String,
}

impl MemStorage {
    fn with<T>(
        &self,
        f: impl FnOnce(&mut Vec<u8>, &mut std::collections::BTreeSet<String>) -> T,
    ) -> T {
        let mut files = self.files.lock().expect("lock poisoned");
        let MemFiles { files, dirty, .. } = &mut *files;
        f(files.entry(self.name.clone()).or_default(), dirty)
    }
}

impl Storage for MemStorage {
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.with(|data, _| {
            let src = usize::try_from(offset)
                .ok()
                .and_then(|o| data.get(o..o.checked_add(buf.len())?))
                .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
            buf.copy_from_slice(src);
            Ok(())
        })
    }

    fn write_at(&mut self, offset: u64, src: &[u8]) -> io::Result<()> {
        let name = self.name.clone();
        self.with(|data, dirty| {
            let o = usize::try_from(offset)
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            if data.len() < o + src.len() {
                data.resize(o + src.len(), 0);
            }
            data[o..o + src.len()].copy_from_slice(src);
            dirty.insert(name);
            Ok(())
        })
    }

    fn size(&mut self) -> io::Result<u64> {
        Ok(self.with(|data, _| data.len() as u64))
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        let name = self.name.clone();
        self.with(|data, dirty| {
            data.resize(len as usize, 0);
            dirty.insert(name);
        });
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
