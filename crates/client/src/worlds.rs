//! Singleplayer worlds (§7.1): each a folder of its own in the saves
//! (natively `saves/` or `$BRICKSTEAD_SAVES`; in the browser the
//! origin-private file system), holding the world's files and a small
//! `world.txt` with its name and seed. The folder is named after the world
//! when it's made or renamed, for people to find it by; the game goes by
//! `world.txt` alone. (In the browser, where nobody sees folders and they
//! can't be moved, it keeps the name it was made with.)
//!
//! In the browser the file system is only reached asynchronously, so the
//! list is kept here and refreshed after every change; natively changes
//! are made at once.

use brickstead_common::rules::Mode;
use brickstead_common::seed;

/// A world in the saves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldInfo {
    /// Its folder's name.
    pub id: String,
    pub name: String,
    pub seed: u64,
    /// When it was last played (seconds since 1970), if that's known.
    pub played: Option<u64>,
    /// What kind of game it was made as, if that was asked: the rules it
    /// starts with (its own file has them once it's been played).
    pub mode: Option<Mode>,
}

/// How long ago `then` was at `now` (seconds), in words.
pub fn ago(then: u64, now: u64) -> String {
    let secs = now.saturating_sub(then);
    let (n, unit) = match secs {
        0..60 => return "just now".into(),
        60..3600 => (secs / 60, "minute"),
        3600..86_400 => (secs / 3600, "hour"),
        86_400..2_592_000 => (secs / 86_400, "day"),
        _ => (secs / 2_592_000, "month"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// The file in a world's folder that names it.
pub const META: &str = seed::FILE;

/// Longest name a world can have, in characters.
pub const MAX_NAME: usize = 32;

/// `world.txt`'s contents for a world.
pub fn meta(name: &str, seed: u64, mode: Option<Mode>) -> String {
    let mode = mode.map_or(String::new(), |m| format!("mode={}\n", m.name()));
    format!("name={name}\nseed={seed}\n{mode}")
}

/// The world in folder `id`, from its `world.txt` (`meta`).
pub fn parse(id: &str, meta: Option<&str>) -> Option<WorldInfo> {
    let meta = meta?;
    let seed = seed::kept(meta)?;
    let (mut name, mut mode) = (None, None);
    for line in meta.lines() {
        if let Some(n) = line.strip_prefix("name=") {
            name = Some(n.trim().to_string());
        } else if let Some(m) = line.strip_prefix("mode=") {
            mode = Mode::of_world(m.trim());
        }
    }
    Some(WorldInfo {
        id: id.to_string(),
        name: name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| seed_name(seed)),
        seed,
        played: None,
        mode,
    })
}

/// A folder name for a world called `name` that isn't `taken`: the name in
/// small letters, with `-` for what file systems may not take, and a number
/// if there's one already.
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let small = name.to_lowercase();
    let words = small.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let base = match words.is_empty() {
        true => "world".to_string(),
        false => words.join("-"),
    };
    (1..)
        .map(|k| match k {
            1 => base.clone(),
            k => format!("{base}-{k}"),
        })
        .find(|id| !is_kept_free(id) && !taken(id))
        .expect("some id is free")
}

/// Whether no world made in the menu may have folder `id`: others of ours
/// (plans, in the browser) or what's opened by its seed ([`of_seed`]) go
/// there, or Windows has it for a device.
fn is_kept_free(id: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let device = |s: &str| s.len() == 1 && number(s);
    matches!(id, "plans" | "models" | "con" | "prn" | "aux" | "nul")
        || id.strip_prefix("seed-").is_some_and(number)
        || id.strip_prefix("com").is_some_and(device)
        || id.strip_prefix("lpt").is_some_and(device)
}

/// The world asked for by its seed alone, called "Seed 54": in the first
/// folder of that name with none of another seed in it. `meta` reads a
/// folder's [`META`].
pub fn of_seed(
    seed: u64,
    mode: Option<Mode>,
    meta_of: impl Fn(&str) -> Option<String>,
) -> WorldInfo {
    let new = meta(&seed_name(seed), seed, mode);
    (1..)
        .map(|k| match k {
            1 => format!("seed-{seed}"),
            k => format!("seed-{seed}-{k}"),
        })
        .find_map(|id| {
            let found = meta_of(&id);
            parse(&id, Some(found.as_deref().unwrap_or(&new))).filter(|w| w.seed == seed)
        })
        .expect("some id is free")
}

/// What a world nobody named is called.
fn seed_name(seed: u64) -> String {
    format!("Seed {seed}")
}

/// Tidy a name typed in: trimmed, short enough, one line.
pub fn clean_name(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect()
}

/// Worlds by when they were last played, the latest first, then by name and
/// folder.
fn sorted(mut list: Vec<WorldInfo>) -> Vec<WorldInfo> {
    list.sort_by(|a, b| {
        b.played
            .cmp(&a.played)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then(a.id.cmp(&b.id))
    });
    list
}

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use std::path::PathBuf;

    use super::*;

    /// Where the worlds are.
    pub fn root() -> PathBuf {
        kept("saves", "BRICKSTEAD_SAVES")
    }

    /// The folder `name`: where the variable `var` says; else in the working
    /// directory. The builds people download can be started from anywhere,
    /// so unless there's one there, they keep it with their other data.
    pub fn kept(name: &str, var: &str) -> PathBuf {
        if let Some(dir) = std::env::var_os(var) {
            return dir.into();
        }
        let here = PathBuf::from(name);
        if crate::RELEASE.is_none() || here.is_dir() {
            return here;
        }
        data().map_or(here, |d| d.join(name))
    }

    /// Where this system has programs keep things.
    fn data() -> Option<PathBuf> {
        let dir = |var| {
            let dir = PathBuf::from(std::env::var_os(var)?);
            dir.is_absolute().then_some(dir)
        };
        if cfg!(target_os = "windows") {
            Some(dir("APPDATA")?.join("Brickstead"))
        } else if cfg!(target_os = "macos") {
            Some(dir("HOME")?.join("Library/Application Support/Brickstead"))
        } else {
            let share = dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share")));
            Some(share?.join("brickstead"))
        }
    }

    /// The saves: worlds, in order.
    #[derive(Default)]
    pub struct Worlds {
        list: Vec<WorldInfo>,
    }

    impl Worlds {
        pub fn list(&self) -> &[WorldInfo] {
            &self.list
        }

        /// Whether a change is still being made (never, natively).
        pub fn busy(&self) -> bool {
            false
        }

        pub fn refresh(&mut self) {
            let Ok(dir) = std::fs::read_dir(root()) else {
                self.list.clear();
                return;
            };
            let list = dir
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| {
                    let id = e.file_name().to_string_lossy().into_owned();
                    let meta = std::fs::read_to_string(e.path().join(META)).ok();
                    let mut world = parse(&id, meta.as_deref())?;
                    // The clock's saved whenever a world is.
                    let clock = std::fs::metadata(e.path().join("clock.bin"));
                    let saved = clock.and_then(|m| m.modified()).ok();
                    let at = saved.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                    world.played = at.map(|d| d.as_secs());
                    Some(world)
                })
                .collect();
            self.list = sorted(list);
        }

        /// Make a new world: its folder and name. Returns it, to play.
        pub fn create(
            &mut self,
            name: &str,
            seed: u64,
            mode: Option<Mode>,
        ) -> std::io::Result<WorldInfo> {
            let id = new_id(name, is_there);
            let dir = root().join(&id);
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(META), meta(name, seed, mode))?;
            self.refresh();
            Ok(WorldInfo {
                id,
                name: name.to_string(),
                seed,
                played: None,
                mode,
            })
        }

        /// Copy world `from` as a new world called `name`.
        pub fn copy(&mut self, from: &WorldInfo, name: &str) -> std::io::Result<()> {
            let id = new_id(name, is_there);
            let dst = root().join(&id);
            copy_dir(&root().join(&from.id), &dst)?;
            std::fs::write(dst.join(META), meta(name, from.seed, from.mode))?;
            self.refresh();
            Ok(())
        }

        /// Call `world` `name`. Returns the folder it's in from here on.
        pub fn rename(&mut self, world: &WorldInfo, name: &str) -> std::io::Result<String> {
            let dir = root().join(&world.id);
            std::fs::write(dir.join(META), meta(name, world.seed, world.mode))?;
            let mut id = new_id(name, |id| id != world.id && is_there(id));
            if let Err(err) = std::fs::rename(&dir, root().join(&id)) {
                // (It has its new name all the same.)
                log::warn!("{} stays where it is: {err}", dir.display());
                id = world.id.clone();
            }
            self.refresh();
            Ok(id)
        }

        pub fn delete(&mut self, world: &WorldInfo) -> std::io::Result<()> {
            std::fs::remove_dir_all(root().join(&world.id))?;
            self.refresh();
            Ok(())
        }
    }

    /// Whether there's anything called `id` in the saves, a world or not.
    fn is_there(id: &str) -> bool {
        root().join(id).symlink_metadata().is_ok()
    }

    /// What's in `world.txt` of folder `id`.
    pub fn meta_of(id: &str) -> Option<String> {
        std::fs::read_to_string(root().join(id).join(META)).ok()
    }

    /// See to it that `world`, about to be played, has its `world.txt`, as
    /// one asked for by its seed may not.
    pub fn keep_meta(world: &WorldInfo) -> std::io::Result<()> {
        let dir = root().join(&world.id);
        std::fs::create_dir_all(&dir)?;
        let text = meta(&world.name, world.seed, world.mode);
        match std::fs::File::create_new(dir.join(META)) {
            Ok(mut file) => std::io::Write::write_all(&mut file, text.as_bytes()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Copy folder `src` and all in it to `dst`.
    pub(super) fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let to = dst.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                copy_dir(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }

    /// The server joined last (address, certificate hash), as kept before
    /// there was a list of them (`net/servers.rs`).
    pub fn last_server() -> Option<(String, String)> {
        let text = std::fs::read_to_string(root().join("last-server.txt")).ok()?;
        let mut lines = text.lines();
        let address = lines.next()?.trim().to_string();
        let hash = lines.next().unwrap_or("").trim().to_string();
        (!address.is_empty()).then_some((address, hash))
    }

    /// How bright HDR is to go, as last set in the menu.
    pub fn hdr() -> Option<f32> {
        let text = std::fs::read_to_string(root().join("hdr.txt")).ok()?;
        text.trim().parse().ok()
    }

    pub fn remember_hdr(peak: f32) {
        let saved = std::fs::create_dir_all(root())
            .and_then(|()| std::fs::write(root().join("hdr.txt"), format!("{peak}\n")));
        if let Err(err) = saved {
            log::warn!("can't remember the HDR setting: {err}");
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod store {
    use std::cell::RefCell;
    use std::rc::Rc;

    use js_sys::Array;
    use wasm_bindgen::prelude::*;

    use super::*;

    #[wasm_bindgen(inline_js = r#"
async function root() {
  if (!navigator.storage || !navigator.storage.getDirectory) return null;
  return navigator.storage.getDirectory();
}

async function text(dir, name) {
  try {
    return await (await (await dir.getFileHandle(name)).getFile()).text();
  } catch (e) {
    return null;
  }
}

export async function worlds_list(meta) {
  const r = await root();
  if (!r) return [];
  const out = [];
  for await (const [name, handle] of r.entries()) {
    if (handle.kind !== "directory") continue;
    out.push([name, await text(handle, meta)]);
  }
  return out;
}

export async function worlds_write(id, file, contents) {
  const r = await root();
  if (!r) return;
  const d = await r.getDirectoryHandle(id, { create: true });
  const w = await (await d.getFileHandle(file, { create: true })).createWritable();
  await w.write(contents);
  await w.close();
}

export async function worlds_copy(from, to) {
  const r = await root();
  if (!r) return;
  const src = await r.getDirectoryHandle(from);
  const dst = await r.getDirectoryHandle(to, { create: true });
  for await (const [name, handle] of src.entries()) {
    if (handle.kind !== "file" || name.endsWith(".crswap")) continue;
    const data = await (await handle.getFile()).arrayBuffer();
    const w = await (await dst.getFileHandle(name, { create: true })).createWritable();
    await w.write(data);
    await w.close();
  }
}

export async function worlds_delete(id) {
  const r = await root();
  if (!r) return;
  await r.removeEntry(id, { recursive: true });
}
"#)]
    extern "C" {
        #[wasm_bindgen(catch)]
        async fn worlds_list(meta: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        async fn worlds_write(id: &str, file: &str, contents: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        async fn worlds_copy(from: &str, to: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        async fn worlds_delete(id: &str) -> Result<JsValue, JsValue>;
    }

    #[derive(Default)]
    struct Shared {
        list: Vec<WorldInfo>,
        /// The folders there are, worlds or not.
        folders: Vec<String>,
        /// Changes under way.
        busy: usize,
    }

    /// The saves: worlds, in order, as last read.
    #[derive(Default)]
    pub struct Worlds {
        shared: Rc<RefCell<Shared>>,
    }

    impl Shared {
        /// A folder for a new world called `name`, which has it from here on.
        fn new_folder(&mut self, name: &str) -> String {
            let id = new_id(name, |id| self.folders.iter().any(|f| f == id));
            self.folders.push(id.clone());
            id
        }
    }

    /// The worlds and the folders there are.
    async fn read() -> (Vec<WorldInfo>, Vec<String>) {
        let Ok(v) = worlds_list(META).await else {
            return Default::default();
        };
        let (mut list, mut folders) = (Vec::new(), Vec::new());
        for e in Array::from(&v).iter() {
            let e = Array::from(&e);
            let Some(id) = e.get(0).as_string() else {
                continue;
            };
            list.extend(parse(&id, e.get(1).as_string().as_deref()));
            folders.push(id);
        }
        (sorted(list), folders)
    }

    /// Give a world asked for by its seed, in folder `id`, its `world.txt`.
    pub async fn keep_meta(id: &str, seed: u64, mode: Option<Mode>) {
        let text = meta(&seed_name(seed), seed, mode);
        if let Err(err) = worlds_write(id, META, &text).await {
            log::error!("naming the world: {err:?}");
        }
    }

    impl Worlds {
        /// Do `work`, then read the list again.
        fn then_refresh(&self, work: impl std::future::Future<Output = ()> + 'static) {
            let shared = self.shared.clone();
            shared.borrow_mut().busy += 1;
            wasm_bindgen_futures::spawn_local(async move {
                let unsaved = crate::web::save::Unsaved::new();
                work.await;
                drop(unsaved);
                let (list, folders) = read().await;
                let mut s = shared.borrow_mut();
                s.busy -= 1;
                s.list = list;
                // (Others may be about to be made.)
                if s.busy == 0 {
                    s.folders = folders;
                }
            });
        }

        pub fn list(&self) -> Vec<WorldInfo> {
            self.shared.borrow().list.clone()
        }

        pub fn busy(&self) -> bool {
            self.shared.borrow().busy > 0
        }

        pub fn refresh(&mut self) {
            self.then_refresh(async {});
        }

        pub fn create(
            &mut self,
            name: &str,
            seed: u64,
            mode: Option<Mode>,
        ) -> std::io::Result<WorldInfo> {
            let id = self.shared.borrow_mut().new_folder(name);
            let world = WorldInfo {
                id: id.clone(),
                name: name.to_string(),
                seed,
                played: None,
                mode,
            };
            let text = meta(name, seed, mode);
            // Listed at once, so it's there to play while it's written.
            {
                let mut s = self.shared.borrow_mut();
                s.list.push(world.clone());
            }
            self.then_refresh(async move {
                if let Err(err) = worlds_write(&id, META, &text).await {
                    log::error!("naming the world: {err:?}");
                }
            });
            Ok(world)
        }

        pub fn copy(&mut self, from: &WorldInfo, name: &str) -> std::io::Result<()> {
            let id = self.shared.borrow_mut().new_folder(name);
            let (src, text) = (from.id.clone(), meta(name, from.seed, from.mode));
            self.then_refresh(async move {
                if let Err(err) = worlds_copy(&src, &id).await {
                    log::error!("copying the world: {err:?}");
                }
                if let Err(err) = worlds_write(&id, META, &text).await {
                    log::error!("naming the world: {err:?}");
                }
            });
            Ok(())
        }

        /// Call `world` `name`. Returns the folder it's in from here on.
        pub fn rename(&mut self, world: &WorldInfo, name: &str) -> std::io::Result<String> {
            let (id, text) = (world.id.clone(), meta(name, world.seed, world.mode));
            self.then_refresh(async move {
                if let Err(err) = worlds_write(&id, META, &text).await {
                    log::error!("renaming the world: {err:?}");
                }
            });
            Ok(world.id.clone())
        }

        pub fn delete(&mut self, world: &WorldInfo) -> std::io::Result<()> {
            let id = world.id.clone();
            self.then_refresh(async move {
                if let Err(err) = worlds_delete(&id).await {
                    log::error!("deleting the world: {err:?}");
                }
            });
            Ok(())
        }
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    /// The server joined last (address, certificate hash), as kept before
    /// there was a list of them (`net/servers.rs`).
    pub fn last_server() -> Option<(String, String)> {
        let s = storage()?;
        let address = s.get_item("brickstead-server").ok()??;
        let hash = s
            .get_item("brickstead-server-hash")
            .ok()
            .flatten()
            .unwrap_or_default();
        (!address.is_empty()).then_some((address, hash))
    }

    /// How bright HDR is to go, as last set in the menu.
    pub fn hdr() -> Option<f32> {
        storage()?.get_item("brickstead-hdr").ok()??.parse().ok()
    }

    pub fn remember_hdr(peak: f32) {
        if let Some(s) = storage() {
            let _ = s.set_item("brickstead-hdr", &peak.to_string());
        }
    }
}

pub use store::*;

/// The URL to join for an address typed in: `host:port` becomes
/// `https://host:port`, and a bare host gets the usual port.
pub fn server_url(address: &str) -> String {
    let a = address.trim();
    let a = a.trim_end_matches('/');
    if a.contains("://") {
        return a.to_string();
    }
    let colons = a.matches(':').count();
    if a.starts_with('[') {
        // [IPv6] or [IPv6]:port.
        if a.contains("]:") {
            format!("https://{a}")
        } else {
            format!("https://{a}:{DEFAULT_PORT}")
        }
    } else if colons == 1 {
        format!("https://{a}")
    } else if colons > 1 {
        // A bare IPv6 address.
        format!("https://[{a}]:{DEFAULT_PORT}")
    } else {
        format!("https://{a}:{DEFAULT_PORT}")
    }
}

/// The port a server listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 4433;

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn copies_take_everything_in_the_folder() {
        let tmp = std::env::temp_dir().join(format!("sb-world-copy-{}", std::process::id()));
        let (src, dst) = (tmp.join("a"), tmp.join("b"));
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("r.0.0.0.sbr"), b"region").unwrap();
        std::fs::write(src.join("sub/x"), b"deep").unwrap();
        super::store::copy_dir(&src, &dst).unwrap();
        assert_eq!(std::fs::read(dst.join("r.0.0.0.sbr")).unwrap(), b"region");
        assert_eq!(std::fs::read(dst.join("sub/x")).unwrap(), b"deep");
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_world_renamed_moves_with_all_that_is_in_it() {
        let name = |what: &str| format!("{what} {}", std::process::id());
        let folder = |what: &str| format!("{what}-{}", std::process::id());
        let mut worlds = Worlds::default();
        let first = worlds.create(&name("Old barn"), 7, None).unwrap();
        let second = worlds.create(&name("Old barn"), 8, None).unwrap();
        assert_eq!(first.id, folder("old-barn"));
        assert_eq!(second.id, format!("{}-2", first.id));
        std::fs::write(root().join(&first.id).join("clock.bin"), b"x").unwrap();
        worlds.rename(&first, &name("New barn")).unwrap();
        let of = |worlds: &Worlds, id: &str| worlds.list().iter().find(|w| w.id == id).cloned();
        let moved = of(&worlds, &folder("new-barn")).unwrap();
        assert_eq!((moved.name, moved.seed), (name("New barn"), 7));
        assert!(root().join(&moved.id).join("clock.bin").exists());
        assert!(!root().join(&first.id).exists());
        // The first name's free again.
        worlds.rename(&second, &name("old BARN")).unwrap();
        assert!(of(&worlds, &first.id).is_some_and(|w| w.seed == 8));
        let third = worlds.list().iter().find(|w| w.seed == 8).unwrap().clone();
        worlds.rename(&third, &name("Old barn")).unwrap();
        assert!(of(&worlds, &third.id).is_some());
        for id in [moved.id, third.id] {
            let world = of(&worlds, &id).unwrap();
            worlds.delete(&world).unwrap();
        }
        // (Only if there's nothing else in it.)
        let _ = std::fs::remove_dir(root());
    }

    #[test]
    fn worlds_are_named_by_their_file() {
        let w = parse("world-home", Some(&meta("Home", 42, Some(Mode::Survival)))).unwrap();
        assert_eq!((w.name.as_str(), w.seed), ("Home", 42));
        assert_eq!(w.mode, Some(Mode::Survival));
        let nameless = parse("a", Some("seed=7\n")).unwrap();
        assert_eq!(nameless.mode, None);
        assert_eq!((nameless.name.as_str(), nameless.seed), ("Seed 7", 7));
        assert!(parse("junk", None).is_none());
    }

    #[test]
    fn the_last_played_comes_first() {
        let world = |name: &str, played| WorldInfo {
            played,
            ..parse(name, Some(&meta(name, 1, None))).unwrap()
        };
        let list = vec![
            world("a", None),
            world("c", Some(5)),
            world("b", Some(9)),
            world("B2", None),
        ];
        let names: Vec<String> = sorted(list).into_iter().map(|w| w.name).collect();
        assert_eq!(names, ["b", "c", "a", "B2"]);
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(0, 3600), "1 hour ago");
        assert_eq!(ago(0, 86_400 * 3), "3 days ago");
    }

    #[test]
    fn a_worlds_folder_is_named_after_it() {
        let there = ["home", "home-2", "world"];
        let id = |name| new_id(name, |id| there.contains(&id));
        assert_eq!(id("My Castle!"), "my-castle");
        assert_eq!(id("  a / b\\c: d.  "), "a-b-c-d");
        assert_eq!(id("Österreich 2"), "österreich-2");
        assert_eq!(id("Home"), "home-3");
        assert_eq!(id("???"), "world-2");
        // What's kept for others.
        assert_eq!(id("Plans"), "plans-2");
        assert_eq!(id("CON"), "con-2");
        assert_eq!(id("com1"), "com1-2");
        assert_eq!(id("Seed 54"), "seed-54-2");
        assert_eq!(id("Seed of doom"), "seed-of-doom");
        assert_eq!(clean_name("  a\tb  "), "ab");
    }

    #[test]
    fn a_seed_asked_for_never_opens_a_world_of_another() {
        let there = |id: &str| match id {
            "seed-54" => Some(meta("Mine", 7, None)),
            "seed-8" => Some(meta("Old", 8, None)),
            _ => None,
        };
        let w = of_seed(54, None, there);
        assert_eq!((w.id.as_str(), w.seed), ("seed-54-2", 54));
        assert_eq!(w.name, "Seed 54");
        let w = of_seed(8, Some(Mode::Survival), there);
        assert_eq!((w.id.as_str(), w.name.as_str()), ("seed-8", "Old"));
        assert_eq!(w.mode, None);
        assert_eq!(of_seed(9, None, there).id, "seed-9");
    }

    #[test]
    fn addresses_become_urls() {
        assert_eq!(server_url("example.org:1234"), "https://example.org:1234");
        assert_eq!(
            server_url("example.org"),
            format!("https://example.org:{DEFAULT_PORT}")
        );
        assert_eq!(server_url("https://x:1/"), "https://x:1");
        assert_eq!(server_url("10.0.0.2:4433"), "https://10.0.0.2:4433");
        assert_eq!(server_url("::1"), format!("https://[::1]:{DEFAULT_PORT}"));
        assert_eq!(server_url("[::1]:9"), "https://[::1]:9");
    }
}
