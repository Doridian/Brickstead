//! The downloaded game keeping itself up to date: a thread asks the website
//! for a newer release, gets it, and puts it in the place of the file that's
//! running (`place.rs`), so the next start is the new one. The menu offers to
//! start it right away. Where that can't be done (macOS, a folder that isn't
//! ours to write in) the menu leads to the website instead.
//!
//! What's built from source, or by Nix, never looks.

mod place;
mod release;

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use brickstead_common::hub;
use brickstead_server::http;

use place::Place;
use release::{Release, Signed, is_newer};

const EVERY: Duration = Duration::from_secs(30 * 60);
/// Where the website says what's newest.
const PATH: &str = "/update.json";
/// Set for the new version as it's started: which that is meant to be.
const STARTED: &str = "BRICKSTEAD_UPDATED_TO";

/// A newer version.
#[derive(Clone, Debug, PartialEq)]
pub struct Newer {
    pub version: String,
    /// Whether it's in place, and only has to be started.
    pub ready: bool,
}

#[derive(Default)]
struct Shared {
    found: Mutex<Option<Newer>>,
    off: AtomicBool,
}

/// The thread that looks, if there's one.
#[derive(Default)]
pub struct Updates {
    shared: Arc<Shared>,
    wake: Option<Sender<()>>,
}

impl Updates {
    /// Look for newer versions from now on, if this is a build that does.
    /// Not before [`allow`](Self::allow) says whether it may.
    pub fn start() -> Self {
        let (Some(version), Some(site)) = (crate::RELEASE, hub::DEFAULT_URL) else {
            return Self::default();
        };
        let shared = Arc::new(Shared::default());
        let (wake, woken) = channel();
        let theirs = shared.clone();
        let started = std::thread::Builder::new()
            .name("updates".into())
            .spawn(move || look(&theirs, &woken, site, version));
        if let Err(err) = started {
            log::warn!("can't look for updates: {err}");
        }
        Self {
            shared,
            wake: Some(wake),
        }
    }

    /// Whether the player wants it.
    pub fn allow(&self, yes: bool) {
        // (Turned on, it's looked for at once.)
        if self.shared.off.swap(!yes, Relaxed) && yes {
            self.look_now();
        }
    }

    pub fn look_now(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.send(());
        }
    }

    pub fn found(&self) -> Option<Newer> {
        self.shared.found.lock().expect("not poisoned").clone()
    }
}

/// The thread's work, till the game's gone.
fn look(shared: &Shared, woken: &Receiver<()>, site: &str, version: &str) {
    let place = Place::find();
    if let Some(place) = &place {
        place.tidy();
    }
    // Started as a version it isn't, the file wasn't what the website said
    // or something put the old one back: it's not to go round for ever.
    let failed = std::env::var(STARTED).ok().filter(|v| v != version);
    loop {
        if !shared.off.load(Relaxed) {
            match newest(site, version) {
                Ok(Some(release)) => {
                    let place =
                        (place.as_ref()).filter(|_| failed.as_ref() != Some(&release.version));
                    let ready = place.is_some_and(|p| put(p, &release));
                    let found = Newer {
                        version: release.version,
                        ready,
                    };
                    *shared.found.lock().expect("not poisoned") = Some(found);
                }
                Ok(None) => {}
                Err(why) => log::warn!("can't look for updates: {why}"),
            }
        }
        // (Asked for many times meanwhile, once does.)
        match woken.recv_timeout(EVERY) {
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            _ => while woken.try_recv().is_ok() {},
        }
    }
}

/// The newest release, if that's newer than `version`.
fn newest(site: &str, version: &str) -> Result<Option<Release>, String> {
    let release = http::get::<Signed>(site, PATH)?.open()?;
    Ok(is_newer(&release.version, version).then_some(release))
}

/// Have `release` be what's in `place`. False if that's for the player to do.
fn put(place: &Place, release: &Release) -> bool {
    let Some(file) = release.files.get(std::env::consts::OS) else {
        return false;
    };
    match place.put(file) {
        Ok(()) => {
            log::info!("version {} is there for the next start", release.version);
            true
        }
        Err(why) => {
            log::warn!("can't update to {}: {why}", release.version);
            false
        }
    }
}

/// The new version, to be started once this one is done.
pub struct Next(Command);

impl Next {
    /// Become it, where that's possible: what started us (NixOS's
    /// `appimage-run`, for one) may end all we've started when we end.
    pub fn start(mut self) -> std::io::Result<()> {
        #[cfg(unix)]
        return Err(std::os::unix::process::CommandExt::exec(&mut self.0));
        #[cfg(not(unix))]
        return self.0.spawn().map(drop);
    }
}

/// How to start `version`, which is in place, with `also` in its environment.
pub fn next(version: &str, also: (&str, Option<String>)) -> Result<Next, String> {
    let place = Place::find().ok_or("this isn't a build that updates itself")?;
    if !place.path().is_file() {
        return Err(format!("{} is gone", place.path().display()));
    }
    let mut command = Command::new(place.path());
    command.args(std::env::args_os().skip(1));
    command.env(STARTED, version).env_remove(also.0);
    if let Some(what) = also.1 {
        command.env(also.0, what);
    }
    Ok(Next(command))
}
