//! Unpacking sound files, on a thread of its own.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use lewton::inside_ogg::OggStreamReader;
use superbrick_common::threads::{self, Mutex};

use super::*;

/// A sound unpacked: its channels one after another in each moment.
pub(super) struct Clip {
    pub channels: usize,
    pub rate: f32,
    pub samples: Vec<i16>,
}

/// How much more of a round there is at each end of its file (moments).
pub(super) const SPARE: usize = 2048;

/// One being unpacked.
pub(super) struct Unpacking {
    reader: OggStreamReader<Cursor<File>>,
    clip: Clip,
}

impl Unpacking {
    pub(super) fn new(file: File) -> Option<Self> {
        let reader = OggStreamReader::new(Cursor::new(file))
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

/// Files to be unpacked, and whether something waits for each.
#[derive(Default)]
pub(super) struct Asked {
    pub files: Vec<(File, bool)>,
    /// Whether there's a thread at it.
    pub going: bool,
}

/// Unpacks files on a thread, which ends when there are no more.
pub(super) struct Unpacker {
    asked: Arc<Mutex<Asked>>,
    pub send: Sender<(Key, Clip)>,
    pub done: Receiver<(Key, Clip)>,
}

impl Unpacker {
    pub(super) fn new() -> Self {
        let (send, done) = channel();
        Self {
            asked: Arc::default(),
            send,
            done,
        }
    }

    /// Unpack `file`, before others if something waits for it (`soon`).
    pub(super) fn ask(&self, file: File, soon: bool) {
        let mut asked = self.asked.lock().expect("lock poisoned");
        asked.files.push((file, soon));
        if std::mem::replace(&mut asked.going, true) {
            return;
        }
        drop(asked);
        let (asked, send) = (self.asked.clone(), self.send.clone());
        threads::spawn("sounds".into(), move || unpack_all(&asked, &send));
    }

    /// Something waits for `file` now, asked for before.
    pub(super) fn hurry(&self, file: File) {
        let mut asked = self.asked.lock().expect("lock poisoned");
        if let Some(f) = asked.files.iter_mut().find(|f| key(f.0) == key(file)) {
            f.1 = true;
        }
    }
}

/// Unpack what's asked for until there's no more.
pub(super) fn unpack_all(asked: &Mutex<Asked>, done: &Sender<(Key, Clip)>) {
    let mut started: HashMap<Key, Unpacking> = HashMap::new();
    loop {
        // (Looked at anew for each bit: a footstep doesn't wait for 20 s of
        // rain.)
        let file = {
            let mut asked = asked.lock().expect("lock poisoned");
            let files = &asked.files;
            let soon = files.iter().find(|f| f.1).or(files.first());
            let Some(&(file, _)) = soon else {
                asked.going = false;
                return;
            };
            file
        };
        let k = key(file);
        if !started.contains_key(&k)
            && let Some(new) = Unpacking::new(file)
        {
            started.insert(k, new);
        }
        if started.get_mut(&k).is_some_and(|u| u.step()) {
            continue;
        }
        let mut left = asked.lock().expect("lock poisoned");
        left.files.retain(|f| key(f.0) != k);
        drop(left);
        if let Some(u) = started.remove(&k) {
            // (Nobody's there to hear it once the game's over.)
            let _ = done.send((k, u.done()));
        }
    }
}
