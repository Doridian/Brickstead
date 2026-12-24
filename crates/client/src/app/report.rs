//! What the player says is wrong, with what they're looking at, where they
//! are and in which world, so whoever looks into it can go and see. It's
//! typed in a dialog, whose picture is of the frame before it opens and can
//! be left out, or as `/report <text>`, with the next frame drawn. Signed in
//! to an account, it's sent to the hub; and natively it's saved, in a folder
//! of its own under `reports/` (or `$SUPERBRICK_REPORTS`): `report.md` and
//! `shot.png`.

#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use superbrick_common::hub::{self, Report, civil};

use super::App;
use crate::net::{online, profile};
use crate::renderer::Picture;
use crate::ui::menu::Screen;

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

/// What a report being written is of: as it was when that began.
pub struct Seen {
    facts: Facts,
    /// When that was (seconds since 1970).
    secs: u64,
    /// The frame drawn then, once it's there.
    picture: Arc<Mutex<Option<Picture>>>,
    /// What's typed to begin with, and whether it's from the pause menu:
    /// till the dialog shows.
    opening: Option<(String, bool)>,
}

/// The picture to go with a report.
enum Shot {
    Left,
    Taken(Picture),
    /// The next frame.
    Next,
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

/// The report's words, with a word of its picture if there's one.
fn body(text: &str, f: &Facts, secs: u64, picture: bool) -> String {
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
         {shot}\n\
         To look again (a fresh copy of the world, or a new one with its seed):\n\n\
         ```\nSUPERBRICK_SEED={seed} SUPERBRICK_DAY={day:.3} SUPERBRICK_CAMERA=\"@{ux:.0},{uy:.0},{uz:.0},{yaw:.1},{pitch:.1}\"\n```\n\n\
         In game: `/tp {mx:.2} {my:.2} {mz:.2}`\n",
        shot = if picture { "- Screenshot: shot.png\n" } else { "" },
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
        day = f.day.rem_euclid(superbrick_common::season::YEAR),
        weather = f.weather,
    )
}

/// `report` for a hub that said `why` it won't have it, if it's only that it
/// has no picture: up to 0.2.7 they wanted one, so it's a single pixel.
fn for_older_hub(report: &Report, why: &str) -> Option<Report> {
    if !report.shot.is_empty() || !why.contains(hub::NO_PNG) {
        return None;
    }
    let pixel = Picture {
        size: (1, 1),
        rgba: vec![0; 4],
    };
    Some(Report::new(report.text.clone(), &pixel.png().ok()?))
}

/// Send it, and say how that went. No `png` is no picture.
fn send(text: String, png: &[u8], said: Said, saved: Option<String>) {
    let tell = move |sent: Result<(), String>| {
        let saved = saved.map_or(String::new(), |dir| format!(" (it's saved in {dir})"));
        said.lock().expect("not poisoned").push(match sent {
            Ok(()) => "report sent, thank you!".into(),
            Err(why) => format!("couldn't send the report: {why}{saved}"),
        });
    };
    let report = Report::new(text, png);
    online::send_report(&report.clone(), move |sent| {
        let again = (sent.as_ref().err()).and_then(|why| for_older_hub(&report, why));
        match again {
            Some(report) => online::send_report(&report, tell),
            None => tell(sent),
        }
    });
}

/// The same with a picture, or none.
fn send_with(picture: Option<Picture>, text: String, said: Said, saved: Option<String>) {
    match picture.map(|p| p.no_wider(WIDE).png()).transpose() {
        Ok(png) => send(text, &png.unwrap_or_default(), said, saved),
        Err(err) => log::error!("a report's picture: {err}"),
    }
}

/// Save its picture natively, and send it if `signed_in`.
#[cfg(not(target_arch = "wasm32"))]
fn finish(text: String, dir: &Path, picture: Option<Picture>, signed_in: bool, said: Said) {
    let shown = dir.canonicalize().unwrap_or(dir.into());
    let shown = shown.display().to_string();
    if let Some(picture) = &picture {
        let saved = (picture.png().map_err(std::io::Error::other))
            .and_then(|png| std::fs::write(dir.join("shot.png"), png));
        if let Err(err) = saved {
            log::error!("saving a report's picture: {err}");
        }
    }
    if !signed_in {
        let line = format!("report saved to {shown}. Signed in to an account, it's sent to us too");
        said.lock().expect("not poisoned").push(line);
        return;
    }
    send_with(picture, text, said, Some(shown));
}

impl App {
    /// `/report text`: where we are and which world, and the next frame
    /// drawn.
    pub(super) fn report(&mut self, text: &str) {
        if text.is_empty() {
            self.chat.push("usage: /report what's wrong".into());
            return;
        }
        let facts = self.facts();
        self.make_report(text, facts, hub::now(), Shot::Next);
    }

