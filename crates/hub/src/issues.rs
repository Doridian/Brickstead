//! Reports as issues on a Forgejo (or Gitea), if whoever runs this gave a
//! repository and a token: each is kept in its folder first (`reports.rs`),
//! and filed by a thread of its own after, however often that takes.
//!
//! How far that is stands in the folder's `issue`: [`WAITING`] for its turn,
//! [`FILING`] while it's under way, the issue's number and address while the
//! picture's to go with it, and the address at the end. A folder without one,
//! kept while there was no repository, is left alone.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use brickstead_common::{auth, hub};
use brickstead_server::http;
use serde::Deserialize;

/// The file in a report's folder.
pub const MARK: &str = "issue";
pub const WAITING: &str = "waiting\n";
/// Asked for, with no answer yet. If that's still there later, the hub was
/// stopped just then: it may have been filed, so it isn't again.
const FILING: &str = "filing\n";

/// How long until those that couldn't be filed are tried again.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// How long the picture may take.
const PATIENCE: Duration = Duration::from_secs(180);
/// Most characters of the player's words in the title.
const TITLE: usize = 80;

/// Where issues go.
pub struct Forge {
    /// The repository's part of its API.
    api: String,
    token: String,
}

/// Why something didn't work.
enum Trouble {
    /// The forge is away, or wants none of ours: later, then.
    Away(String),
    /// It won't have this one.
    Refused(String),
}

/// Part of what the forge says of an issue.
#[derive(Deserialize)]
struct Issue {
    number: u64,
    html_url: String,
}

#[derive(Deserialize)]
struct Repository {
    private: bool,
}

impl Forge {
    /// The one with the repository at `url` (`https://HOST/OWNER/NAME`).
    pub fn new(url: &str, token: &str) -> Result<Self, String> {
        let how = || "the issues' repository is https://HOST/OWNER/NAME".to_string();
        let mut parts = url.trim().trim_end_matches('/').rsplitn(3, '/');
        let (Some(name), Some(owner), Some(host)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(how());
        };
        let plain = |s: &str| {
            let fine = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
            !s.is_empty() && !s.starts_with('.') && s.chars().all(fine)
        };
        // (Only https, as with a hub: the token goes there.)
        let host = hub::clean_url(host).map_err(|_| how())?;
        if !plain(owner) || !plain(name) {
            return Err(how());
        }
        let token = token.trim();
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
            return Err("that's no token for the issues' repository".into());
        }
        Ok(Self {
            api: format!("{host}/api/v1/repos/{owner}/{name}"),
            token: token.into(),
        })
    }

    /// File the reports in `root` that wait for it: those there are, and
    /// others whenever what's returned is told.
    pub fn start(self, root: PathBuf) -> std::io::Result<Sender<()>> {
        let (tell, told) = channel();
        std::thread::Builder::new()
            .name("issues".into())
            .spawn(move || {
                self.warn_if_public();
                loop {
                    self.file_all(&root);
                    if let Err(RecvTimeoutError::Disconnected) = told.recv_timeout(AGAIN) {
                        return;
                    }
                }
            })?;
        Ok(tell)
    }

    /// Say so if anyone can read what's filed: it's what players see, where
    /// they are and what they're called.
    fn warn_if_public(&self) {
        // (Asked as anyone, so without the token.)
        let asked = http::agent().get(&self.api).call();
        if let Ok(Repository { private: false }) = answer(asked) {
            log::warn!("reports are filed as issues that anyone can read, pictures and all");
        }
    }

    fn file_all(&self, root: &Path) {
        // (There's no folder until there's a report.)
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            if let Err(Trouble::Away(why)) = self.file(&dir) {
                log::warn!("filing reports as issues: {why}. Trying again later");
                return;
            }
        }
    }

    /// Do for the report in `dir` what's still to do.
    fn file(&self, dir: &Path) -> Result<(), Trouble> {
        let mark = std::fs::read_to_string(dir.join(MARK)).unwrap_or_default();
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        let note = |what: &str| std::fs::write(dir.join(MARK), what).map_err(away);
        let (number, url) = if mark == WAITING {
            let text = std::fs::read_to_string(dir.join("report.md")).map_err(away)?;
            // Before it's asked for: if that can't be written down, it would
            // be filed again and again.
            note(FILING)?;
            match self.open(&title(&name, &text), &body(&name, &text)) {
                Ok(issue) => (issue.number, issue.html_url),
                Err(Trouble::Away(why)) => {
                    note(WAITING)?;
                    return Err(Trouble::Away(why));
                }
                Err(Trouble::Refused(why)) => {
                    log::error!("the report {name} can't be an issue: {why}");
                    return note(&format!("not filed: {why}\n"));
                }
            }
        } else if let Some((number, url)) = mark.trim().split_once(' ')
            && let Ok(number) = number.parse()
        {
            (number, url.to_string())
        } else {
            return Ok(());
        };
        note(&format!("{number} {url}\n"))?;
        let picture = dir.join("shot.png");
        let attached = match std::fs::read(&picture) {
            Ok(png) => self.attach(number, &png),
            // (Some leave it out.)
            Err(_) if !picture.exists() => Ok(()),
            Err(err) => Err(away(err)),
        };
        match attached {
            Ok(()) => log::info!("the report {name} is {url}"),
            Err(Trouble::Refused(why)) => log::error!("{url} is without its picture: {why}"),
            Err(away) => return Err(away),
        }
        note(&format!("{url}\n"))
    }

    fn open(&self, title: &str, body: &str) -> Result<Issue, Trouble> {
        let json = serde_json::json!({ "title": title, "body": body }).to_string();
        answer(
            http::agent()
                .post(format!("{}/issues", self.api))
                .header("authorization", format!("token {}", self.token))
                .header("content-type", "application/json")
                .send(json),
        )
    }

    fn attach(&self, issue: u64, png: &[u8]) -> Result<(), Trouble> {
        let edge = auth::hex(&auth::random::<16>());
        let head = format!(
            "--{edge}\r\nContent-Disposition: form-data; name=\"attachment\"; \
             filename=\"shot.png\"\r\nContent-Type: image/png\r\n\r\n"
        );
        let tail = format!("\r\n--{edge}--\r\n");
        let form = [head.as_bytes(), png, tail.as_bytes()].concat();
        answer::<serde::de::IgnoredAny>(
            http::agent()
                .post(format!("{}/issues/{issue}/assets", self.api))
                .config()
                .timeout_global(Some(PATIENCE))
                .build()
                .header("authorization", format!("token {}", self.token))
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={edge}"),
                )
                .send(&form[..]),
        )
        .map(|_| ())
    }
}

