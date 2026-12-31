//! The whole of it over HTTP, with a passkey made in software.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use brickstead_common::auth::{self, Accept, Certificate, Identity, ServerStatus};
use brickstead_common::hub::{
    self, Account, Heartbeat, HeartbeatReply, Info, Link, LinkStart, Listed, Listing, REPORT_SHOT,
    REPORT_TEXT, Report, Signed, User, paths,
};
use brickstead_server::config::Config;
use brickstead_server::{http, listing, net};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use webauthn_authenticator_rs::WebauthnAuthenticator;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;
use webauthn_rs::prelude::Url;

use crate::app::{App, Settings, router};
use crate::db::{Db, MAX_DEVICES};
use crate::files::Files;
use crate::mail::{Letter, Mailer};

mod emails;

struct Site {
    url: String,
    identity: Identity,
    rt: tokio::runtime::Runtime,
    reports: std::path::PathBuf,
    app: Arc<App>,
    letters: Arc<Mutex<Vec<Letter>>>,
}

impl Site {
    /// Have `name` signed in on as many devices as go.
    fn fill_devices(&self, name: &str) {
        let mut db = self.app.db();
        let user = db.user_named(name).unwrap().unwrap();
        for n in 0..MAX_DEVICES as u8 {
            db.add_device(&user.id, &[n; 32], "old", 1).unwrap();
        }
    }

    /// The token of the link in the last mail to `email`.
    fn token(&self, email: &str) -> String {
        let letters = self.letters.lock().unwrap();
        let mut to_them = letters.iter().rev().filter(|l| l.to == email);
        let text = &to_them.next().expect("a mail").text;
        let (_, rest) = text.split_once("/account#mail=").expect("a link in it");
        rest.split_whitespace().next().unwrap().to_string()
    }

    /// A door of its own to the same site.
    fn another(&self) -> (tokio::net::TcpListener, Arc<App>) {
        let bound = tokio::net::TcpListener::bind("127.0.0.1:0");
        (self.rt.block_on(bound).unwrap(), self.app.clone())
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.reports);
    }
}

fn site() -> Site {
    site_with(true, None, Db::in_memory())
}

fn site_with(registration: bool, game: Option<Files>, db: Db) -> Site {
    site_that(db, |s| (s.registration, s.game) = (registration, game))
}

/// One set up as `change` says.
fn site_that(db: Db, change: impl FnOnce(&mut Settings)) -> Site {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let url = format!("http://localhost:{}", listener.local_addr().unwrap().port());
    let identity = Identity::generate();
    let reports = std::env::temp_dir().join(format!(
        "brickstead-reports-{}",
        auth::hex(&identity.public()[..8])
    ));
    let letters = Arc::new(Mutex::new(Vec::new()));
    let mut settings = Settings {
        origin: url.clone(),
        behind_proxy: false,
        private_servers: true,
        own_servers: Vec::new(),
        official: Vec::new(),
        registration: true,
        mail: Some(Mailer::kept(letters.clone())),
        reports: reports.clone(),
        issues: None,
        patience: Duration::from_secs(30),
        game: None,
    };
    change(&mut settings);
    let app = App::new(settings, identity.clone(), db).unwrap();
    let service = router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    rt.spawn(async move { axum::serve(listener, service).await });
    Site {
        url,
        identity,
        rt,
        reports,
        app,
        letters,
    }
}

/// Someone at the website.
struct Visitor<'a> {
    site: &'a Site,
    cookie: String,
    passkeys: SoftPasskey,
}

impl<'a> Visitor<'a> {
    fn new(site: &'a Site) -> Self {
        Self {
            site,
            cookie: String::new(),
            passkeys: SoftPasskey::new(true),
        }
    }

    fn call_from<T: DeserializeOwned>(
        &mut self,
        origin: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("{}{path}", self.site.url);
        let mut response = match body {
            Some(body) => agent
                .post(url)
                .header("origin", origin)
                .header("cookie", &self.cookie)
                .header("content-type", "application/json")
                .send(body.to_string()),
            None => agent.get(url).header("cookie", &self.cookie).call(),
        }
        .unwrap();
        if let Some(c) = response.headers().get("set-cookie") {
            let c = c.to_str().unwrap();
            assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict"));
            self.cookie = c.split(';').next().unwrap().to_string();
        }
        let ok = response.status().is_success();
        let text = response.body_mut().read_to_string().unwrap();
        if ok {
            Ok(serde_json::from_str(&text).unwrap())
        } else {
            Err(text)
        }
    }

