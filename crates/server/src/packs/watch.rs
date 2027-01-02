//! Reads the packs anew when their files have changed, on a thread of its own.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, SystemTime};

use super::Packs;

/// How often it looks.
const EVERY: Duration = Duration::from_secs(1);

/// Every file, how big it is and when it was last written.
type Files = Vec<(PathBuf, u64, Option<SystemTime>)>;

fn files(dir: &Path, deep: usize, out: &mut Files) {
    let Ok(all) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in all.flatten().take(1000) {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() && deep > 0 {
            files(&entry.path(), deep - 1, out);
        } else {
            out.push((entry.path(), meta.len(), meta.modified().ok()));
        }
    }
}

fn look(dir: &Path) -> Files {
    let mut out = Files::new();
    files(dir, 3, &mut out);
    out.sort();
    out
}

/// What there's to read comes out of the first; the second asks for it. The
/// thread ends with the server.
pub(super) fn start(dir: PathBuf, watches: bool) -> (Receiver<Packs>, Sender<()>) {
    let (send, news) = channel();
    let (again, asked) = channel::<()>();
    let run = move || {
        let mut read = look(&dir);
        let mut before = read.clone();
        loop {
            let wait = match watches {
                true => asked.recv_timeout(EVERY),
                false => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let asked = match wait {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let now = look(&dir);
            // (Only once they've been let be for a moment: an editor writes
            // them one by one.)
            let settled = now == before && now != read;
            before.clone_from(&now);
            if asked || settled {
                read = now;
                if send.send(Packs::read(&dir)).is_err() {
                    return;
                }
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("packs".into()).spawn(run) {
        log::error!("can't look for changes to packs: {e}");
    }
    (news, again)
}
