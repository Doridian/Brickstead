//! What players say is wrong (`/report`), kept for whoever runs this to look
//! into: a folder each, with `report.md` and, unless the player left it out, `shot.png`.

use std::io;
use std::path::{Path, PathBuf};

use brickstead_common::auth;
use brickstead_common::hub::{REPORT_TEXT, Report, civil, is_unseen};

use crate::db::User;
use crate::issues;

/// Most kept at once: with pictures of a few MB each that's a few GB. After
/// that someone has to clear up.
const MOST: usize = 1000;
/// Most of those from one player, so that nobody uses up everyone's.
const MOST_FROM_ONE: usize = 100;

/// Why one wasn't kept.
pub enum Refused {
    /// Something's wrong with it.
    Bad(String),
    Full,
    Io(io::Error),
}

impl From<io::Error> for Refused {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Keep `report` by `user`, sent at `now`, in a folder of its own in `root`,
/// to be filed as an issue if `file` (`issues.rs`).
pub fn keep(
    root: &Path,
    user: &User,
    report: &Report,
    now: u64,
    file: bool,
) -> Result<PathBuf, Refused> {
    let png = report.png().map_err(Refused::Bad)?;
    if report.text.len() > REPORT_TEXT {
        return Err(Refused::Bad("that's too long".into()));
    }
    // (It may be read in a terminal, which some characters are orders to.)
    let text: String = (report.text.chars())
        .filter(|&c| c == '\n' || !(c.is_control() || is_unseen(c)))
        .collect();
    std::fs::create_dir_all(root)?;
    let (mut all, mut theirs) = (0, 0);
    for entry in std::fs::read_dir(root)? {
        all += 1;
        let name = entry?.file_name();
        theirs += usize::from(name.to_str().and_then(sender) == Some(&user.name));
    }
    if all >= MOST {
        return Err(Refused::Full);
    }
    if theirs >= MOST_FROM_ONE {
        return Err(Refused::Bad(
            "that's a lot of reports: we'll look at those first".into(),
        ));
    }
    let (date, time) = civil(now);
    let name = format!("{date}_{}_{}", time.replace(':', ""), user.name);
    let mut dir = root.join(&name);
    let mut n = 1;
    // Two in one second get folders of their own.
    while let Err(err) = std::fs::create_dir(&dir) {
        if err.kind() != io::ErrorKind::AlreadyExists || n > 20 {
            return Err(err.into());
        }
        n += 1;
        dir = root.join(format!("{name}-{n}"));
    }
    let from = format!(
        "Sent by {} ({}), {date} {time} UTC. The rest is what their game says.\n\n",
        user.name,
        auth::uuid(&user.id)
    );
    let text = from + &text;
    let mut files = vec![("report.md", text.as_bytes())];
    if let Some(png) = &png {
        files.push(("shot.png", png));
    }
    if file {
        // Last, when all there is to file is there.
        files.push((issues::MARK, issues::WAITING.as_bytes()));
    }
    fill(&dir, &files)?;
    Ok(dir)
}

/// Who sent the report in the folder `name`, as [`keep`] calls them.
pub fn sender(name: &str) -> Option<&str> {
    // Names may have underscores, but no dashes.
    name.splitn(3, '_').nth(2)?.split('-').next()
}

/// Write `files` in `dir`: all of them, or it goes, as half a report is no
/// use and would count as one.
fn fill(dir: &Path, files: &[(&str, &[u8])]) -> io::Result<()> {
    let written =
        (files.iter()).try_for_each(|(name, bytes)| std::fs::write(dir.join(name), bytes));
    if written.is_err()
        && let Err(err) = std::fs::remove_dir_all(dir)
    {
        log::error!("clearing up {}: {err}", dir.display());
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let name = format!("brickstead-kept-{}", auth::hex(&auth::random::<8>()));
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn called(name: &str) -> User {
        User {
            id: [1; 16],
            name: name.into(),
            renamed: 0,
            email: None,
            activated: true,
        }
    }

    #[test]
    fn one_player_doesnt_use_up_everyones_reports() {
        let root = Folder::new();
        let report = Report::new("hm".into(), b"\x89PNG\r\n\x1a\n");
        let (ann, other) = (called("Ann"), called("x_Ann"));
        // (Some in the same second, whose folders are numbered.)
        for n in 0..MOST_FROM_ONE as u64 {
            assert!(keep(&root.0, &ann, &report, n / 10, false).is_ok());
        }
        let more = keep(&root.0, &ann, &report, 1000, false);
        assert!(matches!(more, Err(Refused::Bad(_))));
        assert!(keep(&root.0, &other, &report, 1000, false).is_ok());
    }

    #[test]
    fn half_a_report_isnt_kept() {
        let root = Folder::new();
        let dir = root.0.join("one");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(fill(&dir, &[("shot.png", b"a"), ("no/such", b"b")]).is_err());
        assert!(!dir.exists());
    }
}