    fn post<T: DeserializeOwned>(&mut self, path: &str, body: Value) -> Result<T, String> {
        let origin = self.site.url.clone();
        self.call_from(&origin, path, Some(body))
    }

    fn get<T: DeserializeOwned>(&mut self, path: &str) -> Result<T, String> {
        self.call_from("", path, None)
    }

    fn make_passkey(&mut self, path: &str, body: Value) -> Result<(), String> {
        let started: Value = self.post(&format!("{path}/start"), body)?;
        let options = serde_json::from_value(started["options"].clone()).unwrap();
        let made = self
            .passkeys
            .do_registration(Url::parse(&self.site.url).unwrap(), options)
            .unwrap();
        let done = json!({"ceremony": started["ceremony"], "credential": made});
        self.post(&format!("{path}/finish"), done)
    }

    /// Make an account, activate it, and give it a name and a passkey.
    fn register(&mut self, name: &str) -> Result<(), String> {
        self.register_with(json!({"name": name}))
    }

    fn register_with(&mut self, mut body: Value) -> Result<(), String> {
        let name = body["name"].take();
        let email = format!("{}@example.com", name.as_str().unwrap());
        body["email"] = json!(email);
        self.post::<()>("/api/register", body)?;
        assert_eq!(self.use_mail(&email)?, "activated");
        self.post::<()>("/api/me/rename", json!({"name": name}))?;
        self.make_passkey("/api/me/passkey", json!({}))
    }

    /// Open the link in the last mail to `email`: what it did.
    fn use_mail(&mut self, email: &str) -> Result<String, String> {
        let token = json!({"token": self.site.token(email)});
        let done: Value = self.post("/api/mail/use", token)?;
        Ok(done["done"].as_str().unwrap().to_string())
    }

    /// Sign in; what was sent to finish, too.
    fn login(&mut self, name: &str) -> (Result<(), String>, Value) {
        let done = self.use_passkey("/api/login", json!({"name": name}));
        (self.post("/api/login/finish", done.clone()), done)
    }

    /// Delete the account.
    fn delete(&mut self) -> Result<(), String> {
        let done = self.use_passkey("/api/me/delete", json!({}));
        self.post("/api/me/delete/finish", done)
    }

    /// Start what takes a passkey, and use it: what to send to finish.
    fn use_passkey(&mut self, path: &str, body: Value) -> Value {
        let started: Value = self.post(&format!("{path}/start"), body).unwrap();
        let options = serde_json::from_value(started["options"].clone()).unwrap();
        let used = self
            .passkeys
            .do_authentication(Url::parse(&self.site.url).unwrap(), options)
            .unwrap();
        json!({"ceremony": started["ceremony"], "credential": used})
    }
}

#[test]
fn accounts_are_made_and_entered_with_passkeys() {
    let site = site();
    let mut ann = Visitor::new(&site);
    assert!(ann.get::<Value>("/api/me").is_err());
    ann.register("Ann").unwrap();
    let me: Value = ann.get("/api/me").unwrap();
    assert_eq!(me["name"], "Ann");
    assert_eq!(me["passkeys"].as_array().unwrap().len(), 1);

    let mut bob = Visitor::new(&site);
    bob.register("Bob").unwrap();
    let mut rename = |name: &str| bob.post::<()>("/api/me/rename", json!({"name": name}));
    assert!(rename("aNN").unwrap_err().contains("taken"));
    assert!(rename("a b").is_err());

    // Out, and in again.
    ann.post::<()>("/api/logout", json!({})).unwrap();
    assert!(ann.get::<Value>("/api/me").is_err());
    let (result, sent) = ann.login("ann");
    result.unwrap();
    assert_eq!(ann.get::<Value>("/api/me").unwrap()["name"], "Ann");
    // What was sent works once.
    assert!(bob.post::<()>("/api/login/finish", sent).is_err());
    assert_eq!(bob.get::<Value>("/api/me").unwrap()["name"], "Bob");

    // Another passkey can be added, and then one removed.
    let only = me["passkeys"][0]["id"].clone();
    ann.passkeys = SoftPasskey::new(true);
    ann.make_passkey("/api/me/passkey", json!({})).unwrap();
    // Not someone else's.
    let said = bob.post::<()>("/api/me/passkey/remove", json!({"id": only}));
    assert!(said.is_err());
    ann.post::<()>("/api/me/passkey/remove", json!({"id": only}))
        .unwrap();
    ann.login("Ann").0.unwrap();

    // Another website can't do anything as her.
    let evil = ann.call_from::<()>(
        "https://evil.example",
        "/api/me/rename",
        Some(json!({"name": "Oops"})),
    );
    assert!(evil.unwrap_err().contains("only from this site"));
    ann.post::<()>("/api/me/rename", json!({"name": "Anna"}))
        .unwrap();
    let anna: Option<User> = http::user(&site.url, "anna").unwrap();
    assert_eq!(Some(anna.unwrap().id.as_str()), me["id"].as_str());
    assert_eq!(http::user(&site.url, "ann").unwrap(), None);
}

