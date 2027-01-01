//! What a dedicated server's world is made from: the seed kept in its
//! folder, or, the first time, the one asked for or a random one.

use std::path::{Path, PathBuf};

use anyhow::Context;
use brickstead_common::seed;

use crate::saving::CLOCK_FILE;

/// What servers up to 0.4.0, which didn't keep the seed, made a world from
/// if they weren't told.
const UNTOLD: u64 = 1;

/// The folder in `worlds` to play in if nobody said: `world`; if that's of
/// another seed than `asked`, `world-2` and so on.
pub fn folder(worlds: &Path, asked: Option<u64>) -> PathBuf {
    let Some(asked) = asked else {
        return worlds.join("world");
    };
    // Where servers up to 0.5.4 had it.
    let old = worlds.join(format!("seed-{asked}"));
    if old.is_dir() {
        return old;
    }
    let goes = |dir: &PathBuf| match std::fs::read_to_string(dir.join(seed::FILE)) {
        Ok(text) => seed::kept(&text) == Some(asked),
        Err(_) => !dir.join(CLOCK_FILE).exists() || asked == UNTOLD,
    };
    (1..)
        .map(|k| match k {
            1 => worlds.join("world"),
            k => worlds.join(format!("world-{k}")),
        })
        .find(goes)
        .expect("some folder is free")
}

/// The seed of the world in folder `dir`, which is kept there from here on.
/// `asked` is only for a world that has none yet: with another one, the land
/// wouldn't go with what's built.
pub fn of_world(dir: &Path, asked: Option<u64>) -> anyhow::Result<u64> {
    let path = dir.join(seed::FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let kept = seed::kept(&text)
                .with_context(|| format!("{} has no line seed=NUMBER", path.display()))?;
            if let Some(other) = asked.filter(|&a| a != kept) {
                log::warn!("this world's seed is {kept}: --seed {other} is only for a new one");
            }
            Ok(kept)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let seed = asked.unwrap_or_else(|| match dir.join(CLOCK_FILE).exists() {
                true => UNTOLD,
                false => seed::random(),
            });
            // Whole or not at all: half a number would be another world.
            let new = path.with_extension("new");
            std::fs::write(&new, format!("seed={seed}\n"))
                .and_then(|()| std::fs::rename(&new, &path))
                .with_context(|| format!("writing {}", path.display()))?;
            Ok(seed)
        }
        Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::auth;

    /// `test` in an empty world folder.
    fn in_folder(test: impl FnOnce(&Path)) {
        let name = format!("brickstead-seed-{}", auth::hex(&auth::random::<8>()));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        test(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_world_gets_a_random_seed_and_keeps_it() {
        let mut seeds = Vec::new();
        for _ in 0..3 {
            in_folder(|dir| {
                let seed = of_world(dir, None).unwrap();
                assert_eq!(of_world(dir, None).unwrap(), seed);
                seeds.push(seed);
            });
        }
        assert!(seeds.iter().any(|&s| s != seeds[0]), "{seeds:?}");
    }

    #[test]
    fn a_seed_asked_for_is_only_for_a_new_world() {
        in_folder(|dir| {
            assert_eq!(of_world(dir, Some(54)).unwrap(), 54);
            assert_eq!(of_world(dir, Some(55)).unwrap(), 54);
            assert_eq!(of_world(dir, None).unwrap(), 54);
        });
    }

    #[test]
    fn each_seed_asked_for_has_a_folder_it_is_found_in_again() {
        in_folder(|dir| {
            let open = |seed| {
                let at = folder(dir, seed);
                std::fs::create_dir_all(&at).unwrap();
                of_world(&at, seed).unwrap();
                at.file_name().unwrap().to_str().unwrap().to_string()
            };
            assert_eq!(open(Some(54)), "world");
            assert_eq!(open(Some(55)), "world-2");
            assert_eq!(open(Some(54)), "world");
            assert_eq!(open(Some(55)), "world-2");
            assert_eq!(open(None), "world");
            std::fs::create_dir_all(dir.join("seed-7")).unwrap();
            assert_eq!(open(Some(7)), "seed-7");
        });
    }

    #[test]
    fn worlds_from_before_seeds_were_kept_stay_as_they_are() {
        in_folder(|dir| {
            std::fs::write(dir.join(CLOCK_FILE), b"").unwrap();
            assert_eq!(of_world(dir, None).unwrap(), UNTOLD);
        });
    }

    #[test]
    fn a_seed_that_cant_be_read_is_not_replaced() {
        in_folder(|dir| {
            let file = dir.join(seed::FILE);
            std::fs::write(&file, "seed=5x\n").unwrap();
            assert!(of_world(dir, Some(3)).is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "seed=5x\n");
        });
    }
}
