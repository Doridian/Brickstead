//! `/report <text>`: what the player says is wrong, with what they're looking
//! at, where they are and in which world, so whoever looks into it can go and
//! see. Signed in to an account, it's sent to the master server; and natively
//! it's saved, in a folder of its own under `reports/` (or
//! `$SUPERBRICK_REPORTS`): `report.md` and `shot.png` (the next frame drawn).

#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use superbrick_common::master::{self, Report, civil};

use super::App;
use crate::net::{online, profile};
use crate::renderer::Picture;

/// Widest picture sent (pixels): a big window's is many MB.
const WIDE: u32 = 1920;

/// What there is to say about reports on their way, for the chat.
pub type Said = Arc<Mutex<Vec<String>>>;

/// What a report says besides the player's words.
pub struct Facts {
    /// The world: its name and folder, or the server joined.
    pub world: String,
    pub seed: Option<u64>,
    /// Camera position, lattice units, and yaw and pitch in radians.
    pub pos: glam::DVec3,
    pub yaw: f32,
    pub pitch: f32,
    /// The time, in days.
    pub day: f64,
    pub weather: String,
    pub walking: bool,
}

/// Where reports are saved.
#[cfg(not(target_arch = "wasm32"))]
fn root() -> PathBuf {
    crate::worlds::kept("reports", "SUPERBRICK_REPORTS")
}

/// The folder for a report made at `secs`, made.
#[cfg(not(target_arch = "wasm32"))]
fn folder(secs: u64) -> std::io::Result<PathBuf> {
    let (date, time) = civil(secs);
    let mut dir = root().join(format!("{date}_{}", time.replace(':', "")));
    // Two in one second get folders of their own.
    let mut n = 1;
    while dir.exists() {
        n += 1;
        dir = root().join(format!("{date}_{}-{n}", time.replace(':', "")));
    }
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The report's words.
fn body(text: &str, f: &Facts, secs: u64) -> String {
    let (date, time) = civil(secs);
    let m = f.pos / 100.0;
    let (yaw, pitch) = (f.yaw.to_degrees(), f.pitch.to_degrees());
    let minutes = (f.day.rem_euclid(1.0) * 24.0 * 60.0) as u32;
    let seed = f.seed.map_or("unknown".into(), |s| s.to_string());
    format!(
        "# Report, {date} {time} UTC\n\n\
         {text}\n\n\
         - World: {world}, seed {seed}, worldgen version {gen}\n\
         - Build: {version}\n\
         - At: x {mx:.2}, y {my:.2}, z {mz:.2} m (units {ux:.0}, {uy:.0}, {uz:.0}), \
         yaw {yaw:.1}°, pitch {pitch:.1}°, {mode}\n\
         - Time of day: {hh:02}:{mm:02} ({day:.3}), weather {weather}\n\
         - Screenshot: shot.png\n\n\
         To look again (a fresh copy of the world, or a new one with its seed):\n\n\
         ```\nSUPERBRICK_SEED={seed} SUPERBRICK_DAY={day:.3} SUPERBRICK_CAMERA=\"@{ux:.0},{uy:.0},{uz:.0},{yaw:.1},{pitch:.1}\"\n```\n\n\
         In game: `/tp {mx:.2} {my:.2} {mz:.2}`\n",
        world = f.world,
        gen = superbrick_worldgen::GEN_VERSION,
        version = env!("CARGO_PKG_VERSION"),
        mx = m.x,
        my = m.y,
        mz = m.z,
        ux = f.pos.x,
        uy = f.pos.y,
        uz = f.pos.z,
        mode = if f.walking { "walking" } else { "flying" },
        hh = minutes / 60,
        mm = minutes % 60,
        // (The moon is as it was, too.)
        day = f.day.rem_euclid(superbrick_common::sky::MONTH),
        weather = f.weather,
    )
}

/// Send it, and say how that went.
fn send(text: String, png: &[u8], said: Said, saved: Option<String>) {
    let report = Report::new(text, png);
    online::send_report(&report, move |sent| {
        let saved = saved.map_or(String::new(), |dir| format!(" (it's saved in {dir})"));
        said.lock().expect("not poisoned").push(match sent {
            Ok(()) => "report sent, thank you!".into(),
            Err(why) => format!("couldn't send the report: {why}{saved}"),
        });
    });
}

/// Save it natively, and send it if `signed_in`, once `picture` is there.
#[cfg(not(target_arch = "wasm32"))]
fn finish(text: String, dir: &Path, picture: Picture, signed_in: bool, said: Said) {
    let shown = dir.canonicalize().unwrap_or(dir.into());
    let shown = shown.display().to_string();
    let saved = (picture.png().map_err(std::io::Error::other))
        .and_then(|png| std::fs::write(dir.join("shot.png"), png));
    if let Err(err) = saved {
        log::error!("saving a report's picture: {err}");
    }
    if !signed_in {
        let line = format!("report saved to {shown}. Signed in to an account, it's sent to us too");
        said.lock().expect("not poisoned").push(line);
        return;
    }
    match picture.no_wider(WIDE).png() {
        Ok(png) => send(text, &png, said, Some(shown)),
        Err(err) => log::error!("a report's picture: {err}"),
    }
}

impl App {
    /// Report `text`: where we are and which world, and the next frame drawn.
    pub(super) fn report(&mut self, text: &str) {
        if text.is_empty() {
            self.chat.push("usage: /report what's wrong".into());
            return;
        }
        let signed_in = profile::with(|p| p.account().is_some());
        if cfg!(target_arch = "wasm32") && !signed_in {
            let how = "sign in to an account (main menu, Multiplayer) to send reports";
            self.chat.push(how.into());
            return;
        }
        let facts = Facts {
            world: self.session.place().to_owned(),
            seed: self.session.seed(),
            pos: self.camera.pos,
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            day: self.day(),
            weather: self
                .session
                .weather()
                .and_then(|(_, w)| w)
                .map_or("as the world has it".into(), |w| format!("{w:?} (set)")),
            walking: self.fly.walking,
        };
        let secs = master::now();
        let sent = body(text, &facts, secs);
        let said = self.report_said.clone();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            // The folder's nobody else's business: only in what stays here.
            let mut kept = facts;
            if let Some(dir) = self.session.folder() {
                kept.world += &format!(" (folder {})", dir.display());
            }
            let made = folder(secs).and_then(|dir| {
                std::fs::write(dir.join("report.md"), body(text, &kept, secs))?;
                Ok(dir)
            });
            match made {
                Ok(dir) => renderer.capture_next_frame(Box::new(move |picture| {
                    std::thread::spawn(move || finish(sent, &dir, picture, signed_in, said));
                })),
                Err(err) => self.chat.push(format!("couldn't save the report: {err}")),
            }
        }
        #[cfg(target_arch = "wasm32")]
        renderer.capture_next_frame(Box::new(move |picture: Picture| {
            match picture.no_wider(WIDE).png() {
                Ok(png) => send(sent, &png, said, None),
                Err(err) => log::error!("a report's picture: {err}"),
            }
        }));
    }

    /// Say in the chat what there is to say of reports sent.
    pub(super) fn say_reports(&mut self) {
        for line in std::mem::take(&mut *self.report_said.lock().expect("not poisoned")) {
            self.chat.push(line);
        }
    }
}