#[test]
fn an_invite_makes_one_account_while_registration_is_closed() {
    let db = Db::in_memory();
    let invite = db.new_invite(brickstead_common::hub::now()).unwrap();
    let site = site_with(false, None, db);
    let mut ann = Visitor::new(&site);
    let open: Value = ann.get("/api/registration").unwrap();
    assert_eq!(open["open"], false);
    assert!(ann.register("Ann").unwrap_err().contains("invite"));
    let with = |name: &str, code: &str| json!({"name": name, "invite": code});
    assert!(ann.register_with(with("Ann", "junk")).is_err());
    // One refused for something else doesn't use it up.
    assert!(ann.register_with(with("A b", &invite)).is_err());
    ann.register_with(with("Ann", &invite)).unwrap();
    assert_eq!(ann.get::<Value>("/api/me").unwrap()["name"], "Ann");
    let mut bob = Visitor::new(&site);
    let late = bob.register_with(with("Bob", &invite));
    assert!(late.unwrap_err().contains("used up"));
    // She can still come and go.
    ann.post::<()>("/api/logout", json!({})).unwrap();
    ann.login("Ann").0.unwrap();
}

#[test]
fn the_game_is_served_with_what_its_threads_need() {
    let dir = std::env::temp_dir().join(format!("brickstead-game-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("pkg")).unwrap();
    std::fs::write(dir.join("index.html"), "the front").unwrap();
    std::fs::write(dir.join("play.html"), "play it").unwrap();
    std::fs::write(dir.join("pkg/a.wasm"), "plain").unwrap();
    std::fs::write(dir.join("pkg/a.wasm.br"), "small").unwrap();
    for folder in ["game/1f", "sounds/2e"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    std::fs::write(dir.join("game/1f/a.wasm"), "wasm").unwrap();
    std::fs::write(
        dir.join("play.html"),
        r#"play it <html data-game="/game/1f/" data-wasm="/game/1f/a.wasm" data-sounds="/sounds/2e/"><link href="/game/1f/a.wasm">"#,
    )
    .unwrap();
    let files = Files::load(&dir, Some("https://cdn.example")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let site = site_with(true, Some(files), Db::in_memory());
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let get = |path: &str, header: (&str, &str)| {
        let url = format!("{}{path}", site.url);
        let mut r = agent.get(url).header(header.0, header.1).call().unwrap();
        let text = r.body_mut().read_to_string().unwrap();
        let of = |name: &str| {
            r.headers()
                .get(name)
                .map(|v| v.to_str().unwrap().to_string())
        };
        (
            r.status().as_u16(),
            text,
            of("content-type").unwrap_or_default(),
            of("etag"),
            of("cross-origin-embedder-policy"),
        )
    };
    let any = ("accept-encoding", "gzip");
    let (status, text, _, _, isolated) = get("/", any);
    assert_eq!((status, text.as_str()), (200, "the front"));
    assert_eq!(isolated.as_deref(), Some("require-corp"));
    let (_, text, kind, tag, _) = get("/pkg/a.wasm", any);
    assert_eq!(
        (text.as_str(), kind.as_str()),
        ("plain", "application/wasm")
    );
    let (_, small, _, small_tag, _) = get("/pkg/a.wasm", ("accept-encoding", "gzip, br"));
    assert_eq!(small, "small");
    assert_ne!(tag, small_tag);
    let tag = tag.unwrap();
    assert_eq!(get("/pkg/a.wasm", ("if-none-match", &tag)).0, 304);
    let weak = format!("W/{tag}");
    assert_eq!(get("/pkg/a.wasm", ("if-none-match", &weak)).0, 304);
    assert_eq!(get("/pkg/../index.html", any).0, 404);
    assert_eq!(get("/nothing", any).0, 404);
    let (_, page, kind, ..) = get("/play", any);
    // What runs is to be the very same there: this is of "wasm".
    let hash = "sha256-M2FUv2f3Zfj3XRagrM7mG17l9qdbKikFcD35E71VDz4=";
    let from_cdn = format!(
        r#"play it <html data-game="/game/1f/" data-wasm="https://cdn.example/game/1f/a.wasm" data-wasm-hash="{hash}" data-sounds="https://cdn.example/sounds/2e/"><link href="https://cdn.example/game/1f/a.wasm">"#
    );
    assert!(page == from_cdn && kind.starts_with("text/html"));
    // What's named after what's in it is kept for good.
    for (path, kept) in [("/game/1f/a.wasm", true), ("/pkg/a.wasm", false)] {
        let r = agent.get(format!("{}{path}", site.url)).call().unwrap();
        let says = r.headers().get("cache-control").unwrap().to_str().unwrap();
        assert_eq!(says.contains("immutable"), kept);
    }
    // The accounts are where they were.
    let (status, page, _, _, isolated) = get("/account", any);
    assert!(status == 200 && page.contains("accounts") && isolated.is_none());
}

#[test]
fn the_game_on_the_site_is_signed_in_as_the_site_is() {
    let site = site();
    let game = Identity::generate();
    let ask = |path: &str| json!(Signed::new(&game, &site.url, path, &()));
    let path = paths::SITE_ACCOUNT;
    let mut ann = Visitor::new(&site);
    assert_eq!(ann.post(path, ask(path)), Ok(None::<Account>));
    ann.register("Ann").unwrap();
    let a = ann.post::<Option<Account>>(path, ask(path)).unwrap();
    assert_eq!(a.unwrap().user.name, "Ann");
    // Not for another website, nor with what was signed for something else.
    let evil = "https://evil.example";
    let from_evil = ann.call_from::<Option<Account>>(evil, path, Some(ask(path)));
    assert!(from_evil.unwrap_err().contains("only from this site"));
    let other = ann.post::<Option<Account>>(path, ask(paths::ACCOUNT));
    assert!(other.is_err());
    // It isn't let in for good like other games.
    let signed = Signed::new(&game, &site.url, paths::ACCOUNT, &());
    let linked = http::post::<Option<Account>>(&site.url, paths::ACCOUNT, &signed);
    assert_eq!(linked, Ok(None));
    ann.post::<()>(paths::LOGOUT, json!({})).unwrap();
    assert_eq!(ann.post(path, ask(path)), Ok(None::<Account>));
}

#[test]
fn games_are_let_in_by_their_players() {
    let site = site();
    let game = Identity::generate();
    let ask = |path: &str| Signed::new(&game, &site.url, path, &());
    let account =
        || http::post::<Option<Account>>(&site.url, paths::ACCOUNT, &ask(paths::ACCOUNT)).unwrap();
    assert_eq!(account(), None);
    let start = LinkStart {
        device: "desk\n".into(),
    };
    let start = Signed::new(&game, &site.url, paths::LINK, &start);
    let link: Link = http::post(&site.url, paths::LINK, &start).unwrap();
    assert!(link.url.ends_with(&link.code));

    let show = format!("/api/me/link/{}", link.code);
    let mut ann = Visitor::new(&site);
    assert!(ann.get::<Value>(&show).is_err());
    assert!(
        ann.post::<()>(&format!("{show}/approve"), json!({}))
            .is_err()
    );
    assert_eq!(account(), None);
    ann.register("Ann").unwrap();
    assert_eq!(ann.get::<Value>(&show).unwrap()["device"], "desk");
    ann.post::<()>(&format!("{show}/approve"), json!({}))
        .unwrap();
    assert!(
        ann.post::<()>(&format!("{show}/approve"), json!({}))
            .is_err(),
        "once"
    );

    // The game has the account, and can show servers so.
    let a = account().unwrap();
    assert_eq!(a.user.name, "Ann");
    let info: Info = http::info(&site.url).unwrap();
    assert_eq!(info.key, site.identity.public());
    let bytes: Vec<u8> = (0..a.certificate.len() / 2)
        .map(|i| u8::from_str_radix(&a.certificate[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    let c = Certificate::check(&bytes, &info.key).unwrap();
    assert_eq!(c.device, game.public());
    assert_eq!(auth::uuid(&c.player.id), a.user.id);

    // Someone else's key, with a signature that isn't its own, gets
    // nothing.
    let mut forged = Signed::new(&Identity::generate(), &site.url, paths::ACCOUNT, &());
    forged.key = game.public();
    assert!(http::post::<Option<Account>>(&site.url, paths::ACCOUNT, &forged).is_err());

    http::post::<()>(&site.url, paths::UNLINK, &ask(paths::UNLINK)).unwrap();
    assert_eq!(account(), None);
}

#[test]
fn a_code_still_works_after_making_room_for_the_device() {
    let site = site();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    let link = |game: &Identity| {
        let device = "desk".into();
        let start = Signed::new(game, &site.url, paths::LINK, &LinkStart { device });
        http::post::<Link>(&site.url, paths::LINK, &start).unwrap()
    };
    let approve = |link: &Link| format!("/api/me/link/{}/approve", link.code);
    site.fill_devices("Ann");
    let one_more = link(&Identity::generate());
    let full = ann.post::<()>(&approve(&one_more), json!({}));
    assert!(full.unwrap_err().contains("too many devices"));
    let me: Value = ann.get("/api/me").unwrap();
    let out = json!({"id": me["devices"][0]["id"]});
    ann.post::<()>("/api/me/device/remove", out).unwrap();
    ann.post::<()>(&approve(&one_more), json!({})).unwrap();
}

/// With a passkey, and nobody else's: then all of it's gone, for the games
/// signed in to it too.
#[test]
fn an_account_is_deleted_with_a_passkey_and_is_gone() {
    let site = site();
    let mut ann = Visitor::new(&site);
    assert!(
        ann.post::<Value>("/api/me/delete/start", json!({}))
            .is_err(),
        "nobody's signed in"
    );
    ann.register("Ann").unwrap();
    let game = Identity::generate();
    let link = |game: &Identity| {
        let device = "desk".into();
        let start = Signed::new(game, &site.url, paths::LINK, &LinkStart { device });
        http::post::<Link>(&site.url, paths::LINK, &start).unwrap()
    };
    let approve = |link: &Link| format!("/api/me/link/{}/approve", link.code);
    ann.post::<()>(&approve(&link(&game)), json!({})).unwrap();
    let account = || {
        let ask = Signed::new(&game, &site.url, paths::ACCOUNT, &());
        http::post::<Option<Account>>(&site.url, paths::ACCOUNT, &ask).unwrap()
    };
    let before = account().expect("signed in").user;

    // Signing in with a passkey isn't asking for that, nor is Bob's hers.
    let login = ann.use_passkey("/api/login", json!({"name": "Ann"}));
    let mixed = ann.post::<()>("/api/me/delete/finish", login);
    assert!(mixed.unwrap_err().contains("isn't what was started"));
    let mut bob = Visitor::new(&site);
    bob.register("Bob").unwrap();
    let hers = ann.use_passkey("/api/me/delete", json!({}));
    assert!(bob.post::<()>("/api/me/delete/finish", hers).is_err());
    let evil = ann.call_from::<Value>(
        "https://evil.example",
        "/api/me/delete/start",
        Some(json!({})),
    );
    assert!(evil.unwrap_err().contains("only from this site"));
    assert!(account().is_some());
    assert_eq!(bob.get::<Value>("/api/me").unwrap()["name"], "Bob");

    // Elsewhere she's signed in too, and about to be, and to add a passkey.
    let old_cookie = ann.cookie.clone();
    let login = ann.use_passkey("/api/login", json!({"name": "Ann"}));
    let late = link(&Identity::generate());
    ann.delete().unwrap();
    assert!(ann.get::<Value>("/api/me").is_err());
    ann.cookie = old_cookie;
    assert!(ann.get::<Value>("/api/me").is_err(), "signed out for good");
    assert!(ann.post::<()>(&approve(&late), json!({})).is_err());
    assert!(ann.post::<()>("/api/login/finish", login).is_err());
    assert!(ann.get::<Value>("/api/me").is_err());
    assert_eq!(account(), None, "the game's told it's signed out");
    assert_eq!(http::user(&site.url, "Ann").unwrap(), None);

    // Nobody can pose as her, but she can begin anew.
    let mut other = Visitor::new(&site);
    assert!(other.register("ann").unwrap_err().contains("taken"));
    ann.register("Ann2").unwrap();
    ann.post::<()>(&approve(&link(&game)), json!({})).unwrap();
    let after = account().expect("signed in again").user;
    assert_ne!(after.id, before.id, "someone new");
}

/// Deleting while signing in, renaming and letting a game in, over and
/// over: whatever comes first, nothing of the account is left after.
#[test]
fn whatever_goes_on_as_an_account_is_deleted_leaves_nothing_of_it() {
    let site = site();
    for round in 0..8 {
        let name = format!("Ann{round}");
        let mut ann = Visitor::new(&site);
        ann.register(&name).unwrap();
        let game = Identity::generate();
        let device = "desk".into();
        let start = Signed::new(&game, &site.url, paths::LINK, &LinkStart { device });
        let link: Link = http::post(&site.url, paths::LINK, &start).unwrap();
        let login = ann.use_passkey("/api/login", json!({"name": name}));
        let delete = ann.use_passkey("/api/me/delete", json!({}));
        let others = [
            ("/api/login/finish".to_string(), login),
            (format!("/api/me/link/{}/approve", link.code), json!({})),
            (
                "/api/me/rename".into(),
                json!({"name": format!("Eve{round}")}),
            ),
        ];
        let cookie = &ann.cookie;
        std::thread::scope(|s| {
            for (path, body) in others {
                let mut also = Visitor::new(&site);
                also.cookie = cookie.clone();
                s.spawn(move || {
                    if let Err(said) = also.post::<()>(&path, body) {
                        assert!(!said.contains("something broke"), "{path}: {said}");
                    }
                    // (Signed in just before, she's out again.)
                });
            }
            let mut also = Visitor::new(&site);
            also.cookie = cookie.clone();
            s.spawn(move || also.post::<()>("/api/me/delete/finish", delete).unwrap());
        });
        assert!(ann.get::<Value>("/api/me").is_err());
        let ask = Signed::new(&game, &site.url, paths::ACCOUNT, &());
        let left = http::post::<Option<Account>>(&site.url, paths::ACCOUNT, &ask);
        assert_eq!(left, Ok(None));
        for name in [name, format!("Eve{round}")] {
            assert_eq!(http::user(&site.url, &name).unwrap(), None);
        }
        assert_eq!(site.app.db().left(), 0, "round {round}");
    }
}

/// Bytes sent to the site by hand, and what it says until it hangs up.
fn by_hand(site: &Site, bytes: &str) -> String {
    use std::io::{Read, Write};
    let at = site.url.trim_start_matches("http://");
    let mut s = std::net::TcpStream::connect(at).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(bytes.as_bytes()).unwrap();
    let mut said = [0; 4096];
    let n = s.read(&mut said).expect("an answer");
    String::from_utf8_lossy(&said[..n]).into_owned()
}

/// A request that says it's longer than what comes.
const UNFINISHED: &str = "POST /api/account HTTP/1.1\r\nhost: a\r\n\
    content-type: application/json\r\ncontent-length: 100\r\n\r\n{";

#[test]
fn a_request_that_never_ends_isnt_waited_for() {
    let site = site_that(Db::in_memory(), |s| s.patience = Duration::from_millis(200));
    assert!(by_hand(&site, UNFINISHED).starts_with("HTTP/1.1 408"));
}

#[test]
fn a_connection_held_open_doesnt_hold_up_a_restart() {
    use std::io::Write;
    let site = site();
    let (listener, app) = site.another();
    let at = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let grace = Duration::from_millis(200);
    let stopped = async { drop(stopped.await) };
    let serving = site.rt.spawn(crate::serve(listener, app, stopped, grace));
    let mut held = std::net::TcpStream::connect(at).unwrap();
    held.write_all(UNFINISHED.as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    stop.send(()).unwrap();
    let ended = site
        .rt
        .block_on(async { tokio::time::timeout(Duration::from_secs(5), serving).await });
    ended.expect("in time").unwrap().unwrap();
}

/// Only from who's signed in, and only what a report is.
#[test]
fn reports_are_kept_with_who_sent_them() {
    let site = site();
    let game = Identity::generate();
    let png = |size: usize| {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.resize(size, 7);
        png
    };
    let send = |report: &Report| {
        let signed = Signed::new(&game, &site.url, paths::REPORT, report);
        http::post::<()>(&site.url, paths::REPORT, &signed)
    };
    let fine = Report::new("a wall\x1b[2J fell on me\n".into(), &png(REPORT_SHOT));
    assert!(send(&fine).unwrap_err().contains("signed in"));
    let kept = || std::fs::read_dir(&site.reports).map_or(0, |d| d.count());
    assert_eq!(kept(), 0);

    let start = Signed::new(
        &game,
        &site.url,
        paths::LINK,
        &LinkStart {
            device: "desk".into(),
        },
    );
    let link: Link = http::post(&site.url, paths::LINK, &start).unwrap();
    let mut ann = Visitor::new(&site);
    ann.register("Ann").unwrap();
    ann.post::<()>(&format!("/api/me/link/{}/approve", link.code), json!({}))
        .unwrap();
    send(&fine).unwrap();
    let dir = std::fs::read_dir(&site.reports).unwrap().next().unwrap();
    let dir = dir.unwrap().path();
    assert!(dir.to_str().unwrap().ends_with("_Ann"));
    let text = std::fs::read_to_string(dir.join("report.md")).unwrap();
    assert!(text.starts_with("Sent by Ann (") && text.ends_with("a wall[2J fell on me\n"));
    assert_eq!(
        std::fs::read(dir.join("shot.png")).unwrap(),
        png(REPORT_SHOT)
    );

    let refused = [
        Report::new("too big".into(), &png(REPORT_SHOT + 1)),
        Report::new("no PNG".into(), b"<script>"),
        Report::new("x".repeat(REPORT_TEXT + 1), &png(9)),
    ];
    for r in &refused {
        assert!(send(r).is_err());
    }
    assert_eq!(kept(), 1);

    // Some leave the picture out.
    send(&Report::new("no picture".into(), b"")).unwrap();
    assert_eq!(kept(), 2);
    let pictures = std::fs::read_dir(&site.reports).unwrap();
    let pictures = pictures.filter(|d| d.as_ref().unwrap().path().join("shot.png").exists());
    assert_eq!(pictures.count(), 1);

    // From the game on the site, by who's signed in there.
    let small = Report::new("hm".into(), &png(9));
    let site_path = paths::SITE_REPORT;
    let signed = json!(Signed::new(&game, &site.url, site_path, &small));
    ann.post::<()>(site_path, signed.clone()).unwrap();
    assert_eq!(kept(), 3);
    let evil = ann.call_from::<()>("https://evil.example", site_path, Some(signed.clone()));
    assert!(evil.unwrap_err().contains("only from this site"));
    ann.post::<()>(paths::LOGOUT, json!({})).unwrap();
    assert!(ann.post::<()>(site_path, signed).is_err());
    assert_eq!(kept(), 3);
}

/// Servers hear at once of a device signed out, by asking and waiting.
#[test]
fn a_device_signed_out_is_told_to_who_waits() {
    let site = site();
    let ann = site.app.db().add_user("Ann");
    let game = Identity::generate();
    let key = game.public();
    site.app.db().add_device(&ann.id, &key, "", 1).unwrap();
    let url = site.url.clone();
    let server = std::thread::spawn(move || http::revoked(&url, 0).unwrap());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!server.is_finished(), "nothing to tell yet");
    let ask = Signed::new(&game, &site.url, paths::ACCOUNT, &());
    let account: Option<Account> = http::post(&site.url, paths::ACCOUNT, &ask).unwrap();
    let told = std::time::Instant::now();
    let out = Signed::new(&game, &site.url, paths::UNLINK, &());
    http::post::<()>(&site.url, paths::UNLINK, &out).unwrap();
    let said = server.join().unwrap();
    assert!(told.elapsed() < Duration::from_secs(5));
    assert_eq!((said.upto, said.devices[0].key), (1, key));
    assert!(account.unwrap().expires <= said.devices[0].until);
    // Who asks later hears it, too.
    assert_eq!(http::revoked(&site.url, 0).unwrap(), said);
}

/// All the way: from the hub to a server that's running, by itself.
#[test]
fn a_running_server_hears_who_was_signed_out() {
    let site = site();
    let ann = site.app.db().add_user("Ann");
    let key = [5; 32];
    site.app.db().add_device(&ann.id, &key, "", 1).unwrap();
    let door = Arc::new(net::Door::new(
        Identity::generate(),
        Some(Accept::Accounts(site.identity.public())),
        ServerStatus::default(),
    ));
    let config = Config {
        hub: Some(site.url.clone()),
        accounts: Some(true),
        ..Default::default()
    };
    let world = std::env::temp_dir().join(format!(
        "brickstead-hears-{}",
        auth::hex(&site.identity.public()[..8])
    ));
    std::fs::create_dir_all(&world).unwrap();
    let _listed = listing::Listed::start(&config, door.clone(), &world);
    // (Some time to be waiting in; it hears of it either way.)
    std::thread::sleep(Duration::from_millis(300));
    let now = hub::now();
    let expires = site.app.db().runs_out(&key, now).unwrap();
    site.app.db().remove_device(&key, None, now).unwrap();
    let heard = || door.revoked.read().unwrap().is_out(&key, expires);
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while !heard() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(heard());
    std::fs::remove_dir_all(&world).unwrap();
}

/// A real server is listed once it has been reached; one that only says
/// it's there isn't.
#[test]
fn servers_are_listed_if_theyre_there() {
    let site = site();
    let door = Arc::new(net::Door::new(
        Identity::generate(),
        Some(Accept::Keys),
        ServerStatus::default(),
    ));
    let listener = site.rt.block_on(async {
        let addr = "127.0.0.1:0".parse().unwrap();
        net::Listener::bind(addr, net::self_signed().unwrap(), door.clone()).unwrap()
    });
    let port = listener.local_addr().port();
    let (connect, _requests) = std::sync::mpsc::channel();
    site.rt.spawn(Arc::new(listener).run(connect));

    let beat = |who: &Identity, leaving: bool| {
        let beat = Heartbeat {
            address: None,
            port,
            name: "Ours".into(),
            description: String::new(),
            players: 3,
            max_players: 16,
            accounts: false,
            password: false,
            rules: "creative".into(),
            cert: door.cert(),
            protocol: auth::PROTOCOL,
            leaving,
        };
        let signed = Signed::new(who, &site.url, paths::SERVERS, &beat);
        let reply: HeartbeatReply = http::post(&site.url, paths::SERVERS, &signed).unwrap();
        reply.listing
    };
    let list = || http::get::<Vec<Listed>>(&site.url, paths::SERVERS).unwrap();
    let settled = |who: &Identity| {
        for _ in 0..100 {
            match beat(who, false) {
                Listing::Checking => std::thread::sleep(Duration::from_millis(50)),
                other => return other,
            }
        }
        panic!("never checked");
    };
    // Someone claiming that server as theirs.
    let liar = Identity::generate();
    assert!(matches!(settled(&liar), Listing::Unreachable { .. }));
    assert!(list().is_empty());
    assert!(matches!(settled(&door.identity), Listing::Listed { .. }));
    let shown = list();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].key, door.identity.public());
    assert_eq!((shown[0].name.as_str(), shown[0].players), ("Ours", 3));
    assert_eq!(beat(&door.identity, true), Listing::Gone);
    assert!(list().is_empty());
}
