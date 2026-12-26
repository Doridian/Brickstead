//! Unpacking sound files, on a thread of its own.

use std::borrow::Cow;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use brickstead_common::threads::{self, Mutex};
use lewton::inside_ogg::OggStreamReader;

use super::*;

/// A sound unpacked: its channels one after another in each moment.
pub(super) struct Clip {
    pub channels: usize,
    pub rate: f32,
    pub samples: Vec<i16>,
}

/// How much more of a round there is at each end of its file (moments).
pub(super) const SPARE: usize = 2048;

/// What's in a file.
pub(super) type Bytes = Cow<'static, [u8]>;

/// One being unpacked.
pub(super) struct Unpacking {
    reader: OggStreamReader<Cursor<Bytes>>,
    clip: Clip,
}

impl Unpacking {
    pub(super) fn new(bytes: Bytes) -> Option<Self> {
        let reader = OggStreamReader::new(Cursor::new(bytes))
            .map_err(|e| log::warn!("sound: {e}"))
            .ok()?;
        let clip = Clip {
            channels: reader.ident_hdr.audio_channels as usize,
            rate: reader.ident_hdr.audio_sample_rate as f32,
            samples: Vec::new(),
        };
        Some(Self { reader, clip })
    }

    /// What came of it. Rounds have a bit more of themselves at both ends,
    /// as Vorbis is rough there: that's cut off, going over from what
    /// follows the end into the start, which aren't quite the same.
    pub(super) fn done(self) -> Clip {
        let mut clip = self.clip;
        if clip.channels == 2 && clip.samples.len() > 4 * SPARE {
            let on = clip.samples.split_off(clip.samples.len() - 2 * SPARE);
            clip.samples.drain(..2 * SPARE);
            for (i, (s, on)) in clip.samples.iter_mut().zip(on).enumerate() {
                let k = (i / 2) as f32 / SPARE as f32;
                *s = (on as f32 * (1.0 - k) + *s as f32 * k) as i16;
            }
        }
        clip
    }

    /// A little further; whether there's more.
    pub(super) fn step(&mut self) -> bool {
        match self.reader.read_dec_packet_itl() {
            Ok(Some(some)) => {
                self.clip.samples.extend(some);
                true
            }
            Ok(None) => false,
            Err(e) => {
                log::warn!("sound: {e}");
                false
            }
        }
    }
}

/// A file to be unpacked.
pub(super) struct Wanted {
    pub file: File,
    /// Whether something waits for it.
    pub soon: bool,
    /// What's in it, once that's here and until it's begun.
    pub bytes: Option<Bytes>,
}

#[derive(Default)]
pub(super) struct Asked {
    pub files: Vec<Wanted>,
    /// Whether there's a thread at it.
    pub going: bool,
}

/// Unpacks files on a thread, which ends when there are no more.
pub(super) struct Unpacker {
    work: Work,
    pub done: Receiver<(Key, Clip)>,
}

#[derive(Clone)]
struct Work {
    asked: Arc<Mutex<Asked>>,
    send: Sender<(Key, Clip)>,
}

impl Work {
    /// `file` has come, or can't be had.
    fn came(&self, file: File, bytes: Option<Bytes>) {
        let mut asked = self.asked.lock().expect("lock poisoned");
        if bytes.is_none() {
            asked.files.retain(|f| key(f.file) != key(file));
            return;
        }
        if let Some(f) = asked.files.iter_mut().find(|f| key(f.file) == key(file)) {
            f.bytes = bytes;
        }
        if std::mem::replace(&mut asked.going, true) {
            return;
        }
        drop(asked);
        let Self { asked, send } = self.clone();
        threads::spawn("sounds".into(), move || unpack_all(&asked, &send));
    }
}

impl Unpacker {
    pub(super) fn new() -> Self {
        let (send, done) = channel();
        let asked = Arc::default();
        Self {
            work: Work { asked, send },
            done,
        }
    }

    /// Unpack `file`, before others if something waits for it (`soon`).
    pub(super) fn ask(&self, file: File, soon: bool) {
        let bytes = None;
        let wanted = Wanted { file, soon, bytes };
        let mut asked = self.work.asked.lock().expect("lock poisoned");
        asked.files.push(wanted);
        drop(asked);
        #[cfg(not(target_arch = "wasm32"))]
        self.work.came(file, Some(file.bytes.into()));
        #[cfg(target_arch = "wasm32")]
        {
            let work = self.work.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let bytes = crate::web::files::sound(file.name).await;
                let bytes = bytes.map_err(|e| log::warn!("sound {}: {e:?}", file.name));
                work.came(file, bytes.ok().map(Cow::Owned));
            });
        }
    }

    /// Something waits for `file` now, asked for before.
    pub(super) fn hurry(&self, file: File) {
        let mut asked = self.work.asked.lock().expect("lock poisoned");
        if let Some(f) = asked.files.iter_mut().find(|f| key(f.file) == key(file)) {
            f.soon = true;
        }
    }
}

/// Unpack what's asked for and here until there's no more.
pub(super) fn unpack_all(asked: &Mutex<Asked>, done: &Sender<(Key, Clip)>) {
    let mut started: HashMap<Key, Unpacking> = HashMap::new();
    loop {
        // (Looked at anew for each bit: a footstep doesn't wait for 20 s of
        // rain.)
        let (k, bytes) = {
            let mut asked = asked.lock().expect("lock poisoned");
            let here = |f: &&mut Wanted| f.bytes.is_some() || started.contains_key(&key(f.file));
            let next = (asked.files.iter_mut().filter(here)).min_by_key(|f| !f.soon);
            let Some(f) = next else {
                asked.going = false;
                return;
            };
            (key(f.file), f.bytes.take())
        };
        if let Some(new) = bytes.and_then(Unpacking::new) {
            started.insert(k, new);
        }
        if started.get_mut(&k).is_some_and(|u| u.step()) {
            continue;
        }
        let mut left = asked.lock().expect("lock poisoned");
        left.files.retain(|f| key(f.file) != k);
        drop(left);
        if let Some(u) = started.remove(&k) {
            // (Nobody's there to hear it once the game's over.)
            let _ = done.send((k, u.done()));
        }
    }
}
