//! Where plans are kept: a file each, called after the plan, natively in
//! `plans/` beside the saves (or `$SUPERBRICK_PLANS`), and in the browser in
//! the origin-private file system, where the worlds are too.

use superbrick_common::plan::file::EXTENSION;

/// More of them than this aren't read.
const MOST: usize = 500;

/// A file as it was read, or why it couldn't be.
pub type Read = (String, Result<Vec<u8>, String>);

/// The start of the file name of a plan called `name`, short of a number
/// where that's taken.
pub fn slug(name: &str) -> String {
    let of = |c: char| match c {
        c if c.is_alphanumeric() => c.to_lowercase().next().unwrap_or(c),
        _ => '-',
    };
    let slug: String = name.chars().map(of).collect();
    let parts: Vec<&str> = slug.split('-').filter(|p| !p.is_empty()).collect();
    match parts.join("-") {
        s if s.is_empty() => "plan".into(),
        // (Names Windows has for other things.)
        s if ["con", "prn", "aux", "nul"].contains(&s.as_str()) => format!("{s}-plan"),
        s if s.len() == 4 && (s.starts_with("com") || s.starts_with("lpt")) => format!("{s}-plan"),
        s => s,
    }
}

/// The names to try for it, one after another.
fn names(slug: &str) -> impl Iterator<Item = String> + '_ {
    (1..1000).map(move |k| match k {
        1 => format!("{slug}.{EXTENSION}"),
        k => format!("{slug}-{k}.{EXTENSION}"),
    })
}

fn is_ours(name: &str) -> bool {
    name.strip_suffix(EXTENSION)
        .is_some_and(|n| n.ends_with('.') && n.len() > 1)
}

#[cfg(not(target_arch = "wasm32"))]
mod place {
    use std::io::{Error, ErrorKind};
    use std::path::{Path, PathBuf};

    use superbrick_common::plan::file::MAX_FILE;

    use super::*;
    use crate::plans::later::Later;

    pub fn root() -> PathBuf {
        crate::worlds::kept("plans", "SUPERBRICK_PLANS")
    }

    /// All there are, by file name, worked through by `f` as they're read.
    pub fn read_all<T: Send + 'static>(
        f: impl FnOnce(Vec<Read>) -> T + Send + 'static,
    ) -> Later<T> {
        let dir = root();
        Later::of("plans", move || f(read(&dir)))
    }

    pub(super) fn read(dir: &Path) -> Vec<Read> {
        let Ok(files) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = (files.flatten())
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .filter(|n| is_ours(n))
            .collect();
        names.sort();
        names.truncate(MOST);
        let read = |name: String| {
            let path = dir.join(&name);
            let bytes = (std::fs::metadata(&path)).and_then(|m| match m.len() {
                n if n > MAX_FILE as u64 => Err(Error::new(ErrorKind::InvalidData, "too big")),
                _ => std::fs::read(&path),
            });
            (name, bytes.map_err(|e| e.to_string()))
        };
        names.into_iter().map(read).collect()
    }

    /// What's in the file at `path`, wherever that is.
    pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if !size.is_file() || size.len() > MAX_FILE as u64 {
            return Err("that's no plan's file".into());
        }
        std::fs::read(path).map_err(|e| e.to_string())
    }

    /// Keep `bytes` in a file called after `slug`, instead of the file
    /// `before` if there is one. The file's name.
    pub fn keep(
        slug: String,
        bytes: Vec<u8>,
        before: Option<String>,
    ) -> Later<Result<String, String>> {
        let dir = root();
        Later::of("keep plan", move || {
            write(&dir, &slug, &bytes, before.as_deref()).map_err(|e| e.to_string())
        })
    }

    pub(super) fn write(
        dir: &Path,
        slug: &str,
        bytes: &[u8],
        before: Option<&str>,
    ) -> std::io::Result<String> {
        std::fs::create_dir_all(dir)?;
        let name = names(slug)
            .find(|n| before == Some(n.as_str()) || !dir.join(n).exists())
            .ok_or(Error::new(
                ErrorKind::AlreadyExists,
                "too many of that name",
            ))?;
        // (Whole or not at all, whatever happens meanwhile.)
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, dir.join(&name))?;
        if let Some(before) = before.filter(|b| *b != name) {
            std::fs::remove_file(dir.join(before))?;
        }
        Ok(name)
    }

    pub fn delete(name: &str) -> Later<Result<(), String>> {
        let path = root().join(name);
        Later::of("delete plan", move || {
            std::fs::remove_file(path).map_err(|e| e.to_string())
        })
    }
}

#[cfg(target_arch = "wasm32")]
mod place {
    use js_sys::{Array, Uint8Array};
    use superbrick_common::plan::file::MAX_FILE;
    use superbrick_common::threads;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::spawn_local;

    use super::*;
    use crate::plans::later::Later;

    /// (No world's folder is called this: `worlds::new_id`.)
    const DIR: &str = "plans";

