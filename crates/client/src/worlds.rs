//! Singleplayer worlds (§7.1): each a folder of its own in the saves
//! (natively `saves/` or `$SUPERBRICK_SAVES`; in the browser the
//! origin-private file system), holding the world's files and a small
//! `world.txt` with its name and seed. Renaming a world only
//! rewrites its `world.txt`; the folder keeps its name.
//!
//! In the browser the file system is only reached asynchronously, so the
//! list is kept here and refreshed after every change; natively changes
//! are made at once.

use superbrick_common::rules::Mode;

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
pub const META: &str = "world.txt";

/// Longest name a world can have, in characters.
pub const MAX_NAME: usize = 32;

/// `world.txt`'s contents for a world.
pub fn meta(name: &str, seed: u64, mode: Option<Mode>) -> String {
    let mode = mode.map_or(String::new(), |m| format!("mode={}\n", m.name()));
    format!("name={name}\nseed={seed}\n{mode}")
}

/// The world in folder `id`, from its `world.txt` (`meta`).
pub fn parse(id: &str, meta: Option<&str>) -> Option<WorldInfo> {
    let (mut name, mut seed, mut mode) = (None, None, None);
    for line in meta?.lines() {
        if let Some(n) = line.strip_prefix("name=") {
            name = Some(n.trim().to_string());
        } else if let Some(s) = line.strip_prefix("seed=") {
            seed = s.trim().parse().ok().or(seed);
        } else if let Some(m) = line.strip_prefix("mode=") {
            mode = Mode::of_world(m.trim());
        }
    }
    let seed = seed?;
    Some(WorldInfo {
        id: id.to_string(),
        name: name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("Seed {seed}")),
        seed,
        played: None,
        mode,
    })
}

/// A folder name for a new world called `name`, not among `taken`.
pub fn new_id(name: &str, taken: &[WorldInfo]) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    let base = if slug.is_empty() || slug.starts_with("seed-") {
        "world".to_string()
    } else {
        format!("world-{slug}")
    };
    (1..)
        .map(|k| {
            if k == 1 {
                base.clone()
            } else {
                format!("{base}-{k}")
            }
        })
        .find(|id| taken.iter().all(|w| &w.id != id))
        .expect("some id is free")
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
        kept("saves", "SUPERBRICK_SAVES")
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
            Some(dir("APPDATA")?.join("SuperBrick"))
        } else if cfg!(target_os = "macos") {
            Some(dir("HOME")?.join("Library/Application Support/SuperBrick"))
        } else {
            let share = dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share")));
            Some(share?.join("superbrick"))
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
            let id = new_id(name, &self.list);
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
            let id = new_id(name, &self.list);
            let dst = root().join(&id);
            copy_dir(&root().join(&from.id), &dst)?;
            std::fs::write(dst.join(META), meta(name, from.seed, from.mode))?;
            self.refresh();
            Ok(())
        }

        pub fn rename(&mut self, world: &WorldInfo, name: &str) -> std::io::Result<()> {
            std::fs::write(
                root().join(&world.id).join(META),
                meta(name, world.seed, world.mode),
            )?;
            self.refresh();
            Ok(())
        }

        pub fn delete(&mut self, world: &WorldInfo) -> std::io::Result<()> {
            std::fs::remove_dir_all(root().join(&world.id))?;
            self.refresh();
            Ok(())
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
        /// Changes under way.
        busy: usize,
    }

    /// The saves: worlds, in order, as last read.
    #[derive(Default)]
    pub struct Worlds {
        shared: Rc<RefCell<Shared>>,
    }

    async fn read() -> Vec<WorldInfo> {
        let Ok(v) = worlds_list(META).await else {
            return Vec::new();
        };
        let list = Array::from(&v)
            .iter()
            .filter_map(|e| {
                let e = Array::from(&e);
                let id = e.get(0).as_string()?;
                parse(&id, e.get(1).as_string().as_deref())
            })
            .collect();
        sorted(list)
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
                let list = read().await;
                let mut s = shared.borrow_mut();
                s.list = list;
                s.busy -= 1;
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
            let id = new_id(name, &self.shared.borrow().list);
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
            let id = new_id(name, &self.shared.borrow().list);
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

        pub fn rename(&mut self, world: &WorldInfo, name: &str) -> std::io::Result<()> {
            let (id, text) = (world.id.clone(), meta(name, world.seed, world.mode));
            self.then_refresh(async move {
                if let Err(err) = worlds_write(&id, META, &text).await {
                    log::error!("renaming the world: {err:?}");
                }
            });
            Ok(())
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
        let address = s.get_item("superbrick-server").ok()??;
        let hash = s
            .get_item("superbrick-server-hash")
            .ok()
            .flatten()
            .unwrap_or_default();
        (!address.is_empty()).then_some((address, hash))
    }

    /// How bright HDR is to go, as last set in the menu.
    pub fn hdr() -> Option<f32> {
        storage()?.get_item("superbrick-hdr").ok()??.parse().ok()
    }

    pub fn remember_hdr(peak: f32) {
        if let Some(s) = storage() {
            let _ = s.set_item("superbrick-hdr", &peak.to_string());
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
        let tmp = std::env::temp_dir().join(format!("sb-copy-{}", std::process::id()));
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
    fn new_worlds_get_folders_of_their_own() {
        let taken = vec![parse("world-home", Some(&meta("Home", 1, None))).unwrap()];
        assert_eq!(new_id("Home", &taken), "world-home-2");
        assert_eq!(new_id("My Castle!", &taken), "world-my-castle");
        assert_eq!(new_id("???", &taken), "world");
        assert_eq!(clean_name("  a\tb  "), "ab");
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