    /// Have a report written, of the next frame, which is drawn without a
    /// menu: the dialog opens after it.
    pub(super) fn ask_report(&mut self, paused: bool, text: String) {
        let facts = self.facts();
        let Some(renderer) = self.renderer.as_mut().filter(|_| self.session.is_playing()) else {
            return;
        };
        let picture = Arc::new(Mutex::new(None));
        let to = picture.clone();
        renderer.capture_next_frame(Box::new(move |p| {
            *to.lock().expect("not poisoned") = Some(p);
        }));
        self.menu.close();
        self.reporting = Some(Seen {
            facts,
            secs: hub::now(),
            picture,
            opening: Some((text, paused)),
        });
    }

    /// After a frame: open the dialog if that was the one for it, or forget
    /// what it was of once it's gone.
    pub(super) fn show_report(&mut self) {
        let Some(seen) = &mut self.reporting else {
            return;
        };
        if let Some((text, paused)) = seen.opening.take() {
            self.set_inventory(false);
            self.open_book(None);
            self.held = None;
            self.fly.release_all();
            self.set_grab(false);
            self.menu.show(Screen::report(text, paused));
        } else if !self.menu.is_reporting() {
            self.reporting = None;
        }
    }

    /// Send what was written in the dialog, with the picture if it's to go.
    pub(super) fn send_report(&mut self, text: &str, shot: bool) {
        let Some(seen) = self.reporting.take() else {
            return;
        };
        let picture = seen.picture.lock().expect("not poisoned").take();
        let shot = match picture {
            _ if !shot => Shot::Left,
            Some(picture) => Shot::Taken(picture),
            // (A browser hasn't got it yet.)
            None => Shot::Next,
        };
        self.make_report(text, seen.facts, seen.secs, shot);
    }

    fn facts(&self) -> Facts {
        Facts {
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
        }
    }

    fn make_report(&mut self, text: &str, facts: Facts, secs: u64, shot: Shot) {
        let signed_in = profile::with(|p| p.account().is_some());
        if cfg!(target_arch = "wasm32") && !signed_in {
            let how = "sign in to an account (main menu, Multiplayer) to send reports";
            self.chat.push(how.into());
            return;
        }
        let seen = !matches!(shot, Shot::Left);
        let sent = body(text, &facts, secs, seen);
        let said = self.report_said.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let done = {
            // The folder's nobody else's business: only in what stays here.
            let mut kept = facts;
            if let Some(dir) = self.session.folder() {
                kept.world += &format!(" (folder {})", dir.display());
            }
            let made = folder(secs).and_then(|dir| {
                std::fs::write(dir.join("report.md"), body(text, &kept, secs, seen))?;
                Ok(dir)
            });
            let dir = match made {
                Ok(dir) => dir,
                Err(err) => {
                    let line = format!("couldn't save the report: {err}");
                    return self.chat.push(line);
                }
            };
            move |picture| {
                std::thread::spawn(move || finish(sent, &dir, picture, signed_in, said));
            }
        };
        #[cfg(target_arch = "wasm32")]
        let done = move |picture| send_with(picture, sent, said, None);
        match (shot, &mut self.renderer) {
            (Shot::Left, _) => done(None),
            (Shot::Taken(picture), _) => done(Some(picture)),
            (Shot::Next, Some(renderer)) => {
                renderer.capture_next_frame(Box::new(move |picture| done(Some(picture))));
            }
            (Shot::Next, None) => {}
        }
    }

    /// Say in the chat what there is to say of reports sent.
    pub(super) fn say_reports(&mut self) {
        for line in std::mem::take(&mut *self.report_said.lock().expect("not poisoned")) {
            self.chat.push(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            world: "Castle".into(),
            seed: Some(7),
            pos: glam::DVec3::new(100.0, 200.0, 300.0),
            yaw: 0.0,
            pitch: 0.0,
            day: 0.5,
            weather: "as the world has it".into(),
            walking: true,
        }
    }

    #[test]
    fn a_report_only_speaks_of_a_picture_that_is_there() {
        let with = body("a wall fell", &facts(), 0, true);
        assert!(
            with.contains("\n- Screenshot: shot.png\n\nTo look again"),
            "{with}"
        );
        let without = body("a wall fell", &facts(), 0, false);
        let words = without.to_lowercase();
        assert!(
            !words.contains("shot") && !words.contains("picture"),
            "{without}"
        );
        assert!(without.contains("(set)") || without.contains("has it\n\nTo look again"));
    }

    #[test]
    fn a_hub_that_wants_a_picture_gets_a_pixel_only_if_there_is_none() {
        let bare = Report::new("hm".into(), &[]);
        let old = "400: the picture isn't a PNG";
        let again = for_older_hub(&bare, old).unwrap();
        assert!(again.png().unwrap().is_some_and(|png| png.len() < 100));
        assert_eq!(again.text, bare.text);
        assert_eq!(for_older_hub(&bare, "you're not signed in"), None);
        assert_eq!(for_older_hub(&again, old), None, "not over and over");
    }
}