    #[wasm_bindgen(inline_js = r#"
async function dir(name) {
  if (!navigator.storage || !navigator.storage.getDirectory) return null;
  const root = await navigator.storage.getDirectory();
  return root.getDirectoryHandle(name, { create: true });
}

export async function plans_read(name, ending, most, biggest) {
  const d = await dir(name);
  const out = [];
  if (!d) return out;
  for await (const [file, handle] of d.entries()) {
    if (handle.kind !== "file" || !file.endsWith(ending)) continue;
    if (out.length >= most) break;
    const f = await handle.getFile();
    out.push([file, f.size > biggest ? null : new Uint8Array(await f.arrayBuffer())]);
  }
  return out;
}

export async function plans_write(name, files, bytes, before) {
  const d = await dir(name);
  if (!d) throw new Error("this browser keeps nothing here");
  const taken = new Set();
  for await (const file of d.keys()) taken.add(file);
  const free = files.find((f) => f === before || !taken.has(f));
  if (!free) throw new Error("too many of that name");
  // A writable stream replaces the file only when closed.
  const w = await (await d.getFileHandle(free, { create: true })).createWritable();
  await w.write(bytes);
  await w.close();
  if (before && before !== free) await d.removeEntry(before);
  return free;
}

export async function plans_delete(name, file) {
  const d = await dir(name);
  if (d) await d.removeEntry(file);
}
"#)]
    extern "C" {
        #[wasm_bindgen(catch)]
        async fn plans_read(
            dir: &str,
            ending: &str,
            most: u32,
            biggest: u32,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        async fn plans_write(
            dir: &str,
            files: Array,
            bytes: Uint8Array,
            before: Option<String>,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        async fn plans_delete(dir: &str, file: &str) -> Result<JsValue, JsValue>;
    }

    fn why(err: JsValue) -> String {
        let message = js_sys::Reflect::get(&err, &"message".into()).ok();
        let said = message.and_then(|m| m.as_string());
        said.unwrap_or_else(|| "the browser wouldn't".into())
    }

    pub fn read_all<T: Send + 'static>(
        f: impl FnOnce(Vec<Read>) -> T + Send + 'static,
    ) -> Later<T> {
        let (later, give) = Later::new();
        spawn_local(async move {
            let ending = format!(".{EXTENSION}");
            let files = match plans_read(DIR, &ending, MOST as u32, MAX_FILE as u32).await {
                Ok(v) => Array::from(&v),
                Err(err) => {
                    log::error!("reading the plans: {err:?}");
                    Array::new()
                }
            };
            let read = |e: JsValue| {
                let e = Array::from(&e);
                let bytes = match e.get(1) {
                    b if b.is_null() => Err("too big".into()),
                    b => Ok(Uint8Array::new(&b).to_vec()),
                };
                Some((e.get(0).as_string().filter(|n| is_ours(n))?, bytes))
            };
            let mut files: Vec<Read> = files.iter().filter_map(read).collect();
            files.sort_by(|a, b| a.0.cmp(&b.0));
            threads::spawn("plans".into(), move || give.give(f(files)));
        });
        later
    }

    pub fn keep(
        slug: String,
        bytes: Vec<u8>,
        before: Option<String>,
    ) -> Later<Result<String, String>> {
        let (later, give) = Later::new();
        spawn_local(async move {
            let files = names(&slug).map(|n| JsValue::from(&n)).collect();
            let kept = plans_write(DIR, files, Uint8Array::from(&bytes[..]), before).await;
            give.give(kept.map(|n| n.as_string().unwrap_or_default()).map_err(why));
        });
        later
    }

    pub fn delete(name: &str) -> Later<Result<(), String>> {
        let (later, give) = Later::new();
        let name = name.to_string();
        spawn_local(async move {
            let done = plans_delete(DIR, &name).await;
            give.give(done.map(drop).map_err(why));
        });
        later
    }
}

pub use place::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_called_after_their_plans() {
        assert_eq!(slug("My Castle, 2nd try!"), "my-castle-2nd-try");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("???"), "plan");
        assert_eq!(
            (slug("CON"), slug("com1")),
            ("con-plan".into(), "com1-plan".into())
        );
        assert_eq!(slug("Häuschen"), "häuschen");
        assert!(is_ours("a.sbplan") && !is_ours("a.sbplan.part") && !is_ours(".sbplan"));
    }

    #[test]
    fn no_plan_is_written_over_another() {
        let dir = std::env::temp_dir().join(format!("sb-plans-{}", std::process::id()));
        let all = || -> Vec<(String, Vec<u8>)> {
            let read = read(&dir).into_iter();
            read.map(|(n, b)| (n, b.unwrap())).collect()
        };
        assert_eq!(write(&dir, "hut", b"one", None).unwrap(), "hut.sbplan");
        assert_eq!(write(&dir, "hut", b"two", None).unwrap(), "hut-2.sbplan");
        // Called something else, or the same again.
        let to = write(&dir, "barn", b"one", Some("hut.sbplan")).unwrap();
        assert_eq!(to, "barn.sbplan");
        write(&dir, "barn", b"one!", Some("barn.sbplan")).unwrap();
        let want = [("barn.sbplan", &b"one!"[..]), ("hut-2.sbplan", b"two")];
        assert_eq!(all(), want.map(|(n, b)| (n.into(), b.to_vec())));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
