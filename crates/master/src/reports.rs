//! What players say is wrong (`/report`), kept for whoever runs this to look
//! into: a folder each, with `report.md` and `shot.png`.

use std::io;
use std::path::{Path, PathBuf};

use superbrick_common::auth;
use superbrick_common::master::{REPORT_TEXT, Report, civil};

use crate::db::User;

/// Most kept at once: with pictures of a few MB each that's a few GB. After
/// that someone has to clear up.
const MOST: usize = 1000;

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

/// Keep `report` by `user`, sent at `now`, in a folder of its own in `root`.
pub fn keep(root: &Path, user: &User, report: &Report, now: u64) -> Result<PathBuf, Refused> {
    let png = report.png().map_err(Refused::Bad)?;
    if report.text.len() > REPORT_TEXT {
        return Err(Refused::Bad("that's too long".into()));
    }
    // (It may be read in a terminal, which some characters are orders to.)
    let text: String = (report.text.chars())
        .filter(|&c| c == '\n' || !c.is_control())
        .collect();
    std::fs::create_dir_all(root)?;
    if std::fs::read_dir(root)?.count() >= MOST {
        return Err(Refused::Full);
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
    std::fs::write(dir.join("shot.png"), png)?;
    let from = format!(
        "Sent by {} ({}), {date} {time} UTC. The rest is what their game says.\n\n",
        user.name,
        auth::uuid(&user.id)
    );
    std::fs::write(dir.join("report.md"), from + &text)?;
    Ok(dir)
}
