//! What the player says is wrong, with what they're looking at, where they
//! are and in which world, so whoever looks into it can go and see. It's
//! typed in a dialog, whose picture is of the frame before it opens and can
//! be left out, or as `/report <text>`, with the next frame drawn. It's sent
//! to the hub, for which one has to be signed in to an account. Nothing of
//! it is saved here: nobody'd read that.

use std::sync::{Arc, Mutex};

use brickstead_common::hub::{self, Report, civil};

use super::App;
use crate::net::{online, profile};
use crate::renderer::Picture;
use crate::ui::menu::Screen;

/// Widest picture sent (pixels): a big window's is many MB.
const WIDE: u32 = 1920;

/// What has become of reports on their way.
#[derive(Default)]
pub struct Post {
    /// To be said in the chat.
    lines: Vec<String>,
    /// What the player wrote in the last one, if that couldn't be sent.
    unsent: Option<String>,
}

pub type Said = Arc<Mutex<Post>>;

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
         ```\nBRICKSTEAD_SEED={seed} BRICKSTEAD_DAY={day:.3} BRICKSTEAD_CAMERA=\"@{ux:.0},{uy:.0},{uz:.0},{yaw:.1},{pitch:.1}\"\n```\n\n\
         In game: `/tp {mx:.2} {my:.2} {mz:.2}`\n",
        shot = if picture { "- Screenshot: shot.png\n" } else { "" },
        world = f.world,
        gen = brickstead_worldgen::GEN_VERSION,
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
        day = f.day.rem_euclid(brickstead_common::season::YEAR),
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

/// Send it with that picture, if any, and say how that went. If it didn't,
/// the player's own `words` are kept for the next time the dialog opens.
fn send(picture: Option<Picture>, text: String, words: String, said: Said) {
    let tell = move |sent: Result<(), String>| {
        let mut said = said.lock().expect("not poisoned");
        said.unsent = sent.is_err().then_some(words);
        said.lines.push(match sent {
            Ok(()) => "report sent, thank you!".into(),
            Err(why) => format!(
                "couldn't send the report: {why}. What you wrote is still there under \"Report a \
                 problem\", till you leave the game"
            ),
        });
    };
    let png = match picture.map(|p| p.no_wider(WIDE).png()).transpose() {
        Ok(png) => png.unwrap_or_default(),
        Err(err) => return tell(Err(format!("its picture: {err}"))),
    };
    let report = Report::new(text, &png);
    online::send_report(&report.clone(), move |sent| {
        let again = (sent.as_ref().err()).and_then(|why| for_older_hub(&report, why));
        match again {
            Some(report) => online::send_report(&report, tell),
            None => tell(sent),
        }
    });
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
        let text = match text.is_empty() {
            true => (self
                .report_said
                .lock()
                .expect("not poisoned")
                .unsent
                .clone())
            .unwrap_or(text),
            false => text,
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

    fn make_report(&mut self, words: &str, facts: Facts, secs: u64, shot: Shot) {
        if profile::with(|p| p.account().is_none()) {
            let how = "sign in to an account (main menu, Multiplayer) to send reports";
            self.chat.push(how.into());
            return;
        }
        let text = body(words, &facts, secs, !matches!(shot, Shot::Left));
        let (words, said) = (words.to_owned(), self.report_said.clone());
        let done = move |picture| {
            let go = move || send(picture, text, words, said);
            // (Making a PNG takes a while.)
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::spawn(go);
            #[cfg(target_arch = "wasm32")]
            go();
        };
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
        for line in std::mem::take(&mut self.report_said.lock().expect("not poisoned").lines) {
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