fn away(why: impl ToString) -> Trouble {
    Trouble::Away(why.to_string())
}

/// What the forge said, if it did what was asked.
fn answer<T: for<'a> Deserialize<'a>>(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T, Trouble> {
    #[derive(Deserialize)]
    struct Said {
        message: String,
    }
    let mut response = result.map_err(away)?;
    let status = response.status();
    let text = response.body_mut().read_to_string().map_err(away)?;
    if status.is_success() {
        return serde_json::from_str(&text).map_err(|e| Trouble::Refused(e.to_string()));
    }
    let said = serde_json::from_str::<Said>(&text).map_or(String::new(), |s| s.message);
    let said: String = said.chars().filter(|c| !c.is_control()).take(200).collect();
    let why = format!("{status} {said}");
    // Those are about this one; the rest about the token, the repository or
    // the forge.
    Err(match status.as_u16() {
        400 | 413 | 422 => Trouble::Refused(why),
        _ => Trouble::Away(why),
    })
}

/// Who sent the report in the folder `name`, and the first of their words.
/// (Without what makes links to people or to other issues.)
fn title(name: &str, text: &str) -> String {
    let who = crate::reports::sender(name).unwrap_or("someone");
    // The first line says who sent it, and the game's own first is a heading.
    let mut lines = text.lines().skip(1).map(str::trim);
    let words = lines
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or_default();
    let words: String = words.chars().filter(|c| !"@#!`".contains(*c)).collect();
    let mut short: String = words.chars().take(TITLE).collect();
    if short.len() < words.len() {
        short.push('…');
    }
    format!("{who}: {short}")
}

/// All of it as it is, in a fence that nothing in it closes: a player's words
/// aren't to call on people, or have readers' browsers fetch things.
fn body(name: &str, text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!(
        "Sent from the game, kept as `{name}`.\n\n{fence}text\n{}\n{fence}\n",
        text.trim_end()
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use axum::body::Bytes;
    use axum::extract::{DefaultBodyLimit, State};
    use axum::http::{HeaderMap, StatusCode, Uri};
    use brickstead_common::hub::Report;

    use super::*;
    use crate::db::User;
    use crate::reports::keep;

    /// A forge that takes what it's sent: paths, tokens and bodies.
    #[derive(Default)]
    struct Fake {
        /// What it says instead of doing it.
        ill: Option<StatusCode>,
        got: Vec<(String, String, Vec<u8>)>,
    }

    type Shared = Arc<Mutex<Fake>>;

    async fn take(
        State(fake): State<Shared>,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> (StatusCode, String) {
        let mut fake = fake.lock().unwrap();
        if let Some(ill) = fake.ill {
            return (ill, r#"{"message": "not now"}"#.into());
        }
        let token = headers
            .get("authorization")
            .map_or("", |t| t.to_str().unwrap());
        (fake.got).push((uri.path().into(), token.into(), body.to_vec()));
        let issue = r#"{"number": 7, "html_url": "https://forge.example/a/b/issues/7"}"#;
        (StatusCode::CREATED, issue.into())
    }

    struct Place {
        /// The forge runs as long as this does.
        _rt: tokio::runtime::Runtime,
        fake: Shared,
        url: String,
        root: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let bound = tokio::net::TcpListener::bind("127.0.0.1:0");
            let listener = rt.block_on(bound).unwrap();
            let url = format!("http://{}/Fox/Bricks", listener.local_addr().unwrap());
            let fake = Shared::default();
            let app = axum::Router::new()
                .fallback(take)
                .layer(DefaultBodyLimit::disable())
                .with_state(fake.clone());
            rt.spawn(async move { axum::serve(listener, app).await });
            let name = format!("brickstead-issues-{}", auth::hex(&auth::random::<8>()));
            let root = std::env::temp_dir().join(name);
            Self {
                _rt: rt,
                fake,
                url,
                root,
            }
        }

        fn forge(&self) -> Forge {
            Forge::new(&self.url, "s3cret\n").unwrap()
        }

        /// A report by Ann, waiting to be filed or not.
        fn report(&self, waiting: bool) -> PathBuf {
            self.report_with(PNG, waiting)
        }

        fn report_with(&self, png: &[u8], waiting: bool) -> PathBuf {
            let ann = User {
                id: [1; 16],
                name: "Ann".into(),
                renamed: 0,
                email: None,
                activated: true,
            };
            let text = "# Report, today\n\na wall fell on @bob, see #3\n\n```\nX=1\n```\n";
            let report = Report::new(text.into(), png);
            keep(&self.root, &ann, &report, 1000, waiting).ok().unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nand so on";

    fn mark(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(MARK)).unwrap_or_default()
    }

    #[test]
    fn a_report_becomes_an_issue_with_its_picture_once() {
        let place = Place::new();
        let old = place.report(false);
        let dir = place.report(true);
        let forge = place.forge();
        for _ in 0..3 {
            forge.file_all(&place.root);
        }
        let got = std::mem::take(&mut place.fake.lock().unwrap().got);
        assert_eq!(got.len(), 2, "one issue and one picture");
        assert!(got.iter().all(|(_, token, _)| token == "token s3cret"));
        assert_eq!(got[0].0, "/api/v1/repos/Fox/Bricks/issues");
        let issue: serde_json::Value = serde_json::from_slice(&got[0].2).unwrap();
        assert_eq!(issue["title"], "Ann: a wall fell on bob, see 3");
        let body = issue["body"].as_str().unwrap();
        assert!(body.contains("\n\n````text\nSent by Ann ("), "{body}");
        assert!(body.ends_with("\n```\n````\n"), "{body}");
        assert_eq!(got[1].0, "/api/v1/repos/Fox/Bricks/issues/7/assets");
        assert!(got[1].2.windows(PNG.len()).any(|w| w == PNG));
        assert_eq!(mark(&dir), "https://forge.example/a/b/issues/7\n");
        assert_eq!(mark(&old), "", "kept before there was a repository");
    }

    #[test]
    fn a_report_without_a_picture_becomes_an_issue_without_one() {
        let place = Place::new();
        let dir = place.report_with(b"", true);
        assert!(!dir.join("shot.png").exists());
        for _ in 0..2 {
            place.forge().file_all(&place.root);
        }
        assert_eq!(place.fake.lock().unwrap().got.len(), 1);
        assert_eq!(mark(&dir), "https://forge.example/a/b/issues/7\n");
    }

    #[test]
    fn reports_wait_while_the_forge_is_away() {
        let place = Place::new();
        let dir = place.report(true);
        let ill = |s| place.fake.lock().unwrap().ill = s;
        for status in [StatusCode::BAD_GATEWAY, StatusCode::UNAUTHORIZED] {
            ill(Some(status));
            place.forge().file_all(&place.root);
            assert_eq!(mark(&dir), WAITING);
        }
        ill(None);
        // At once when it's told, and by itself.
        let tell = place.forge().start(place.root.clone()).unwrap();
        tell.send(()).unwrap();
        let start = Instant::now();
        while !mark(&dir).starts_with("https://") {
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn one_the_forge_wont_have_doesnt_hold_up_the_rest() {
        let place = Place::new();
        let dir = place.report(true);
        place.fake.lock().unwrap().ill = Some(StatusCode::UNPROCESSABLE_ENTITY);
        place.forge().file_all(&place.root);
        assert!(mark(&dir).starts_with("not filed: 422"), "{}", mark(&dir));
        place.fake.lock().unwrap().ill = None;
        let next = place.report(true);
        place.forge().file_all(&place.root);
        assert!(mark(&next).starts_with("https://"));
        assert!(mark(&dir).starts_with("not filed"));
    }

    #[test]
    fn only_a_repository_over_https_and_a_token_will_do() {
        let at = |url| Forge::new(url, "t").map(|f| f.api);
        let api = "https://git.example/api/v1/repos/Fox/Bricks";
        assert_eq!(at("https://git.example/Fox/Bricks/").unwrap(), api);
        for bad in [
            "https://git.example",
            "https://git.example/Fox",
            "http://git.example/Fox/Bricks",
            "https://git.example/Fox/..",
            "git.example/Fox/Bricks",
        ] {
            assert!(at(bad).is_err(), "{bad}");
        }
        assert!(Forge::new("https://git.example/Fox/Bricks", " \n").is_err());
    }
}
