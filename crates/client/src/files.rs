//! Files the player picks to open or has saved somewhere, outside of what
//! the game keeps itself: the system's own dialogs, and what's dropped on
//! the window or the page.
//!
//! Natively the dialog is another program that nearly every system has
//! (`zenity` or `kdialog`, PowerShell, `osascript`): a library for them would
//! bring GTK or D-Bus with it for this one thing. Where there's none, a file
//! can be dropped on the window, and what's saved goes to a folder that's
//! told. All of it goes on beside the game, which asks each frame what's come
//! of it.

use std::path::PathBuf;
use std::sync::Arc;

use brickstead_common::threads::Mutex;

/// No file that's opened is bigger (bytes).
const MOST: u64 = 32 << 20;

/// What came of asking for a file, or saving one.
#[derive(Clone, Debug, PartialEq)]
pub enum Came {
    /// This one's to be opened.
    File { name: String, bytes: Vec<u8> },
    /// It's saved; where, if that isn't plain.
    Saved(Option<PathBuf>),
    /// It didn't work, and why.
    Not(String),
}

/// Files on their way.
#[derive(Clone, Default)]
pub struct Files {
    came: Arc<Mutex<Vec<Came>>>,
}

impl Files {
    fn give(&self, came: Came) {
        if let Ok(mut all) = self.came.lock() {
            all.push(came);
        }
    }

    /// What's come since the last time.
    pub fn take(&self) -> Vec<Came> {
        self.came
            .lock()
            .map_or_else(|_| Vec::new(), |mut all| std::mem::take(&mut *all))
    }

    /// Have the player pick a file to open. In a browser it's only let while
    /// something was just clicked.
    pub fn ask(&self) {
        sys::ask(self);
    }

    /// Save `bytes` where the player says, as `name` if they don't say
    /// otherwise.
    pub fn save(&self, name: &str, bytes: Vec<u8>) {
        sys::save(self, name, bytes);
    }
}

fn too_big() -> Came {
    Came::Not(format!("That file is bigger than {} MB.", MOST >> 20))
}

/// `name` without what some system has no place for in a file's name.
pub fn plain_name(name: &str) -> String {
    let name: String = (name.chars())
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(60)
        .collect();
    let name = name.trim_matches([' ', '.', '-']);
    if name.is_empty() {
        "model".into()
    } else {
        name.into()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod sys;

#[cfg(target_arch = "wasm32")]
#[path = "web/pick.rs"]
mod sys;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files_are_ones_any_system_takes() {
        assert_eq!(plain_name("My house"), "My house");
        assert_eq!(plain_name("../a/b:c?"), "a-b-c");
        assert_eq!(plain_name(" .\n"), "model");
        assert_eq!(plain_name(&"x".repeat(500)).len(), 60);
    }
}
