//! The file the game was started from, and putting another in its place
//! while it runs: Linux lets one be replaced, Windows only moved aside.

use std::fs::{self, File as Handle, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use brickstead_server::http;
use sha2::{Digest, Sha256};

use super::release::File;

/// How long getting it may take: slow lines are fine.
const PATIENCE: Duration = Duration::from_secs(60 * 60);
/// What another game was getting is left alone for this long.
const LEFT: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Place(PathBuf);

impl Place {
    /// Where this game is, if it's a file of its own that can be replaced.
    pub fn find() -> Option<Self> {
        let running = std::env::current_exe().ok()?;
        if cfg!(target_os = "windows") {
            return Some(Self(running));
        }
        if !cfg!(target_os = "linux") {
            return None;
        }
        // Of an AppImage it's the image. (Others started from one have the
        // variables too, but aren't in it.)
        let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
        let inside = PathBuf::from(std::env::var_os("APPDIR")?);
        (image.is_absolute() && running.starts_with(inside)).then_some(Self(image))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Beside it, a file of ours for `what`.
    fn beside(&self, what: &str) -> PathBuf {
        let name = self.0.file_name().unwrap_or_default().to_string_lossy();
        self.0.with_file_name(format!(".{name}.{what}"))
    }

    /// Where the running one goes on Windows.
    fn old(&self) -> PathBuf {
        self.beside("old")
    }

    /// Take away what updates before left.
    pub fn tidy(&self) {
        // (Still running, it stays.)
        let _ = fs::remove_file(self.old());
        let (start, end) = (self.beside(""), ".new");
        let start = start.file_name().unwrap_or_default().to_string_lossy();
        let Some(Ok(all)) = self.0.parent().map(fs::read_dir) else {
            return;
        };
        for entry in all.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let changed = entry.metadata().and_then(|m| m.modified());
            let age = changed.ok().and_then(|t| t.elapsed().ok());
            if name.starts_with(&*start) && name.ends_with(end) && age.is_some_and(|a| a > LEFT) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Have `file` be here, unless it is.
    pub fn put(&self, file: &File) -> Result<(), String> {
        let hash = file.hash().ok_or("its hash makes no sense")?;
        let same = fs::metadata(&self.0).is_ok_and(|m| m.len() == file.size);
        if same && hash_of(&self.0).is_ok_and(|h| h == hash) {
            return Ok(());
        }
        let new = self.beside(&format!("{}.new", std::process::id()));
        // (Made first: where that doesn't work there's no need to get it.)
        let mut to = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&new)
            .map_err(|e| format!("{}: {e}", new.display()))?;
        let done = fetch(file, &mut to)
            .and_then(|got| match got == hash {
                true => Ok(()),
                false => Err("what came isn't what's signed".into()),
            })
            .and_then(|()| {
                drop(to);
                self.swap(&new).map_err(|e| e.to_string())
            });
        if done.is_err() {
            let _ = fs::remove_file(&new);
        }
        done
    }

    /// Put `new` in its place.
    fn swap(&self, new: &Path) -> io::Result<()> {
        // (It can be run, if this one can.)
        fs::set_permissions(new, fs::metadata(&self.0)?.permissions())?;
        if !cfg!(target_os = "windows") {
            return fs::rename(new, &self.0);
        }
        let old = self.old();
        let _ = fs::remove_file(&old);
        if old.exists() {
            // That's the one running: what's here came after it.
            return fs::rename(new, &self.0);
        }
        fs::rename(&self.0, &old)?;
        fs::rename(new, &self.0).inspect_err(|_| {
            // Never without a game.
            let _ = fs::rename(&old, &self.0);
        })
    }
}

/// Get `file` into `to`, and the hash of what came.
fn fetch(file: &File, to: &mut Handle) -> Result<[u8; 32], String> {
    let away = |e: ureq::Error| format!("can't get it: {e}");
    let mut response = http::agent()
        .get(&file.url)
        .config()
        .timeout_global(Some(PATIENCE))
        // (Wherever it comes from, it's the hash that counts.)
        .max_redirects(5)
        .build()
        .call()
        .map_err(away)?;
    if !response.status().is_success() {
        return Err(format!("can't get it: {}", response.status()));
    }
    let body = response.body_mut().as_reader();
    copy(body, to, file.size).map_err(|e| format!("can't get it: {e}"))
}

/// Copy `size` bytes at most, and one to tell there are more.
fn copy(from: impl Read, to: &mut Handle, size: u64) -> io::Result<[u8; 32]> {
    let mut from = from.take(size.saturating_add(1));
    let (mut hash, mut part) = (Sha256::new(), vec![0; 64 << 10]);
    loop {
        let n = from.read(&mut part)?;
        if n == 0 {
            break;
        }
        hash.update(&part[..n]);
        to.write_all(&part[..n])?;
    }
    to.sync_all()?;
    Ok(hash.finalize().into())
}

fn hash_of(path: &Path) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let (mut file, mut part) = (Handle::open(path)?, vec![0; 64 << 10]);
    loop {
        match file.read(&mut part)? {
            0 => return Ok(hash.finalize().into()),
            n => hash.update(&part[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_game_takes_the_place_of_the_old_one_and_can_be_run() {
        let dir = std::env::temp_dir().join(format!("sb-place-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let place = Place(dir.join("Brickstead.AppImage"));
        fs::write(place.path(), "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(place.path(), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let was = fs::metadata(place.path()).unwrap().permissions();
        let new = place.beside("1.new");
        fs::write(&new, "new").unwrap();
        place.swap(&new).unwrap();
        assert_eq!(fs::read(place.path()).unwrap(), b"new");
        assert_eq!(fs::metadata(place.path()).unwrap().permissions(), was);
        place.tidy();
        let left = fs::read_dir(&dir).unwrap().count();
        assert_eq!(left, 1, "nothing's left beside it");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn more_than_was_said_is_not_what_was_signed() {
        let path = std::env::temp_dir().join(format!("sb-place-copy-{}", std::process::id()));
        let copied = |size| copy(&b"abc"[..], &mut Handle::create(&path).unwrap(), size);
        let whole: [u8; 32] = Sha256::digest(b"abc").into();
        assert_eq!(copied(3).unwrap(), whole);
        assert_ne!(copied(1).unwrap(), <[u8; 32]>::from(Sha256::digest(b"a")));
        assert_eq!(hash_of(&path).unwrap(), Sha256::digest(b"ab")[..]);
        fs::remove_file(&path).unwrap();
    }
}
