//! Files natively: the system's dialogs, each a program that's run and says
//! what was picked.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{Came, Files, MOST, too_big};

/// What a dialog came to.
enum Picked {
    Path(PathBuf),
    /// The player thought better of it.
    None,
    /// There's no such dialog here.
    Missing,
}

/// Run one, and take what it writes as a path.
fn run(command: &mut Command) -> Picked {
    let out = match command.stdin(Stdio::null()).stderr(Stdio::null()).output() {
        Ok(out) => out,
        Err(err) => {
            if err.kind() != ErrorKind::NotFound {
                log::warn!("a file dialog: {err}");
            }
            return Picked::Missing;
        }
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let path = text.trim_end_matches(['\n', '\r']);
    match (out.status.success(), path.is_empty()) {
        (true, false) => Picked::Path(path.into()),
        // (It says 1 if it was closed; anything else is trouble.)
        (true, true) => Picked::None,
        (false, _) if out.status.code() == Some(1) => Picked::None,
        _ => {
            log::warn!("a file dialog ended with {}", out.status);
            Picked::Missing
        }
    }
}

/// The dialog to open a file, or to save one as `name`.
#[cfg(not(any(windows, target_os = "macos")))]
fn dialog(save: Option<&str>) -> Picked {
    let mut zenity = Command::new("zenity");
    zenity.args(["--file-selection", "--title=Brickstead"]);
    let mut kdialog = Command::new("kdialog");
    match save {
        Some(name) => {
            // (The newer ones always ask before writing over something.)
            zenity.args(["--save", "--confirm-overwrite"]);
            zenity.arg(format!("--filename={name}"));
            kdialog.args(["--getsavefilename", name]);
        }
        None => {
            zenity.arg("--file-filter=Models | *.ldr *.mpd *.io *.sbplan *.LDR *.MPD");
            zenity.arg("--file-filter=All files | *");
            kdialog.args(["--getopenfilename", "."]);
            kdialog.arg("*.ldr *.mpd *.io *.sbplan|Models\n*|All files");
        }
    }
    // Each desktop's own first.
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let order = match desktop.contains("KDE") {
        true => [&mut kdialog, &mut zenity],
        false => [&mut zenity, &mut kdialog],
    };
    for command in order {
        match run(command) {
            Picked::Missing => {}
            done => return done,
        }
    }
    Picked::Missing
}

#[cfg(windows)]
fn dialog(save: Option<&str>) -> Picked {
    use std::os::windows::process::CommandExt;
    /// No console window for it.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // (The name goes by the environment: nothing in it is ever run.)
    let kind = match save {
        Some(_) => "Save",
        None => "Open",
    };
    let script = format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8;\
         Add-Type -AssemblyName System.Windows.Forms;\
         $d=New-Object System.Windows.Forms.{kind}FileDialog;\
         $d.FileName=$env:BRICKSTEAD_FILE;\
         $d.Filter='Models|*.ldr;*.mpd;*.io;*.sbplan|All files|*.*';\
         $f=New-Object System.Windows.Forms.Form -Property @{{TopMost=$true}};\
         if($d.ShowDialog($f) -eq 'OK'){{[Console]::Write($d.FileName)}}"
    );
    run(Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .env("BRICKSTEAD_FILE", save.unwrap_or_default())
        .creation_flags(CREATE_NO_WINDOW))
}

#[cfg(target_os = "macos")]
fn dialog(save: Option<&str>) -> Picked {
    let mut command = Command::new("osascript");
    match save {
        // (The name's handed to it, not written into it.)
        Some(name) => command.args([
            "-e",
            "on run argv",
            "-e",
            "POSIX path of (choose file name default name (item 1 of argv))",
            "-e",
            "end run",
            name,
        ]),
        None => command.args(["-e", "POSIX path of (choose file)"]),
    };
    run(&mut command)
}

/// The file at `path`, if it's one and not too big.
fn read(path: &Path) -> Came {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let open = || -> std::io::Result<Vec<u8>> {
        // (One byte more tells one that's too big, whatever it says it is.)
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(ErrorKind::InvalidInput.into());
        }
        file.take(MOST + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    match open() {
        Ok(bytes) if bytes.len() as u64 > MOST => too_big(),
        Ok(bytes) => Came::File {
            name: name.into_owned(),
            bytes,
        },
        Err(err) => Came::Not(format!("Couldn't open {name}: {err}")),
    }
}

/// Do `f` beside the game.
fn aside(files: &Files, f: impl FnOnce() -> Option<Came> + Send + 'static) {
    let files = files.clone();
    let made = std::thread::Builder::new()
        .name("files".into())
        .spawn(move || {
            if let Some(came) = f() {
                files.give(came);
            }
        });
    if let Err(err) = made {
        log::error!("no thread for files: {err}");
    }
}

pub(super) fn ask(files: &Files) {
    aside(files, || match dialog(None) {
        Picked::Path(path) => Some(read(&path)),
        Picked::None => None,
        Picked::Missing => Some(Came::Not(
            "This system has no dialog to pick a file with (install zenity or kdialog): \
             drop the file on the window instead."
                .into(),
        )),
    });
}

pub(super) fn save(files: &Files, name: &str, bytes: Vec<u8>) {
    let name = name.to_owned();
    aside(files, move || {
        let (path, told) = match dialog(Some(&name)) {
            Picked::Path(path) => (path, true),
            Picked::None => return None,
            // To a folder of ours, then.
            Picked::Missing => {
                let folder = crate::worlds::kept("models", "BRICKSTEAD_MODELS");
                if let Err(err) = std::fs::create_dir_all(&folder) {
                    return Some(Came::Not(format!("Couldn't save it: {err}")));
                }
                (folder.join(&name), false)
            }
        };
        Some(match std::fs::write(&path, bytes) {
            Ok(()) => Came::Saved((!told).then(|| std::path::absolute(&path).unwrap_or(path))),
            Err(err) => Came::Not(format!("Couldn't save it: {err}")),
        })
    });
}

impl Files {
    /// The file at `path` was dropped on the window.
    pub fn dropped(&self, path: PathBuf) {
        aside(self, move || Some(read(&path)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_file_comes_with_its_name_and_a_folder_does_not() {
        let dir = std::env::temp_dir().join(format!("brickstead-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a house.ldr");
        std::fs::write(&path, b"0 hello").unwrap();
        let came = Came::File {
            name: "a house.ldr".into(),
            bytes: b"0 hello".to_vec(),
        };
        assert_eq!(read(&path), came);
        assert!(matches!(read(&dir), Came::Not(_)));
        assert!(matches!(read(&dir.join("none")), Came::Not(_)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What a dialog says, whatever program it is.
    #[test]
    #[cfg(unix)]
    fn a_dialog_that_is_closed_or_missing_is_told_apart() {
        let sh = |script: &str| run(Command::new("sh").args(["-c", script]));
        assert!(matches!(sh("echo '/a b/c.ldr'"), Picked::Path(p) if p == Path::new("/a b/c.ldr")));
        assert!(matches!(sh("exit 1"), Picked::None));
        assert!(matches!(sh("exit 5"), Picked::Missing));
        assert!(matches!(
            run(&mut Command::new("brickstead-no-such-thing")),
            Picked::Missing
        ));
    }
}
